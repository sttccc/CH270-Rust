// One foreground worker at a time. The Rust parent only estimates duty.
// The dialog owns confirmation, the helper owns every change and release.
using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading.Tasks;

internal sealed class CurvePipe
{
    private readonly StreamReader input = new StreamReader(Console.OpenStandardInput(), Encoding.ASCII);
    private readonly StreamWriter output = new StreamWriter(Console.OpenStandardOutput(), Encoding.ASCII) { AutoFlush = true };
    private bool broken;

    internal string Exchange(string request)
    {
        const string error = "与曲线窗口的连接中断或超时，请关闭后重开。";
        if (broken) throw new IOException(error);
        // Bound both directions. A late reply must never be used for a later tick.
        broken = true;
        var read = Task.Run(delegate
        {
            if (request != null) output.WriteLine(request);
            return input.ReadLine();
        });
        try
        {
            if (read.Wait(1500) && read.Result != null && read.Result.Length <= 64)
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
    private readonly Stopwatch clock = Stopwatch.StartNew();
    private FanState? checkedState, testedState;
    private long expires;
    internal string Profile { get; private set; }
    internal bool Builtin { get; private set; }

    internal CurveEngine(bool demo) : this(demo, () => demo ? (ProbeChannel)new DemoFan() : new ProbeBoard(1),
                                           new CurvePipe().Exchange) {}

    internal CurveEngine(bool demo, Func<ProbeChannel> open, Func<string, string> exchange)
    {
        this.demo = demo;
        this.open = open;
        this.exchange = exchange;
        var header = exchange(null).Split(' ');
        int value;
        if (header.Length != 4 || header[0] != "curve1" || header[1] != (demo ? "demo" : "real") ||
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
        int simulated = demo ? 550 + (int)(150 * Math.Sin(elapsed / 5500.0)) : -1;
        string request = String.Format(CultureInfo.InvariantCulture, "{0} {1} {2} {3} {4}", begin ? "begin" : "tick",
            Math.Round(r.Cpu * 10), Math.Round(r.Board * 10), simulated, floor);
        string line = exchange(request);
        if (line == "error gpu")
            throw new InvalidOperationException("无法取得 NVIDIA 显卡 0 的 NVML 温度，请检查驱动或在 F7 选择 CPU 曲线。");
        var a = line.Split(' ');
        Estimate e = new Estimate();
        if (a.Length != 4 || a[0] != "target" || !Int32.TryParse(a[1], out e.Target) ||
            !Int32.TryParse(a[2], out e.Requested) || !Int32.TryParse(a[3], out e.Gpu) ||
            e.Requested < 0 || e.Requested > 100 || e.Target < Math.Max(floor, e.Requested) ||
            e.Target < last - 5 || e.Target > 100 || (begin && e.Target != 100) ||
            (needsGpu ? (e.Gpu < 50 || e.Gpu > 1100) : e.Gpu != -1))
            throw new InvalidDataException("曲线计算或温度反馈无效。");
        if (r.Cpu >= 80 || r.Board >= 60 || e.Gpu >= 800) e.Target = 100;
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
    internal ProbeResult Check(Func<bool> cancelled, Action<string> progress) { return Step(Stage.Check, cancelled, progress); }
    internal ProbeResult Test(Func<bool> cancelled, Action<string> progress) { return Step(Stage.Test, cancelled, progress); }
    internal ProbeResult Control(Func<bool> cancelled, Action<string> progress) { return Step(Stage.Control, cancelled, progress); }

    private ProbeResult Step(Stage stage, Func<bool> cancelled, Action<string> progress)
    {
        FanState? prior = stage == Stage.Test ? checkedState : testedState;
        checkedState = testedState = null;
        bool attempted = false;
        try
        {
            if (cancelled()) throw new OperationCanceledException("操作已停止。");
            if (stage != Stage.Check && (!prior.HasValue || clock.ElapsedMilliseconds > expires))
                throw new InvalidOperationException("请重新完成只读检查和试转。");
            using (var fan = open())
            {
                var state = Probe.Baseline(fan, true, cancelled, progress);
                if (prior.HasValue && !SameState(prior.Value, state))
                    throw new InvalidOperationException("模式、指令或转速已变化，请重新检查。");
                int floor = Math.Max(Floor(state), prior.HasValue ? Floor(prior.Value) : 40);
                long before = fan.Now;
                var demand = Ask(true, 0, state.Feedback, floor, 100);
                if (stage != Stage.Check)
                {
                    var fresh = fan.Inspect();
                    fresh.Feedback.Check();
                    if (!SameState(fresh, state) || (state.Manual && Math.Abs(fresh.Feedback.Duty - state.Command / 2.55) > 2))
                        throw new InvalidOperationException("即将接管时读数已变化，请重新检查。");
                    floor = Math.Max(floor, Floor(fresh));
                }
                fan.CheckExclusive();
                if (cancelled() || fan.Now - before > 1800 || (stage != Stage.Check && clock.ElapsedMilliseconds > expires))
                    throw new OperationCanceledException("确认已中止或超时，请重新检查。");

                if (stage == Stage.Check)
                {
                    checkedState = state;
                    expires = clock.ElapsedMilliseconds + 60000;
                    return new ProbeResult(true, "SYS_FAN1  ·  原模式 " + Mode(state) + "  ·  保护下限 " + floor + "%\r\n"
                        + state.Feedback + demand.GpuLabel + "\r\n曲线请求 " + demand.Requested
                        + "%  ·  接管从 100% 开始，逐步降速。");
                }
                attempted = true;
                if (stage == Stage.Control) return Follow(fan, state, floor, cancelled, progress);
                var pulse = Probe.Pulse(fan, state, cancelled, progress);
                if (pulse.Ok && !cancelled())
                {
                    testedState = state;
                    expires = clock.ElapsedMilliseconds + 60000;
                }
                return pulse;
            }
        }
        catch (Exception ex)
        {
            return new ProbeResult(false, (attempted ? "请核实接口模式和转速。 " : "未调速。 ") + ex.Message);
        }
    }

    private ProbeResult Follow(ProbeChannel fan, FanState original, int floor, Func<bool> cancelled, Action<string> progress)
    {
        string issue = null;
        long began = fan.Now;
        bool released = false;
        try
        {
            try
            {
                int last = 100;
                long previous = began;
                fan.Pulse100();
                progress("正在接管  ·  等待满速反馈…\r\n" + original.Feedback);
                for (int tick = 1; !cancelled(); tick++)
                {
                    long next = previous + 1000;
                    while (fan.Now < next && !cancelled()) fan.Wait(50);
                    if (cancelled()) break;
                    long now = fan.Now;
                    if (now - previous > 2000) throw new TimeoutException("调速采样间隔过长。");
                    previous = now;
                    var r = fan.Read();
                    r.Check(true);
                    if (Math.Abs(r.Duty - last) > 3)
                        throw new InvalidOperationException("实际输出未跟随目标，请核查其他调速程序。");
                    if (tick == 1 || tick % 5 == 0)
                    {
                        var report = fan.Inspect();
                        report.Feedback.Check(true);
                        if (!report.Manual || Math.Abs(report.Command / 2.55 - last) > 2 ||
                            Math.Abs(report.Feedback.Duty - last) > 3 || !Probe.Settled(r, report.Feedback) ||
                            Math.Abs(report.Feedback.Cpu - r.Cpu) > 10 || Math.Abs(report.Feedback.Board - r.Board) > 5)
                            throw new InvalidOperationException("控制器模式、指令或转速已变化，已停止接管。");
                        r = new FanReading(report.Feedback.Rpm, report.Feedback.Duty,
                            Math.Max(r.Cpu, report.Feedback.Cpu), Math.Max(r.Board, report.Feedback.Board));
                    }
                    long elapsed = now - began;
                    Estimate e = Ask(false, elapsed, r, floor, last);
                    fan.CheckExclusive();
                    if (cancelled()) break;
                    if (fan.Now - now > 1500) throw new TimeoutException("读数或曲线响应过期。");
                    if (e.Target != last) fan.Apply(e.Target);
                    last = e.Target;
                    progress(String.Format("持续调速  ·  {0} 秒  ·  {1} RPM  ·  实测 {2}%\r\n"
                        + "CPU {3:0.#} °C  /  系统 {4:0.#} °C{5}\r\n曲线请求 {6}%  ·  保护下限 {7}%  ·  本次目标 {8}%",
                        elapsed / 1000, r.Rpm, r.Duty, r.Cpu, r.Board, e.GpuLabel, e.Requested, floor, last));
                }
            }
            finally
            {
                fan.Release();
                released = true;
            }
        }
        catch (Exception ex) { issue = ex.Message; }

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
                return new ProbeResult(issue == null, issue == null ? result : issue + "\r\n" + result);
            }
        }
        catch (Exception ex) { issue = issue ?? ex.Message; }
        return new ProbeResult(false, Probe.Warning.Replace("自动", Mode(original)) + "\r\n" + issue);
    }

    public void Dispose() { checkedState = testedState = null; }

    // A deterministic manual baseline, with visible changing load and rotor inertia.
    private sealed class DemoFan : ProbeChannel
    {
        private int duty = 26;
        private bool active;
        private long changed;
        private double initial = 967;
        private double Rpm()
        {
            double goal = 967 + (duty - 26) * 12;
            // Exercise a coast-down longer than the old three-second window.
            return initial + (goal - initial) * Math.Min(1.0, (Now - changed) / (active ? 1500.0 : 6500.0));
        }
        private void Set(bool enabled, int value)
        {
            initial = Rpm();
            changed = Now;
            active = enabled;
            duty = value;
        }
        internal override void Pulse100() { Set(true, 100); }
        internal override void Apply(int value) { Set(true, value); }
        internal override void Release() { Set(false, 26); }
        internal override FanState Inspect() { return new FanState(true, (int)Math.Round(duty * 2.55), Read()); }
        internal override FanReading Read()
        {
            return new FanReading((int)Rpm(), duty, active ? 53 + (int)(16 * Math.Sin(Now / 3900.0)) : 52, 42);
        }
    }
}
