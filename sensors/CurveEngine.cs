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
    internal const string RunningLabel = "持续调速  ·  ";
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

    private static FanState ConfirmCommand(ProbeChannel fan, int target)
    {
        var state = fan.Inspect();
        state.Feedback.Check(true);
        if (!state.Manual || Math.Abs(state.Command / 2.55 - target) > 2)
            throw new InvalidOperationException(String.Format(
                "模式或指令已变化。目标 {0}%  ·  回读 {1} {2:0}%  ·  实测 {3}%",
                target, Mode(state), state.Command / 2.55, state.Feedback.Duty));
        return state;
    }

    private static Exception Mismatch(int target, int actual)
    {
        return new InvalidOperationException(String.Format(
            "输出未跟随指令。目标 {0}%  ·  实测 {1}%，请检查调速冲突。", target, actual));
    }

    // Only a single transition from the last known output can be pending.
    // Read-only retries never repeat a write or advance the Rust regulator.
    private static FanReading Feedback(ProbeChannel fan, int target, int prior, bool inspect, Func<bool> cancelled)
    {
        var r = fan.Read();
        r.Check(true);
        float cpu = r.Cpu, board = r.Board;
        if (Math.Abs(r.Duty - target) > 3)
        {
            if (prior == target || Math.Abs(r.Duty - prior) > 3) throw Mismatch(target, r.Duty);
            fan.CheckExclusive();
            var pending = ConfirmCommand(fan, target).Feedback;
            if (Math.Abs(pending.Duty - target) > 3 && Math.Abs(pending.Duty - prior) > 3)
                throw Mismatch(target, pending.Duty);
            cpu = Math.Max(cpu, pending.Cpu);
            board = Math.Max(board, pending.Board);
            long deadline = fan.Now + 750;
            while (Math.Abs(r.Duty - target) > 3)
            {
                if (cancelled()) return r;
                if (Math.Abs(r.Duty - prior) > 3 || fan.Now >= deadline) throw Mismatch(target, r.Duty);
                int remaining = (int)(deadline - fan.Now);
                if (remaining <= 0) throw Mismatch(target, r.Duty);
                fan.Wait(Math.Min(150, remaining));
                if (cancelled()) return r;
                fan.CheckExclusive();
                r = fan.Read();
                r.Check(true);
                cpu = Math.Max(cpu, r.Cpu);
                board = Math.Max(board, r.Board);
            }
            inspect = true;
        }
        if (inspect)
        {
            var report = ConfirmCommand(fan, target).Feedback;
            if (Math.Abs(report.Duty - target) > 3) throw Mismatch(target, report.Duty);
            if (!Probe.Settled(r, report) || Math.Abs(report.Cpu - r.Cpu) > 10 ||
                Math.Abs(report.Board - r.Board) > 5)
                throw new InvalidOperationException("主板转速或温度与独立回读不一致。");
            r = report;
        }
        return new FanReading(r.Rpm, r.Duty, Math.Max(cpu, r.Cpu), Math.Max(board, r.Board));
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
        try
        {
            try
            {
                int last = 100, prior = original.Feedback.Duty;
                fan.Pulse100();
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
                    var r = Feedback(fan, last, prior, tick == 1 || tick % 5 == 0, cancelled);
                    awaitingOutput = false;
                    if (cancelled()) break;
                    long elapsed = now - began;
                    Estimate e = Ask(false, elapsed, r, floor, last);
                    fan.CheckExclusive();
                    if (cancelled()) break;
                    if (fan.Now - now > 1500) throw new TimeoutException("读数或曲线响应过期。");
                    prior = last;
                    if (e.Target != last)
                    {
                        fan.Apply(e.Target);
                        if (fan.Now - now > 2000) throw new TimeoutException("调速指令响应超时。");
                        // Give the board a full sample interval after the write.
                        previous = fan.Now;
                    }
                    last = e.Target;
                    progress(String.Format(RunningLabel + "{0} 秒  ·  {1} RPM  ·  实测 {2}%\r\n"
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
        catch (Exception ex)
        {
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
        private int previousDuty;
        private bool active;
        private long delay;
        private long changed;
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
        internal override void Pulse100() { Set(true, 100); }
        internal override void Apply(int value) { Set(true, value); }
        internal override void Release() { Set(false, 26); }
        internal override FanState Inspect()
        {
            int command = active && previousDuty == 26 && duty == 100 && Now - changed < 450 ? previousDuty : duty;
            return new FanState(true, (int)Math.Round(command * 2.55), Read());
        }
        internal override FanReading Read()
        {
            int output = Now - changed < delay ? previousDuty : duty;
            return new FanReading((int)Rpm(), output, active ? 53 + (int)(16 * Math.Sin(Now / 3900.0)) : 52, 42);
        }
    }
}
