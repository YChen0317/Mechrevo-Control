#Requires -Version 7.0
# A private v1 peer for measuring the actual release process on the interactive desktop.
[CmdletBinding()]
param([switch]$DemoOsd)

$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'build\MechrevoTray.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Build the release binary first.' }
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
        GDI = [MechrevoTrayMeasurement]::GuiCount($process.Handle, 0)
        USER = [MechrevoTrayMeasurement]::GuiCount($process.Handle, 1)
        UnexpectedModules = $modules -join ', '
    }
}

$arguments = @("--pipe=$name", '--no-writes', "--ui-exe=$name.missing.exe")
if ($DemoOsd) { $arguments += '--demo-osd' }
$process = $exitSignal = $null
$pipes = [Collections.Generic.List[IO.Pipes.NamedPipeServerStream]]::new()
try {
    $pipes.Add((New-MeasurementPipe))
    $process = Start-Process -FilePath $exe -WindowStyle Hidden -ArgumentList $arguments -PassThru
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
    Get-TraySample $process 'Idle'
    Send-MeasurementLine $pipe @{v=1;event='hotkeyHeartbeat';instanceId=$instance;revision=0;data=@{available=$true}}
    Start-Sleep -Milliseconds 2400
    Get-TraySample $process 'After heartbeat'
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
