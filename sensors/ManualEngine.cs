// Automatic curves and fixed outputs. All board calls, including restoration, are serialized on
// the same worker. Never open a second Computer to drive an additional fan.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;

internal sealed class ManualFrame
{
    internal readonly FanReading?[] Readings = new FanReading?[5];
    internal readonly FanState[] States = new FanState[4];
    internal readonly int[] Commands = new int[4];
    internal readonly int[] Demands = new int[4];
    internal readonly int[] Inputs = new int[4];
    internal readonly string[] Plans = new string[4];
    internal int Cpu, SystemTemp, Gpu=-1;
    internal int Seconds;
}

internal abstract class ManualBank : IDisposable
{
    internal const int Pump = 4;
    internal static readonly string[] Names = { "CPU_FAN", "SYS_FAN1", "SYS_FAN2", "SYS_FAN4", "PUMP_SYS" };
    internal static int Header(int slot)
    {
        switch (slot)
        {
            case 0: return 0;
            case 1: return 1;
            case 2: return 2;
            case 3: return 4;
            default: throw new ArgumentOutOfRangeException("slot");
        }
    }
    internal readonly int[] Slots;
    internal readonly ProbeChannel[] Channels = new ProbeChannel[4];
    internal ProbeChannel Clock { get { return Channels[Slots[0]]; } }
    internal ManualBank(int mask)
    {
        if (mask < 0 || mask > 15) throw new ArgumentOutOfRangeException("mask");
        Slots = Enumerable.Range(0, 4).Where(i => (mask & (1 << i)) != 0).ToArray();
    }
    internal abstract ManualFrame Sample(bool inspect);
    // A bad lane must not hide the feedback of its neighbours on shutdown.
    internal virtual ManualFrame SampleRecovery(string[] errors) { return Sample(true); }
    internal virtual void PrepareDirect(int[] duties) { throw new NotSupportedException(); }
    public abstract void Dispose();
}

// One independent history per header. Temperatures are tenths of a degree.
// Only advance when a new control sample is requested, never on feedback
// polls, inspection, or the initial readback after the direct write.
internal sealed class ManualResponseState
{
    private readonly int[] samples=new int[7], sorted=new int[7];
    private int cursor, reference, rising, falling;
    private string token;

    internal void Reset() { token=null; }

    internal int Step(ManualTarget plan,int cpu,int gpu,int last,out int input,out int demand)
    {
        bool reset=last==0 || token!=plan.Token;
        token=plan.Token;
        input=plan.Input(cpu,gpu);
        demand=plan.DemandAt(input);
        if (demand<0) return -1;
        if (!plan.Automatic) return Math.Max(demand,last-5);

        var config=plan.Response;
        int raw=demand;
        if (reset)
        {
            for (int j=0;j<config.Window;j++) samples[j]=input;
            cursor=rising=falling=0;
            reference=input;
        }
        else
        {
            samples[cursor]=input;
            cursor=(cursor+1)%config.Window;
            Array.Copy(samples,sorted,config.Window);
            Array.Sort(sorted,0,config.Window);
            int median=sorted[config.Window/2];
            if (Math.Abs(median-reference)>config.Band*10) reference=median;
        }
        input=reference;
        demand=plan.DemandAt(reference);
        if (last==0) return demand;

        // Count raw samples concurrently with the median window. A spike
        // that has ended must never produce a delayed speed increase.
        rising=raw>last ? Math.Min(config.Rise+1,rising+1) : 0;
        falling=raw<last ? Math.Min(config.Fall,falling+1) : 0;
        int output=last;
        if (demand>last && rising>config.Rise)
            output=Math.Min(Math.Min(raw,demand),last+config.Up);
        else if (demand<last && falling>=config.Fall)
            output=Math.Max(Math.Max(raw,demand),last-config.Down);
        return Math.Max(plan.Floor,output);
    }
}

internal sealed class ManualEngine : IDisposable
{
    private readonly Func<int,bool,ManualBank> open;
    private readonly bool demo, integrated;
    private static readonly int[] RetrySeconds={2,5,10};
    private readonly Action<int> pause;
    private readonly ManualResponseState[] responses=Enumerable.Range(0,4).Select(i=>new ManualResponseState()).ToArray();
    private ManualTarget[] approved;
    private readonly Func<string, string> exchange;
    private readonly ManualTarget[] targets = new ManualTarget[4];
    private readonly FanState[] original = new FanState[4];
    private ManualBank bank;
    private int trials;
    private long expires;
    internal Action<ManualFrame> Reading { get; set; }
    internal bool Msi { get; private set; }
    internal int NextSlot { get { return bank == null || trials >= bank.Slots.Length ? -1 : bank.Slots[trials]; } }
    private ProbeChannel Clock { get { return bank.Clock; } }
    private long Now { get { return Clock.Now; } }

    internal ManualEngine(Func<int, ManualBank> create, Func<string,string> pipe)
        : this((mask,package)=>create(mask),pipe,false) {}
    internal ManualEngine(Func<int,bool,ManualBank> create, Func<string,string> pipe,bool simulation,
        bool integrated = false, Action<int> wait = null)
    {
        demo=simulation;
        this.integrated=integrated;
        pause=wait ?? Thread.Sleep;
        open = create;
        exchange = pipe;
    }
    internal void Reset()
    {
        var old = bank;
        bank = null;
        trials = 0;
        Msi = false;
        expires = 0;
        approved=null;
        Array.Clear(targets, 0, targets.Length);
        Array.Clear(original, 0, original.Length);
        foreach (var response in responses) response.Reset();
        if (old != null) old.Dispose();
    }
    public void Dispose() { Reset(); }

    private static void CheckStop(Func<bool> stop)
    {
        if (stop()) throw new OperationCanceledException("本次操作已取消。");
    }
    private static Exception Error(int i, string message)
    {
        return new InvalidOperationException(ManualBank.Names[i] + " · " + message);
    }
    private void Ready(Func<bool> stop)
    {
        CheckStop(stop);
        if (bank == null || Now >= expires) throw new InvalidOperationException("检查已过期，请重新检查。");
        Clock.CheckExclusive();
        if (Msi != Clock.MsiBackground) throw new InvalidOperationException("MSI 状态已变化，请重新检查。");
    }
    private void Publish(ManualFrame frame) { if (Reading != null) Reading(frame); }
    private static FanReading Validate(ManualFrame frame, int i, bool active)
    {
        try
        {
            if (!frame.Readings[i].HasValue) throw new InvalidOperationException("缺少反馈。");
            var f = frame.Readings[i].Value;
            f.Check(active);
            return f;
        }
        catch (Exception e) { throw Error(i, e.Message); }
    }

    private sealed class Settling : InvalidOperationException
    {
        internal Settling(int slot, string reason) : base(ManualBank.Names[slot]+" · "+reason) {}
    }

    // Check every armed lane against a single fresh report so an older
    // approval cannot carry across a change made while testing another fan.
    private ManualFrame Baseline(bool repeat, Func<bool> stop, bool direct=false)
    {
        CheckStop(stop);
        Clock.CheckExclusive();
        long start = Now;
        var first = bank.Sample(false);
        Clock.Wait(400);
        CheckStop(stop);
        var second = bank.Sample(true);
        foreach (int i in bank.Slots)
        {
            var a = Validate(first,i,false);
            var b = Validate(second,i,false);
            var state = second.States[i];
            var c = state.Feedback;
            c.Check();
            if (!direct && Math.Max(a.Duty,Math.Max(b.Duty,c.Duty)) > 90)
                throw Error(i, "输出已接近满速，无法核实试转。");
            if (Math.Abs(a.Duty-b.Duty)>5 || Math.Abs(a.Rpm-b.Rpm)>Math.Max(100,b.Rpm/8) ||
                !Probe.Settled(b,c) || Math.Abs(b.Duty-c.Duty)>3)
                throw new Settling(i, "转速或输出不稳定，请在低负载下重新检查。");
            if (state.Manual && (Math.Abs(b.Duty-state.Command/2.55)>2 || Math.Abs(c.Duty-state.Command/2.55)>2))
                throw Error(i, "手动指令与实际输出不一致。");
            if (Math.Max(a.Cpu,Math.Max(b.Cpu,c.Cpu)) >= 75 || Math.Max(a.Board,Math.Max(b.Board,c.Board)) >= 60)
                throw new Settling(i, "温度偏高，请等负载降低。");
            if (repeat && !Same(original[i],state)) throw Error(i,"原模式、指令或转速已变化。");
            original[i] = state;
        }
        Clock.CheckExclusive();
        CheckStop(stop);
        if (Now-start > 2000) throw new TimeoutException("基线采样过期。");
        return second;
    }

    private static bool Same(FanState a, FanState b)
    {
        return a.Manual == b.Manual && a.Command == b.Command && Probe.Settled(a.Feedback,b.Feedback)
            && Math.Abs(a.Feedback.Duty-b.Feedback.Duty)<=3;
    }

    private ManualFrame DirectBaseline(ManualTarget[] plan, Func<bool> stop)
    {
        Reset();
        CheckStop(stop);
        if (plan == null || plan.Length != 4 || plan.Any(t => t == null || !t.Automatic || !t.Valid))
            throw new InvalidOperationException("自动接管需要四路有效的温度曲线。");
        bank = open(15, true);
        if (bank.Slots.Length != 4 || bank.Channels.Any(c => c == null))
            throw new InvalidOperationException("未找到全部四路风扇接口。");
        Msi = Clock.MsiBackground;
        // Only retry naturally settling RPM/temperature, before requesting
        // any output. Never retry bad wiring, ownership, I/O or write faults.
        for (int attempt=0; ; attempt++)
        {
            try { return Baseline(false, stop, true); }
            catch (Settling)
            {
                if (attempt >= 2) throw;
                for (int wait=0; wait<10; wait++) { CheckStop(stop); Clock.Wait(100); }
            }
        }
    }

    private void ConfirmDirect(ManualFrame baseline, Func<bool> stop)
    {
        // The hardware bank rebound the inactive LHM controls to preseed
        // them with the computed duties. Reconfirm ownership and feedback.
        CheckStop(stop);
        Clock.CheckExclusive();
        var fresh = bank.Sample(true);
        foreach (int i in bank.Slots)
        {
            var r = Validate(fresh, i, false);
            var state = fresh.States[i];
            var f = state.Feedback;
            f.Check();
            if (!Same(original[i],state) || !Probe.Settled(r,f) || Math.Abs(r.Duty-f.Duty)>3 ||
                (state.Manual && (Math.Abs(r.Duty-state.Command/2.55)>2 || Math.Abs(f.Duty-state.Command/2.55)>2)))
                throw Error(i,"启动期间接口模式、指令或转速发生变化。");
        }
        int cpu=Temperature(fresh,true), board=Temperature(fresh,false);
        if (cpu>=750 || board>=600 || Math.Abs(cpu-baseline.Cpu)>100 || Math.Abs(board-baseline.SystemTemp)>50)
            throw new InvalidOperationException("启动期间温度偏高或变化过快。");
    }

    internal ProbeResult Check(int mask, Func<bool> stop, ManualTarget[] plan=null)
    {
        Reset();
        try
        {
            CheckStop(stop);
            if (mask < 0 || mask > 15) throw new InvalidOperationException("接口选择无效。");
            if(mask!=0)
            {
                if(plan==null || plan.Length!=4) throw new InvalidOperationException("缺少调速方案。");
                for(int i=0;i<4;i++)
                {
                    if((plan[i]!=null)!=((mask & (1<<i))!=0)) throw Error(i,"接口选择有变化。");
                    if(plan[i]!=null && !plan[i].Valid) throw Error(i,"升温时曲线不能下降。");
                }
                approved=(ManualTarget[])plan.Clone();
            }
            bank = open(mask,mask!=0 && approved.Any(t=>t!=null && t.NeedsCpu));
            if (mask == 0)
            {
                Publish(bank.Sample(false));
                Reset();
                return new ProbeResult(true,"读数已更新。勾选要接管的风扇，再点「只读检查」。");
            }
            var baseline=Baseline(false,stop);
            Ask("check",Temperature(baseline,true),Temperature(baseline,false),approved,null,baseline);
            CheckStop(stop);
            Publish(baseline);
            Msi = Clock.MsiBackground;
            expires = Now + 60000;
            return new ProbeResult(true,(Msi ? "MSI 后台运行中。请确认它没有调速。" : "请确认没有其他软件调速。")
                + "\r\n逐路试转并核对恢复，每次只试一把风扇。");
        }
        catch (Exception e) { Reset(); return new ProbeResult(false,"未调速。"+e.Message); }
    }

    internal ProbeResult Test(int slot, bool consent, Func<bool> stop, Action<string> progress)
    {
        try
        {
            if (!consent || slot < 0 || slot != NextSlot)
                throw new InvalidOperationException("请先检查并确认当前接口。");
            Ready(stop);
            var channel = bank.Channels[slot];
            // Recheck any required external sensor before the pulse. This
            // exchange cannot arm the Rust session or request an output.
            if(approved.Any(t=>t!=null && t.NeedsGpu))
            {
                var frame=bank.Sample(true);
                foreach(int i in bank.Slots) Validate(frame,i,false);
                Ask("check",Temperature(frame,true),Temperature(frame,false),approved,null,frame);
                CheckStop(stop);
            }
            var before = Probe.Baseline(channel,true,stop,progress);
            if (!Same(before,original[slot]) || before.Feedback.Cpu >= 75 || before.Feedback.Board >= 60)
                throw Error(slot,"试转前状态已变化或温度偏高。");
            Ready(stop);
            var report = Probe.Pulse(channel,before,stop,progress,observeLag:true);
            if (!report.Ok || stop())
            {
                Reset();
                return new ProbeResult(false,report.Summary);
            }
            channel.CheckExclusive();
            CheckStop(stop);
            original[slot] = before;
            trials++;
            expires = Now + 60000;
            return report;
        }
        catch (Exception e) { Reset(); return new ProbeResult(false,e.Message); }
    }

    // UI applies an immutable plan only on an explicit click. Dragging or
    // saving a graph cannot change this array.
    internal void Apply(int slot, ManualTarget value)
    {
        if (integrated) throw new InvalidOperationException("集成调速需要一次提交四路方案。");
        if (slot < 0 || slot >= 4 || value == null) throw new ArgumentOutOfRangeException("slot");
        var previous=Volatile.Read(ref targets[slot]);
        if (previous==null || previous.Source!=value.Source || !value.Valid) return;
        Interlocked.CompareExchange(ref targets[slot],value,previous);
    }

    private sealed class ParentStop : OperationCanceledException {}

    // Only a running integrated session may change sources or switch between
    // curves and fixed duty. Parse all four first, preserving unchanged plans
    // by identity so repeated updates do not force unnecessary apply cycles.
    private static ManualTarget[] ParseUpdate(string text, ManualTarget[] current)
    {
        string[] fields=text.Split(' ');
        if(fields.Length!=4) throw new InvalidDataException("需要完整的四路调速方案。");
        var update=new ManualTarget[4];
        for(int i=0;i<4;i++)
        {
            string token=fields[i];
            if(current[i]==null) throw Error(i,"缺少当前方案。");
            if(current[i].Token==token) update[i]=current[i];
            else if(token.Contains("@"))
            {
                var curve=ManualCurve.Decode(token);
                curve.Automatic=true;
                update[i]=curve.Target;
            }
            else
            {
                string[] pair=token.Split(':');
                int floor,duty;
                if(pair.Length!=2 || !Int32.TryParse(pair[0],out floor) || !Int32.TryParse(pair[1],out duty) ||
                    floor<1 || duty<floor || duty>100)
                    throw Error(i,"固定输出或下限无效。");
                update[i]=new ManualTarget(floor,duty);
            }
            if(!update[i].Valid || update[i].Token!=token) throw Error(i,"调速方案无效。");
        }
        return update;
    }

    // Recompute and check the Rust response independently. A damaged message,
    // missing sensor or unsolicited change of mode cannot reach the board.
    private int[] Ask(string op, int cpu, int system, ManualTarget[] current, int[] last, ManualFrame frame)
    {
        bool preview=op=="check", begin=op=="start";
        bool needsGpu=current.Any(t=>t!=null && t.NeedsGpu);
        int synthetic=demo && needsGpu ? ManualDemo.Gpu : -1;
        var pieces=current.Select(t=>t==null ? "-" : t.Token);
        string request=String.Format(CultureInfo.InvariantCulture,"{0} {1} {2} {3} {4}",
            op,cpu,system,synthetic,String.Join(" ",pieces));
        string message=exchange(request);
        ManualTarget[] update=null;
        if(integrated && (op=="direct" || op=="next" || op=="apply"))
        {
            if(message=="stop") throw new ParentStop();
            int split=message.IndexOf("|set ",StringComparison.Ordinal);
            if(split>=0 && op!="direct")
            {
                update=ParseUpdate(message.Substring(split+5),current);
                message=message.Substring(0,split);
            }
        }
        if(message=="error gpu")
            throw new InvalidDataException("GPU 温度不可用。请检查 NVIDIA 驱动，或在停止后改选 CPU 温度。");
        if(message=="error curve") throw new InvalidDataException("请检查节点，升温时输出不能下降。");
        string[] reply=message.Split(' ');
        int gpu;
        if(reply.Length!=6 || reply[0]!="outputs" || !Int32.TryParse(reply[1],out gpu) ||
            (needsGpu ? (gpu<50 || gpu>1100 || (demo && gpu!=synthetic)) : gpu!=-1) ||
            cpu<50 || cpu>1100 || system<50 || system>900)
            throw new InvalidDataException("调速计算中断或温度数据无效。");
        if((begin || preview) && gpu>=800)
            throw new InvalidDataException("GPU 温度偏高，请等负载降低。");
        frame.Cpu=cpu;
        frame.SystemTemp=system;
        frame.Gpu=gpu;
        var output=new int[4];
        for(int i=0;i<4;i++)
        {
            var t=current[i];
            string field=reply[i+2];
            if(t==null)
            {
                if(field!="-") throw Error(i,"未选中接口收到了指令。");
                continue;
            }
            int input, demand, expected;
            if (preview)
            {
                input=t.Input(cpu,gpu);
                expected=demand=t.DemandAt(input);
            }
            else
            {
                expected=responses[i].Step(t,cpu,gpu,last[i],out input,out demand);
                if (begin) expected=100; // Legacy pulse test only. Direct starts on the curve.
            }
            if(!t.Valid || demand<t.Floor || expected<t.Floor || expected>100 ||
                field!=String.Format(CultureInfo.InvariantCulture,"{0}:{1}",demand,expected))
                throw Error(i,"计算结果与已确认的方案不符。");
            output[i]=expected;
            frame.Demands[i]=demand;
            frame.Inputs[i]=input;
            frame.Plans[i]=t.Token;
        }
        // One worker owns integrated targets. Publish only after validating
        // this tick's outputs. The following tick will use a fresh sample.
        if(update!=null) Array.Copy(update,targets,4);
        return output;
    }

    private int Temperature(ManualFrame frame, bool cpu)
    {
        float high = 0;
        foreach (int i in bank.Slots)
        {
            var a = frame.Readings[i].Value;
            var b = frame.States[i].Feedback;
            high = Math.Max(high, cpu ? Math.Max(a.Cpu,b.Cpu) : Math.Max(a.Board,b.Board));
        }
        return (int)Math.Ceiling(high*10);
    }

    private void Limits(Func<bool> stop, int ms)
    {
        foreach (int i in bank.Slots)
        {
            var c = bank.Channels[i];
            if (ms == 0 && c == null) continue;
            if (ms == 0) c.ClearLimit();
            else c.LimitAccess(c.Now+ms,stop);
        }
    }

    // A single late output may still be the prior duty. Never issue a
    // second write to make a missing acknowledgement appear to succeed.
    private ManualFrame Feedback(int[] last, int[] prior, bool first, long deadline,
        Func<bool> stop, out int cpu, out int system)
    {
        int limit = first ? 1750 : 750;
        long began = Now;
        cpu = system = 0;
        var confirmed = new bool[4];
        while (true)
        {
            CheckStop(stop);
            Clock.CheckExclusive();
            var frame = bank.Sample(true);
            bool pending = false;
            foreach (int i in bank.Slots)
            {
                var r = Validate(frame,i,true);
                var s = frame.States[i];
                var a = s.Feedback;
                a.Check(true);
                bool command = s.Manual && s.Command == CurveEngine.ManualCommand(last[i]);
                bool same = first && !confirmed[i] && s.Manual == original[i].Manual &&
                    s.Command == original[i].Command && Math.Abs(a.Duty-prior[i])<=3;
                if (!command && !same) throw Error(i,"手动模式或指令已变化。");
                confirmed[i] |= command;
                if (Math.Abs(a.Cpu-r.Cpu)>10 || Math.Abs(a.Board-r.Board)>5)
                    throw Error(i,"温度回读不一致。");
                if (!command || r.Duty != last[i] || a.Duty != last[i])
                {
                    int tolerance = first ? 3 : 0;
                    if ((prior[i]==last[i] && !same) || (r.Duty!=last[i] && Math.Abs(r.Duty-prior[i])>tolerance) ||
                        (a.Duty!=last[i] && Math.Abs(a.Duty-prior[i])>tolerance))
                        throw Error(i,"实际输出与已确认的指令不符。");
                    pending = true;
                }
                else if (!Probe.Settled(r,a)) throw Error(i,"转速回读不一致。");
            }
            cpu = Math.Max(cpu,Temperature(frame,true));
            system = Math.Max(system,Temperature(frame,false));
            if (Now>=deadline) throw new TimeoutException("采样超过时限，已停止更新。");
            if (!pending) return frame;
            long remaining = Math.Min(began+limit,deadline)-Now;
            if (remaining<=0) throw new TimeoutException("主板输出未跟随指令。");
            Clock.Wait((int)Math.Min(150,remaining));
        }
    }

    internal ProbeResult Run(ManualTarget[] initial, Func<bool> stop, Action<string> progress)
    {
        return RunCore(initial, stop, progress, false, null);
    }

    internal ProbeResult RunDirect(ManualTarget[] initial, Func<bool> stop, Action<string> progress,
        Action<int> waitForInterrupt = null)
    {
        return RunCore(initial == null ? null : (ManualTarget[])initial.Clone(), stop, progress, true, waitForInterrupt);
    }

    private void RetryExchange(string request)
    {
        string answer=exchange(request);
        if (answer=="stop") throw new ParentStop();
        if (answer!="wait") throw new InvalidDataException("主程序未确认重新探测，未写入风扇。");
    }

    // The session mutex remains held, but no device, old samples, control
    // history or uncommitted command may survive a retry. The parent must
    // explicitly discard its direct calculation before a fresh handshake.
    private void WaitForDiscovery(ProbeBoard.MissingController missing, Func<bool> stop,
        ref int retries, ref bool linked)
    {
        Reset();
        CheckStop(stop);
        if (retries==RetrySeconds.Length)
            throw new InvalidOperationException(missing.Message+"已重试 3 次，请检查主板读数后再开始调速。");
        int seconds=RetrySeconds[retries++];
        linked=true;
        RetryExchange("retry "+(missing.Rebind ? "rebind " : "probe ")+retries.ToString(CultureInfo.InvariantCulture));
        for (int i=0;i<seconds*4;i++)
        {
            CheckStop(stop);
            pause(250);
            CheckStop(stop);
            RetryExchange("waiting");
        }
    }

    private ProbeResult RunCore(ManualTarget[] initial, Func<bool> stop, Action<string> progress,
        bool direct, Action<int> waitForInterrupt)
    {
        var touched = new List<int>();
        bool linked = false, activated = false, verified = false;
        int retries=0;
        string issue = null;
        string restored = "";
        try
        {
            ManualFrame baseline;
            ProbeChannel initialClock;
            long ready;
            int[] last, prior;
            while (true)
            {
                if (direct)
                {
                    try { baseline = DirectBaseline(initial, stop); }
                    catch (ProbeBoard.MissingController missing)
                    {
                        if (!integrated || demo || missing.Rebind) throw;
                        WaitForDiscovery(missing,stop,ref retries,ref linked);
                        continue;
                    }
                    expires = Now + 1500;
                }
                else
                {
                    if (bank == null || trials != bank.Slots.Length || initial == null || initial.Length!=4)
                        throw new InvalidOperationException("请先完成所选接口的试转和恢复。");
                    Ready(stop);
                    baseline = Baseline(true,stop);
                }
                for (int i=0;i<4;i++)
                {
                    if ((initial[i]!=null) != (bank.Channels[i]!=null)) throw Error(i,"选择已经改变。");
                    if(initial[i]!=null && (!initial[i].Valid || (!direct && initial[i].Source!=approved[i].Source)))
                        throw Error(i,"温度来源、模式或曲线已变化，请重新检查。");
                    targets[i] = initial[i];
                }
                Ready(stop);
                // Rebinding may replace the channel clock. Each attempt must
                // satisfy the original activation deadline on its own.
                initialClock = Clock;
                ready = initialClock.Now;
                linked = true;
                last = Ask(direct ? "direct" : "start",Temperature(baseline,true),Temperature(baseline,false),initial,new int[4],baseline);
                prior = original.Select(s=>s.Feedback.Duty).ToArray();
                Ready(stop);
                if (!direct) break;
                try { bank.PrepareDirect((int[])last.Clone()); }
                catch (ProbeBoard.MissingController missing)
                {
                    if (!integrated || demo || !missing.Rebind || initialClock.Now-ready>=1500) throw;
                    WaitForDiscovery(missing,stop,ref retries,ref linked);
                    continue;
                }
                break;
            }
            // Never loop back to discovery from commit, a write or recovery.
            if (direct)
            {
                long remaining=1500-(initialClock.Now-ready);
                if (remaining<=0) throw new TimeoutException("首次请求已过期。");
                expires=Now+remaining;
                Limits(stop,(int)remaining);
                ConfirmDirect(baseline,stop);
                Ready(stop);
                if (integrated)
                {
                    // The parent may have received stop/exit during hardware
                    // rebinding. A commit never extends the original budget.
                    string commit=exchange("commit");
                    if (commit=="stop") throw new ParentStop();
                    if (commit!="go") throw new InvalidDataException("主程序未确认接管，未写入风扇。");
                    CheckStop(stop);
                }
            }
            if (initialClock.Now-ready>=1500) throw new TimeoutException("首次请求已过期。");
            progress(direct ? "正在按曲线接管，等待主板确认实际输出…" : "正在接管，等待主板确认满速指令和实际输出…");
            long start = Now;
            Limits(stop,2000);
            foreach (int i in bank.Slots)
            {
                CheckStop(stop);
                if (direct)
                {
                    long remaining=1500-(initialClock.Now-ready);
                    if (remaining<=0) throw new TimeoutException("首次请求已过期。");
                    var ch=bank.Channels[i];
                    ch.LimitAccess(ch.Now+remaining,stop);
                    touched.Add(i);
                    ch.BeginDirect(last[i],stop);
                }
                else
                {
                    touched.Add(i);
                    bank.Channels[i].Pulse100(stop);
                }
            }
            activated=true;
            if (direct) Limits(stop, (int)Math.Max(1, start+2000-Now));
            bool first = true;
            var applied = initial;
            long previous = start;
            while (!stop())
            {
                if (!first)
                {
                    // Integrated sessions signal a lock or suspend immediately.
                    // A legacy caller with only a cancellation predicate must
                    // keep polling it. Neither path changes the next deadline.
                    while (!stop())
                    {
                        long remaining=1000-(Now-previous);
                        if (remaining<=0) break;
                        if (waitForInterrupt==null) Clock.Wait(40);
                        else waitForInterrupt((int)remaining);
                    }
                    CheckStop(stop);
                    if (Now-previous>2000) throw new TimeoutException("调速采样间隔过长。");
                    Limits(stop,ProbeChannel.SampleMs);
                }
                long began = Now;
                long deadline = first ? start+2000 : began+ProbeChannel.SampleMs;
                int cpu,system;
                var frame = Feedback(last,prior,first,deadline,stop,out cpu,out system);
                var current = new ManualTarget[4];
                foreach(int i in bank.Slots) current[i] = Volatile.Read(ref targets[i]);
                bool changed = !current.SequenceEqual(applied);
                var command = first ? last : Ask(changed ? "apply":"next",cpu,system,current,last,frame);
                if(first)
                {
                    // Match the initial request to the exact input snapshot
                    // used to calculate it, not an unrelated later read.
                    frame.Cpu=baseline.Cpu;
                    frame.SystemTemp=baseline.SystemTemp;
                    frame.Gpu=baseline.Gpu;
                    Array.Copy(baseline.Demands,frame.Demands,4);
                    Array.Copy(baseline.Inputs,frame.Inputs,4);
                    Array.Copy(baseline.Plans,frame.Plans,4);
                }
                Clock.CheckExclusive();
                CheckStop(stop);
                if (Now >= deadline) throw new TimeoutException("读数过期，未发送下一档指令。");
                foreach (int i in bank.Slots)
                {
                    if (command[i] != last[i])
                    {
                        CheckStop(stop);
                        if (Now >= deadline) throw new TimeoutException("本轮调速已过期。");
                        bank.Channels[i].Apply(command[i],stop);
                    }
                    frame.Commands[i] = command[i];
                }
                if (Now-began>2000) throw new TimeoutException("控制指令响应超时。");
                frame.Seconds = (int)((Now-start)/1000);
                Publish(frame);
                previous = command.SequenceEqual(last) ? began : Now;
                prior = last;
                last = command;
                applied = current;
                first = false;
            }
        }
        catch (ParentStop) { /* orderly stop, including before the first write */ }
        catch (OperationCanceledException e) { if (!stop()) issue = e.Message; }
        catch (Exception e) { issue = e.Message; }
        finally
        {
            try
            {
                if (bank != null) Limits(null,0);
                if (touched.Count != 0) restored = Release(touched,progress,ref issue,out verified);
            }
            finally
            {
                // Release precedes all pipe operations, including notification
                // of cancellation. A disconnected parent must not delay it.
                try { Reset(); } catch (Exception e) { issue = issue ?? e.Message; }
                if (linked)
                {
                    try { if (exchange("end")!="idle") issue = issue ?? "调速会话已中断。"; }
                    catch (Exception e) { issue = issue ?? e.Message; }
                }
            }
        }
        if (touched.Count==0) return new ProbeResult(integrated && issue==null,"未接管。"+issue,FanRecovery.Untouched);
        var recovery=activated && touched.Count==4 && verified ? FanRecovery.Restored : FanRecovery.Uncertain;
        if (integrated && recovery==FanRecovery.Uncertain && issue==null)
            issue="接管未完整完成，请核对各路恢复状态。";
        return new ProbeResult(issue==null, issue==null ? restored : Brief(issue)+"\r\n"+restored,recovery);
    }

    private static string Brief(string message)
    {
        if (String.IsNullOrWhiteSpace(message)) return "未说明原因";
        message=message.Replace('\r',' ').Replace('\n',' ').Replace('\0',' ');
        return message.Length>60 ? message.Substring(0,59)+"…" : message;
    }

    // A firmware curve may have moved since takeover hours ago. Verify the
    // mode bit and *current* tach/PWM feedback twice. A manual setting has a
    // fixed command, so it must also match the original register and output.
    private sealed class RecoveryLane
    {
        private readonly FanState before;
        private FanReading? previous;
        private FanReading previousLive;
        private string reason="未取得回读", detail="";
        internal bool Stable { get { return reason==null; } }
        internal RecoveryLane(FanState state) { before=state; }

        private static string Mode(bool manual) { return manual ? "手动" : "自动"; }
        private static string Values(FanReading r) { return r.Rpm+" RPM / "+r.Duty+"%"; }
        private static bool Consistent(FanReading a,FanReading b)
        {
            return Probe.Settled(a,b) && Math.Abs(a.Duty-b.Duty)<=3;
        }
        private string Mismatch(FanReading live,FanState state)
        {
            var raw=state.Feedback;
            live.Check(true);
            raw.Check(true);
            if (state.Manual!=before.Manual) return "应为"+Mode(before.Manual)+"模式";
            if (before.Manual)
            {
                if (state.Command!=before.Command) return "原手动指令为 "+before.Command;
                if (Math.Abs(before.Command/2.55-raw.Duty)>2 || Math.Abs(before.Command/2.55-live.Duty)>2)
                    return "输出未回到原手动指令";
                if (!Consistent(before.Feedback,raw) || !Consistent(before.Feedback,live))
                    return "未回到原手动反馈 "+Values(before.Feedback);
            }
            if (!Consistent(live,raw)) return "采样 "+Values(live)+" 与寄存器不一致";
            return null;
        }

        internal void Observe(ManualFrame frame,int i,string error)
        {
            var last=previous;
            previous=null;
            var reading=frame==null ? null : frame.Readings[i];
            detail=reading.HasValue ? "  ·  "+Values(reading.Value) : "";
            if (error!=null) { reason="回读失败，"+Brief(error); return; }
            if (!reading.HasValue) { reason="缺少转速或占空比"; return; }
            var state=frame.States[i];
            detail="  ·  "+Mode(state.Manual)+(state.Manual ? " 指令 "+state.Command : "")+
                "  ·  "+Values(state.Feedback);
            try { reason=Mismatch(reading.Value,state); }
            catch (Exception e) { reason=Brief(e.Message); }
            if (reason!=null) return;
            previous=state.Feedback;
            if (!last.HasValue) reason="连续有效回读不足两次";
            else if (!Consistent(last.Value,state.Feedback) || !Consistent(previousLive,reading.Value))
                reason="转速或占空比仍在变化";
            previousLive=reading.Value;
        }

        internal string Summary(Exception releaseError)
        {
            if (releaseError==null && Stable) return "已恢复原"+Mode(before.Manual)+"模式  ·  "+Values(previous.Value);
            string why=releaseError==null ? reason : "释放失败，"+Brief(releaseError.Message)+(Stable ? "" : "，"+reason);
            return "未能核实恢复，"+why+detail;
        }
    }

    private string Release(List<int> touched, Action<string> progress, ref string issue,out bool verified)
    {
        var failures = new Exception[4];
        // No UI, prompt, IPC or telemetry between independent release attempts.
        for (int n=touched.Count-1;n>=0;n--)
        {
            int i = touched[n];
            try { bank.Channels[i].Release(); }
            catch (Exception e) { failures[i]=e; }
        }

        // One read-only window for the whole board, including bus waits.
        // Recheck even earlier successes while another lane is still settling.
        long start=Now, deadline=start+Probe.RecoveryMs;
        var lanes=new RecoveryLane[4];
        foreach (int i in touched) lanes[i]=new RecoveryLane(original[i]);
        while (Now<deadline)
        {
            var errors=new string[4];
            long began=Now;
            Limits(null,(int)Math.Max(1,Math.Min(ProbeChannel.SampleMs,deadline-began)));
            ManualFrame frame=null;
            try { frame=bank.SampleRecovery(errors); }
            catch (Exception e)
            {
                foreach (int i in touched) errors[i]=e.Message ?? "主板回读异常";
            }
            finally { Limits(null,0); }
            long end=Now;
            bool stale=end>=deadline || end-began>=ProbeChannel.SampleMs;
            foreach (int i in touched) lanes[i].Observe(frame,i,stale ? "采样超时" : errors[i]);
            int settled=touched.Count(i=>lanes[i].Stable);
            if (settled==touched.Count) break;
            if (progress!=null)
            {
                try { progress(Probe.RecoveryLabel+"  ·  反馈稳定 "+settled+" / "+touched.Count); }
                catch (Exception e) { issue=issue ?? Brief(e.Message); progress=null; }
            }
            // Don't schedule a final poll if a repeat of the last sample
            // would already overrun the shared window.
            if (deadline-Now<=500+Math.Min(ProbeChannel.SampleMs,end-began)) break;
            Clock.Wait(500);
        }
        verified=touched.All(i=>failures[i]==null && lanes[i].Stable);
        if (!verified) issue=issue ?? "部分接口未确认恢复。请立即核对转速和模式。";
        return String.Join("\r\n",touched.Select(i=>ManualBank.Names[i]+"  ·  "+lanes[i].Summary(failures[i])));
    }
}
