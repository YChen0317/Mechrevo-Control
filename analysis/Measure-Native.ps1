#Requires -Version 5.1
# Each row is a process observation, not a target or an estimate. No working-set
# trimming, injection, device calls, settings writes or process termination.
[CmdletBinding()]
param(
    [ValidateRange(1,3600)][int]$Samples = 5,
    [ValidateRange(500,60000)][int]$IntervalMs = 2000,
    [ValidateSet('Sample','Idle','Open','Closed')][string]$Phase = 'Sample',
    [switch]$OpenWindow
)
$ErrorActionPreference = 'Stop'
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId

function Get-ControlProcesses {
    $filter = "SessionId=$session AND (Name='MechrevoTray.exe' OR Name='MechrevoControl.exe')"
    # The short-lived Slint renderer shares the window's executable. Check
    # only argv[1] and never include the command line in exported samples.
    Get-CimInstance -ClassName Win32_Process -Filter $filter -Property Name,ProcessId,ExecutablePath,CommandLine |
        Select-Object Name,ProcessId,ExecutablePath,@{Name='Renderer';Expression={
            $_.Name -eq 'MechrevoControl.exe' -and $_.CommandLine -cmatch '^\s*(?:"[^"]+"|\S+)\s+--render-osd(?:\s|$)'
        }}
}

function Start-MeasuredWindow {
    if (![Environment]::Is64BitProcess) { throw 'Use a 64-bit PowerShell console.' }
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Open the installed window from a non-elevated interactive console.'
    }
    $apps = @(Get-ControlProcesses | Where-Object { !$_.Renderer })
    $tray = @($apps | Where-Object Name -eq 'MechrevoTray.exe')
    if ($tray.Count -ne 1 -or $apps.Count -ne 1) {
        throw 'Start one installed tray and close every control window first.'
    }
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\MechrevoControl'
    $entry = Get-ItemProperty -LiteralPath $key -Name DisplayVersion,InstallLocation
    $dir = [IO.Path]::GetFullPath($entry.InstallLocation)
    if ($entry.DisplayVersion -cne '2.1.0' -or $dir.StartsWith('\\') -or
        $tray[0].ExecutablePath -ne (Join-Path $dir 'MechrevoTray.exe')) {
        throw 'The running tray must match the local v2.1.0 installation.'
    }
    $hostReady = [Threading.EventWaitHandle]::OpenExisting('Local\MechrevoControl.Tray.HostReady.mechrevo.control.v1')
    try {
        if (!$hostReady.WaitOne(0)) { throw 'The production tray is not ready.' }
    } finally { $hostReady.Dispose() }
    $token = "$PID-$([Diagnostics.Stopwatch]::GetTimestamp())"
    $created = $false
    $opened = [Threading.EventWaitHandle]::new($false,[Threading.EventResetMode]::ManualReset,
        "Local\MechrevoControl.Frontend.Opened.$token",[ref]$created)
    $window = $null
    try {
        if (!$created) { throw 'The launch event is already in use.' }
        $info = [Diagnostics.ProcessStartInfo]::new()
        $info.UseShellExecute = $false
        $info.FileName = Join-Path $dir 'MechrevoControl.exe'
        $info.WorkingDirectory = $dir
        $info.Arguments = "--window-only --open-token=$token"
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $window = [Diagnostics.Process]::Start($info)
        if (!$opened.WaitOne(10000)) { throw 'No Opened event. The launch was not retried.' }
        $clock.Stop()
        $window.Refresh()
        if ($window.HasExited -or $window.MainWindowHandle -eq [IntPtr]::Zero) {
            throw 'Activation was forwarded or the new process has no visible window.'
        }
        [pscustomobject]@{ Number=$window.Id; Milliseconds=[Math]::Round($clock.Elapsed.TotalMilliseconds,2) }
    } finally {
        $opened.Dispose()
        if ($window) { $window.Dispose() }
    }
}

$launch = $null
if ($OpenWindow) {
    if ($Phase -notin 'Sample','Open') { throw '-OpenWindow requires an Open observation.' }
    $phase = 'Open'
    $launch = Start-MeasuredWindow
}
for ($i = 1; $i -le $Samples; $i++) {
    $at = [DateTime]::UtcNow.ToString('o')
    $service = Get-CimInstance -ClassName Win32_Service -Filter "Name='MechrevoControl'" -Property ProcessId
    $apps = @(Get-ControlProcesses)
    $roles = [ordered]@{
        Service = @($service | Where-Object { $_ -and $_.ProcessId -gt 0 })
        Tray = @($apps | Where-Object Name -eq 'MechrevoTray.exe')
        Window = @($apps | Where-Object { $_.Name -eq 'MechrevoControl.exe' -and !$_.Renderer })
        OsdRenderer = @($apps | Where-Object { $_.Renderer })
    }
    $filters = @(foreach ($role in $roles.Keys) {
        foreach ($app in $roles[$role]) { 'IDProcess=' + [int]$app.ProcessId }
    })
    $counters = @{}
    if ($filters.Count) {
        $stats = Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Filter ($filters -join ' OR ') -Property IDProcess,WorkingSetPrivate,HandleCount,ThreadCount
        foreach ($stat in $stats) { $counters[[int]$stat.IDProcess] = $stat }
    }
    foreach ($role in $roles.Keys) {
        $numbers = @($roles[$role] | ForEach-Object { [int]$_.ProcessId })
        if (!$numbers.Count) { $numbers = @(0) }
        foreach ($number in $numbers) {
            $stat = $counters[$number]
            $recorded = $stat -and $null -ne $stat.WorkingSetPrivate
            $measured = $launch -and $number -eq $launch.Number -and $i -eq 1 -and $role -eq 'Window'
            # Windows PowerShell 5.1 serializes an empty subexpression as
            # {}. Explicit nulls keep missing counters distinct from zero.
            $sample = [pscustomobject][ordered]@{
                TimestampUtc = $at
                Phase = $Phase
                Sample = $i
                Component = $role
                Status = $(if (!$number) { 'Absent' } elseif (!$recorded) { 'NoCounter' } else { 'Running' })
                ProcessId = $null
                PrivateWorkingSetBytes = $null
                PrivateWorkingSetMiB = $null
                Handles = $null
                Threads = $null
                LaunchToOpenedMs = $null
            }
            if ($number) { $sample.ProcessId = $number }
            if ($recorded) {
                $sample.PrivateWorkingSetBytes = [long]$stat.WorkingSetPrivate
                $sample.PrivateWorkingSetMiB = [Math]::Round(($sample.PrivateWorkingSetBytes / 1MB),3)
            }
            if ($stat) {
                $sample.Handles = $stat.HandleCount
                $sample.Threads = $stat.ThreadCount
            }
            if ($measured) { $sample.LaunchToOpenedMs = $launch.Milliseconds }
            $sample
        }
    }
    if ($i -lt $Samples) { Start-Sleep -Milliseconds $IntervalMs }
}
