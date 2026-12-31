// Exercise the production state machine with a shared virtual clock. No
// Computer, PawnIO service, physical headers or Windows Forms in this harness.
using System;
using System.Collections.Generic;
using System.Linq;

internal static partial class ProbeTests
{
    private sealed class ManualRig : ManualBank
    {
        internal sealed class Port : ProbeChannel
        {
            private readonly ManualRig rig;
            private readonly int id;
            internal bool Active;
            internal int Duty, Starts, Stops;
            internal Port(ManualRig rig, int i) { this.rig=rig; id=i; Duty=26+i; }
            internal override long Now { get { return rig.Time; } }
            internal override void Wait(int ms)
            {
                if(ms<=0) throw new Exception("invalid wait");
                rig.Time+=ms;
            }
            internal override void CheckExclusive()
            {
                if(Active && rig.Fault=="conflict")throw new Exception("busy");
            }
            internal override FanReading Read()
            {
                int speed=Active?1400+Duty*6:960+id;
                if(Active && rig.Fault=="stall" && id==2)speed=0;
                int reading=Active && rig.Fault=="stuck"?26+id:Duty;
                return new FanReading(speed,reading,rig.Cpu,rig.SystemTemp);
            }
            internal override FanState Inspect()
            {
                var state=Read();
                int cmd=CurveEngine.ManualCommand(Duty);
                if(Active && rig.Fault=="changed" && id==3)cmd--;
                return new FanState(Active || id!=0,cmd,state);
            }
            internal override void Pulse100(Func<bool> stop)
            {
                if(stop() || Active) throw new Exception("invalid pulse");
                Starts++;
                Active=true;
                Duty=100;
                if(rig.Fault=="partial" && id==2)throw new Exception("partial start");
            }
            internal override void Apply(int value,Func<bool> stop)
            {
                if(!Active || stop() || value<1 || value>100)throw new Exception("invalid target");
                Duty=value;
                if(rig.Fault=="write" && id==1)throw new Exception("partial apply");
            }
            internal override void Release()
            {
                Stops++;
                rig.Released.Add(id);
                Active=false;
                Duty=26+id;
                if(rig.Fault=="release" && id==2)throw new Exception("release");
                if(rig.Fault=="wrong recovery" && id==2)Duty=42;
            }
        }

        internal long Time;
        internal string Fault="";
        internal int Cpu=49, SystemTemp=41, Applies, Ends, Disposes;
        internal readonly List<int> Released=new List<int>();
        private readonly int[] previous=new int[4], down=new int[4];
        private readonly string[] lastPlan=new string[4];
        internal int Gpu=56;
        internal Port At(int i) { return (Port)Channels[i]; }
        internal ManualRig(int mask) : base(mask)
        {
            foreach(int i in Slots) Channels[i]=new Port(this,i);
        }
        internal override ManualFrame Sample(bool inspect)
        {
            var frame=new ManualFrame();
            foreach(int i in Slots)
            {
                var c=At(i);
                if(c.Active && Fault=="slow")Time+=2200;
                if(!c.Active || Fault!="missing" || i!=1)frame.Readings[i]=c.Read();
                if(inspect)frame.States[i]=c.Inspect();
            }
            frame.Readings[Pump]=new FanReading(0,0,Cpu,SystemTemp);
            return frame;
        }
        internal string Reply(string request)
        {
            if(request=="end")
            {
                Ends++;
                return "idle";
            }
            var p=request.Split(' ');
            if(p[0]=="apply")Applies++;
            if(Fault=="invalid") return "outputs -1 31:99 32:100 33:100 34:100";
            if(Fault=="extra") return "outputs -1 20:100 32:100 - -";
            if(Fault=="pipe" && p[0]=="next")throw new Exception("disconnected");
            int cpu=int.Parse(p[1]),board=int.Parse(p[2]);
            if(p[3]!="-1")throw new Exception("unexpected simulated sample");
            int gpu=p.Skip(4).Any(x=>x.StartsWith("gpu@") || x.StartsWith("max@")) ? Gpu*10 : -1;
            if(gpu!=-1 && Fault=="gpu missing")return "error gpu";
            var answer=new string[4];
            for(int i=0;i<4;i++)
            {
                string token=p[i+4];
                if(token=="-") {answer[i]="-"; continue;}
                bool auto=token.Contains("@");
                var curve=auto ? ManualCurve.Decode(token) : null;
                if(auto)curve.Automatic=true;
                int demand=auto ? curve.Target.Demand(cpu,gpu) : int.Parse(token.Split(':')[1]);
                int target=demand;
                if(p[0]=="start" || board>=600 || cpu>=(i==0?750:800) ||
                    (auto && curve.Target.NeedsGpu && gpu>=800)) target=100;
                if(p[0]!="check")
                {
                    if(lastPlan[i]!=token || previous[i]<=target) down[i]=0;
                    if(previous[i]>target)
                    {
                        down[i]++;
                        target=auto && down[i]<3 ? previous[i] : Math.Max(target,previous[i]-5);
                    }
                    lastPlan[i]=token;
                    previous[i]=target;
                }
                answer[i]=(demand+(Fault=="bad demand"?1:0))+":"+(target-(Fault=="bad command"?1:0));
            }
            return "outputs "+(Fault=="bad input"?0:gpu)+" "+String.Join(" ",answer);
        }
        public override void Dispose(){Disposes++;}
        internal ManualTarget[] Targets()
        {
            var targets=new ManualTarget[4];
            foreach(int i in Slots)targets[i]=new ManualTarget(17+i,31+i);
            return targets;
        }
        internal ManualEngine Checked(bool trial, ManualTarget[] plan=null)
        {
            var e=new ManualEngine(m=>this,Reply);
            int mask=Slots.Sum(i=>1<<i);
            var result=e.Check(mask,()=>false,plan??Targets());
            Assert(result.Ok && Slots.All(i=>At(i).Starts==0),"read only "+mask+" "+result.Summary);
            if(trial)
            {
                foreach(int i in Slots)
                {
                    Assert(e.NextSlot==i,"physical lanes must be confirmed in order");
                    result=e.Test(i,true,()=>false,delegate{});
                    Assert(result.Ok && At(i).Starts==1 && At(i).Stops==1 && !At(i).Active,
                        "one trial then verify "+i+" "+result.Summary);
                }
                Released.Clear();
            }
            return e;
        }
    }

    private static void ManualMappingAndEditor()
    {
        var init=new ProbeBoard.InitialValue(0,1,2,4);
        int[] expected={0,10,11,13};
        for(int i=0;i<16;i++)
        {
            string key=ProbeBoard.Chip+"/control/"+i+"/control/";
            Assert(init.Contains(key+"value")==expected.Contains(i) && !init.Contains(key+"mode"),
                "preload only confirmed indices "+i);
        }
        for(int i=0;i<4;i++)
            Assert(ProbeBoard.WritableIndex(ManualBank.Header(i))==expected[i],"manual slot "+i);
        Reject(()=>ManualBank.Header(ManualBank.Pump),"pump has no control mapping");
        Reject(()=>ProbeBoard.WritableIndex(3),"vacant SYS_FAN3 cannot be enabled");
        Reject(()=>new ProbeBoard.InitialValue(3),"no preload for SYS_FAN3");
        Reject(()=>new ManualRig(16),"unmapped mask");
        var data=new byte[4096];
        data[0x100]=45;data[0x102]=39;
        data[0x140]=4; data[0x141]=12; data[0x142]=6;
        data[0x160]=102; data[0x161]=210; data[0xa28]=102; data[0xa29]=214;
        foreach(byte mode in new byte[]{0,1,2,3})
        {
            data[0xa00]=mode;
            var cpu=ProbeBoard.Decode(ProbeBoard.ReportBytes(Report(data)),0);
            Assert(cpu.Manual==((mode&1)!=0) && cpu.Command==102 && cpu.Feedback.Rpm==1036 &&
                cpu.Feedback.Duty==40,"CPU feedback is independent of pump "+mode);
        }
        data[0xa00]=255;
        Reject(()=>ProbeBoard.Decode(data,0),"uncertain CPU bank");
        var c=ManualCurve.Decode("cpu@29/20:1,55:25,90:94");
        Assert(c.Selected==1 && c.Target.Duty==29 && c.Active.Duty==25,"floor preserves editable point");
        var saved=c.Target;
        c.Minimum=1;
        Assert(c.Target.Duty==25 && saved.Floor==29 && saved.Duty==29,"snapshot stays fixed");
        c.Move(100,0);
        Assert(c.Active.Temp==89 && c.Active.Duty==1 && !c.Add(89,50),"order and duty bounds");
        while(c.Count<12)Assert(c.Split(),"add a point");
        Assert(!c.Split() && ManualCurve.Decode(c.Encode()).Encode()==c.Encode(),"maximum points");
        while(c.Count>2)Assert(c.Remove(),"delete a point");
        Assert(!c.Remove(),"minimum points");
        Reject(()=>new ManualTarget(0,40),"no zero floor");
        Reject(()=>new ManualTarget(100,0),"no zero point");
        Reject(()=>c.Minimum=101,"no oversized minimum");
        foreach(string broken in new[]{"0/20:20,80:90","10/40:30","40/25:10,25:20","20/19:20,99:100","10/20:2,30:0"})
            Reject(()=>ManualCurve.Decode("max@"+broken),"malformed preset "+broken);
        string preset=String.Join(" ",Enumerable.Repeat("max@20/20:30,80:100",4));
        var profiles=new ManualProfiles(false,"manual2 real ok "+preset);
        profiles.Lines[3].Minimum=92;
        Assert(profiles.Changed && profiles.Lines[2].Minimum==20,"separate floors");
        Reject(()=>new ManualProfiles(false,"manual2 demo ok "+preset),"cannot switch demo to real");
    }

    // The controller reported full PWM in the original 3 s window but
    // exposed the tachometer response after release. Preserve both times.
    private sealed class TachReplay : CurveFan
    {
        internal long ReleasedAt;
        internal override void Release()
        {
            base.Release();
            ReleasedAt=Now;
        }
        internal override FanReading Read()
        {
            if(Active)
            {
                long ms=Now-StartTime;
                bool full=ms>400 && Fault!="absent" && (Fault!="short" || ms>2300);
                if(Fault=="lost" && ms>=2400)full=false;
                int before=Fault=="early" && !full?1800:967;
                return new FanReading(before,full?100:26,49,42);
            }
            if(Releases==0)return base.Read();
            long elapsed=Now-ReleasedAt;
            int n=(int)(elapsed/500);
            int[] response={967,967,1861,2332,2332,2777,2351,2027,2027,2027,1367,1209,1079,1020};
            int rpm=n<response.Length?response[n]:967;
            int duty=elapsed<500 && Fault!="initial stale"?100:26;
            if(Fault=="flat")rpm=967;
            if(Fault=="one sample")rpm=n==4?2200:967;
            if(Fault=="repeated sample")rpm=n>=3 && n<=5?1950:967;
            if(Fault=="unrelated duty" && n==3)duty=58;
            if(Fault=="unrelated rise" && n==5)duty=100;
            if(Fault=="too late")rpm=n<7?967:n==7?1900:n==8?2350:967;
            if(Fault=="failed recovery" && n>=3)rpm=2000+n;
            return new FanReading(rpm,duty,49,42);
        }
    }

    private static void DelayedTelemetry()
    {
        foreach(string fault in new[]{"real timing","initial stale","flat","one sample","repeated sample",
            "too late","absent","short","early","lost","unrelated duty","unrelated rise",
            "not restored","failed recovery","cancel during recovery","legacy"})
        {
            var port=new TachReplay { Fault=fault };
            var before=Probe.Baseline(port,true,()=>false,delegate{});
            var result=Probe.Pulse(port,before,
                ()=>fault=="cancel during recovery" && port.Releases>0 && port.Now-port.ReleasedAt>=1000,
                delegate{},observeLag:fault!="legacy");
            bool expected=fault=="real timing" || fault=="initial stale";
            Assert(result.Ok==expected,"delayed tach "+fault+" "+result.Summary);
            Assert(port.Starts==1 && port.Releases==1 && port.Applied==0 &&
                port.ReleasedAt-port.StartTime==(fault=="lost"?2400:3000),"no extra pulse "+fault);
            Assert(port.Now-port.ReleasedAt<=15000,"recovery budget "+fault);
            if(expected)Assert(result.Summary.Contains("2777 RPM 延迟峰值") && port.Now-port.ReleasedAt>=6500,
                "evidence distinguishes release "+fault);
        }
    }

    private static ManualCurve AutoLine(string line)
    {
        var c=ManualCurve.Decode(line);
        c.Automatic=true;
        return c;
    }
    private static void AutoTests()
    {
        var mix=AutoLine("max@9/20:1,30:20,80:70");
        var snapshot=mix.Target;
        Assert(snapshot.Demand(100,190)==9 && snapshot.Demand(300,555)==46 &&
            snapshot.Demand(700,500)==60 && snapshot.Demand(1100,500)==70,"interpolate, round and endpoints");
        Assert(snapshot.Demand(500,-1)==-1 && snapshot.Demand(0,410)==-1,"no partial maximum");
        mix.Select(0); mix.Move(21,60);
        Assert(!mix.Target.Valid && snapshot.Valid && snapshot.Demand(300,555)==46,"draft is isolated");
        Reject(()=>ManualCurve.Decode("other@20/25:50,80:80"),"bad sensor");
        var plans=new ManualTarget[]{AutoLine("cpu@10/20:20,100:100").Target,
            AutoLine("max@12/20:20,100:100").Target,AutoLine("gpu@15/20:20,100:100").Target,
            new ManualTarget(22,27)};
        foreach(var fault in new[]{"bad demand","bad command","bad input","gpu missing","hot gpu","invalid"})
        {
            var rig=new ManualRig(15);
            var draft=(ManualTarget[])plans.Clone();
            if(fault=="invalid")draft[2]=mix.Target;
            if(fault=="hot gpu")rig.Gpu=81;
            rig.Fault=fault;
            using(var engine=new ManualEngine(m=>rig,rig.Reply))
            {
                Assert(!engine.Check(15,()=>false,draft).Ok && rig.Slots.All(i=>rig.At(i).Starts==0),
                    "refuse unsafe plan before trial "+fault);
            }
        }
        var multi=new ManualRig(15);
        using(var engine=multi.Checked(true,plans))
        {
            int n=0;
            engine.Reading=f=>{
                n++;
                if(n==1 || n==2 || n==3)Assert(f.Commands[1]==100,"hold two lower samples");
                if(n==4)Assert(f.Commands[1]==95,"third sample steps down");
                if(n==19)
                {
                    Assert(f.Commands.SequenceEqual(new[]{49,56,56,27}),"separate curves + fixed target");
                    multi.Cpu=66;
                }
                if(n==20)
                {
                    Assert(f.Inputs.SequenceEqual(new[]{660,660,560,-1}) &&
                        f.Commands.SequenceEqual(new[]{66,66,56,27}),"hottest chip changes");
                    multi.Gpu=72;
                }
                if(n==21)
                {
                    Assert(f.Commands.SequenceEqual(new[]{66,72,72,27}),"GPU now hotter");
                    engine.Apply(1,AutoLine("gpu@98/20:20,100:100").Target);
                    engine.Apply(2,AutoLine("gpu@90/20:20,100:100").Target);
                }
                if(n==22)
                {
                    Assert(f.Commands.SequenceEqual(new[]{66,72,90,27}),"only matching curve can apply");
                    multi.Gpu=82;
                    multi.Cpu=76;
                }
                if(n==23)
                {
                    Assert(f.Protecting && f.Commands.SequenceEqual(new[]{100,100,100,27}),"CPU and GPU protection");
                    multi.Cpu=49; multi.Gpu=50;
                }
            };
            var result=engine.Run(plans,()=>n>=24 || multi.Time>90000,delegate{});
            Assert(result.Ok && n==24 && multi.Applies==1 && multi.Ends==1 &&
                multi.Released.SequenceEqual(new[]{3,2,1,0}),"automatic shutdown "+result.Summary);
        }
        foreach(string fault in new[]{"gpu missing","bad demand","bad command","bad input","pipe","slow","stall"})
        {
            var rig=new ManualRig(15);
            using(var e=rig.Checked(true,plans))
            {
                int n=0;
                e.Reading=f=>{n++; if(n==4)rig.Fault=fault;};
                var result=e.Run(plans,()=>n>=10 || rig.Time>90000,delegate{});
                Assert(!result.Ok && n==4 && rig.Released.Count==4 && rig.Ends==1 &&
                    rig.Slots.All(i=>!rig.At(i).Active),"restore after running fault "+fault);
            }
        }
        var beforeTest=new ManualRig(15);
        using(var e=beforeTest.Checked(false,plans))
        {
            beforeTest.Fault="gpu missing";
            Assert(!e.Test(0,true,()=>false,delegate{}).Ok && beforeTest.At(0).Starts==0,
                "lost GPU before trial");
        }
    }

    private static void ManualTests()
    {
        DelayedTelemetry();
        ManualMappingAndEditor();
        AutoTests();
        var monitor=new ManualRig(0);
        using(var e=new ManualEngine(m=>monitor,monitor.Reply))
        {
            bool pump=false;
            e.Reading=f=>pump=f.Readings[ManualBank.Pump].HasValue;
            Assert(e.Check(0,()=>false).Ok && e.NextSlot<0 && pump && monitor.Disposes==1 &&
                monitor.Channels.All(c=>c==null),"pump only visible and no armed ports");
        }
        foreach(string scenario in new[]{"no consent","wrong order","expired","cancelled","no trial","new mask","extra"})
        {
            var r=new ManualRig(2);
            bool trial=scenario=="new mask" || scenario=="extra";
            using(var e=r.Checked(trial))
            {
                if(scenario=="expired")r.Time+=60000;
                var initial=r.Targets();
                if(scenario=="new mask")initial[0]=new ManualTarget(80,100);
                if(scenario=="extra")r.Fault=scenario;
                var result=trial || scenario=="no trial" ? e.Run(initial,()=>r.Time>30000,delegate{})
                    : e.Test(scenario=="wrong order"?0:1,scenario!="no consent",()=>scenario=="cancelled",delegate{});
                Assert(!result.Ok && r.At(1).Starts==(trial?1:0) && r.Released.Count==0 && e.NextSlot==-1,
                    "no writes on "+scenario);
            }
        }
        for(int mask=1;mask<=15;mask++)
        {
            var r=new ManualRig(mask);
            using(var e=r.Checked(true))
            {
                int frames=0;
                int applyTo=r.Slots.Last();
                bool minimum=false,changed=false,hot=false;
                e.Reading=frame=>{
                    if(!frame.Commands.Any(v=>v>0))return;
                    frames++;
                    if(frames==17)
                    {
                        minimum=r.Slots.All(i=>frame.Commands[i]==31+i);
                        e.Apply(applyTo,new ManualTarget(84,18));
                    }
                    if(frames==18)
                    {
                        changed=r.Slots.All(i=>frame.Commands[i]==(i==applyTo?84:31+i));
                        r.SystemTemp=61;
                    }
                    if(frames==19)
                    {
                        hot=frame.Protecting && r.Slots.All(i=>frame.Commands[i]==100);
                        r.SystemTemp=41;
                    }
                };
                var result=e.Run(r.Targets(),()=>frames>=20 || r.Time>90000,delegate{});
                Assert(result.Ok && minimum && changed && hot && r.Applies==1 && frames==20,
                    "independent preset, lower limit and protection "+mask+" "+result.Summary);
                Assert(r.Slots.All(i=>r.At(i).Stops==2 && !r.At(i).Active) && r.Disposes==1 && r.Ends==1 &&
                    r.Released.SequenceEqual(r.Slots.Reverse()),"restore entire selection "+mask);
            }
        }
        foreach(string fault in new[]{"invalid","partial","write","missing","stall","changed","slow","pipe",
            "conflict","release","wrong recovery","stuck","cancel"})
        {
            var r=new ManualRig(15);
            using(var e=r.Checked(true))
            {
                r.Fault=fault;
                int frames=0;
                e.Reading=f=>{if(f.Commands.Any(v=>v>0))frames++;};
                var result=e.Run(r.Targets(),()=>frames>=4 || r.Time>70000 ||
                    (fault=="cancel" && r.At(1).Active),delegate{});
                int touched=fault=="invalid"?0:fault=="partial"?3:fault=="cancel"?2:4;
                Assert(result.Ok==(fault=="cancel") && r.Disposes==1 && r.Ends==1 && e.NextSlot==-1,
                    "failure outcome "+fault+" "+result.Summary);
                Assert(r.Released.SequenceEqual(Enumerable.Range(0,touched).Reverse()) &&
                    r.Slots.All(i=>r.At(i).Stops==r.At(i).Starts && !r.At(i).Active),
                    "restore all touched lanes on "+fault);
                if(fault=="release" || fault=="wrong recovery")
                    Assert(result.Summary.Contains("未能核实恢复"),"failed release visible");
            }
        }
    }
}
