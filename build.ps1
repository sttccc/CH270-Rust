# Build and stage the Windows binaries. No device access is needed.
[CmdletBinding()]
param([switch]$Offline)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
$oldOffline = $env:CARGO_NET_OFFLINE
Push-Location -LiteralPath $PSScriptRoot
try {
    $localCache = Join-Path $PSScriptRoot '.cargo-local'
    if (Test-Path -LiteralPath $localCache -PathType Container) {
        $env:CARGO_HOME = $localCache
    }
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    cargo build --release --locked --bins
    if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }

    $dist = Join-Path $PSScriptRoot 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    foreach ($file in @('ch270.exe','ch270-check.exe')) {
        $src = Join-Path $target "release\$file"
        $dest = Join-Path $dist $file
        Copy-Item -LiteralPath $src -Destination $dest -Force
        if ((Get-FileHash -LiteralPath $src).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
            throw "Copy check failed for $file"
        }
    }
    Copy-Item -LiteralPath 'README.md' -Destination $dist -Force
    Get-ChildItem -LiteralPath $dist -File | Select-Object Name,Length
} finally {
    Pop-Location
    $env:CARGO_HOME = $oldHome
    $env:CARGO_NET_OFFLINE = $oldOffline
}
