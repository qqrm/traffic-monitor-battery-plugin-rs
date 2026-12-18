param(
    [Parameter(Mandatory = $true)][string]$Dll,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [string]$HostArchive
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:BATTERY_HOSTED_SMOKE -ne '1') {
    throw 'Native host acceptance requires the disposable GitHub-hosted Windows job. Do not spoof these variables on a working desktop.'
}
if (-not [Environment]::UserInteractive -or (Get-Process -Id $PID).SessionId -eq 0) {
    throw 'Native TrafficMonitor acceptance requires an interactive Windows session.'
}
$Dll = (Resolve-Path -LiteralPath $Dll).Path
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).Path
$repository = Split-Path -Parent $PSScriptRoot
# TrafficMonitor deliberately refuses portable mode below the user's Temp directory.
# Use a unique sibling of the checkout instead. Do not collect the downloaded host
# executable, its dependencies, or the disposable harness in the uploaded artifact.
$runRoot = Join-Path (Split-Path -Parent $env:GITHUB_WORKSPACE) ('traffic host installation ' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $runRoot | Out-Null
$checks = [System.Collections.Generic.List[string]]::new()
$owned = [System.Collections.Generic.List[System.Diagnostics.Process]]::new()
$streams = @{}
$harnessReports = [System.Collections.Generic.List[object]]::new()
$hostUi = @()
$loadedModule = $null
$failure = $null
$hostHash = '948ddc12cc582e8cf0b7b32e0064544f6f711265a7671c2e47343a6a0ff4908e'
$hostUrl = 'https://github.com/zhongyang219/TrafficMonitor/releases/download/V1.86/TrafficMonitor_V1.86_x64.zip'
$hostProcess = $null
$hostDirectory = $null
$configPath = $null
$hostExitCode = $null
$previewExitCode = $null
$baselineExitCode = $null

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class TrafficSmoke {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, UIntPtr w, IntPtr l);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", ExactSpelling=true)] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr w, IntPtr l, uint flags, uint timeout, out UIntPtr result);
    public static bool Responsive(IntPtr window) { UIntPtr result; return SendMessageTimeout(window,0,UIntPtr.Zero,IntPtr.Zero,2,2000,out result)!=IntPtr.Zero; }
    public static IntPtr MainWindow(int pid) {
        IntPtr result = IntPtr.Zero;
        EnumWindows((w,d) => {
            uint owner; GetWindowThreadProcessId(w,out owner);
            if(owner == pid) { var name = new StringBuilder(256); GetClassName(w,name,name.Capacity); if(name.ToString()=="TrafficMonitor_r7XZaS4p") result=w; }
            return true;
        },IntPtr.Zero);
        return result;
    }
}
'@
function Require([bool]$Condition, [string]$Description) {
    if (-not $Condition) { throw "Failed: $Description" }
    $checks.Add($Description)
}
function Start-Owned([string]$Program, [string[]]$Arguments, [string]$WorkingDirectory = $runRoot) {
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Program
    $info.WorkingDirectory = $WorkingDirectory
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($argument in $Arguments) { $info.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($info)
    $owned.Add($process)
    $streams[$process.Id] = @($process.StandardOutput.ReadToEndAsync(), $process.StandardError.ReadToEndAsync())
    return $process
}
function Wait-Success([Diagnostics.Process]$Process, [string]$Description, [int]$TimeoutMs = 90000) {
    if (-not $Process.WaitForExit($TimeoutMs)) { throw "Timed out: $Description" }
    if ($Process.ExitCode -ne 0) {
        $log = $streams[$Process.Id]
        throw "$Description exited $($Process.ExitCode): $($log[1].GetAwaiter().GetResult())"
    }
}
function Wait-Condition([scriptblock]$Condition, [string]$Description, [int]$TimeoutMs = 30000) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $Condition)) {
        if ($timer.ElapsedMilliseconds -ge $TimeoutMs) { throw "Timed out: $Description" }
        Start-Sleep -Milliseconds 100
    }
}
function Import-Msvc {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere)) { throw 'Visual Studio locator is missing' }
    $installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if ($LASTEXITCODE -ne 0 -or -not $installation) { throw 'MSVC x64 build tools are missing' }
    $devCmd = Join-Path $installation 'Common7/Tools/VsDevCmd.bat'
    # cmd.exe does not use the CommandLineToArgvW quote rules used by PowerShell 7.
    # Invoke a simple relative filename and pass the discovered path in the child
    # environment instead of nesting a quoted command inside a native argument.
    @'
@echo off
call "%TMPLUGIN_VSDEVCMD%" -no_logo -arch=x64 -host_arch=x64 >nul
if errorlevel 1 exit /b %errorlevel%
set
'@ | Set-Content -LiteralPath (Join-Path $runRoot 'import-msvc.cmd') -Encoding ascii
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $env:ComSpec
    $info.WorkingDirectory = $runRoot
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.Environment['TMPLUGIN_VSDEVCMD'] = $devCmd
    foreach ($argument in '/d','/c','import-msvc.cmd') { $info.ArgumentList.Add($argument) }
    # This output contains environment variables. Consume it in memory only and
    # deliberately keep this process out of Start-Owned's diagnostic log capture.
    $setup = [Diagnostics.Process]::Start($info)
    try {
        $outputTask = $setup.StandardOutput.ReadToEndAsync()
        $errorTask = $setup.StandardError.ReadToEndAsync()
        if (-not $setup.WaitForExit(60000)) { $setup.Kill($true); throw 'MSVC developer environment setup timed out' }
        if ($setup.ExitCode -ne 0) { throw "MSVC developer environment could not be loaded: $($errorTask.GetAwaiter().GetResult())" }
        $envLines = $outputTask.GetAwaiter().GetResult() -split '\r?\n'
    } finally { $setup.Dispose() }
    foreach ($line in $envLines) {
        if ($line -match '^([^=]+)=(.*)$') { [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process') }
    }
}
try {
    Require (@(Get-Process -Name TrafficMonitor -ErrorAction SilentlyContinue).Count -eq 0) 'acceptance does not attach to an existing TrafficMonitor instance'
    Require (@(Get-Process -Name wireless-battery -ErrorAction SilentlyContinue).Count -eq 0) 'standalone battery application is not running'
    Import-Msvc
    $contractRunner = Join-Path $runRoot 'native-contract-controls.exe'
    $runnerBuild = & rustc --edition=2024 -D warnings (Join-Path $repository 'scripts/native-contract-controls.rs') -o $contractRunner 2>&1
    $runnerBuild | Set-Content -LiteralPath (Join-Path $OutputDir 'native-control-runner-build.txt') -Encoding utf8NoBOM
    if ($LASTEXITCODE -ne 0) { throw "Native contract runner compilation failed: $runnerBuild" }
    $nativeEvidence = Join-Path $OutputDir 'native-contracts'
    Wait-Success (Start-Owned -Program $contractRunner -Arguments @($repository,(Join-Path $runRoot 'native-contract-work'),$nativeEvidence)) 'MSVC analysis, adapter contracts and negative controls' 360000
    $nativeContracts = Get-Content -Raw -LiteralPath (Join-Path $nativeEvidence 'native-contract-controls.json') | ConvertFrom-Json
    Require ($nativeContracts.source_sha -eq $env:GITHUB_SHA -and $null -eq $nativeContracts.failure -and
        @($nativeContracts.receipts | Where-Object outcome -eq 'passed').Count -eq 1 -and
        @($nativeContracts.receipts | Where-Object outcome -eq 'detected').Count -eq 2) 'native adapter contracts pass and both isolated defects are detected for this source revision'
    $dependencies = & dumpbin.exe /nologo /dependents $Dll 2>&1
    $dependencies | Set-Content -LiteralPath (Join-Path $OutputDir 'dll-dependencies.txt') -Encoding utf8NoBOM
    if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the production DLL import dependencies' }
    $extraRuntime = @($dependencies | Where-Object { $_ -match '^\s*(?:VCRUNTIME\d|MSVCP\d|MSVCR\d|MFC\d)[^\s]*\.dll\s*$' })
    Require ($extraRuntime.Count -eq 0) 'plugin has no external Visual C++ or MFC runtime DLL dependency'
    $harness = Join-Path $runRoot 'plugin_host.exe'
    Push-Location $runRoot
    try {
        $compile = & cl.exe /nologo /std:c++20 /EHsc /W4 /WX /permissive- /DUNICODE /D_UNICODE /external:W0 "/external:I$(Join-Path $repository 'native/vendor')" "/I$(Join-Path $repository 'native')" (Join-Path $repository 'native/tests/plugin_host.cpp') "/Fe:$harness" user32.lib 2>&1
        $compile | Set-Content -LiteralPath (Join-Path $OutputDir 'harness-build.txt') -Encoding utf8NoBOM
        if ($LASTEXITCODE -ne 0) { throw "Independent MSVC ABI harness compilation failed: $compile" }
    } finally { Pop-Location }
    $checks.Add('independent C++ consumer compiles against the pinned official TrafficMonitor interface')
    foreach ($mode in 'preview','real','invalid') {
        $configDirectory = Join-Path $runRoot "harness $mode"
        New-Item -ItemType Directory -Path $configDirectory | Out-Null
        $modeConfigPath = Join-Path $configDirectory 'traffic-monitor-battery.json'
        if ($mode -eq 'invalid') { '{this is not valid JSON' | Set-Content -LiteralPath $modeConfigPath -Encoding utf8NoBOM }
        else {
            @{schema_version=1;poll_interval_secs=60;preview=($mode -eq 'preview')} | ConvertTo-Json |
                Set-Content -LiteralPath $modeConfigPath -Encoding utf8NoBOM
        }
        $report = Join-Path $OutputDir "harness-$mode.json"
        Wait-Success (Start-Owned -Program $harness -Arguments @($Dll,$configDirectory,$mode,$report)) "native plugin ABI $mode"
        $parsed = Get-Content -Raw -LiteralPath $report | ConvertFrom-Json
        Require ($parsed.source_sha -eq $env:GITHUB_SHA -and $parsed.run_id -eq $env:GITHUB_RUN_ID -and $null -eq $parsed.failure) "native $mode evidence belongs to this source revision and run"
        $harnessReports.Add($parsed)
        Copy-Item -LiteralPath $modeConfigPath -Destination (Join-Path $OutputDir "settings-$mode.json")
    }
    if (-not $HostArchive) {
        $HostArchive = Join-Path $env:RUNNER_TEMP 'TrafficMonitor_V1.86_x64.zip'
        if (-not (Test-Path -LiteralPath $HostArchive)) { Invoke-WebRequest -Uri $hostUrl -OutFile $HostArchive }
    }
    $HostArchive = (Resolve-Path -LiteralPath $HostArchive).Path
    Require ((Get-FileHash -LiteralPath $HostArchive -Algorithm SHA256).Hash.ToLowerInvariant() -eq $hostHash) 'official TrafficMonitor host archive matches the pinned upstream SHA-256'
    $installation = Join-Path $runRoot 'TrafficMonitor install'
    Expand-Archive -LiteralPath $HostArchive -DestinationPath $installation
    $hostExe = @(Get-ChildItem -LiteralPath $installation -Recurse -File -Filter TrafficMonitor.exe)
    Require ($hostExe.Count -eq 1) 'official host archive contains exactly one TrafficMonitor executable'
    $hostExe = $hostExe[0].FullName
    $hostDirectory = Split-Path -Parent $hostExe
    $plugins = Join-Path $hostDirectory 'plugins'
    New-Item -ItemType Directory -Force -Path $plugins | Out-Null
    $installedDll = Join-Path $plugins ([IO.Path]::GetFileName($Dll))
    Copy-Item -LiteralPath $Dll -Destination $installedDll
    Require ((Get-FileHash -LiteralPath $installedDll -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash) 'actual host loads a byte-identical copy of the requested DLL'
    # An optional HeadsetControl companion belongs beside TrafficMonitor.exe, not in plugins/.
    $helper = Join-Path (Split-Path -Parent (Split-Path -Parent $Dll)) 'headsetcontrol.exe'
    if (Test-Path -LiteralPath $helper) { Copy-Item -LiteralPath $helper -Destination (Join-Path $hostDirectory 'headsetcontrol.exe') }
    @'
[config]
portable_mode=true
'@ | Set-Content -LiteralPath (Join-Path $hostDirectory 'global_cfg.ini') -Encoding utf8NoBOM
    @'
[general]
language=1033
check_update_when_start=false
monitor_time_span=1000
hardware_monitor_item=0
[config]
show_task_bar_wnd=true
hide_main_window=true
show_notify_icon=true
show_tool_tip=true
notify_icon_auto_adapt=false
[task_bar]
tbar_display_item=3
plugin_display_item=qqrm.battery.01,qqrm.battery.02
task_bar_wnd_on_left=true
taskbar_left_space_win11=0
taskbar_right_space_win11=280
show_tool_tip=true
horizontal_arrange=false
show_status_bar=true
cm_graph_type=false
font_name=Segoe UI
font_size=10
'@ | Set-Content -LiteralPath (Join-Path $hostDirectory 'config.ini') -Encoding utf8NoBOM
    $configPath = Join-Path $plugins 'traffic-monitor-battery.json'
    function Invoke-HostAcceptance([string]$Mode) {
        $hostProcess = Start-Owned -Program $hostExe -Arguments @() -WorkingDirectory $hostDirectory
        Wait-Condition {
            if ($hostProcess.HasExited) { throw "TrafficMonitor exited with $($hostProcess.ExitCode) before plugin load" }
            $hostProcess.Refresh()
            $module = @($hostProcess.Modules | Where-Object { $_.FileName -eq $installedDll })
            if ($module.Count -eq 1) { $script:loadedModule = [ordered]@{path=$module[0].FileName;size=$module[0].ModuleMemorySize;base_address=$module[0].BaseAddress.ToInt64()}; return $true }
            return $false
        } 'Windows module enumeration observes the plugin loaded in real TrafficMonitor'
        $checks.Add('Windows independently observes the exact plugin DLL mapped into official TrafficMonitor')
        $probeProgram = Join-Path $env:SystemRoot 'System32/WindowsPowerShell/v1.0/powershell.exe'
        $probeOutput = Join-Path $OutputDir "host-$Mode"
        New-Item -ItemType Directory -Force -Path $probeOutput | Out-Null
        $probe = Start-Owned -Program $probeProgram -Arguments @('-NoLogo','-NoProfile','-NonInteractive','-Mta','-ExecutionPolicy','Bypass','-File',
            (Join-Path $PSScriptRoot 'windows-host-ui.ps1'),'-ProcessId',([string]$hostProcess.Id),'-OutputDir',$probeOutput,'-ConfigPath',$configPath,'-DllName',([IO.Path]::GetFileName($Dll)),'-Mode',$Mode)
        Wait-Success $probe "real TrafficMonitor desktop and settings acceptance ($Mode)" 180000
        $ui = Get-Content -Raw -LiteralPath (Join-Path $probeOutput 'host-ui.json') | ConvertFrom-Json
        Require ($null -eq $ui.failure -and $ui.source_sha -eq $env:GITHUB_SHA -and $ui.run_id -eq $env:GITHUB_RUN_ID) "real host UI evidence matches this source revision and CI run ($Mode)"
        Require (@(Get-Process -Name wireless-battery -ErrorAction SilentlyContinue).Count -eq 0) 'plugin integration never starts the standalone application'
        $main = [TrafficSmoke]::MainWindow($hostProcess.Id)
        Require ($main -ne [IntPtr]::Zero) 'official host remains running after plugin interaction'
        Require ([TrafficSmoke]::PostMessage($main,0x111,[UIntPtr]0xE141,[IntPtr]::Zero)) 'the ordinary TrafficMonitor Exit command is delivered'
        Require ($hostProcess.WaitForExit(15000)) 'TrafficMonitor exits promptly with the plugin worker active'
        $script:hostUi += $ui
        return $hostProcess.ExitCode
    }
    @{schema_version=1;poll_interval_secs=60;preview=$true} | ConvertTo-Json | Set-Content -LiteralPath $configPath -Encoding utf8NoBOM
    $previewExitCode = Invoke-HostAcceptance 'preview'
    $current = Get-Content -Raw -LiteralPath $configPath | ConvertFrom-Json
    Require ($current.poll_interval_secs -eq 45 -and $current.preview -and $current.show_percent) 'preview-run settings persist after TrafficMonitor exits'
    $current.preview = $false
    $current | ConvertTo-Json | Set-Content -LiteralPath $configPath -Encoding utf8NoBOM
    $hostExitCode = Invoke-HostAcceptance 'real'
    $persisted = Get-Content -Raw -LiteralPath $configPath | ConvertFrom-Json
    Require ($persisted.poll_interval_secs -eq 45 -and -not $persisted.preview -and $persisted.show_percent) 'user settings and real mode persist after TrafficMonitor exits'
    # The package consumes the shared evidence names; both runs keep their own copies.
    foreach ($name in 'trafficmonitor-with-batteries.png','trafficmonitor-plugin-settings.png') {
        Copy-Item -LiteralPath (Join-Path (Join-Path $OutputDir 'host-preview') $name) -Destination (Join-Path $OutputDir $name)
    }

    # Do not interpret a GUI/MFC dialog result as a console exit convention.
    # Demonstrate the pinned host's own result with the same Exit command, in a
    # separate copy containing no plugins. Never accept arbitrary nonzero codes.
    $baselineDirectory = Join-Path $runRoot 'unmodified host exit baseline'
    New-Item -ItemType Directory -Path $baselineDirectory | Out-Null
    foreach ($entry in Get-ChildItem -LiteralPath $hostDirectory -Force) {
        if ($entry.Name -ne 'plugins') { Copy-Item -LiteralPath $entry.FullName -Destination $baselineDirectory -Recurse }
    }
    $baselineExe = Join-Path $baselineDirectory ([IO.Path]::GetFileName($hostExe))
    Require ((Get-FileHash -LiteralPath $baselineExe -Algorithm SHA256).Hash -eq (Get-FileHash -LiteralPath $hostExe -Algorithm SHA256).Hash) 'shutdown control uses the byte-identical official host executable'
    $baseline = Start-Owned -Program $baselineExe -Arguments @() -WorkingDirectory $baselineDirectory
    Wait-Condition {
        if ($baseline.HasExited) { throw "Unmodified host exited before its shutdown control: $($baseline.ExitCode)" }
        $window = [TrafficSmoke]::MainWindow($baseline.Id)
        return $window -ne [IntPtr]::Zero -and [TrafficSmoke]::Responsive($window)
    } 'unmodified host initializes its own responsive main window'
    Start-Sleep -Milliseconds 1200
    $baseline.Refresh()
    Require (@($baseline.Modules | Where-Object { [IO.Path]::GetFileName($_.FileName) -eq [IO.Path]::GetFileName($Dll) }).Count -eq 0) 'shutdown control runs without the battery plugin DLL'
    $baselineMain = [TrafficSmoke]::MainWindow($baseline.Id)
    Require ($baselineMain -ne [IntPtr]::Zero -and [TrafficSmoke]::PostMessage($baselineMain,0x111,[UIntPtr]0xE141,[IntPtr]::Zero)) 'the same ordinary Exit command is delivered to the unmodified host'
    Require ($baseline.WaitForExit(15000)) 'unmodified host exits promptly through its ordinary Exit command'
    $baselineExitCode = $baseline.ExitCode
    Require ($baselineExitCode -in @(0,2)) 'unmodified host shutdown returns a bounded normal dialog result'
    Require ($hostExitCode -eq $baselineExitCode) 'plugin host shutdown matches the demonstrated unmodified host exit code'
} catch {
    $failure = $_.Exception.ToString()
} finally {
    foreach ($process in $owned) {
        try {
            if (-not $process.HasExited) {
                $window = [TrafficSmoke]::MainWindow($process.Id)
                if ($window -ne [IntPtr]::Zero) { [TrafficSmoke]::PostMessage($window,0x111,[UIntPtr]0xE141,[IntPtr]::Zero) | Out-Null }
                if (-not $process.WaitForExit(5000)) { $process.Kill($true); $process.WaitForExit() }
            }
            $log = $streams[$process.Id]
            $log[0].GetAwaiter().GetResult() | Set-Content -LiteralPath (Join-Path $OutputDir "stdout-$($process.Id).txt") -Encoding utf8NoBOM
            $log[1].GetAwaiter().GetResult() | Set-Content -LiteralPath (Join-Path $OutputDir "stderr-$($process.Id).txt") -Encoding utf8NoBOM
        } catch { Write-Warning $_ }
    }
    if ($configPath -and (Test-Path -LiteralPath $configPath)) { Copy-Item -LiteralPath $configPath -Destination (Join-Path $OutputDir 'host-plugin-settings.json') }
    if ($hostDirectory -and (Test-Path -LiteralPath (Join-Path $hostDirectory 'config.ini'))) { Copy-Item -LiteralPath (Join-Path $hostDirectory 'config.ini') -Destination (Join-Path $OutputDir 'host-config.ini') }
    [ordered]@{schema=1;source_sha=$env:GITHUB_SHA;run_id=$env:GITHUB_RUN_ID;dll_sha256=(Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash.ToLowerInvariant();
        host_version='1.86';host_archive_url=$hostUrl;host_archive_sha256=$hostHash;host_module=$loadedModule;host_exit_code=$hostExitCode;preview_exit_code=$previewExitCode;baseline_exit_code=$baselineExitCode;physical_hardware_tested=$false;
        checks=@($checks);harness=@($harnessReports);host_ui=$hostUi;failure=$failure} |
        ConvertTo-Json -Depth 20 | Set-Content -LiteralPath (Join-Path $OutputDir 'acceptance.json') -Encoding utf8NoBOM
    try { Remove-Item -LiteralPath $runRoot -Recurse -Force } catch { Write-Warning "Could not remove the isolated host test directory: $_" }
}
if ($failure) { throw $failure }
Write-Host "Native plugin and official TrafficMonitor acceptance passed: $($checks.Count) outer checks."
