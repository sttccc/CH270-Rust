// One attended session. Only button clicks advance from inspection to a
// pulse, then from a verified restoration to continuous control.
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

internal sealed class CurveDialog : Form
{
    private enum Step { None, Check, Test, Control }
    private const int LifetimeMs = 60000;
    private const int HeartbeatMs = 2000;
    private static readonly Color Ink = Color.FromArgb(17, 43, 49);
    private static readonly Color Teal = Color.FromArgb(0, 116, 106);
    private static readonly Color Muted = Color.FromArgb(79, 100, 107);
    private static readonly Color Alert = Color.FromArgb(161, 68, 13);
    private static readonly Color Mint = Color.FromArgb(108, 235, 208);
    private readonly bool demo;
    private readonly CurveEngine engine;
    private readonly int dpi;
    private readonly CheckBox consent = new CheckBox();
    private readonly Button check, test, start, stop, manual, curve, minus, plus;
    private readonly Label stage, expiry, sliderValue, limit, rpm, duty, target, temperatures;
    private readonly Panel manualPanel, curvePanel, telemetry;
    private readonly DutySlider slider = new DutySlider();
    private readonly TextBox details = new TextBox();
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
    private Step running, next = Step.Check;
    private bool controlConfirmed, useSlider = true, recovering;
    private long lastBeat, validUntil;
    private volatile bool interrupted;
    private readonly BlockingCollection<Action> operations = new BlockingCollection<Action>();

    internal static int Run(bool demo)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using (var engine = new CurveEngine(demo))
        using (var dialog = new CurveDialog(demo, engine))
        {
            var worker = new Thread(dialog.Work) { Name = "SYS_FAN1", IsBackground = false };
            worker.Start();
            try { dialog.ShowDialog(); }
            finally
            {
                // Keep the engine and process mutex alive through release even
                // if the modal message loop ends unexpectedly.
                dialog.interrupted = true;
                dialog.operations.CompleteAdding();
                worker.Join();
                dialog.operations.Dispose();
            }
        }
        return 0;
    }

    private void Work()
    {
        // Sleep between user actions. All board access, including teardown,
        // stays on this worker and no mutex is held while awaiting consent.
        try
        {
            foreach (var operation in operations.GetConsumingEnumerable()) operation();
        }
        finally { engine.Dispose(); }
    }

    private CurveDialog(bool simulate, CurveEngine controller)
    {
        demo = simulate;
        engine = controller;
        engine.Running = ShowSample;
        SuspendLayout();
        AutoScaleMode = AutoScaleMode.None;
        using (var screen = Graphics.FromHwnd(IntPtr.Zero)) dpi = (int)screen.DpiX;
        Font = new Font("Microsoft YaHei UI", 10);
        Text = "CH270 · 风扇持续调速" + (demo ? " · 离线模拟" : " · 实机");
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        ShowIcon = false;
        BackColor = Color.FromArgb(242, 247, 247);
        ForeColor = Ink;
        ClientSize = Box(0, 0, 648, 572).Size;

        Caption(this, "SYS_FAN1   机箱风扇", 24, 14, 356, 36, Ink).Font = new Font(Font.FontFamily, 16, FontStyle.Bold);
        var badge = Caption(this, demo ? "离线模拟  ·  不写硬件" : "实机调速  ·  需全程在场", 434, 17, 190, 31, Color.White);
        badge.TextAlign = ContentAlignment.MiddleCenter;
        badge.BackColor = demo ? Teal : Alert;
        Caption(this, demo ? "温度、转速和恢复结果均为模拟，可按实机步骤演练。"
            : "仅限 MS-7E92。请勿连接 CPU 风扇、水泵、分线器或集线器。", 24, 50, 600, 26, Muted);

        var profile = new Panel { Bounds = Box(24, 86, 600, 144), BackColor = Color.White };
        Controls.Add(profile);
        manual = ActionButton(profile, "手动调速", 16, 12, 115, Teal, Color.White);
        curve = ActionButton(profile, "曲线调速", 135, 12, 115, Teal, Color.White);
        check = ActionButton(profile, "只读检查", 452, 12, 132, Teal, Color.White);
        profile.Controls.Add(new Panel { Bounds = Box(16, 62, 568, 1), BackColor = BackColor });
        manualPanel = new Panel { Bounds = Box(16, 67, 568, 72) };
        curvePanel = new Panel { Bounds = manualPanel.Bounds };
        profile.Controls.Add(manualPanel);
        profile.Controls.Add(curvePanel);
        Caption(manualPanel, "手动目标", 0, 3, 102, 26, Muted);
        sliderValue = Caption(manualPanel, "", 0, 24, 105, 43, Teal);
        sliderValue.Font = new Font(Font.FontFamily, 18, FontStyle.Bold);
        minus = ActionButton(manualPanel, "−", 110, 5, 36, BackColor, Ink);
        plus = ActionButton(manualPanel, "+", 532, 5, 36, BackColor, Ink);
        minus.AccessibleName = "降低一个百分点";
        plus.AccessibleName = "提高一个百分点";
        slider.Bounds = Box(153, 5, 372, 38);
        manualPanel.Controls.Add(slider);
        limit = Caption(manualPanel, "", 109, 43, 459, 25, Muted);
        limit.TextAlign = ContentAlignment.MiddleCenter;
        Caption(curvePanel, engine.Profile, 0, 5, 564, 32, Ink).Font = new Font(Font.FontFamily, 12, FontStyle.Bold);
        Caption(curvePanel, "接管期间使用打开窗口时的方案。回到 F7 可编辑曲线。", 0, 37, 564, 28, Muted);

        var card = new Panel { Bounds = Box(24, 242, 600, 162), BackColor = Ink };
        Controls.Add(card);
        stage = Caption(card, "待检查", 16, 9, 282, 24, Mint);
        expiry = Caption(card, "每步确认限时 60 秒", 300, 9, 284, 24, Color.FromArgb(191, 214, 215));
        expiry.TextAlign = ContentAlignment.MiddleRight;
        details.AccessibleName = "调速读数与恢复结果";
        details.Multiline = true;
        details.ReadOnly = true;
        details.BorderStyle = BorderStyle.None;
        details.ScrollBars = ScrollBars.None;
        details.TextChanged += delegate
        {
            details.ScrollBars = details.GetLineFromCharIndex(details.TextLength) >= 5
                ? ScrollBars.Vertical : ScrollBars.None;
        };
        details.BackColor = Ink;
        details.ForeColor = Color.White;
        details.Bounds = Box(18, 41, 564, 111);
        card.Controls.Add(details);
        telemetry = new Panel { Bounds = details.Bounds, BackColor = Ink, Visible = false };
        card.Controls.Add(telemetry);
        rpm = Metric("实测转速", 0, Color.White);
        duty = Metric("实测输出", 212, Color.White);
        target = Metric("本次指令", 410, Mint);
        temperatures = Caption(telemetry, "", 0, 78, 564, 27, Color.FromArgb(191, 214, 215));

        Caption(this, "最小化后继续调速。锁屏、休眠或关闭窗口时，程序会尝试恢复原模式和原指令。\r\n"
            + (demo ? "点击「停止并恢复」可随时结束演练。再次启动前需重新检查和试转。"
                : "强制退出可能留下最后的输出。若恢复失败，请检查转速，必要时重启并核对 BIOS。"),
            24, 413, 600, 48, demo ? Muted : Alert);
        consent.Bounds = Box(26, 465, 596, 32);
        Controls.Add(consent);
        test = ActionButton(this, "全速试转", 24, 510, 142, Teal, Color.White);
        start = ActionButton(this, "开始持续调速", 178, 510, 164, Teal, Color.White);
        stop = ActionButton(this, "停止并恢复", 354, 510, 150, Alert, Color.White);
        var close = ActionButton(this, "关闭", 528, 510, 96, Color.White, Ink);

        manual.Click += delegate { SelectMode(true); };
        curve.Click += delegate { SelectMode(false); };
        slider.Changed += UpdateTarget;
        minus.Click += delegate { slider.Value--; };
        plus.Click += delegate { slider.Value++; };
        consent.CheckedChanged += delegate { UpdateButtons(); };
        check.Click += delegate { BeginStep(Step.Check); };
        test.Click += delegate { ConfirmTest(); };
        start.Click += delegate { BeginStep(Step.Control); };
        stop.Click += delegate { Interrupt(); };
        close.Click += delegate { Close(); };
        timer.Interval = 200;
        timer.Tick += delegate { Tick(); };
        SelectMode(true);
        ResumeLayout(false);
    }

    private int Px(int px) { return (px * dpi + 48) / 96; }
    private Rectangle Box(int x, int y, int w, int h)
    {
        return Rectangle.FromLTRB(Px(x), Px(y), Px(x + w), Px(y + h));
    }

    private Label Metric(string name, int x, Color color)
    {
        Caption(telemetry, name, x, 0, 154, 25, Color.FromArgb(191, 214, 215));
        var value = Caption(telemetry, "—", x, 23, x == 0 ? 203 : 154, 49, color);
        value.AccessibleName = name;
        value.Font = new Font(Font.FontFamily, 19, FontStyle.Bold);
        return value;
    }

    private void SelectMode(bool selected)
    {
        if (running != Step.None || (useSlider == selected && consent.Text.Length != 0)) return;
        if (next != Step.Check) ResetIdleSession();
        useSlider = selected;
        manualPanel.Visible = useSlider;
        curvePanel.Visible = !useSlider;
        next = Step.Check;
        consent.Checked = false;
        SetConsent(false);
        stage.Text = "待检查";
        stage.ForeColor = Mint;
        expiry.Text = "每步确认限时 60 秒";
        details.Text = "1    点击「只读检查」，核对接口模式、温度和转速。\r\n"
            + "2    勾选下方确认项，点击「全速试转」，以 100% 试转 3 秒。\r\n"
            + "3    试转并恢复后点击「开始持续调速」。从满速起步，逐步降速。";
        slider.Minimum = 40;
        UpdateTarget();
    }

    private void SetConsent(bool msi)
    {
        consent.ForeColor = msi ? Alert : Ink;
        consent.Text = demo ? "我已了解这是离线模拟，准备演练试转和持续调速。"
            : msi ? "我确认 MSI 和其他程序均未调节 SYS_FAN1，独立接线，测试全程在场。"
            : (!useSlider && engine.Builtin) ? "我选用本次内置曲线，已确认独立机箱风扇、退出其他调速软件并全程在场。"
            : "我已确认接口单独连接一把机箱风扇，已退出其他调速软件，并会全程在场。";
    }

    private void ResetIdleSession()
    {
        operations.Add(delegate
        {
            try { engine.Reset(); }
            catch (Exception ex)
            {
                interrupted = true;
                Post(delegate { details.Text = "关闭通道失败，请退出窗口。 " + ex.Message; });
            }
        });
    }

    private void UpdateTarget()
    {
        engine.SetSlider(slider.Value);
        sliderValue.Text = slider.Value + "%";
        limit.Text = "下限 " + slider.Minimum + "%   ·   CPU / 系统高温保护   ·   仅本次有效";
        UpdateButtons();
    }

    private Label Caption(Control parent, string text, int x, int y, int w, int h, Color color)
    {
        var label = new Label { Text = text, ForeColor = color, Bounds = Box(x, y, w, h),
            TextAlign = ContentAlignment.MiddleLeft };
        parent.Controls.Add(label);
        return label;
    }

    private Button ActionButton(Control parent, string text, int x, int y, int w, Color bg, Color fg)
    {
        var button = new Button { Text = text, Bounds = Box(x, y, w, 38),
            FlatStyle = FlatStyle.Flat, BackColor = bg, ForeColor = fg };
        button.FlatAppearance.BorderSize = 0;
        button.EnabledChanged += delegate
        {
            button.BackColor = button.Enabled ? bg : Color.FromArgb(225, 234, 234);
        };
        parent.Controls.Add(button);
        return button;
    }

    private bool Ready(Step step)
    {
        return running == Step.None && next == step && consent.Checked
            && !Cancelled() && clock.ElapsedMilliseconds < validUntil;
    }

    private void UpdateButtons()
    {
        check.Enabled = running == Step.None;
        manual.Enabled = curve.Enabled = running == Step.None;
        Color selected = manual.Enabled ? Teal : Color.FromArgb(193, 234, 227);
        manual.BackColor = useSlider ? selected : BackColor;
        curve.BackColor = useSlider ? BackColor : selected;
        manual.ForeColor = useSlider ? Color.White : Ink;
        curve.ForeColor = useSlider ? Ink : Color.White;
        slider.Enabled = useSlider && ((running == Step.None && next != Step.Test) ||
            (running == Step.Control && controlConfirmed && !interrupted && !recovering));
        minus.Enabled = slider.Enabled && slider.Value > slider.Minimum;
        plus.Enabled = slider.Enabled && slider.Value < 100;
        consent.Enabled = running == Step.None && next == Step.Test;
        test.Enabled = Ready(Step.Test);
        start.Enabled = Ready(Step.Control);
        stop.Enabled = running != Step.None && !interrupted && !recovering;
    }

    private void ConfirmTest()
    {
        if (!Ready(Step.Test) || (!demo && ActiveForm != this)) return;
        string question = demo ? "确认让 SYS_FAN1 模拟全速试转 3 秒（100%）？"
            : "确认让 SYS_FAN1 全速试转 3 秒（100%）？";
        string notice = demo ? "试转结束后将模拟恢复原模式和原指令。"
            : "风扇噪声会增大，设备响应慢时试转可能延长。\r\n"
                + "试转结束后将尝试恢复原模式和原指令。若原为手动模式，恢复后仍为手动。\r\n"
                + "强制结束进程时无法保证恢复。";
        if (useSlider)
            notice = "本次手动调速。只使用 CPU 和系统温度保护，不修改已保存的曲线。\r\n" + notice;
        else if (engine.Builtin)
            notice = "没有已保存的曲线。本次使用内置 CPU 与 GPU 取高方案，不修改设置。\r\n" + notice;
        if (engine.MsiBackground)
            notice = "MSI 后台仍在运行。没有检测到已知主板调速模块，仍无法排除其他程序写入。\r\n"
                + "仅当确认 MSI 未调节本接口，且 SYS_FAN1 只接一把机箱风扇时才继续。\r\n" + notice;
        if (MessageBox.Show(this, question + "\r\n\r\n" + details.Text + "\r\n\r\n"
                + notice + "\r\n持续调速需另行启动。", demo ? "确认模拟试转" : "确认实机试转",
                MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) == DialogResult.Yes)
            BeginStep(Step.Test); // Recheck session and expiry after the modal loop.
        else
            consent.Checked = false;
    }

    private void BeginStep(Step step)
    {
        if (running != Step.None || (!demo && ActiveForm != this)) return;
        if (step != Step.Check && !Ready(step)) return;
        running = step;
        controlConfirmed = false;
        recovering = false;
        next = Step.Check;
        if (step == Step.Check)
        {
            interrupted = false;
            consent.Checked = false;
            SetConsent(false);
            slider.Minimum = 40;
            UpdateTarget();
        }
        stage.ForeColor = Mint;
        stage.Text = step == Step.Check ? "正在检查" : step == Step.Test ? "正在试转" : "正在确认接管";
        expiry.Text = step == Step.Control ? "可最小化  ·  请全程在场" : "";
        details.Text = "正在核对 SYS_FAN1 和传感器读数…";
        Interlocked.Exchange(ref lastBeat, clock.ElapsedMilliseconds);
        UpdateButtons();
        bool selected = useSlider;
        bool confirmedMsi = step == Step.Test && engine.MsiBackground && consent.Checked;
        operations.Add(delegate
        {
            ProbeResult result;
            try
            {
                if (step == Step.Check) result = engine.Check(Cancelled, Progress, selected);
                else if (step == Step.Test) result = engine.Test(Cancelled, Progress, confirmedMsi);
                else result = engine.Control(Cancelled, Progress);
            }
            catch (Exception ex)
            {
                string message = "操作异常（" + ex.GetType().Name + "）。";
                if (!demo && step != Step.Check)
                    message += "无法确认恢复，请检查转速，必要时重启并核对 BIOS。";
                result = new ProbeResult(false, message);
            }
            Post(delegate { Finish(step, result); });
        });
    }

    private void Post(Action action)
    {
        try { BeginInvoke(action); }
        catch (InvalidOperationException) { interrupted = true; }
    }

    private void Progress(string message)
    {
        Post(delegate
        {
            if (message.StartsWith(Probe.RecoveryLabel, StringComparison.Ordinal))
            {
                recovering = true;
                telemetry.Visible = false;
                details.Visible = true;
                stage.Text = Probe.RecoveryLabel;
                expiry.Text = "已请求释放  ·  等待转速稳定";
                UpdateButtons();
            }
            details.Text = message;
        });
    }

    private void ShowSample(CurveEngine.ControlSample sample)
    {
        Post(delegate
        {
            if (interrupted || recovering || running != Step.Control) return;
            if (!controlConfirmed)
            {
                controlConfirmed = true;
                stage.Text = useSlider ? "手动调速中" : "曲线调速中";
                details.Visible = false;
                details.Clear();
                telemetry.Visible = true;
                slider.Minimum = engine.Minimum;
                UpdateTarget();
            }
            rpm.Text = sample.Rpm + " RPM";
            duty.Text = sample.Duty + "%";
            target.Text = sample.Target + "%";
            temperatures.Text = sample.Detail;
            expiry.Text = sample.Seconds + " 秒  ·  " + (sample.Duty == sample.Target ? "输出已跟随" : "等待输出跟随");
        });
    }

    private void Finish(Step step, ProbeResult result)
    {
        running = Step.None;
        recovering = false;
        telemetry.Visible = false;
        details.Visible = true;
        details.Text = result.Summary;
        if (result.Ok && step != Step.Control && !Cancelled())
        {
            next = step == Step.Check ? Step.Test : Step.Control;
            SetConsent(engine.MsiBackground);
            slider.Minimum = engine.Minimum;
            UpdateTarget();
            validUntil = clock.ElapsedMilliseconds + LifetimeMs;
            stage.Text = step == Step.Check ? "检查通过" : "试转通过，已恢复";
            Tick();
        }
        else
        {
            if (result.Ok && step != Step.Control) ResetIdleSession();
            consent.Checked = false;
            slider.Minimum = 40;
            UpdateTarget();
            expiry.Text = step == Step.Control && result.Ok ? "核对结果后可关闭窗口" : "需重新检查";
            if (step == Step.Control)
                stage.Text = result.Ok ? "已停止，需重新检查" :
                    controlConfirmed ? "调速结束，请核对结果" : "未能接管，请核对结果";
            else if (step == Step.Test)
                stage.Text = interrupted ? "试转中止，请核对结果" : "试转未通过，请核对结果";
            else
                stage.Text = interrupted ? "检查已中止" : "检查未通过";
            if (!result.Ok)
            {
                stage.ForeColor = Color.FromArgb(255, 190, 131);
                if (!demo && step != Step.Check)
                {
                    if (WindowState == FormWindowState.Minimized) WindowState = FormWindowState.Normal;
                    Activate();
                    MessageBox.Show(this, result.Summary, "请检查 SYS_FAN1", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                }
            }
        }
        UpdateButtons();
    }

    private bool Cancelled()
    {
        // Latch a stall even if the next UI tick arrives before the worker polls again.
        if (clock.ElapsedMilliseconds - Interlocked.Read(ref lastBeat) > HeartbeatMs) interrupted = true;
        return interrupted;
    }

    private void Interrupt()
    {
        interrupted = true;
        if (running != Step.None)
        {
            stage.Text = running == Step.Check ? "正在停止检查" : "正在停止并恢复";
            expiry.Text = "请勿强制退出";
        }
        else
        {
            if (next != Step.Check) ResetIdleSession();
            next = Step.Check;
            slider.Minimum = 40;
            UpdateTarget();
            consent.Checked = false;
            stage.Text = "检查已失效";
            expiry.Text = "需重新检查";
            details.Text = "确认已过期或会话已中断。请重新点击「只读检查」。";
        }
        UpdateButtons();
    }

    private void Tick()
    {
        if (!recovering && (running != Step.None || next != Step.Check) && Cancelled()) Interrupt();
        Interlocked.Exchange(ref lastBeat, clock.ElapsedMilliseconds);
        if (next == Step.Check) return;
        long remaining = validUntil - clock.ElapsedMilliseconds;
        if (remaining <= 0) Interrupt();
        else expiry.Text = (next == Step.Test ? "试转确认" : "启动确认") + "  ·  剩余 " + ((remaining + 999) / 1000) + " 秒";
    }

    private void SessionChanged(object sender, SessionSwitchEventArgs e) { interrupted = true; }
    private void PowerChanged(object sender, PowerModeChangedEventArgs e)
    {
        if (e.Mode != PowerModes.StatusChange) interrupted = true;
    }

    protected override void OnShown(EventArgs e)
    {
        SystemEvents.SessionSwitch += SessionChanged;
        SystemEvents.PowerModeChanged += PowerChanged;
        timer.Start();
        base.OnShown(e);
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        if (running != Step.None)
        {
            Interrupt();
            e.Cancel = true; // Leave the final read-back visible until acknowledged.
        }
        base.OnFormClosing(e);
    }

    protected override void OnFormClosed(FormClosedEventArgs e)
    {
        timer.Dispose();
        SystemEvents.SessionSwitch -= SessionChanged;
        SystemEvents.PowerModeChanged -= PowerChanged;
        base.OnFormClosed(e);
    }
}
