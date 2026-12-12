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
    Check (@(Get-ChildItem -LiteralPath $sandbox -Force | Where-Object Name -match '\.(stage|rollback)-').Count -eq 0) 'No staging or rollback directories remain'
}
function Invoke-Fault($Step) {
    if ($state.Fault -eq $Step) {
        $state.Fault = ''
        throw "Injected $Step"
    }
}

# Construct every adapter here. There is no fallback to a Windows adapter.
$state = @{ Mode='Auto'; Policy='original'; Version='1.0.0'; Smooth=$false; Requests=@(); BadFile=''; Dependent=$false; Admin=$false; Cmd=$null; Arp=$null; Running=$false; Fault=''; Starts=0; Creates=0
    Stops=0; Deletes=0; Closes=0; Launches=0; Elevations=0; Run=$null; UserWrites=0; Common=$false }
$mock = @{
    IsAdmin = { $state.Admin }
    Transaction = { param($action) & $action }
    Store=(Join-Path $sandbox 'store')
    LoadNative={ param($dir) Assert-TestTarget $dir }
    PinStore={ param($path) Assert-TestTarget $path; [IO.File]::Open("$path\installer.lock",'OpenOrCreate','ReadWrite','None') }
    OpenFile={ param($path,$readable,$mode) Assert-TestTarget $path; [IO.File]::Open($path,$mode,'ReadWrite','None') }
    CheckBoundary={ param($dir) Assert-TestTarget $dir }
    RunUninstaller={ param($tx) if (![IO.File]::Exists("$($tx.runnerDir)\Uninstall.ps1")) { throw 'Missing protected runner' }; Complete-Uninstall $tx $mock }
    CheckPermissions = { param($dir) Assert-TestTarget $dir; if ($dir -eq $state.BadFile) { throw 'untrusted ACL' } }
    ServiceState={ [pscustomobject]@{ State=$(if ($state.Running) {'Running'} else {'Stopped'}); StartMode=$state.Mode; Recovery='original' } }
    WaitAbsent={ if ($state.Cmd) { throw 'still registered' } }
    CheckDependents={ if ($state.Dependent) { throw 'active dependent' } }
    ClearRecovery={ $state.Policy='cleared' }
    RestoreService={ param($old,$restartOld) if ($old.State -eq 'Running' -and !$state.Running -and !$restartOld) { throw 'Unrequested restart' }; $state.Policy=$old.Recovery; if (!$state.Running -and $old.State -eq 'Running') { $state.Starts++ }; $state.Running=$old.State -eq 'Running'; $state.Mode=$old.StartMode }
    RestoreArp={ param($old) if ($old -and $state.Policy -ne 'original') { throw 'ARP restored before SCM' }; $state.Arp=$old }
    Request={ param($disable) if ($state.Admin) { throw 'elevated IPC' }; $state.Requests+=@($disable); if ($disable) { $state.Smooth=$false }; @{ dailySmooth=$state.Smooth; serviceVersion=$state.Version } }
    ProtectFile = { param($path) Assert-TestTarget $path; Invoke-Fault 'permissions' }
    ReadService = { $state.Cmd }
    ReadArp = { $state.Arp }
    WriteArp = { param($values) $state.Arp = $values; Invoke-Fault 'arp' }
    CloseFrontend = { param($exe) Assert-TestTarget $exe; $state.Closes++ }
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
    CommonLinks = { param($dir,$menu,$desktop) $state.Common=$menu -or $desktop }
    UserLinks = {
        param($dir,$menu,$desktop)
        if ($state.Admin) { throw 'Elevated profile write' }
        $state.UserWrites++
        if ($menu) { [IO.File]::WriteAllText($menuLink,$dir) } else { [IO.File]::Delete($menuLink) }
        if ($desktop) { [IO.File]::WriteAllText($deskLink,$dir) } else { [IO.File]::Delete($deskLink) }
    }
    Startup = { param($cmd) if ($state.Admin) { throw 'Elevated Run write' }; $state.Run=$cmd }
    RemoveSettings = { [IO.File]::Delete($settings) }
    Launch = { param($exe) if ($state.Admin -or ![IO.File]::Exists($exe)) { throw 'Bad launch' }; $state.Launches++ }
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
        try { Uninstall-User $dir $mock -RemoveUserData:$remove }
        finally { $state.Admin=$true }
    }
}

try {
    [void][IO.Directory]::CreateDirectory((Join-Path $sourceDir 'backend-tools'))
    [void][IO.Directory]::CreateDirectory($profileDir)
    [void][IO.Directory]::CreateDirectory($mock.Store)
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
    Check ($arp.DisplayName -ceq '机械革命控制台' -and $arp.DisplayVersion -ceq '1.0.0' -and $arp.Publisher -ceq 'Mechrevo-Control') 'ARP identity'
    Check ($arp.InstallLocation -eq $target -and $arp.DisplayIcon -eq "$target\MechrevoControl.exe") 'ARP paths'
    Check ($arp.NoModify -is [int] -and $arp.NoModify -eq 1 -and $arp.NoRepair -eq 1 -and $arp.EstimatedSize -is [int] -and $arp.EstimatedSize -gt 0) 'ARP DWORD flags and size in KiB'
    Check ($arp.UninstallString.EndsWith(('-File "{0}\Uninstall.ps1" -InstallDir "{0}"' -f $target)) -and $arp.QuietUninstallString -ceq ($arp.UninstallString + ' -Unattended')) 'Interactive and quiet ARP commands quote paths'
    Check ([IO.File]::Exists($menuLink) -and [IO.File]::Exists($deskLink) -and $state.Launches -eq 1) 'Normal-user shortcuts and launch follow machine success'
    Check ($state.Run -ceq ('"{0}\MechrevoControl.exe" --minimized' -f $target)) 'Normal-user Run command is quoted and minimized'
    Install-User $target $mock -NoDesktopShortcut -NoLaunch
    Check ([IO.File]::Exists($menuLink) -and ![IO.File]::Exists($deskLink) -and $state.Launches -eq 1) 'Desktop shortcut can be disabled independently'
    Install-User $target $mock -NoShortcuts -NoLaunch -NoStartup
    Check (![IO.File]::Exists($menuLink) -and !$state.Run -and $state.Launches -eq 1) 'NoShortcuts, NoStartup and NoLaunch honored'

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
    Set-TestPayload 'new'
    foreach ($fault in 'publish','start','arp') {
        $state.Fault=$fault
        $starts=$state.Starts
        Expect-Failure { Install-Machine $sourceDir $target $mock } "Injected $fault" "Upgrade rolls back after $fault failure"
        Check ([IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq 'old/backend-tools\MechrevoCheck.exe' -and [IO.File]::ReadAllText("$target\MechrevoControl.exe") -eq 'old/MechrevoControl.exe') 'Both previous binaries restored'
        $expectedStarts = if ($fault -in @('arp','cleanup')) { $starts+2 } else { $starts+1 }
        Check ($state.Running -and $state.Starts -eq $expectedStarts -and $state.Cmd -ceq $validCommand -and [object]::ReferenceEquals($state.Arp,$arp)) 'Previous service restarted and registration restored'
        Assert-NoDebris
    }
    $state.Admin=$true
    $writes=$state.UserWrites
    Invoke-SetupStages $sourceDir $target $mock
    Check ($state.Common -and $state.UserWrites -eq $writes -and !$state.Run -and $state.Launches -eq 1) 'Administrator shortcut launch only creates common links'
    Expect-Failure { Install-User $target $mock } '普通用户权限' 'No elevated frontend or HKCU setup'
    $state.Admin=$false
    Check ($state.Running -and $state.Creates -eq 1 -and [IO.File]::ReadAllText("$target\MechrevoControl.exe") -eq 'new/MechrevoControl.exe') 'Upgrade reuses service and publishes new frontend'
    Assert-NoDebris

    foreach ($removeData in @($false,$true)) {
        if ($removeData) { Install-Machine $sourceDir $target $mock }
        Install-User $target $mock -NoLaunch
        [IO.File]::WriteAllText($settings,'preferences')
        $state.Admin=$removeData
        Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock -RemoveUserData:$removeData
        $state.Admin=$false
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

    # Actual historical shape: only the root service EXE, no ARP or frontend.
    [void][IO.Directory]::CreateDirectory($target)
    [IO.File]::WriteAllText("$target\MechrevoCheck.exe",'0.3.1')
    $state.Cmd=$validCommand
    $state.Running=$true
    $state.Fault='start'
    Expect-Failure { Install-Machine $sourceDir $target $mock } 'Injected start' 'Legacy rollback'
    Check ($state.Running -and !$state.Arp -and @(Get-ChildItem -LiteralPath $target).Count -eq 1 -and [IO.File]::ReadAllText("$target\MechrevoCheck.exe") -eq '0.3.1') 'Exact legacy layout restored'
    Install-Machine $sourceDir $target $mock
    Check ($state.Cmd -ceq $validCommand -and $state.Arp.DisplayVersion -eq '1.0.0') 'Legacy service upgrades in place'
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
    Recover-Transaction $mock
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
    Check ($state.Running -and $state.Arp.DisplayVersion -eq '1.0.0' -and !(Test-Path "$($mock.Store)\tx.json")) 'Backup reclamation failure preserves committed upgrade'
    Invoke-MachineTransaction -Ops $mock {}
    Assert-NoDebris
    $state.Fault='delete'
    Expect-Failure { Uninstall-Machine $target $mock } 'Injected delete' 'Pending SCM deletion keeps retry entry'
    Check ($state.Arp.UninstallString -match 'uninstall-runner-' -and (Test-Path "$($mock.Store)\tx.json")) 'External runner and uninstall journal survive failed removal'
    $state.Admin=$true
    $cleanupCount=$state.UserWrites
    Invoke-UninstallStages "$target\Uninstall.ps1" $target $mock
    Check ($state.UserWrites -eq ($cleanupCount+1)) 'Elevated ARP retry performs user cleanup through surviving runner'
    $state.Admin=$false
    Check (!$state.Arp -and !$state.Cmd -and ![IO.Directory]::Exists($target)) 'Uninstall retry completes'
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
    Check (!(Test-OwnedShortcut "$sourceDir\MechrevoControl.exe" $target) -and (Test-OwnedShortcut "$target\MechrevoControl.exe" $target)) 'Link cleanup checks exact target'
    Check (!(Test-OwnedStartup ('"{0}\MechrevoControl.exe" --minimized' -f $sourceDir) $target) -and (Test-OwnedStartup ('"{0}\MechrevoControl.exe" --minimized' -f $target) $target)) 'Run cleanup preserves portable command'
    $state.Smooth=$true
    $state.Requests=@()
    Restore-DailySmooth $mock
    Check (!$state.Smooth -and ($state.Requests -join ',') -eq 'False,True,False') 'Daily smooth restoration reads, disables once and confirms'
    $state.Version='0.9.0'
    Expect-Failure { Invoke-SetupStages $sourceDir $target $mock -NoLaunch } 'serviceVersion' 'Interactive health probe rejects wrong version'
    $state.Version='1.0.0'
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
    Set-InstallerArpFields $key @{ DisplayVersion='1.0.0'; NoRepair=1 }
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
    foreach ($i in 1..3) {
        $from += "$sandbox\candidate-$i"; $to += "$sandbox\release-$i"
        [IO.File]::WriteAllText($to[-1],'old')
        if ($i -ne 3) { [IO.File]::WriteAllText($from[-1],'new') }
    }
    Expect-Failure { [ReleaseFiles]::Publish($from,$to) } '.+' 'A third replacement failure aborts the filesystem transaction'
    Check ((@($to | Where-Object { [IO.File]::ReadAllText($_) -eq 'old' }).Count -eq 3) -and [IO.File]::Exists($from[0])) 'All three previous packages and staged candidates survive rollback'
    [IO.File]::WriteAllText($from[2],'new')
    [ReleaseFiles]::Publish($from,$to)
    Check (@($to | Where-Object { [IO.File]::ReadAllText($_) -eq 'new' }).Count -eq 3) 'A successful transaction publishes the complete set'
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
        $fixtureOps.PinStore=(New-WindowsOperations).PinStore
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
            Check ($state.Running -and $state.Creates -eq $creates -and $state.Arp.DisplayVersion -eq '1.0.0') "Upgrade 0.6.0 with $case legacy store in place"
            $acl=Get-Acl -LiteralPath $store
            Check (Test-StoreProtection $acl $protected) "Hardened $case store owner and exact protected DACL"
            Assert-ProtectedLocation "$store\stage-test" $readFixtureAcl
            Assert-ProtectedLocation "$store\installer.lock" $readFixtureAcl
            Check $true 'Protected children pass below a ProgramData ancestor granting Users 0x116'
            if ($case -in 'backup','interrupted','locked') {
                Assert-ProtectedLocation $backupPath $readFixtureAcl
                Check ((Test-StoreProtection (Get-Acl -LiteralPath $backupPath) $protected.Replace(';OICI;',';;')) -and [IO.File]::ReadAllText($backupPath) -ceq 'old power settings') 'Backup is independently protected with original contents'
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
    $handoff = @{ Other=$true; Launches=0; Installed=$false; Suffix='' }
    $expectedExe="$target\MechrevoControl.exe"
    $readApps={
        if ($handoff.Other) { [pscustomobject]@{ Path="$sourceDir\MechrevoControl.exe"; Suffix='Demo' } }
        if ($handoff.Installed) { [pscustomobject]@{ Path=$expectedExe; Suffix='Live_Mechrevo_Control_v1' } }
    }
    Start-InstalledFrontend $expectedExe $readApps { param($suffix) $handoff.Suffix=$suffix; $handoff.Other=$false } { $handoff.Launches++; $handoff.Installed=$true }
    Check ($handoff.Suffix -eq 'Demo' -and $handoff.Launches -eq 1) 'Only the displaced instance receives its matching exit signal'
    $handoff.Other=$true
    Expect-Failure { Start-InstalledFrontend $expectedExe $readApps {} { $handoff.Launches++ } 5 } '托盘退出旧版' 'Legacy portable instance with no exit event prompts user'
    Check ($handoff.Launches -eq 1) 'No new process launched while old mutex is held'
    Start-InstalledFrontend $expectedExe $readApps {} { $handoff.Launches++ } 5 { $handoff.Other=$false; return $true }
    Check ($handoff.Launches -eq 2) 'Interactive handoff resumes and verifies the installed process after manual tray exit'
    Expect-Failure { Start-InstalledFrontend $expectedExe {} {} {} 5 } '未确认安装目录' 'Launch requires confirmation of installed live process'
    Check ([Mechrevo.Installer.Desktop]::InstanceSuffix('"C:\Some Path\MechrevoControl.exe" --pipe=Private.test') -eq 'Live_Private_test') 'Private pipe suffix matches frontend mutex naming'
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
    Check ($LASTEXITCODE -eq 0) 'Windows PowerShell 5.1 parses build, installer and packaged scripts; only the two declared PS7 research scripts excluded'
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
