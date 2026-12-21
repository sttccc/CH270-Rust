// Small process boundary for the .NET Framework build of LibreHardwareMonitor.
// Stdin accepts only "read" or EOF. stdout has one UTF-8 JSON object per reply.
using System;
using System.Collections.Generic;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using LibreHardwareMonitor.Hardware;
using LibreHardwareMonitor.PawnIo;

internal static class Collector
{
    private static void ReadDevice(IHardware hw, List<object> devices, List<string> errors)
    {
        try
        {
            hw.Update();
            var rows = new List<object>();
            foreach (ISensor s in hw.Sensors)
            {
                switch (s.SensorType)
                {
                    case SensorType.Temperature:
                    case SensorType.Power:
                    case SensorType.Load:
                    case SensorType.Clock:
                    case SensorType.Fan:
                        float? value = s.Value;
                        if (value.HasValue && !float.IsNaN(value.Value) && !float.IsInfinity(value.Value))
                            rows.Add(new object[] { s.SensorType.ToString(), s.Name, value.Value });
                        break;
                }
            }
            if (rows.Count > 0)
                devices.Add(new { kind = hw.HardwareType.ToString(), name = hw.Name, readings = rows });
        }
        catch (Exception ex)
        {
            errors.Add(hw.HardwareType + " " + ex.GetType().Name);
        }
        foreach (IHardware sub in hw.SubHardware)
            ReadDevice(sub, devices, errors);
    }

    private static int Main()
    {
        Console.OutputEncoding = new UTF8Encoding(false);
        var json = new JavaScriptSerializer();
        bool admin = new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);
        var pc = new Computer();
        try
        {
            if (Console.ReadLine() != "read") return 0;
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
                foreach (IHardware hw in pc.Hardware) ReadDevice(hw, devices, errors);
                Console.WriteLine(json.Serialize(new { admin, driver, library, devices, errors }));
            } while (Console.ReadLine() == "read");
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
