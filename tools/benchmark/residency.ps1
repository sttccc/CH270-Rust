#requires -Version 7.0
# Read-only, current session. Run in a regular PowerShell 7 terminal.
#   pwsh -File tools/benchmark/residency.ps1 -DurationSeconds 28800 -IntervalSeconds 10
#   pwsh -File tools/benchmark/residency.ps1 -DurationSeconds 86400 -IntervalSeconds 30 -IncludeGpu
#   pwsh -File tools/benchmark/residency.ps1 -SelfTest
# CPU is the percentage of all logical CPUs since the preceding sample of this
# process. GPU is the busiest engine for that PID. Blank counters are unknown.
[CmdletBinding()]
param(
    [ValidateRange(1, 604800)][int]$DurationSeconds = 60,
    [ValidateRange(1, 3600)][int]$IntervalSeconds = 5,
    [switch]$IncludeGpu,
    [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'This sampler requires Windows.' }
if ($SelfTest) {
    $DurationSeconds = 2
    $IntervalSeconds = 1
    $IncludeGpu = $false
}

# Process.Handle asks for more access than is needed to query an elevated
# instance. Open a short-lived limited query handle and allow partial results.
if (-not ('Ch270.ProcessCounters' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace Ch270 {
    public sealed class ProcessCounters {
        [DllImport("kernel32.dll")]
        static extern IntPtr OpenProcess(uint access, bool inherit, int id);
        [DllImport("kernel32.dll")]
        static extern bool CloseHandle(IntPtr handle);
        [DllImport("kernel32.dll")]
        static extern bool GetProcessTimes(IntPtr handle, out long start, out long end,
                                           out long kernel, out long user);
        [DllImport("user32.dll", SetLastError = true)]
        static extern uint GetGuiResources(IntPtr handle, uint flags);

        public long Start, CpuTicks;
        public uint? Gdi, User;
        static uint? ReadGui(IntPtr handle, uint flags) {
            uint value = GetGuiResources(handle, flags);
            if (value == 0 && Marshal.GetLastWin32Error() != 0) return null;
            return value;
        }
        public static ProcessCounters Read(int id) {
            IntPtr handle = OpenProcess(0x1000, false, id);
            if (handle == IntPtr.Zero) return null;
            try {
                long start, end, kernel, user;
                if (!GetProcessTimes(handle, out start, out end, out kernel, out user)) return null;
                return new ProcessCounters {
                    Start = start, CpuTicks = kernel + user,
                    Gdi = ReadGui(handle, 0), User = ReadGui(handle, 1)
                };
            } finally { CloseHandle(handle); }
        }
    }
}
'@
}

function Get-Ch270GpuUsage([int[]]$Ids) {
    $usage = @{}
    $filter = ($Ids | ForEach-Object { "Name LIKE 'pid_${_}_%'" }) -join ' OR '
    $engines = Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Property Name, UtilizationPercentage -Filter $filter -OperationTimeoutSec 5
    foreach ($engine in $engines) {
        if ($engine.Name -notmatch '^pid_(\d+)_' -or $null -eq $engine.UtilizationPercentage) { continue }
        $id = [int]$Matches[1]
        if ($id -in $Ids) {
            $usage[$id] = [Math]::Max([double]$usage[$id], [double]$engine.UtilizationPercentage)
        }
    }
    return $usage
}

$session = (Get-Process -Id $PID).SessionId
$folder = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\.work\benchmark'))
[void][IO.Directory]::CreateDirectory($folder)
$prefix = if ($SelfTest) { 'residency-selftest' } else { 'residency' }
$name = "$prefix-$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-$PID.csv"
$path = Join-Path $folder $name
$previous = @{}
$clock = [Diagnostics.Stopwatch]::StartNew()
$deadline = 0
while ($true) {
    $processes = if ($SelfTest) {
        Get-Process -Id $PID
    } else {
        Get-Process -Name ch270,ch270-sensors -ErrorAction SilentlyContinue |
            Where-Object { $_.SessionId -eq $session }
    }
    if (-not $processes -and $deadline -eq 0) { throw 'No CH270 processes in the current session.' }
    $gpu = @{}
    if ($IncludeGpu -and $processes) {
        try { $gpu = Get-Ch270GpuUsage $processes.Id }
        catch {
            Write-Warning 'GPU counters unavailable. Continuing with CPU and memory counters.'
            $IncludeGpu = $false
        }
    }
    $current = @{}
    $utc = [DateTime]::UtcNow.ToString('o')
    $rows = foreach ($process in @($processes)) {
        $time = $clock.Elapsed.TotalSeconds
        $row = [ordered]@{
            TimestampUtc = $utc; ElapsedSeconds = [Math]::Round($time, 3)
            Process = $null; Pid = $null; CpuPercent = $null; WorkingSetMiB = $null
            PrivateMiB = $null; Handles = $null; GdiObjects = $null; UserObjects = $null
            GpuBusiestEnginePercent = $null; State = 'Missing'
        }
        if ($process) {
            try {
                $id = $process.Id
                $row.Pid = $id
                $row.Process = $process.ProcessName
                $row.WorkingSetMiB = [Math]::Round($process.WorkingSet64 / 1MB, 3)
                $row.PrivateMiB = [Math]::Round($process.PrivateMemorySize64 / 1MB, 3)
                $row.Handles = $process.HandleCount
                $row.GpuBusiestEnginePercent = $gpu[$id]
                $stats = [Ch270.ProcessCounters]::Read($id)
                $row.State = 'Partial'
                if ($stats) {
                    $row.GdiObjects = $stats.Gdi
                    $row.UserObjects = $stats.User
                    if ($null -ne $stats.Gdi -and $null -ne $stats.User) { $row.State = 'OK' }
                    $last = $previous[$id]
                    if ($last -and $last.Start -eq $stats.Start -and $time -gt $last.Time -and $stats.CpuTicks -ge $last.Ticks) {
                        $seconds = ($stats.CpuTicks - $last.Ticks) / [TimeSpan]::TicksPerSecond
                        $row.CpuPercent = [Math]::Round(100 * $seconds / ($time - $last.Time) / [Environment]::ProcessorCount, 4)
                    }
                    $current[$id] = @{ Time = $time; Start = $stats.Start; Ticks = $stats.CpuTicks }
                }
            } catch { $row.State = 'Partial' }
            finally { $process.Dispose() }
        }
        [pscustomobject]$row
    }
    # Close the CSV each sample so stopping the sampler preserves observations.
    $rows | Export-Csv -LiteralPath $path -Encoding utf8 -Append
    if ($deadline -eq 0) { Write-Output ".work/benchmark/$name" }
    $previous = $current
    if ($deadline -ge $DurationSeconds -or $clock.Elapsed.TotalSeconds -ge $DurationSeconds) { break }
    do { $deadline = [Math]::Min($DurationSeconds, $deadline + $IntervalSeconds) }
    while ($deadline -lt $DurationSeconds -and $deadline -le $clock.Elapsed.TotalSeconds)
    $waitMs = [Math]::Ceiling(1000 * ($deadline - $clock.Elapsed.TotalSeconds))
    if ($waitMs -gt 0) { Start-Sleep -Milliseconds $waitMs }
}

if ($SelfTest) {
    $records = @(Import-Csv -LiteralPath $path)
    if ($records.Count -lt 2 -or $records[0].CpuPercent -ne '' -or $records[-1].CpuPercent -eq '' -or
        $records[-1].Pid -ne "$PID" -or $records[-1].State -ne 'OK' -or [double]$records[-1].WorkingSetMiB -le 0) {
        throw 'Sampler self-test failed.'
    }
    Write-Output "Self-test passed ($($records.Count) samples of this PowerShell process only)."
}
