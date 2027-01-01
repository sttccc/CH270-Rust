// A short, attended SYS_FAN pulse. The only output request is full speed,
// so a hard kill cannot strand a fan at a deliberately reduced duty.
using System;
using System.Diagnostics;
using System.Threading;

// Only the integrated controller reports verified outcomes. Unknown paths
// must never imply that the board was untouched or successfully restored.
internal enum FanRecovery { Uncertain, Untouched, Restored }

internal sealed class ProbeResult
{
    internal readonly bool Ok;
    internal readonly string Summary;
    internal readonly FanRecovery Recovery;
    internal ProbeResult(bool ok, string text, FanRecovery recovery=FanRecovery.Uncertain)
    {
        Ok=ok;
        Summary=text;
        Recovery=recovery;
    }
}

internal struct FanReading
{
    internal readonly int Rpm, Duty;
    internal readonly float Cpu, Board;

    internal FanReading(int rpm, int duty, float cpu, float board)
    {
        Rpm = rpm; Duty = duty; Cpu = cpu; Board = board;
    }

    internal void Check(bool monitoring = false)
    {
        if (Rpm < 200 || Rpm > 6500 || Duty <= 0 || Duty > 100)
            throw new InvalidOperationException("转速或占空比异常，请检查接线和测转速反馈。");
        if (!(Cpu >= 5 && Cpu <= 110 && Board >= 5 && Board <= 90) || (!monitoring && (Cpu >= 80 || Board >= 65)))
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
    // One deadline for an entire control sample, including all reads, the
    // Rust exchange and permission to start a write. Never carry it into release.
    internal const int SampleMs = 1500;
    internal long AccessUntil { get; private set; }
    internal Func<bool> StopRequested { get; private set; }
    internal int LongestBusWait { get; set; }
    internal void LimitAccess(long until, Func<bool> stop)
    {
        AccessUntil = until;
        StopRequested = stop;
    }
    internal void ClearLimit()
    {
        AccessUntil = 0;
        StopRequested = null;
    }
    internal virtual void CheckExclusive() {}
    internal virtual bool MsiBackground { get { return false; } }
    internal abstract FanState Inspect();
    internal abstract FanReading Read();
    internal abstract void Pulse100(Func<bool> cancelled);
    // Only the multi-channel bank supports a cold start at a verified duty.
    internal virtual void BeginDirect(int duty, Func<bool> cancelled) { throw new NotSupportedException(); }
    internal virtual void Apply(int duty, Func<bool> cancelled) { throw new NotSupportedException(); }
    internal abstract void Release();
    public virtual void Dispose() {}
}

internal static class Probe
{
    internal const int Duration = 3000;
    internal const int RecoveryMs = 15000;
    internal const string RecoveryLabel = "正在核对恢复";
    internal const string Warning = "无法核实自动模式恢复。请停止测试，检查转速，必要时重启并核对 BIOS。";

    internal static ProbeResult Run(bool demo, int header, bool pulse, Func<bool> cancelled, Action<string> progress)
    {
        if (header < 1 || header == 3 || header > 4) return new ProbeResult(false, "请先选择已连接的机箱风扇接口。");
        try
        {
            if (cancelled()) return new ProbeResult(false, "已取消。");
            using (var channel = demo ? (ProbeChannel)new SimulatedChannel(header) : new ProbeBoard(header))
                return Execute(channel, pulse, cancelled, progress);
        }
        catch (Exception e)
        {
            return new ProbeResult(false, e.Message);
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

    internal static FanState Baseline(ProbeChannel channel, bool allowManual, Func<bool> cancelled, Action<string> progress)
    {
        Check(cancelled);
        channel.CheckExclusive();
        progress("正在核对主板、接口模式、温度和转速…");
        long start = channel.Now;
        var first = Sample(channel);
        channel.Wait(400);
        var baseline = Sample(channel);
        if (baseline.Duty > 90 || first.Duty > 90)
            throw new InvalidOperationException("当前输出已接近满速，无法区分试转响应。");
        if (Math.Abs(first.Duty - baseline.Duty) > 5 ||
            Math.Abs(first.Rpm - baseline.Rpm) > Math.Max(100, baseline.Rpm / 8))
            throw new InvalidOperationException("转速或输出波动较大，请等负载稳定后再试。");
        Check(cancelled);
        // Update() may silently keep stale values if the ISA bus was busy.
        // Require a second, fresh source of feedback just before the pulse.
        var state = channel.Inspect();
        state.Feedback.Check();
        if (state.Manual && !allowManual) throw new InvalidOperationException("接口已处于手动模式，无法确认当前控制者。");
        if (!Settled(baseline, state.Feedback) || state.Feedback.Duty > 90)
            throw new InvalidOperationException("报告与采样不一致，请稍后再检查。");
        channel.CheckExclusive();
        Check(cancelled);
        if (channel.Now - start > 2000) throw new TimeoutException("采样超时，读数已过期。");
        if (state.Manual && (Math.Abs(state.Command / 2.55 - baseline.Duty) > 2 ||
            Math.Abs(state.Command / 2.55 - state.Feedback.Duty) > 2))
            throw new InvalidOperationException("手动指令与实际输出不一致。");
        return state;
    }

    // The original short-pulse entry point still requires automatic mode.
    internal static ProbeResult Execute(ProbeChannel channel, bool pulse, Func<bool> cancelled, Action<string> progress)
    {
        FanState state;
        try
        {
            state = Baseline(channel, false, cancelled, progress);
            if (!pulse) return new ProbeResult(true, "只读检查通过，当前为自动模式。\r\n" + state.Feedback);
        }
        catch (Exception e) { return new ProbeResult(false, "未调速。 " + e.Message); }
        return Pulse(channel, state, cancelled, progress);
    }

    // Some boards update the tachometer several seconds after PWM feedback.
    // Only the supervised manual panel opts in. No signal can qualify without
    // sustained full duty during the original pulse and verified restoration.
    private sealed class DelayedTach
    {
        private readonly FanReading baseline;
        private int first;
        private bool returned, invalid, changed;
        internal const int WindowMs = 3000;
        internal int Peak {get;private set;}
        internal long PeakMs {get;private set;}
        internal bool Verified {get{return returned && !invalid && changed;}}
        internal DelayedTach(FanReading baseline) { this.baseline=baseline; }

        internal void Observe(FanReading value, long elapsed)
        {
            // One falling edge only. Never attribute another controller's
            // intermediate output or a subsequent full pulse to this trial.
            if(Math.Abs(value.Duty-baseline.Duty)<=3) returned=true;
            else if(returned || value.Duty<98 || elapsed>1500) invalid=true;
            if(invalid || elapsed>WindowMs)return;
            if(value.Rpm < baseline.Rpm+Math.Max(150,baseline.Rpm/5))
            {
                first=0;
                return;
            }
            if(first==0)first=value.Rpm;
            else if(Math.Abs(value.Rpm-first)>=Math.Max(50,baseline.Rpm/20))changed=true;
            if(value.Rpm>Peak){Peak=value.Rpm;PeakMs=elapsed;}
        }
    }

    internal static ProbeResult Pulse(ProbeChannel channel, FanState state, Func<bool> cancelled,
        Action<string> progress, bool observeLag=false)
    {
        if (cancelled()) return new ProbeResult(false, "已取消，未调速。");
        var baseline = state.Feedback;
        string issue = null;
        bool released = false;
        int peak = 0, highestDuty = 0, fullCount = 0;
        long lastSampleMs = 0, firstFullMs = 0;
        int rise = baseline.Rpm + Math.Max(100, baseline.Rpm / 10);
        bool quietStart = true;
        long began = channel.Now;
        try
        {
            try
            {
                // Even an exception from the initial request may follow a partial write.
                channel.Pulse100(cancelled);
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
                        lastSampleMs = channel.Now - began;
                        highestDuty = Math.Max(highestDuty, current.Duty);
                        // A late first feedback frame may still show the untouched
                        // baseline. Observe within the ORIGINAL 3 s only. Never
                        // reissue full speed, and never accept a lost transition.
                        if (current.Duty < 98 && (peak > 0 ||
                            (lastSampleMs >= 1200 && Math.Abs(current.Duty - baseline.Duty) > 3)))
                            throw new InvalidOperationException(String.Format(
                                "试转输出异常，目标 100%，实测 {0}%。已中止。", current.Duty));
                        if (current.Duty >= 98)
                        {
                            if (fullCount++ == 0) firstFullMs = lastSampleMs;
                            peak = Math.Max(peak, current.Rpm);
                        }
                        else if (current.Rpm >= rise || Math.Abs(current.Duty-baseline.Duty)>3) quietStart=false;
                        progress(String.Format("试转中  ·  {0:0.0} / 3 秒  ·  {1}\r\n{2}", lastSampleMs / 1000.0,
                            peak > 0 ? "已收到满速反馈" : "等待满速反馈", current));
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
        bool restored = false, consistent = false, stable = false;
        bool response = peak >= rise;
        var lag = observeLag && !response && quietStart && released && issue==null && !cancelled() &&
            fullCount>=3 && lastSampleMs-firstFullMs>=800 ? new DelayedTach(baseline) : null;
        FanReading? end = null;
        try
        {
            stable = ObserveRecovery(channel, state, false, progress, out end, lag);
        }
        catch (Exception e) { issue = issue ?? e.Message; }

        try
        {
            // Inspect even after a failed sensor update or a cancelled pulse.
            var after = channel.Inspect();
            after.Feedback.Check();
            restored = after.Command == state.Command && after.Manual == state.Manual;
            consistent = end.HasValue && Settled(after.Feedback, end.Value) &&
                (!after.Manual || Math.Abs(after.Command / 2.55 - after.Feedback.Duty) <= 2);
            if (!consistent) issue = issue ?? "释放后的报告与读数不一致，请检查转速。";
            end = after.Feedback;
        }
        catch (Exception e) { issue = issue ?? e.Message; }

        bool settled = stable && consistent && end.HasValue && Settled(baseline, end.Value);
        bool verified = released && restored && settled;
        if(lag!=null && cancelled())issue=issue??"验证已停止。";
        bool delayed = lag!=null && lag.Verified && verified && issue==null;
        response |= delayed;
        string mode = state.Manual ? "手动" : "自动";
        string evidence = lastSampleMs == 0 ? "没有有效样本" : String.Format("末次采样 {0:0.0} 秒  ·  最高 {1}%  ·  {2}",
            lastSampleMs / 1000.0, highestDuty, peak == 0 ? "未观察到满速反馈" : peak + " RPM 峰值");
        if(delayed)
            evidence=String.Format("输出 {0}%  ·  释放后 {1:0.0} 秒读到 {2} RPM 延迟峰值",
                highestDuty,lag.PeakMs/1000.0,lag.Peak);
        string summary = String.Format("试转前   {0} RPM   ·   {1}%\r\n{5}   {2}\r\n释放后   {3}\r\n{4}",
            baseline.Rpm, baseline.Duty, evidence,
            end.HasValue ? end.Value.Rpm + " RPM   ·   " + end.Value.Duty + "%" : "未取得反馈",
            !released || !restored ? Warning.Replace("自动", mode) : settled ? mode + "模式与原指令已回读，转速已回落到基线附近。"
                : mode + "模式与原指令已回读，转速或输出未确认稳定，请核实。", delayed?"试转反馈":"试转中");
        if (issue != null) summary += "\r\n" + issue;
        else if (peak == 0) summary += "\r\n未确认满速指令生效，不能接管。请勿连续试转。";
        else if (!response) summary += "\r\n未观察到明确的转速上升，请核对接口。";
        return new ProbeResult(verified && response && issue == null, summary);
    }

    // Only called after Release. A tachometer can still report rising RPM
    // several seconds after PWM has returned to the initial value.
    internal static bool ObserveRecovery(ProbeChannel channel, FanState original, bool monitoring,
        Action<string> progress, out FanReading? last)
    {
        return ObserveRecovery(channel, original, monitoring, progress, out last, null);
    }

    private static bool ObserveRecovery(ProbeChannel channel, FanState original, bool monitoring,
        Action<string> progress, out FanReading? last, DelayedTach lag)
    {
        last = null;
        long start = channel.Now;
        int consecutive = 0;
        while (channel.Now - start <= RecoveryMs)
        {
            var sample = channel.Read();
            sample.Check(monitoring);
            last = sample;
            long elapsed = channel.Now - start;
            if (elapsed > RecoveryMs) break;
            if(lag!=null)lag.Observe(sample,elapsed);
            bool matches = Settled(original.Feedback, sample) &&
                (!original.Manual || Math.Abs(original.Command / 2.55 - sample.Duty) <= 2);
            consecutive = matches ? consecutive + 1 : 0;
            if (consecutive >= 2 && (lag==null || elapsed>=DelayedTach.WindowMs)) return true;
            progress(String.Format("{0}  ·  {1:0.0} / 15 秒  ·  只读\r\n原转速 {2} RPM  ·  原输出 {3}%\r\n当前 {4}",
                RecoveryLabel, elapsed / 1000.0, original.Feedback.Rpm, original.Feedback.Duty, sample));
            if (channel.Now - start + 500 > RecoveryMs) break;
            channel.Wait(500);
        }
        return false;
    }

    internal static bool Settled(FanReading before, FanReading after)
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
    internal override void Pulse100(Func<bool> cancelled) { changed = Now; manual = true; }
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
