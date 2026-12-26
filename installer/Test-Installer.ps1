param([string]$PackageRoot)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2
$repo = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'InstallerCore.ps1')
$passed = 0
function Check([bool]$Condition, [string]$Name) {
    if (!$Condition) { throw "FAIL: $Name" }
    $script:passed++
    Write-Output "[PASS] $Name"
}
function Expect-Failure([scriptblock]$Action, $Pattern, $Name) {
    $message = ''
    try { & $Action } catch { $message = $_.Exception.Message }
    Check ($message -match $Pattern) "$Name [$message]"
}

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$sandbox = Join-Path $tempRoot ('MechrevoControl-test-' + [Guid]::NewGuid().ToString('N'))
$sourceDir = Join-Path $sandbox '解压 & payload'
$target = Join-Path $sandbox '安装 & app'
$profileDir = Join-Path $sandbox 'profile'
$settings = Join-Path $profileDir 'settings.json'
$menuLink = Join-Path $profileDir 'menu.lnk'
$deskLink = Join-Path $profileDir 'desktop.lnk'
$trayExit = 'Local\MechrevoControl.Tray.Exit.mechrevo.control.v1'
$windowExit = 'Local\MechrevoControl.Frontend.Exit.Live_Mechrevo_Control_v1'
function Assert-TestTarget($Path) {
    if ($Path -ne $sandbox -and ![IO.Path]::GetFullPath($Path).StartsWith("$sandbox\", [StringComparison]::OrdinalIgnoreCase)) {
        throw "Test escaped sandbox: $Path"
    }
}
function Set-TestPayload($Version) {
    foreach ($name in $PayloadFiles + @('Setup.ps1','Setup.cmd')) {
        [IO.File]::WriteAllText((Join-Path $sourceDir $name), "$Version/$name")
    }
    $manifest = Join-Path $sourceDir 'PayloadManifest.psd1'
    $entries = foreach ($name in $PayloadFiles) { "    '$name' = '$((Get-FileHash -LiteralPath (Join-Path $sourceDir $name)).Hash)'" }
    [IO.File]::WriteAllLines($manifest,(@('@{')+$entries+@('}')),[Text.UTF8Encoding]::new($true))
    $mock.ManifestHash=(Get-FileHash -LiteralPath $manifest).Hash
}
function Assert-NoDebris {
    Check (@(Get-ChildItem -LiteralPath $sandbox,$mock.Store -Force | Where-Object Name -match '^(stage-|uninstall-runner-|tx\.json$)|\.(publish|rollback)-').Count -eq 0) 'No staging, runner, journal or rollback paths remain'
}
function Set-TestShortcut($Path,$Dir,$Enabled) {
    Assert-TestTarget $Path
    $link = @{}
    $exists = [IO.File]::Exists($Path)
    if ($exists) { $link = ConvertFrom-Json ([IO.File]::ReadAllText($Path)) }
    $destination = if ($exists) { $link.TargetPath }
    if (!(Test-LinkUpdate $Path $destination $Dir $exists $Enabled $false)) { return }
    if ($Enabled) {
        Set-ShortcutFields $link $Dir
        [IO.File]::WriteAllText($Path,(ConvertTo-Json $link))
    } elseif ($link -and [IO.File]::Exists($Path) -and (Test-OwnedShortcut $link.TargetPath $Dir)) {
        [IO.File]::Delete($Path)
    }
}
function New-TestProcess($Id,[bool]$Exited,[int]$Code) {
    $p=[pscustomobject]@{ Id=$Id; HasExited=$Exited; ExitCode=$Code; Disposed=$false }
    $p | Add-Member ScriptMethod Dispose { $this.Disposed=$true }
    return $p
}
function Invoke-TestDesktopFailure($Result) {
    $task=[pscustomobject]@{ State=3; LastTaskResult=$Result }
    $task | Add-Member ScriptMethod RunEx {}
    $folder=[pscustomobject]@{}
    $folder | Add-Member ScriptMethod DeleteTask { throw 'Injected DeleteTask' }
    Invoke-DesktopTask $task $folder 'fixture-task' 1
}
function Test-TrayLink($Link,$Dir) {
    return ($Link.TargetPath -ceq "$Dir\MechrevoTray.exe" -and $Link.Arguments -ceq '--open' -and
        $Link.IconLocation -ceq "$Dir\MechrevoControl.exe,0" -and $Link.WorkingDirectory -ceq $Dir)
}
function Invoke-Fault($Step) {
    if ($state.Fault -eq $Step) {
        $state.Fault = ''
        throw "Injected $Step"
    }
}

# Construct every adapter here. There is no fallback to a Windows adapter.
$state = @{ Mode='Auto'; Policy='original'; Version='2.1.0'; Smooth=$false; Requests=@(); BadFile=''; Dependent=$false; Admin=$false; Cmd=$null; Arp=$null; Running=$false; Fault=''; Starts=0; Creates=0
    Apps=@(); Trace=@(); ClosedPaths=@(); CommonFields=@{}; Resumed=@(); ResumeArgs=@(); RestartOnArp=$false
    Stops=0; Deletes=0; Closes=0; Launches=0; Elevations=0; Run=$null; UserWrites=0; Common=$false }
$mock = @{
    IsAdmin = { $state.Admin }
    Transaction = { param($action) & $action }
    Store=(Join-Path $sandbox 'store')
    BackupPresent={ param($path) Assert-TestTarget $path; [IO.File]::Exists($path) }
    LoadNative={ param($dir) Assert-TestTarget $dir }
    PinStore={ param($path) Assert-TestTarget $path; [IO.File]::Open("$path\installer.lock",'OpenOrCreate','ReadWrite','None') }
    OpenFile={ param($path,$readable,$mode) Assert-TestTarget $path; [IO.File]::Open($path,$mode,'ReadWrite','None') }
    CheckBoundary={ param($dir) Assert-TestTarget $dir }
    RunUninstaller={ param($tx) if (![IO.File]::Exists("$($tx.runnerDir)\Uninstall.ps1")) { throw 'Missing protected runner' }; Complete-Uninstall $tx $mock }
    CheckPermissions = { param($dir) Assert-TestTarget $dir; if ($dir -eq $state.BadFile) { throw 'untrusted ACL' } }
    ServiceState={ [pscustomobject]@{ State=$(if ($state.Running) {'Running'} else {'Stopped'}); StartMode=$state.Mode; Recovery='original' } }
    ServiceStatus={ if ($state.Running) { 'Running' } else { 'Stopped' } }
    WaitAbsent={ if ($state.Cmd) { throw 'still registered' } }
    CheckDependents={ if ($state.Dependent) { throw 'active dependent' } }
    ClearRecovery={ $state.Policy='cleared' }
    RestoreService={ param($old,$restartOld) if ($old.State -eq 'Running' -and !$state.Running -and !$restartOld) { throw 'Unrequested restart' }; $state.Policy=$old.Recovery; if (!$state.Running -and $old.State -eq 'Running') { $state.Starts++ }; $state.Running=$old.State -eq 'Running'; $state.Mode=$old.StartMode }
    RestoreArp={ param($old) if ($old -and $state.Policy -ne 'original') { throw 'ARP restored before SCM' }; $state.Arp=$old }
    Request={
        param($disable)
        if ($state.Admin) { throw 'elevated IPC' }
        $state.Trace+="IPC:$disable"
        $state.Requests+=@($disable)
        if (!$state.Cmd -or !$state.Running) { throw 'offline IPC' }
        if ($disable) { $state.Smooth=$false }
        @{ dailySmooth=$state.Smooth; serviceVersion=$state.Version }
    }
    ProtectFile = { param($path) Assert-TestTarget $path; Invoke-Fault 'permissions' }
    ReadService = { $state.Cmd }
    ReadArp = { $state.Arp }
    WriteArp = {
        param($values)
        $state.Arp = $values
        if ($state.RestartOnArp) {
            if (!(Test-Path "$target\MechrevoTray.exe") -or !$state.Running) { throw 'Premature restart' }
            $state.Apps=@(@{Path="$target\MechrevoTray.exe";Events=@($trayExit)},@{Path="$target\MechrevoControl.exe";Events=@($windowExit)})
            $state.Trace+='reentered'
        }
        Invoke-Fault 'arp'
    }
    SessionApps = { $state.Apps }
    SignalExit = {
        param($eventName)
        $state.Trace+=$eventName
        $state.Apps=@($state.Apps | Where-Object { $_.Events -cnotcontains $eventName })
    }
    VerifyClosed = {
        param($exe)
        Assert-TestTarget $exe
        if (@($state.Apps | Where-Object { $_.Path -eq $exe }).Count) { throw "still running: $exe" }
    }
    CloseFrontend = { param($exe) Assert-TestTarget $exe; $state.ClosedPaths+=$exe; $state.Trace+='close'; $state.Closes++ }
    ExitSession = {
        param($dir,$includePortable,$requireExit)
        if ($state.Admin) { throw 'Elevated user session handoff' }
        Stop-SessionFrontends $dir $includePortable $mock.SessionApps $mock.SignalExit 50 -RequireExit:$requireExit
    }
    Publish = { param($stage,$dir) Assert-TestTarget $dir; Invoke-Fault 'publish'; [IO.Directory]::Move($stage,$dir) }
    StopService = { $state.Stops++; $state.Running=$false }
    RollbackStop = { param($dir) Assert-TestTarget $dir; $state.Stops++; $state.Running=$false }
    CreateDirectory = { param($dir) Assert-TestTarget $dir; [void][IO.Directory]::CreateDirectory($dir) }
    DiscardBackup = {
        param($dir)
        Assert-TestTarget $dir
        if ($state.Fault -eq 'cleanup') { [IO.File]::Delete("$dir\MechrevoCheck.exe"); Invoke-Fault 'cleanup' }
        Remove-Item -LiteralPath $dir -Recurse -Force
    }
    StartService = { Invoke-Fault 'start'; $state.Running=$true; $state.Starts++ }
    CreateService = { param($cmd,$type) $state.Cmd=$cmd; $state.Type=$type; $state.Creates++ }
    ConfigureService = { param($desc,$reset,$actions) $state.Description=$desc; $state.Reset=$reset; $state.Actions=$actions; Invoke-Fault 'configure' }
    DeleteService = { Invoke-Fault 'delete'; $state.Cmd=$null; $state.Deletes++ }
    CommonLinks = {
        param($dir,$menu,$desktop)
        $state.Common=$menu -or $desktop
        if ($state.Common) { Set-ShortcutFields $state.CommonFields $dir }
    }
    MigrateCommon = {
        param($dir)
        if (Test-LinkUpdate 'common.lnk' $state.CommonFields['TargetPath'] $dir $state.Common $true $true) {
            Invoke-Fault 'public'
            Set-ShortcutFields $state.CommonFields $dir
        }
    }
    UserLinks = {
        param($dir,$menu,$desktop)
        if ($state.Admin) { throw 'Elevated profile write' }
        $state.UserWrites++
        Set-TestShortcut $menuLink $dir $menu
        Set-TestShortcut $deskLink $dir $desktop
    }
    Startup = {
        param($cmd,$dir)
        if ($state.Admin) { throw 'Elevated Run write' }
        if (Test-StartupUpdate $state.Run $dir $cmd) { $state.Run=$cmd }
    }
    RemoveSettings = { [IO.File]::Delete($settings) }
    Launch = {
        param($exe,$arg)
        Assert-TestTarget $exe
        if ($state.Admin -or ![IO.File]::Exists($exe)) { throw 'Bad launch' }
        $state.Trace+="$exe $arg"
        $state.Launches++
        $state.Apps=@(@{ Id=12; Path=$exe; Events=@($trayExit); CreationDate=[datetime]::UtcNow; CommandLine=('"{0}" {1}' -f $exe,$arg) })
        New-TestProcess 12 $false 0
    }
    TrayReady = { $true }
    ResumeApp = {
        param($exe,$dir,$limitedTask,$arguments)
        Assert-TestTarget $exe
        if ($state.Admin -ne $limitedTask) { throw 'Wrong restart token' }
        $state.Resumed+=$exe
        $state.ResumeArgs+=@($arguments)
    }
    Elevate = {
        param($entry,$dir)
        $state.Elevations++
        Invoke-Fault 'UAC'
        $state.Admin=$true
        try {
            if ([IO.Path]::GetFileName($entry) -eq 'Setup.ps1') { Install-Machine ([IO.Path]::GetDirectoryName($entry)) $dir $mock }
            else { Uninstall-Machine $dir $mock }
        }
        finally { $state.Admin=$false }
    }
    DesktopCleanup = {
        param($entry,$dir,$remove)
        Invoke-Fault 'desktop'
        if (![IO.File]::Exists($entry) -or !$state.Admin) { throw 'Bad desktop cleanup handoff' }
        $state.Admin=$false
        try {
            & $mock.ExitSession $dir $false $true
            Confirm-UninstallPower $mock
            Uninstall-User $dir $mock -RemoveUserData:$remove
        }
        finally { $state.Admin=$true }
    }
}

try {
    [void][IO.Directory]::CreateDirectory((Join-Path $sourceDir 'backend-tools'))
    [void][IO.Directory]::CreateDirectory($profileDir)
    [void][IO.Directory]::CreateDirectory($mock.Store)
    Check ($InstallerVersion -ceq '2.1.0' -and $PayloadFiles.Count -eq 15 -and
        ($PayloadFiles | Sort-Object -Unique).Count -eq 15) '2.1.0 retains exactly fifteen distinct manifest entries'
    Set-TestPayload '2.1.0'
    [IO.File]::AppendAllText("$sourceDir\MechrevoTray.exe",'tampered')
    $state.Apps=@(@{Path="$target\MechrevoTray.exe";Events=@($trayExit)})
    Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'SHA-256.*MechrevoTray\.exe' 'Reject a changed tray during unprivileged preflight'
    Check ($state.Apps.Count -eq 1 -and !$state.Trace.Count -and !$state.Elevations) 'Damaged package leaves old instances running and does not request elevation'
    $state.Apps=@()
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'SHA-256.*MechrevoTray\.exe' 'Reject a changed tray in the protected stage before stopping anything'
    Set-TestPayload 'old'
    [IO.File]::AppendAllText("$sourceDir\backend-tools\MechrevoCheck.exe",'changed')
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'SHA-256' 'Reject changed payload inside protected stage'
    [IO.File]::AppendAllText("$sourceDir\PayloadManifest.psd1",' ')
    Expect-Failure { Install-Machine $sourceDir $target $mock } '清单 SHA-256' 'A replaced manifest cannot authorize a changed payload'
    Check (!$state.Closes -and !$state.Creates -and !(Test-Path $target)) 'Digest failures precede machine changes'
    Set-TestPayload 'old'
    [IO.File]::Delete((Join-Path $sourceDir 'backend-tools\Probe.cmd'))
    Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'Probe\.cmd' 'Incomplete package rejected before UAC'
    Check (!$state.Elevations -and !$state.Closes -and ![IO.Directory]::Exists($target)) 'Missing payload has no side effects'
    Set-TestPayload 'old'
    $state.Fault='UAC'
    Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'Injected UAC' 'Elevation failure propagates'
    Check (!$state.UserWrites -and !$state.Launches) 'Cancelled elevation leaves profile alone'
    Invoke-SetupStages $sourceDir $target $mock
    foreach ($file in $PayloadFiles) {
        Check ([IO.File]::ReadAllText((Join-Path $target $file)) -eq "old/$file") "Installed $file"
    }
    Check ([IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq 'old/backend-tools\MechrevoCheck.exe') 'Root service binary is an exact copy'
    Check ($state.Cmd -ceq ('"{0}\MechrevoCheck.exe" service' -f $target) -and $state.Type -eq 'Automatic') 'Quoted legacy SCM command and automatic startup'
    Check ($state.Running -and $state.Creates -eq 1 -and $state.Description -and $state.Reset -eq 86400 -and $state.Actions -match '^restart/') 'Fresh service configured with restart recovery and running'
    $arp = $state.Arp
    Check ($arp.DisplayName -ceq '机械革命控制台' -and $arp.DisplayVersion -ceq '2.1.0' -and $arp.Publisher -ceq 'Mechrevo-Control') 'ARP identity'
    Check ($arp.InstallLocation -eq $target -and $arp.DisplayIcon -eq "$target\MechrevoControl.exe") 'ARP paths'
    Check ($arp.NoModify -is [int] -and $arp.NoModify -eq 1 -and $arp.NoRepair -eq 1 -and $arp.EstimatedSize -is [int] -and $arp.EstimatedSize -gt 0) 'ARP DWORD flags and size in KiB'
    Check ($arp.UninstallString.EndsWith(('-File "{0}\Uninstall.ps1" -InstallDir "{0}"' -f $target)) -and $arp.QuietUninstallString -ceq ($arp.UninstallString + ' -Unattended')) 'Interactive and quiet ARP commands quote paths'
    Check ([IO.File]::Exists($menuLink) -and [IO.File]::Exists($deskLink) -and $state.Launches -eq 1) 'Normal-user shortcuts and launch follow machine success'
    Check ($state.Run -ceq ('"{0}\MechrevoTray.exe"' -f $target)) 'Login starts only the quoted tray without arguments'
    Check (($state.Trace[-2..-1] -join '|') -ceq "IPC:False|$target\MechrevoTray.exe --open") 'Ordinary user checks IPC before opening the tray'
    Check (($state.ClosedPaths -join '|') -ceq "$target\MechrevoTray.exe|$target\MechrevoControl.exe") 'Machine fallback uses both exact installation paths'
    $state.Apps=@()
    Install-User $target $mock -NoDesktopShortcut -NoLaunch
    Check ([IO.File]::Exists($menuLink) -and ![IO.File]::Exists($deskLink) -and $state.Launches -eq 1) 'Desktop shortcut can be disabled independently'
    Install-User $target $mock -NoShortcuts -NoLaunch -NoStartup
    Check (![IO.File]::Exists($menuLink) -and !$state.Run -and $state.Launches -eq 1) 'NoShortcuts, NoStartup and NoLaunch honored'

    & {
        $external='"{0}\MechrevoTray.exe"' -f $sourceDir
        $state.Run=$external
        $externalLink=ConvertTo-Json @{TargetPath="$sourceDir\MechrevoControl.exe";Arguments='--demo'}
        foreach ($path in $menuLink,$deskLink) { [IO.File]::WriteAllText($path,$externalLink) }
        $notice=@(Install-User $target $mock -NoLaunch 3>&1)
        Check ($notice.Count -eq 3 -and ($notice -join '') -match '快捷方式.*HKCU Run') 'Enable warns about both foreign links and a foreign Run command'
        Uninstall-User $target $mock
        Check ($state.Run -ceq $external -and [IO.File]::ReadAllText($menuLink) -ceq $externalLink -and
            [IO.File]::ReadAllText($deskLink) -ceq $externalLink) 'Enable and uninstall preserve external entries byte for byte'
        foreach ($path in $menuLink,$deskLink) { [IO.File]::Delete($path) }
        $state.Run=$null
        $state.Common=$true
        $state.CommonFields.TargetPath="$target\MechrevoControl.exe"
        $state.Fault='public'
        $notice=@(Install-User $target $mock -NoLaunch -NoShortcuts -NoStartup 3>&1)
        Check (($notice -join '') -match '公用快捷方式迁移失败.*管理员' -and $state.CommonFields.TargetPath -eq "$target\MechrevoControl.exe") 'Explain public link permission failures and leave originals in place'
        Install-User $target $mock -NoLaunch -NoShortcuts -NoStartup
        Check (Test-TrayLink $state.CommonFields $target) 'Ordinary upgrade migrates a writable legacy public link'
        $state.Common=$false
        $trayPath="$target\MechrevoTray.exe"
        $wpfPath="$target\MechrevoControl.exe"
        $state.Apps=@(@{Path=$trayPath;Events=@($trayExit);CommandLine=('"{0}" --open' -f $trayPath)},
            @{Path=$wpfPath;Events=@($windowExit);CommandLine=('"{0}"' -f $wpfPath)})
        $state.Fault='UAC'
        Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'Injected UAC' 'Keep UAC cancellation error after restoring old applications'
        Check (($state.Resumed -join '|') -ceq "$trayPath|$wpfPath") 'UAC cancellation restores only the two previously running entries'
        Check (($state.ResumeArgs -join '|') -ceq '|--minimized') 'Ordinary entries resume silently without replaying --open'
        $state.Resumed=@()
        $state.ResumeArgs=@()
        $state.Apps=@(@{Path=$trayPath;Events=@('tray-private');CommandLine=('"{0}" --no-writes --pipe="Test.01_A-b"' -f $trayPath)},
            @{Path=$wpfPath;Events=@('window-demo');CommandLine=('"{0}" --demo --minimized' -f $wpfPath)})
        $state.Fault='UAC'
        Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'Injected UAC' 'UAC cancellation with read-only tray and demo WPF'
        Check (($state.ResumeArgs -join '|') -ceq '--no-writes --pipe=Test.01_A-b|--demo --minimized') 'Preserve demo, read-only and private pipe settings on resume'
        $state.Resumed=@()
        & {
            $renderer=[pscustomobject]@{Path=$wpfPath;Renderer=$true;Events=@();CommandLine=('"{0}" --render-osd 96 3 2 "键盘背光" "高亮"' -f $wpfPath)}
            $window=[pscustomobject]@{Path=$wpfPath;Renderer=$false;Events=@($windowExit);CommandLine=('"{0}" --window-only --pipe=Test.42' -f $wpfPath)}
            $state.Apps=@($renderer,$window)
            $entries=@(Get-RunningEntries $target $mock)
            Check ($entries.Count -eq 1 -and $entries[0].Arguments -ceq '--window-only --pipe=Test.42') 'An OSD frame does not mask the running window or its private endpoint'
            Resume-InstalledEntries $entries $target $mock
            Check (!$state.Resumed.Count) 'A live window still prevents duplicate recovery'
            $state.Apps=@($renderer)
            Check (@(Get-RunningEntries $target $mock).Count -eq 0) 'A renderer alone never creates a restart entry'
            Resume-InstalledEntries $entries $target $mock
            Check ($state.Resumed.Count -eq 1 -and $state.Resumed[0] -ceq $wpfPath -and $state.ResumeArgs[-1] -ceq '--window-only --pipe=Test.42') 'A later OSD frame does not suppress window recovery'
            Expect-Failure { Stop-SessionFrontends $target $false $mock.SessionApps { throw 'Unexpected renderer event' } 5 -RequireExit } '安装目录中的应用仍在运行' 'An in-use renderer still blocks file removal without claiming an exit event'
            $state.Resumed=@()
            $state.ResumeArgs=@()
        }
        $state.Apps=@(@{Path=$wpfPath;Events=@($windowExit);CommandLine=('"{0}" --demo' -f $wpfPath)})
        $state.Fault='permissions'
        Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'Injected permissions' 'Machine failure before publication preserves its error'
        Check (($state.Resumed -join '|') -ceq $wpfPath) 'Machine failure before directory changes resumes only the former WPF entry'
        Check ($state.ResumeArgs[-1] -ceq '--demo --minimized') 'A demo instance never resumes in production mode'
        $state.Resumed=@()
        $state.Apps=@(@{Path=$wpfPath;Events=@($windowExit);CommandLine=('"{0}" --allow-elevated --pipe "Private.2"' -f $wpfPath)})
        $state.Admin=$true
        $state.Trace=@()
        $adminOps=$mock.Clone()
        $adminOps.StopService={ throw 'stop denied' }
        try {
            Expect-Failure { Invoke-SetupStages $sourceDir $target $adminOps } 'stop denied' 'Direct upgrade stops before directory changes on SCM failure'
        } finally { $state.Admin=$false }
        Check (($state.Trace -join '|') -ceq "$windowExit|close|close" -and ($state.Resumed -join '|') -ceq $wpfPath) 'Direct administrator signals first and restores the former entry with the desktop token'
        Check ($state.ResumeArgs[-1] -ceq '--allow-elevated --pipe=Private.2 --minimized') 'A limited desktop restart preserves the private diagnostic mode'
        $state.Resumed=@()
        foreach ($line in @($null,'  ','MechrevoControl.exe --unknown','MechrevoControl.exe --pipe=..\bad',
            'MechrevoControl.exe --pipe --demo','MechrevoControl.exe --pipe=A --pipe=B','MechrevoControl.exe "--demo',
            'MechrevoControl.exe --no-writes','Other.exe --demo')) {
            $state.Apps=@(@{Path=$wpfPath;Events=@($windowExit);CommandLine=$line})
            $entries=@(Get-RunningEntries $target $mock)
            $state.Apps=@()
            $notice=@(Resume-InstalledEntries $entries $target $mock 3>&1)
            Check (!$state.Resumed.Count -and ($notice -join '') -match '跳过自动恢复') "Skip unknown or ambiguous command line and warn [$line]"
        }
        & {
            # Check the real adapter with both process launchers replaced locally.
            $captured=@{}
            function Start-Process($FilePath,$WorkingDirectory,$ArgumentList) {
                $captured.Path=$FilePath
                $captured.Args=$ArgumentList
            }
            function Invoke-DesktopCommand($Arguments) {
                $body=[Text.Encoding]::Unicode.GetString([Convert]::FromBase64String($Arguments.Split(' ')[1]))
                & ([scriptblock]::Create($body))
            }
            $resume=(New-WindowsOperations).ResumeApp
            foreach ($limited in $false,$true) {
                $captured.Clear()
                & $resume $trayPath $target $limited '--no-writes --pipe=Test.01_A-b'
                Check ($captured.Path -ceq $trayPath -and $captured.Args -ceq '--no-writes --pipe=Test.01_A-b') "Preserve safe arguments through Start-Process (desktop task = $limited)"
            }
        }
    }

    $validCommand = $state.Cmd
    $before = $state.Closes
    $state.Cmd = $validCommand + ' --other'
    Expect-Failure { Install-Machine $sourceDir $target $mock } '服务路径不匹配' 'Reject extra ImagePath arguments on upgrade'
    $state.Cmd = '"C:\unexpected\MechrevoCheck.exe" service'
    Expect-Failure { Uninstall-Machine $target $mock } '服务路径不匹配' 'Reject foreign service on uninstall'
    Check ($state.Closes -eq $before -and $state.Stops -eq 0) 'Foreign service rejected before process or service changes'
    $state.Cmd=$validCommand
    $state.Arp.InstallLocation=$sandbox
    Expect-Failure { Install-Machine $sourceDir $target $mock } '卸载项指向其他' 'ARP location mismatch rejected'
    $state.Arp.InstallLocation=$target
    [IO.File]::WriteAllText("$target\personal.txt",'keep')
    Expect-Failure { Uninstall-Machine $target $mock } 'personal\.txt' 'Reject deletion of unrelated files'
    [IO.File]::Delete("$target\personal.txt")
    # Model the 2.0.0 native install with the same fifteen-file layout.
    $state.Arp.DisplayVersion='2.0.0'
    Set-TestPayload 'new'
    foreach ($fault in 'publish','start','arp') {
        $state.Fault=$fault
        $starts=$state.Starts
        Expect-Failure { Install-Machine $sourceDir $target $mock } "Injected $fault" "Upgrade rolls back after $fault failure"
        Check ([IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq 'old/backend-tools\MechrevoCheck.exe' -and [IO.File]::ReadAllText("$target\MechrevoControl.exe") -eq 'old/MechrevoControl.exe') 'Both previous binaries restored'
        $expectedStarts = if ($fault -in @('arp','cleanup')) { $starts+2 } else { $starts+1 }
        Check ($state.Running -and $state.Starts -eq $expectedStarts -and $state.Cmd -ceq $validCommand -and [object]::ReferenceEquals($state.Arp,$arp) -and
            $state.Arp.DisplayVersion -ceq '2.0.0') 'Previous 2.0.0 service restarted and registration restored'
        Assert-NoDebris
    }
    $state.Admin=$true
    $writes=$state.UserWrites
    $adminNotice = @(Invoke-SetupStages $sourceDir $target $mock 3>&1)
    Check (($adminNotice -join '') -match '个人快捷方式.*HKCU Run.*普通双击 Setup.cmd') 'Administrator upgrades explain how to migrate per-user legacy entries'
    Check ($state.Common -and $state.UserWrites -eq $writes -and !$state.Run -and $state.Launches -eq 1) 'Administrator shortcut launch only creates common links'
    Check (Test-TrayLink $state.CommonFields $target) 'Public links use --open, the original M icon and the installation directory'
    Expect-Failure { Install-User $target $mock } '普通用户权限' 'No elevated frontend or HKCU setup'
    $state.Admin=$false
    Check ($state.Running -and $state.Creates -eq 1 -and $state.Arp.DisplayVersion -ceq $InstallerVersion -and
        [IO.File]::ReadAllText("$target\MechrevoControl.exe") -eq 'new/MechrevoControl.exe') '2.0.0 upgrade reuses service and publishes new frontend'
    Assert-NoDebris

    foreach ($removeData in @($false,$true)) {
        if ($removeData) { Install-Machine $sourceDir $target $mock }
        Install-User $target $mock -NoLaunch
        [IO.File]::WriteAllText($settings,'preferences')
        $state.Admin=$removeData
        $state.Smooth=$true
        $state.Trace=@()
        $state.Apps=@(@{Path="$target\MechrevoTray.exe";Events=@($trayExit)},@{Path="$target\MechrevoControl.exe";Events=@($windowExit)})
        Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock -RemoveUserData:$removeData
        $state.Admin=$false
        $earlyClose=if ($removeData) { 'close|close|' } else { '' }
        Check (!$state.Smooth -and !$state.Apps.Count -and ($state.Trace -join '|') -ceq "$trayExit|$windowExit|$($earlyClose)IPC:False|IPC:True|IPC:False|close|close") "Both exits and daily smooth readback precede removal (ARP = $removeData)"
        Check (!$state.Cmd -and !$state.Running -and !$state.Arp -and !$state.Common -and ![IO.Directory]::Exists($target)) 'Uninstall removes service, ARP, common links and installation'
        Check (!$state.Run -and ![IO.File]::Exists($menuLink) -and ![IO.File]::Exists($deskLink)) 'Uninstall removes both user links and Run'
        Check ([IO.File]::Exists($settings) -eq !$removeData) "Settings removal option = $removeData"
    }
    foreach ($fault in 'permissions','publish','configure','start','arp') {
        $state.Fault=$fault
        Expect-Failure { Install-Machine $sourceDir $target $mock } "Injected $fault" "Fresh install fails cleanly at $fault"
        Check (!$state.Cmd -and !$state.Arp -and !$state.Running -and ![IO.Directory]::Exists($target)) 'No new registration or files survive failed install'
        Assert-NoDebris
    }
    $backupFile=Join-Path $mock.Store 'daily-smooth-backup.json'
    $backupJson='{"scheme":"381b4222-f694-41f0-9685-ff5bb260df2e","setting":"PERFEPP","ac":30,"dc":50}'
    $journal=Join-Path $mock.Store 'tx.json'
    & {
        $probe=$mock.Clone()
        $probe.WriteArp={
            param($values)
            [IO.File]::WriteAllText($backupFile,$backupJson)
            & $mock.WriteArp $values
        }
        $deletes=$state.Deletes
        $state.Trace=@()
        $state.RestartOnArp=$true
        $state.Fault='arp'
        try {
            Expect-Failure { Install-Machine $sourceDir $target $probe } 'Injected arp.*事务保留.*DailySmooth 恢复未确认' 'Fresh ARP failure with an active power backup blocks service rollback'
        } finally { $state.RestartOnArp=$false }
        $tx=ConvertFrom-Json ([IO.File]::ReadAllText($journal))
        Check (!$state.Apps.Count -and ($state.Trace -join '|') -ceq "close|close|reentered|$trayExit|$windowExit|close|close") 'Both reopened apps exit before the rollback backup guard'
        Check ($state.Deletes -eq $deletes -and $state.Cmd -ceq $validCommand -and $tx.phase -eq 'restoringFiles' -and
            (Test-Path "$target\MechrevoCheck.exe") -and (Test-Path $tx.stageDir)) 'Retain service, files and a replayable install journal'
        Expect-Failure { Recover-Transaction $mock } 'DailySmooth 恢复未确认' 'Fresh rollback replay still refuses to delete with a backup'
        [IO.File]::Delete($backupFile)
        Recover-Transaction $mock
        Check (!$state.Cmd -and !$state.Arp -and $state.Deletes -eq ($deletes+1) -and !(Test-Path $target)) 'Explicit rollback replay succeeds after simulated power restoration'
        Assert-NoDebris
    }

    Check ((Get-FileHash -LiteralPath "$repo\dist\MechrevoControl-1.0.0.zip").Hash -eq
        '55d7f2f7f8d52e596ace46b9a837139afa9ee9879fa10f062376ffa24339996e') 'Unmodified archived 1.0.0 package'

    # Reconstruct the installed tree from the archived 1.0.0 release. Its
    # binaries and scripts are only data, never loaded or executed.
    & {
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $oldRoot = Join-Path $sandbox 'v1.0.0'
        [IO.Compression.ZipFile]::ExtractToDirectory("$repo\dist\MechrevoControl-1.0.0.zip",$oldRoot)
        $oldManifest = Import-PowerShellDataFile -LiteralPath "$oldRoot\PayloadManifest.psd1"
        [void][IO.Directory]::CreateDirectory("$target\backend-tools")
        foreach ($file in $oldManifest.Keys) {
            Assert-TestTarget (Join-Path $target $file)
            [IO.File]::Copy("$oldRoot\$file","$target\$file")
        }
        [IO.File]::Copy("$target\backend-tools\MechrevoCheck.exe","$target\MechrevoCheck.exe")
        $oldManifest['MechrevoCheck.exe']=$oldManifest['backend-tools\MechrevoCheck.exe']
        $oldRun='"{0}\MechrevoControl.exe" --minimized' -f $target
        $oldLink=ConvertTo-Json @{TargetPath="$target\MechrevoControl.exe"; Arguments=''; IconLocation=''; WorkingDirectory=$target}
        foreach ($path in $menuLink,$deskLink) { [IO.File]::WriteAllText($path,$oldLink) }
        $state.Run=$oldRun
        $state.Arp=Get-ArpValues $target 512
        $state.Arp.DisplayVersion='1.0.0'
        $state.Cmd=$validCommand
        $state.Running=$true
        $state.Policy='original'
        $creates=$state.Creates
        $writes=$state.UserWrites
        Check (!(Test-Path "$target\MechrevoTray.exe") -and (Assert-Installation $target $mock).Files.Count -eq $oldManifest.Count) 'Accept the archived 1.0.0 installation without a tray'
        $upgrade=$sourceDir
        $priorHash=$mock.ManifestHash
        if ($PackageRoot) {
            $upgrade=$PackageRoot
            $mock.ManifestHash=(Get-FileHash -LiteralPath "$upgrade\PayloadManifest.psd1").Hash
        }
        $state.Trace=@()
        $state.RestartOnArp=$true
        $state.Fault='arp'
        Expect-Failure { Invoke-SetupStages $upgrade $target $mock } 'Injected arp' '1.0.0 to 2.1.0 rollback after new service startup and ARP write'
        $state.RestartOnArp=$false
        Check (!$state.Apps.Count -and ($state.Trace -join '|') -ceq "close|close|reentered|$trayExit|$windowExit|close|close") 'Rollback closes both apps reopened after publication before removing the new tree'
        $restored=Assert-Installation $target $mock
        Check ($restored.Files.Count -eq $oldManifest.Count -and ![IO.File]::Exists("$target\MechrevoTray.exe") -and
            !@($restored.Files | Where-Object { $_.hash -cne $oldManifest[$_.name] }).Count) 'Rollback restores every 1.0.0 byte and removes the 2.1.0 tray'
        Check ($state.Running -and $state.Cmd -ceq $validCommand -and $state.Policy -ceq 'original' -and
            $state.Creates -eq $creates -and $state.Arp.DisplayVersion -ceq '1.0.0' -and $state.Arp.EstimatedSize -eq 512) 'Rollback restores the original running service, policy and 1.0.0 ARP'
        Check ($state.UserWrites -eq $writes -and $state.Run -ceq $oldRun -and [IO.File]::ReadAllText($menuLink) -ceq $oldLink -and
            [IO.File]::ReadAllText($deskLink) -ceq $oldLink) 'Rollback leaves legacy Run and both shortcuts intact'
        Assert-NoDebris

        $state.Trace=@()
        $state.Apps=@(@{Path="$target\MechrevoControl.exe";Events=@($windowExit);CommandLine=$oldRun})
        Invoke-SetupStages $upgrade $target $mock
        $mock.ManifestHash=$priorHash
        Check ($state.Running -and $state.Cmd -ceq $validCommand -and $state.Creates -eq $creates -and
            $state.Arp.DisplayVersion -ceq '2.1.0' -and $state.Arp.DisplayIcon -ceq "$target\MechrevoControl.exe") 'Upgrade reuses the 1.0.0 service and publishes the 2.1.0 ARP identity'
        $installed=@(Get-ChildItem -LiteralPath $target -File -Recurse)
        $kb=[Math]::Ceiling(($installed | Measure-Object Length -Sum).Sum / 1KB)
        Check ($installed.Count -eq ($oldManifest.Count+1) -and $state.Arp.EstimatedSize -eq $kb -and
            (Get-FileHash "$target\MechrevoTray.exe").Hash -ceq (Get-FileHash "$upgrade\MechrevoTray.exe").Hash) 'Published tray hash and ARP size include the complete upgraded installation'
        Check ($state.Run -ceq ('"{0}\MechrevoTray.exe"' -f $target) -and
            ($state.Trace -join '|') -ceq "$windowExit|close|close|IPC:False|$target\MechrevoTray.exe --open") '1.0.0 handoff, 2.1.0 probe, silent Run and interactive --open'
        foreach ($path in $menuLink,$deskLink) {
            Check (Test-TrayLink (ConvertFrom-Json ([IO.File]::ReadAllText($path))) $target) "Migrate 1.0.0 link to tray with --open and M icon: $path"
        }
        Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
        Check (!$state.Run -and !$state.Cmd -and !$state.Arp -and !(Test-Path $target) -and
            !(Test-Path $menuLink) -and !(Test-Path $deskLink)) 'Uninstall removes upgraded tree, shortcuts, startup, ARP and service'
        Assert-NoDebris
    }

    # The archived 1.1.0 tree includes both hosts. Verify each recorded byte
    # before use. No executable, script or DLL from the archive is loaded.
    & {
        $zip = "$repo\dist\MechrevoControl-1.1.0.zip"
        Check ((Get-FileHash -LiteralPath $zip).Hash -eq '5ead39caf2d990c3bca6637a948fd3ab587ac10cd0a0c56f3eacefc5164bc0bc') 'Unmodified archived 1.1.0 package'
        $legacy = Join-Path $sandbox 'v1.1.0'
        [IO.Compression.ZipFile]::ExtractToDirectory($zip,$legacy)
        $manifest = Import-PowerShellDataFile -LiteralPath "$legacy\PayloadManifest.psd1"
        Check ($manifest.Count -eq 15 -and $manifest.ContainsKey('MechrevoTray.exe')) 'Archived 1.1.0 has the full 15-file payload'
        [void][IO.Directory]::CreateDirectory("$target\backend-tools")
        foreach ($name in $PayloadFiles) {
            Assert-TestTarget "$target\$name"
            Check ((Get-FileHash -LiteralPath "$legacy\$name").Hash -ceq $manifest[$name]) "Archived 1.1.0 digest for $name"
            [IO.File]::Copy("$legacy\$name","$target\$name")
        }
        [IO.File]::Copy("$target\backend-tools\MechrevoCheck.exe","$target\MechrevoCheck.exe")
        $manifest['MechrevoCheck.exe']=$manifest['backend-tools\MechrevoCheck.exe']
        $trayExe="$target\MechrevoTray.exe"
        $windowExe="$target\MechrevoControl.exe"
        $oldRun='"{0}"' -f $trayExe
        $oldLink=ConvertTo-Json @{TargetPath=$trayExe; Arguments='--open'; IconLocation="$windowExe,0"; WorkingDirectory=$target}
        foreach ($link in $menuLink,$deskLink) { [IO.File]::WriteAllText($link,$oldLink) }
        $oldSettings='{"osdEnabled":false,"osdDurationMs":2500,"futureFlag":0}'
        [IO.File]::WriteAllText($settings,$oldSettings)
        $state.Run=$oldRun
        $state.Arp=Get-ArpValues $target 1248
        $state.Arp.DisplayVersion='1.1.0'
        $state.Cmd=$validCommand
        $state.Running=$true
        $state.Policy='original'
        $creates=$state.Creates
        $deletes=$state.Deletes
        $writes=$state.UserWrites
        $priorHash=$mock.ManifestHash
        $upgrade=if ($PackageRoot) { $PackageRoot } else { $sourceDir }
        $mock.ManifestHash=(Get-FileHash -LiteralPath "$upgrade\PayloadManifest.psd1").Hash
        $runningPair = {
            $state.Trace=@()
            $state.Resumed=@()
            $state.ResumeArgs=@()
            $state.Apps=@(
                @{Path=$trayExe;Events=@($trayExit);CommandLine=('"{0}"' -f $trayExe)},
                @{Path=$windowExe;Events=@($windowExit);CommandLine=('"{0}" --window-only --open-token=432-12' -f $windowExe)}
            )
        }
        try {
            foreach ($step in 'start','arp') {
                & $runningPair
                $state.Fault=$step
                $state.RestartOnArp=($step -eq 'arp')
                try {
                    Expect-Failure { Invoke-SetupStages $upgrade $target $mock } "Injected $step" "1.1.0 to 2.1.0 fails at $step"
                } finally { $state.RestartOnArp=$false }
                Check (($state.Trace -join '|').StartsWith("$trayExit|$windowExit|close|close")) "1.1.0 both hosts handed off before $step"
                if ($step -eq 'arp') {
                    Check (($state.Trace -join '|').EndsWith("reentered|$trayExit|$windowExit|close|close")) 'Rollback closes both new hosts before tree replacement'
                }
                $restored=Assert-Installation $target $mock
                Check ($restored.Files.Count -eq 16 -and !@($restored.Files | Where-Object { $_.hash -cne $manifest[$_.name] }).Count) "Every 1.1.0 installed byte restored after $step"
                Check ($state.Running -and $state.Cmd -ceq $validCommand -and $state.Creates -eq $creates -and $state.Deletes -eq $deletes -and
                    $state.Policy -ceq 'original' -and $state.Arp.DisplayVersion -ceq '1.1.0' -and $state.Arp.EstimatedSize -eq 1248) "1.1.0 SCM, recovery policy and ARP restored after $step"
                Check ($state.Run -ceq $oldRun -and $state.UserWrites -eq $writes -and [IO.File]::ReadAllText($settings) -ceq $oldSettings -and
                    [IO.File]::ReadAllText($menuLink) -ceq $oldLink -and [IO.File]::ReadAllText($deskLink) -ceq $oldLink) "1.1.0 settings and profile survive $step"
                Check (($state.Resumed -join '|') -ceq "$trayExe|$windowExe" -and ($state.ResumeArgs -join '|') -ceq '|--window-only') 'Resume only the old binaries without replaying an obsolete open token'
                Assert-NoDebris
            }
            & $runningPair
            Invoke-SetupStages $upgrade $target $mock
            Check ($state.Running -and $state.Cmd -ceq $validCommand -and $state.Creates -eq $creates -and $state.Deletes -eq $deletes -and
                $state.Arp.DisplayVersion -ceq '2.1.0' -and $state.Arp.DisplayIcon -ceq $windowExe) '1.1.0 to 2.1.0 reuses the existing service and updates ARP'
            Check (($state.Trace -join '|') -ceq "$trayExit|$windowExit|close|close|IPC:False|$trayExe --open" -and $state.Run -ceq $oldRun) '1.1.0 dual exit, unelevated 2.1.0 health check, silent Run and tray launch'
            foreach ($name in $PayloadFiles) {
                Check ((Get-FileHash -LiteralPath "$target\$name").Hash -ceq (Get-FileHash -LiteralPath "$upgrade\$name").Hash) "Upgraded 2.1.0 digest for $name"
            }
            Check ((Get-FileHash -LiteralPath "$target\MechrevoCheck.exe").Hash -ceq (Get-FileHash -LiteralPath "$upgrade\backend-tools\MechrevoCheck.exe").Hash) 'Root service matches the new native service'
            foreach ($path in $menuLink,$deskLink) { Check (Test-TrayLink (ConvertFrom-Json ([IO.File]::ReadAllText($path))) $target) "2.1.0 tray shortcut and index-zero M icon: $path" }
            Check ([IO.File]::ReadAllText($settings) -ceq $oldSettings) '1.1.0 profile data preserved after successful upgrade'
            Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
            Check (!$state.Cmd -and !$state.Run -and !$state.Arp -and !(Test-Path $target)) 'Uninstall upgraded 1.1.0 tree'
            Assert-NoDebris
        } finally { $mock.ManifestHash=$priorHash }
    }

    # Exercise the original standalone service bytes as well as the historical
    # ACL migration matrix below. Only the root EXE was installed by 0.6.0.
    & {
        $zip="$repo\backend\dist\Mechrevo-0.6.0.zip"
        Check ((Get-FileHash -LiteralPath $zip).Hash -eq 'cc252876b7a68792c522b38895a183ba6a4785ae8626ce9270a400b7730b9706') 'Unmodified archived 0.6.0 service package'
        $oldRoot=Join-Path $sandbox 'v0.6.0'
        [IO.Compression.ZipFile]::ExtractToDirectory($zip,$oldRoot)
        [void][IO.Directory]::CreateDirectory($target)
        [IO.File]::Copy("$oldRoot\MechrevoCheck.exe","$target\MechrevoCheck.exe")
        $oldHash=(Get-FileHash -LiteralPath "$target\MechrevoCheck.exe").Hash
        $state.Cmd=$validCommand
        $state.Running=$true
        $state.Policy='original'
        $creates=$state.Creates
        $state.Fault='start'
        Expect-Failure { Install-Machine $sourceDir $target $mock } 'Injected start' '0.6.0 service rollback after start failure'
        Check ($state.Running -and !$state.Arp -and $state.Creates -eq $creates -and
            (Get-FileHash -LiteralPath "$target\MechrevoCheck.exe").Hash -ceq $oldHash) '0.6.0 exact root service restored'
        Install-Machine $sourceDir $target $mock
        Check ($state.Cmd -ceq $validCommand -and $state.Creates -eq $creates -and $state.Running -and $state.Arp.DisplayVersion -ceq '2.1.0') '0.6.0 service upgrades to 2.1.0 in place'
        Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
        Assert-NoDebris
    }

    # Actual historical shape: only the root service EXE, no ARP or frontend.
    [void][IO.Directory]::CreateDirectory($target)
    [IO.File]::WriteAllText("$target\MechrevoCheck.exe",'0.3.1')
    $state.Cmd=$validCommand
    $state.Running=$true
    $state.Fault='start'
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'Injected start' 'Legacy rollback'
    Check ($state.Running -and !$state.Arp -and @(Get-ChildItem -LiteralPath $target).Count -eq 1 -and [IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq '0.3.1') 'Exact legacy layout restored'
    Install-Machine $sourceDir $target $mock
    Check ($state.Cmd -ceq $validCommand -and $state.Arp.DisplayVersion -eq '2.1.0') 'Legacy service upgrades in place'
    Assert-NoDebris

    $pending = [pscustomobject]@{ Status='StartPending'; Waited=$false; Disposed=$false }
    $pending | Add-Member ScriptMethod Refresh { $this.Status='Running' }
    $pending | Add-Member ScriptMethod Stop { if ($this.Status -ne 'Running') { throw 'Premature stop' }; $this.Status='Stopped' }
    $pending | Add-Member ScriptMethod WaitForStatus { param($expected,$timeout) $this.Waited=($this.Status -eq $expected -and $timeout.TotalSeconds -le 20) }
    $pending | Add-Member ScriptMethod Dispose { $this.Disposed=$true }
    Set-ServiceRunning $false { $pending } { param($svc) $svc.Stop() }
    Check ($pending.Waited -and $pending.Disposed) 'Stop handles StartPending before sending SCM control and shares the 20-second deadline'


    # Interrupt after the new files have become visible, then recover from disk.
    $old = Assert-Installation $target $mock
    $tx = New-Transaction install $target ([guid]::NewGuid().ToString('N')) $old $mock
    $tx.restartOld=$true
    Save-Journal $tx $mock 'publishing'
    [IO.Directory]::Move($target,$tx.backupDir)
    [void][IO.Directory]::CreateDirectory($target)
    [IO.File]::WriteAllText("$target\MechrevoCheck.exe",'incomplete')
    $state.Arp=$null
    $state.Apps=@(@{Path="$target\MechrevoTray.exe";Events=$null})
    Expect-Failure { Recover-Transaction $mock } '回滚未能关闭.*still running' 'Rollback refuses to delete a tree with a surviving app'
    Check ((ConvertFrom-Json ([IO.File]::ReadAllText("$($mock.Store)\tx.json"))).phase -eq 'restoringFiles' -and
        [IO.Directory]::Exists($tx.backupDir) -and [IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq 'incomplete') 'Repeatable rollback retains both trees on exit failure'
    $state.Apps=@()
    $lock=[IO.File]::Open("$target\MechrevoCheck.exe",'Open','Read','Read')
    try {
        Expect-Failure { Recover-Transaction $mock } '回滚未能关闭.*事务保留' 'A locked file blocks rollback without losing the journal'
        Check ([IO.Directory]::Exists($tx.backupDir) -and (Test-Path "$($mock.Store)\tx.json")) 'Old tree remains available after a sharing failure'
    } finally { $lock.Dispose() }
    $state.Apps=@(@{Path="$target\MechrevoTray.exe";Events=@($trayExit)},@{Path="$target\MechrevoControl.exe";Events=@($windowExit)})
    $state.Trace=@()
    Recover-Transaction $mock
    Check (!$state.Apps.Count -and ($state.Trace -join '|') -ceq "$trayExit|$windowExit|close|close") 'Journal replay repeats graceful exits before path-verified fallback'
    Check ($state.Running -and $state.Arp.InstallLocation -eq $target -and [IO.File]::ReadAllText("$target\MechrevoCheck.exe") -ne 'incomplete') 'Durable journal restores files, Running state and ARP'
    Check (![IO.File]::Exists((Join-Path $mock.Store 'tx.json'))) 'Recovery commits only after restoring registration'
    $stops=$state.Stops
    $state.BadFile="$target\MechrevoCheck.exe"
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'untrusted ACL' 'Reject writable old service executable before stopping'
    $state.BadFile=''
    $state.Mode='Disabled'
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'Disabled' 'Disabled service refused'
    $state.Mode='Manual'
    $state.Dependent=$true
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'dependent' 'Active dependent refused'
    $state.Dependent=$false
    Check ($state.Stops -eq $stops -and $state.Running) 'Preflight failures preserve running service'
    $state.Running=$false
    $state.Fault='arp'
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'Injected arp' 'Stopped manual service rollback'
    Check (!$state.Running -and $state.Mode -eq 'Manual') 'Rollback preserves Stopped and Manual'
    $state.Fault='cleanup'
    $warnings = @(Install-Machine $sourceDir $target $mock 3>&1)
    Check (($warnings -join '') -match '稍后重试') 'Committed cleanup reports its retry receipt'
    Check ($state.Running -and $state.Arp.DisplayVersion -eq '2.1.0' -and !(Test-Path "$($mock.Store)\tx.json")) 'Backup reclamation failure preserves committed upgrade'
    Invoke-MachineTransaction -Ops $mock {}
    Assert-NoDebris
    $state.Fault='delete'
    $state.Requests=@()
    $state.Smooth=$true
    Expect-Failure { Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock } 'Injected delete' 'Pending SCM deletion keeps retry entry'
    Check ($state.Arp.UninstallString -match 'uninstall-runner-' -and (Test-Path "$($mock.Store)\tx.json")) 'External runner and uninstall journal survive failed removal'
    $pendingTx=ConvertFrom-Json ([IO.File]::ReadAllText($journal))
    Check (!$state.Running -and $pendingTx.powerConfirmed -is [bool] -and $pendingTx.powerConfirmed -and
        ($state.Requests -join ',') -ceq 'False,True,False') 'Persist confirmation after a single restore and readback, before SCM deletion'
    Expect-Failure { & $mock.Request $false } 'offline IPC' 'A stopped service cannot respond to getSnapshot'
    $deletes=$state.Deletes
    $state.Requests=@()
    [IO.File]::WriteAllText($backupFile,$backupJson)
    $offlineError=$false
    try { Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock }
    catch [IO.InvalidDataException] { $offlineError=$_.Exception.Message -match 'DailySmooth 恢复未确认' }
    Check ($offlineError -and !$state.Requests.Count -and $state.Deletes -eq $deletes -and $state.Cmd -and (Test-Path $journal)) 'Offline retry with a backup preserves exit 23 and blocks deletion despite powerConfirmed'
    Expect-Failure { Recover-Transaction $mock } 'DailySmooth 恢复未确认' 'Replay without a desktop token checks the backup before invoking the runner'
    Check ($state.Cmd -and $state.Arp.UninstallString -match 'uninstall-runner-' -and (Test-Path "$($mock.Store)\tx.json")) 'Backup blocks replay without losing the retry entry'
    [IO.File]::Delete($backupFile)
    $state.Admin=$true
    $cleanupCount=$state.UserWrites
    Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
    Check ($state.UserWrites -eq ($cleanupCount+1)) 'Elevated ARP retry performs user cleanup through surviving runner'
    $state.Admin=$false
    Check (!$state.Arp -and !$state.Cmd -and ![IO.Directory]::Exists($target)) 'Uninstall retry completes'
    Check (!$state.Requests.Count -and $state.Deletes -eq ($deletes+1) -and !(Test-Path $journal)) 'Retry completes deletion and cleanup without offline IPC or another power write'
    Assert-NoDebris
    & {
        # Replay the 1.0.0 journal shape and the old stop-then-delete sequence.
        # The real DeleteService adapter can only reach this local SCM stub.
        function Invoke-ServiceCommand { throw 'Unexpected SCM delete' }
        Install-Machine $sourceDir $target $mock
        $state.Fault='delete'
        Expect-Failure { Uninstall-Machine $target $mock } 'Injected delete' 'Create a recoverable removal for legacy replay'
        $tx=ConvertFrom-Json ([IO.File]::ReadAllText($journal))
        $tx.PSObject.Properties.Remove('powerConfirmed')
        Save-Journal $tx $mock 'removing'
        $state.Running=$true
        $state.Apps=@(@{Path="$target\MechrevoControl.exe";Events=@($windowExit)})
        $legacy=@{ Runs=0; Stops=0 }
        $probe=$mock.Clone()
        $probe.DeleteService=(New-WindowsOperations).DeleteService
        $probe.StopService={
            if ($state.Apps.Count) { throw 'Applications still active' }
            $legacy.Stops++
            & $mock.StopService
            [IO.File]::WriteAllText($backupFile,$backupJson)
        }
        $probe.RunUninstaller={
            param($tx)
            $legacy.Runs++
            if ($state.Running) { throw 'Premature legacy replay' }
            & $Ops.StopService
            & $Ops.DeleteService
        }
        Expect-Failure { Recover-Transaction $probe } 'DailySmooth 恢复未确认' 'Backup created during stop blocks entry into an old runner'
        Check ($legacy.Stops -eq 1 -and !$legacy.Runs -and !$state.Running -and $state.Cmd -and (Test-Path $journal)) 'Close apps and stop before replay, retaining registration and journal'
        [IO.File]::Delete($backupFile)
        Expect-Failure { Recover-Transaction $probe } 'DailySmooth 恢复未确认' 'Backup reappearing inside the old runner blocks the actual delete adapter'
        Check ($legacy.Runs -eq 1 -and $legacy.Stops -eq 2 -and $state.Cmd -and (Test-Path $journal)) 'Final adapter guard preserves the retry entry after legacy stop'
        [IO.File]::Delete($backupFile)
        $state.Requests=@()
        Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
        Check (!$state.Requests.Count -and !$state.Cmd -and !$state.Arp -and !(Test-Path $target)) 'Ordinary user can retry a stopped registration without IPC'
        Assert-NoDebris
    }
    $state.Requests=@()
    Confirm-UninstallPower $mock
    Check (!$state.Requests.Count) 'No IPC to an already deleted service on cleanup retry'
    [void][IO.Directory]::CreateDirectory($target)
    Expect-Failure { Install-Machine $sourceDir $target $mock } '未注册' 'Existing empty foreign directory refused'
    [IO.Directory]::Delete($target)
    foreach ($reserved in @($env:SystemRoot, "$env:SystemRoot\System32\Apps",$env:ProgramFiles,$env:ProgramData,$env:USERPROFILE)) {
        Expect-Failure { Assert-TargetBoundary $reserved } '保留目录' "Reserved path $reserved"
    }
    $nested = Join-Path $sandbox 'protected-parent\nested\product'
    $state.Fault='start'
    Expect-Failure { Install-Machine $sourceDir $nested $mock } 'Injected start' 'Nested custom installation rollback'
    Check (!(Test-Path "$sandbox\protected-parent")) 'Rollback reclaims only the empty parents created by this install'
    $state.Retries=0
    $result=Invoke-FileRetry {
        $state.Retries++
        if ($state.Retries -lt 3) { throw [IO.IOException]::new('busy',-2147024864) }
        'done'
    }
    Check ($result -eq 'done' -and $state.Retries -eq 3) 'Sharing violations retried up to success'
    $state.Retries=0
    Expect-Failure { Invoke-FileRetry { $state.Retries++; throw [IO.IOException]::new('busy',-2147024864) } } 'busy' 'Permanent lock reported'
    Check ($state.Retries -eq 5) 'Sharing retry budget is five'
    foreach ($app in 'MechrevoControl.exe','MechrevoTray.exe') {
        $arg=if ($app -eq 'MechrevoControl.exe') { ' --minimized' } else { '' }
        Check ((Test-OwnedShortcut "$target\$app" $target) -and !(Test-OwnedShortcut "$sourceDir\$app" $target) -and
            !(Test-OwnedShortcut "$target\sub\$app" $target)) "Only installed $app links are owned"
        Check ((Test-OwnedStartup ('"{0}\{1}"{2}' -f $target,$app,$arg) $target) -and
            !(Test-OwnedStartup ('"{0}\{1}"{2}' -f $sourceDir,$app,$arg) $target) -and
            !(Test-OwnedStartup ('"{0}\{1}.other"' -f $target,$app) $target)) "Only installed $app Run commands are owned"
    }
    Check ((Test-OwnedStartup 'C:\Local\MechrevoTray.exe' 'C:\Local') -and
        !(Test-OwnedStartup '"C:\Local\MechrevoTray.exe"suffix' 'C:\Local')) 'Unquoted paths without spaces require an exact executable token'
    $state.Version='1.0.0'
    $before=$state.Launches
    Expect-Failure { Invoke-SetupStages $sourceDir $target $mock } 'serviceVersion=1\.0\.0' 'Interactive health probe rejects the old service version'
    Check ($state.Launches -eq $before -and !$state.Run) 'Version mismatch blocks tray startup and profile writes'
    $state.Version='2.1.0'
    $state.Smooth=$true
    $state.Requests=@()
    Restore-DailySmooth $mock
    Check (!$state.Smooth -and ($state.Requests -join ',') -eq 'False,True,False') 'Daily smooth restoration reads, disables once and confirms'
    & {
        $probe=$mock.Clone()
        $probe.Elevate={
            param($entry,$dir)
            & $mock.Elevate $entry $dir
            $state.Apps=@(@{ Id=34; Path="$sourceDir\MechrevoTray.exe"; Events=@($trayExit); DemoOsd=$false })
        }
        $state.Trace=@()
        Expect-Failure { Invoke-SetupStages $sourceDir $target $probe } '目录外便携版' 'Portable host reappears during UAC'
        Check ($state.Trace[-1] -eq 'IPC:False' -and $state.Launches -eq $before) 'After a successful service probe reject --open before portable forwarding'
        $state.Apps=@()
        $stopsBefore=$state.Stops
        $deletesBefore=$state.Deletes
        $oldEntry=$state.Arp.UninstallString
        $uninstaller="$target\Uninstall.ps1"
        $safeRead=New-WindowsOperations
        $safeRead.Store=$mock.Store
        Check (!(Test-DailySmoothBackupPresent $safeRead)) 'Protected backup lookup distinguishes an absent file'
        [IO.File]::WriteAllText($backupFile,$backupJson)
        Check (Test-DailySmoothBackupPresent $safeRead) 'Protected backup lookup sees an existing service backup'
        $probe=$mock.Clone()
        foreach ($failureCase in 'timeout','null','missing','false') {
            $probe.Request={
                param($disable)
                if ($disable) { throw 'Unexpected write' }
                switch ($failureCase) {
                    'timeout' { throw [TimeoutException]::new('snapshot timeout') }
                    'null' { return @{dailySmooth=$null} }
                    'missing' { return [pscustomobject]@{serviceVersion='2.1.0'} }
                    'false' { return @{dailySmooth=$false} }
                }
            }
            $elevations=$state.Elevations
            Expect-Failure { Invoke-UninstallStages $uninstaller $target $probe } 'DailySmooth 恢复未确认' "Block $failureCase snapshot with backup"
            Check ($state.Elevations -eq $elevations -and $state.Stops -eq $stopsBefore -and $state.Deletes -eq $deletesBefore -and
                $state.Running -and $state.Arp.UninstallString -eq $oldEntry) "No SCM or ARP changes on $failureCase"
        }
        $state.Admin=$true
        $state.Fault='desktop'
        try {
            Expect-Failure { Invoke-UninstallStages $uninstaller $target $mock 3>$null } 'DailySmooth 恢复未确认' 'No desktop token and a backup block direct administrator uninstall'
        } finally { $state.Admin=$false }
        Check ($state.Running -and $state.Cmd -and $state.Arp.UninstallString -eq $oldEntry -and
            (Test-Path "$target\Uninstall.cmd") -and $state.Stops -eq $stopsBefore) 'Direct uninstall retains service and both retry paths'
        [IO.File]::Delete($backupFile)
        & {
            $schedulerOps=$mock.Clone()
            $schedulerOps.DesktopCleanup={ Invoke-TestDesktopFailure $code }
            $state.Admin=$true
            try {
                Expect-Failure { Invoke-TestDesktopFailure 25 3>$null } 'UserCleanupStage 25' 'An elevated desktop token is reported separately from a generic task failure'
                foreach ($code in 23,24) {
                    $notice=@(& {
                        try { Invoke-UninstallStages $uninstaller $target $schedulerOps }
                        catch [IO.InvalidDataException] { 23 }
                        catch [OperationCanceledException] { 24 }
                    } 3>&1)
                    Check ($notice[-1] -eq $code -and ($notice -join '') -match 'fixture-task.*Injected DeleteTask') "DeleteTask warning preserves the original desktop failure $code"
                    Check ($state.Running -and $state.Stops -eq $stopsBefore -and $state.Deletes -eq $deletesBefore -and
                        $state.Arp.UninstallString -eq $oldEntry -and !(Test-Path $journal)) "Desktop error $code aborts removal even without a backup"
                }
            } finally { $state.Admin=$false }
        }
        foreach ($failureCase in 'writeTimeout','readTimeout','readNull','stillActive') {
            $state.Requests=@()
            $probe.Request={
                param($disable)
                $state.Requests+=$disable
                if ($state.Requests.Count -eq 1) { return @{dailySmooth=$true} }
                if ($disable) {
                    if ($failureCase -eq 'writeTimeout') { throw 'write timeout' }
                    return @{dailySmooth=$false}
                }
                if ($failureCase -eq 'readTimeout') { throw 'read timeout' }
                if ($failureCase -eq 'readNull') { return @{dailySmooth=$null} }
                return @{dailySmooth=$true}
            }
            Expect-Failure { Invoke-UninstallStages $uninstaller $target $probe } 'DailySmooth 恢复未确认' "Block unconfirmed restore on $failureCase"
            Check (($state.Requests -join ',') -match '^False,True(,False)?$' -and $state.Stops -eq $stopsBefore) 'Never retry setDailySmooth or stop an unconfirmed service'
        }
        $probe=$mock.Clone()
        $probe.Elevate={
            param($entry,$dir)
            [IO.File]::WriteAllText($backupFile,$backupJson)
            & $mock.Elevate $entry $dir
        }
        $state.Smooth=$true
        $state.Requests=@()
        Expect-Failure { Invoke-UninstallStages $uninstaller $target $probe } 'DailySmooth 恢复未确认' 'A backup reappearing between readback and elevation blocks removal'
        Check (($state.Requests -join ',') -eq 'False,True,False' -and $state.Running -and $state.Stops -eq $stopsBefore -and
            $state.Deletes -eq $deletesBefore -and $state.Arp.UninstallString -eq $oldEntry -and (Test-Path "$target\Uninstall.cmd")) 'Administrator rechecks without another write and retains retry paths'
        [IO.File]::Delete($backupFile)
        $probe=$mock.Clone()
        $probe.BackupPresent={ throw 'access denied' }
        Expect-Failure { Invoke-UninstallStages $uninstaller $target $probe } 'DailySmooth 恢复未确认.*access denied' 'Unreadable backup state fails closed'
        $state.Apps=@(@{ Path="$target\MechrevoControl.exe"; Events=$null })
        $state.Requests=@()
        Expect-Failure { Invoke-UninstallStages $uninstaller $target $mock } '应用仍在运行' 'Unresponsive installed clients block the user-stage restore'
        Check (!$state.Requests.Count -and $state.Running) 'No readback before client exit'
        $state.Apps=@()
        Uninstall-User $target $mock
        Assert-NoDebris
    }
    $state.Admin=$true
    $state.Fault='desktop'
    $warnings = @(Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock 3>&1)
    Check (($warnings -join '') -match 'HKCU Run') 'Unavailable interactive token reports remaining profile paths'
    $state.Admin=$false
    Check (!$state.Arp -and !$state.Cmd -and !(Test-Path $target)) 'Machine uninstall succeeds when interactive token unavailable'

    # Model RegistryKey without accessing a registry hive, including non-expanded REG_EXPAND_SZ.
    $key = [pscustomobject]@{ Fields=@{
        token=@('ExpandString','%WINDIR%\app'); number=@('QWord',[long]::MaxValue)
        list=@('MultiString',[string[]]@('one','two')); bytes=@('Binary',[byte[]](0,255))
        zero=@('DWord',0); none=@('None',[byte[]](1))
    } }
    $key | Add-Member ScriptMethod GetValueNames { $this.Fields.Keys }
    $key | Add-Member ScriptMethod GetValueKind { param($n) $this.Fields[$n][0] }
    $key | Add-Member ScriptMethod GetValue { param($n,$default,$option) if ($option -ne 'DoNotExpandEnvironmentNames') { throw 'Expansion enabled' }; return ,$this.Fields[$n][1] }
    $key | Add-Member ScriptMethod SetValue { param($n,$value,$kind) $this.Fields[$n]=@($kind,$value) }
    $key | Add-Member ScriptMethod DeleteValue { param($n) $this.Fields.Remove($n) }
    Set-InstallerArpFields $key @{ DisplayVersion='2.1.0'; NoRepair=1 }
    Check ($key.Fields.ContainsKey('token') -and $key.Fields.NoRepair[0] -eq 'DWord' -and $key.Fields.DisplayVersion[0] -eq 'String') 'Normal ARP update preserves external fields and writes owned kinds'
    $snapshot = @(Get-RegistrySnapshot $key)
    $roundtrip = ConvertFrom-Json (ConvertTo-Json -InputObject $snapshot -Depth 8)
    $key.Fields=@{ introduced=@('String','remove') }
    Restore-RegistryValues $key $roundtrip
    Check ($key.Fields.token[0] -eq 'ExpandString' -and $key.Fields.token[1] -ceq '%WINDIR%\app') 'ExpandString kind and literal text preserved'
    Check ($key.Fields.number[1] -is [long] -and $key.Fields.number[1] -eq [long]::MaxValue) 'QWord round trips exactly'
    Check ($key.Fields.bytes[1] -is [byte[]] -and $key.Fields.bytes[1][1] -eq 255 -and $key.Fields.none[0] -eq 'None') 'Binary and None round trip'
    Check ($key.Fields.list[1] -is [string[]] -and $key.Fields.list[1][1] -eq 'two' -and $key.Fields.zero[1] -is [int] -and !$key.Fields.ContainsKey('introduced')) 'MultiString, DWORD and original field set restored'

    & "$env:SystemRoot\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:library /langversion:5 /warnaserror+ /utf8output /codepage:65001 /r:System.Web.Extensions.dll "/out:$sandbox\NativeTests.dll" "$PSScriptRoot\InstallerNative.cs" "$PSScriptRoot\Test-Transport.cs" "$PSScriptRoot\ReleaseFiles.cs"
    if ($LASTEXITCODE) { throw 'Native test compilation failed' }
    [void][Reflection.Assembly]::Load([IO.File]::ReadAllBytes("$sandbox\NativeTests.dll"))
    foreach ($case in 'snapshot','restore','wrongId','timeout','delayed','transient','absent','disconnect') {
        [InstallerTransportTests]::Probe($case)
        Check $true "Private IPC pipe $case"
    }
    foreach ($case in 'busyThenReady','writeBusy','accessDenied','busyTimeout') {
        [InstallerTransportTests]::ErrorResponse($case)
        Check $true "Private IPC pipe $case"
    }
    foreach ($counts in @(@(0,0),@(1,0),@(1,1))) {
        [InstallerTransportTests]::ExpiredBudget($counts[0],$counts[1])
        Check $true "Expired IPC budget stops before further I/O after $($counts[0]) writes and $($counts[1]) reads"
    }
    Check ([Mechrevo.Installer.Paths]::Resolve("$sandbox\future") -eq "$sandbox\future") 'Canonicalize a non-existent target from its existing ancestor'
    Expect-Failure { Assert-TargetBoundary 'D:\Alias\App' { "$env:SystemRoot\App" } } '物理路径' 'Reject an alias to a protected subtree'
    $from = @(); $to = @()
    foreach ($file in 'service.zip','window.zip','control.zip','setup.exe') {
        $from += "$sandbox\candidate-$file"; $to += "$sandbox\release-$file"
        [IO.File]::WriteAllText($to[-1],"old/$file")
        [IO.File]::WriteAllText($from[-1],"new/$file")
    }
    $expectedHashes = @($from | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash })
    $previousHashes = @($to | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash })
    [IO.File]::Delete($from[3])
    Expect-Failure { [ReleaseFiles]::Publish($from,$to,$expectedHashes) } 'rolled back' 'A missing fourth file aborts the filesystem transaction'
    foreach ($i in 0..3) {
        Check ((Get-FileHash -LiteralPath $to[$i]).Hash -ceq $previousHashes[$i]) "Missing setup preserves original file $i"
        if ($i -lt 3) {
            Check ((Get-FileHash -LiteralPath $from[$i]).Hash -ceq $expectedHashes[$i]) "Missing setup restores staged ZIP $i"
        }
    }
    [IO.File]::WriteAllText($from[3],'tampered')
    Expect-Failure { [ReleaseFiles]::Publish($from,$to,$expectedHashes) } 'rolled back.*Pre-commit SHA-256' 'Verify the installer inside the open transaction'
    foreach ($i in 0..3) {
        Check ((Get-FileHash -LiteralPath $to[$i]).Hash -ceq $previousHashes[$i]) "Digest mismatch preserves original file $i"
        if ($i -lt 3) {
            Check ((Get-FileHash -LiteralPath $from[$i]).Hash -ceq $expectedHashes[$i]) "Digest mismatch restores staged ZIP $i"
        }
    }
    Check ([IO.File]::ReadAllText($from[3]) -ceq 'tampered') 'Rollback preserves the invalid installer for inspection'
    [IO.File]::WriteAllText($from[3],'new/setup.exe')
    [ReleaseFiles]::Publish($from,$to,$expectedHashes)
    foreach ($i in 0..3) {
        Check ((Get-FileHash -LiteralPath $to[$i]).Hash -ceq $expectedHashes[$i] -and
            ![IO.File]::Exists($from[$i])) "Successful transaction publishes file $i"
    }
    if ($PackageRoot) {
        # Exercise both packaged entry points with a pinned fixture core. Any
        # attempt to advance to machine or power operations fails the test.
        & {
            $fixture=Join-Path $sandbox 'unattended'
            [void][IO.Directory]::CreateDirectory($fixture)
            Copy-Item -LiteralPath "$PackageRoot\InstallerNative.dll" -Destination $fixture
            $denied='静默模式（-Unattended）请在 64 位管理员终端中运行，避免等待 UAC 弹窗。'
            Expect-Failure { Assert-UnattendedPrivilege $true $false } ([regex]::Escape($denied)) 'Unattended rejects a 32-bit administrator'
            Assert-UnattendedPrivilege $true $true
            Check $true 'Unattended accepts a 64-bit administrator'
            $fakeCore=Join-Path $fixture 'InstallerCore.ps1'
            $coreText='function Assert-UnattendedPrivilege {' + (Get-Command Assert-UnattendedPrivilege).Definition + '}' +@'

function Test-Administrator { $false }
function Get-DefaultInstallDir { throw 'Reached path selection' }
function Restore-DailySmooth { throw 'Reached power restoration' }
function New-WindowsOperations { throw 'Reached Windows operations' }
'@
            [IO.File]::WriteAllText($fakeCore,$coreText,[Text.UTF8Encoding]::new($true))
            $originalPin=(Get-FileHash "$PackageRoot\InstallerCore.ps1").Hash
            $fixturePin=(Get-FileHash $fakeCore).Hash
            foreach ($entry in 'Setup','Uninstall') {
                $entryText=[IO.File]::ReadAllText("$PackageRoot\$entry.ps1").Replace($originalPin,$fixturePin)
                [IO.File]::WriteAllText("$fixture\$entry.ps1",$entryText,[Text.UTF8Encoding]::new($true))
                $stderr=[Console]::Error; $printed=[IO.StringWriter]::new()
                try {
                    [Console]::SetError($printed)
                    & "$fixture\$entry.ps1" -Unattended
                    Check ($LASTEXITCODE -eq 1 -and $printed.ToString().Trim() -ceq $denied) "$entry unattended exits before elevation, restore or machine operations"
                } finally { [Console]::SetError($stderr); $printed.Dispose() }
            }
            # Exercise the packaged exit paths with only the sandbox adapters.
            $coreText=[IO.File]::ReadAllText("$PackageRoot\InstallerCore.ps1")+@'

function Test-Administrator { $fixtureAdmin }
function Assert-ProtectedLocation {}
function Import-InstallerNative {}
function New-WindowsOperations { $testPowerOps }
function Invoke-MachineTransaction($Ops,[scriptblock]$Action,[switch]$BothStages) { & $Action }
function Uninstall-Machine($Dir,$Ops,[scriptblock]$BeforeRemoval) { & $BeforeRemoval 'fixture' }
function Invoke-ElevatedStage { throw 'Unexpected elevation' }
function Read-Host { 'y' }
'@
            [IO.File]::WriteAllText($fakeCore,$coreText,[Text.UTF8Encoding]::new($true))
            $fixturePin=(Get-FileHash $fakeCore).Hash
            $entryText=[IO.File]::ReadAllText("$PackageRoot\Uninstall.ps1").Replace($originalPin,$fixturePin)
            [IO.File]::WriteAllText("$fixture\Uninstall.ps1",$entryText,[Text.UTF8Encoding]::new($true))
            $testPowerOps=$mock.Clone()
            $fixtureAdmin=$false
            $testPowerOps.IsAdmin={ $fixtureAdmin }
            $testPowerOps.ReadService={ $validCommand }
            $testPowerOps.BackupPresent={ $true }
            $testPowerOps.Request={ throw 'snapshot timeout' }
            foreach ($cleanup in $false,$true) {
                $stderr=[Console]::Error; $printed=[IO.StringWriter]::new()
                $savedCwd=[Environment]::CurrentDirectory
                Push-Location
                try {
                    [Console]::SetError($printed)
                    & "$fixture\Uninstall.ps1" -InstallDir $target -Unattended:$cleanup -UserCleanupStage:$cleanup
                    Check ($LASTEXITCODE -eq 23 -and $printed.ToString().Contains('DailySmooth 恢复未确认')) "Packaged uninstaller reports backup and exits 23 (desktop cleanup = $cleanup)"
                } finally {
                    [Console]::SetError($stderr); $printed.Dispose()
                    Pop-Location
                    [Environment]::CurrentDirectory=$savedCwd
                }
            }
            $fixtureAdmin=$true
            $testPowerOps.BackupPresent={ $false }
            $stderr=[Console]::Error; $printed=[IO.StringWriter]::new()
            $savedCwd=[Environment]::CurrentDirectory
            Push-Location
            try {
                [Console]::SetError($printed)
                & "$fixture\Uninstall.ps1" -InstallDir $target -Unattended -UserCleanupStage
                Check ($LASTEXITCODE -eq 25 -and $printed.ToString().Contains('桌面令牌仍有管理员权限')) 'An elevated desktop stage never touches profile entries or requests a power change'
            } finally {
                [Console]::SetError($stderr); $printed.Dispose()
                Pop-Location
                [Environment]::CurrentDirectory=$savedCwd
            }
            $testPowerOps.DesktopCleanup={ Invoke-TestDesktopFailure $desktopCode }
            foreach ($desktopCode in 23,24) {
                $stderr=[Console]::Error; $printed=[IO.StringWriter]::new()
                $savedCwd=[Environment]::CurrentDirectory
                Push-Location
                try {
                    [Console]::SetError($printed)
                    $notice=@(& "$fixture\Uninstall.ps1" -InstallDir $target -Unattended 3>&1)
                    Check ($LASTEXITCODE -eq $desktopCode -and ($notice -join '') -match 'Injected DeleteTask') "Packaged uninstaller preserves exit $desktopCode when task cleanup fails"
                } finally {
                    [Console]::SetError($stderr); $printed.Dispose()
                    Pop-Location
                    [Environment]::CurrentDirectory=$savedCwd
                }
            }
        }
        $hashes = Import-PowerShellDataFile -LiteralPath "$PackageRoot\PayloadManifest.psd1"
        $setupText = [IO.File]::ReadAllText("$PackageRoot\Setup.ps1")
        $coreHash=(Get-FileHash -LiteralPath "$PackageRoot\InstallerCore.ps1").Hash
        Check ($setupText.Contains($coreHash) -and $setupText.Contains((Get-FileHash -LiteralPath "$PackageRoot\PayloadManifest.psd1").Hash)) 'Packaged bootstrap pins actual core and manifest'
        $nativeHash=(Get-FileHash -LiteralPath "$PackageRoot\InstallerNative.dll").Hash
        Check ($setupText.Contains($nativeHash) -and ([IO.File]::ReadAllText("$PackageRoot\Uninstall.ps1")).Contains($nativeHash)) 'Setup and ARP bootstrap both pin their native helper'
        # Exercise the real UAC command builder with a captured launcher and a fixture
        # core that can only return a marker. Never start a process with Verb RunAs.
        & {
            $fixture=Join-Path $sandbox "bootstrap ' and &"
            [void][IO.Directory]::CreateDirectory($fixture)
            Copy-Item -LiteralPath "$PackageRoot\InstallerNative.dll" -Destination $fixture
            $fakeCore=Join-Path $fixture 'InstallerCore.ps1'
            [IO.File]::WriteAllText($fakeCore,@'
function New-WindowsOperations { @{} }
function Invoke-MachineTransaction($Ops,[scriptblock]$Action) { & $Action }
function Install-Machine($from,$dir,$Ops) {
    if ($dir -cne $from -or $Ops.ManifestHash -ne 'fixture-pin') { throw 'Invalid bootstrap data' }
    [Console]::WriteLine('verified-fixture')
}
'@)
            $corePin=(Get-FileHash -LiteralPath $fakeCore).Hash
            $manifestPin='fixture-pin'; $nativePin=$nativeHash; $source=$fixture
            $ast=[Management.Automation.Language.Parser]::ParseInput($setupText,[ref]$null,[ref]$null)
            $pinFunction=$ast.Find({param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq 'Read-PinnedCore'},$true)
            . ([scriptblock]::Create($pinFunction.Extent.Text))
            $assignment=$ast.Find({param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq '$ops.Elevate'},$true)
            $elevate=& ([scriptblock]::Create($assignment.Right.Extent.Text))
            $capture=@{prompt=$false}
            $Unattended=$true
            function Start-Process($FilePath,$ArgumentList,$WorkingDirectory,$Verb,[switch]$Wait,[switch]$PassThru) {
                if ($Verb -ne 'RunAs' -or $ArgumentList -notmatch '^-NonInteractive ') { throw 'Invalid unattended launcher' }
                $p=[Diagnostics.ProcessStartInfo]::new($FilePath,$ArgumentList)
                $p.UseShellExecute=$false; $p.CreateNoWindow=$true; $p.RedirectStandardOutput=$true; $p.RedirectStandardError=$true
                $child=[Diagnostics.Process]::Start($p)
                try {
                    if (!$child.WaitForExit(10000)) { $child.Kill(); throw 'Fixture blocked' }
                    $capture.output=$child.StandardOutput.ReadToEnd()
                    return @{ExitCode=$child.ExitCode}
                } finally { $child.Dispose() }
            }
            & $elevate "$fixture\Setup.ps1" $fixture
            Check ($capture.output.Trim() -eq 'verified-fixture') 'Real UAC bootstrap preserves quoted path and pinned arguments in an unelevated fixture'
            [IO.File]::AppendAllText($fakeCore,' ')
            Expect-Failure { & $elevate "$fixture\Setup.ps1" $fixture } '管理员阶段失败（1）：安装器核心 SHA-256 不匹配，请核对发布包。' 'Setup parent receives exact pin failure even before loading core'
            $uninstallAst=[Management.Automation.Language.Parser]::ParseFile("$PackageRoot\Uninstall.ps1",[ref]$null,[ref]$null)
            $assignment=$uninstallAst.Find({param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq '$ops.Elevate'},$true)
            $uninstall=& ([scriptblock]::Create($assignment.Right.Extent.Text))
            [IO.File]::WriteAllText("$fixture\Uninstall.ps1",@'
param([switch]$Unattended,[switch]$ElevatedStage,$InstallDir)
if (!$Unattended -or !$ElevatedStage -or $InstallDir -ne $PSScriptRoot) { throw 'Invalid uninstall arguments' }
throw '卸载回传：目录正被占用。'
'@,[Text.UTF8Encoding]::new($true))
            Expect-Failure { & $uninstall "$fixture\Uninstall.ps1" $fixture } '管理员阶段失败（1）：卸载回传：目录正被占用。' 'Uninstall parent receives exact child failure without prompting'
            [IO.File]::WriteAllText("$fixture\Uninstall.ps1",@'
param([switch]$Unattended,[switch]$ElevatedStage,$InstallDir)
throw [IO.InvalidDataException]::new('DailySmooth 恢复未确认。')
'@,[Text.UTF8Encoding]::new($true))
            $powerError=$false
            try { & $uninstall "$fixture\Uninstall.ps1" $fixture }
            catch [IO.InvalidDataException] { $powerError=$_.Exception.Message -eq 'DailySmooth 恢复未确认。' }
            Check $powerError 'Administrator-stage exit 23 crosses the UAC diagnostic channel as a power restoration failure'
            function Read-Host { $capture.prompt=$true }
            $stderr=[Console]::Error; $printed=[IO.StringWriter]::new()
            try {
                [Console]::SetError($printed)
                Write-ElevationFailure '测试回传通道不可用' ('Local\missing-'+[guid]::NewGuid()) $true
            } finally { [Console]::SetError($stderr); $printed.Dispose() }
            Check (!$capture.prompt -and $printed.ToString().Contains('测试回传通道不可用')) 'Unattended failure prints the reason without prompting when its channel is unavailable'
        }
        Check ($hashes.Count -eq $PayloadFiles.Count -and !@($PayloadFiles | Where-Object { $hashes[$_] -ne (Get-FileHash -LiteralPath (Join-Path $PackageRoot $_)).Hash }).Count) 'Every installed payload matches its archived manifest'
        Check (@(Get-ChildItem "$PackageRoot\backend-tools" -File).Count -eq 7 -and !(Test-Path "$PackageRoot\backend-tools\Update.ps1")) 'Unified archive contains exactly the seven permitted backend tools'
    }

    $leaseDir=Join-Path $sandbox 'store-lease'
    [void][IO.Directory]::CreateDirectory($leaseDir)
    $lease=[Mechrevo.Installer.StoreLease]::new($leaseDir)
    try {
        $security=[Security.AccessControl.RawSecurityDescriptor]::new($lease.Descriptor,0)
        Check ($null -ne $security.Owner) 'Directory identity and owner read through pinned handle'
        Expect-Failure { [IO.Directory]::Move($leaseDir,"$leaseDir.other") } '.+' 'Store cannot be renamed while the transaction holds its handle'
    } finally { $lease.Dispose() }
    [IO.Directory]::Move($leaseDir,"$leaseDir.other")
    Check ([IO.Directory]::Exists("$leaseDir.other")) 'Store lease released after transaction'
    & {
        $dataRoot=Join-Path $sandbox 'ProgramData'
        $outside=[Security.AccessControl.DirectorySecurity]::new()
        $isElevated=Test-Administrator
        $userSid=[Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        # Only an elevated token can assign BA as owner. In an ordinary build,
        # use the fixture owner's SID in the administrator role on this NTFS tree.
        if (!$isElevated) { $InstallerAdmins=$userSid }
        $protected="O:${InstallerAdmins}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;$InstallerAdmins)(A;OICI;0x1200a9;;;BU)"
        $lockSddl="O:${InstallerAdmins}D:P(A;;FA;;;SY)(A;;FA;;;$InstallerAdmins)"
        # Change where the original relative path resolves after opening the
        # directory. Both inventories and the lock must still use the first handle.
        [void][IO.Directory]::CreateDirectory("$sandbox\anchor")
        [void][IO.Directory]::CreateDirectory("$profileDir\anchor")
        [IO.File]::WriteAllText("$profileDir\anchor\other.txt",'other directory')
        $savedCwd=[Environment]::CurrentDirectory
        try {
            [Environment]::CurrentDirectory=$sandbox
            $anchor=[Mechrevo.Installer.StoreLease]::new('anchor')
            try {
                [Environment]::CurrentDirectory=$profileDir
                Check (@($anchor.EntryNames()).Count -eq 0) 'Initial inventory uses the pinned empty directory'
                $anchor.AcquireInstallerLock($lockSddl,$false)
                Check ((@($anchor.EntryNames()) -join ',') -ceq 'installer.lock' -and
                    [IO.File]::Exists("$sandbox\anchor\installer.lock") -and ![IO.File]::Exists("$profileDir\anchor\installer.lock")) 'Lock creation and repeated inventory stay relative to the pinned handle'
            } finally { $anchor.Dispose() }
        } finally { [Environment]::CurrentDirectory=$savedCwd }
        $outside.SetSecurityDescriptorSddlForm($protected)
        $parentAcl=[Security.AccessControl.DirectorySecurity]::new()
        $parentAcl.SetSecurityDescriptorSddlForm($protected+'(A;OICI;0x116;;;BU)')
        [IO.DirectoryInfo]::new($dataRoot).Create($parentAcl)
        $programs=Join-Path $sandbox 'Program Files'
        [IO.DirectoryInfo]::new($programs).Create($outside)
        $readFixtureAcl={
            param($p)
            if ($p -eq $dataRoot -or $p.StartsWith("$dataRoot\",[StringComparison]::OrdinalIgnoreCase) -or
                $p -eq $programs -or $p.StartsWith("$programs\",[StringComparison]::OrdinalIgnoreCase)) {
                return Get-Acl -LiteralPath $p
            }
            return $outside
        }
        $app=Join-Path $programs 'MechrevoControl'
        [IO.DirectoryInfo]::new($app).Create($outside)
        $exe=Join-Path $app 'MechrevoCheck.exe'
        $fileAcl=[Security.AccessControl.FileSecurity]::new()
        $fileAcl.SetSecurityDescriptorSddlForm($protected.Replace(';OICI;',';;'))
        [IO.FileStream]::new($exe,'CreateNew',[Security.AccessControl.FileSystemRights]::Write,'None',4096,'None',$fileAcl).Dispose()
        Assert-ProtectedLocation $app $readFixtureAcl
        Assert-ProtectedLocation $exe $readFixtureAcl
        Check $true 'Protected Program Files installation and service executable pass with real NTFS ACLs'
        $fixtureOps=$mock.Clone()
        $fixtureOps.PinStore={ param($path) Assert-TestTarget $path; Open-InstallerStore $path }
        $fixtureOps.RunUninstaller={ param($tx) Complete-Uninstall $tx $fixtureOps }
        $fixtureOps.CheckPermissions={
            param($p,[bool]$ancestorsOnly)
            Assert-TestTarget $p
            if ($p.StartsWith("$dataRoot\")) { Assert-ProtectedLocation $p $readFixtureAcl -AncestorsOnly:$ancestorsOnly }
        }
        Expect-Failure { Assert-ProtectedLocation $dataRoot $readFixtureAcl } '普通用户修改' 'ProgramData itself rejects Users write'
        Expect-Failure { Assert-ProtectedLocation "$dataRoot\NonExistentNewTarget" $readFixtureAcl } '普通用户修改' 'Missing direct child rejects writable ProgramData'
        foreach ($right in 'SD','0x40','WD','WO','GA') {
            $danger=Join-Path $dataRoot "ancestor-$right"
            $dangerAcl=[Security.AccessControl.DirectorySecurity]::new()
            $dangerAcl.SetSecurityDescriptorSddlForm($protected+"(A;;$right;;;BU)")
            [IO.DirectoryInfo]::new($danger).Create($dangerAcl)
            [IO.DirectoryInfo]::new("$danger\safe-child").Create($outside)
            Expect-Failure { Assert-ProtectedLocation "$danger\safe-child" $readFixtureAcl } '普通用户修改' "Ancestor tamper right $right still refused"
        }
        foreach ($case in 'empty','backup','interrupted','locked','writable','unexpected','directory','junction','hardlink','owner') {
            $store=Join-Path $dataRoot $case
            $fixtureOps.Store=$store
            [void][IO.Directory]::CreateDirectory($store)
            $backupPath=Join-Path $store 'daily-smooth-backup.json'
            if ($case -in 'backup','interrupted','locked') {
                # The service backup is trusted but may still need its ACL normalized.
                $safeBackup=[Security.AccessControl.FileSecurity]::new()
                $safeBackup.SetSecurityDescriptorSddlForm("O:${InstallerAdmins}D:P(A;;FA;;;$InstallerAdmins)(A;;FA;;;SY)")
                [IO.FileStream]::new($backupPath,'CreateNew',[Security.AccessControl.FileSystemRights]::Write,'None',4096,'None',$safeBackup).Dispose()
                [IO.File]::WriteAllText($backupPath,'old power settings')
            }
            if ($case -in 'writable','hardlink','owner') { [IO.File]::WriteAllText($backupPath,'untrusted contents') }
            if ($isElevated) {
                foreach ($item in @($store,$backupPath)) {
                    if (!(Test-Path -LiteralPath $item)) { continue }
                    $a=Get-Acl -LiteralPath $item
                    $a.SetOwner([Security.Principal.SecurityIdentifier]::new($InstallerAdmins))
                    Set-Acl -LiteralPath $item -AclObject $a
                }
            }
            $beforeAcl=(Get-Acl -LiteralPath $store).Sddl
            Expect-Failure { Assert-ProtectedLocation $store $readFixtureAcl } '普通用户修改' "Legacy $case store inherited Users write"
            if ($case -eq 'writable') {
                $beforeBackup=(Get-Acl -LiteralPath $backupPath).Sddl
                Expect-Failure { Invoke-MachineTransaction -Ops $fixtureOps { throw 'Reached transaction' } } '普通用户修改.*daily-smooth-backup\.json' 'Reject a trusted-owner backup granting inherited Users WriteData'
                Check ((Get-Acl -LiteralPath $store).Sddl -ceq $beforeAcl -and (Get-Acl -LiteralPath $backupPath).Sddl -ceq $beforeBackup -and
                    ![IO.File]::Exists("$store\installer.lock")) 'Writable backup rejected before sealing the store, file or lock'
                continue
            }
            if ($case -eq 'unexpected') { [IO.File]::WriteAllText("$store\tx.json",'foreign') }
            if ($case -eq 'directory') { [void][IO.Directory]::CreateDirectory($backupPath) }
            if ($case -eq 'hardlink') { [void](New-Item -ItemType HardLink -Path "$sandbox\linked-backup" -Target $backupPath) }
            if ($case -eq 'junction') {
                [void](New-Item -ItemType Junction -Path $backupPath -Target $profileDir)
                try {
                    Expect-Failure { Invoke-MachineTransaction -Ops $fixtureOps { throw 'Reached transaction' } } '重解析点' 'Reject a backup name pointing to a junction'
                } finally { [IO.Directory]::Delete($backupPath) }
                continue
            }
            if ($case -in 'unexpected','directory','hardlink') {
                Expect-Failure { Invoke-MachineTransaction -Ops $fixtureOps { throw 'Reached transaction' } } '非预期|类型不符|硬链接' "Reject $case before hardening"
                Check ((Get-Acl -LiteralPath $store).Sddl -ceq $beforeAcl) "Rejected $case leaves store ACL intact"
                continue
            }
            if ($case -eq 'owner') {
                & {
                    if ($isElevated) {
                        $a=Get-Acl -LiteralPath $backupPath
                        $a.SetOwner([Security.Principal.SecurityIdentifier]::new($userSid))
                        Set-Acl -LiteralPath $backupPath -AclObject $a
                    } else {
                        # The token can create only one owner. Give the directory a BA
                        # descriptor in this negative fixture; check the file's real,
                        # untrusted owner through the normal pinned-handle reader.
                        $InstallerAdmins='S-1-5-32-544'
                        $originalReader=${function:Get-LeaseAcl}
                        function Get-LeaseAcl($Lease,[switch]$Directory) {
                            if (!$Directory) { return & $originalReader $Lease }
                            $a=[Security.AccessControl.DirectorySecurity]::new()
                            $a.SetSecurityDescriptorSddlForm('O:BAD:AI(A;OICIID;0x116;;;BU)(A;OICIID;FA;;;BA)')
                            return $a
                        }
                    }
                    Expect-Failure { (Open-InstallerStore $store).Dispose() } '拥有.*daily-smooth-backup' 'Reject a backup owned by an untrusted user'
                }
                Check ((Get-Acl -LiteralPath $store).Sddl -ceq $beforeAcl) 'Foreign backup owner rejected before ACL mutation'
                continue
            }
            if ($case -in 'interrupted','locked') {
                $lease=[Mechrevo.Installer.StoreLease]::new($store)
                try {
                    $fileLease=$lease.OpenBackup()
                    try { $fileLease.Protect($protected.Replace(';OICI;',';;')) } finally { $fileLease.Dispose() }
                    $writer=$lease.LockForMigration($InstallerAdmins)
                    try { $writer.Protect($protected.Replace(';OICI;',';;')) } finally { $writer.Dispose() }
                    if ($case -eq 'locked') { $lease.AcquireInstallerLock($lockSddl,$false) }
                } finally { $lease.Dispose() }
            }
            [void][IO.Directory]::CreateDirectory($target)
            [IO.File]::WriteAllText("$target\MechrevoCheck.exe",'0.6.0')
            $state.Cmd=$validCommand; $state.Running=$true
            $creates=$state.Creates
            Invoke-MachineTransaction -Ops $fixtureOps {
                if ($case -eq 'empty') {
                    $lockPath=Join-Path $store 'installer.lock'
                    Check ([IO.File]::Exists($lockPath) -and (Test-StoreProtection (Get-Acl -LiteralPath $lockPath) $lockSddl)) 'Empty legacy store has an explicitly protected lock before transaction work'
                    Expect-Failure { [IO.File]::OpenRead($lockPath).Dispose() } '.+' 'Machine transaction retains the exclusive lock'
                }
                Install-Machine $sourceDir $target $fixtureOps
            }
            Check ($state.Running -and $state.Creates -eq $creates -and $state.Arp.DisplayVersion -eq '2.1.0') "Upgrade 0.6.0 with $case legacy store in place"
            $acl=Get-Acl -LiteralPath $store
            Check (Test-StoreProtection $acl $protected) "Hardened $case store owner and exact protected DACL"
            Assert-ProtectedLocation "$store\stage-test" $readFixtureAcl
            Assert-ProtectedLocation "$store\installer.lock" $readFixtureAcl
            Check $true 'Protected children pass below a ProgramData ancestor granting Users 0x116'
            if ($case -in 'backup','interrupted','locked') {
                Assert-ProtectedLocation $backupPath $readFixtureAcl
                Check ((Test-StoreProtection (Get-Acl -LiteralPath $backupPath) $protected.Replace(';OICI;',';;')) -and [IO.File]::ReadAllText($backupPath) -ceq 'old power settings') 'Backup is independently protected with original contents'
                Expect-Failure { Invoke-MachineTransaction -Ops $fixtureOps { Uninstall-Machine $target $fixtureOps } } 'DailySmooth 恢复未确认' "Protected $case backup blocks SCM deletion"
                [IO.File]::Delete($backupPath) # Simulate successful service restore in the isolated store.
            }
            Invoke-MachineTransaction -Ops $fixtureOps { Uninstall-Machine $target $fixtureOps }
        }
        $foreign=Join-Path $dataRoot 'foreign-owner'
        $foreignAcl=[Security.AccessControl.DirectorySecurity]::new()
        $foreignAcl.SetSecurityDescriptorSddlForm("O:${userSid}D:P(A;;FA;;;$userSid)")
        [IO.DirectoryInfo]::new($foreign).Create($foreignAcl)
        & {
            $InstallerAdmins='S-1-5-32-544'
            Expect-Failure { Open-InstallerStore $foreign } '拥有' 'Reject real NTFS store with untrusted owner'
        }
    }
    $generic = [Security.AccessControl.FileSecurity]::new()
    foreach ($ace in 'GW','GA','WD') {
        $generic.SetSecurityDescriptorSddlForm("O:BAD:P(A;;FA;;;BA)(A;;$ace;;;BU)")
        Expect-Failure { Assert-ProtectedLocation "$sourceDir\MechrevoControl.exe" { $generic } } '普通用户修改' "File ACL rejects $ace granted to Users"
    }
    $generic.SetSecurityDescriptorSddlForm('O:BUD:P(A;;FR;;;BU)')
    Expect-Failure { Assert-ProtectedLocation "$sourceDir\MechrevoControl.exe" { $generic } } '拥有' 'Read-only DACL with untrusted owner refused'
    $transitions = [Collections.Queue]::new()
    $transitions.Enqueue('Start Pending'); $transitions.Enqueue('Stop Pending'); $transitions.Enqueue('Stopped')
    $settled = Get-StableService { [pscustomobject]@{ State=$transitions.Dequeue() } }
    Check ($settled.State -eq 'Stopped' -and !$transitions.Count) 'SCM snapshot waits for both transition states'
    & {
        # Exercise the actual command-line parser and session filter without
        # querying the user's processes or opening production events.
        function Get-CimInstance($ClassName,$Filter,$Property) {
            $session=[Diagnostics.Process]::GetCurrentProcess().SessionId
            if ($ClassName -ne 'Win32_Process' -or !$Filter.StartsWith("SessionId=$session AND (") -or
                !$Filter.Contains("Name='MechrevoTray.exe'") -or !$Filter.Contains("Name='MechrevoControl.exe'")) { throw 'Missing session filter' }
            if ($Property -notcontains 'CreationDate' -or $Property -notcontains 'CommandLine') { throw 'Missing identity or mode' }
            @{ Name='MechrevoTray.exe'; ExecutablePath="$sourceDir\MechrevoTray.exe"; ProcessId=1; CreationDate=[datetime]::UtcNow; CommandLine='"C:\Some Path\MechrevoTray.exe" --open' }
            @{ Name='MechrevoControl.exe'; ExecutablePath="$sourceDir\MechrevoControl.exe"; ProcessId=2; CreationDate=[datetime]::UtcNow; CommandLine='"C:\Some Path\MechrevoControl.exe" --window-only' }
        }
        $portable=@(Get-SessionFrontends)
        & {
            function Get-CimInstance {
                @{ Name='MechrevoControl.exe'; ExecutablePath="$sourceDir\MechrevoControl.exe"; ProcessId=8; CreationDate=[datetime]::UtcNow; CommandLine='"C:\Some Path\MechrevoControl.exe" "--render-osd" 96 0 -1 "Fn 锁定" "状态未知"' }
            }
            $frame=Get-SessionFrontends
            Check ($frame.Renderer -and $frame.Events.Count -eq 0 -and !$portable[0].Renderer -and !$portable[1].Renderer) 'The native argv parser distinguishes the one-shot renderer from both normal applications'
        }
        & {
            function Get-CimInstance {
                @{ Name='MechrevoControl.exe'; ExecutablePath="$sandbox\v1.0.0\MechrevoControl.exe"; ProcessId=9; CreationDate=[datetime]::UtcNow; CommandLine='app.exe --allow-elevated' }
            }
            Check ((Get-SessionFrontends).Events[0] -ceq $windowExit) 'Use archived 1.0.0 file version for the real command-line adapter'
        }
        Check ($portable.Count -eq 2 -and $portable[0].Events[0] -ceq $trayExit -and $portable[1].Events[0] -ceq $windowExit) 'Default tray and WPF exit names are session-scoped'
        $handoff=@{ Reads=0; Signals=@(); Other=$true; Launches=0 }
        $readApps={
            $handoff.Reads++
            if ($handoff.Other) { $portable }
        }
        $notify={
            param($name)
            if ($handoff.Reads -ne 1) { throw 'Waited before signaling both clients' }
            $handoff.Signals+=$name
            if ($handoff.Signals.Count -eq 2) { $handoff.Other=$false }
        }
        Stop-SessionFrontends $target $true $readApps $notify 100
        Check (($handoff.Signals -join '|') -ceq "$trayExit|$windowExit" -and !$handoff.Other) 'Both portable exits are signaled before the shared wait'
        $handoff.Other=$true
        Expect-Failure { Stop-SessionFrontends $target $true $readApps {} 5 } '托盘退出旧版' 'Unresponsive portable clients block launch with an exit prompt'
        Stop-SessionFrontends $target $true $readApps {} 5 { $handoff.Other=$false; return $true }
        Check (!$handoff.Other) 'Manual portable exit resumes the handoff'
        $privateApps=@(
            @{ Path="$sourceDir\MechrevoTray.exe"; Events=@('Local\MechrevoControl.Tray.Exit.private'); DemoOsd=$false },
            @{ Path="$sourceDir\MechrevoControl.exe"; Events=@('Local\MechrevoControl.Frontend.Exit.Demo'); DemoOsd=$false },
            @{ Path="$sourceDir\MechrevoTray.exe"; Events=@($trayExit); DemoOsd=$true },
            @{ Path="$sourceDir\MechrevoControl.exe"; Events=$null; DemoOsd=$false }
        )
        Stop-SessionFrontends $target $true { $privateApps } { throw 'Portable non-production signal' } 5
        Stop-SessionFrontends $target $false { $portable; $privateApps } { throw 'Foreign signal during uninstall' } 5 -RequireExit
        Check $true 'Ignore private, demo and unreadable portable sessions on setup and all portable paths on uninstall'
        $owned=@{ Path="$target\MechrevoTray.exe"; Events=@($trayExit) }
        Stop-SessionFrontends $target $false { $owned; $portable } { throw 'Shared event would exit portable tray' } 5
        Check $true 'Never signal a shared installed exit endpoint also claimed by a portable instance'
        $expectedExe="$target\MechrevoTray.exe"
        $resident=@{ Id=20; Path=$expectedExe; Events=@($trayExit); CreationDate=[datetime]::UtcNow }
        $handoff.Process=New-TestProcess 21 $true 0
        $launch={
            param($path,$arg)
            if ($path -cne $expectedExe -or $arg -cne '--open') { throw 'Incorrect tray arguments' }
            $handoff.Launches++
            $handoff.Process
        }
        $handoff.Reads=0
        Start-InstalledTray $expectedExe '--open' { $handoff.Reads++; $resident } $launch { $true }
        Check ($handoff.Launches -eq 1 -and $handoff.Reads -ge 2) 'A forwarded --open succeeds with a stable existing tray host'
        Check $handoff.Process.Disposed 'Successful forwarding releases the launch handle'
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $portable } $launch { $true } 5 } '目录外便携版' 'A portable host cannot confirm the installed launch'
        Check ($handoff.Launches -eq 1) 'No --open request is sent to a portable host'
        $handoff.Reads=0
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $handoff.Reads++; $resident; if ($handoff.Reads -gt 1) { $portable } } $launch { $true } } '目录外便携版' 'A competing host arriving after launch blocks acceptance'
        foreach ($case in 'replacement','reused PID','no original') {
            $handoff.Process=New-TestProcess 21 $true 0
            $handoff.Reads=0
            $other=$resident.Clone()
            $other.CreationDate=$resident.CreationDate.AddSeconds(1)
            if ($case -ne 'reused PID') { $other.Id=22 }
            Expect-Failure { Start-InstalledTray $expectedExe '--open' {
                $handoff.Reads++
                if ($handoff.Reads -gt 1) { $other }
                elseif ($case -ne 'no original') { $resident }
            } $launch { $true } 600 } '原托盘宿主' "A successful forwarder cannot use a different ready host ($case)"
            Check $handoff.Process.Disposed "Release the forwarder handle on rejected identity ($case)"
        }
        $unknown=$resident.Clone()
        $unknown.CreationDate=$null
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $unknown } $launch { $true } } '进程身份' 'A host without a verifiable creation time cannot receive a forward'
        $handoff.ReadyChecks=0
        $handoff.Process=New-TestProcess 21 $true 0
        Expect-Failure { Start-InstalledTray $expectedExe '--open' {
            if ($handoff.ReadyChecks -lt 2) { $resident } else { $other }
        } $launch { $handoff.ReadyChecks++; $true } 1000 } '宿主持续运行' 'Replacement during the final HostReady probe fails verification'
        $handoff.Process=New-TestProcess 21 $false 0
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $resident } $launch { $true } 350 } '未确认安装目录' 'Live forwarder cannot borrow HostReady from a different PID'
        $handoff.Process=New-TestProcess 21 $false 4
        $clock=[Diagnostics.Stopwatch]::StartNew()
        Expect-Failure { Start-InstalledTray $expectedExe '--open' {
            if ($clock.ElapsedMilliseconds -ge 1000) { $handoff.Process.HasExited=$true }
            $resident
        } $launch { $clock.ElapsedMilliseconds -ge 2000 } } '退出码 4' 'Forwarder timeout wins over a host becoming ready after two seconds'
        Check $handoff.Process.Disposed 'Failed forwarding releases the launch handle'
        $handoff.Process=New-TestProcess 21 $true 3
        Expect-Failure { Start-InstalledTray $expectedExe '--open' {} $launch { $false } } '退出码 3' 'Failed tray start without host fails immediately'
        $handoff.Process=New-TestProcess 20 $false 0
        $handoff.Reads=0
        Start-InstalledTray $expectedExe '--open' { $handoff.Reads++; if ($handoff.Reads -gt 1) { $resident } } $launch { $true }
        Check $handoff.Process.Disposed 'Resident tray is the same launched process and becomes ready'
        $handoff.Process=New-TestProcess 21 $true 0
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $resident } $launch { $false } 5 } '未确认安装目录' 'A tray without HostReady cannot confirm the launch'
        Expect-Failure { Start-InstalledTray $expectedExe '--open' { $resident.Id++; $resident } $launch { $true } 350 } '未确认安装目录' 'A changing PID cannot confirm tray residency'

        foreach ($exe in 'MechrevoTray.exe','MechrevoControl.exe') {
            $processes=@(foreach ($folder in $sourceDir,$target) {
                $p=[pscustomobject]@{ Id=99; SessionId=-1; Handle=1; HasExited=$false; MainModule=@{ FileName="$folder\$exe" }; Closed=$false; Killed=$false }
                $p | Add-Member ScriptMethod CloseMainWindow { $this.Closed=$true }
                $p | Add-Member ScriptMethod WaitForExit { param($timeout) $this.Killed }
                $p | Add-Member ScriptMethod Kill { $this.Killed=$true }
                $p | Add-Member ScriptMethod Dispose {}
                $p
            })
            $expectedName=[IO.Path]::GetFileNameWithoutExtension($exe)
            Expect-Failure { Stop-InstalledFrontend "$target\$exe" { $processes } -VerifyOnly } '仍在运行' 'Verification detects an installed process in another session without killing it'
            Stop-InstalledFrontend "$target\$exe" { param($name) if ($name -cne $expectedName) { throw 'Incorrect process name' }; $processes }
            Check (!$processes[0].Closed -and !$processes[0].Killed -and $processes[1].Closed -and $processes[1].Killed) "Administrator fallback only closes the installed $exe"
        }
        $custom='Private.'+[guid]::NewGuid().ToString('N')
        $line='"C:\Some Path\App.exe" --pipe='+$custom
        $names=[Mechrevo.Installer.Desktop]::ExitEvents($false,$line)
        Check ($names.Count -eq 2 -and $names[0] -ceq "Local\MechrevoControl.Frontend.Exit.LivePipe_$($custom.ToLowerInvariant())" -and
            $names[1] -ceq "Local\MechrevoControl.Frontend.Exit.Live_$($custom.Replace('.','_'))") 'Custom pipe supports current and legacy WPF exit suffixes'
        $trayNames=[Mechrevo.Installer.Desktop]::ExitEvents($true,$line)
        Check ($trayNames[0] -ceq "Local\MechrevoControl.Tray.Exit.$($custom.ToLowerInvariant())") 'Custom tray exit uses lowercase pipe with dots'
        foreach ($name in ($names + $trayNames)) {
            $evt=[Threading.EventWaitHandle]::new($false,'AutoReset',$name)
            try {
                Send-SessionExit $name
                Check ($evt.WaitOne(0)) "Signal private event $name"
            } finally { $evt.Dispose() }
        }
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,'app.exe --demo')[0] -ceq 'Local\MechrevoControl.Frontend.Exit.Demo') 'Preserve legacy demo exit'
        $renderer='"C:\Some Path\MechrevoControl.exe" --render-osd 144 3 2 "键盘背光" "高亮"'
        $rendererEvents=[Mechrevo.Installer.Desktop]::ExitEvents($false,$renderer)
        Check ($null -ne $rendererEvents -and $rendererEvents.Count -eq 0) 'The offscreen OSD renderer owns no frontend exit event'
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,'app.exe --demo --render-osd')[0] -ceq 'Local\MechrevoControl.Frontend.Exit.Demo') 'Only a leading renderer option bypasses normal instance selection'
        foreach ($arg in '--RENDER-OSD','--render-osd-extra','--render-osd=96') {
            Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,"app.exe $arg")[0] -ceq $windowExit) "The private renderer selector is exact and case-sensitive ($arg)"
        }
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($true,$renderer)[0] -ceq $trayExit) 'The renderer option is exclusive to the frontend'
        foreach ($line in $null,'','  ') {
            Check ($null -eq [Mechrevo.Installer.Desktop]::ExitEvents($false,$line) -and
                $null -eq [Mechrevo.Installer.Desktop]::ExitEvents($true,$line)) 'Unreadable or blank command lines do not imply production'
        }
        $line='app.exe --allow-elevated'
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,$line,[version]'1.0.0')[0] -ceq $windowExit) '1.0.0 --allow-elevated uses Live'
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,$line,[version]'1.1.0')[0] -ceq 'Local\MechrevoControl.Frontend.Exit.Diagnostic_mechrevo.control.v1') '1.1.0 --allow-elevated uses Diagnostic'
        Check ($null -eq [Mechrevo.Installer.Desktop]::ExitEvents($false,$line)) 'Unknown diagnostic file version never sends a guessed event'
        Check ([Mechrevo.Installer.Desktop]::ExitEvents($false,'app.exe --pipe=Mechrevo_Control_v1') -cnotcontains $windowExit) 'Flattened custom pipe does not target production'
    }
    $wrapperDir=Join-Path $sandbox '卸载 & wrapper!'
    [void][IO.Directory]::CreateDirectory($wrapperDir)
    foreach ($name in 'Setup','Uninstall') {
        Copy-Item -LiteralPath "$PSScriptRoot\$name.cmd" -Destination $wrapperDir
        [IO.File]::WriteAllText("$wrapperDir\$name.ps1",'exit 29')
        foreach ($arg in @('',' -Unattended',' "a&b"',' ""')) {
            $line='/d /v:off /s /c ""{0}\{1}.cmd"{2}"' -f $wrapperDir,$name,$arg
            $cmd=Start-Process -FilePath $env:ComSpec -ArgumentList $line -WorkingDirectory $wrapperDir -WindowStyle Hidden -Wait -PassThru
            $expected=if ($arg) { 2 } else { 29 }
            Check ($cmd.ExitCode -eq $expected) "$name wrapper arguments [$arg] exit $($cmd.ExitCode) expected $expected"
        }
    }

    $ps51=Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    & $ps51 -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\Test-Syntax.ps1" -Root $repo
    Check ($LASTEXITCODE -eq 0) 'Windows PowerShell 5.1 parses all repository and packaged scripts, including all four tray scripts'
    foreach ($file in Get-ChildItem -LiteralPath $repo -Recurse -File -Filter '*.cmd') {
        if ([IO.File]::ReadAllText($file.FullName) -match '(?<!\r)\n|\r(?!\n)') { throw "Invalid CMD line endings: $file" }
    }
    Check $true 'All CMD wrappers have CRLF line endings'
    Write-Output "Installer tests: $passed passed, 0 failed"
} finally {
    $resolved = [IO.Path]::GetFullPath($sandbox)
    if ([IO.Path]::GetDirectoryName($resolved) -ne $tempRoot -or [IO.Path]::GetFileName($resolved) -notmatch '^MechrevoControl-test-[a-f0-9]{32}$') { throw 'Invalid sandbox cleanup path' }
    if ([IO.Directory]::Exists($resolved)) { Remove-Item -LiteralPath $resolved -Recurse -Force }
}
