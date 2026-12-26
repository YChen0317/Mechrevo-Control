#Requires -Version 5.1
# CI-only machine test. Both desktop processes run as read-only observers.
[CmdletBinding()]
param([ValidateSet('0.6.0','1.0.0','1.1.0')][string]$LegacyVersion = '1.1.0')
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -cne 'true' -or $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or
    $env:RUNNER_OS -cne 'Windows' -or ![Environment]::Is64BitProcess -or
    (Get-CimInstance Win32_OperatingSystem).ProductType -ne 3) {
    throw 'The upgrade test requires a disposable GitHub-hosted Windows Server image.'
}
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
try {
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    if (!$principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'Hosted administrator required' }
    $canConnect = $principal.IsInRole([Security.Principal.SecurityIdentifier]::new('S-1-5-4'))
} finally { $identity.Dispose() }
$target = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'MechrevoControl'
$storePath = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'MechrevoControl'
$arpPath = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\MechrevoControl'
function Get-ProductService {
    Get-CimInstance Win32_Service -Filter "Name='MechrevoControl'"
}
function Assert-CleanMachine {
    if ((Get-ProductService) -or (Test-Path -LiteralPath $arpPath) -or (Test-Path -LiteralPath $target) -or
        (Get-CimInstance Win32_Process -Filter "Name='MechrevoCheck.exe' OR Name='MechrevoTray.exe' OR Name='MechrevoControl.exe'")) {
        throw 'Expected no product registration, installed directory, service or process'
    }
}
Assert-CleanMachine
if (Test-Path -LiteralPath $storePath) { throw 'Refusing an existing product data directory' }

$repo = [IO.Path]::GetDirectoryName($PSScriptRoot)
$approved = @{
    '0.6.0' = 'CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706'
    '1.0.0' = '55D7F2F7F8D52E596ACE46B9A837139AFA9EE9879FA10F062376FFA24339996E'
    '1.1.0' = '5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC'
}
$oldZip = if ($LegacyVersion -eq '0.6.0') {
    "$repo\backend\dist\Mechrevo-0.6.0.zip"
} else {
    "$repo\dist\MechrevoControl-$LegacyVersion.zip"
}
if ((Get-FileHash -LiteralPath $oldZip).Hash -cne $approved[$LegacyVersion]) {
    throw "The archived installer is not the approved $LegacyVersion package"
}
& "$PSScriptRoot\Verify-Packages.ps1" -Root $repo
$stageBase = Join-Path $env:RUNNER_TEMP ('hosted-upgrade-' + [guid]::NewGuid().ToString('N'))
$legacyDir = Join-Path $stageBase 'legacy'
$candidateDir = Join-Path $stageBase 'candidate'
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($oldZip,$legacyDir)
[IO.Compression.ZipFile]::ExtractToDirectory("$repo\dist\MechrevoControl-2.0.1.zip",$candidateDir)
. "$candidateDir\InstallerCore.ps1"
Import-InstallerNative $candidateDir

function Assert-NoProfileEntries {
    if (Test-Path -LiteralPath $RunKey) {
        $reg = Get-Item -LiteralPath $RunKey
        try {
            if ($reg.GetValueNames() -contains 'MechrevoControl') { throw 'Unexpected per-user startup entry' }
        } finally { $reg.Dispose() }
    }
    foreach ($folder in 'Programs','DesktopDirectory','CommonPrograms','CommonDesktopDirectory') {
        $location = [Environment]::GetFolderPath($folder)
        if ($location -and (Test-Path -LiteralPath (Join-Path $location "$ProductName.lnk"))) {
            throw "Unexpected product shortcut in $folder"
        }
    }
}

function Install-HostedPackage($Package) {
    & "$PSHOME\powershell.exe" -NonInteractive -NoProfile -ExecutionPolicy Bypass -File "$Package\Setup.ps1" `
        -Unattended -NoShortcuts -NoDesktopShortcut -NoStartup -NoLaunch
    if ($LASTEXITCODE) { throw "Hosted Setup.ps1 failed ($LASTEXITCODE)" }
}
function Assert-InstalledPackage($Package,$Version) {
    $product = Get-ProductService
    if ($product.State -cne 'Running' -or $product.ProcessId -le 0 -or $product.StartMode -cne 'Auto' -or
        $product.StartName -ne 'LocalSystem' -or $product.PathName -ne (Get-ServiceCommand $target)) { throw "SCM mismatch for $Version" }
    if ($Version -eq '0.6.0') {
        if (Test-Path -LiteralPath $arpPath) { throw 'Unexpected standalone service ARP entry' }
        $hashes = @{ 'MechrevoCheck.exe' = (Get-FileHash -LiteralPath "$Package\MechrevoCheck.exe").Hash }
    } else {
        $entry = Get-ItemProperty -LiteralPath $arpPath
        if ($entry.DisplayVersion -cne $Version -or $entry.InstallLocation -ne $target -or
            $entry.DisplayIcon -ne "$target\MechrevoControl.exe") { throw "ARP mismatch for $Version" }
        $hashes = Import-PowerShellDataFile -LiteralPath "$Package\PayloadManifest.psd1"
        $expected = if ($Version -eq '1.0.0') { 14 } else { 15 }
        if ($hashes.Count -ne $expected) { throw "Expected $expected manifest entries" }
        $hashes['MechrevoCheck.exe'] = $hashes['backend-tools\MechrevoCheck.exe']
    }
    if (@(Get-ChildItem -LiteralPath $target -Recurse -File -Force).Count -ne $hashes.Count) { throw 'Unexpected installed file count' }
    foreach ($item in $hashes.Keys) { Assert-PayloadDigest (Join-Path $target $item) $item $hashes }
    if ((Test-Path -LiteralPath "$storePath\tx.json") -or (Test-Path -LiteralPath "$storePath\daily-smooth-backup.json")) {
        throw 'Unexpected transaction journal or power backup'
    }
    Assert-NoProfileEntries
    Write-Host "Verified installed $Version, all $($hashes.Count) file digests, running SCM process and ARP state."
}
function Read-HostedSnapshot {
    $json = [Mechrevo.Installer.Transport]::Request('Mechrevo.Control.v1',$false,12000)
    $row = ConvertFrom-Json $json
    if ($row.serviceVersion -cne '2.0.1' -or !$row.instanceId -or $row.revision -lt 1 -or
        $row.dailySmooth -ne $false -or $row.policy -cne 'manual') {
        throw 'Unexpected first snapshot on the hosted server'
    }
    $row.instanceId
}

function Test-ExitEndpoint($Name) {
    try { $event = [Threading.EventWaitHandle]::OpenExisting($Name,[Security.AccessControl.EventWaitHandleRights]::Modify) }
    catch [Threading.WaitHandleCannotBeOpenedException] { return $false }
    $event.Dispose()
    return $true
}

function Test-DesktopHandoff($Version,[scriptblock]$Action) {
    # The private name isolates both processes from the production service.
    # --allow-elevated disables writes and prevents the tray opening any EXE.
    $key = 'hosted.' + [guid]::NewGuid().ToString('N')
    $exitNames = @("Local\MechrevoControl.Tray.Exit.$key","Local\MechrevoControl.Frontend.Exit.DemoDiagnostic_$key")
    $children = @()
    try {
        foreach ($exe in 'MechrevoTray.exe','MechrevoControl.exe') {
            $preview = if ($exe -eq 'MechrevoTray.exe') { '--demo-osd' } else { '--demo' }
            $child = Start-Process -FilePath "$target\$exe" -WorkingDirectory $target -PassThru `
                -ArgumentList @('--allow-elevated',"--pipe=$key",$preview)
            $children += $child
            [void]$child.Handle
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        do {
            foreach ($child in $children) {
                $child.Refresh()
                if ($child.HasExited) { throw "Early exit from a $Version observer ($($child.ExitCode))" }
            }
            if ($children[1].MainWindowHandle -ne [IntPtr]::Zero -and
                (Test-ExitEndpoint $exitNames[0]) -and (Test-ExitEndpoint $exitNames[1])) { break }
            if ($clock.Elapsed.TotalSeconds -ge 20) { throw "No $Version window or exit endpoint" }
            Start-Sleep -Milliseconds 100
        } while ($true)
        if ($Version -eq '2.0.1') {
            $samples = @(& "$repo\analysis\Measure-Native.ps1" -Phase Open -Samples 1)
            $expected = @{ Service=(Get-ProductService).ProcessId; Tray=$children[0].Id; Window=$children[1].Id }
            foreach ($component in $expected.Keys) {
                $sample = @($samples | Where-Object { $_.Component -ceq $component -and $_.ProcessId -eq $expected[$component] })
                if ($sample.Count -ne 1 -or $sample[0].Status -cne 'Running') { throw "Could not sample $component" }
                Write-Host ('Hosted Windows Server diagnostic only (not Dove4): ' + ($sample[0] | ConvertTo-Json -Compress))
            }
        }
        & $Action
        foreach ($child in $children) {
            if (!$child.WaitForExit(5000) -or $child.ExitCode -ne 0) { throw "Unclean $Version exit for PID $($child.Id)" }
        }
        foreach ($name in $exitNames) {
            if (Test-ExitEndpoint $name) { throw "Exit endpoint was retained: $name" }
        }
        Write-Host "Verified $Version tray and visible window exited normally during machine handoff."
    } finally {
        for ($i=0; $i -lt $children.Count; $i++) {
            if (!$children[$i].HasExited) { Send-SessionExit $exitNames[$i] }
            $children[$i].Dispose()
        }
    }
}

Assert-NoProfileEntries
if ($LegacyVersion -eq '0.6.0') {
    # Reproduce the standalone Install.cmd without its interactive pause.
    # Explicit Administrators ownership keeps the legacy file protected
    # even when the hosted machine uses a non-default owner for new files.
    New-ProtectedDirectory $target
    Copy-InstallerFile "$legacyDir\MechrevoCheck.exe" "$target\MechrevoCheck.exe" (New-WindowsOperations) $true
    New-Service -Name MechrevoControl -BinaryPathName (Get-ServiceCommand $target) -StartupType Automatic | Out-Null
    Start-Service -Name MechrevoControl
} else {
    Install-HostedPackage $legacyDir
}
Assert-InstalledPackage $legacyDir $LegacyVersion
$recovery = [Mechrevo.Installer.Recovery]::Capture()
$controller = Get-Service -Name MechrevoControl -ErrorAction Stop
try {
    # Windows cannot delete and re-create this registration while it is open.
    $registration = $controller.ServiceHandle
    try {
        # Inject exactly one failure after the new service has started. Keep
        # the installed files and the published ZIPs completely unmodified.
        $ops = New-WindowsOperations
        $ops.ManifestHash = (Get-FileHash -LiteralPath "$candidateDir\PayloadManifest.psd1").Hash
        $ops.WriteArp = {
            if ((Get-ProductService).State -cne 'Running' -or
                [Diagnostics.FileVersionInfo]::GetVersionInfo("$target\MechrevoCheck.exe").FileVersion -cne '2.0.1') {
                throw 'The new service did not start before the rollback test'
            }
            throw 'CI injected ARP failure'
        }
        try {
            Invoke-MachineTransaction -Ops $ops { Install-Machine $candidateDir $target $ops }
            throw 'ARP injection did not fire'
        } catch {
            if ($_.Exception.Message -cne 'CI injected ARP failure') { throw }
        }
        Assert-InstalledPackage $legacyDir $LegacyVersion
        if ([Mechrevo.Installer.Recovery]::Capture() -cne $recovery) { throw 'Recovery actions changed during rollback' }
        Write-Host 'Verified rollback after the native service had started.'
        if ($LegacyVersion -eq '1.1.0') {
            Test-DesktopHandoff $LegacyVersion { Install-HostedPackage $candidateDir }
        } else {
            Install-HostedPackage $candidateDir
        }
        Assert-InstalledPackage $candidateDir '2.0.1'
        if ($registration.IsInvalid -or $registration.IsClosed -or
            [Mechrevo.Installer.Recovery]::Capture() -cne $recovery) { throw 'The upgrade did not preserve the service' }
        Write-Host "Verified $LegacyVersion to 2.0.1 in-place upgrade with the same service and recovery policy."
    } finally { if ($registration) { $registration.Dispose() } }

    # Exercise the production ACL unchanged. A non-interactive runner must
    # be denied; never use a relaxed ACL or a privileged test-only RPC.
    $pending = [IO.Pipes.NamedPipeClientStream]::new('.', 'Mechrevo.Control.v1',
        [IO.Pipes.PipeAccessRights]0x0012019B,[IO.Pipes.PipeOptions]::Asynchronous,
        [Security.Principal.TokenImpersonationLevel]::Identification,[IO.HandleInheritability]::None)
    try {
        if ($canConnect) {
            $before = Read-HostedSnapshot
            $pending.Connect(5000)
            Write-Host 'Verified interactive production getSnapshot. Holding an idle reader through STOP.'
        } else {
            try {
                $pending.Connect(5000)
                throw 'Unexpected access to the production pipe without InteractiveSid'
            } catch [UnauthorizedAccessException] {
                Write-Host 'Verified non-interactive access denied by the production ACL.'
            }
        }
        $controller.Refresh()
        $controller.Stop()
        $controller.WaitForStatus('Stopped',[TimeSpan]::FromSeconds(20))
    } finally { $pending.Dispose() }
    $controller.Start()
    $controller.WaitForStatus('Running',[TimeSpan]::FromSeconds(20))
    if ($canConnect -and (Read-HostedSnapshot) -eq $before) { throw 'Restart did not change the service instance' }
    Assert-InstalledPackage $candidateDir '2.0.1'
    Write-Host 'Verified native SCM stop and restart.'
} finally { $controller.Dispose() }

Test-DesktopHandoff '2.0.1' {
    $lua = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' -Name EnableLUA).EnableLUA
    Write-Host "Hosted server policy EnableLUA=$lua"
    $notice = @(& "$PSHOME\powershell.exe" -NonInteractive -NoProfile -ExecutionPolicy Bypass -File "$target\Uninstall.ps1" -Unattended)
    $notice | Out-Host
    if ($LASTEXITCODE) { throw "Hosted Uninstall.ps1 failed ($LASTEXITCODE)" }
    $output = ($notice -join '') -replace '\s',''
    if ($output.Contains('[UserCleanupStage]')) {
        if (!$output.Contains('[UserCleanupStage25]')) { throw 'Unexpected desktop cleanup failure' }
        Write-Host 'The desktop token was elevated. Verified that installer policy rejected profile changes.'
    }
}
Assert-CleanMachine
Assert-NoProfileEntries
if ((Test-Path -LiteralPath "$storePath\tx.json") -or (Test-Path -LiteralPath "$storePath\daily-smooth-backup.json")) {
    throw 'Unexpected uninstall journal or power backup'
}
Write-Host 'Verified hosted uninstall, no registered service, process, install tree or ARP entry.'
