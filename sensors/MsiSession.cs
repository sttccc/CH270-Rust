// Best-effort check of the locally verified MSI Center installation layout.
// A running central service alone doesn't tell us who drives a fan header.
// This path is limited to attended SYS_FAN1 sessions, never the generic probe.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using Microsoft.Win32;

internal sealed class MsiSession
{
    private readonly bool allowBackground;
    private string baseline;
    internal bool Present { get { return !String.IsNullOrEmpty(baseline); } }

    internal MsiSession(bool attended) { allowBackground = attended; }

    private static readonly HashSet<string> BackgroundNames = new HashSet<string>(new[] {
        "MSI_Center_Service", "MSI_Central_Service", "MSI.CentralServer", "MSI.CentralServer.Host",
        "MSI Center", "MSI_Case_Service", "CC_Engine_x64"
    }, StringComparer.OrdinalIgnoreCase);

    internal static bool Background(string name) { return BackgroundNames.Contains(name); }

    internal static bool Cooling(string name)
    {
        string key = new string(name.Where(Char.IsLetterOrDigit).ToArray()).ToLowerInvariant();
        return key.Contains("cooling") || key.Contains("userscenario") || key.Contains("frozr") || key.Contains("fan");
    }

    // The known build can leave a catalog ID after removing Cooling Wizard.
    // An ID alongside any other value, subkey or module file is insufficient.
    internal static bool CatalogOnly(string component, string[] values, int children, object id)
    {
        return String.Equals(component, "Cooling Wizard", StringComparison.OrdinalIgnoreCase)
            && children == 0 && values.Length == 1 && String.Equals(values[0], "ID", StringComparison.OrdinalIgnoreCase)
            && id is int && (int)id == 3001;
    }

    internal static string ModuleBlocker()
    {
        const string component = @"SOFTWARE\MSI\MSI Center\Component";
        const string unknown = "无法核实 MSI Center 调速组件。请先退出相关后台。";
        const string found = "检测到 MSI Center 可能调速的组件，请先退出相关后台。 ";
        try
        {
            using (var x64 = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64))
            using (var other = x64.OpenSubKey(component))
            using (var x86 = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry32))
            using (var root = x86.OpenSubKey(component))
            {
                if (root == null || other != null) return unknown;
                string expected = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), @"MSI\MSI Center");
                using (var sdk = root.OpenSubKey("SDK"))
                using (var engine = root.OpenSubKey("Engine"))
                using (var service = root.OpenSubKey("Service"))
                {
                    Version version;
                    if (sdk == null || engine == null || service == null ||
                        !Version.TryParse(sdk.GetValue("Version") as string, out version) || version.Major != 3 ||
                        !Version.TryParse(engine.GetValue("Version") as string, out version) || version.Major != 3 ||
                        !Version.TryParse(service.GetValue("Version") as string, out version))
                        return unknown;
                    string path = sdk.GetValue("WorkDir", null, RegistryValueOptions.DoNotExpandEnvironmentNames) as string;
                    if (path == null || !String.Equals(path.TrimEnd('\\'), expected, StringComparison.OrdinalIgnoreCase)
                        || !File.Exists(Path.Combine(expected, "MSI_Central_Service.exe"))
                        || !File.Exists(Path.Combine(expected, "MSI.CentralServer.exe"))) return unknown;
                }
                foreach (string name in root.GetSubKeyNames().Where(Cooling))
                {
                    using (var module = root.OpenSubKey(name))
                    {
                        if (module == null || !CatalogOnly(name, module.GetValueNames(), module.SubKeyCount,
                            module.GetValue("ID", null, RegistryValueOptions.DoNotExpandEnvironmentNames))) return found + name;
                    }
                }
                foreach (string entry in Directory.GetFileSystemEntries(expected))
                {
                    string name = Path.GetFileName(entry);
                    if (Cooling(name)) return found + name;
                }
            }
            return null;
        }
        catch (UnauthorizedAccessException) { return unknown; }
        catch (System.Security.SecurityException) { return unknown; }
        catch (IOException) { return unknown; }
    }

    // Anchor the process identities at preflight. Do not silently admit a
    // background service which started or restarted after consent.
    internal void Check(IEnumerable<string> identity, Func<string> moduleBlocker)
    {
        string key = String.Join("|", identity.OrderBy(s => s, StringComparer.Ordinal));
        if (baseline != null && baseline != key)
            throw new InvalidOperationException("MSI 后台状态已变化，请重新检查。");
        if (key.Length != 0)
        {
            if (!allowBackground)
                throw new InvalidOperationException("单路验证要求退出 MSI 后台。独立 SYS_FAN1 可在「风扇接管」中检查。");
            string blocker = moduleBlocker();
            if (blocker != null) throw new InvalidOperationException(blocker);
        }
        baseline = key;
    }
}
