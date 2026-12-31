// Small process boundary for the .NET Framework build of LibreHardwareMonitor.
// Stdin accepts "read", "read+storage" or EOF. One JSON object per reply.
using System;
using System.Collections.Generic;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using LibreHardwareMonitor.Hardware;
using LibreHardwareMonitor.PawnIo;

internal static class Collector
{
    // A storage identifier must survive drive enumeration changes. Do not
    // forward device paths or serial numbers in readings or diagnostics.
    private static string StorageId(IHardware hw)
    {
        var drive = hw as LibreHardwareMonitor.Hardware.Storage.StorageDevice;
        if (drive == null) return null;
        try
        {
            string instance = drive.Storage.DeviceInstanceID;
            if (String.IsNullOrWhiteSpace(instance)) return null;
            using (var digest = SHA256.Create())
            {
                byte[] data = Encoding.UTF8.GetBytes(instance.Trim().ToUpperInvariant());
                return BitConverter.ToString(digest.ComputeHash(data)).Replace("-", "");
            }
        }
        catch (Exception) { return null; }
    }

    // Enumerate candidate outputs only. A Control value is independent of
    // the similarly named Fan sensor and may be unavailable in automatic mode.
    private static void ReadBoardControl(ISensor sensor, List<object> controls, List<string> errors)
    {
        try
        {
            if (sensor.Control == null || sensor.Identifier == null || String.IsNullOrWhiteSpace(sensor.Name)) return;
            float? value = sensor.Value;
            controls.Add(new {
                id = sensor.Identifier.ToString(),
                name = sensor.Name,
                percent = value >= 0 && value <= 100 ? value : null
            });
        }
        catch (Exception ex) { errors.Add("Control " + ex.GetType().Name); }
    }

    private static void ReadDevice(IHardware hw, List<object> devices, List<string> errors)
    {
        try
        {
            hw.Update();
            var rows = new List<object>();
            var controls = new List<object>();
            foreach (ISensor s in hw.Sensors)
            {
                switch (s.SensorType)
                {
                    case SensorType.Control:
                        if (hw.HardwareType == HardwareType.Motherboard ||
                            hw.HardwareType == HardwareType.SuperIO ||
                            hw.HardwareType == HardwareType.EmbeddedController)
                            ReadBoardControl(s, controls, errors);
                        break;
                    case SensorType.Temperature:
                    case SensorType.Power:
                    case SensorType.Load:
                    case SensorType.Clock:
                    case SensorType.Voltage:
                    case SensorType.Fan:
                    case SensorType.Data:
                    case SensorType.SmallData:
                    case SensorType.Throughput:
                        float? value = s.Value;
                        if (value.HasValue && !float.IsNaN(value.Value) && !float.IsInfinity(value.Value))
                            rows.Add(new object[] { s.SensorType.ToString(), s.Name, value.Value });
                        break;
                    case SensorType.Level:
                        // LHM maps Storage.Health to Life. Other Level sensors
                        // include thresholds and wear counters with different units.
                        if (hw.HardwareType == HardwareType.Storage && s.Name == "Life")
                        {
                            float? life = s.Value;
                            if (life >= 0 && life <= 100)
                                rows.Add(new object[] { "Health", s.Name, life.Value });
                        }
                        break;
                }
            }
            if (rows.Count > 0 || controls.Count > 0)
                devices.Add(new { kind = hw.HardwareType.ToString(), name = hw.Name, instance = StorageId(hw), readings = rows, controls });
        }
        catch (Exception ex)
        {
            errors.Add(hw.HardwareType + " " + ex.GetType().Name);
        }
        foreach (IHardware sub in hw.SubHardware)
            ReadDevice(sub, devices, errors);
    }

    private static int Main(string[] args)
    {
        // A separate, attended process only. The collection pipe never interprets
        // arguments as commands and cannot be switched into the test mode.
        if (args.Length != 0)
        {
            if (args.Length != 1) return 2;
            switch (args[0])
            {
                case "--fan-demo": return ProbeWindow.Open(true, false);
                case "--fan-test": return ProbeWindow.Open(false, false);
                case "--fan-curve-demo": return ProbeWindow.Open(true, true);
                case "--fan-curve": return ProbeWindow.Open(false, true);
                case "--fan-manual-demo": return ProbeWindow.Open(true, false, true);
                case "--fan-manual": return ProbeWindow.Open(false, false, true);
                case "--fan-auto-demo": return ProbeWindow.Open(true, false, true, true);
                case "--fan-auto": return ProbeWindow.Open(false, false, true, true);
                default: return 2;
            }
        }
        Console.OutputEncoding = new UTF8Encoding(false);
        var json = new JavaScriptSerializer();
        bool admin = new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);
        var pc = new Computer();
        try
        {
            string command = Console.ReadLine();
            if (command != "read" && command != "read+storage") return 0;
            if (!PawnIo.IsInstalled)
            {
                Console.WriteLine(json.Serialize(new { admin, error = "missing" }));
                return 1;
            }
            // Use private default settings. No persistent controls or fan curves.
            string driver = PawnIo.Version.ToString();
            string library = typeof(Computer).Assembly.GetName().Version.ToString();
            pc.IsCpuEnabled = true;
            pc.IsMotherboardEnabled = true;
            pc.IsGpuEnabled = true;
            pc.IsMemoryEnabled = true;
            pc.Open();
            // Load and package power require a delta between two observations.
            var devices = new List<object>();
            var errors = new List<string>();
            foreach (IHardware hw in pc.Hardware) ReadDevice(hw, devices, errors);
            Thread.Sleep(550);
            do
            {
                devices.Clear();
                errors.Clear();
                // Keep disk discovery and SMART polling out of normal base updates.
                // A machine without storage access must still report CPU/GPU data.
                bool storage = command == "read+storage";
                try
                {
                    if (storage != pc.IsStorageEnabled) pc.IsStorageEnabled = storage;
                }
                catch (Exception ex) { errors.Add("Storage " + ex.GetType().Name); }
                foreach (IHardware hw in pc.Hardware) ReadDevice(hw, devices, errors);
                Console.WriteLine(json.Serialize(new { admin, driver, library, devices, errors }));
                command = Console.ReadLine();
            } while (command == "read" || command == "read+storage");
            return 0;
        }
        catch (Exception ex)
        {
            Console.WriteLine(json.Serialize(new { admin, error = ex.GetBaseException().Message }));
            return 1;
        }
        finally
        {
            pc.Close();
        }
    }
}
