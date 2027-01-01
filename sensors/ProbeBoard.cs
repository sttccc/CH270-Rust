// Deliberately specific to the board and collector revision examined for Alpha 1.
// No raw I/O. Only IControl owns a change; the report is for read-back only.
using System;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Principal;
using System.ServiceProcess;
using System.Threading;
using LibreHardwareMonitor.Hardware;
using LibreHardwareMonitor.PawnIo;
using Microsoft.Win32;

internal sealed partial class ProbeBoard : ProbeChannel
{
    internal const string Chip = "/lpc/nct6687dr/0";
    private const string Revision = "0.9.7-pre746+3aa9c6c5bfc45fd15f4166bd35d73609b2bb126c";
    private readonly Host host;
    private readonly bool owner;
    private readonly int header;
    private readonly ISensor rpm, output;
    private readonly IControl control;
    private Mutex bus { get { return host.Bus; } }
    internal override bool MsiBackground { get { return host.Msi.Present; } }

    internal static int Index(int header)
    {
        if (header < 1 || header > 4) throw new ArgumentOutOfRangeException("header");
        return header + 9;
    }

    internal static bool Supported(string maker, string model, string version)
    {
        return maker == "Micro-Star International Co., Ltd." &&
               model == "MPG B850M EDGE TI MAX WIFI (MS-7E92)" && version == Revision;
    }

    // SetSoftware changes the mode *before* assigning the new value. LHM then
    // applies the previous software value (normally zero) on its mode event.
    // Supply the target in memory, never supply a mode or persist anything.
    internal sealed class InitialValue : ISettings
    {
        private readonly string[] keys;
        private int[] direct;
        internal InitialValue(params int[] headers)
        {
            keys = headers.Select(h => Chip + "/control/" + WritableIndex(h) + "/control/value").ToArray();
        }
        public bool Contains(string name) { return Array.IndexOf(keys, name) >= 0; }
        internal void PrepareDirect(int[] duties)
        {
            // This settings object is private to one LHM Computer. Only
            // preload the four known headers, in their physical slot order.
            if (direct != null || duties == null || duties.Length != 4 || keys.Length != 4
                || duties.Any(d => d < 1 || d > 100))
                throw new InvalidOperationException("自动接管的初始指令无效。");
            for (int i = 0; i < 4; i++)
                if (keys[i] != Chip + "/control/" + WritableIndex(ManualBank.Header(i)) + "/control/value")
                    throw new InvalidOperationException("自动接管接口与预期不一致。");
            direct = (int[])duties.Clone();
        }
        public string GetValue(string name, string value)
        {
            int index = Array.IndexOf(keys, name);
            if (index < 0) return value;
            return direct == null ? "100" : direct[index].ToString(CultureInfo.InvariantCulture);
        }
        public void SetValue(string name, string value) {}
        public void Remove(string name) {}
    }

    internal static bool Admin()
    {
        using (var id = WindowsIdentity.GetCurrent())
            return new WindowsPrincipal(id).IsInRole(WindowsBuiltInRole.Administrator);
    }

    internal static int WritableIndex(int selected)
    {
        if (selected == 0) return 0; // CPU_FAN. Never the combo pump header (LHM index 1).
        if (selected == 3) throw new ArgumentOutOfRangeException("selected", "SYS_FAN3 未接风扇。");
        return Index(selected);
    }

    private static void RequireBoard()
    {
        if (!Admin() || !Environment.UserInteractive || !PawnIo.IsInstalled)
            throw new InvalidOperationException("实机验证需要交互式管理员会话和 PawnIO。");
        var version = typeof(Computer).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>();
        const string bios = @"HKEY_LOCAL_MACHINE\HARDWARE\DESCRIPTION\System\BIOS";
        if (!Supported(Registry.GetValue(bios, "BaseBoardManufacturer", null) as string,
                       Registry.GetValue(bios, "BaseBoardProduct", null) as string,
                       version == null ? null : version.InformationalVersion))
            throw new InvalidOperationException("当前仅支持 MS-7E92 和配套采集库。");
    }

    // Legacy sessions remain restricted to case headers only.
    internal ProbeBoard(int selected, bool attendedControl = false)
        : this(LegacyHost(selected, attendedControl), selected, true) {}

    private static Host LegacyHost(int selected, bool attended)
    {
        Index(selected);
        return new Host(new[] {selected}, attended && selected == 1);
    }

    private ProbeBoard(Host shared, int selected, bool owns, int initial = 100)
    {
        header = selected;
        host = shared;
        owner = owns;
        try
        {
            int index = WritableIndex(header);
            string label = header == 0 ? "CPU Fan" : "System Fan #" + header;
            rpm = host.Sensor(SensorType.Fan, "/fan/" + index, label);
            output = host.Sensor(SensorType.Control, "/control/" + index, label);
            control = output.Control;
            if (control == null || control.Sensor != output || control.ControlMode != ControlMode.Undefined ||
                control.SoftwareValue != initial || control.MaxSoftwareValue != 100)
                throw new InvalidOperationException("调速通道初始状态不符合要求。");
        }
        catch { Dispose(); throw; }
    }

    private static readonly System.Collections.Generic.HashSet<string> Writers =
        new System.Collections.Generic.HashSet<string>(new[] {
            "FanControl", "FanCtrl", "ArgusMonitor", "SpeedFan", "FanControl.Service", "FanControlService",
            "LibreHardwareMonitor", "OpenHardwareMonitor", "Cooling Wizard", "CoolingWizard", "MSI.CoolingWizard",
            "MSI_Cooling_Wizard", "MSI.CoolingWizard.Service", "MSI.UserScenario", "MSI.AICooling", "Frozr AI Cooling"
        }, StringComparer.OrdinalIgnoreCase);

    internal static bool Conflict(string process)
    {
        return Writers.Contains(process) || (process.StartsWith("MSI", StringComparison.OrdinalIgnoreCase)
            && MsiSession.Cooling(process));
    }

    internal override void CheckExclusive() { CheckProviders(host.Msi); }

    internal static void CheckProviders(MsiSession msi)
    {
        // Best effort only. Operators must also check for other writers.
        var conflicts = new System.Collections.Generic.HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var background = new System.Collections.Generic.List<string>();
        foreach (string name in new[] { "FanControl", "FanControl.Service", "MSI_Center_Service", "MSI_Case_Service" })
        {
            using (var service = new ServiceController(name))
            {
                try
                {
                    var status = service.Status;
                    if (status == ServiceControllerStatus.Stopped) continue;
                    if (status == ServiceControllerStatus.Running && MsiSession.Background(name))
                        background.Add("service:" + name);
                    else conflicts.Add(name);
                }
                catch (InvalidOperationException e)
                {
                    var cause = e.InnerException as System.ComponentModel.Win32Exception;
                    if (cause == null || cause.NativeErrorCode != 1060) throw; // Only ignore missing services.
                }
            }
        }
        var processes = Process.GetProcesses();
        try
        {
            foreach (var process in processes)
            {
                string name;
                try { name = process.ProcessName; }
                catch (InvalidOperationException) { continue; } // Process exited.
                if (MsiSession.Background(name)) background.Add(name + ":" + process.Id);
                else if (Conflict(name)) conflicts.Add(name);
            }
        }
        finally { foreach (var process in processes) process.Dispose(); }
        if (conflicts.Count != 0)
            throw new InvalidOperationException("请先退出可能同时调速的程序或服务。\r\n" + String.Join("、", conflicts));
        msi.Check(background, MsiSession.ModuleBlocker);
    }

    private static float Value(ISensor sensor)
    {
        float v = sensor.Value ?? float.NaN;
        if (float.IsNaN(v) || float.IsInfinity(v)) throw new InvalidOperationException("读数缺失  ·  " + sensor.Name);
        return v;
    }

    // The pinned library may silently skip a change or return old readings
    // after 10 ms of bus contention. Wait *before* calling it, not after a
    // possible partial write. Never sleep or exchange UI messages under lock.
    internal static void WithBus(Mutex gate, Func<bool> cancelled, Action operation, bool release = false,
        ProbeChannel channel = null, string step = "主板读写")
    {
        bool timed = !release && channel != null && channel.AccessUntil > 0;
        if (timed && cancelled == null) cancelled = channel.StopRequested;
        // A short pulse still has its original 200 ms guard. A running control
        // loop can absorb a longer monitoring poll, within its existing deadline.
        int budget = release ? 500 : timed ? 900 : 200;
        if (timed) budget = (int)Math.Max(0, Math.Min(budget, channel.AccessUntil - channel.Now));
        var clock = Stopwatch.StartNew();
        bool held = false;
        try
        {
            while (!held)
            {
                if (!release && cancelled != null && cancelled()) throw new OperationCanceledException("操作已停止。");
                long remaining = budget - clock.ElapsedMilliseconds;
                if (timed) remaining = Math.Min(remaining, channel.AccessUntil - channel.Now);
                if (remaining <= 0) break;
                try { held = gate.WaitOne((int)Math.Min(remaining, cancelled == null ? budget : 50)); }
                catch (AbandonedMutexException)
                {
                    held = true;
                    if (!release) throw new InvalidOperationException("主板总线占用异常，已停止本次操作。");
                }
            }
            int waited = (int)Math.Min(clock.ElapsedMilliseconds, Int32.MaxValue);
            if (timed) channel.LongestBusWait = Math.Max(channel.LongestBusWait, waited);
            // Restoration must still be attempted using LHM's own bus guard
            // even when our longer pre-wait expires.
            if (!release && cancelled != null && cancelled()) throw new OperationCanceledException("操作已停止。");
            if (timed && (budget == 0 || (held && channel.Now >= channel.AccessUntil)))
                throw new System.TimeoutException("本轮采样已过期，未执行" + step + "。");
            if (!held && !release)
                throw new System.TimeoutException(String.Format("主板总线忙，等待 {0} 毫秒，未执行{1}。", waited, step));
            operation();
        }
        finally { if (held) gate.ReleaseMutex(); }
    }

    internal override FanReading Read()
    {
        host.Update(this);
        return Current();
    }

    private FanReading Current()
    {
        return new FanReading((int)Value(rpm), (int)Value(output), host.Cpu, host.SystemTemp);
    }

    internal override void Pulse100(Func<bool> cancelled)
    {
        // Only the successful 100% pulse can precede a second activation on
        // this instance. Never re-arm a stale, reduced SoftwareValue.
        if ((control.ControlMode != ControlMode.Undefined && control.ControlMode != ControlMode.Default)
            || control.SoftwareValue != 100)
            throw new InvalidOperationException("控制通道未处于可接管状态。");
        WithBus(bus, cancelled, () => control.SetSoftware(100), channel: this, step: "满速请求");
    }
    internal override void BeginDirect(int duty, Func<bool> cancelled)
    {
        // The pinned LHM emits the mode event before assigning SoftwareValue.
        // Never switch mode unless that event will use the exact first duty.
        if (owner || duty < 1 || duty > 100 || control.ControlMode != ControlMode.Undefined
            || control.SoftwareValue != duty)
            throw new InvalidOperationException("控制通道初始值与自动曲线不一致。");
        WithBus(bus, cancelled, () => control.SetSoftware(duty), channel: this, step: "自动曲线接管");
    }
    internal override void Apply(int duty, Func<bool> cancelled)
    {
        if ((owner && header != 1) || duty < (owner ? 40 : 1) || duty > 100 || control.ControlMode != ControlMode.Software)
            throw new InvalidOperationException("通道或目标超出本次调速范围。");
        if (control.SoftwareValue != duty)
            WithBus(bus, cancelled, () => control.SetSoftware(duty), channel: this, step: "调速至 " + duty + "%");
    }
    internal override void Release()
    {
        if (control.ControlMode == ControlMode.Software) WithBus(bus, null, control.SetDefault, true);
    }
    public override void Dispose()
    {
        if (owner) host.Dispose();
    }
    internal override FanState Inspect()
    {
        return host.State(host.Report(this), header);
    }

    // Nct677X.GetReport in the pinned build. Reject incomplete/empty bus reads.
    // Never inspect during the timed pulse. Never store or export the report.
    internal static FanState Parse(string report, int selected)
    {
        Index(selected);
        return Decode(ReportBytes(report), selected);
    }
    private static int HexDigit(char value)
    {
        if (value >= '0' && value <= '9') return value - '0';
        if (value >= 'A' && value <= 'F') return value - 'A' + 10;
        if (value >= 'a' && value <= 'f') return value - 'a' + 10;
        return -1;
    }

    // Validate all 256 rows, including the bytes not used by our headers.
    // Parsing in place avoids splitting every register into a managed string.
    private static bool DecodeRow(string row, int address, byte[] data)
    {
        const string digits = "0123456789ABCDEF";
        if (row == null) return false;
        int pos = 0;
        while (pos < row.Length && row[pos] == ' ') pos++;
        if (row.Length - pos < 4) return false;
        for (int shift = 12; shift >= 0; shift -= 4)
            if (row[pos++] != digits[(address >> shift) & 15]) return false;
        for (int column = 0; column < 16; column++)
        {
            if (pos >= row.Length || row[pos] != ' ') return false;
            do { pos++; } while (pos < row.Length && row[pos] == ' ');
            if (row.Length - pos < 2) return false;
            int high = HexDigit(row[pos++]), low = HexDigit(row[pos++]);
            if (high < 0 || low < 0) return false;
            data[address + column] = (byte)((high << 4) | low);
        }
        while (pos < row.Length && row[pos] == ' ') pos++;
        return pos == row.Length;
    }

    internal static byte[] ReportBytes(string report)
    {
        const string error = "无法从控制器报告核实原始模式和指令。";
        var data = new byte[4096];
        using (var reader = new StringReader(report ?? ""))
        {
            string line;
            while ((line = reader.ReadLine()) != null && line != "Hardware Monitor Registers") {}
            if (line == null || reader.ReadLine() != "" || !(reader.ReadLine() ?? "").TrimStart().StartsWith("00 01 02 03") ||
                reader.ReadLine() != "") throw new InvalidDataException(error);
            for (int address = 0; address < data.Length; address += 16)
                if (!DecodeRow(reader.ReadLine(), address, data)) throw new InvalidDataException(error);
        }
        return data;
    }

    internal static FanState Decode(byte[] data, int selected)
    {
        // Cross-check the same channel in the read-only snapshot. LHM maps
        // SYS_FAN1..4 to indices 10..13 and manual bits 7..4, respectively.
        bool cpu = selected == 0;
        int index = cpu ? 0 : Index(selected);
        int tach = cpu ? 0x140 : 0x15e - (selected - 1) * 2;
        int output = cpu ? 0x160 : 0xe0f - index;
        int mode = cpu ? 0xa00 : 0x80f;
        int bit = cpu ? 0 : 17 - index;
        int command = cpu ? 0xa28 : 0x26f - index;
        var raw = new FanReading((data[tach] << 8) | data[tach+1],
            (int)Math.Round(data[output] / 2.55), data[0x100], data[0x102]);
        if (data[mode] == 255 || !data.Skip(mode & 0xf00).Take(cpu ? 48 : 16).Any(v => v != 0))
            throw new InvalidDataException("无法从控制器报告核实原始模式和指令。");
        raw.Check(true);
        return new FanState((data[mode] & (1 << bit)) != 0, data[command], raw);
    }
}
