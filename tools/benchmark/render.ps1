# Run only the offline D3D11 regression tests. No controller or sensor process.
[CmdletBinding()]
param([ValidateRange(1, 30)][int]$Runs = 3)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
Push-Location -LiteralPath (Join-Path $PSScriptRoot '..\..')
try {
    if (Test-Path -LiteralPath '.cargo-local' -PathType Container) {
        $env:CARGO_HOME = (Resolve-Path -LiteralPath '.cargo-local').Path
    }
    $tests = @(
        'ui::twin::raster::gpu::tests::hardware_matches_software'
        'ui::twin::raster::gpu::tests::spinning_regions_match_full_redraw_including_leds_and_hits'
    )
    $stats = @{ GPU = @(); CPU = @() }
    for ($i = 1; $i -le $Runs; $i++) {
        $output = cargo test --locked --offline --release --bin ch270 -- --exact @tests --ignored --nocapture --test-threads=1
        if ($LASTEXITCODE) {
            $output | Write-Output
            throw "Renderer tests failed on run $i"
        }
        $log = $output -join [Environment]::NewLine
        if ($log -notmatch 'Fan-only transfer: (\d+) bytes at (\d+x\d+)') {
            throw 'Missing region test output'
        }
        Write-Output "Run $i/$Runs | Fan-only transfer $($Matches[1]) bytes at $($Matches[2])"
        foreach ($kind in 'GPU','CPU') {
            $flag = if ($kind -eq 'GPU') { 'true' } else { 'false' }
            if ($log -notmatch "(\d+x\d+) orbit, GPU=$flag, (\d+) frames, ([\d.]+) ms/frame") {
                throw "Missing $kind benchmark output"
            }
            $stats[$kind] += [double]::Parse($Matches[3], [cultureinfo]::InvariantCulture)
            Write-Output "  $kind | $($Matches[1]) | $($Matches[2]) frames | $($Matches[3]) ms/frame"
        }
    }
    foreach ($kind in 'GPU','CPU') {
        $values = $stats[$kind] | Sort-Object
        $median = ($values[[Math]::Floor(($Runs - 1)/2)] + $values[[Math]::Floor($Runs/2)]) / 2
        Write-Output "$kind median $median ms/frame (readback included, no GDI)"
    }
} finally {
    Pop-Location
    $env:CARGO_HOME = $oldHome
}
