#Requires -Version 7.0
# A private v1 peer for measuring the actual release process on the interactive desktop.
# -VerifySlintOsd -BinaryDirectory <extracted v2 folder> tests a real hotkey
# notification without activating any hook. Keep the same window in front.
[CmdletBinding()]
param(
    [switch]$DemoOsd,
    [switch]$VerifySlintOsd,
    [string]$BinaryDirectory = (Join-Path $PSScriptRoot 'build')
)

$ErrorActionPreference = 'Stop'
$BinaryDirectory = (Resolve-Path -LiteralPath $BinaryDirectory).ProviderPath
$exe = Join-Path $BinaryDirectory 'MechrevoTray.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build the release binary first.' }
if ($VerifySlintOsd -and !(Test-Path -LiteralPath (Join-Path $BinaryDirectory 'MechrevoControl.exe') -PathType Leaf)) {
    throw 'Provide a v2 directory containing both the tray and the Slint executable.'
}
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Use a non-elevated PowerShell session.'
}

if (-not ('MechrevoTrayMeasurement' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MechrevoTrayMeasurement {
    [DllImport("user32.dll", SetLastError=true)]
    static extern uint GetGuiResources(IntPtr process, uint type);
    public static uint GuiCount(IntPtr process, uint type) {
        uint value = GetGuiResources(process, type);
        int error = Marshal.GetLastWin32Error();
        if (value == 0 && error != 0) throw new System.ComponentModel.Win32Exception(error);
        return value;
    }
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool K32QueryWorkingSet(IntPtr process, [Out] UIntPtr[] pages, uint bytes);
    public static long PrivateBytesResident(IntPtr process) {
        var pages = new UIntPtr[65536];
        if (!K32QueryWorkingSet(process, pages, (uint)(pages.Length * IntPtr.Size)))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        long count = 0;
        int length = checked((int)pages[0].ToUInt64());
        for (int i=1; i<=length; i++)
            if ((pages[i].ToUInt64() & 0x100) == 0) count++;
        return count * Environment.SystemPageSize;
    }

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern uint GetWindowLongW(IntPtr hwnd, int index);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool AreDpiAwarenessContextsEqual(IntPtr first, IntPtr second);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [StructLayout(LayoutKind.Sequential)] struct Point { public int x,y; }
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int left,top,right,bottom; }

    public static IntPtr VisibleOsd(uint pid, string title) {
        IntPtr w = IntPtr.Zero;
        while ((w = FindWindowEx(IntPtr.Zero, w, "STATIC", title)) != IntPtr.Zero) {
            uint owner;
            GetWindowThreadProcessId(w, out owner);
            if (owner == pid && IsWindowVisible(w)) return w;
        }
        return IntPtr.Zero;
    }

    public static uint VerifyOverlay(IntPtr w, IntPtr foreground) {
        // WS_EX_LAYERED | TRANSPARENT | TOPMOST | TOOLWINDOW | NOACTIVATE
        const uint required = 0x80000 | 0x20 | 8 | 0x80 | 0x08000000;
        if ((GetWindowLongW(w, -20) & required) != required)
            throw new Exception("Missing overlay style flags.");
        if (MonitorFromWindow(w, 0) != MonitorFromWindow(foreground, 1))
            throw new Exception("OSD is not on the active monitor.");
        // Query in physical pixels regardless of the caller's DPI context.
        IntPtr perMonitor = new IntPtr(-4);
        if (!AreDpiAwarenessContextsEqual(GetWindowDpiAwarenessContext(w), perMonitor))
            throw new Exception("OSD is not per-monitor DPI aware v2.");
        IntPtr previous = SetThreadDpiAwarenessContext(perMonitor);
        if (previous == IntPtr.Zero) throw new Exception("Per-monitor DPI v2 is unavailable.");
        try {
            uint dpi = GetDpiForWindow(w);
            uint scale = Math.Max(96u, Math.Min(384u, dpi));
            Rect rect;
            if (dpi == 0 || !GetWindowRect(w, out rect) ||
                rect.right - rect.left != (288 * scale + 48) / 96 ||
                rect.bottom - rect.top != (76 * scale + 48) / 96)
                throw new Exception("Unexpected physical OSD dimensions for the window DPI.");
            var hit = WindowFromPoint(new Point { x=(rect.left+rect.right)/2, y=(rect.top+rect.bottom)/2 });
            if (hit == w || hit == IntPtr.Zero) throw new Exception("OSD did not pass the hit test through.");
            return dpi;
        } finally { SetThreadDpiAwarenessContext(previous); }
    }
}
'@
}

$name = 'MechrevoTray.Test.' + [guid]::NewGuid().ToString('N')
$key = $name.ToLowerInvariant()
$exitName = "Local\MechrevoControl.Tray.Exit.$key"
$mutexName = "Local\MechrevoControl.Tray.Mutex.$key"
$instance = [guid]::NewGuid().ToString()
$utf8 = [Text.UTF8Encoding]::new($false, $true)
function New-MeasurementPipe {
    [IO.Pipes.NamedPipeServerStream]::new($name, 'InOut', 5, 'Byte',
        [IO.Pipes.PipeOptions]::Asynchronous -bor [IO.Pipes.PipeOptions]::CurrentUserOnly)
}
function Send-MeasurementLine($pipe, $message) {
    $bytes = $utf8.GetBytes((ConvertTo-Json -InputObject $message -Compress -Depth 6) + [char]10)
    $pipe.Write($bytes, 0, $bytes.Length)
    $pipe.Flush()
}
function Get-TraySample($process, $phase) {
    $process.Refresh()
    if ($process.HasExited) { throw "Unexpected exit code $($process.ExitCode)" }
    $modules = @($process.Modules.ModuleName | Where-Object { $_ -match '^(d3d|dxgi|d2d|direct2d|wbem|wmi|pdh|clr|coreclr|mscoree|webview2)' })
    [pscustomobject]@{
        Phase = $phase
        PrivateWorkingSetBytes = [MechrevoTrayMeasurement]::PrivateBytesResident($process.Handle)
        Handles = $process.HandleCount
        Threads = $process.Threads.Count
        GDI = [MechrevoTrayMeasurement]::GuiCount($process.Handle, 0)
        USER = [MechrevoTrayMeasurement]::GuiCount($process.Handle, 1)
        UnexpectedModules = $modules -join ', '
    }
}

# Measure another frame after the tray exits. The renderer is already gone by
# the time the layered window becomes visible. Total peak working set sampled
# here includes shared pages and must not be added to the idle private sample.
function Measure-SlintFrame([string]$Executable, [int]$Dpi) {
    $width = 3 * $Dpi
    $height = [int][Math]::Floor((76 * $Dpi + 48) / 96)
    $size = $width * $height * 4
    $start = [Diagnostics.ProcessStartInfo]::new($Executable)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.Arguments = "--render-osd $Dpi 3 2 键盘背光 高亮"
    $frame = [byte[]]::new($size + 1)
    $stream = [IO.MemoryStream]::new($frame)
    $stream.SetLength(0)
    $peak = $child = $null
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $child = [Diagnostics.Process]::Start($start)
        $copy = $child.StandardOutput.BaseStream.CopyToAsync($stream)
        while (!$child.WaitForExit(5)) {
            if ($clock.ElapsedMilliseconds -gt 3000) { throw 'Frame probe timed out.' }
            try {
                $child.Refresh()
                $bytes = $child.PeakWorkingSet64
                if ($bytes -gt 0 -and $bytes -gt $peak) { $peak = $bytes }
            } catch { if (!$child.HasExited) { throw } }
        }
        if (!$copy.Wait(1000) -or $child.ExitCode -ne 0 -or $stream.Length -ne $size) {
            throw 'Invalid Slint frame length or exit status.'
        }
        $clock.Stop()
        $alpha = $frame[4 * ([int]($height / 2) * $width + 8 * $Dpi / 96) + 3]
        if ($frame[3] -ne 0 -or $frame[$size - 1] -ne 0 -or $alpha -in 0,255) {
            throw 'Expected transparent corners and a translucent panel.'
        }
        [pscustomobject]@{Phase='Standalone Slint renderer'; Dpi=$Dpi; FrameMs=$clock.ElapsedMilliseconds
            SampledPeakWorkingSetBytes=$peak; PanelAlpha=$alpha}
    } finally {
        if ($child) {
            if (!$child.HasExited) { $child.Kill() }
            $child.Dispose()
        }
        $stream.Dispose()
    }
}

function Test-SlintOsd($process, $pipe) {
    $foreground = [MechrevoTrayMeasurement]::GetForegroundWindow()
    if ($foreground -eq [IntPtr]::Zero) { throw 'A stable foreground window is required.' }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    Send-MeasurementLine $pipe @{v=1;event='hotkey';instanceId=$instance;revision=1;data=@{
        id="${instance}:1";timestamp=[DateTime]::UtcNow.ToString('o');action='keyboardBacklight';code=34;state='high'
    }}
    $window = [IntPtr]::Zero
    do {
        if ([MechrevoTrayMeasurement]::GetForegroundWindow() -ne $foreground) { throw 'Foreground window changed.' }
        if ($window -eq [IntPtr]::Zero) {
            if ([MechrevoTrayMeasurement]::VisibleOsd($process.Id, 'MechrevoControl.FallbackOSD') -ne [IntPtr]::Zero) {
                throw 'The tray fell back to GDI.'
            }
            $window = [MechrevoTrayMeasurement]::VisibleOsd($process.Id, 'MechrevoControl.SlintOSD')
            if ($window -ne [IntPtr]::Zero) {
                $shown = $timer.ElapsedMilliseconds
                $dpi = [MechrevoTrayMeasurement]::VerifyOverlay($window, $foreground)
                Get-TraySample $process 'Slint OSD visible'
            } elseif ($timer.ElapsedMilliseconds -gt 2500) { throw 'Slint OSD never appeared.' }
        } elseif (![MechrevoTrayMeasurement]::IsWindow($window)) {
            $lifetime = $timer.ElapsedMilliseconds - $shown
            if ($lifetime -lt 1500 -or $lifetime -gt 2400) { throw "Expected 1800 ms including fade, got $lifetime ms." }
            break
        }
        if ($timer.ElapsedMilliseconds -gt 5000) { throw 'OSD was not destroyed.' }
        Start-Sleep -Milliseconds 10
    } while ($true)
    $filter = "ParentProcessId=$($process.Id) AND Name='MechrevoControl.exe'"
    if (Get-CimInstance Win32_Process -Filter $filter) { throw 'OSD renderer was retained.' }
    [pscustomobject]@{Phase='Slint OSD destroyed'; Dpi=$dpi; EventToVisibleMs=$shown; WindowLifetimeMs=$lifetime}
}

$arguments = @("--pipe=$name", '--no-writes', "--ui-exe=$name.missing.exe")
if ($DemoOsd) { $arguments += '--demo-osd' }
$process = $exitSignal = $null
$pipes = [Collections.Generic.List[IO.Pipes.NamedPipeServerStream]]::new()
try {
    $pipes.Add((New-MeasurementPipe))
    if ($VerifySlintOsd) {
        # Use default OSD settings (enabled, 1800 ms) without touching the user's preferences.
        $start = [Diagnostics.ProcessStartInfo]::new($exe)
        $start.UseShellExecute = $false
        $start.WindowStyle = 'Hidden'
        $start.Arguments = $arguments -join ' '
        [void]$start.Environment.Remove('APPDATA')
        $process = [Diagnostics.Process]::Start($start)
    } else {
        $process = Start-Process -FilePath $exe -WindowStyle Hidden -ArgumentList $arguments -PassThru
    }
    $responses = [ordered]@{
        getSnapshot = @{instanceId=$instance;revision=900;deviceGeneration=1;timestamp=[DateTime]::UtcNow.ToString('o')
                        mode='balanced';packageW=0.0;policy='manual';dailySmooth=$false;smartOnBattery=$false}
        getCapabilities = @{mode=@{readable=$true;writable=$false}}
        subscribeHotkey = @{subscribed=$true}
    }
    foreach ($method in $responses.Keys) {
        $pipe = $pipes[-1]
        # Capabilities follow the snapshot on the same connection.
        if ($method -ne 'getCapabilities' -and -not $pipe.WaitForConnectionAsync().Wait(5000)) { throw "Missing $method" }
        $reader = [IO.StreamReader]::new($pipe, $utf8, $false, 4096, $true)
        try {
            $line = $reader.ReadLineAsync()
            if (-not $line.Wait(3000)) { throw "Request timeout for $method" }
            $request = ConvertFrom-Json -InputObject $line.Result
        } finally { $reader.Dispose() }
        $expectedId = if ($method -eq 'getCapabilities') { '2' } else { '1' }
        if ($request.method -cne $method -or $request.v -ne 1 -or $request.requestId -cne $expectedId) {
            throw "Unexpected $($request.method) with ID $($request.requestId)"
        }
        if ($method -ne 'getSnapshot') { $pipes.Add((New-MeasurementPipe)) }
        Send-MeasurementLine $pipe @{v=1;requestId=$request.requestId;result=$responses[$method]}
    }
    $exitSignal = [Threading.EventWaitHandle]::OpenExisting($exitName)
    [Threading.Mutex]::OpenExisting($mutexName).Dispose()
    $extra = $pipes[-1].WaitForConnectionAsync()
    Start-Sleep -Milliseconds 300
    Get-TraySample $process 'Startup'
    $second = Start-Process -FilePath $exe -WindowStyle Hidden -ArgumentList @("--pipe=$key", '--no-writes') -PassThru
    try {
        if (-not $second.WaitForExit(3000) -or $second.ExitCode -ne 4) { throw 'Single instance check failed.' }
    } finally { $second.Dispose() }
    Start-Sleep -Milliseconds 5500
    $idle = Get-TraySample $process 'Idle'
    $idle
    if ($VerifySlintOsd) { Test-SlintOsd $process $pipe }
    Send-MeasurementLine $pipe @{v=1;event='hotkeyHeartbeat';instanceId=$instance;revision=[int]$VerifySlintOsd.IsPresent;data=@{available=$true}}
    Start-Sleep -Milliseconds 2400
    $after = Get-TraySample $process 'After heartbeat'
    $after
    if ($VerifySlintOsd -and ($after.GDI -gt $idle.GDI -or $after.USER -gt $idle.USER)) {
        throw 'GDI/USER object counts did not return to baseline.'
    }
    if ($extra.IsCompleted) { throw 'Unexpected idle connection.' }
} finally {
    try {
        if ($process) {
            if (-not $process.HasExited) {
                if (-not $exitSignal) {
                    $exitSignal = [Threading.EventWaitHandle]::OpenExisting($exitName)
                }
                [void]$exitSignal.Set()
                if (-not $process.WaitForExit(4000)) { throw 'Graceful shutdown timed out.' }
            }
            if ($process.ExitCode -ne 0) { throw "Tray exit code $($process.ExitCode)" }
        }
    } finally {
        foreach ($p in $pipes) { $p.Dispose() }
        if ($exitSignal) { $exitSignal.Dispose() }
        if ($process) { $process.Dispose() }
    }
}

if ($VerifySlintOsd) {
    foreach ($scale in 96,144,192) {
        Measure-SlintFrame (Join-Path $BinaryDirectory 'MechrevoControl.exe') $scale
    }
}
