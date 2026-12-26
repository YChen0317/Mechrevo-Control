#Requires -Version 5.1
# CI-only machine test. Both desktop processes run as read-only observers.
[CmdletBinding()]
param()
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
$oldZip = "$repo\dist\MechrevoControl-1.1.0.zip"
if ((Get-FileHash -LiteralPath $oldZip).Hash -cne '5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC') {
    throw 'The archived installer is not the approved 1.1.0 package'
}
& "$PSScriptRoot\Verify-Packages.ps1" -Root $repo
$candidateVersion = '2.1.0'
$stageBase = Join-Path $env:RUNNER_TEMP ('hosted-upgrade-' + [guid]::NewGuid().ToString('N'))
$legacyDir = Join-Path $stageBase 'legacy'
$candidateDir = Join-Path $stageBase 'candidate'
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($oldZip,$legacyDir)
# Only the rollback test and the independent manifest checks use the expanded ZIP.
[IO.Compression.ZipFile]::ExtractToDirectory("$repo\dist\MechrevoControl-$candidateVersion.zip",$candidateDir)
. "$candidateDir\InstallerCore.ps1"
if ($InstallerVersion -cne $candidateVersion) { throw 'Unexpected candidate installer version' }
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

function Install-LegacyPackage {
    & "$PSHOME\powershell.exe" -NonInteractive -NoProfile -ExecutionPolicy Bypass -File "$legacyDir\Setup.ps1" `
        -Unattended -NoShortcuts -NoDesktopShortcut -NoStartup -NoLaunch
    if ($LASTEXITCODE) { throw "Hosted Setup.ps1 failed ($LASTEXITCODE)" }
}
function Install-StandaloneBundle {
    # Simulate a download into an otherwise empty folder. No sibling ZIP or scripts.
    $folder = Join-Path $stageBase 'Single file setup'
    [void][IO.Directory]::CreateDirectory($folder)
    $name = "MechrevoControl-Setup-$candidateVersion.exe"
    $source = Join-Path "$repo\dist" $name
    $bundle = Join-Path $folder $name
    [IO.File]::Copy($source,$bundle)
    if ((Get-FileHash -LiteralPath $bundle).Hash -cne (Get-FileHash -LiteralPath $source).Hash) {
        throw 'Standalone installer copy mismatch'
    }
    Push-Location -LiteralPath $folder
    try {
        & $bundle --unattended --no-shortcuts --no-desktop-shortcut --no-startup --no-launch
        if ($LASTEXITCODE) { throw "Hosted single-file setup failed ($LASTEXITCODE)" }
    } finally { Pop-Location }
}
function Assert-InstalledPackage($Package,$Version) {
    $product = Get-ProductService
    $entry = Get-ItemProperty -LiteralPath $arpPath
    if ($product.State -cne 'Running' -or $product.ProcessId -le 0 -or $product.StartMode -cne 'Auto' -or
        $product.StartName -ne 'LocalSystem' -or $product.PathName -ne (Get-ServiceCommand $target) -or
        $entry.DisplayVersion -cne $Version -or $entry.InstallLocation -ne $target -or
        $entry.DisplayIcon -ne "$target\MechrevoControl.exe") { throw "SCM or uninstall entry mismatch for $Version" }
    $hashes = Import-PowerShellDataFile -LiteralPath "$Package\PayloadManifest.psd1"
    if ($hashes.Count -ne 15) { throw 'Expected 15 manifest entries' }
    $hashes['MechrevoCheck.exe'] = $hashes['backend-tools\MechrevoCheck.exe']
    if (@(Get-ChildItem -LiteralPath $target -Recurse -File -Force).Count -ne $hashes.Count) { throw 'Unexpected installed file count' }
    foreach ($item in $hashes.Keys) { Assert-PayloadDigest (Join-Path $target $item) $item $hashes }
    if ((Test-Path -LiteralPath "$storePath\tx.json") -or (Test-Path -LiteralPath "$storePath\daily-smooth-backup.json")) {
        throw 'Unexpected transaction journal or power backup'
    }
    Assert-NoProfileEntries
    Write-Host "Verified installed $Version, all 16 file digests, running SCM process and ARP."
}
function Read-HostedSnapshot {
    $json = [Mechrevo.Installer.Transport]::Request('Mechrevo.Control.v1',$false,12000)
    $row = ConvertFrom-Json $json
    if ($row.serviceVersion -cne $candidateVersion -or !$row.instanceId -or $row.revision -lt 1 -or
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
        if ($Version -eq $candidateVersion) {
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
Install-LegacyPackage
Assert-InstalledPackage $legacyDir '1.1.0'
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
                [Diagnostics.FileVersionInfo]::GetVersionInfo("$target\MechrevoCheck.exe").FileVersion -cne $candidateVersion) {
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
        Assert-InstalledPackage $legacyDir '1.1.0'
        if ([Mechrevo.Installer.Recovery]::Capture() -cne $recovery) { throw 'Recovery actions changed during rollback' }
        Write-Host 'Verified rollback after the native service had started.'
        Test-DesktopHandoff '1.1.0' { Install-StandaloneBundle }
        Assert-InstalledPackage $candidateDir $candidateVersion
        if ($registration.IsInvalid -or $registration.IsClosed -or
            [Mechrevo.Installer.Recovery]::Capture() -cne $recovery) { throw 'The upgrade did not preserve the service' }
        Write-Host "Verified single-file 1.1.0 to $candidateVersion upgrade with the same service and recovery policy."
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
    Assert-InstalledPackage $candidateDir $candidateVersion
    Write-Host 'Verified native SCM stop and restart.'
} finally { $controller.Dispose() }

Test-DesktopHandoff $candidateVersion {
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
