# Build and stage the Windows binaries. No device access is needed.
[CmdletBinding()]
param([switch]$Offline, [switch]$Package)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
$oldOffline = $env:CARGO_NET_OFFLINE
$oldManifest = $env:CH270_SENSOR_HASHES
Push-Location -LiteralPath $PSScriptRoot
try {
    $localCache = Join-Path $PSScriptRoot '.cargo-local'
    if (Test-Path -LiteralPath $localCache -PathType Container) {
        $env:CARGO_HOME = $localCache
    }
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    $version = (Get-Content -LiteralPath 'Cargo.toml' | Select-String '^version = "(.+)"$').Matches[0].Groups[1].Value
    $name = "CH270-Rust-v$version-Windows-x64"
    $dist = Join-Path $PSScriptRoot "dist\$name"
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    # Pin the exact helper and DLLs inside the GUI before it can register
    # a protected startup copy. Do not include extra files from the directory.
    $collector = Join-Path $dist 'sensors'
    & .\sensors\build.ps1 -Destination $collector -Offline:$Offline
    $runtime = @('ch270-sensors.exe')
    foreach ($dependency in (Get-Content -LiteralPath 'sensors\packages.json' -Raw | ConvertFrom-Json)) {
        $runtime += [IO.Path]::GetFileName($dependency.item)
    }
    $hashes = [ordered]@{}
    foreach ($file in $runtime) {
        $hashes[$file] = (Get-FileHash -LiteralPath (Join-Path $collector $file) -Algorithm SHA256).Hash
    }
    $env:CH270_SENSOR_HASHES = $hashes | ConvertTo-Json -Compress
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    cargo build --release --locked --bins
    if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }

    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    foreach ($file in @('ch270.exe','ch270-check.exe')) {
        $src = Join-Path $target "release\$file"
        $dest = Join-Path $dist $file
        Copy-Item -LiteralPath $src -Destination $dest -Force
        if ((Get-FileHash -LiteralPath $src).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
            throw "Copy check failed for $file"
        }
    }
    Copy-Item -LiteralPath 'README.md','使用说明.txt','LICENSE' -Destination $dist -Force
    $docs = Join-Path $dist 'docs'
    New-Item -ItemType Directory -Force -Path $docs | Out-Null
    Copy-Item -LiteralPath 'docs\CH270.png' -Destination $docs -Force
    # Only stage the fixed package manifest. No user settings, reports, or OEM binaries.
    $notices = Join-Path $dist 'licenses'
    New-Item -ItemType Directory -Force -Path $notices | Out-Null
    $files = @('ch270.exe','ch270-check.exe','README.md','使用说明.txt','LICENSE','docs\CH270.png')
    foreach ($file in $runtime) { $files += 'sensors\' + $file }
    foreach ($notice in (Get-ChildItem -LiteralPath 'sensors\notices' -File)) {
        Copy-Item -LiteralPath $notice.FullName -Destination $notices -Force
        $files += 'licenses\' + $notice.Name
    }
    if ($Package) {
        $zip = Join-Path $PSScriptRoot "$name.zip"
        $tmp = Join-Path $PSScriptRoot ".work\$name-$([guid]::NewGuid()).zip"
        $bundle = [IO.Compression.ZipFile]::Open($tmp,'Create')
        try {
            foreach ($item in $files) {
                $path = Join-Path $dist $item
                $entry = "$name/" + $item.Replace('\','/')
                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($bundle,$path,$entry) | Out-Null
            }
        } finally {
            $bundle.Dispose()
        }
        Copy-Item -LiteralPath $tmp -Destination $zip -Force
        $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding Ascii
        Write-Output "SHA256 $hash  $name.zip"
    }
    Get-ChildItem -LiteralPath $dist -File | Select-Object Name,Length
} finally {
    Pop-Location
    $env:CARGO_HOME = $oldHome
    $env:CARGO_NET_OFFLINE = $oldOffline
    $env:CH270_SENSOR_HASHES = $oldManifest
}
