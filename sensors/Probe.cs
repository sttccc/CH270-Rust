// A short, attended SYS_FAN pulse. The only output request is full speed,
// so a hard kill cannot strand a fan at a deliberately reduced duty.
using System;
using System.Diagnostics;
using System.Threading;

internal sealed class ProbeResult
{
    internal readonly bool Ok;
    internal readonly string Summary;
    internal ProbeResult(bool ok, string text) { Ok = ok; Summary = text; }
}

internal struct FanReading
{
    internal readonly int Rpm, Duty;
    internal readonly float Cpu, Board;

    internal FanReading(int rpm, int duty, float cpu, float board)
    {
        Rpm = rpm; Duty = duty; Cpu = cpu; Board = board;
    }

    internal void Check()
    {
        if (Rpm < 200 || Rpm > 6500 || Duty <= 0 || Duty > 100)
            throw new InvalidOperationException("转速或占空比异常，请检查接线和测转速反馈。");
        if (!(Cpu >= 5 && Cpu < 80 && Board >= 5 && Board < 65))
            throw new InvalidOperationException("主板上报的 CPU 或系统温度过高或缺失。");
    }

    public override string ToString()
    {
        return String.Format("{0} RPM  ·  {1}%  ·  CPU {2:0} °C  /  系统 {3:0} °C", Rpm, Duty, Cpu, Board);
    }
}

internal struct FanState
{
    internal readonly bool Manual;
    internal readonly int Command;
    internal readonly FanReading Feedback;
    internal FanState(bool manual, int command, FanReading feedback)
    {
        Manual = manual; Command = command; Feedback = feedback;
    }
}

// One owner, one thread. No hardware I/O in the UI timer or the telemetry worker.
internal abstract class ProbeChannel : IDisposable
{
    private readonly Stopwatch clock = Stopwatch.StartNew();
    internal virtual long Now { get { return clock.ElapsedMilliseconds; } }
    internal virtual void Wait(int ms) { Thread.Sleep(ms); }
    internal virtual void CheckExclusive() {}
    internal abstract FanState Inspect();
    internal abstract FanReading Read();
    internal abstract void Pulse100();
    internal abstract void Release();
    public virtual void Dispose() {}
}

internal static class Probe
{
    internal const int Duration = 3000;
    internal const string Warning = "无法核实自动模式恢复。请停止测试，检查转速，必要时重启并核对 BIOS。";

    internal static ProbeResult Run(bool demo, int header, bool pulse, Func<bool> cancelled, Action<string> progress)
    {
        if (header < 1 || header > 4) return new ProbeResult(false, "请先选择机箱风扇接口。");
        try
        {
            if (cancelled()) return new ProbeResult(false, "已取消。");
            using (var channel = demo ? (ProbeChannel)new SimulatedChannel(header) : new ProbeBoard(header))
                return Execute(channel, pulse, cancelled, progress);
        }
        catch (Exception e)
        {
            return new ProbeResult(false, e.Message + (pulse ? "\r\n" + Warning : ""));
        }
    }

    private static void Check(Func<bool> cancelled)
    {
        if (cancelled()) throw new OperationCanceledException("验证已停止。");
    }

    private static FanReading Sample(ProbeChannel channel)
    {
        var reading = channel.Read();
        reading.Check();
        return reading;
    }

    // All gates are checked again in the very session that would write.
    internal static ProbeResult Execute(ProbeChannel channel, bool pulse, Func<bool> cancelled, Action<string> progress)
    {
        FanState state;
        FanReading baseline;
        try
        {
            Check(cancelled);
            channel.CheckExclusive();
            progress("正在核对主板、自动模式、温度和转速…");
            long start = channel.Now;
            var first = Sample(channel);
            channel.Wait(400);
            baseline = Sample(channel);
            if (baseline.Duty > 90 || first.Duty > 90)
                throw new InvalidOperationException("当前输出已接近满速，无法区分试转响应。");
            if (Math.Abs(first.Duty - baseline.Duty) > 5 ||
                Math.Abs(first.Rpm - baseline.Rpm) > Math.Max(100, baseline.Rpm / 8))
                throw new InvalidOperationException("转速或输出波动较大，请等负载稳定后再试。");
            Check(cancelled);
            // Update() may silently keep stale values if the ISA bus was busy.
            // Require a second, fresh source of feedback just before the pulse.
            state = channel.Inspect();
            if (state.Manual) throw new InvalidOperationException("接口已处于手动模式，无法确认当前控制者。");
            if (!Settled(baseline, state.Feedback) || state.Feedback.Duty > 90)
                throw new InvalidOperationException("报告与采样不一致，请稍后再检查。");
            channel.CheckExclusive();
            Check(cancelled);
            if (channel.Now - start > 2000) throw new TimeoutException("采样超时，读数已过期。");
            if (!pulse) return new ProbeResult(true, "只读检查通过，当前为自动模式。\r\n" + baseline);
        }
        catch (Exception e) { return new ProbeResult(false, "未调速。 " + e.Message); }

        string issue = null;
        bool released = false;
        int peak = 0;
        long began = channel.Now;
        try
        {
            try
            {
                // Even an exception from the initial request may follow a partial write.
                channel.Pulse100();
                long last = began;
                while (true)
                {
                    Check(cancelled);
                    long now = channel.Now;
                    if (now - last > 1200) throw new TimeoutException("调速或采样超时。");
                    if (now - began >= Duration) break;
                    if (now - last >= 400)
                    {
                        last = now;
                        channel.CheckExclusive();
                        Check(cancelled);
                        if (channel.Now - began >= Duration) break;
                        var current = Sample(channel);
                        if (channel.Now - last > 800) throw new TimeoutException("反馈超时。");
                        if (now - began >= 1200 && current.Duty < 98)
                            throw new InvalidOperationException("输出未跟随目标，可能存在其他控制者。");
                        if (current.Duty >= 98) peak = Math.Max(peak, current.Rpm);
                        progress(String.Format("试转中  ·  {0:0.0} 秒\r\n{1}", (now - began) / 1000.0, current));
                    }
                    int wait = (int)Math.Min(50, began + Duration - channel.Now);
                    if (wait > 0) channel.Wait(wait);
                }
            }
            finally
            {
                channel.Release();
                released = true;
            }
        }
        catch (Exception e) { issue = e.Message; }

        // Do not infer firmware ownership from the library's local ControlMode.
        bool automatic = false, consistent = false;
        FanReading? end = null;
        try
        {
            for (int n = 0; n < 7; n++)
            {
                var sample = Sample(channel);
                end = sample;
                // Cancellation ends the pulse immediately. Keep observing the
                // released fan for a bounded coast-down even after a stop.
                if (Settled(baseline, sample) || n == 6) break;
                progress("已请求恢复，等待转速回落…\r\n" + sample);
                channel.Wait(500);
            }
        }
        catch (Exception e) { issue = issue ?? e.Message; }

        try
        {
            // Inspect even after a failed sensor update or a cancelled pulse.
            var after = channel.Inspect();
            automatic = after.Command == state.Command && !after.Manual;
            consistent = end.HasValue && Settled(after.Feedback, end.Value);
            if (!consistent) issue = issue ?? "释放后的报告与读数不一致，请检查转速。";
            end = after.Feedback;
        }
        catch (Exception e) { issue = issue ?? e.Message; }

        bool response = peak >= baseline.Rpm + Math.Max(100, baseline.Rpm / 10);
        bool settled = consistent && end.HasValue && Settled(baseline, end.Value);
        bool verified = released && automatic && settled;
        string summary = String.Format("试转前   {0} RPM   ·   {1}%\r\n试转中   {2}\r\n释放后   {3}\r\n{4}",
            baseline.Rpm, baseline.Duty, peak == 0 ? "未观察到满速反馈" : peak + " RPM 峰值",
            end.HasValue ? end.Value.Rpm + " RPM   ·   " + end.Value.Duty + "%" : "未取得反馈",
            !released || !automatic ? Warning : settled ? "自动模式与原指令已回读，转速已回落到基线附近。"
                : "自动模式与原指令已回读，转速或输出尚未回到基线附近，请核实。");
        if (issue != null) summary += "\r\n" + issue;
        else if (!response) summary += "\r\n未观察到明确的转速上升，请核对接口。";
        return new ProbeResult(verified && response && issue == null, summary);
    }

    private static bool Settled(FanReading before, FanReading after)
    {
        return Math.Abs(before.Duty - after.Duty) <= 8 &&
               Math.Abs(before.Rpm - after.Rpm) <= Math.Max(120, before.Rpm / 6);
    }
}

// No driver, registry, child collector or hardware objects in this path.
internal sealed class SimulatedChannel : ProbeChannel
{
    private readonly int idle;
    private bool manual;
    private long changed;
    private double releaseSpeed;
    internal SimulatedChannel(int header) { idle = 800 + header * 70; }
    internal override FanState Inspect() { return new FanState(manual, manual ? 255 : 0, Read()); }
    internal override void Pulse100() { changed = Now; manual = true; }
    internal override void Release()
    {
        long now = Now;
        releaseSpeed = Math.Min(1.0, (now - changed) / 1600.0);
        changed = now;
        manual = false;
    }
    internal override FanReading Read()
    {
        double t = Math.Min(1.0, (Now - changed) / 1600.0);
        double speed = manual ? t : releaseSpeed * (1 - t);
        return new FanReading(idle + (int)(speed * 850), manual ? 100 : 32, 46, 34);
    }
}
