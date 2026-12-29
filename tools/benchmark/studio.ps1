# Compare two trusted builds of the same fixed-scene test. Both render synthetic
# data only. Run from the repository; the optional baseline is a Rust test EXE,
# not the normal ch270.exe. Results exclude window painting and presentation.
# Example: .\tools\benchmark\studio.ps1 -Runs 6 -BaselineExe .work\previous-test.exe
# To save a reference, copy the EXE reported by
# cargo test --release --locked --offline --bin ch270 --no-run
# before changing the renderer. Use the same studio.rs for both builds.
[CmdletBinding()]
param(
    [ValidateRange(1, 30)][int]$Runs = 3,
    [string]$OutputDirectory = ".work/testing/studio-$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')",
    [ValidateSet('eco', 'balanced', 'high')][string]$Quality = 'balanced',
    [string]$BaselineExe
)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
$oldCapture = $env:CH270_STUDIO_DIR
$oldQuality = $env:CH270_STUDIO_QUALITY
$test = 'ui::twin::raster::gpu::studio::fixed_scene'

function Get-StudioMedian([double[]]$Numbers) {
    $sorted = @($Numbers | Sort-Object)
    $middle = ($sorted.Count - 1) / 2
    ($sorted[[math]::Floor($middle)] + $sorted[[math]::Ceiling($middle)]) / 2
}

Push-Location -LiteralPath (Join-Path $PSScriptRoot '..\..')
try {
    if (Test-Path -LiteralPath '.cargo-local' -PathType Container) {
        $env:CARGO_HOME = (Resolve-Path -LiteralPath '.cargo-local').Path
    }
    if (Test-Path -LiteralPath $OutputDirectory) { throw 'Choose a new output directory.' }
    $env:CH270_STUDIO_QUALITY = $Quality
    $binaries = [ordered]@{}
    if ($BaselineExe) {
        $binaries.baseline = (Resolve-Path -LiteralPath $BaselineExe).Path
    }
    $build = cargo test --release --bin ch270 --locked --offline --no-run --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw 'Offline benchmark build failed.' }
    $binaries.candidate = $build | ConvertFrom-Json |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable } |
        Select-Object -First 1 -ExpandProperty executable
    if (!$binaries.candidate) { throw 'Missing benchmark test binary.' }
    $root = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
    $stats = @{}
    foreach ($label in $binaries.Keys) {
        New-Item -ItemType Directory -Path (Join-Path $root $label) | Out-Null
    }
    for ($run = 1; $run -le $Runs; $run++) {
        # Alternate first/second to reduce systematic effects of GPU warm-up.
        $order = @($binaries.Keys)
        if ($run % 2 -eq 0) { [array]::Reverse($order) }
        foreach ($label in $order) {
            $dir = Join-Path $root $label
            $env:CH270_STUDIO_DIR = if ($run -eq 1) { $dir } else { $null }
            $log = Join-Path $dir "run-$run.log"
            $err = Join-Path $dir "run-$run.err"
            $p = Start-Process -FilePath $binaries[$label] -WindowStyle Hidden -Wait -PassThru `
                -ArgumentList @('--exact', $test, '--ignored', '--nocapture', '--test-threads=1') `
                -RedirectStandardOutput $log -RedirectStandardError $err
            $text = Get-Content -LiteralPath $log -Raw
            if ($p.ExitCode -ne 0 -or !$text) { throw "Benchmark failed. Inspect $log and $err" }
            if ($text -notmatch "studio quality $Quality" -and ($label -eq 'candidate' -or $Quality -ne 'balanced')) {
                throw "Unexpected quality or unsupported requested preset in $log"
            }
            Write-Output "Run $run/$Runs  $label  $Quality"
            foreach ($stage in 'fans','orbit','cached') {
                if ($text -notmatch "studio $stage 1200x790 n=140 p50=([\d.]+) p95=([\d.]+) ms") {
                    throw "Missing or incompatible benchmark output. Inspect $log"
                }
                Write-Output "  $($Matches[0])"
                foreach ($field in 'p50','p95') {
                    $i = if ($field -eq 'p50') { 1 } else { 2 }
                    $stats["$label.$stage.$field"] += @([double]::Parse($Matches[$i], [cultureinfo]::InvariantCulture))
                }
            }
        }
    }
    Write-Output 'Medians of per-run percentiles (ms, readback and LEDs included, no GDI)'
    foreach ($label in $binaries.Keys) {
        foreach ($stage in 'fans','orbit','cached') {
            $p50 = Get-StudioMedian $stats["$label.$stage.p50"]
            $p95 = Get-StudioMedian $stats["$label.$stage.p95"]
            Write-Output "  $label $stage  p50=$p50  p95=$p95"
        }
    }
    Write-Output "Render captures and raw logs in $root"
} finally {
    $env:CARGO_HOME = $oldHome
    $env:CH270_STUDIO_DIR = $oldCapture
    $env:CH270_STUDIO_QUALITY = $oldQuality
    Pop-Location
}
