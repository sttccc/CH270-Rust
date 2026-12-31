// One attended session on a single worker. Rust governs the requested duty.
// The dialog owns confirmation, the helper owns every change and release.
using System;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading.Tasks;

internal sealed class CurvePipe
{
    private readonly StreamReader input = new StreamReader(Console.OpenStandardInput(), Encoding.ASCII, false);
    private readonly StreamWriter output = new StreamWriter(Console.OpenStandardOutput(), Encoding.ASCII) { AutoFlush = true };
    private bool broken;
    private readonly int maxReply;
    internal CurvePipe(int maxReply = 64) { this.maxReply = maxReply; }

    internal static string ReadReply(TextReader reader,int limit)
    {
        var line=new StringBuilder();
        while(true)
        {
            int c=reader.Read();
            if(c=='\n' || (c=='\r' && reader.Read()=='\n')) return line.ToString();
            if(c<32 || c>126 || line.Length>=limit)
                throw new InvalidDataException("调速消息过长、格式错误或未完整接收。");
            line.Append((char)c);
        }
    }

    internal string Exchange(string request)
    {
        const string error = "与调速程序的连接中断或超时。";
        if (broken) throw new IOException(error);
        // Bound both directions. A late reply must never be used for a later tick.
        broken = true;
        var read = Task.Run(delegate
        {
            if (request != null) output.WriteLine(request);
            return ReadReply(input,maxReply);
        });
        try
        {
            if (read.Wait(1500))
            {
                broken = false;
                return read.Result;
            }
        }
        catch (AggregateException) {}
        throw new IOException(error);
    }
}

internal sealed class CurveEngine : IDisposable
{
    private readonly bool demo, needsGpu;
    private readonly Func<ProbeChannel> open;
    private readonly Func<string, string> exchange;
    private ProbeChannel channel;
    private FanState? checkedState, testedState;
    private bool manual;
    private volatile int slider = 60;
    internal int Minimum { get; private set; }
    internal bool MsiBackground { get; private set; }
    internal Action<ControlSample> Running { get; set; }

    internal struct ControlSample
    {
        internal int Seconds, Rpm, Duty, Target;
        internal string Detail;
    }

    // UI events only replace a pending value. No writes, queue or profile edits.
    internal void SetSlider(int value)
    {
        if (value < 40 || value > 100) throw new ArgumentOutOfRangeException("value");
        slider = value;
    }

    private long expires;
    internal string Profile { get; private set; }
    internal bool Builtin { get; private set; }

    internal CurveEngine(bool demo) : this(demo, () => demo ? (ProbeChannel)new DemoFan() : new ProbeBoard(1, true),
                                           new CurvePipe().Exchange) {}

    internal CurveEngine(bool demo, Func<ProbeChannel> open, Func<string, string> exchange)
    {
        this.demo = demo;
        this.open = open;
        this.exchange = exchange;
        var header = exchange(null).Split(' ');
        int value;
        if (header.Length != 4 || header[0] != "curve2" || header[1] != (demo ? "demo" : "real") ||
            !Int32.TryParse(header[3], out value) || value < 0 || value > 100)
            throw new InvalidDataException("曲线窗口与调速会话不匹配。");
        switch (header[2])
        {
            case "fixed":
                if (value == 0) throw new InvalidDataException("固定值不能为零。");
                Profile = "固定 " + value + "%"; break;
            case "cpu": Profile = "CPU 曲线"; break;
            case "gpu": Profile = "GPU 曲线"; needsGpu = true; break;
            case "builtin":
                Builtin = true;
                Profile = "内置 · CPU 与 GPU 取高"; needsGpu = true; break;
            case "mix": Profile = "CPU 与 GPU 取高"; needsGpu = true; break;
            default: throw new InvalidDataException("未知的曲线方案。");
        }
    }

    private struct Estimate
    {
        internal int Target, Requested, Gpu;
        internal string GpuLabel { get { return Gpu < 0 ? "" : "  /  GPU " + (Gpu / 10.0).ToString("0.#") + " °C"; } }
    }

    private Estimate Ask(bool begin, long elapsed, FanReading r, int floor, int last)
    {
        int wanted = Math.Max(slider, floor);
        int simulated = demo && !manual ? 550 + (int)(150 * Math.Sin(elapsed / 5500.0)) : -1;
        string request = String.Format(CultureInfo.InvariantCulture, "{0} {1} {2} {3} {4}", begin ? "begin" : "tick",
            Math.Round(r.Cpu * 10), Math.Round(r.Board * 10), simulated, floor);
        if (manual) request = "manual-" + request + " " + wanted.ToString(CultureInfo.InvariantCulture);
        string line = exchange(request);
        if (line == "error gpu")
            throw new InvalidOperationException("无法取得 NVIDIA 显卡 0 的 NVML 温度，请检查驱动或在 F7 选择 CPU 曲线。");
        var a = line.Split(' ');
        Estimate e = new Estimate();
        if (a.Length != 4 || a[0] != "target" || !Int32.TryParse(a[1], out e.Target) ||
            !Int32.TryParse(a[2], out e.Requested) || !Int32.TryParse(a[3], out e.Gpu) ||
            e.Requested < 0 || e.Requested > 100 || e.Target < Math.Max(floor, e.Requested) ||
            e.Target < last - 5 || e.Target > 100 || (begin && e.Target != 100) ||
            (manual && e.Requested != wanted) ||
            (!manual && needsGpu ? (e.Gpu < 50 || e.Gpu > 1100) : e.Gpu != -1))
            throw new InvalidDataException("曲线计算或温度反馈无效。");
        if (r.Cpu >= 80 || r.Board >= 60 || e.Gpu >= 800) e.Target = 100;
        else if (manual && !begin && e.Target != Math.Max(Math.Max(floor, wanted), last - 5))
            throw new InvalidDataException("手动目标与保护范围不一致。");
        return e;
    }

    private static string Mode(FanState s) { return s.Manual ? "手动" : "自动"; }
    private static int Floor(FanState s)
    {
        int duty = s.Manual ? (int)Math.Ceiling(s.Command / 2.55) : 0;
        return Math.Max(40, Math.Max(duty, s.Feedback.Duty));
    }

    private static bool SameState(FanState a, FanState b)
    {
        return a.Manual == b.Manual && a.Command == b.Command && Probe.Settled(a.Feedback, b.Feedback)
            && Math.Abs(a.Feedback.Duty - b.Feedback.Duty) <= 3;
    }

    private enum Stage { Check, Test, Control }
    internal ProbeResult Check(Func<bool> cancelled, Action<string> progress, bool useSlider = false)
    {
        manual = useSlider;
        return Step(Stage.Check, cancelled, progress);
    }
    internal ProbeResult Test(Func<bool> cancelled, Action<string> progress, bool msiConfirmed = false)
    {
        return Step(Stage.Test, cancelled, progress, msiConfirmed);
    }
    internal ProbeResult Control(Func<bool> cancelled, Action<string> progress) { return Step(Stage.Control, cancelled, progress); }

    private ProbeResult Step(Stage stage, Func<bool> cancelled, Action<string> progress, bool msiConfirmed = false)
    {
        FanState? prior = stage == Stage.Test ? checkedState : testedState;
        checkedState = testedState = null;
        bool attempted = false;
        ProbeResult result;
        try
        {
            if (stage == Stage.Check) Reset();
            if (cancelled()) throw new OperationCanceledException("操作已停止。");
            if (stage != Stage.Check && (channel == null || !prior.HasValue || channel.Now >= expires))
                throw new InvalidOperationException("请重新完成只读检查和试转。");
            if (stage == Stage.Test && MsiBackground && !msiConfirmed)
                throw new InvalidOperationException("尚未确认 MSI 未调节 SYS_FAN1，请重新检查。");
            if (stage == Stage.Check) channel = open();
            result = ExecuteStep(stage, prior, cancelled, progress, ref attempted);
        }
        catch (Exception ex)
        {
            result = new ProbeResult(false, (attempted ? "请核实接口模式和转速。 " : "未调速。 ") + ex.Message);
        }
        // Keep the same hardware instance only across successful, attended
        // transitions. Never re-use it after a control run or any failure.
        if (!result.Ok || stage == Stage.Control || cancelled())
        {
            try { Reset(); }
            catch (Exception ex) { return new ProbeResult(false, result.Summary + "\r\n关闭通道失败。 " + ex.Message); }
        }
        return result;
    }

    private ProbeResult ExecuteStep(Stage stage, FanState? prior, Func<bool> cancelled,
        Action<string> progress, ref bool attempted)
    {
        var fan = channel;
        var state = Probe.Baseline(fan, true, cancelled, progress);
        if (stage != Stage.Check && fan.MsiBackground != MsiBackground)
            throw new InvalidOperationException("MSI 后台状态已变化，请重新检查。");
        if (prior.HasValue && !SameState(prior.Value, state))
            throw new InvalidOperationException("模式、指令或转速已变化，请重新检查。");
        int floor = Math.Max(Floor(state), Math.Max(Minimum, prior.HasValue ? Floor(prior.Value) : 40));
        long before = fan.Now;
        var latest = state.Feedback;
        if (stage != Stage.Check)
        {
            var fresh = fan.Inspect();
            fresh.Feedback.Check();
            if (!SameState(fresh, state) || (state.Manual && Math.Abs(fresh.Feedback.Duty - state.Command / 2.55) > 2))
                throw new InvalidOperationException("即将接管时读数已变化，请重新检查。");
            floor = Math.Max(floor, Floor(fresh));
            latest = fresh.Feedback;
        }
        var demand = Ask(true, 0, latest, floor, 100);
        fan.CheckExclusive();
        if (cancelled() || fan.Now - before > 1800 || (stage != Stage.Check && fan.Now >= expires))
            throw new OperationCanceledException("确认已中止或超时，请重新检查。");

        Minimum = floor;
        if (stage == Stage.Check)
        {
            checkedState = state;
            MsiBackground = fan.MsiBackground;
            expires = fan.Now + 60000;
            return new ProbeResult(true, "SYS_FAN1  ·  原模式 " + Mode(state) + "  ·  保护下限 " + floor + "%\r\n"
                + state.Feedback + demand.GpuLabel + (manual ? "\r\n手动设定 " : "\r\n曲线请求 ") + demand.Requested
                + "%  ·  接管从 100% 开始，逐步降速。"
                + (MsiBackground ? "\r\nMSI 后台在运行，须确认它未调节 SYS_FAN1。" : ""));
        }
        attempted = true;
        if (stage == Stage.Control) return Follow(fan, state, floor, cancelled, progress);
        var pulse = Probe.Pulse(fan, state, cancelled, progress);
        if (pulse.Ok && !cancelled())
        {
            testedState = state;
            expires = fan.Now + 60000;
        }
        return pulse;
    }

    private static FanState ConfirmCommand(ProbeChannel fan, int target, bool strict)
    {
        var state = fan.Inspect();
        state.Feedback.Check(true);
        // At one-percent slider increments, a previous command is not a
        // successful acknowledgement. The pinned library truncates 2.55 * duty.
        if (!state.Manual || (strict ? state.Command != ManualCommand(target)
                                     : Math.Abs(state.Command / 2.55 - target) > 2))
            throw new InvalidOperationException(String.Format(
                "模式或指令已变化。目标 {0}%  ·  回读 {1} {2:0}%  ·  实测 {3}%",
                target, Mode(state), state.Command / 2.55, state.Feedback.Duty));
        return state;
    }

    internal static byte ManualCommand(int duty)
    {
        float value = duty * 2.55f;
        return (byte)value;
    }

    private static Exception Mismatch(int target, int actual)
    {
        return new InvalidOperationException(String.Format(
            "输出未跟随指令。目标 {0}%  ·  实测 {1}%，请检查调速冲突。", target, actual));
    }

    // Only a single transition from the last known output can be pending.
    // Read-only retries never repeat a write or advance the Rust regulator.
    private static FanReading Feedback(ProbeChannel fan, int target, int prior, bool inspect, Func<bool> cancelled, bool strict)
    {
        int tolerance = strict ? 0 : 3;
        var r = fan.Read();
        r.Check(true);
        float cpu = r.Cpu, board = r.Board;
        if (Math.Abs(r.Duty - target) > tolerance)
        {
            if (prior == target || Math.Abs(r.Duty - prior) > tolerance) throw Mismatch(target, r.Duty);
            fan.CheckExclusive();
            var pending = ConfirmCommand(fan, target, strict).Feedback;
            if (Math.Abs(pending.Duty - target) > tolerance && Math.Abs(pending.Duty - prior) > tolerance)
                throw Mismatch(target, pending.Duty);
            cpu = Math.Max(cpu, pending.Cpu);
            board = Math.Max(board, pending.Board);
            long deadline = fan.Now + 750;
            while (Math.Abs(r.Duty - target) > tolerance)
            {
                if (cancelled()) return r;
                if (Math.Abs(r.Duty - prior) > tolerance || fan.Now >= deadline) throw Mismatch(target, r.Duty);
                int remaining = (int)(deadline - fan.Now);
                if (remaining <= 0) throw Mismatch(target, r.Duty);
                fan.Wait(Math.Min(150, remaining));
                if (cancelled()) return r;
                fan.CheckExclusive();
                r = fan.Read();
                r.Check(true);
                if (fan.Now > deadline) throw new TimeoutException("输出复查超时，未发送下一档指令。");
                cpu = Math.Max(cpu, r.Cpu);
                board = Math.Max(board, r.Board);
            }
            inspect = true;
        }
        if (inspect) r = CrossCheck(fan, r, target, strict);
        return new FanReading(r.Rpm, r.Duty, Math.Max(cpu, r.Cpu), Math.Max(board, r.Board));
    }

    private static FanReading CrossCheck(ProbeChannel fan, FanReading r, int target, bool strict)
    {
        var report = ConfirmCommand(fan, target, strict).Feedback;
        if (Math.Abs(report.Duty - target) > (strict ? 0 : 3)) throw Mismatch(target, report.Duty);
        if (!Probe.Settled(r, report) || Math.Abs(report.Cpu - r.Cpu) > 10 ||
            Math.Abs(report.Board - r.Board) > 5)
            throw new InvalidOperationException("主板转速或温度与独立回读不一致。");
        return new FanReading(report.Rpm, report.Duty, Math.Max(r.Cpu, report.Cpu), Math.Max(r.Board, report.Board));
    }

    // SetSoftware can return without the board accepting the command. Only
    // observe an unchanged baseline, never reissue the write or run the curve.
    private static void ConfirmStart(ProbeChannel fan, FanState original, long sent,
        Func<bool> cancelled, Action<string> progress)
    {
        const int interval = 250, window = 1750;
        for (int attempt = 0; !cancelled(); attempt++)
        {
            fan.CheckExclusive();
            if (cancelled()) return;
            if (fan.Now - sent > 2000) throw new TimeoutException("首条指令响应超时。");
            var state = fan.Inspect();
            state.Feedback.Check(true);
            long elapsed = fan.Now - sent;
            if (elapsed > 2000) throw new TimeoutException("首条指令回读超时。");
            bool unchanged = Math.Abs(state.Feedback.Duty - original.Feedback.Duty) <= 3;
            if (state.Manual && state.Command == 255)
            {
                if (!unchanged && state.Feedback.Duty < 97) throw Mismatch(100, state.Feedback.Duty);
                progress("首条满速指令已确认，等待独立核对实际输出…\r\n" + state.Feedback);
                return;
            }
            if (state.Manual != original.Manual || state.Command != original.Command || !unchanged)
                throw new InvalidOperationException(String.Format(
                    "接管时出现其他模式、指令或输出。目标 100%  ·  回读 {0} {1:0}%  ·  实测 {2}%",
                    Mode(state), state.Command / 2.55, state.Feedback.Duty));
            if (attempt >= window / interval || elapsed >= window)
                throw new InvalidOperationException(String.Format(
                    "未确认首条满速指令。{0} 毫秒内仍为原{1}指令 {2:0}%  ·  实测 {3}%  ·  未重复写入。",
                    elapsed, Mode(state), state.Command / 2.55, state.Feedback.Duty));
            progress("正在确认接管  ·  仍为原指令，只读复查中…\r\n" + state.Feedback);
            long next = sent + Math.Min(window, elapsed + interval);
            while (!cancelled())
            {
                long remaining = next - fan.Now;
                if (remaining <= 0) break;
                fan.Wait((int)Math.Min(50, remaining));
            }
        }
    }

    private ProbeResult Follow(ProbeChannel fan, FanState original, int floor, Func<bool> cancelled, Action<string> progress)
    {
        string issue = null;
        long began = fan.Now;
        bool released = false;
        bool awaitingOutput = false;
        FanReading? verified = null;
        int verifiedAt = 0;
        fan.LongestBusWait = 0;
        try
        {
            try
            {
                int last = 100, prior = original.Feedback.Duty;
                fan.Pulse100(cancelled);
                fan.LimitAccess(began + 2000, cancelled);
                ConfirmStart(fan, original, began, cancelled, progress);
                long previous = fan.Now;
                for (int tick = 1; !cancelled(); tick++)
                {
                    awaitingOutput = tick == 1;
                    long next = previous + 1000;
                    while (fan.Now < next && !cancelled()) fan.Wait(50);
                    if (cancelled()) break;
                    long now = fan.Now;
                    if (now - previous > 2000) throw new TimeoutException("调速采样间隔过长。");
                    previous = now;
                    fan.LimitAccess(now + ProbeChannel.SampleMs, cancelled);
                    bool strict = manual || MsiBackground;
                    bool inspect = tick == 1 || tick % 5 == 0 || (strict && prior != last);
                    var r = Feedback(fan, last, prior, inspect, cancelled, strict);
                    awaitingOutput = false;
                    if (cancelled()) break;
                    if (fan.Now >= fan.AccessUntil) throw new TimeoutException("采样已过期，未发送下一档指令。");
                    long elapsed = now - began;
                    Estimate e = Ask(false, elapsed, r, floor, last);
                    // A background monitor cannot prove exclusive ownership.
                    // Check the command again before a change when this tick
                    // would otherwise have read only the output percentage.
                    if (MsiBackground && e.Target != last && !inspect)
                    {
                        r = CrossCheck(fan, r, last, true);
                        // A newer hot reading must also reset the Rust slew limiter.
                        if ((r.Cpu >= 80 || r.Board >= 60) && e.Target < 100)
                            e = Ask(true, elapsed, r, floor, 100);
                    }
                    verified = r;
                    verifiedAt = (int)((fan.Now - began) / 1000);
                    fan.CheckExclusive();
                    if (cancelled()) break;
                    if (fan.Now >= fan.AccessUntil) throw new TimeoutException("读数或曲线响应过期。");
                    prior = last;
                    if (e.Target != last)
                    {
                        fan.Apply(e.Target, cancelled);
                        if (fan.Now - now > 2000) throw new TimeoutException("调速指令响应超时。");
                        // Give the board a full sample interval after the write.
                        previous = fan.Now;
                    }
                    last = e.Target;
                    var running = Running;
                    if (running != null)
                    {
                        bool hot = r.Cpu >= 80 || r.Board >= 60 || e.Gpu >= 800;
                        running(new ControlSample {
                            Seconds = (int)(elapsed / 1000), Rpm = r.Rpm, Duty = r.Duty, Target = last,
                            Detail = String.Format("CPU {0:0.#} °C  /  系统 {1:0.#} °C{2}  ·  {3}",
                                r.Cpu, r.Board, e.GpuLabel, hot ? "高温保护，满速" :
                                (manual ? "手动 " : "曲线 ") + e.Requested + "%  ·  下限 " + floor + "%")
                        });
                    }
                }
            }
            finally
            {
                fan.ClearLimit();
                fan.Release();
                released = true;
            }
        }
        catch (Exception ex)
        {
            if (!(ex is OperationCanceledException && released && cancelled()))
                issue = (awaitingOutput && released ? "首条指令曾确认，首次输出核对失败。 " : "") + ex.Message;
        }

        // Even on stop or a broken pipe, get independent evidence of restoration.
        FanReading? lastReading = null;
        bool stable = false;
        try
        {
            stable = Probe.ObserveRecovery(fan, original, true, progress, out lastReading);
        }
        catch (Exception ex) { issue = issue ?? ex.Message; }
        try
        {
            var after = fan.Inspect();
            after.Feedback.Check(true);
            if (released && original.Manual == after.Manual && original.Command == after.Command &&
                lastReading.HasValue && Probe.Settled(lastReading.Value, after.Feedback) && (!after.Manual || Math.Abs(after.Command / 2.55 - after.Feedback.Duty) <= 2))
            {
                if (!stable || !Probe.Settled(original.Feedback, after.Feedback))
                    return new ProbeResult(false, "原" + Mode(original) + "模式与指令已回读，转速或输出未确认稳定，请核实。\r\n"
                        + after.Feedback + (issue == null ? "" : "\r\n" + issue));
                string result = "已恢复原" + Mode(original) + "模式，原指令已回读。\r\n" + after.Feedback;
                if (verified.HasValue)
                    result += String.Format("\r\n末次核实  {0} 秒  ·  {1} RPM  ·  {2}%  ·  总线最长等待 {3} 毫秒",
                        verifiedAt, verified.Value.Rpm, verified.Value.Duty, fan.LongestBusWait);
                return new ProbeResult(issue == null, issue == null ? result : issue + "\r\n" + result);
            }
        }
        catch (Exception ex) { issue = issue ?? ex.Message; }
        return new ProbeResult(false, Probe.Warning.Replace("自动", Mode(original)) + "\r\n" + issue);
    }

    internal void Reset()
    {
        checkedState = testedState = null;
        MsiBackground = false;
        Minimum = 40;
        expires = 0;
        var previous = channel;
        channel = null;
        if (previous != null) previous.Dispose();
    }

    public void Dispose() { Reset(); }

    // A deterministic manual baseline, with visible changing load and rotor inertia.
    private sealed class DemoFan : ProbeChannel
    {
        private int duty = 26;
        private int previousDuty;
        private bool active;
        private long delay;
        private long changed, started;
        private double initial = 967;
        private double Rpm()
        {
            double goal = 967 + (duty - 26) * 12;
            // Exercise a coast-down longer than the old three-second window.
            double elapsed = Math.Max(0, Now - changed - delay);
            return initial + (goal - initial) * Math.Min(1.0, elapsed / (active ? 1500.0 : 6500.0));
        }
        private void Set(bool enabled, int value)
        {
            initial = Rpm();
            changed = Now;
            active = enabled;
            previousDuty = duty;
            delay = !active ? 0 : previousDuty == 26 && value == 100 ? 1450 :
                previousDuty == 90 && value == 85 ? 1250 : 0;
            duty = value;
        }
        internal override void Pulse100(Func<bool> cancelled)
        {
            // An operator may pause between steps. Anchor simulated load to
            // this activation, not the time they first opened the channel.
            started = Now;
            Set(true, 100);
        }
        internal override void Apply(int value, Func<bool> cancelled) { Set(true, value); }
        internal override void Release() { Set(false, 26); }
        internal override FanState Inspect()
        {
            int command = active && previousDuty == 26 && duty == 100 && Now - changed < 450 ? previousDuty : duty;
            return new FanState(true, (byte)(command * 2.55f), Read());
        }
        internal override FanReading Read()
        {
            int output = Now - changed < delay ? previousDuty : duty;
            return new FanReading((int)Rpm(), output, active ? 53 + (int)(16 * Math.Sin((Now - started) / 3900.0)) : 52, 42);
        }
    }
}
