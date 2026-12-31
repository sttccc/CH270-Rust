// Only the explicit probe entry points load WinForms. A demo has no path to a
// physical session, and a real session cannot be armed by command-line options.
using System;
using System.Diagnostics;
using System.Drawing;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

internal static class ProbeWindow
{
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    internal static int Open(bool demo, bool curve, bool manual = false, bool automatic = false)
    {
        if (!Environment.UserInteractive || (!demo && !ProbeBoard.Admin())) return 2;
        SetProcessDPIAware();
        int result = 1;
        // Keep the ordinary collector on its original MTA thread.
        var thread = new Thread(delegate()
        {
            try
            {
                // Different sessions must never run competing physical tests.
                bool created;
                using (var gate = new Mutex(true, demo ? @"Local\CH270.FanDemo" : @"Global\CH270.MS7E92.SingleFan", out created))
                {
                    if (!created)
                    {
                        MessageBox.Show("请先关闭已打开的风扇验证或调速窗口。", "CH270");
                        result = 0;
                        return;
                    }
                    try { result = manual ? ManualDialog.Run(demo, automatic) : curve ? CurveDialog.Run(demo) : ProbeDialog.Run(demo); }
                    finally { gate.ReleaseMutex(); }
                }
            }
            catch (Exception e) { MessageBox.Show(e.Message, "CH270"); }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        return result;
    }
}

internal sealed class ProbeDialog : Form
{
    private const int LifetimeMs = 60000;
    private const int HeartbeatMs = 1500;
    private static readonly Color Ink = Color.FromArgb(17, 43, 49);
    private static readonly Color Teal = Color.FromArgb(0, 116, 106);
    private static readonly Color Muted = Color.FromArgb(79, 100, 107);
    private static readonly Color Alert = Color.FromArgb(161, 68, 13);
    private readonly bool demo;
    private readonly ComboBox header = new ComboBox();
    private readonly CheckBox consent = new CheckBox();
    private readonly Button check, start, stop, close;
    private readonly Label expiry, stage;
    private readonly TextBox details = new TextBox();
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
    private long lastBeat, validUntil;
    private int checkedHeader;
    private bool busy;
    private volatile bool interrupted;

    internal static int Run(bool demo)
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using (var dialog = new ProbeDialog(demo)) dialog.ShowDialog();
        return 0;
    }

    private ProbeDialog(bool simulate)
    {
        demo = simulate;
        SuspendLayout();
        AutoScaleMode = AutoScaleMode.None;
        using (var screen = Graphics.FromHwnd(IntPtr.Zero)) dpi = (int)screen.DpiX;
        Font = new Font("Microsoft YaHei UI", 10);
        Text = "CH270 · 风扇单路验证" + (demo ? " · 离线模拟" : " · 实机");
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        ShowIcon = false;
        BackColor = Color.FromArgb(242, 247, 247);
        ForeColor = Ink;
        ClientSize = Box(0, 0, 584, 528).Size;

        Caption(this, "风扇单路验证", 24, 16, 292, 36, Ink).Font = new Font(Font.FontFamily, 16, FontStyle.Bold);
        Label badge = Caption(this, demo ? "离线模拟  ·  不写硬件" : "实机验证  ·  需管理员", 384, 19, 176, 31, Color.White);
        badge.TextAlign = ContentAlignment.MiddleCenter;
        badge.BackColor = demo ? Teal : Alert;
        Caption(this, demo ? "读数、试转和恢复均为模拟，可先熟悉操作。" : "仅限 MS-7E92 机箱风扇。请勿选择连接水泵或 CPU 风扇的接口。",
            24, 54, 536, 26, Muted);

        Panel picker = new Panel { Bounds = Box(24, 93, 536, 88), BackColor = Color.White };
        Controls.Add(picker);
        Caption(picker, "主板接口", 16, 9, 200, 24, Muted);
        header.AccessibleName = "主板接口";
        header.DropDownStyle = ComboBoxStyle.DropDownList;
        header.Items.AddRange(new object[] { "SYS_FAN1", "SYS_FAN2", "SYS_FAN4" });
        header.SelectedIndex = -1;
        header.Bounds = Box(18, 41, 175, 30);
        picker.Controls.Add(header);
        check = ActionButton(picker, "只读检查", 210, 35, 136, Teal, Color.White);
        expiry = Caption(picker, "", 361, 35, 164, 38, Muted);

        Panel card = new Panel { Bounds = Box(24, 193, 536, 163), BackColor = Ink };
        Controls.Add(card);
        stage = Caption(card, "", 16, 9, 503, 24, Color.FromArgb(108, 235, 208));
        details.AccessibleName = "验证记录";
        details.Multiline = true;
        details.ReadOnly = true;
        details.BorderStyle = BorderStyle.None;
        details.ScrollBars = ScrollBars.Vertical;
        details.BackColor = Ink;
        details.ForeColor = Color.White;
        details.Bounds = Box(18, 39, 502, 115);
        card.Controls.Add(details);

        Caption(this, demo ? "模拟过程只针对一个接口，目标为 100%，持续 3 秒。\r\n检查通过后有 60 秒可确认，随时可以停止。"
            : "试转目标为全速 3 秒，设备响应慢时可能延长，噪声会增大。\r\n强制结束进程可能让风扇保持全速。恢复异常时请重启并检查 BIOS。",
            24, 366, 536, 47, demo ? Muted : Alert);
        consent.Text = demo ? "我知道这是模拟数据，准备演练单路试转。" : "我已确认是机箱风扇，已退出其他调速软件，并将全程在场。";
        consent.Bounds = Box(26, 417, 534, 30);
        Controls.Add(consent);
        start = ActionButton(this, demo ? "模拟试转" : "开始试转", 24, 465, 170, Teal, Color.White);
        stop = ActionButton(this, "停止并恢复", 206, 465, 160, Color.White, Alert);
        close = ActionButton(this, "关闭", 442, 465, 118, Color.White, Ink);

        header.SelectedIndexChanged += delegate { ResetSelection(); };
        consent.CheckedChanged += delegate { start.Enabled = Ready(); };
        check.Click += delegate { BeginProbe(false); };
        start.Click += delegate { Confirm(); };
        stop.Click += delegate { Interrupt(); };
        close.Click += delegate { Close(); };
        timer.Interval = 200;
        timer.Tick += delegate { Tick(); };
        ResetSelection();
        ResumeLayout(false);
    }

    // One pass at the system DPI, including nested labels and the result area.
    private readonly int dpi;
    private int Px(int px) { return (px * dpi + 48) / 96; }
    private Rectangle Box(int x, int y, int w, int h)
    {
        return Rectangle.FromLTRB(Px(x), Px(y), Px(x + w), Px(y + h));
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

    private void ResetSelection()
    {
        Disarm();
        check.Enabled = header.SelectedIndex >= 0;
        stop.Enabled = false;
        stage.Text = demo ? "模拟数据" : "尚未试转";
        details.Text = check.Enabled ? "点击「只读检查」核对当前接口。" : "请选择已确认接线的 SYS_FAN 接口。";
    }

    private void Disarm()
    {
        checkedHeader = 0;
        validUntil = 0;
        consent.Checked = consent.Enabled = start.Enabled = false;
        expiry.Text = "需先检查";
    }

    private bool Ready()
    {
        return !busy && !Cancelled() && checkedHeader > 0 && checkedHeader == SelectedHeader
            && clock.ElapsedMilliseconds < validUntil && consent.Checked;
    }

    private int SelectedHeader { get { return header.SelectedIndex == 2 ? 4 : header.SelectedIndex + 1; } }

    private void Confirm()
    {
        if (!Ready()) return;
        string question = demo ? "仅使用模拟数据，演练结束后将模拟恢复。"
            : "噪声可能突然增大。若进程被强制结束，风扇可能保持全速，请重启并检查 BIOS。";
        if (MessageBox.Show(this, "确认让 " + header.Text + (demo ? " 模拟" : " ")
                + "以 100% 试转 3 秒？\r\n\r\n" + question, demo ? "确认模拟" : "确认实机试转",
                MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) == DialogResult.Yes)
            BeginProbe(true); // The timer and session events continue to run inside the modal loop.
        else
            consent.Checked = false;
    }

    private void BeginProbe(bool pulse)
    {
        int channel = SelectedHeader;
        if (busy || channel < 1 || channel > 4 || (!demo && ActiveForm != this)) return;
        if (pulse && !Ready()) return;
        if (!pulse) interrupted = false;
        Disarm();
        busy = true;
        header.Enabled = check.Enabled = close.Enabled = false;
        stop.Enabled = true;
        expiry.Text = "";
        stage.Text = header.Text + (pulse ? "  ·  单路试转" : "  ·  只读检查");
        details.Text = "正在检查接口和读数…";
        Interlocked.Exchange(ref lastBeat, clock.ElapsedMilliseconds);
        // The worker owns release. Closing the form or stalling its message pump
        // requests cancellation but never terminates the thread.
        var worker = new Thread(delegate()
        {
            bool ok = false;
            string summary;
            try
            {
                var result = Probe.Run(demo, channel, pulse, Cancelled, delegate(string message)
                {
                    BeginInvoke((Action)delegate
                    {
                        if (message.StartsWith(Probe.RecoveryLabel, StringComparison.Ordinal))
                            stage.Text = header.Text + "  ·  " + Probe.RecoveryLabel;
                        details.Text = message;
                    });
                });
                ok = result.Ok;
                summary = result.Summary;
            }
            catch (Exception ex)
            {
                summary = "验证异常（" + ex.GetType().Name + "）。";
                if (pulse && !demo) summary += "无法确认恢复，请重启并检查 BIOS。";
            }
            BeginInvoke((Action)delegate { Finish(channel, pulse, ok, summary); });
        });
        worker.IsBackground = false;
        worker.Start();
    }

    private void Finish(int channel, bool pulse, bool ok, string summary)
    {
        busy = false;
        stop.Enabled = false;
        header.Enabled = check.Enabled = close.Enabled = true;
        details.Text = summary;
        if (ok && !pulse && !Cancelled() && channel == SelectedHeader)
        {
            checkedHeader = channel;
            validUntil = clock.ElapsedMilliseconds + LifetimeMs;
            consent.Enabled = true;
            stage.Text = header.Text + "  ·  检查通过";
            Tick();
        }
        else
        {
            stage.Text = header.Text + (interrupted ? "  ·  已中止" : !ok ? "  ·  未通过" : "  ·  验证结束");
            expiry.Text = "需重新检查";
        }
    }

    private bool Cancelled()
    {
        return interrupted || clock.ElapsedMilliseconds - Interlocked.Read(ref lastBeat) > HeartbeatMs;
    }

    private void Interrupt()
    {
        interrupted = true;
        Disarm();
        if (busy)
        {
            stage.Text = "正在停止并等待释放，请勿强制退出";
            stop.Enabled = false;
        }
        else
        {
            stage.Text = "检查已失效";
            details.Text = "上次检查已过期或会话被中断。请重新点击「只读检查」。";
        }
    }

    private void Tick()
    {
        if ((busy || checkedHeader != 0) && (Cancelled() || (busy && !demo && ActiveForm != this)))
            Interrupt();
        Interlocked.Exchange(ref lastBeat, clock.ElapsedMilliseconds);
        if (checkedHeader == 0) return;
        long remaining = validUntil - clock.ElapsedMilliseconds;
        if (remaining <= 0) Interrupt();
        else expiry.Text = "有效期  " + ((remaining + 999) / 1000) + " 秒";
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
        if (busy)
        {
            Interrupt();
            e.Cancel = true;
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
