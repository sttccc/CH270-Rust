// Exercise the production state machine with a shared virtual clock. No
// Computer, PawnIO service, physical headers or Windows Forms in this harness.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Threading;
using LibreHardwareMonitor.Hardware;

internal static partial class ProbeTests
{
    private sealed class ManualRig : ManualBank
    {
        internal sealed class Port : ProbeChannel
        {
            private readonly ManualRig rig;
            private readonly int id;
            private readonly long origin;
            internal bool Active;
            internal int Duty, Starts, Stops, DirectStarts;
            internal Port(ManualRig rig, int i) { this.rig=rig; id=i; Duty=26+i; origin=rig.Time; }
            internal override long Now { get { return rig.Time-origin; } }
            internal override void Wait(int ms)
            {
                if(ms<=0) throw new Exception("invalid wait");
                rig.Time+=ms;
            }
            internal override void CheckExclusive()
            {
                if(Active && rig.Fault=="conflict")throw new Exception("busy");
                if(!Active && rig.Fault=="busy startup")throw new Exception("busy startup");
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
                if(Active && rig.Fault=="delayed mode" && id==0 && rig.ModePolls++<2)
                    return new FanState(false,CurveEngine.ManualCommand(26),Read());
                var state=Read();
                int cmd=CurveEngine.ManualCommand(Duty);
                if(Active && rig.Fault=="changed" && id==3)cmd--;
                return new FanState(Active || (!rig.AllAutomatic && id!=0),cmd,state);
            }
            internal override void Pulse100(Func<bool> stop)
            {
                if(stop() || Active) throw new Exception("invalid pulse");
                Starts++;
                Active=true;
                Duty=100;
                if(rig.Fault=="partial" && id==2)throw new Exception("partial start");
            }
            internal override void BeginDirect(int value,Func<bool> stop)
            {
                if(stop() || Active || rig.Seed[id]!=value || value<1 || value>100)
                    throw new Exception("unexpected direct duty");
                DirectStarts++;
                Active=true;
                Duty=value;
                if(rig.Fault=="partial" && id==2)throw new Exception("partial start");
                if(rig.Fault=="late miss" && id==1)throw new ProbeBoard.MissingController(true);
                if(rig.Fault=="slow write" && id==0)rig.Time+=1550;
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
        internal bool AllAutomatic;
        internal Action<ManualFrame,string[]> RecoveryScript;
        internal int Cpu=49, SystemTemp=41, Applies, Ends, Disposes, Directs, Commits, Prepared, ModePolls, Samples;
        internal int[] Seed;
        internal readonly List<int> Released=new List<int>();
        private readonly int[] previous=new int[4], down=new int[4];
        private readonly string[] lastPlan=new string[4];
        internal int Gpu=56;
        internal Port At(int i) { return (Port)Channels[i]; }
        internal ManualRig(int mask) : base(mask)
        {
            foreach(int i in Slots) Channels[i]=new Port(this,i);
        }
        internal override void PrepareDirect(int[] duties)
        {
            Prepared++;
            Seed=duties;
            if(Fault=="prepare")throw new Exception("failed to rebind");
            if(Fault=="expired rebind")Time+=1500;
            if(Fault=="missing rebind" || Fault=="expired rebind" || Fault=="failed close")
                ProbeBoard.RequireController(1,new string[0],true);
            if(Fault=="wrong rebind")ProbeBoard.RequireController(1,new[]{"/lpc/nct6687dr/1"},true);
            if(Fault=="stale startup")
            {
                Time+=1550;
                foreach(int i in Slots) Channels[i]=new Port(this,i);
            }
            if(Fault=="changed startup")At(2).Duty+=8;
            if(Fault=="hot startup")Cpu=76;
        }
        internal override ManualFrame Sample(bool inspect)
        {
            Samples++;
            var frame=new ManualFrame();
            foreach(int i in Slots)
            {
                var c=At(i);
                if(c.Active && Fault=="slow")Time+=2200;
                if(!c.Active || Fault!="missing" || i!=1)frame.Readings[i]=c.Read();
                if(Fault=="settling" && Samples==1 && i==2)
                    frame.Readings[i]=new FanReading(1500,c.Duty,Cpu,SystemTemp);
                if(inspect)frame.States[i]=c.Inspect();
            }
            frame.Readings[Pump]=new FanReading(0,0,Cpu,SystemTemp);
            return frame;
        }
        internal override ManualFrame SampleRecovery(string[] errors)
        {
            var frame=base.SampleRecovery(errors);
            if(RecoveryScript!=null) RecoveryScript(frame,errors);
            return frame;
        }
        internal string Reply(string request)
        {
            if(request=="commit")
            {
                Commits++;
                if(Prepared!=1 || Slots.Any(i=>At(i).DirectStarts!=0)) throw new Exception("misplaced commit");
                if(Fault=="stop commit") return "stop";
                if(Fault=="invalid commit") return "go ";
                if(Fault=="broken commit") throw new System.IO.IOException("pipe interrupted");
                if(Fault=="late commit") Time+=1500;
                return "go";
            }
            if(request=="end")
            {
                Ends++;
                return "idle";
            }
            var p=request.Split(' ');
            if(p[0]=="direct")Directs++;
            if(p[0]=="apply")Applies++;
            if(Fault=="invalid") return "outputs -1 31:99 32:100 33:100 34:100";
            if(Fault=="extra") return "outputs -1 20:100 32:100 - -";
            if(Fault=="pipe" && p[0]=="next")throw new Exception("disconnected");
            int cpu=int.Parse(p[1]);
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
                int target=p[0]=="start" ? 100 : demand;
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
        public override void Dispose()
        {
            Disposes++;
            if(Fault=="failed close")throw new Exception("close failed");
        }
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
        var duties = new[]{26,34,37,48};
        Reject(()=>new ProbeBoard.InitialValue(1,0,2,4).PrepareDirect(duties),"misordered direct preload");
        Reject(()=>new ProbeBoard.InitialValue(0,1,2,4).PrepareDirect(new[]{26,0,37,48}),"zero preload");
        init.PrepareDirect(duties);
        Reject(()=>init.PrepareDirect(duties),"direct preload may only happen once");
        duties[0]=100;
        for(int i=0;i<16;i++)
        {
            string key=ProbeBoard.Chip+"/control/"+i+"/control/";
            int slot=Array.IndexOf(expected,i);
            string value=slot<0?"none":new[]{"26","34","37","48"}[slot];
            Assert(init.GetValue(key+"mode","none")=="none" && init.GetValue(key+"value","none")==value,
                "no preload of modes, pump or unselected channel "+i);
        }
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
        var login = new ManualProfiles(false,"manual2 real login "+preset,true);
        Assert(login.Login && login.Writable && login.Lines.All(line=>line.Automatic) &&
            login.Encode()==preset,"login profile starts automatic but persists no consent");
        Assert(!new ManualProfiles(false,"manual2 real ok "+preset,true).Login,"ordinary automatic window is idle");
        Reject(()=>new ManualProfiles(false,"manual2 real login "+preset),"manual window cannot use login token");
        Reject(()=>new ManualProfiles(false,"manual2 real login "+preset.Replace("80:100","80:10"),true),
            "login does not start with a descending curve");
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
    private static void ResponseTests()
    {
        const string balanced="5:2:5:8:4:2";
        const string points="/20:20,100:100";
        const string legacy="cpu@1"+points;
        foreach (string invalid in new[]{"","~"+balanced,balanced+"~","0:2:5:8:4:2","4:2:5:8:4:2",
            "9:2:5:8:4:2","5:6:5:8:4:2","5:2:0:8:4:2","5:2:11:8:4:2","5:2:5:0:4:2",
            "5:2:5:101:4:2","5:2:5:8:0:2","5:2:5:8:101:2","5:2:5:8:4:6","5:2:5:8:4",
            balanced+":1","5:-1:5:8:4:2","5:+2:5:8:4:2","5:02:5:8:4:2","5:2:5:8::2"})
            Reject(()=>AutoLine("cpu@1~"+invalid+points),"invalid response "+invalid);
        string longest="max@100~7:5:10:100:100:5/"+String.Join(",",Enumerable.Range(89,12).Select(i=>i+":100"));
        string four=String.Join(" ",Enumerable.Repeat(longest,4));
        string header="manual2 demo login "+four;
        string update="outputs 1100 100:100 100:100 100:100 100:100|set "+four;
        Assert(CurvePipe.ReadReply(new System.IO.StringReader(header+"\r\n"),1024)==header &&
            CurvePipe.ReadReply(new System.IO.StringReader(update+"\n"),1024)==update &&
            ("direct 1100 900 1100 "+four).Length<512 &&
            new ManualProfiles(true,header,true).Encode()==four,"maximum response tokens fit both pipe directions");
        var old=AutoLine(legacy).Target;
        Assert(old.Token==legacy && old.Response.Encode()=="1:0:3:100:5:0","legacy immediate profile and stable echo");

        var state=new ManualResponseState();
        var plan=AutoLine("max@1~"+balanced+points).Target;
        int input, demand;
        int last=state.Step(plan,400,390,0,out input,out demand);
        foreach (int cpu in new[]{800,900,400,400,400})
        {
            last=state.Step(plan,cpu,390,last,out input,out demand);
            Assert(last==40 && demand==40 && input==400,"no delayed ramp after two hot samples");
        }
        int n=0;
        foreach (int expected in new[]{40,40,48,56,64})
        {
            bool gpu=(n++%2)==0;
            last=state.Step(plan,gpu?400:800,gpu?800:400,last,out input,out demand);
            Assert(last==expected && demand==(n<3?40:80),"take maximum before median and limit rise");
        }
        foreach (int expected in new[]{64,64,64,64,60})
        {
            last=state.Step(plan,400,400,last,out input,out demand);
            Assert(last==expected,"sustained cooling, no delayed rise and limited fall");
        }
        var changed=AutoLine("max@1~5:0:1:8:4:2"+points).Target;
        last=state.Step(changed,850,390,last,out input,out demand);
        Assert(last==68 && input==850 && demand==85,"apply resets window but retains previous duty");
        foreach(int temp in new[]{870,870,870,871,871})
            state.Step(changed,temp,390,85,out input,out demand);
        Assert(input==850,"hysteresis holds inclusive boundary");
        state.Step(changed,871,390,85,out input,out demand);
        Assert(input==871,"hysteresis uses tenths of a degree");
        var raised=AutoLine("cpu@90~"+balanced+points).Target;
        Assert(state.Step(raised,400,-1,40,out input,out demand)==90,"floor applies even during rise delay");

        // Fixed vectors shared with the Rust tests. No reuse of Step or the
        // test rig's legacy arithmetic when supplying the parent messages.
        string[] tokens={legacy,"cpu@1~3:1:3:15:5:1"+points,"cpu@1~"+balanced+points,"cpu@1~7:3:8:5:3:3"+points};
        string[] answers={"40:40 40:40 40:40 40:40","80:80 40:40 40:40 40:40","80:80 80:55 40:40 40:40",
            "80:80 80:70 80:48 40:40","80:80 80:80 80:56 80:45","80:80 80:80 80:64 80:50"};
        foreach (var fault in new[]{"none","bad target","bad output"})
        {
            var rig=new ManualRig(15){Cpu=40};
            int tick=0;
            using (var engine=new ManualEngine((mask,package)=>rig,request=>{
                if (request=="commit" || request=="end") return rig.Reply(request);
                if (tick==answers.Length) return "stop";
                if (request!=(tick==0?"direct 400 410 -1 ":"next 800 610 -1 ")+String.Join(" ",tokens))
                    throw new Exception("unexpected response sample");
                string next=answers[tick++];
                if (tick==4 && fault!="none") next=next.Replace("80:48",fault=="bad target"?"81:48":"80:49");
                return "outputs -1 "+next;
            },false,true))
            {
                int frames=0;
                engine.Reading=f=>{frames++;rig.Cpu=80;rig.SystemTemp=61;};
                var result=engine.RunDirect(tokens.Select(t=>AutoLine(t).Target).ToArray(),()=>rig.Time>20000,delegate{});
                Assert(result.Ok==(fault=="none") && frames==(fault=="none"?answers.Length:3) &&
                    rig.Released.SequenceEqual(new[]{3,2,1,0}),"independent response verification "+fault+" "+result.Summary);
            }
        }

        // Two hot samples are already in all four histories. Editing only
        // lane zero starts its own delay, while the others ramp immediately.
        var updateRig=new ManualRig(15){Cpu=40};
        var before=Enumerable.Repeat(tokens[2],4).ToArray();
        string after=String.Join(" ",new[]{tokens[3],tokens[2],tokens[2],tokens[2]});
        int count=0;
        using (var engine=new ManualEngine((mask,package)=>updateRig,request=>{
            if (request=="commit" || request=="end") return updateRig.Reply(request);
            if (count==4) return "stop";
            if (count==3)
            {
                if (request!="apply 800 410 -1 "+after) throw new Exception("unexpected response change");
                return "outputs -1 80:40 80:48 80:48 80:48";
            }
            return "outputs -1 40:40 40:40 40:40 40:40"+(count==2?"|set "+after:"");
        },false,true))
        {
            engine.Reading=f=>{count++;updateRig.Cpu=80;};
            var result=engine.RunDirect(before.Select(t=>AutoLine(t).Target).ToArray(),()=>updateRig.Time>20000,delegate{});
            Assert(result.Ok && count==4 && updateRig.Released.Count==4,"response-only edit resets one lane "+result.Summary);
        }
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
                    Assert(f.Commands.SequenceEqual(new[]{76,82,90,27}),"CPU and GPU follow their own curves");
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

    private static void DirectTests()
    {
        // Use the pinned Control with a fake SYS_FAN1, and record every
        // mode/value event. Startup may emit only one event at the requested
        // duty, never a transient zero or 100% before the real command.
        var type=typeof(Computer).Assembly.GetType("LibreHardwareMonitor.Hardware.Control",true);
        var settings=new ProbeBoard.InitialValue(0,1,2,4);
        var sensor=(ISensor)new FakeSensor().GetTransparentProxy();
        settings.PrepareDirect(new[]{42,27,31,33});
        var c=(IControl)Activator.CreateInstance(type,sensor,settings,0f,100f);
        Assert(c.ControlMode==ControlMode.Undefined && c.SoftwareValue==27,"direct preload remains unarmed");
        var trace=new Events();
        foreach(var ev in type.GetEvents(BindingFlags.Instance | BindingFlags.NonPublic))
        {
            var handler=Delegate.CreateDelegate(ev.EventHandlerType,trace,typeof(Events).GetMethod("Capture"));
            ev.GetAddMethod(true).Invoke(c,new object[]{handler});
        }
        c.SetSoftware(27);
        c.SetDefault();
        Assert(String.Join(",",trace.Values)=="Software/27,Default/27","direct first mode event and restoration");

        var plans=new[]{"cpu@20/20:20,100:100","max@7/20:20,100:100",
            "gpu@20/20:20,100:100","max@60/20:20,100:100"}.Select(t=>AutoLine(t).Target).ToArray();
        foreach(string fault in new[]{"missing lane","fixed","descending","short","null","busy startup","invalid",
            "bad demand","bad command","bad input","gpu missing","prepare","stale startup","changed startup",
            "hot startup","cancel seed","cancel start","slow write","partial","cancel partial","changed",
            "missing","stall","slow","pipe","conflict","release","wrong recovery","stuck",
            "normal","settling","delayed mode","hot gpu"})
        {
            var r=new ManualRig(15){Fault=fault};
            var initial=(ManualTarget[])plans.Clone();
            if(fault=="missing lane")initial[3]=null;
            if(fault=="fixed")initial[2]=new ManualTarget(60,80);
            if(fault=="descending")initial[1]=AutoLine("max@20/20:50,70:49").Target;
            if(fault=="short")initial=initial.Take(3).ToArray();
            if(fault=="null")initial=null;
            if(fault=="delayed mode")initial[0]=AutoLine("cpu@20/20:26,100:26").Target;
            if(fault=="hot gpu")r.Gpu=82;
            int frames=0;
            using(var engine=new ManualEngine((mask,package)=>{
                Assert(mask==15 && package,"exact login headers and CPU package required");
                return r;
            },r.Reply,false))
            {
                engine.Reading=frame=>{
                    frames++;
                    if(frames==1)
                    {
                        int[] expected=fault=="hot gpu" ? new[]{49,82,82,82} :
                            new[]{fault=="delayed mode"?26:49,56,56,60};
                        Assert(frame.Commands.SequenceEqual(expected) && r.Seed.SequenceEqual(expected),
                            "login first output matches curve "+fault);
                        if(fault=="normal")r.Cpu=78;
                    }
                    if(frames==2 && fault=="normal")
                    {
                        Assert(frame.Commands.SequenceEqual(new[]{78,78,56,78}),"login CPU follows curve");
                        r.Cpu=49;
                    }
                    if(frames==3 && fault=="normal")
                        Assert(frame.Commands[0]==78,"login retained falling delay");
                };
                var result=engine.RunDirect(initial,()=>frames>=3 || r.Time>60000 ||
                    fault=="cancel start" || (fault=="cancel seed" && r.Prepared>0)
                    || (fault=="cancel partial" && r.At(1).Active),delegate{});
                bool running=new[]{"normal","settling","delayed mode","hot gpu"}.Contains(fault);
                bool success=running || fault=="cancel partial";
                int touched=fault=="slow write"?1:fault=="cancel partial"?2:fault=="partial"?3:
                    running || new[]{"changed","missing","stall","slow","pipe","conflict","release",
                    "wrong recovery","stuck"}.Contains(fault)?4:0;
                Assert(result.Ok==success && (!running || frames==3), "direct result "+fault+" "+result.Summary);
                Assert(r.Slots.All(i=>r.At(i).Starts==0 && r.At(i).DirectStarts==(i<touched?1:0)
                    && !r.At(i).Active) && r.Released.SequenceEqual(Enumerable.Range(0,touched).Reverse()),
                    "no pulse, no retry, restore touched outputs "+fault);
                Assert(r.Prepared<=1 && r.Directs<=1 && r.Directs==r.Ends && r.Commits==0 && engine.NextSlot<0,
                    "direct link ends without arming any trial "+fault);
                if(fault=="release" || fault=="wrong recovery")
                    Assert(result.Summary.Contains("未能核实恢复"),"login restoration failure reported "+fault);
            }
        }
    }

    private static void DiscoveryTests()
    {
        foreach (bool rebind in new[]{false,true})
        {
            string chip=ProbeBoard.Chip;
            ProbeBoard.RequireController(1,new[]{chip},rebind);
            foreach (var ids in new[]{new string[0],new[]{chip,chip},new[]{chip+"/wrong"},new[]{chip,chip+"/other"}})
            {
                try { ProbeBoard.RequireController(1,ids,rebind); throw new Exception("invalid inventory accepted"); }
                catch (InvalidOperationException e)
                {
                    Assert((e is ProbeBoard.MissingController)==(ids.Length==0) &&
                        e.Message.Contains(rebind?"重新绑定":"首次探测") &&
                        e.Message.Contains(ids.Length==0?"暂未枚举":ids.All(id=>id==chip)?"重复":"不匹配"),
                        "only an absent controller may retry, with the correct discovery phase");
                }
            }
            foreach (int boards in new[]{0,2})
            {
                try { ProbeBoard.RequireController(boards,new string[0],rebind); throw new Exception("invalid board count"); }
                catch (InvalidOperationException e) { Assert(!(e is ProbeBoard.MissingController),"ambiguous board is terminal"); }
            }
        }

        const string token="cpu@20~5:2:5:8:4:2/20:20,100:100";
        string header="manual2 real login "+String.Join(" ",Enumerable.Repeat(token,4));
        foreach (var fault in new[]{"mixed","probe","rebind","lock early","stop retry","stop wait","lock wait","bad wait",
            "broken wait","wrong probe","wrong rebind","expired rebind","failed close","busy after retry",
            "stop commit","lock after commit","late miss","cancel partial","release","wrong recovery","stall"})
        {
            int opens=0, ticks=0, waited=0, ends=0;
            bool firstMiss=fault=="busy after retry" || fault=="stop retry" || fault.EndsWith(" wait");
            bool stale=false;
            var retry=new List<string>();
            var rigs=new List<ManualRig>();
            ManualRig current=null;
            string final=null;
            Func<int,bool,ManualBank> open=(mask,package)=>{
                opens++;
                stale|=rigs.Any(r=>r.Disposes!=1) || mask!=15 || !package;
                if (fault=="wrong probe") ProbeBoard.RequireController(1,new[]{"/other"},false);
                if (fault=="probe" || (fault=="mixed" && (opens==1 || opens==3)) || firstMiss && opens==1)
                    ProbeBoard.RequireController(1,new string[0],false);
                string cause=fault;
                if (fault=="rebind" || (fault=="mixed" && opens==2)) cause="missing rebind";
                if (fault=="busy after retry") cause="busy startup";
                current=new ManualRig(mask){Fault=cause,Cpu=opens==4?63:42};
                rigs.Add(current);
                return current;
            };
            Func<string,string> exchange=line=>{
                if (line==null) return header;
                if (line.StartsWith("result ")) { final=line; return "bye"; }
                if (line=="end") { ends++; return "idle"; }
                if (line.StartsWith("retry "))
                {
                    stale|=rigs.Any(r=>r.Disposes!=1 || r.Commits!=0 || r.Released.Count!=0);
                    stale|=retry.Count>=3 || ticks!=new[]{0,8,28}[retry.Count];
                    retry.Add(line);
                    return fault=="stop retry"?"stop":"wait";
                }
                if (line=="waiting")
                {
                    ticks++;
                    if (fault=="broken wait")throw new System.IO.IOException("closed pipe");
                    if (fault=="bad wait")return "wait ";
                    return fault=="stop wait" && ticks==2?"stop":"wait";
                }
                if (line.StartsWith("next ")) return "stop";
                return current.Reply(line);
            };
            int code=IntegratedFan.Serve(false,exchange,plans=>{
                using (var engine=new ManualEngine(open,exchange,false,true,ms=>{
                    stale|=ms!=250 || rigs.Any(r=>r.Disposes!=1);
                    waited+=ms;
                }))
                {
                    return engine.RunDirect(plans,()=>fault=="lock early" || fault=="lock wait" && waited>=250 ||
                        current!=null && (current.Time>20000 || fault=="lock after commit" && current.Commits>0 ||
                        fault=="cancel partial" && current.At(1).Active),delegate{});
                }
            });
            bool exhausted=fault=="probe" || fault=="rebind";
            bool full=fault=="mixed" || exhausted;
            bool cancelled=new[]{"lock early","stop retry","stop wait","lock wait","stop commit","lock after commit"}.Contains(fault);
            bool success=fault=="mixed" || cancelled;
            bool uncertain=new[]{"cancel partial","late miss","release","wrong recovery"}.Contains(fault);
            string state=uncertain?"uncertain":fault=="mixed" || fault=="stall"?"restored":"untouched";
            Assert((code==0)==success && final.StartsWith("result "+(success?"ok ":"error ")+state+" "),
                "session outcome "+fault+" "+final);
            Assert(!stale && rigs.All(r=>r.Disposes==1) && ends==(fault=="wrong probe" || fault=="lock early"?0:1),
                "end once, release before retry "+fault);
            Assert(opens==(full?4:fault=="busy after retry"?2:fault=="lock early"?0:1) &&
                retry.Count==(full?3:firstMiss?1:0),"bounded discovery "+fault);
            Assert(rigs.All(r=>r.Slots.All(i=>!r.At(i).Active && r.At(i).Starts==0 && r.At(i).DirectStarts<=1)) &&
                rigs.Sum(r=>r.Commits)<=1,"no retry beyond commit "+fault);
            if (full)
                Assert(ticks==68 && waited==17000 && retry.SequenceEqual(fault=="mixed"
                    ? new[]{"retry probe 1","retry rebind 2","retry probe 3"}
                    : Enumerable.Range(1,3).Select(n=>"retry "+fault+" "+n).ToArray()),"shared retry budget "+fault);
            if (fault=="mixed")
                Assert(rigs[0].Seed.All(d=>d==42) && rigs[1].Seed.All(d=>d==63) &&
                    rigs[1].Released.SequenceEqual(new[]{3,2,1,0}),"fresh inputs and curve history after rebind");
            if (fault=="stop wait" || fault=="lock wait" || fault=="stop retry")
                Assert(waited==(fault=="stop wait"?500:fault=="lock wait"?250:0),"interrupt waiting "+fault);
            if (exhausted)
                Assert(System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(final.Split(' ')[3])).Contains("已重试 3 次"),
                    "retry exhaustion reason "+fault);
        }
    }

    private static void IntegratedTests()
    {
        const string first="cpu@20/20:20,100:100";
        string initial=String.Join(" ",Enumerable.Repeat(first,4));
        const string mixed="20:40 21:61 max@22/20:20,100:100 gpu@23/20:20,100:100";
        const string fixedAll="20:65 21:65 22:65 23:65";
        const string header="manual2 real login ";
        var plans=new ManualProfiles(false,header+initial,true).Lines.Select(line=>line.Target).ToArray();
        var rig=new ManualRig(15);
        var trace=new List<string>();
        var frames=new List<ManualFrame>();
        var waits=new List<int>();
        string result=null;
        Func<string,string> reply=request=>{
            if(request==null) return header+initial;
            if(request.StartsWith("result ")) { result=request; return "bye"; }
            var fields=request.Split(' ');
            trace.Add(fields[0]+" "+String.Join(" ",fields.Skip(4)));
            if(request=="end" || request=="commit") return rig.Reply(request);
            if(trace.Count>=6) return "stop";
            var answer=rig.Reply(request);
            if(trace.Count==3) return answer+"|set "+mixed;
            if(trace.Count==4 || trace.Count==5) return answer+"|set "+fixedAll;
            return answer;
        };
        int code=IntegratedFan.Serve(false,reply,selected=>{
            using(var engine=new ManualEngine((mask,package)=>rig,reply,false,true))
            {
                engine.Reading=f=>{
                    frames.Add(f);
                    rig.Cpu=frames.Count==2 ? 78 : 49;
                };
                return engine.RunDirect(selected,()=>rig.Time>60000,delegate{},ms=>{
                    waits.Add(ms);
                    rig.Time+=ms;
                });
            }
        });
        Assert(waits.SequenceEqual(new[]{1000,1000,1000,1000}),"updates and parent stop use every next tick");
        Assert(trace.SequenceEqual(new[]{"direct "+initial,"commit ","next "+initial,"apply "+mixed,
            "apply "+fixedAll,"next "+fixedAll,"end "}),"integrated atomic changes and same-value next");
        Assert(frames.Count==4 && frames[1].Commands.SequenceEqual(new[]{49,49,49,49}) &&
            frames[2].Commands.SequenceEqual(new[]{44,61,78,56}) &&
            frames[3].Commands.SequenceEqual(new[]{65,65,73,65}),
            "integrated changes use fresh inputs and retain fixed falling limits");
        Assert(rig.Released.SequenceEqual(new[]{3,2,1,0}) && rig.Ends==1 && code==0 &&
            result.StartsWith("result ok restored ") &&
            System.Text.Encoding.UTF8.GetString(Convert.FromBase64String(result.Split(' ')[3])).Contains("已恢复"),
            "integrated final response after stop and release");

        foreach(string fault in new[]{"stop commit","invalid commit","broken commit","late commit","lock during commit"})
        {
            var r=new ManualRig(15){Fault=fault};
            using(var engine=new ManualEngine((m,p)=>r,r.Reply,false,true))
            {
                var outcome=engine.RunDirect(plans,()=>r.Time>10000 || fault=="lock during commit" && r.Commits>0,delegate{});
                Assert(outcome.Ok==(fault=="stop commit" || fault=="lock during commit") &&
                    r.Commits==1 && r.Ends==1 && r.Prepared==1 && r.Released.Count==0 &&
                    r.Slots.All(i=>r.At(i).DirectStarts==0 && r.At(i).Starts==0),
                    "commit cancellation or failure before any write "+fault+" "+outcome.Summary);
            }
        }

        foreach(string bad in new[]{"","- 20:40 20:40 20:40",mixed+" 20:40",mixed+"|set "+mixed,
            "20:40 20:40 20:40","20:40 20:40 20:40 30:29","20:40 20:40 20:40 20:101",
            "20:40 20:40 20:40 20:050","20:40 20:40 20:40 gpu@30/20:40,70:39",
            "20:40 20:40 20:40 gpu@30~5:2:5:0:4:2/20:40,70:50"})
        {
            var r=new ManualRig(15);
            using(var engine=new ManualEngine((m,p)=>r,request=>r.Reply(request)+
                (request.StartsWith("next ")?"|set "+bad:""),false,true))
            {
                var outcome=engine.RunDirect(plans,()=>r.Time>10000,delegate{});
                Assert(!outcome.Ok && r.Applies==0 && r.Released.Count==4 && r.Ends==1,
                    "bad update rejected without partial application "+bad);
            }
        }

        foreach(string fault in new[]{"stop direct","stop apply","legacy stop","legacy set","set direct",
            "end","release","pipe","busy startup","interrupted","gpu missing","bad command"})
        {
            var r=new ManualRig(15){Fault=fault};
            bool integrated=!fault.StartsWith("legacy");
            Func<string,string> respond=request=>{
                if(request=="end" && fault=="end") return "bad";
                if(request.StartsWith("direct "))
                {
                    if(fault=="stop direct" || fault=="legacy stop") return "stop";
                    if(fault=="set direct") return r.Reply(request)+"|set "+mixed;
                }
                if(request.StartsWith("next "))
                {
                    if(new[]{"stop apply","legacy set","gpu missing"}.Contains(fault))
                        return r.Reply(request)+"|set "+mixed;
                    if(fault!="pipe") return "stop";
                }
                if(request.StartsWith("apply ") && fault=="stop apply") return "stop";
                return r.Reply(request);
            };
            using(var engine=new ManualEngine((m,p)=>r,respond,false,integrated))
            {
                var outcome=engine.RunDirect(plans,()=>r.Time>10000 || fault=="interrupted" && r.At(3).Active,delegate{});
                bool early=new[]{"stop direct","legacy stop","set direct","busy startup","bad command"}.Contains(fault);
                Assert(outcome.Ok==new[]{"stop direct","stop apply","interrupted"}.Contains(fault) &&
                    r.Released.Count==(early?0:4) && r.Slots.All(i=>!r.At(i).Active && r.At(i).Starts==0),
                    "integrated stop and recovery "+fault+" "+outcome.Summary);
            }
        }
        foreach(string bad in new[]{"manual2 demo login "+initial,"manual2 real ok "+initial,header+mixed,
            "manual2 real invalid "+initial,"manual2 real login - - - -"})
        {
            bool run=false;
            result=null;
            code=IntegratedFan.Serve(false,request=>{
                if(request==null) return bad;
                result=request;
                return "bye";
            },selected=>{run=true;return new ProbeResult(true,"unexpected");});
            Assert(!run && code!=0 && result.StartsWith("result error untouched ") &&
                Convert.FromBase64String(result.Split(' ')[3]).Length>0,"integrated invalid header sends final result");
        }
        code=IntegratedFan.Serve(true,request=>request==null?"manual2 demo login "+initial:"idle",
            selected=>new ProbeResult(true,"ok",FanRecovery.Untouched));
        Assert(code!=0,"integrated final acknowledgement required");
        Assert(CurvePipe.ReadReply(new System.IO.StringReader("stop\r\n"),4)=="stop","bounded CRLF pipe input");
        foreach(string bad in new[]{"stop","stop\r","stop!\n","st\0p\n","a\rb\n"})
            Reject(()=>CurvePipe.ReadReply(new System.IO.StringReader(bad),4),"discard broken pipe frame");
    }

    private static void BoardRecoveryTests()
    {
        var plans=Enumerable.Range(0,4).Select(i=>AutoLine("cpu@20/20:20,100:100").Target).ToArray();
        foreach (string fault in new[]{"automatic load","delayed","read retry","manual mismatch","mode changed",
            "one bad lane","no pair","unstable","unstable sensor","stalled","manual rpm","expired","release"})
        {
            var rig=new ManualRig(15){Fault=fault,AllAutomatic=fault=="automatic load"};
            long start=-1, previous=-1;
            int rounds=0,frames=0;
            bool bounded=true;
            rig.RecoveryScript=(frame,errors)=>{
                if(start<0) start=rig.Time;
                bounded &= (previous<0 || rig.Time-previous>=500) &&
                    rig.Released.SequenceEqual(new[]{3,2,1,0}) &&
                    rig.Slots.All(i=>!rig.At(i).Active && rig.At(i).StopRequested==null &&
                        rig.At(i).AccessUntil>rig.At(i).Now && rig.At(i).AccessUntil<=start+15000);
                previous=rig.Time;
                rounds++;
                var cpu=frame.States[0];
                var sys=frame.States[1];
                if(fault=="automatic load")
                {
                    foreach (int i in rig.Slots)
                    {
                        var current=new FanReading(1850+10*rounds+i,64+rounds,77,52);
                        frame.Readings[i]=current;
                        frame.States[i]=new FanState(false,160+rounds,current);
                    }
                }
                if(fault=="delayed")
                {
                    if(rounds<=3) frame.States[0]=new FanState(true,cpu.Command,cpu.Feedback);
                    if(rounds<=5) frame.States[1]=new FanState(true,sys.Command-1,sys.Feedback);
                    if(rounds<=6) frame.Readings[2]=new FanReading(2300,65,54,41);
                }
                if(fault=="read retry")
                {
                    if(rounds==2) errors[1]="接口报告缺失";
                    if(rounds==3) throw new TimeoutException("总线忙");
                }
                if(fault=="manual mismatch")
                {
                    frame.States[0]=new FanState(true,cpu.Command,cpu.Feedback);
                    frame.States[1]=new FanState(true,sys.Command+1,sys.Feedback);
                    var duty=new FanReading(962,31,49,41);
                    frame.Readings[2]=duty;
                    frame.States[2]=new FanState(true,frame.States[2].Command,duty);
                    frame.States[3]=new FanState(false,frame.States[3].Command,frame.States[3].Feedback);
                }
                if(fault=="mode changed")
                {
                    if(rounds<=2) frame.Readings[2]=null;
                    else frame.States[0]=new FanState(true,cpu.Command,cpu.Feedback);
                }
                if(fault=="one bad lane") errors[1]="接口报告缺失";
                if(fault=="no pair" && rounds%2==0) frame.Readings[1]=null;
                if(fault=="unstable sensor")
                    frame.Readings[0]=new FanReading(rounds%2==0?855:1065,26,49,41);
                if(fault=="stalled" || fault=="manual rpm")
                {
                    int id=fault=="stalled"?0:1;
                    var rpm=new FanReading(id==0?0:1880,26+id,49,41);
                    frame.Readings[id]=rpm;
                    frame.States[id]=new FanState(id!=0,frame.States[id].Command,rpm);
                }
                if(fault=="unstable" && rounds%2==0)
                {
                    var fast=new FanReading(2400,72,63,48);
                    frame.Readings[0]=fast;
                    frame.States[0]=new FanState(false,183,fast);
                }
                if(fault=="expired") rig.Time+=ProbeChannel.SampleMs+1;
            };
            using(var engine=new ManualEngine((m,p)=>rig,rig.Reply,false,true))
            {
                engine.Reading=f=>{frames++;};
                var result=engine.RunDirect(plans,()=>frames>=1 || rig.Time>5000,delegate{});
                bool ok=fault=="automatic load" || fault=="delayed" || fault=="read retry";
                Assert(result.Ok==ok && result.Recovery==(ok ? FanRecovery.Restored : FanRecovery.Uncertain),
                    "full bank recovery "+fault+" "+result.Summary);
                Assert(bounded && rounds>=2 && rig.Time-start<=15000 && rig.Ends==1 &&
                    rig.Slots.All(i=>rig.At(i).Stops==1 && rig.At(i).DirectStarts==1 && rig.At(i).Starts==0 &&
                        rig.At(i).AccessUntil==0),"one shared window, no extra writes "+fault);
                if(fault=="automatic load") Assert(rounds==2 && rig.Time-start==500 &&
                    result.Summary.Contains("SYS_FAN1  ·  已恢复原自动模式  ·  1871 RPM / 66%"),
                    "fresh firmware curve, not login RPM or software command");
                if(fault=="delayed") Assert(rounds==8,"late mode, command and output require two new samples");
                if(fault=="read retry") Assert(rounds==5,"bad reads interrupt consecutive checks");
                if(fault=="manual mismatch") Assert(result.Summary.Contains("应为自动模式") &&
                    result.Summary.Contains("原手动指令") && result.Summary.Contains("输出未回到原手动指令") &&
                    result.Summary.Contains("应为手动模式") && result.Summary.Contains("962 RPM / 31%"),
                    "per-lane mode, raw command, duty and observed values "+result.Summary);
                if(fault=="one bad lane") Assert(result.Summary.Contains("SYS_FAN1  ·  未能核实恢复，回读失败，接口报告缺失") &&
                    result.Summary.Contains("CPU_FAN  ·  已恢复") && result.Summary.Contains("SYS_FAN2  ·  已恢复") &&
                    result.Summary.Contains("SYS_FAN4  ·  已恢复"),"local report error does not mask peers");
                if(fault=="expired") Assert(result.Summary.Contains("采样超时"),"late reads rejected");
                if(fault=="release") Assert(result.Summary.Contains("释放失败") && rounds==2,
                    "good readbacks must not hide a release failure");
            }
        }
    }

    private static void IntegratedWaitTests()
    {
        foreach (bool early in new[]{true,false})
        {
            var session=new IntegratedFan();
            if(early) session.Interrupt();
            using(var ready=new ManualResetEvent(false))
            {
                var worker=new Thread(()=>{ready.Set();session.WaitForInterrupt(10000);});
                worker.IsBackground=true;
                worker.Start();
                Assert(ready.WaitOne(2000),"session wait thread");
                if(!early)
                {
                    Assert(SpinWait.SpinUntil(()=>(worker.ThreadState & ThreadState.WaitSleepJoin)!=0,2000),
                        "session entered wait");
                    session.Interrupt();
                }
                Assert(worker.Join(2000),"no lost session interruption "+early);
            }
        }
        var plans=Enumerable.Range(0,4).Select(i=>AutoLine("cpu@20/20:20,100:100").Target).ToArray();
        foreach(string scenario in new[]{"normal","early wake","suspend","late","conflict"})
        {
            var rig=new ManualRig(15);
            var waits=new List<int>();
            var frames=new List<long>();
            bool stopped=false;
            using(var engine=new ManualEngine((m,p)=>rig,rig.Reply,false,true))
            {
                engine.Reading=f=>frames.Add(rig.Time);
                var result=engine.RunDirect(plans,()=>stopped || frames.Count>=2 || rig.Time>10000,delegate{},ms=>{
                    waits.Add(ms);
                    if(scenario=="conflict") rig.Fault="conflict";
                    if(scenario=="suspend") stopped=true;
                    else if(scenario=="late") rig.Time+=2001;
                    else rig.Time+=(scenario=="early wake" && waits.Count==1) ? 300 : ms;
                });
                Assert(result.Ok==(scenario!="late" && scenario!="conflict") && result.Recovery==FanRecovery.Restored &&
                    rig.Released.SequenceEqual(new[]{3,2,1,0}),"session wait restores "+scenario+" "+result.Summary);
                Assert(waits.SequenceEqual(scenario=="early wake" ? new[]{1000,700} : new[]{1000}),
                    "session waits until deadline "+scenario);
                if(scenario=="late" || scenario=="suspend" || scenario=="conflict")
                    Assert(frames.Count==1,"no frame after interrupt or timeout "+scenario);
                else Assert(frames.Count==2 && frames[1]-frames[0]==1000,"one second session interval "+scenario);
            }
        }
    }

    private static void ManualTests()
    {
        DelayedTelemetry();
        ManualMappingAndEditor();
        ResponseTests();
        AutoTests();
        DirectTests();
        DiscoveryTests();
        IntegratedTests();
        IntegratedWaitTests();
        BoardRecoveryTests();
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
                        hot=r.Slots.All(i=>frame.Commands[i]==(i==applyTo?84:31+i));
                        r.SystemTemp=41;
                    }
                };
                var result=e.Run(r.Targets(),()=>frames>=20 || r.Time>90000,delegate{});
                Assert(result.Ok && minimum && changed && hot && r.Applies==1 && frames==20,
                    "independent preset and lower limit survive hot board "+mask+" "+result.Summary);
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
