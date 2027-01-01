// Offline regression tests. Do not create a Computer, access PawnIO or open a UI.
using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Runtime.Remoting.Messaging;
using System.Runtime.Remoting.Proxies;
using System.Text;
using System.Threading;
using LibreHardwareMonitor.Hardware;

internal static partial class ProbeTests
{
    private static int passed;
    private static void Assert(bool ok, string name)
    {
        if (!ok) throw new Exception("Failed: " + name);
        passed++;
    }

    private static void Reject(Action test, string name)
    {
        try { test(); }
        catch (Exception) { passed++; return; }
        throw new Exception("Accepted: " + name);
    }

    // This is the actual pinned LHM Control class with a transparent fake sensor.
    // Catch regressions where entering manual mode briefly outputs zero first.
    private sealed class FakeSensor : RealProxy
    {
        public FakeSensor() : base(typeof(ISensor)) {}
        public override IMessage Invoke(IMessage message)
        {
            var call = (IMethodCallMessage)message;
            if (call.MethodName == "GetType")
                return new ReturnMessage(typeof(ISensor), null, 0, call.LogicalCallContext, call);
            if (call.MethodName != "get_Identifier") throw new NotSupportedException(call.MethodName);
            return new ReturnMessage(new Identifier("lpc", "nct6687dr", "0", "control", "10"),
                null, 0, call.LogicalCallContext, call);
        }
    }

    private sealed class Events
    {
        internal readonly List<string> Values = new List<string>();
        public void Capture(object sender)
        {
            var c = (IControl)sender;
            Values.Add(c.ControlMode + "/" + c.SoftwareValue);
        }
    }

    private static void InitialControl()
    {
        var settings = new ProbeBoard.InitialValue(1);
        Assert(!settings.Contains(ProbeBoard.Chip + "/control/10/control/mode"), "never initialize mode");
        Assert(!settings.Contains(ProbeBoard.Chip + "/control/11/control/value"), "leave other outputs alone");
        var type = typeof(Computer).Assembly.GetType("LibreHardwareMonitor.Hardware.Control", true);
        var sensor = (ISensor)new FakeSensor().GetTransparentProxy();
        var c = (IControl)Activator.CreateInstance(type, sensor, settings, 0f, 100f);
        Assert(c.ControlMode == ControlMode.Undefined && c.SoftwareValue == 100, "preloaded, not armed");
        var trace = new Events();
        foreach (var ev in type.GetEvents(BindingFlags.Instance | BindingFlags.NonPublic))
        {
            var handler = Delegate.CreateDelegate(ev.EventHandlerType, trace, typeof(Events).GetMethod("Capture"));
            ev.GetAddMethod(true).Invoke(c, new object[] { handler });
        }
        c.SetSoftware(100);
        c.SetDefault();
        Assert(String.Join(",", trace.Values) == "Software/100,Default/100", "no transient zero");
        c.SetSoftware(100);
        c.SetSoftware(95);
        c.SetSoftware(95);
        c.SetDefault();
        Assert(String.Join(",", trace.Values) == "Software/100,Default/100,Software/100,Software/95,Default/95",
            "same IControl re-arms at full speed once and retains last value after release");
        // Cross-check every slider value against the real pinned conversion
        // using only an in-memory control. No SuperIO instance is created.
        var asByte = type.Assembly.GetType("LibreHardwareMonitor.Hardware.Motherboard.SuperIOHardware", true)
            .GetMethod("GetSoftwareValueAsByte", BindingFlags.Static | BindingFlags.NonPublic);
        for (int duty = 1; duty <= 100; duty++)
        {
            c.SetSoftware(duty);
            byte expected = (byte)asByte.Invoke(null, new object[] { c });
            Assert(CurveEngine.ManualCommand(duty) == expected && Math.Round(expected / 2.55) == duty,
                "library PWM conversion " + duty);
        }
    }

    private static string Report(byte[] data)
    {
        var text = new StringBuilder("Hardware Monitor Registers\n\n        00 01 02 03 04 05 06 07 08 09 0A 0B 0C 0D 0E 0F\n\n");
        for (int i = 0; i < data.Length; i += 16)
        {
            text.AppendFormat(" {0:X4}  ", i);
            for (int j = 0; j < 16; j++) text.AppendFormat(" {0:X2}", data[i+j]);
            text.AppendLine();
        }
        return text.ToString();
    }

    private static void Mapping()
    {
        const string maker = "Micro-Star International Co., Ltd.";
        const string model = "MPG B850M EDGE TI MAX WIFI (MS-7E92)";
        string version = typeof(Computer).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>().InformationalVersion;
        Assert(ProbeBoard.Supported(maker, model, version), "pinned revision");
        Assert(!ProbeBoard.Supported("Other", model, version) && !ProbeBoard.Supported(maker, model, "next") &&
               !ProbeBoard.Supported(maker, "MS-7E92", version), "unsupported board or revision");
        Assert(ProbeBoard.Conflict("fanCONTROL") && ProbeBoard.Conflict("ArgusMonitor") &&
               !ProbeBoard.Conflict("ch270-sensors"), "process filter");
        foreach (var name in new[] { "FanControl.Service", "FanControlService", "MSI_CoolingWizard_Service", "MSI.UserScenario" })
            Assert(ProbeBoard.Conflict(name), name);
        foreach (int header in new[] { -9, -8, -1, 0, 5, 6, 99 })
            Reject(() => ProbeBoard.Index(header), "out of range " + header);
        Reject(() => ProbeBoard.Parse(null, 1), "empty report");
        Reject(() => ProbeBoard.Parse(Report(new byte[4096]), 1), "bus read of zeros");
        var registers = Enumerable.Range(0, 4096).Select(i => (byte)i).ToArray();
        string raw = Report(registers).TrimEnd('\r','\n');
        Assert(ProbeBoard.ReportBytes(raw).SequenceEqual(registers), "all register bytes, no final newline");
        foreach (string newline in new[] { "\n", "\r", "\r\n" })
        {
            string varied = raw.Replace("\r\n", "\n").Replace("\n", newline)
                .Replace(" 0FF0   F0 F1", "   0FF0 f0   f1") + "   ";
            Assert(ProbeBoard.ReportBytes(varied).SequenceEqual(registers), "register row spacing, hex case and EOL");
        }
        foreach (string prefix in new[] { "0ff0 F0 F1", "0FE0 F0 F1", "0FF00 F0 F1", "0FF0F0 F1",
            "0FF0 F0\tF1", "0FF0 F0F1", "0FF0 F1", "0FF0 F0 F1 F2", "0FF0 F F1", "0FF0 F00 F1", "0FF0 G0 F1" })
            Reject(() => ProbeBoard.ReportBytes(raw.Replace("0FF0   F0 F1",prefix)), "malformed register row "+prefix);
        Reject(() => ProbeBoard.ReportBytes(raw.Substring(0,raw.Length-1)+"G"), "malformed final register");
        int[] tach = { 0x15e, 0x15c, 0x15a, 0x158 };
        int[] commands = { 0x265, 0x264, 0x263, 0x262 };
        int[] outputs = { 0xe05, 0xe04, 0xe03, 0xe02 };
        int[] manual = { 128, 64, 32, 16 };
        var data = new byte[4096];
        data[0x100] = 40;
        data[0x102] = 32;
        for (int i = 0; i < 4; i++)
        {
            data[tach[i]] = 4;
            data[tach[i]+1] = (byte)i;
            data[commands[i]] = (byte)(50 + i);
            data[outputs[i]] = (byte)(80 + 10*i);
        }
        for (int i = 0; i < 4; i++)
        {
            data[0x80f] = (byte)manual[i];
            var report = Report(data);
            for (int j = 0; j < 4; j++)
            {
                var state = ProbeBoard.Parse(report, j + 1);
                Assert(state.Manual == (i == j) && state.Command == 50 + j && state.Feedback.Rpm == 1024 + j &&
                    state.Feedback.Duty == Math.Round((80 + 10*j)/2.55), "isolated SYS_FAN " + (j+1));
            }
        }
        string valid = Report(data);
        Reject(() => ProbeBoard.Parse(valid.Substring(0, valid.Length - 60), 1), "short report");
        Reject(() => ProbeBoard.Parse(valid.Replace(" 0800  ", " 0810  "), 1), "duplicate row");
        Reject(() => ProbeBoard.Parse(valid.Replace(" 0260  ", " 0260   GG "), 1), "invalid bytes");
        foreach (var mode in new byte[] { 0, 255 })
        {
            data[0x80f] = mode;
            Reject(() => ProbeBoard.Parse(Report(data), 1), "unreadable mode " + mode);
        }
    }

    private sealed class Fake : ProbeChannel
    {
        internal string Fault;
        internal int Pulses, Releases, Checks, Reads;
        internal long Time, RequestedAt, ReleasedAt;
        internal bool Active { get { return Pulses > Releases; } }
        internal override long Now { get { return Time; } }
        internal override void Wait(int ms) { Time += ms; }
        internal override void CheckExclusive()
        {
            if (Fault == "conflict" || (Fault == "competing" && Active)) throw new Exception(Fault);
        }
        internal override FanState Inspect()
        {
            if (Active) throw new Exception("expensive inspection during pulse");
            Checks++;
            if (Fault == "late report") Time += 3000;
            if (Fault == "missing report" || (Releases > 0 && Fault == "lost report")) throw new Exception(Fault);
            return new FanState(Fault == "manual" || (Releases > 0 && Fault == "stuck"),
                Releases > 0 && Fault == "different" ? 123 : 0,
                Fault == "stale" || (Releases > 0 && Fault == "unstable")
                    ? new FanReading(1700, 100, 43, 32) : new FanReading(900, 28, 43, 32));
        }
        internal override FanReading Read()
        {
            Reads++;
            if (Active && Fault == "disconnected") throw new Exception(Fault);
            if (Active && Fault == "slow bus") Time += 1500;
            int rpm = Active && Fault != "flat" ? 1700 : 900;
            if (Fault == "no rpm" || (Active && Fault == "stall")) rpm = 0;
            if (Reads == 2 && Fault == "unstable rpm") rpm = 1350;
            int duty = (Active && Fault != "no output") || Fault == "max" ? 100 : 28;
            float cpu = Fault == "missing temp" ? float.NaN : Active && Fault == "hot" ? 92 : 43;
            return new FanReading(rpm, duty, cpu, Fault == "bad board" ? 80 : 32);
        }
        internal override void Pulse100(Func<bool> cancelled)
        {
            RequestedAt = Now;
            Pulses++;
            if (Fault == "write") throw new Exception(Fault);
            if (Fault == "blocked") Time += 2200;
        }
        internal override void Release()
        {
            ReleasedAt = Now;
            Releases++;
            if (Fault == "release") throw new Exception(Fault);
        }
        internal ProbeResult Test(bool pulse)
        {
            return Probe.Execute(this, pulse, () => Fault == "cancel" || (Fault == "stop" && Active && Now >= 950),
                delegate { if (Active && Fault == "dead ui") throw new Exception(Fault); });
        }
    }

    // One device per session. Simulate a manual baseline even after the
    // competing services have stopped. Never instantiate a real board here.
    private class CurveFan : ProbeChannel
    {
        internal string Fault;
        internal bool Automatic;
        internal int Starts, Releases, Applied, Duty = 26, Checks, Disposals;
        public override void Dispose() { Disposals++; }
        internal void BeginControlPhase(string scenario)
        {
            Assert(Starts == 1 && Releases == 1 && Duty == 26 && Disposals == 0,
                "same restored device before control " + scenario);
            // Assertions below count operations since the verified trial.
            Starts = Releases = Applied = Checks = 0;
            Fault = scenario;
        }
        internal long Time, StartTime;
        internal bool Active { get { return Starts != Releases; } }
        internal override long Now { get { return Time; } }
        internal override void Wait(int ms) { Time += ms; }
        internal override void CheckExclusive()
        {
            if (Fault == "restarted service" && Active) throw new Exception(Fault);
        }
        internal override FanReading Read()
        {
            if (Releases > 0 && Fault == "end read") throw new Exception(Fault);
            if (Active && Fault == "late") Time += 2100;
            int rpm = Active && Fault == "stall" ? 0 : (Duty == 26 ? 967 : 1850);
            return new FanReading(rpm, Active && Fault == "drift" ? 36 : Duty,
                Active && Fault == "missing" ? float.NaN : Active && Fault == "spike" ? 82 :
                Active && Fault == "hot" ? 85 : 50, 42);
        }
        internal override FanState Inspect()
        {
            Checks++;
            var r = Read();
            if (Active && Fault == "spike") r = new FanReading(r.Rpm, r.Duty, 78, 42);
            bool manual = !Automatic || Active;
            if (Active && Fault == "mode lost") manual = false;
            int command = (int)Math.Round(Duty * 2.55);
            if (Fault == "bad command" || (Releases > 0 && Fault == "not restored") ||
                (Active && Fault == "overwrite")) command = 1;
            return new FanState(manual, command, r);
        }
        internal override void Pulse100(Func<bool> cancelled)
        {
            Starts++; Duty = 100; StartTime = Time;
            if (Fault == "partial") throw new Exception(Fault);
        }
        internal override void Apply(int duty, Func<bool> cancelled)
        {
            Applied++;
            Duty = duty;
            if (Fault == "apply") throw new Exception(Fault);
        }
        internal override void Release()
        {
            Releases++; Duty = 26;
            if (Fault == "release") throw new Exception(Fault);
        }
        internal bool Cancel() { return Active && Now - StartTime >= 8500; }
        internal string Estimate(string request)
        {
            if (request == null) return "curve2 demo mix 50";
            if (request.StartsWith("begin ")) return "target 100 40 500";
            if (Fault == "EOF") throw new System.IO.IOException("pipe");
            if (Fault == "malformed") return "target 109 40 500";
            if (Fault == "missing GPU") return "error gpu";
            if (Fault == "floor") return "target 30 20 500";
            if (Fault == "slew") return "target 60 55 500";
            if (Fault == "late pipe") Time += 1700;
            if (Fault == "hot GPU") return "target 95 40 855";
            return "target " + (Duty - 5) + " 40 500";
        }
    }

    private sealed class PulseFan : CurveFan
    {
        internal long ReleasedAt;
        internal override void Release()
        {
            ReleasedAt = Now;
            base.Release();
        }
        internal override FanReading Read()
        {
            if (!Active) return base.Read();
            long ms = Now - StartTime;
            switch (Fault)
            {
                case "stuck baseline": return new FanReading(967, 26, 50, 42);
                case "flat rpm": return new FanReading(967, 100, 50, 42);
                case "unrelated duty": return new FanReading(1237, ms < 1600 ? 26 : 97, 50, 42);
                case "full then lost": return new FanReading(1237, ms < 1600 ? 100 : 26, 50, 42);
                case "separate samples":
                    // A rise while still at 26% cannot qualify a later flat 100% sample.
                    return ms <= 1600 ? new FanReading(1237, 26, 50, 42) : new FanReading(967, 100, 50, 42);
            }
            // First full output at 2.0 s, first qualifying RPM on the last poll at 2.8 s.
            if (ms <= 1600) return new FanReading(967, 26, 50, 42);
            return new FanReading(ms >= 2800 ? 1237 : 967, Fault == "threshold duty" ? 98 : 100, 50, 42);
        }
    }

    private static void PulseFeedback()
    {
        Action<string> log = delegate {};
        Func<bool> keep = () => false;
        foreach (string fault in new[] { "late full duty", "threshold duty", "stuck baseline", "flat rpm",
            "separate samples", "unrelated duty", "full then lost" })
        {
            var f = new PulseFan { Fault = fault };
            var baseline = Probe.Baseline(f, true, keep, log);
            var result = Probe.Pulse(f, baseline, keep, log);
            bool success = fault == "late full duty" || fault == "threshold duty";
            bool early = fault == "unrelated duty" || fault == "full then lost";
            Assert(result.Ok == success, "pulse " + fault + " " + result.Summary);
            Assert(f.Starts == 1 && f.Applied == 0 && f.Releases == 1, "single pulse " + fault);
            Assert(f.ReleasedAt - f.StartTime == (early ? 1600 : 3000), "pulse deadline " + fault);
        }
    }

    // Replay the manual SYS_FAN1 observation. Duty returns to 26% at release,
    // but the tach can still read 2043 RPM three seconds later. Keep the raw
    // register report separate so it cannot count as a second timed sample.
    private sealed class LaggingFan : CurveFan
    {
        internal long ReleasedAt, InspectedAt = -1;
        internal long LastPoll = -1;
        internal bool Regular = true;
        private int polls;
        internal void ResetPolls() { polls = 0; }

        internal override void Release()
        {
            base.Release();
            ReleasedAt = Now;
        }
        private int Rpm()
        {
            if (Active) return 1237;
            if (Releases == 0) return 966;
            long ms = Now - ReleasedAt;
            if (Fault == "stuck high") return 2043;
            if (Fault == "last sample only") return ms < 15000 ? 2043 : 966;
            if (Fault == "first dip" && polls == 1) return 966;
            if (ms >= 8000) return 966;
            // At 7.5 s the tach is still just outside the baseline tolerance.
            return 2043 - (int)Math.Max(0, ms - 3000) / 5;
        }
        internal override FanReading Read()
        {
            if (Releases > 0)
            {
                Regular &= polls == 0 ? Now - ReleasedAt <= 500 : Now - LastPoll == 500;
                LastPoll = Now;
                polls++;
            }
            return new FanReading(Rpm(), Duty, 50, 42);
        }
        internal override FanState Inspect()
        {
            if (Releases == 0) return base.Inspect();
            InspectedAt = Now;
            int rpm = Fault == "bad final report" ? 2043 : Rpm();
            return new FanState(true, (int)Math.Round(Duty * 2.55), new FanReading(rpm, Duty, 50, 42));
        }
    }

    private static void Recovery()
    {
        Action<string> log = delegate {};
        Func<bool> keep = () => false;
        foreach (bool follow in new[] { false, true })
        foreach (string fault in new[] { "slow decay", "first dip", "stuck high", "last sample only", "bad final report" })
        {
            string name = (follow ? "curve " : "pulse ") + fault;
            string scenario = follow ? "slow decay" : fault;
            LaggingFan f = null;
            using (var e = new CurveEngine(true, () => f = new LaggingFan { Fault = scenario },
                line => line == null ? "curve2 demo mix 50" : f.Estimate(line)))
            {
                Assert(e.Check(keep, log).Ok && f.Starts == 0, name + " baseline");
                var result = e.Test(keep, log);
                if (follow)
                {
                    Assert(result.Ok, name + " prerequisite pulse");
                    f.BeginControlPhase(fault);
                    f.ResetPolls();
                    result = e.Control(() => f.Cancel(), log);
                }
                bool timeout = fault == "stuck high" || fault == "last sample only";
                Assert(result.Ok == (!timeout && fault != "bad final report"), name + " " + result.Summary);
                Assert(f.Starts == 1 && f.Releases == 1 && f.Applied == (follow ? 8 : 0) &&
                    f.ReleasedAt - f.StartTime == (follow ? 8500 : 3000), name + " unchanged release deadline");
                long elapsed = f.Now - f.ReleasedAt;
                Assert(timeout ? elapsed >= 14500 && elapsed <= 15500 : elapsed == 8500, name + " observation time");
                Assert(f.Regular && f.LastPoll == f.Now, name + " poll spacing");
                Assert(f.InspectedAt == f.Now, name + " independent final report");
                if (timeout)
                    Assert(result.Summary.Contains("转速") &&
                        (result.Summary.Contains("请核实") || result.Summary.Contains("检查")), name + " warning");
                if (!result.Ok)
                {
                    var failed = f;
                    Assert(!e.Control(keep, log).Ok && f == failed, name + " failed recovery disarms");
                }
            }
        }
    }

    // Keep the initial raw reports distinct from the scheduled output read.
    // Only the control step uses this profile. Its prerequisite pulse is normal.
    private sealed class StartFan : CurveFan
    {
        internal readonly List<long> Reports = new List<long>();
        internal long FirstSample = -1, FirstApply = -1, ReleasedAt = -1;
        internal bool CheckedSample;
        private long Elapsed { get { return Now - StartTime; } }
        private bool Starting { get { return Fault != null && Active && Applied == 0; } }

        private FanState InitialState()
        {
            if ((Fault == "delayed start" && Elapsed >= 1250) || (Fault == "reverted" && Elapsed < 500))
                return new FanState(true, 255, base.Read());
            // Baseline command is 66. Even a one-count change must not be
            // mistaken for a still-pending write to the original controller.
            int command = Fault == "other command" ? 67 : Fault == "no output change" ? 255 : 66;
            return new FanState(Fault != "other mode", command,
                new FanReading(967, Fault == "other duty" ? 30 : 26, 50, 42));
        }
        internal override FanState Inspect()
        {
            if (!Starting) return base.Inspect();
            if (FirstSample < 0) Reports.Add(Elapsed);
            else CheckedSample = true;
            return InitialState();
        }
        internal override FanReading Read()
        {
            if (!Starting) return base.Read();
            if (FirstSample < 0) FirstSample = Elapsed;
            return InitialState().Feedback;
        }
        internal override void Apply(int duty, Func<bool> cancelled)
        {
            if (Applied == 0) FirstApply = Elapsed;
            base.Apply(duty, cancelled);
        }
        internal override void Release()
        {
            ReleasedAt = Elapsed;
            base.Release();
        }
        internal bool Stop() { return Cancel() || (Starting && Fault == "cancel start" && Elapsed >= 600); }
    }

    private static void StartFeedback()
    {
        Action<string> log = delegate {};
        Func<bool> keep = () => false;
        foreach (var fault in new[] { "delayed start", "never accepted", "reverted", "no output change",
            "other command", "other mode", "other duty", "cancel start" })
        {
            StartFan f = null;
            string scenario = null;
            using (var e = new CurveEngine(true, () => f = new StartFan { Fault = scenario },
                line => line == null ? "curve2 demo mix 50" : f.Estimate(line)))
            {
                Assert(e.Check(keep, log).Ok && e.Test(keep, log).Ok, "arm start " + fault);
                f.BeginControlPhase(fault);
                var result = e.Control(() => f.Stop(), log);
                bool accepted = fault == "delayed start";
                Assert(result.Ok == (accepted || fault == "cancel start"), fault + " " + result.Summary);
                Assert(f.Starts == 1 && f.Releases == 1 && (accepted ? f.Applied > 0 : f.Applied == 0),
                    "single initial command and release " + fault);
                string reports = String.Join(",", f.Reports);
                if (accepted)
                {
                    Assert(reports == "0,250,500,750,1000,1250", "read-only wait for start");
                    Assert(f.FirstSample >= 1250 && f.CheckedSample && f.FirstApply >= f.FirstSample,
                        "confirm output independently before reducing duty");
                }
                else if (fault == "never accepted")
                    Assert(reports == "0,250,500,750,1000,1250,1500,1750" && f.ReleasedAt == 1750 &&
                        result.Summary.Contains("未确认"), "bounded wait for unchanged start command");
                else if (fault == "reverted" || fault == "no output change")
                    Assert(result.Summary.Contains("首条指令曾确认") && reports == "0" && f.FirstSample == 1000 && f.CheckedSample &&
                        f.ReleasedAt == (fault == "reverted" ? 1000 : 1750), "verify first output " + fault);
                else if (fault == "cancel start")
                    Assert(f.FirstSample < 0 && f.ReleasedAt >= 600 && f.ReleasedAt <= 750, "cancel pending start");
                else
                    Assert(reports == "0" && f.ReleasedAt == 0, "reject changed start state " + fault);
            }
        }
    }

    // At the third step the command register already holds 85%, while both
    // output feedback sources still show the previous 90% until +1250 ms.
    private sealed class DelayedOutputFan : CurveFan
    {
        internal long SentAt = -1, InspectedAt = -1, AcknowledgedAt = -1, ReleasedAt = -1;
        internal bool EarlyWrite, ConflictDetected;
        internal readonly List<long> Samples = new List<long>();
        private bool Retrying { get { return Active && Duty == 85 && Now - SentAt >= 1100; } }

        internal override void Apply(int duty, Func<bool> cancelled)
        {
            if (Duty == 85 && AcknowledgedAt < 0) EarlyWrite = true;
            if (duty == 85) SentAt = Now;
            base.Apply(duty, cancelled);
        }
        internal override FanReading Read()
        {
            var r = base.Read();
            // The first sample after release can still show the last target.
            if (Applied == 3 && Now == ReleasedAt) return new FanReading(r.Rpm, 85, r.Cpu, r.Board);
            if (!Active || Duty != 85) return r;
            long elapsed = Now - SentAt;
            Samples.Add(elapsed);
            if (elapsed >= 1250 && Fault != "stuck output")
            {
                if (AcknowledgedAt < 0) AcknowledgedAt = Now;
                return r;
            }
            return new FanReading(Retrying && Fault == "lost rpm" ? 0 : r.Rpm,
                Fault == "unrelated output" ? 94 : 90,
                Retrying && Fault == "lost temperature" ? float.NaN : r.Cpu, r.Board);
        }
        internal override FanState Inspect()
        {
            var state = base.Inspect();
            if (!Active || Duty != 85) return state;
            if (InspectedAt < 0) InspectedAt = Now;
            return new FanState(Fault != "lost manual mode",
                Fault == "old command" ? (int)Math.Round(90 * 2.55) : state.Command, state.Feedback);
        }
        internal override void CheckExclusive()
        {
            if (Retrying && Fault == "new controller")
            {
                ConflictDetected = true;
                throw new InvalidOperationException(Fault);
            }
        }
        internal bool Stop() { return Cancel() || (Retrying && Fault == "cancel retry"); }
        internal override void Release()
        {
            ReleasedAt = Now;
            base.Release();
        }
    }

    private static void OutputFeedback()
    {
        Action<string> log = delegate {};
        Func<bool> keep = () => false;
        foreach (string fault in new[] { "delayed output", "stuck output", "old command", "lost manual mode",
            "unrelated output", "new controller", "cancel retry", "lost rpm", "lost temperature" })
        {
            DelayedOutputFan f = null;
            using (var e = new CurveEngine(true, () => f = new DelayedOutputFan { Fault = fault },
                line => line == null ? "curve2 demo mix 50" : f.Estimate(line)))
            {
                Assert(e.Check(keep, log).Ok && e.Test(keep, log).Ok, "arm " + fault);
                f.BeginControlPhase(fault);
                var result = e.Control(() => f.Stop(), log);
                bool clears = fault == "delayed output";
                Assert(result.Ok == (clears || fault == "cancel retry"), fault + " " + result.Summary);
                Assert(f.Starts == 1 && f.Releases == 1 && f.Duty == 26 && f.SentAt >= 0, "release " + fault);
                Assert(!f.EarlyWrite && (clears ? f.Applied >= 4 : f.Applied == 3), "hold at 85% " + fault);
                if (fault != "unrelated output")
                    Assert(f.InspectedAt - f.SentAt == 1000, "verify command before retry " + fault);
                long duration = f.ReleasedAt - f.SentAt;
                if (clears)
                    Assert(f.Samples.Contains(1150) && f.AcknowledgedAt - f.SentAt == 1300, "retry until 85% observed");
                else if (fault == "stuck output")
                {
                    Assert(duration >= 1600 && duration <= 1800, "bounded output retries");
                    Assert(result.Summary.Contains("目标") && result.Summary.Contains("85%") &&
                        result.Summary.Contains("实测") && result.Summary.Contains("90%"), "explain stuck output");
                }
                else if (fault == "old command" || fault == "lost manual mode" || fault == "unrelated output")
                    Assert(duration == 1000, "no grace for " + fault);
                else
                    Assert(duration >= 1100 && duration < 1250, "stop during retry " + fault);
                if (fault == "new controller") Assert(f.ConflictDetected, "recheck ownership during retry");
            }
        }
    }

    private static void Curves()
    {
        Action<string> log = delegate {};
        Func<bool> keep = () => false;
        Reject(() => new CurveEngine(false, () => null, line => "curve2 demo cpu 50"), "no demo to real");
        Reject(() => new CurveEngine(true, () => null, line => "curve2 real cpu 50"), "no real to demo");
        Reject(() => new CurveEngine(true, () => null, line => "curve2 demo fixed 0"), "zero fixed");
        using (var builtIn = new CurveEngine(true, () => null, line => "curve2 demo builtin 50"))
            Assert(builtIn.Builtin && builtIn.Profile.Contains("内置"), "unconfigured session discloses preset");
        var gate = new CurveFan();
        using (var e = new CurveEngine(true, () => gate, gate.Estimate))
        {
            Assert(!e.Test(keep, log).Ok && !e.Control(keep, log).Ok && gate.Starts == 0, "cannot skip inspection");
            gate.Fault = "bad command";
            Assert(!e.Check(keep, log).Ok && gate.Starts == 0, "manual command mismatch");
            gate.Fault = null;
            Assert(e.Check(keep, log).Ok && !e.Control(keep, log).Ok && gate.Starts == 0, "pulse mandatory");
            Assert(e.Check(keep, log).Ok, "inspect manual baseline");
            gate.Automatic = true;
            Assert(!e.Test(keep, log).Ok && gate.Starts == 0, "mode changed before pulse");
            gate.Fault = "not restored";
            Assert(e.Check(keep, log).Ok && !e.Test(keep, log).Ok && !e.Control(keep, log).Ok &&
                gate.Starts == 1 && gate.Releases == 1, "failed restoration disarms");
        }
        foreach (var fault in new[] { "manual", "auto", "hot", "hot GPU", "partial", "apply", "late", "missing",
            "bad command", "restarted service", "stall", "drift", "mode lost", "overwrite", "release", "not restored",
            "missing GPU", "malformed", "floor", "slew", "late pipe", "EOF", "closed", "changed", "end read", "spike" })
        {
            int opens = 0;
            CurveFan f = null;
            using (var e = new CurveEngine(true, () => {
                opens++;
                return f = new CurveFan { Automatic = fault == "auto" };
            }, line => line == null ? "curve2 demo mix 50" : f.Estimate(line)))
            {
                Assert(e.Check(keep, log).Ok && f.Starts == 0 && e.Test(keep, log).Ok && f.Releases == 1, "arm " + fault);
                f.BeginControlPhase(fault);
                if (fault == "changed") f.Automatic = true;
                var result = e.Control(() => f.Cancel() || (fault == "closed" && f.Active), log);
                bool success = fault == "manual" || fault == "auto" || fault == "hot" || fault == "hot GPU" || fault == "closed" || fault == "spike";
                int writes = fault == "bad command" || fault == "changed" ? 0 : 1;
                Assert(result.Ok == success && f.Starts == writes && f.Releases == writes, "release " + fault + " " + result.Summary);
                if (fault == "manual" || fault == "auto")
                    Assert(f.Applied == 8 && result.Summary.Contains(f.Automatic ? "自动" : "手动"), "normal ticks " + fault);
                if (fault == "end read") Assert(f.Checks == 6, "inspect despite missing last sample");
                if (fault == "spike" || fault == "hot" || fault == "hot GPU" || fault == "closed" || fault == "late pipe")
                    Assert(f.Applied == 0, "never lower " + fault);
                Assert(!e.Control(keep, log).Ok && opens == 1 && f.Disposals == 1, "one shot authorization " + fault);
            }
        }
    }

    private static void BusCoordination()
    {
        // An anonymous mutex only. Never touch LHM's global hardware mutex.
        using (var gate = new Mutex())
        using (var busy = new ManualResetEvent(false))
        using (var finish = new ManualResetEvent(false))
        {
            int calls = 0;
            var other = new Thread(delegate()
            {
                gate.WaitOne();
                busy.Set();
                finish.WaitOne(5000);
                gate.ReleaseMutex();
            });
            other.Start();
            try
            {
                Assert(busy.WaitOne(2000), "fake bus held");
                Reject(() => ProbeBoard.WithBus(gate, null, () => calls++), "busy prevents entry");
                Assert(calls == 0, "no write after bus timeout");
                var sample = new CurveFan();
                sample.LimitAccess(90, () => false);
                bool timedOut = false;
                try { ProbeBoard.WithBus(gate, null, () => calls++, channel: sample, step: "测试采样"); }
                catch (System.TimeoutException ex)
                {
                    timedOut = ex.Message.Contains("测试采样") && ex.Message.Contains("毫秒");
                }
                Assert(timedOut && calls == 0, "report busy operation, no blind write");
                int polls = 0;
                sample.LimitAccess(1500, () => ++polls >= 2);
                bool cancelled = false;
                try { ProbeBoard.WithBus(gate, null, () => calls++, channel: sample); }
                catch (OperationCanceledException) { cancelled = true; }
                Assert(cancelled && calls == 0 && polls == 2, "cancel while waiting for sensor read");
                ProbeBoard.WithBus(gate, null, () => calls++, true);
                Assert(calls == 1, "restore attempted once even under contention");
            }
            finally { finish.Set(); other.Join(); }
            Reject(() => ProbeBoard.WithBus(gate, () => true, () => calls++), "cancel before hardware call");
            Assert(calls == 1, "no write after cancellation");
            ProbeBoard.WithBus(gate, () => false, delegate
            {
                Assert(gate.WaitOne(0), "same-thread nested LHM wait");
                gate.ReleaseMutex();
                calls++;
            });
            Reject(() => ProbeBoard.WithBus(gate, null, () => { throw new Exception("hardware"); }), "I/O failure");
            bool free = false;
            var after = new Thread(delegate()
            {
                free = gate.WaitOne(250);
                if (free) gate.ReleaseMutex();
            });
            after.Start();
            after.Join();
            Assert(free && calls == 2, "bus available to a different thread on all exits");
            var stale = new CurveFan();
            stale.LimitAccess(1500, () => false);
            int checks = 0;
            Reject(() => ProbeBoard.WithBus(gate, () => {
                if (++checks == 2) stale.Time = 1500;
                return false;
            }, () => calls++, channel: stale), "expired data after lock acquisition");
            Assert(checks == 2 && calls == 2, "no change with stale telemetry");
        }

        // Reproduce a background poll longer than the former 200 ms guard.
        // No global objects and no hardware. Synchronize the start of the hold.
        using (var gate = new Mutex())
        using (var ready = new ManualResetEvent(false))
        using (var begin = new ManualResetEvent(false))
        {
            var other = new Thread(delegate()
            {
                gate.WaitOne();
                ready.Set();
                begin.WaitOne(5000);
                Thread.Sleep(320);
                gate.ReleaseMutex();
            });
            var sample = new CurveFan();
            int calls = 0;
            other.Start();
            try
            {
                Assert(ready.WaitOne(2000), "delayed fake bus held");
                sample.LimitAccess(1500, () => { begin.Set(); return false; });
                ProbeBoard.WithBus(gate, null, () => calls++, channel: sample);
                Assert(calls == 1 && sample.LongestBusWait >= 200, "single operation after transient contention");
            }
            finally { begin.Set(); other.Join(); }
        }
    }

    private sealed class BusyFan : CurveFan
    {
        internal bool CleanRelease, Interrupted;
        internal override FanReading Read()
        {
            if (Active && Applied == 1 && Fault == "busy sample") Time += 350;
            if (Active && Applied == 1 && Fault == "expired sample") Time += 1500;
            if (Active && Applied == 1 && Fault == "cancelled wait")
            {
                Interrupted = true;
                throw new OperationCanceledException();
            }
            return base.Read();
        }
        internal override void Release()
        {
            CleanRelease = AccessUntil == 0 && StopRequested == null;
            base.Release();
        }
    }

    private static void SampleBudget()
    {
        foreach (string fault in new[] { "busy sample", "expired sample", "cancelled wait" })
        {
            var f = new BusyFan();
            Func<bool> keep = () => false;
            Action<string> log = delegate {};
            using (var e = new CurveEngine(true, () => f, line => f.Estimate(line)))
            {
                Assert(e.Check(keep, log).Ok && e.Test(keep, log).Ok, "arm sample budget");
                f.BeginControlPhase(fault);
                var result = e.Control(() => f.Cancel() || f.Interrupted, log);
                Assert(f.CleanRelease && f.Releases == 1 && f.Starts == 1 && f.Duty == 26,
                    "recovery independent of expired deadline");
                Assert(result.Summary.Contains("末次核实") && result.Summary.Contains("已恢复"), "separate live and restored readings");
                if (fault == "cancelled wait") Assert(result.Ok && f.Applied == 1, "stop during bus wait");
                else if (fault == "busy sample") Assert(result.Ok && f.Applied >= 2, "transient wait recovered");
                else Assert(!result.Ok && f.Applied == 1 && result.Summary.Contains("过期"), "expired sample blocks further writes");
            }
        }
    }

    private static void SessionLifetime()
    {
        Func<bool> keep = () => false;
        Action<string> log = delegate {};
        foreach (string action in new[] { "recheck", "close", "stale check", "stale test", "stale during preflight",
            "changed command", "cancel before start", "mode changed", "reopen after stop" })
        {
            int opens = 0;
            CurveFan f = null;
            using (var engine = new CurveEngine(true, () => { opens++; return f = new CurveFan(); },
                line => line == null ? "curve2 demo mix 50" : f.Estimate(line)))
            {
                Assert(opens == 0 && engine.Check(keep, log).Ok && opens == 1 && f.Disposals == 0,
                    "lazy open " + action);
                var first = f;
                if (action == "recheck")
                    Assert(engine.Check(keep, log).Ok && opens == 2 && first.Disposals == 1 && first.Starts == 0,
                        "explicit recheck replaces old idle device");
                else if (action == "close")
                    engine.Reset();
                else if (action == "stale check" || action == "stale during preflight")
                {
                    f.Time += action == "stale check" ? 60000 : 59900;
                    Assert(!engine.Test(keep, log).Ok && f.Starts == 0, "expired preflight " + action);
                }
                else
                {
                    Assert(engine.Test(keep, log).Ok && first == f && f.Disposals == 0 &&
                        f.Starts == 1 && f.Releases == 1, "pulse retained channel " + action);
                    if (action == "stale test") f.Time += 60000;
                    if (action == "mode changed") f.Automatic = true;
                    if (action == "changed command") f.Fault = "bad command";
                    var result = engine.Control(() => action == "cancel before start" || f.Cancel(), log);
                    if (action == "reopen after stop")
                    {
                        Assert(result.Ok && f.Starts == 2 && f.Releases == 2 && f.Disposals == 1 &&
                            opens == 1, "one device through control");
                        Assert(engine.Check(keep, log).Ok && first != f && opens == 2 &&
                            f.Applied == 0 && f.Starts == 0, "fresh device for another session");
                    }
                    else Assert(!result.Ok && f.Starts == 1 && f.Applied == 0, "stale start rejected " + action);
                }
                Assert(first.Disposals == 1, "session closed exactly once " + action);
            }
            Assert(f.Disposals == 1, "no handle leak " + action);
        }
    }

    private sealed class SliderFan : CurveFan
    {
        internal readonly List<int> Writes = new List<int>();
        internal int Requests, Last = 100, LastSample = -1;
        internal bool StuckOutput, RevertCommand, WrongTarget, WrongDemand, Hot;
        internal bool Msi, BeforeChange;
        internal override bool MsiBackground { get { return Msi; } }
        internal override FanReading Read()
        {
            if (!Active || Starts < 2) return base.Read();
            return new FanReading(1400, StuckOutput && Duty == 91 ? 90 : Duty, Hot ? 84 : Msi ? 77 : 47, 40);
        }
        internal override FanState Inspect()
        {
            int value = RevertCommand && Duty == 91 ? 90 : Duty;
            if (Msi && Active && Starts == 2 && Requests == 3 && Duty == 95)
            {
                BeforeChange = true;
                if (Fault == "changed command") value = 96;
                if (Fault == "hot before change") Hot = true;
            }
            return new FanState(true, (byte)(value * 2.55f), Read());
        }
        internal override void Apply(int duty, Func<bool> cancelled)
        {
            Assert(!cancelled() && Active && Starts == 2 && LastSample == Requests, "write only after manual feedback");
            Writes.Add(duty);
            base.Apply(duty, cancelled);
        }
        internal string SimulateParent(string line)
        {
            if (line == null) return "curve2 demo gpu 50";
            var fields = line.Split(' ');
            Assert(fields.Length == 6 && fields[3] == "-1" && fields[4] == "40", "no GPU injection or profile in slider");
            bool begin = fields[0] == "manual-begin";
            Assert(begin || fields[0] == "manual-tick", "manual request type");
            int requested = Int32.Parse(fields[5]);
            if (!begin) { Requests++; LastSample = Requests; }
            Last = begin || Hot ? 100 : Math.Max(Last - 5, requested);
            return "target " + (WrongTarget && !begin ? 99 : Last) + " " +
                (WrongDemand && !begin ? requested + 1 : requested) + " -1";
        }
    }

    private static void MsiPolicy()
    {
        foreach (var name in new[] { "MSI_Center_Service", "MSI_Central_Service", "MSI.CentralServer", "MSI Center",
                                     "MSI_Case_Service", "CC_Engine_x64", "msi.centralserver.host" })
            Assert(MsiSession.Background(name) && !ProbeBoard.Conflict(name), "classify MSI background " + name);
        foreach (var name in new[] { "FanControl", "FanControl.Service", "FanControlService", "Cooling Wizard",
                                     "MSI.CoolingWizard", "MSI_SmartFan", "MSI.UserScenario" })
            Assert(!MsiSession.Background(name) && ProbeBoard.Conflict(name), "never exempt " + name);
        foreach (var name in new[] { "Cooling Wizard", "AI Cooling", "FROZR AI Cooling", "User_Scenario",
                                     "Fan Control", "MSI.CoolingWizard.exe", "SmartFAN", "UserScenario" })
            Assert(MsiSession.Cooling(name), "installed module " + name);
        foreach (var name in new[] { "Case", "Mystic Light", "SDK", "AI Engine", "Coreliquid", "Engine Lib" })
            Assert(!MsiSession.Cooling(name), "unrelated package label " + name);
        Assert(MsiSession.CatalogOnly("Cooling Wizard", new[] { "ID" }, 0, 3001), "known catalog ID only");
        Assert(!MsiSession.CatalogOnly("Cooling Wizard", new[] { "ID", "Version" }, 0, 3001) &&
               !MsiSession.CatalogOnly("Cooling Wizard", new[] { "ID" }, 1, 3001) &&
               !MsiSession.CatalogOnly("Cooling Wizard", new[] { "ID" }, 0, 3002) &&
               !MsiSession.CatalogOnly("User Scenario", new[] { "ID" }, 0, 3001), "ambiguous modules blocked");

        var ids = new[] { "MSI.CentralServer:11", "MSI_Central_Service:22" };
        int calls = 0;
        Func<string> known = () => { calls++; return null; };
        var empty = new MsiSession(true);
        empty.Check(new string[0], known);
        Assert(!empty.Present && calls == 0, "skip MSI inventory without MSI");
        Reject(() => empty.Check(ids, known), "new background after inspection");
        Reject(() => new MsiSession(false).Check(ids, known), "generic pulse remains exclusive");
        var session = new MsiSession(true);
        session.Check(ids, known);
        session.Check(new[] { ids[1], ids[0] }, known);
        Assert(session.Present && calls == 2, "stable identities, modules rechecked on each tick");
        Reject(() => session.Check(ids, () => "unknown"), "no module inventory");
        Reject(() => session.Check(ids, () => "Cooling Wizard"), "module installed after confirmation");
        Reject(() => session.Check(new[] { ids[0], "MSI_Central_Service:23" }, known), "restarted MSI service");
        Reject(() => session.Check(new string[0], known), "background stopped after inspection");
    }

    private static void MsiControl()
    {
        Func<bool> keep = () => false;
        Action<string> log = delegate {};
        foreach (string fault in new[] { "no consent", "appeared", "changed command", "hot before change", "normal" })
        {
            var f = new SliderFan { Msi = fault != "appeared", Fault = fault };
            using (var engine = new CurveEngine(true, () => f, f.SimulateParent))
            {
                engine.SetSlider(95);
                var check = engine.Check(keep, log, true);
                Assert(check.Ok && check.Summary.Contains("MSI") == f.Msi && f.Starts == 0, "preflight warning " + fault);
                f.Msi = true;
                var test = engine.Test(keep, log, fault != "no consent");
                if (fault == "no consent" || fault == "appeared")
                {
                    Assert(!test.Ok && f.Starts == 0 && !engine.MsiBackground && f.Disposals == 1, "no trial " + fault);
                    continue;
                }
                Assert(test.Ok && f.Starts == 1 && f.Releases == 1, "attended pulse " + fault);
                int frames = 0;
                engine.Running = sample => { if (++frames == 2) engine.SetSlider(90); };
                var result = engine.Control(() => frames >= 3, log);
                Assert(f.BeforeChange && f.Releases == 2 && f.Disposals == 1 && !engine.MsiBackground,
                    "check after a steady tick then release " + fault);
                string writes = String.Join(",", f.Writes);
                if (fault == "changed command") Assert(!result.Ok && writes == "95", "foreign command prevents a change");
                else Assert(result.Ok && writes == (fault == "normal" ? "95,90" : "95,100"), "verified update " + fault);
            }
        }
    }

    private static void ManualControl()
    {
        Func<bool> keep = () => false;
        Action<string> log = delegate {};
        foreach (string fault in new[] { "normal", "no command", "no output", "bad target", "bad demand", "heat" })
        {
            var f = new SliderFan { RevertCommand = fault == "no command", StuckOutput = fault == "no output",
                WrongTarget = fault == "bad target", WrongDemand = fault == "bad demand" };
            int opens = 0, frames = 0;
            using (var engine = new CurveEngine(true, () => { opens++; return f; }, f.SimulateParent))
            {
                Reject(() => engine.SetSlider(39), "slider minimum");
                Reject(() => engine.SetSlider(101), "slider maximum");
                engine.SetSlider(60);
                Assert(engine.Check(keep, log, true).Ok && f.Starts == 0 && f.Applied == 0 &&
                    engine.Test(keep, log).Ok && f.Releases == 1 && f.Applied == 0, "arm manual " + fault);
                engine.Running = sample =>
                {
                    frames++;
                    Assert(sample.Duty == (frames == 1 ? 100 : f.Writes[Math.Max(0, f.Writes.Count -
                        (sample.Target == sample.Duty ? 1 : 2))]), "show measured output separately");
                    if (frames == 2)
                    {
                        for (int percent = 100; percent >= 40; percent--) engine.SetSlider(percent);
                        engine.SetSlider(91);
                    }
                    if (frames == 4)
                    {
                        f.Hot = fault == "heat";
                        engine.SetSlider(f.Hot ? 40 : 98);
                    }
                    if (frames == 5 && f.Hot)
                        Assert(sample.Detail.Contains("高温保护") && sample.Target == 100, "manual high temperature");
                };
                var result = engine.Control(() => frames >= 6, log);
                bool good = fault == "normal" || fault == "heat";
                Assert(result.Ok == good && opens == 1 && f.Starts == 2 && f.Releases == 2 && f.Disposals == 1 &&
                    f.Duty == 26, "restore manual once " + fault + " " + result.Summary);
                string writes = String.Join(",", f.Writes);
                if (good) Assert(writes == (f.Hot ? "95,90,91,100" : "95,90,91,98") && frames == 6,
                    "latest slider, one-point change, no duplicate writes " + writes);
                else if (fault.StartsWith("no "))
                    Assert(writes == "95,90,91" && frames == 3 && result.Summary.Contains("91%"),
                        "one percent mismatch must block " + fault);
                else Assert(frames == 0 && f.Applied == 0, "no wrong or unconfirmed estimate " + fault);
            }
        }
    }

    private static int Main()
    {
        try { RunAll(); return 0; }
        catch (Exception e)
        {
            for (Exception cause = e; cause != null; cause = cause.InnerException)
                Console.Error.WriteLine(cause.GetType().Name + " " + cause.Message);
            return 1;
        }
    }

    private static void RunAll()
    {
        InitialControl();
        BusCoordination();
        SampleBudget();
        MsiPolicy();
        MsiControl();
        SessionLifetime();
        ManualControl();
        ManualTests();
        Mapping();
        Curves();
        PulseFeedback();
        Recovery();
        StartFeedback();
        OutputFeedback();
        var read = new Fake();
        Assert(read.Test(false).Ok && read.Pulses == 0 && read.Releases == 0, "preflight never writes");
        var success = new Fake();
        Assert(success.Test(true).Ok && success.Pulses == 1 && success.Releases == 1 && success.Checks == 2 &&
            success.ReleasedAt - success.RequestedAt == 3000, "deadline, recovery and verification");
        foreach (var fault in new[] { "manual", "conflict", "cancel", "late report", "missing report", "no rpm",
                "missing temp", "max", "bad board", "unstable rpm", "stale" })
        {
            var channel = new Fake { Fault = fault };
            Assert(!channel.Test(true).Ok && channel.Pulses == 0 && channel.Releases == 0, fault);
        }
        foreach (var fault in new[] { "write", "blocked", "stop", "dead ui", "competing", "stall", "hot",
                "disconnected", "slow bus", "no output", "flat", "release", "lost report", "stuck", "different", "unstable" })
        {
            var channel = new Fake { Fault = fault };
            var result = channel.Test(true);
            Assert(!result.Ok && channel.Pulses == 1 && channel.Releases == 1 && channel.Checks == 2, fault);
            if (fault == "stop" || fault == "stall" || fault == "hot" || fault == "dead ui" || fault == "competing")
                Assert(channel.ReleasedAt - channel.RequestedAt < 1000, "fast stop " + fault);
            if (fault == "release" || fault == "lost report" || fault == "stuck" || fault == "different")
                Assert(result.Summary.Contains(Probe.Warning), "explicit warning " + fault);
        }
        Console.WriteLine("Offline fan probe: {0} assertions passed.", passed);
    }
}
