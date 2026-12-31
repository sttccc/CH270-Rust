// No Computer, registry lookup or sensor provider exists in this bank.
using System;

internal sealed class ManualDemo : ManualBank
{
    // Both triangle waves share a clock. The hotter chip changes during
    // a demo, exercising both branches without touching a sensor driver.
    private static readonly System.Diagnostics.Stopwatch timer=System.Diagnostics.Stopwatch.StartNew();
    private static int Wave(int seconds,int low,int high)
    {
        double t=(timer.Elapsed.TotalSeconds%seconds)/seconds;
        return low+(int)Math.Round((high-low)*(1-Math.Abs(2*t-1)));
    }
    internal static int Gpu {get{return Wave(32,425,745);}}
    private static float Cpu {get{return Wave(23,465,655)/10f;}}
    private sealed class Fan : ProbeChannel
    {
        private readonly int idle, baseline, top;
        private readonly bool manual;
        private int duty;
        private bool active;
        // The first SYS_FAN1 trial simulates delayed RPM telemetry. The
        // active PWM interval and the subsequent manual session are unchanged.
        private bool delayedTrial;
        private long echoUntil;
        private long changed;
        private double previous;
        internal Fan(int i)
        {
            idle = new[] {1110,967,926,1003}[i];
            top = new[] {1940,3100,2310,2100}[i];
            duty = baseline = new[] {37,26,25,27}[i];
            previous = idle;
            manual = i != 0;
            delayedTrial = i == 1;
        }
        internal override FanReading Read()
        {
            if(active && delayedTrial)return new FanReading(idle,duty,Cpu,41);
            if(!active && Now<echoUntil)
            {
                double elapsed=5-(echoUntil-Now)/1000.0;
                double rise=Math.Max(0,Math.Min(1,Math.Min((elapsed-.6)/1.9,(5-elapsed)/2.5)));
                return new FanReading(idle+(int)Math.Round((top-idle)*rise),duty,Cpu,41);
            }
            int goal = active ? (int)(top * duty / 100.0) : idle;
            double k = Math.Min(1,(Now-changed)/1600.0);
            return new FanReading((int)Math.Round(previous+(goal-previous)*k),duty,Cpu,41);
        }
        internal override FanState Inspect()
        {
            return new FanState(active || manual, CurveEngine.ManualCommand(duty), Read());
        }
        private void Set(int next, bool running)
        {
            previous = Read().Rpm;
            changed = Now;
            duty = next;
            active = running;
        }
        internal override void Pulse100(Func<bool> stop) { if (stop()) throw new OperationCanceledException(); Set(100,true); }
        internal override void BeginDirect(int duty, Func<bool> stop)
        {
            if (active || duty < 1 || duty > 100 || stop()) throw new InvalidOperationException("模拟初始指令无效。");
            delayedTrial=false;
            Set(duty,true);
        }
        internal override void Apply(int target, Func<bool> stop)
        {
            if (!active || target < 1 || target > 100 || stop()) throw new InvalidOperationException("模拟指令无效。");
            Set(target,true);
        }
        internal override void Release()
        {
            bool echo=delayedTrial && active && Now-changed>=Probe.Duration-100;
            Set(baseline,false);
            delayedTrial=false;
            if(echo)echoUntil=Now+5000;
        }
    }
    private readonly Fan[] fans = new Fan[4];
    internal ManualDemo(int mask) : base(mask)
    {
        for (int i=0;i<4;i++) fans[i] = new Fan(i);
        foreach(int i in Slots) Channels[i]=fans[i];
    }
    internal override void PrepareDirect(int[] duties) { }
    internal override ManualFrame Sample(bool inspect)
    {
        var frame = new ManualFrame();
        for (int i=0;i<4;i++)
        {
            frame.Readings[i]=fans[i].Read();
            if (inspect && Channels[i]!=null) frame.States[i]=fans[i].Inspect();
        }
        frame.Readings[Pump]=new FanReading(0,0,Cpu,41);
        return frame;
    }
    public override void Dispose() { }
}
