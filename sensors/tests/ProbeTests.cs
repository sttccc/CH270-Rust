// Offline regression tests. Do not create a Computer, access PawnIO or open a UI.
using System;
using System.Collections.Generic;
using System.Reflection;
using System.Runtime.Remoting.Messaging;
using System.Runtime.Remoting.Proxies;
using System.Text;
using LibreHardwareMonitor.Hardware;

internal static class ProbeTests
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
        foreach (int header in new[] { -9, -8, -1, 0, 5, 6, 99 })
            Reject(() => ProbeBoard.Index(header), "out of range " + header);
        Reject(() => ProbeBoard.Parse(null, 1), "empty report");
        Reject(() => ProbeBoard.Parse(Report(new byte[4096]), 1), "bus read of zeros");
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
        internal override void Pulse100()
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
        Mapping();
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
