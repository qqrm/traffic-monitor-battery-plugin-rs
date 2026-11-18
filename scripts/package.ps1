param(
    [string]$Dll = 'target/release/traffic_monitor_battery_plugin.dll',
    [string]$EvidenceDir = 'artifacts/release',
    [switch]$VerifyPackage
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot -Parent
$Dll = (Resolve-Path -LiteralPath $Dll).Path
$EvidenceDir = (Resolve-Path -LiteralPath $EvidenceDir).Path
$manifestText = Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.toml')
if ($manifestText -notmatch '(?m)^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"') {
    throw 'Package version missing from Cargo.toml'
}
$version = $Matches[1]
$sourceSha = (& git -C $root rev-parse HEAD).Trim()
if ($LASTEXITCODE -ne 0 -or $sourceSha -notmatch '^[0-9a-f]{40}$') { throw 'Cannot determine source commit' }
if ($env:GITHUB_SHA -and $sourceSha -ne $env:GITHUB_SHA) { throw 'Checkout does not match CI source SHA' }
$trackedChanges = & git -C $root status --porcelain --untracked-files=no
if ($LASTEXITCODE -ne 0 -or $trackedChanges) { throw 'Release source must have no tracked modifications' }
$dllHash = (Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash.ToLowerInvariant()
$evidencePath = Join-Path $EvidenceDir 'acceptance.json'
if (-not (Test-Path -LiteralPath $evidencePath)) { throw 'Native TrafficMonitor acceptance evidence is required' }
$evidence = Get-Content -Raw -LiteralPath $evidencePath | ConvertFrom-Json
if ($evidence.source_sha -ne $sourceSha -or $evidence.dll_sha256 -ne $dllHash -or $evidence.failure) {
    throw 'Native evidence does not identify this successful source and DLL'
}

$dist = Join-Path $root 'dist'
$temporary = Join-Path ([IO.Path]::GetTempPath()) ('traffic-plugin-package-' + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $temporary 'stage'
$documentationPath = 'plugins/traffic-monitor-battery'
$documentation = Join-Path $stage $documentationPath
New-Item -ItemType Directory -Force $dist, $stage, $documentation | Out-Null
function Get-Verified([string]$Url, [string]$Destination, [string]$Sha256) {
    Invoke-WebRequest -Uri $Url -OutFile $Destination
    $actual = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $Sha256) { throw "Checksum mismatch for $Url" }
}
try {
    Copy-Item -LiteralPath $Dll -Destination (Join-Path $stage 'plugins/traffic_monitor_battery_plugin.dll')
    foreach ($name in 'LICENSE','README.md','THIRD_PARTY_NOTICES.md','THIRD_PARTY_RUST_LICENSES.txt') {
        $path = Join-Path $root $name
        if (-not (Test-Path -LiteralPath $path)) { throw "Required distribution notice missing: $name" }
        Copy-Item -LiteralPath $path -Destination (Join-Path $documentation $name)
    }
    Copy-Item -LiteralPath (Join-Path $root 'LICENSES') -Destination (Join-Path $documentation 'LICENSES') -Recurse
    $hscVersion = '4.3.0'
    $hscExeHash = 'e371da043710ddb8fc70af77f2ccad1cd03f8c6f49ba423e08764ad7a94a3c40'
    $hscSourceHash = '918dcacf8aef347744b36b2d259d76880fa64b3869f0f8ef26b6576b873d28a7'
    $hscSourceName = "headsetcontrol-$hscVersion.tar.gz"
    Get-Verified "https://github.com/Sapd/HeadsetControl/releases/download/$hscVersion/headsetcontrol-windows-x86_64.exe" (Join-Path $stage 'headsetcontrol.exe') $hscExeHash
    Get-Verified "https://github.com/Sapd/HeadsetControl/releases/download/$hscVersion/$hscSourceName" (Join-Path $dist $hscSourceName) $hscSourceHash
    Copy-Item -LiteralPath (Join-Path $dist $hscSourceName) -Destination $documentation

    [ordered]@{
        schema = 1
        version = $version
        source_sha = $sourceSha
        run_id = $env:GITHUB_RUN_ID
        rust = '1.100.0'
        target = 'x86_64-pc-windows-msvc'
        dll_sha256 = $dllHash
        trafficmonitor = '1.86 x64'
        physical_hardware_tested = $false
        headsetcontrol = @{ version=$hscVersion; sha256=$hscExeHash; source_sha256=$hscSourceHash }
    } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $documentation 'BUILD_INFO.json') -Encoding utf8NoBOM

    $sourceArchive = Join-Path $dist "traffic-monitor-battery-$version-source.zip"
    & git -C $root archive --format=zip -o $sourceArchive HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Corresponding source archive failed' }
    $portable = Join-Path $dist "traffic-monitor-battery-$version-windows-x86_64.zip"
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $portable -Force
    Copy-Item -LiteralPath $evidencePath -Destination (Join-Path $dist 'host-acceptance.json')
    foreach ($name in 'trafficmonitor-with-batteries.png','trafficmonitor-plugin-settings.png') {
        $screenshot = Join-Path $EvidenceDir $name
        if (-not (Test-Path -LiteralPath $screenshot -PathType Leaf) -or (Get-Item -LiteralPath $screenshot).Length -eq 0) {
            throw "Native UI evidence missing: $name"
        }
        Copy-Item -LiteralPath $screenshot -Destination (Join-Path $dist $name)
    }

    if ($VerifyPackage) {
        $installed = Join-Path $temporary 'extracted package with spaces'
        Expand-Archive -LiteralPath $portable -DestinationPath $installed
        $installedDll = Join-Path $installed 'plugins/traffic_monitor_battery_plugin.dll'
        if ((Get-FileHash -LiteralPath $installedDll -Algorithm SHA256).Hash.ToLowerInvariant() -ne $dllHash) {
            throw 'Package changed DLL bytes'
        }
        if (-not (Test-Path -LiteralPath (Join-Path $installed 'headsetcontrol.exe'))) { throw 'Extracted HeadsetControl helper missing' }
        $installedDocumentation = Join-Path $installed $documentationPath
        foreach ($file in 'LICENSE','README.md','THIRD_PARTY_NOTICES.md','THIRD_PARTY_RUST_LICENSES.txt','LICENSES/TrafficMonitorPlugins-MIT.txt','BUILD_INFO.json',$hscSourceName) {
            if (-not (Test-Path -LiteralPath (Join-Path $installedDocumentation $file))) { throw "Extracted plugin document missing: $file" }
        }
        if (@(Get-ChildItem -LiteralPath $installed -File | Where-Object Name -ne 'headsetcontrol.exe').Count -ne 0) {
            throw 'Plugin package must not place documents or licenses at the host root'
        }
        $packageEvidence = Join-Path $root 'artifacts/package'
        & (Join-Path $PSScriptRoot 'windows-plugin-smoke.ps1') -Dll $installedDll -OutputDir $packageEvidence
        $installedEvidence = Get-Content -Raw -LiteralPath (Join-Path $packageEvidence 'acceptance.json') | ConvertFrom-Json
        if ($installedEvidence.source_sha -ne $sourceSha -or $installedEvidence.dll_sha256 -ne $dllHash -or $installedEvidence.failure) {
            throw 'Extracted package did not pass native TrafficMonitor acceptance'
        }
        Copy-Item -LiteralPath (Join-Path $packageEvidence 'acceptance.json') -Destination (Join-Path $dist 'package-acceptance.json')
    }
    Get-ChildItem -LiteralPath $dist -File | Where-Object Name -ne 'SHA256SUMS' | Sort-Object Name | ForEach-Object {
        (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + $_.Name
    } | Set-Content -LiteralPath (Join-Path $dist 'SHA256SUMS') -Encoding ascii
    Write-Host "Packaged TrafficMonitor plugin $version at $sourceSha; DLL SHA-256 $dllHash"
}
finally {
    Remove-Item -LiteralPath $temporary -Recurse -Force
}
