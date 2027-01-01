# Build and stage the Windows binaries. No device access is needed.
[CmdletBinding()]
param([switch]$Offline, [switch]$Package)

$ErrorActionPreference = 'Stop'
$oldHome = $env:CARGO_HOME
$oldOffline = $env:CARGO_NET_OFFLINE
$oldManifest = $env:CH270_SENSOR_HASHES
$oldCollector = $env:CH270_SENSOR_DIR
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
$model = $null
$tmp = $null
Push-Location -LiteralPath $PSScriptRoot
try {
    $localCache = Join-Path $PSScriptRoot '.cargo-local'
    if (Test-Path -LiteralPath $localCache -PathType Container) {
        $env:CARGO_HOME = $localCache
    }
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    $version = (Get-Content -LiteralPath 'Cargo.toml' | Select-String '^version = "(.+)"$').Matches[0].Groups[1].Value
    $name = "CH270-Rust-v$version-Windows-x64"
    $dist = Join-Path $PSScriptRoot "dist\preview\$name"
    $temp = Join-Path $PSScriptRoot '.work\temp'
    New-Item -ItemType Directory -Force -Path $dist,$temp | Out-Null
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
    # Copy the same relative paths into the preview and ZIP so the offline
    # documentation works in both. Never package a whole output directory.
    $documents = @(
        'README.md', '使用说明.txt', 'LICENSE', 'CHANGELOG.md', 'ROADMAP.md',
        'docs\architecture\架构说明.md', 'docs\protocol\底座通信.md', 'docs\development\工作区.md'
    )
    $screens = @(
        'CH270.png', 'CH270-studio.png', 'CH270-mach120.png', 'CH270-case-067.png', 'CH270-closeup.png', 'CH270-tour.webp', 'CH270-settings.png', 'CH270-general.png', 'CH270-names.png',
        'CH270-sources.png', 'CH270-points.png', 'CH270-view.png', 'CH270-home-airflow.png', 'CH270-dynamics.png',
        'CH270-control-wide.png', 'CH270-control-drag.png', 'CH270-response.png', 'CH270-history.png',
        'CH270-control.png', 'CH270-card.png', 'CH270-fan-detail.png', 'CH270-gpu.png', 'CH270-pcb.png', 'CH270-cpu.png', 'CH270-lid.png',
        'CH270-intake.png', 'CH270-fans.png', 'CH270-side-120.png', 'CH270-side-140.png',
        'CH270-memory.png', 'CH270-board.png', 'CH270-board-rear.png', 'CH270-exploded.png', 'CH270-top.png', 'CH270-left.png'
    ) | ForEach-Object { "docs\images\$_" }
    foreach ($item in ($documents + $screens)) {
        $output = Join-Path $dist $item
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $output) | Out-Null
        Copy-Item -LiteralPath $item -Destination $output -Force
    }
    # The GLB exporter requires a new file. Publish only a complete export.
    $model = Join-Path $temp "CH270-$([guid]::NewGuid()).glb"
    cargo run --locked --example export_glb -- $model
    if ($LASTEXITCODE -ne 0) { throw 'Model export failed.' }
    Copy-Item -LiteralPath $model -Destination (Join-Path $dist 'docs\CH270.glb') -Force
    $notices = Join-Path $dist 'licenses'
    New-Item -ItemType Directory -Force -Path $notices | Out-Null
    $files = @('ch270.exe','ch270.exe.sha256','docs\CH270.glb') + $documents + $screens
    foreach ($notice in (Get-ChildItem -LiteralPath 'sensors\notices' -File)) {
        Copy-Item -LiteralPath $notice.FullName -Destination $notices -Force
        $files += 'licenses\' + $notice.Name
    }
    if ($Package) {
        $packages = Join-Path $PSScriptRoot 'dist\packages'
        New-Item -ItemType Directory -Force -Path $packages | Out-Null
        $zip = Join-Path $packages "$name.zip"
        $tmp = Join-Path $temp "$name-$([guid]::NewGuid()).zip"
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
    # Remove only this run's temporary outputs, including on failed exports.
    foreach ($file in @($model, $tmp)) {
        if ($file -and (Test-Path -LiteralPath $file -PathType Leaf)) {
            Remove-Item -LiteralPath $file -ErrorAction Continue
        }
    }
    Pop-Location
    $env:CARGO_HOME = $oldHome
    $env:CARGO_NET_OFFLINE = $oldOffline
    $env:CH270_SENSOR_HASHES = $oldManifest
    $env:CH270_SENSOR_DIR = $oldCollector
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}
