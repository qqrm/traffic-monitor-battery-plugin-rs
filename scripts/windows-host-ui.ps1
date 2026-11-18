param(
    [Parameter(Mandatory = $true)][int]$ProcessId,
    [Parameter(Mandatory = $true)][string]$OutputDir,
    [Parameter(Mandatory = $true)][string]$ConfigPath,
    [Parameter(Mandatory = $true)][string]$DllName
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:BATTERY_HOSTED_SMOKE -ne '1') {
    throw 'This UI probe is restricted to the disposable GitHub-hosted Windows acceptance job.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class TrafficNative {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left,Top,Right,Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X,Y; }
    public class Window { public long Handle,Parent,ActualParent,Style,ExStyle; public string Class,Title; public bool Visible; public int Left,Top,Right,Bottom,Cloaked,LayeredAlpha; }
    public class DesktopState { public int SessionId,InputOpenError,ThreadReceivesInput,InputReceivesInput; public uint ThreadId,HostThreadId; public string WindowStation,ThreadDesktop,InputDesktop,HostDesktop; }
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll", EntryPoint="GetWindowLongPtrW")] static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr window, out uint color, out byte alpha, out uint flags);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out int value, int size);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("user32.dll")] static extern IntPtr GetProcessWindowStation();
    [DllImport("user32.dll", SetLastError=true)] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll", EntryPoint="GetUserObjectInformationW", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool UserObjectName(IntPtr handle, int index, StringBuilder value, uint size, out uint needed);
    [DllImport("user32.dll", EntryPoint="GetUserObjectInformationW", SetLastError=true)] static extern bool UserObjectInput(IntPtr handle, int index, out int value, uint size, out uint needed);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool PostMessage(IntPtr window, uint message, UIntPtr w, IntPtr l);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", ExactSpelling=true, SetLastError=true)] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr w, IntPtr l, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", ExactSpelling=true, CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr SendMessageText(IntPtr window, uint message, UIntPtr w, StringBuilder text, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out Point position);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string className, string title);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    public static IntPtr WindowAt(int x,int y) { return WindowFromPoint(new Point {X=x,Y=y}); }
    static string ObjectName(IntPtr handle) {
        if(handle==IntPtr.Zero) return "<unavailable>";
        var name=new StringBuilder(512); uint needed;
        return UserObjectName(handle,2,name,(uint)name.Capacity*2,out needed) ? name.ToString() : "<error:"+Marshal.GetLastWin32Error()+">";
    }
    static int ReceivesInput(IntPtr desktop) { uint needed; int value; return desktop!=IntPtr.Zero && UserObjectInput(desktop,6,out value,4,out needed) ? value : -1; }
    public static DesktopState Desktop(IntPtr host) {
        uint tid=GetCurrentThreadId(),pid; uint hostTid=GetWindowThreadProcessId(host,out pid);
        IntPtr thread=GetThreadDesktop(tid),input=OpenInputDesktop(0,false,1);
        int error=input==IntPtr.Zero ? Marshal.GetLastWin32Error() : 0;
        try { return new DesktopState { SessionId=System.Diagnostics.Process.GetCurrentProcess().SessionId,ThreadId=tid,HostThreadId=hostTid,
            WindowStation=ObjectName(GetProcessWindowStation()),ThreadDesktop=ObjectName(thread),InputDesktop=ObjectName(input),
            HostDesktop=ObjectName(GetThreadDesktop(hostTid)),InputOpenError=error,ThreadReceivesInput=ReceivesInput(thread),InputReceivesInput=ReceivesInput(input) }; }
        finally { if(input!=IntPtr.Zero) CloseDesktop(input); }
    }
    public static Window Describe(IntPtr w) {
        var className = new StringBuilder(256); GetClassName(w,className,className.Capacity);
        var title = new StringBuilder(8192); GetWindowText(w,title,title.Capacity);
        Rect bounds; GetWindowRect(w,out bounds);
        int cloak; if(DwmGetWindowAttribute(w,14,out cloak,4)!=0) cloak=-1;
        uint color,flags; byte alpha; int layeredAlpha = GetLayeredWindowAttributes(w,out color,out alpha,out flags) ? alpha : -1;
        return new Window { Handle=w.ToInt64(),Parent=GetParent(w).ToInt64(),ActualParent=GetAncestor(w,1).ToInt64(),
            Class=className.ToString(),Title=title.ToString(),Visible=IsWindowVisible(w),Left=bounds.Left,Top=bounds.Top,Right=bounds.Right,Bottom=bounds.Bottom,
            Style=GetWindowLongPtr(w,-16).ToInt64(),ExStyle=GetWindowLongPtr(w,-20).ToInt64(),Cloaked=cloak,LayeredAlpha=layeredAlpha };
    }
    static void Add(List<Window> result, HashSet<IntPtr> seen, IntPtr w, int pid) {
        uint owner; GetWindowThreadProcessId(w,out owner);
        if(owner != pid || !seen.Add(w)) return;
        result.Add(Describe(w));
    }
    public static Window[] Windows(int pid) {
        var result = new List<Window>(); var seen = new HashSet<IntPtr>();
        EnumWindows((w,d) => { Add(result,seen,w,pid); EnumChildWindows(w,(c,a) => {Add(result,seen,c,pid); return true;},IntPtr.Zero); return true;},IntPtr.Zero);
        return result.ToArray();
    }
    public static bool Responsive(IntPtr window) {
        UIntPtr result; return SendMessageTimeout(window,0,UIntPtr.Zero,IntPtr.Zero,2,2000,out result) != IntPtr.Zero;
    }
    public static string ReadText(IntPtr window) {
        UIntPtr result; var value = new StringBuilder(8192);
        if(SendMessageText(window,0xD,new UIntPtr((uint)value.Capacity),value,2,2000,out result)==IntPtr.Zero) throw new Exception("WM_GETTEXT timed out");
        return value.ToString();
    }
    public static uint CheckState(IntPtr window) {
        UIntPtr result; if(SendMessageTimeout(window,0xF0,UIntPtr.Zero,IntPtr.Zero,2,2000,out result)==IntPtr.Zero) throw new Exception("BM_GETCHECK timed out");
        return result.ToUInt32();
    }
    public static void PostCommand(IntPtr window, uint command) {
        if(!PostMessage(window,0x111,new UIntPtr(command),IntPtr.Zero))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(),"Could not post TrafficMonitor command");
    }
    public static void Click(int x, int y) { SetCursorPos(x,y); mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero); }
}
'@
$checks = New-Object 'System.Collections.Generic.List[string]'
$failure = $null
$lastWindows = @()
$tooltipText = ''
$realTooltipText = ''
$hostUiText = ''
$optionsText = ''
$taskbar = $null
$main = [IntPtr]::Zero
$taskbarHitWindow = 0
$shellActivationNeeded = $false
$desktopTrace = New-Object 'System.Collections.Generic.List[object]'

function Require([bool]$Condition, [string]$Description) {
    if (-not $Condition) { throw "Failed: $Description" }
    $checks.Add($Description)
}
function Trace-Desktop([string]$Phase) {
    $position = New-Object TrafficNative+Point
    $read = [TrafficNative]::GetCursorPos([ref]$position)
    $desktopTrace.Add([ordered]@{phase=$Phase;cursor_read=$read;cursor_x=$position.X;cursor_y=$position.Y;
        desktop=[TrafficNative]::Desktop($main);foreground=[TrafficNative]::Describe([TrafficNative]::GetForegroundWindow());windows=@([TrafficNative]::Windows($ProcessId))})
}
function Move-Pointer([int]$X,[int]$Y,[string]$Phase) {
    $moved = [TrafficNative]::SetCursorPos($X,$Y)
    $position = New-Object TrafficNative+Point
    $read = [TrafficNative]::GetCursorPos([ref]$position)
    $desktopTrace.Add([ordered]@{phase=$Phase;set_cursor_succeeded=$moved;cursor_read=$read;requested_x=$X;requested_y=$Y;cursor_x=$position.X;cursor_y=$position.Y})
    if (-not $moved -or -not $read -or $position.X -ne $X -or $position.Y -ne $Y) { throw "Could not move the real input pointer for $Phase" }
}
function Wait-Condition([scriptblock]$Condition, [string]$Description, [int]$TimeoutMs = 20000) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (-not (& $Condition)) {
        if ($timer.ElapsedMilliseconds -ge $TimeoutMs) { throw "Timed out: $Description" }
        if ((Get-Process -Id $ProcessId -ErrorAction SilentlyContinue) -eq $null) { throw 'TrafficMonitor exited during UI acceptance' }
        Start-Sleep -Milliseconds 100
    }
}
function Find-Window([string]$Title) {
    return ,@([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Visible -and $_.Title -eq $Title } | Select-Object -First 1)
}
function Ui-Element([long]$Handle) { return [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Handle) }
function Ui-Text([long]$Handle) {
    $element = Ui-Element $Handle
    $nodes = $element.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    $names = New-Object 'System.Collections.Generic.List[string]'
    $names.Add($element.Current.Name)
    foreach ($node in $nodes) { if ($node.Current.Name) { $names.Add($node.Current.Name) } }
    return ($names -join "`n")
}
function Dump-Ui([long]$Handle, [string]$Name) {
    $element = Ui-Element $Handle
    $nodes = $element.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    @($nodes | ForEach-Object { [ordered]@{name=$_.Current.Name;automation_id=$_.Current.AutomationId;class=$_.Current.ClassName;control_type=$_.Current.ControlType.ProgrammaticName;enabled=$_.Current.IsEnabled;offscreen=$_.Current.IsOffscreen} }) |
        ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $OutputDir $Name) -Encoding UTF8
}
function Screenshot([string]$Name, $Bounds = $null) {
    if ($null -eq $Bounds) { $boundsValue = [Windows.Forms.SystemInformation]::VirtualScreen }
    else { $boundsValue = New-Object Drawing.Rectangle($Bounds.Left,$Bounds.Top,($Bounds.Right-$Bounds.Left),($Bounds.Bottom-$Bounds.Top)) }
    if ($boundsValue.Width -le 0 -or $boundsValue.Height -le 0) { throw 'Cannot capture an empty window' }
    $bitmap = New-Object Drawing.Bitmap($boundsValue.Width,$boundsValue.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($boundsValue.Left,$boundsValue.Top,0,0,$boundsValue.Size)
        $bitmap.Save((Join-Path $OutputDir $Name),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
}
function Press-Button([IntPtr]$Parent, [int]$Id) {
    $button = [TrafficNative]::GetDlgItem($Parent,$Id)
    if ($button -eq [IntPtr]::Zero -or -not [TrafficNative]::IsWindowEnabled($button)) { throw "Required button $Id is absent or disabled" }
    if (-not [TrafficNative]::PostMessage($button,0xF5,[UIntPtr]::Zero,[IntPtr]::Zero)) { throw "Could not click button $Id" }
}
function Open-Options([IntPtr]$Manager) {
    Press-Button $Manager 1139
    Wait-Condition { (Find-Window 'Wireless Battery - TrafficMonitor').Count -eq 1 } 'plugin settings opened by TrafficMonitor'
    return [IntPtr](Find-Window 'Wireless Battery - TrafficMonitor')[0].Handle
}
function Expose-Taskbar {
    # TrafficMonitor V1.86 has a documented-in-source fallback when SetParent to
    # Explorer fails: it raises its own panel when the shell taskbar is activated.
    # Exercise that normal user path, without changing its parent, z-order or paint.
    $hit = [TrafficNative]::WindowAt(($taskbar.Left+4),($taskbar.Top+4))
    if ($hit.ToInt64() -ne $taskbar.Handle) {
        $script:shellActivationNeeded = $true
        $shell = [TrafficNative]::FindWindow('Shell_TrayWnd',$null)
        Require ($shell -ne [IntPtr]::Zero) 'Windows shell taskbar is available for normal activation'
        [TrafficNative]::Click(($taskbar.Left+4),($taskbar.Top+4))
        [TrafficNative]::SetForegroundWindow($shell) | Out-Null
    }
    Wait-Condition {
        $panels = Find-Window 'TrafficMonitorTaskbarWindow'
        if ($panels.Count -ne 1) { return $false }
        $script:taskbar = $panels[0]
        $script:taskbarHitWindow = [TrafficNative]::WindowAt(($script:taskbar.Left+4),($script:taskbar.Top+4)).ToInt64()
        return $script:taskbarHitWindow -eq $script:taskbar.Handle
    } 'TrafficMonitor taskbar panel is actually exposed to mouse input' 30000
    $checks.Add('screen hit-testing reaches the real TrafficMonitor panel, not an occluding shell window')
}
function Open-Manager([IntPtr]$Main) {
    [TrafficNative]::PostCommand($Main,32886)
    Wait-Condition { (Find-Window 'Plug-in Manage').Count -eq 1 } 'TrafficMonitor plugin manager'
    $managerWindow = [IntPtr](Find-Window 'Plug-in Manage')[0].Handle
    $script:hostUiText = Ui-Text $managerWindow.ToInt64()
    Require ($script:hostUiText -match 'Wireless Battery' -and $script:hostUiText -match 'Load succeed') 'TrafficMonitor plugin manager independently reports successful plugin load'
    Dump-Ui $managerWindow.ToInt64() 'plugin-manager-uia.json'
    Screenshot 'trafficmonitor-plugin-manager.png'
    Trace-Desktop 'plugin manager opened'
    $list = Ui-Element ([TrafficNative]::GetDlgItem($managerWindow,1017).ToInt64())
    $row = $list.FindFirst([Windows.Automation.TreeScope]::Descendants,
        (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty,$DllName)))
    if ($null -eq $row) { throw 'Installed plugin row not found in the real host manager' }
    $rect = $row.Current.BoundingRectangle
    Require ($rect.Width -gt 0 -and $rect.Height -gt 0) 'plugin row is visible and selectable'
    [TrafficNative]::SetForegroundWindow($managerWindow) | Out-Null
    $x = [int]($rect.Left + [Math]::Min(20,$rect.Width/2))
    $y = [int]($rect.Top+$rect.Height/2)
    Move-Pointer $x $y 'select plugin manager row'
    [TrafficNative]::Click($x,$y)
    Wait-Condition { [TrafficNative]::IsWindowEnabled([TrafficNative]::GetDlgItem($managerWindow,1139)) } 'plugin options become available after selecting the plugin'
    return $managerWindow
}
function Hover-Taskbar {
    # The fallback can raise the panel under a stationary pointer. Leave and enter
    # it so the host's ordinary WM_MOUSEMOVE tooltip relay receives a real event.
    Expose-Taskbar
    Move-Pointer 20 20 'leave taskbar before preview hover'
    Start-Sleep -Milliseconds 300
    Move-Pointer ($taskbar.Left+4) ($taskbar.Top+4) 'enter taskbar for preview tooltip'
    Trace-Desktop 'preview hover begins'
    Wait-Condition {
        $tips = @([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Visible -and $_.Class -eq 'tooltips_class32' })
        foreach ($tip in $tips) {
            $script:tooltipText = Ui-Text $tip.Handle
            if ($script:tooltipText -match 'DEMO' -and $script:tooltipText -match '72%') { return $true }
        }
        return $false
    } 'host tooltip contains actual plugin readings' 15000
}
function Hover-RealTaskbar {
    Expose-Taskbar
    Move-Pointer 20 20 'leave taskbar before real-mode hover'
    Start-Sleep -Milliseconds 300
    Move-Pointer ($taskbar.Left+4) ($taskbar.Top+4) 'enter taskbar for real-mode tooltip'
    Trace-Desktop 'real-mode hover begins'
    Wait-Condition {
        $tips = @([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Visible -and $_.Class -eq 'tooltips_class32' })
        foreach ($tip in $tips) {
            $script:realTooltipText = Ui-Text $tip.Handle
            if ($script:realTooltipText -match 'Wireless device batteries' -and $script:realTooltipText -notmatch 'DEMO|Waiting for the first device scan|Device scan unavailable') { return $true }
        }
        return $false
    } 'host displays completed real enumeration after preview is disabled' 60000
}
try {
    Wait-Condition {
        @([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Class -eq 'TrafficMonitor_r7XZaS4p' }).Count -eq 1
    } 'official TrafficMonitor main window'
    $main = [IntPtr](@([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Class -eq 'TrafficMonitor_r7XZaS4p' })[0].Handle)
    Require ([TrafficNative]::Responsive($main)) 'official host remains independently responsive'
    Wait-Condition { (Find-Window 'TrafficMonitorTaskbarWindow').Count -eq 1 } 'TrafficMonitor-owned taskbar panel'
    $taskbar = (Find-Window 'TrafficMonitorTaskbarWindow')[0]
    Require ($taskbar.Right -gt $taskbar.Left -and $taskbar.Bottom -gt $taskbar.Top) 'host taskbar panel has visible nonzero bounds'
    Require ([TrafficNative]::Responsive([IntPtr]$taskbar.Handle)) 'host taskbar panel responds while the plugin polls'
    Require (@([TrafficNative]::Windows($ProcessId) | Where-Object { $_.Class -like 'WirelessBatteryRust*' }).Count -eq 0) 'no standalone battery overlay window exists inside the host'
    Expose-Taskbar
    Start-Sleep -Milliseconds 1200
    Trace-Desktop 'before opening plugin manager'
    Screenshot 'host-before-manager.png'
    # Exercise the host-owned dialogs first, so a later tooltip failure retains
    # independent evidence of the plugin load and its real settings interface.
    $manager = Open-Manager $main
    $options = Open-Options $manager
    Require ([TrafficNative]::Responsive($options)) 'native plugin settings are responsive inside TrafficMonitor'
    Require ([TrafficNative]::ReadText([TrafficNative]::GetDlgItem($options,1002)) -eq '60') 'poll interval was loaded into the native settings control'
    Require ([TrafficNative]::CheckState([TrafficNative]::GetDlgItem($options,1003)) -eq 1) 'preview mode is visibly enabled in the native settings control'
    Wait-Condition {
        $script:optionsText = Ui-Text $options.ToInt64()
        return $script:optionsText -match '72%' -and $script:optionsText -match '12%'
    } 'native readings list displays the current battery readings'
    Dump-Ui $options.ToInt64() 'plugin-settings-uia.json'
    Screenshot 'trafficmonitor-plugin-settings.png'
    Trace-Desktop 'plugin settings opened'
    Press-Button $options 1001
    Wait-Condition { [TrafficNative]::ReadText([TrafficNative]::GetDlgItem($options,1006)) -match 'Refresh requested' } 'native settings handled the refresh button'
    Require ([TrafficNative]::Responsive($options)) 'refresh button does not block the settings dialog'

    $edit = Ui-Element ([TrafficNative]::GetDlgItem($options,1002).ToInt64())
    $valuePattern = $edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    $valuePattern.SetValue('45')
    Press-Button $options 2
    Wait-Condition { -not [TrafficNative]::IsWindow($options) } 'Cancel closes plugin settings'
    $stored = Get-Content -Raw -LiteralPath $ConfigPath | ConvertFrom-Json
    Require ($stored.poll_interval_secs -eq 60) 'Cancel preserves the persisted poll interval'

    $options = Open-Options $manager
    $edit = Ui-Element ([TrafficNative]::GetDlgItem($options,1002).ToInt64())
    $valuePattern = $edit.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    $valuePattern.SetValue('45')
    Press-Button $options 1
    Wait-Condition { -not [TrafficNative]::IsWindow($options) } 'OK closes plugin settings'
    Wait-Condition { (Get-Content -Raw -LiteralPath $ConfigPath | ConvertFrom-Json).poll_interval_secs -eq 45 } 'native settings persist the changed interval'
    $checks.Add('native settings OK saves the user change')
    $options = Open-Options $manager
    Require ([TrafficNative]::ReadText([TrafficNative]::GetDlgItem($options,1002)) -eq '45') 'saved settings survive reopening the host-owned options dialog'
    Press-Button $options 2
    Wait-Condition { -not [TrafficNative]::IsWindow($options) } 'reopened settings dialog closes before tooltip inspection'
    Press-Button $manager 2
    Wait-Condition { -not [TrafficNative]::IsWindow($manager) } 'host plugin manager closes before tooltip inspection'
    Trace-Desktop 'after closing plugin manager'
    Hover-Taskbar
    Require ($tooltipText -match '12%' -and $tooltipText -match '38%' -and $tooltipText -match '72%') 'real host tooltip obtains all preview battery values from loaded DLL'
    Screenshot 'trafficmonitor-with-batteries.png'
    $taskbar = (Find-Window 'TrafficMonitorTaskbarWindow')[0]
    Screenshot 'taskbar-batteries.png' $taskbar

    $manager = Open-Manager $main
    $options = Open-Options $manager
    Press-Button $options 1003
    Wait-Condition { [TrafficNative]::CheckState([TrafficNative]::GetDlgItem($options,1003)) -eq 0 } 'native settings handled the preview checkbox click'
    Require ([TrafficNative]::CheckState([TrafficNative]::GetDlgItem($options,1003)) -eq 0) 'preview mode can be disabled through the native settings control'
    Press-Button $options 1
    Wait-Condition { -not [TrafficNative]::IsWindow($options) } 'final settings dialog closes'
    Wait-Condition { -not (Get-Content -Raw -LiteralPath $ConfigPath | ConvertFrom-Json).preview } 'leaving preview mode is persisted'
    Press-Button $manager 2
    Wait-Condition { -not [TrafficNative]::IsWindow($manager) } 'host plugin manager closes'
    Hover-RealTaskbar
    Require ($realTooltipText -notmatch 'DEMO|Example wireless|Example game controller') 'actual host stops presenting demo devices when preview is disabled'
    Screenshot 'trafficmonitor-real-mode.png'
    Require ([TrafficNative]::Responsive($main)) 'TrafficMonitor remains responsive after settings and refresh actions'
    $lastWindows = @([TrafficNative]::Windows($ProcessId))
    Require (@($lastWindows | Where-Object { $_.Class -like 'WirelessBatteryRust*' }).Count -eq 0) 'settings actions do not create a competing taskbar overlay'
} catch {
    $failure = $_.Exception.ToString()
    try { Screenshot 'host-ui-failure.png' } catch { Write-Warning $_ }
    try { Trace-Desktop 'UI acceptance failure' } catch { Write-Warning $_ }
    try { $lastWindows = @([TrafficNative]::Windows($ProcessId)) } catch { Write-Warning $_ }
} finally {
    [ordered]@{schema=1;source_sha=$env:GITHUB_SHA;run_id=$env:GITHUB_RUN_ID;process_id=$ProcessId;checks=@($checks);failure=$failure;
        physical_hardware_tested=$false;taskbar=$taskbar;taskbar_hit_window=$taskbarHitWindow;shell_activation_needed=$shellActivationNeeded;
        tooltip=$tooltipText;real_tooltip=$realTooltipText;plugin_manager_text=$hostUiText;options_text=$optionsText;windows=$lastWindows;desktop_trace=$desktopTrace.ToArray()} |
        ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $OutputDir 'host-ui.json') -Encoding UTF8
}
if ($failure) { throw $failure }
Write-Host "Real TrafficMonitor UI acceptance passed: $($checks.Count) checks."
