# Build and stage the Windows binaries. No device access is needed.
[CmdletBinding()]
param([switch]$Offline, [switch]$Package)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
$oldOffline = $env:CARGO_NET_OFFLINE
$oldManifest = $env:CH270_SENSOR_HASHES
$oldCollector = $env:CH270_SENSOR_DIR
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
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
    # Keep the private collector out of the portable directory. Only the
    # fixed manifest below is embedded, even if the build cache has extras.
    $collector = Join-Path $PSScriptRoot '.work\collector'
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
    $env:CH270_SENSOR_DIR = $collector
    cargo test --locked
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    # Keep local source and registry paths out of panic strings in downloads.
    $flags = if ($oldFlags) { $oldFlags -split [char]31 }
             elseif ($env:RUSTFLAGS) { $env:RUSTFLAGS -split '\s+' }
             else { @('-C', 'target-feature=+crt-static') }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $env:CARGO_ENCODED_RUSTFLAGS = (@($flags) + @("--remap-path-prefix=$PSScriptRoot=.", "--remap-path-prefix=$cargoHome=/cargo")) -join [char]31
    cargo build --release --locked --bin ch270
    if ($LASTEXITCODE -ne 0) { throw 'Build failed.' }
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags

    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $src = Join-Path $target 'release\ch270.exe'
    $dest = Join-Path $dist 'ch270.exe'
    Copy-Item -LiteralPath $src -Destination $dest -Force
    $exeHash = (Get-FileHash -LiteralPath $dest -Algorithm SHA256).Hash.ToLowerInvariant()
    if ((Get-FileHash -LiteralPath $src).Hash -ne $exeHash) { throw 'Copy check failed for ch270.exe' }
    $verify = Start-Process -FilePath $dest -ArgumentList '--verify' -WindowStyle Hidden -Wait -PassThru
    if ($verify.ExitCode -ne 0) { throw 'Embedded collector verification failed.' }
    "$exeHash  ch270.exe" | Set-Content -LiteralPath "$dest.sha256" -Encoding Ascii
    Copy-Item -LiteralPath 'README.md','使用说明.txt','LICENSE' -Destination $dist -Force
    $docs = Join-Path $dist 'docs'
    New-Item -ItemType Directory -Force -Path $docs | Out-Null
    $screens = @('docs\CH270.png','docs\CH270-tour.webp','docs\CH270-settings.png','docs\CH270-general.png','docs\CH270-sources.png','docs\CH270-points.png','docs\CH270-view.png','docs\CH270-dynamics.png','docs\CH270-gpu.png','docs\CH270-pcb.png','docs\CH270-cpu.png','docs\CH270-lid.png','docs\CH270-intake.png','docs\CH270-fans.png','docs\CH270-side-120.png','docs\CH270-side-140.png','docs\CH270-board.png','docs\CH270-board-rear.png','docs\CH270-exploded.png','docs\CH270-top.png','docs\CH270-left.png')
    Copy-Item -LiteralPath $screens -Destination $docs -Force
    # The editable reference model is optional. The executable has its own mesh.
    $model = Join-Path $PSScriptRoot ".work\CH270-$([guid]::NewGuid()).glb"
    cargo run --locked --example export_glb -- $model
    if ($LASTEXITCODE -ne 0) { throw 'Model export failed.' }
    Copy-Item -LiteralPath $model -Destination (Join-Path $docs 'CH270.glb') -Force
    # Only stage the fixed package manifest. No user settings, reports, or OEM binaries.
    $notices = Join-Path $dist 'licenses'
    New-Item -ItemType Directory -Force -Path $notices | Out-Null
    $files = @('ch270.exe','ch270.exe.sha256','README.md','使用说明.txt','LICENSE','docs\CH270.glb') + $screens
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
    $env:CH270_SENSOR_DIR = $oldCollector
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}
