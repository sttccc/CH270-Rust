[CmdletBinding()]
param([Parameter(Mandatory)][string]$Destination,[switch]$Offline)

$ErrorActionPreference = 'Stop'
$cache = Join-Path $PSScriptRoot '..\.work\lhm'
New-Item -ItemType Directory -Force -Path $cache,$Destination | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
$packages = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'packages.json') -Raw | ConvertFrom-Json
foreach ($pkg in $packages) {
    $file = Join-Path $cache $pkg.cache
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) {
        if ($Offline) { throw "Missing cached package $($pkg.id)" }
        $id = $pkg.id.ToLowerInvariant()
        $version = $pkg.version
        $url = "https://api.nuget.org/v3-flatcontainer/$id/$version/$id.$version.nupkg"
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $file
    }
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $pkg.sha256) {
        throw "SHA256 mismatch for $($pkg.id)"
    }
    $z = [System.IO.Compression.ZipFile]::OpenRead($file)
    try {
        $entry = $z.GetEntry($pkg.item)
        if (!$entry) { throw "Missing $($pkg.item)" }
        $dll = Join-Path $Destination $entry.Name
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$dll,$true)
    } finally {
        $z.Dispose()
    }
}

$csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$lib = Join-Path $Destination 'LibreHardwareMonitorLib.dll'
$exe = Join-Path $Destination 'ch270-sensors.exe'
& $csc /nologo /platform:x64 /target:exe /optimize+ "/out:$exe" "/reference:$lib" "/reference:$Destination\DiskInfoToolkit.dll" /reference:System.Web.Extensions.dll (Join-Path $PSScriptRoot 'Collector.cs')
if ($LASTEXITCODE -ne 0) { throw 'Sensor helper build failed.' }
