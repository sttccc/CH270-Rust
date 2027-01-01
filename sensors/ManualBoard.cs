// A single LHM Computer per attended window. LHM owns process-wide bus
// mutexes, so opening or closing a separate Computer per slider is unsafe.
using System;
using System.IO;
using System.Linq;
using System.Threading;
using LibreHardwareMonitor.Hardware;

internal sealed partial class ProbeBoard
{
    // Only this typed failure is eligible for a fresh discovery attempt.
    // An unexpected identifier or ambiguous inventory is never a transient miss.
    internal sealed class MissingController : InvalidOperationException
    {
        internal readonly bool Rebind;
        internal MissingController(bool rebind)
            : base(DiscoveryStage(rebind)+"暂未枚举到 NCT6687DR 控制器。") { Rebind=rebind; }
    }

    private static string DiscoveryStage(bool rebind)
    {
        return rebind ? "重新绑定主板时，" : "首次探测主板时，";
    }

    internal static void RequireController(int boards, string[] ids, bool rebind)
    {
        string stage=DiscoveryStage(rebind);
        if (boards!=1)
            throw new InvalidOperationException(stage+"主板设备数量异常，无法核实控制器身份。");
        if (ids.Length==0) throw new MissingController(rebind);
        if (ids.Count(id=>id==Chip)>1)
            throw new InvalidOperationException(stage+"检测到重复的 NCT6687DR 控制器。");
        if (ids.Length!=1 || ids[0]!=Chip)
            throw new InvalidOperationException(stage+"主板控制器标识与预期的 NCT6687DR 不匹配。");
    }

    private sealed class Host : IDisposable
    {
        private readonly Computer pc;
        private readonly InitialValue initial;
        private readonly IHardware processor;
        private IHardware io;
        private ISensor cpu, board;
        private float package;
        internal readonly Mutex Bus;
        internal readonly MsiSession Msi;
        internal float Cpu { get { return Math.Max(Value(cpu), package); } }
        internal float SystemTemp { get { return Value(board); } }

        internal Host(int[] headers, bool attended, bool needPackage=false, MsiSession session=null)
        {
            RequireBoard();
            Msi = session ?? new MsiSession(attended);
            CheckProviders(Msi);
            bool cpuFan = headers.Contains(0) || needPackage;
            initial = new InitialValue(headers);
            pc = new Computer(initial) { IsMotherboardEnabled = true, IsCpuEnabled = cpuFan };
            try
            {
                pc.Open();
                Bus = Mutex.OpenExisting(@"Global\Access_ISABUS.HTP.Method");
                if (cpuFan)
                {
                    var cpus = pc.Hardware.Where(h => h.HardwareType == HardwareType.Cpu).ToArray();
                    if (cpus.Length != 1) throw new InvalidOperationException("调速需要可核实的 CPU 温度。");
                    processor = cpus[0];
                }
                BindBoard(false);
            }
            catch { Dispose(); throw; }
        }

        private void BindBoard(bool rebind)
        {
            var boards = pc.Hardware.Where(h => h.HardwareType == HardwareType.Motherboard).ToArray();
            var chips = boards.SelectMany(h => h.SubHardware)
                .Where(h => h.HardwareType == HardwareType.SuperIO).ToArray();
            if (chips.Length==0) CheckProviders(Msi);
            RequireController(boards.Length,chips.Select(h=>h.Identifier.ToString()).ToArray(),rebind);
            io = chips[0];
            Update(null);
            cpu = Sensor(SensorType.Temperature, "/temperature/0", "CPU Core");
            board = Sensor(SensorType.Temperature, "/temperature/1", "System");
        }

        internal void PrepareDirect(int[] duties)
        {
            // Recreate only the still-unarmed motherboard group. Each new
            // control reads its first software value from ISettings, without
            // supplying a mode. Keep the CPU reader, bus and MSI identity.
            initial.PrepareDirect(duties);
            pc.IsMotherboardEnabled = false;
            pc.IsMotherboardEnabled = true;
            BindBoard(true);
        }

        internal ISensor Sensor(SensorType type, string suffix, string label)
        {
            var sensors = io.Sensors.Where(s => s.Identifier.ToString() == Chip + suffix).ToArray();
            if (sensors.Length != 1 || sensors[0].SensorType != type || sensors[0].Name != label)
                throw new InvalidOperationException("缺少唯一且匹配的读数  ·  " + label);
            return sensors[0];
        }

        private void UpdatePackage()
        {
            if (processor == null) return;
            processor.Update();
            float high = 0;
            foreach (var s in processor.Sensors)
            {
                if (s.SensorType != SensorType.Temperature) continue;
                if (s.Name == "Core (Tctl/Tdie)" || s.Name == "CPU (Tctl/Tdie)" || s.Name == "CPU Package"
                    || s.Name == "Core (Tdie)" || s.Name == "CPU (Tdie)" || s.Name == "Core (Tctl)")
                {
                    float value = Value(s);
                    if (value < 5 || value > 110) throw new InvalidDataException("CPU 封装温度无效。");
                    high = Math.Max(high, value);
                }
            }
            if (high == 0) throw new InvalidDataException("调速需要 CPU 封装温度，请检查 PawnIO。");
            package = high;
        }

        internal void Update(ProbeChannel channel)
        {
            UpdatePackage();
            WithBus(Bus, null, io.Update, channel: channel, step: "转速与温度采样");
        }

        internal byte[] Report(ProbeChannel channel)
        {
            string report = null;
            WithBus(Bus, null, () => report = io.GetReport(), channel: channel, step: "模式与指令核对");
            return ReportBytes(report);
        }

        internal FanState State(byte[] report, int header)
        {
            var state = Decode(report, header);
            var r = state.Feedback;
            return new FanState(state.Manual, state.Command,
                new FanReading(r.Rpm, r.Duty, Math.Max(r.Cpu, package), r.Board));
        }

        // Unselected positions and the combo port are telemetry only. A
        // missing sensor here cannot mask a failed read of an armed lane.
        internal FanReading? Monitor(int slot)
        {
            bool pump = slot == ManualBank.Pump;
            int header = pump ? -1 : ManualBank.Header(slot);
            int index = pump ? 1 : WritableIndex(header);
            string label = pump ? "Pump Fan" : header == 0 ? "CPU Fan" : "System Fan #" + header;
            try
            {
                var tach = Sensor(SensorType.Fan, "/fan/" + index, pump ? "Pump Fan #1" : label);
                var percent = Sensor(SensorType.Control, "/control/" + index, label);
                int speed = (int)Value(tach), duty = (int)Value(percent);
                if (speed < 0 || speed > 9999 || duty < 0 || duty > 100) return null;
                return new FanReading(speed, duty, Cpu, SystemTemp);
            }
            catch (InvalidOperationException) { return null; }
        }

        public void Dispose()
        {
            try { pc.Close(); }
            finally { if (Bus != null) Bus.Dispose(); }
        }
    }

    internal sealed class ManualHardware : ManualBank
    {
        private readonly Host host;
        internal ManualHardware(int mask, bool needPackage=false, MsiSession session=null) : base(mask)
        {
            host = new Host(Slots.Select(Header).ToArray(), true, needPackage,session);
            try
            {
                foreach (int i in Slots)
                    Channels[i] = new ProbeBoard(host, Header(i), false);
            }
            catch { host.Dispose(); throw; }
        }

        internal override void PrepareDirect(int[] duties)
        {
            foreach (int i in Slots)
                if (((ProbeBoard)Channels[i]).control.ControlMode != ControlMode.Undefined)
                    throw new InvalidOperationException("接口已由本次会话操作过。");
            host.PrepareDirect(duties);
            foreach (int i in Slots)
                Channels[i] = new ProbeBoard(host, Header(i), false, duties[i]);
        }

        internal override ManualFrame Sample(bool inspect)
        {
            return Snapshot(inspect, null);
        }

        internal override ManualFrame SampleRecovery(string[] errors)
        {
            return Snapshot(true, errors);
        }

        private ManualFrame Snapshot(bool inspect, string[] recoveryErrors)
        {
            var clock = Slots.Length == 0 ? null : Clock;
            host.Update(clock);
            byte[] report = inspect && clock != null ? host.Report(clock) : null;
            var frame = new ManualFrame();
            for (int i = 0; i <= Pump; i++)
            {
                if (i == Pump || Channels[i] == null)
                {
                    if (recoveryErrors == null) frame.Readings[i] = host.Monitor(i);
                    continue;
                }
                try
                {
                    var ch = (ProbeBoard)Channels[i];
                    frame.Readings[i] = ch.Current();
                    if (report != null) frame.States[i] = host.State(report, ch.header);
                }
                catch (Exception e)
                {
                    if (recoveryErrors == null) throw;
                    recoveryErrors[i] = e.Message ?? "接口回读失败。";
                }
            }
            return frame;
        }
        public override void Dispose() { host.Dispose(); }
    }
}
