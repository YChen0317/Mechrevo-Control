# Shared by the extracted package, installed uninstaller and offline tests.
$InstallerVersion = '2.1.0'
$ProductName = '机械革命控制台'
$ArpSubKey = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\MechrevoControl'
$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$StandaloneFrontendFiles = @('MechrevoControl.exe', 'Start-Demo.cmd', 'README-运行说明.txt')
$FrontendFiles = $StandaloneFrontendFiles + @('MechrevoTray.exe')
$InstalledScripts = @('Uninstall.cmd', 'Uninstall.ps1', 'InstallerCore.ps1','InstallerNative.dll')
$BackendFiles = @('MechrevoCheck.exe', 'Install.cmd', 'Update.cmd', 'Update.ps1', 'Uninstall.cmd',
    'Probe.cmd', 'ServiceSwitchTest.cmd', 'OemPowerTest.cmd', 'OemPowerTest.ps1', 'SwitchTest.cmd', 'SwitchTest.ps1')
$UnifiedTools = @($BackendFiles | Where-Object { $_ -notin @('Install.cmd','Update.cmd','Update.ps1','Uninstall.cmd') })
$PayloadFiles = $FrontendFiles + $InstalledScripts + @($UnifiedTools | ForEach-Object { "backend-tools\$_" })
$InstallerAdmins = 'S-1-5-32-544'
$InstallerWriteMask = 0x500d0156
$TrayExitEvent = 'Local\MechrevoControl.Tray.Exit.mechrevo.control.v1'
$WindowExitEvent = 'Local\MechrevoControl.Frontend.Exit.Live_Mechrevo_Control_v1'

function Get-InstallPath([string]$Path) {
    if ($Path -notmatch '^[a-z]:\\' -or $Path.Substring(2) -match '[<>:"|?*/\x00-\x1f]' -or
        $Path.TrimEnd('\') -match '(?:^|\\)[^\\]*[. ](?:\\|$)' -or
        $Path -match '(?i)\\(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|\\|$)') {
        throw "请选择本地磁盘上的绝对安装路径：$Path"
    }
    $full = [IO.Path]::GetFullPath($Path).TrimEnd('\')
    if ($full.Length -le 3) { throw "不能选择磁盘根目录：$Path" }
    if (![IO.Directory]::Exists([IO.Path]::GetPathRoot($full))) { throw "安装磁盘不可用：$Path" }
    if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($full)).DriveType -ne 'Fixed') { throw '需要本地固定磁盘。' }
    return $full
}

function Assert-TargetBoundary($Path,[scriptblock]$Resolve = { param($p) [Mechrevo.Installer.Paths]::Resolve($p) }) {
    $pf86 = [Environment]::GetFolderPath('ProgramFilesX86')
    foreach ($p in @($env:ProgramFiles,$env:ProgramW6432,$pf86)) {
        if ($p -and ($Path -eq $p -or $p.StartsWith("$Path\",[StringComparison]::OrdinalIgnoreCase))) { throw "系统保留目录：$Path" }
    }
    foreach ($p in @($env:SystemRoot,$env:ProgramData,$env:USERPROFILE,$env:PUBLIC,
        [Environment]::GetFolderPath('CommonProgramFiles'),[Environment]::GetFolderPath('CommonProgramFilesX86'),
        (Join-Path ([IO.Path]::GetPathRoot($env:SystemRoot)) 'Users'))) {
        if ($p -and ($Path -eq $p -or $Path.StartsWith("$p\",[StringComparison]::OrdinalIgnoreCase) -or
            $p.StartsWith("$Path\",[StringComparison]::OrdinalIgnoreCase))) { throw "系统或用户保留目录：$Path" }
    }
    if ((& $Resolve $Path).TrimEnd('\') -ne $Path) { throw "请使用目标的完整物理路径：$Path" }
}

function Assert-NoLinks([string]$Path) {
    for ($p = $Path; $p; $p = [IO.Path]::GetDirectoryName($p)) {
        $item = Get-Item -LiteralPath $p -Force -ErrorAction Ignore
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "路径包含重解析点：$p"
        }
    }
}

function Read-PayloadManifest($Path,$ExpectedHash) {
    Assert-NoLinks $Path
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $ExpectedHash) { throw '载荷清单 SHA-256 不匹配。' }
    $hashes = Import-PowerShellDataFile -LiteralPath $Path
    if ($hashes.Count -ne $PayloadFiles.Count) { throw '载荷清单项目数不匹配。' }
    return $hashes
}

function Assert-PayloadDigest($Path,$Name,$Hashes) {
    if ($Hashes[$Name] -notmatch '^[a-f0-9]{64}$' -or (Get-FileHash -LiteralPath $Path).Hash -ne $Hashes[$Name]) {
        throw "载荷 SHA-256 不匹配：$Name"
    }
}

function Assert-Payload([string]$Source,$ManifestHash) {
    # Reject damaged media before asking running applications to exit.
    # The privileged stage independently verifies its own protected copies.
    $hashes = Read-PayloadManifest (Join-Path $Source 'PayloadManifest.psd1') $ManifestHash
    foreach ($file in $PayloadFiles + @('Setup.cmd', 'Setup.ps1')) {
        $path = Join-Path $Source $file
        Assert-NoLinks $path
        if (![IO.File]::Exists($path) -or (Get-Item -LiteralPath $path).Length -eq 0) {
            throw "发布包缺少文件或文件为空：$file。请完整解压统一发布包。"
        }
        if ($file -in $PayloadFiles) { Assert-PayloadDigest $path $file $hashes }
    }
}

function Get-ServiceCommand([string]$Dir) {
    return '"{0}\MechrevoCheck.exe" service' -f $Dir
}

function Assert-Installation($Dir, $Ops) {
    & $Ops.CheckBoundary $Dir
    Assert-NoLinks $Dir
    & $Ops.CheckPermissions $Dir
    & $Ops.CheckPermissions ([IO.Path]::GetDirectoryName($Dir))
    $service = & $Ops.ReadService
    if ($null -ne $service -and $service -ne (Get-ServiceCommand $Dir)) {
        throw "现有 MechrevoControl 服务路径不匹配：$service"
    }
    $arp = & $Ops.ReadArp
    if ($null -ne $arp -and $arp.InstallLocation -ne $Dir) {
        throw "卸载项指向其他安装位置：$($arp.InstallLocation)"
    }
    $files = @()
    $exists = Test-Path -LiteralPath $Dir
    if ($exists) {
        if (![IO.Directory]::Exists($Dir)) { throw "目标不是目录：$Dir" }
        # Only descend into the known tools directory after rejecting links.
        # Inventory what actually exists. Service-only and 1.0.0 trees have no tray.
        $allowed = $PayloadFiles + @('MechrevoCheck.exe')
        $items = @(Get-ChildItem -LiteralPath $Dir -Force)
        if (!$service -and !$arp) { throw "目标为未注册的目录，请选择专用子目录：$Dir" }
        foreach ($item in $items) {
            Assert-NoLinks $item.FullName
            & $Ops.CheckPermissions $item.FullName
            if ($item.PSIsContainer -and $item.Name -eq 'backend-tools') {
                foreach ($tool in Get-ChildItem -LiteralPath $item.FullName -Force) {
                    Assert-NoLinks $tool.FullName
                    & $Ops.CheckPermissions $tool.FullName
                    if ($tool.PSIsContainer -or $BackendFiles -notcontains $tool.Name) {
                        throw "请先移出非安装器管理的文件：$($tool.FullName)"
                    }
                    $files += $tool.FullName
                }
            } elseif ($item.PSIsContainer -or $allowed -notcontains $item.Name) {
                throw "请先移出非安装器管理的文件：$($item.FullName)"
            } else { $files += $item.FullName }
        }
    }
    $serviceState = if ($service) { & $Ops.ServiceState }
    if ($service) {
        if ($serviceState.StartMode -eq 'Disabled') { throw '服务已禁用 (Disabled)，请先明确调整启动类型。' }
        & $Ops.CheckDependents
    }
    $original = @(foreach ($file in $files) {
        @{ name=$file.Substring($Dir.Length+1); hash=(Get-FileHash -LiteralPath $file).Hash }
    })
    return @{ Service=$service; ServiceState=$serviceState; Arp=$arp; Exists=$exists; Files=$original }
}

function Get-ArpValues($Dir, $SizeKB, $EntryDir=$Dir) {
    $powershell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    $uninstall = '"{0}" -NoProfile -ExecutionPolicy Bypass -File "{1}\Uninstall.ps1" -InstallDir "{2}"' -f $powershell, $EntryDir, $Dir
    return @{
        DisplayName = $ProductName; DisplayVersion = $InstallerVersion; Publisher = 'Mechrevo-Control'
        InstallLocation = $Dir; DisplayIcon = "$Dir\MechrevoControl.exe"
        UninstallString = $uninstall; QuietUninstallString = "$uninstall -Unattended"
        NoModify = 1; NoRepair = 1; EstimatedSize = [int]$SizeKB
    }
}

function Invoke-FileRetry([scriptblock]$Action) {
    for ($i=1; ; $i++) {
        try { return (& $Action) } catch {
            $e = $_.Exception.GetBaseException()
            if ($i -ge 5 -or ($e.HResult -band 65535) -notin @(32,33)) { throw }
            Start-Sleep -Milliseconds 300
        }
    }
}

function New-InstallerFile($Path,[bool]$Readable,[IO.FileMode]$Mode='CreateNew') {
    $security = [Security.AccessControl.FileSecurity]::new()
    $sddl = 'O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)'
    if ($Readable) { $sddl += '(A;;0x1200a9;;;BU)' }
    $security.SetSecurityDescriptorSddlForm($sddl)
    return [IO.FileStream]::new($Path,$Mode,[Security.AccessControl.FileSystemRights]::ReadAndExecute -bor
        [Security.AccessControl.FileSystemRights]::Write,[IO.FileShare]::None,4096,[IO.FileOptions]::None,$security)
}

function Copy-InstallerFile($Source, $Dest, $Ops, [bool]$Readable=$false) {
    $inputFile = [IO.File]::OpenRead($Source)
    try {
        $outputFile = & $Ops.OpenFile $Dest $Readable 'CreateNew'
        try { $inputFile.CopyTo($outputFile); $outputFile.Flush($true) } finally { $outputFile.Dispose() }
    } finally { $inputFile.Dispose() }
}

function New-VerifiedStage($Source, $Stage, $Ops) {
    & $Ops.CreateDirectory $Stage $true
    & $Ops.CheckPermissions $Stage
    $manifest = Join-Path $Stage 'PayloadManifest.psd1'
    Assert-NoLinks (Join-Path $Source 'PayloadManifest.psd1')
    Copy-InstallerFile (Join-Path $Source 'PayloadManifest.psd1') $manifest $Ops
    $hashes = Read-PayloadManifest $manifest $Ops.ManifestHash
    & $Ops.CreateDirectory (Join-Path $Stage 'backend-tools')
    foreach ($file in $PayloadFiles) {
        $src = Join-Path $Source $file
        Assert-NoLinks $src
        $dest = Join-Path $Stage $file
        Copy-InstallerFile $src $dest $Ops
        Assert-PayloadDigest $dest $file $hashes
    }
}

function Copy-Payload($Source, $Stage, $Ops) {
    & $Ops.CreateDirectory (Join-Path $Stage 'backend-tools')
    $bytes = 0L
    foreach ($file in $PayloadFiles + @('MechrevoCheck.exe')) {
        $src = if ($file -eq 'MechrevoCheck.exe') { 'backend-tools\MechrevoCheck.exe' } else { $file }
        $dest = Join-Path $Stage $file
        Copy-InstallerFile (Join-Path $Source $src) $dest $Ops $true
        & $Ops.ProtectFile $dest
        $bytes += (Get-Item -LiteralPath $dest).Length
    }
    return [Math]::Ceiling($bytes / 1KB)
}

function Save-Journal($Tx, $Ops, $Phase) {
    $Tx.phase = $Phase
    $path = Join-Path $Ops.Store 'tx.json'
    $tmp = Join-Path $Ops.Store ('journal-' + [guid]::NewGuid().ToString('N'))
    $bytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $Tx -Depth 12 -Compress))
    $stream = & $Ops.OpenFile $tmp $false 'CreateNew'
    try { $stream.Write($bytes,0,$bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
    try {
        if ([IO.File]::Exists($path)) { [IO.File]::Replace($tmp,$path,[Management.Automation.Language.NullString]::Value) }
        else { [IO.File]::Move($tmp,$path) }
    } finally { [IO.File]::Delete($tmp) }
}

function Remove-CheckedTree($Path, $Ops) {
    if (![IO.Directory]::Exists($Path)) { return }
    Assert-NoLinks $Path
    & $Ops.CheckPermissions $Path
    # Inspect each directory before descending, including on retry after partial deletion.
    foreach ($item in Get-ChildItem -Force -LiteralPath $Path) {
        Assert-NoLinks $item.FullName
        if ($item.PSIsContainer) { Remove-CheckedTree $item.FullName $Ops }
        else { Invoke-FileRetry { [IO.File]::Delete($item.FullName) } }
    }
    Invoke-FileRetry { [IO.Directory]::Delete($Path) }
}

function Clear-Journal($Ops) {
    Invoke-FileRetry { [IO.File]::Delete((Join-Path $Ops.Store 'tx.json')) }
}

function Assert-TxPaths($Tx, $Ops, [switch]$Cleanup) {
    $dir = Get-InstallPath $Tx.targetDir
    & $Ops.CheckBoundary $dir
    if ($Tx.id -notmatch '^[a-f0-9]{32}$' -or $Tx.targetDir -ne $dir -or
        $Tx.backupDir -ne "$dir.rollback-$($Tx.id)" -or $Tx.publishDir -ne "$dir.publish-$($Tx.id)" -or
        $Tx.stageDir -ne (Join-Path $Ops.Store "stage-$($Tx.id)") -or
        $Tx.runnerDir -ne (Join-Path $Ops.Store "uninstall-runner-$($Tx.id)")) { throw '事务路径无效。' }
    foreach ($p in @($dir,$Tx.backupDir,$Tx.publishDir,$Tx.stageDir,$Tx.runnerDir)) {
        Assert-NoLinks $p
        & $Ops.CheckPermissions $p
    }
    if ($Cleanup) { return }
    $service = & $Ops.ReadService
    if ($service -and $service -ne (Get-ServiceCommand $dir)) { throw '事务恢复时发现外部服务路径。' }
}

function New-Transaction($Kind,$Dir,$Id,$Old,$Ops) {
    $parents = @()
    for ($p=[IO.Path]::GetDirectoryName($Dir); $p -and ![IO.Directory]::Exists($p); $p=[IO.Path]::GetDirectoryName($p)) {
        $parents += $p
    }
    return [pscustomobject]@{ kind=$Kind; id=$Id; targetDir=$Dir; backupDir="$Dir.rollback-$Id"
        publishDir="$Dir.publish-$Id"; stageDir=(Join-Path $Ops.Store "stage-$Id")
        runnerDir=(Join-Path $Ops.Store "uninstall-runner-$Id"); phase='prepared'
        restartOld=$false; parents=$parents; existed=$Old.Exists; files=$Old.Files; service=$Old.Service; oldService=$Old.ServiceState; arp=$Old.Arp }
}

function Assert-RestoredTree($Tx,$Ops) {
    $dir = $Tx.targetDir
    if ([IO.Directory]::Exists($dir) -ne $Tx.existed) { throw "回滚目录状态不符：$dir" }
    if (!$Tx.existed) { return }
    $expected = @{}
    foreach ($file in $Tx.files) { $expected[(Join-Path $dir $file.name)] = $file.hash }
    # Do not descend into unexpected directories or reparse points.
    $items = @(Get-ChildItem -LiteralPath $dir -Force)
    foreach ($item in $items) {
        if ($item.PSIsContainer -and $item.Name -eq 'backend-tools') {
            Assert-NoLinks $item.FullName
            & $Ops.CheckPermissions $item.FullName
            $items += @(Get-ChildItem -LiteralPath $item.FullName -Force)
        }
    }
    foreach ($item in $items) {
        $path = $item.FullName
        if ($item.PSIsContainer -and $path -eq "$dir\backend-tools") { continue }
        Assert-NoLinks $path
        & $Ops.CheckPermissions $path
        if ($item.PSIsContainer -or !$expected.ContainsKey($path)) { throw "回滚目录残留非原版文件：$path" }
        if ((Get-FileHash -LiteralPath $path).Hash -ne $expected[$path]) { throw "回滚文件校验失败：$path" }
        $expected.Remove($path)
    }
    if ($expected.Count) { throw "回滚缺少原版文件：$($expected.Keys -join ', ')" }
}

function Undo-Install($Tx, $Ops) {
    Assert-TxPaths $Tx $Ops
    $dir = $Tx.targetDir
    $cmd = & $Ops.ReadService
    if ($Tx.phase -in @('publishing','restoringFiles')) {
        # The marker is durable before deleting the new tree. Once the old
        # tree moves back the backup is absent, even if power fails immediately.
        Save-Journal $Tx $Ops 'restoringFiles'
        if (!$Tx.existed -or [IO.Directory]::Exists($Tx.backupDir)) {
            if ($cmd) {
                & $Ops.CheckDependents
                & $Ops.ClearRecovery
                & $Ops.RollbackStop $dir
                if (!$Tx.service) {
                    # The new service may have accepted a power change before ARP failed.
                    Close-InstalledApps $dir $Ops
                    Assert-NoDailySmoothBackup $Ops
                    & $Ops.DeleteService
                }
            }
            # A shortcut or another session may have reopened the published tree.
            # Keep restoringFiles and the untouched backup until removal succeeds.
            try {
                Close-InstalledApps $dir $Ops
                Remove-CheckedTree $dir $Ops
                if (Test-Path -LiteralPath $dir) { throw "新目录仍存在：$dir" }
            } catch { throw "回滚未能关闭应用或移除新版目录，事务保留，请重试：$_" }
        }
    }
    if ([IO.Directory]::Exists($Tx.backupDir)) {
        Invoke-FileRetry { [IO.Directory]::Move($Tx.backupDir,$dir) }
    }
    Assert-RestoredTree $Tx $Ops
    if ($Tx.service -and $Tx.phase -ne 'prepared') {
        if (!([IO.File]::Exists("$dir\MechrevoCheck.exe")) -or (& $Ops.ReadService) -ne $Tx.service) {
            throw '原服务程序或注册路径尚未恢复。'
        }
        & $Ops.RestoreService $Tx.oldService $Tx.restartOld
    }
    if ($Tx.phase -eq 'restoringFiles') { & $Ops.RestoreArp $Tx.arp }
    Remove-CheckedTree $Tx.publishDir $Ops
    foreach ($parent in $Tx.parents) {
        if (!$dir.StartsWith("$parent\",[StringComparison]::OrdinalIgnoreCase)) { throw '事务父目录无效。' }
        Assert-NoLinks $parent
        if ([IO.Directory]::Exists($parent) -and !(Get-ChildItem -LiteralPath $parent -Force)) {
            & $Ops.CheckPermissions $parent
            Invoke-FileRetry { [IO.Directory]::Delete($parent) }
        }
    }
    Save-Journal $Tx $Ops 'restored'
    Remove-CheckedTree $Tx.stageDir $Ops
    Clear-Journal $Ops
}

function Stop-ServiceForRemoval($Tx,$Ops) {
    Assert-NoDailySmoothBackup $Ops
    if (!(& $Ops.ReadService)) { return $false }
    & $Ops.CheckDependents
    if ((& $Ops.ServiceStatus) -ne 'Stopped') {
        Assert-NoDailySmoothBackup $Ops
        & $Ops.StopService
    }
    Assert-NoDailySmoothBackup $Ops
    # Old journals and unattended removals without a desktop token can only
    # record confirmation once the service is offline and the backup is absent.
    if (!$Tx.PSObject.Properties['powerConfirmed'] -or $Tx.powerConfirmed -ne $true) {
        $Tx | Add-Member -NotePropertyName powerConfirmed -NotePropertyValue $true -Force
        Save-Journal $Tx $Ops 'removing'
    }
    return $true
}

function Complete-Uninstall($Tx, $Ops) {
    Assert-TxPaths $Tx $Ops
    $dir = $Tx.targetDir
    Close-InstalledApps $dir $Ops
    Assert-NoDailySmoothBackup $Ops
    # Preserve a callable external ARP entry throughout removal of the installed scripts.
    $retry = Get-ArpValues $dir 0 $Tx.runnerDir
    & $Ops.WriteArp $retry
    if (Stop-ServiceForRemoval $Tx $Ops) { & $Ops.DeleteService }
    & $Ops.WaitAbsent
    if (& $Ops.ReadService) { throw '服务仍待删除，请重启后重试卸载。' }
    Remove-CheckedTree $dir $Ops
    if ([IO.Directory]::Exists($dir)) { throw '程序目录仍被占用，请重试卸载。' }
    & $Ops.CommonLinks $dir $false $false
    & $Ops.RestoreArp $null
    Commit-Transaction $Tx $Ops
}

function Recover-Transaction($Ops,$Target,[scriptblock]$BeforeRemoval) {
    $path = Join-Path $Ops.Store 'tx.json'
    Assert-NoLinks $path
    if (![IO.File]::Exists($path)) { return }
    & $Ops.CheckPermissions $path
    $tx = ConvertFrom-Json ([IO.File]::ReadAllText($path))
    if ($tx.id -notmatch '^[a-f0-9]{32}$' -or $tx.kind -notin @('install','uninstall')) { throw '事务标识无效。' }
    $prefix = if ($tx.kind -eq 'install') { 'stage-' } else { 'uninstall-runner-' }
    $nativeDir = Join-Path $Ops.Store ($prefix + $tx.id)
    if ($tx.phase -eq 'restored' -and $tx.kind -eq 'install') {
        Remove-CheckedTree $nativeDir $Ops
        Clear-Journal $Ops
        return
    }
    $dll = Join-Path $nativeDir 'InstallerNative.dll'
    Assert-NoLinks $dll
    & $Ops.CheckPermissions $dll
    & $Ops.LoadNative $nativeDir
    Assert-TxPaths $tx $Ops
    if ($tx.kind -eq 'install') { Undo-Install $tx $Ops }
    else {
        # A 1.0.0 runner stops and deletes in succession with no backup check.
        # Finish the guarded stop here, after any interactive power restoration.
        Close-InstalledApps $tx.targetDir $Ops
        if ($BeforeRemoval -and $tx.targetDir -eq $Target) { $null = & $BeforeRemoval (Join-Path $nativeDir 'Uninstall.ps1') }
        [void](Stop-ServiceForRemoval $tx $Ops)
        Assert-NoDailySmoothBackup $Ops
        & $Ops.RunUninstaller $tx
    }
}

function Clear-CommittedTransaction($Receipt,$Ops) {
    try {
        Assert-NoLinks $Receipt
        & $Ops.CheckPermissions $Receipt
        $tx = ConvertFrom-Json ([IO.File]::ReadAllText($Receipt))
        if ($tx.id -notmatch '^[a-f0-9]{32}$' -or [IO.Path]::GetFileName($Receipt) -ne "cleanup-$($tx.id).json") { throw '清理记录无效。' }
        Assert-TxPaths $tx $Ops -Cleanup
        if ($tx.kind -eq 'install') {
            if ([IO.Directory]::Exists($tx.backupDir)) { & $Ops.DiscardBackup $tx.backupDir }
            Remove-CheckedTree $tx.stageDir $Ops
        } elseif ($tx.kind -eq 'uninstall') { Remove-CheckedTree $tx.runnerDir $Ops }
        else { throw '无法识别清理记录。' }
        Invoke-FileRetry { [IO.File]::Delete($Receipt) }
    } catch { Write-Warning "事务已提交，稍后重试文件清理（$Receipt）：$_" }
}

function Commit-Transaction($Tx,$Ops) {
    # This single rename both clears the active journal and persists the
    # cleanup obligation; a crash cannot turn committed cleanup into rollback.
    $receipt = Join-Path $Ops.Store "cleanup-$($Tx.id).json"
    Invoke-FileRetry { [IO.File]::Move((Join-Path $Ops.Store 'tx.json'),$receipt) }
    Clear-CommittedTransaction $receipt $Ops
}

function Install-Machine($Source, $InstallDir, $Ops) {
    Recover-Transaction $Ops
    $id = [guid]::NewGuid().ToString('N')
    $stage = Join-Path $Ops.Store "stage-$id"
    try {
        New-VerifiedStage $Source $stage $Ops
        & $Ops.LoadNative $stage
        $dir = Get-InstallPath $InstallDir
        $old = Assert-Installation $dir $Ops
        if ($old.Service -and ![IO.File]::Exists("$dir\MechrevoCheck.exe")) { throw '缺少原服务程序。' }
        $tx = New-Transaction install $dir $id $old $Ops
        Save-Journal $tx $Ops 'prepared'
        try {
            for ($i=$tx.parents.Count-1; $i -ge 0; $i--) {
                & $Ops.CreateDirectory $tx.parents[$i]
                & $Ops.CheckPermissions $tx.parents[$i]
            }
            & $Ops.CreateDirectory $tx.publishDir
            & $Ops.CheckPermissions ([IO.Path]::GetDirectoryName($dir))
            & $Ops.CheckPermissions $tx.publishDir
            $size = Copy-Payload $stage $tx.publishDir $Ops
            Close-InstalledApps $dir $Ops
            if ($old.Service -and $old.ServiceState.State -eq 'Running') {
                & $Ops.CheckDependents
                $current = & $Ops.ServiceState
                if ($current.State -ne 'Running' -or $current.StartMode -ne $old.ServiceState.StartMode) { throw '服务状态已变化，请重新运行安装器。' }
                $tx.restartOld = $true
                Save-Journal $tx $Ops 'stopping'
                & $Ops.StopService
            }
            if ($old.Exists) { Invoke-FileRetry { [IO.Directory]::Move($dir,$tx.backupDir) } }
            Save-Journal $tx $Ops 'publishing'
            Invoke-FileRetry { & $Ops.Publish $tx.publishDir $dir }
            if (!$old.Service) {
                & $Ops.CreateService (Get-ServiceCommand $dir) 'Automatic'
                & $Ops.ConfigureService '机械革命控制台设备服务' '86400' 'restart/5000/restart/15000/restart/30000'
            }
            & $Ops.StartService
            & $Ops.WriteArp (Get-ArpValues $dir $size)
            Commit-Transaction $tx $Ops
        } catch {
            $failure = $_
            try { Undo-Install $tx $Ops } catch { throw "安装失败：$failure。恢复未完成（事务保留）：$_" }
            throw $failure
        }
    } finally {
        if (![IO.File]::Exists((Join-Path $Ops.Store 'tx.json')) -and ![IO.File]::Exists((Join-Path $Ops.Store "cleanup-$id.json"))) {
            try { Remove-CheckedTree $stage $Ops } catch { Write-Warning "暂存清理失败：$_" }
        }
    }
}

function Uninstall-Machine($InstallDir,$Ops,[scriptblock]$BeforeRemoval) {
    $dir = Get-InstallPath $InstallDir
    Recover-Transaction $Ops $dir $BeforeRemoval
    $old = Assert-Installation $dir $Ops
    if (!$old.Exists -and !$old.Service -and !$old.Arp) { return }
    $tx = New-Transaction uninstall $dir ([guid]::NewGuid().ToString('N')) $old $Ops
    & $Ops.CreateDirectory $tx.runnerDir
    & $Ops.CheckPermissions $tx.runnerDir
    foreach ($name in @('Uninstall.ps1','InstallerCore.ps1','InstallerNative.dll')) {
        Copy-InstallerFile (Join-Path $dir $name) (Join-Path $tx.runnerDir $name) $Ops $true
    }
    try {
        # The ordinary caller already passed Confirm-UninstallPower before UAC.
        # A direct administrator invocation obtains that result from the desktop.
        $confirmed = $true
        if ($BeforeRemoval) {
            Close-InstalledApps $dir $Ops
            $confirmed = & $BeforeRemoval (Join-Path $tx.runnerDir 'Uninstall.ps1')
        }
        Assert-NoDailySmoothBackup $Ops
    } catch {
        # No journal or ARP change yet. The original entry remains callable.
        Remove-CheckedTree $tx.runnerDir $Ops
        throw
    }
    # This checkpoint never substitutes for the live backup checks on replay.
    $tx | Add-Member -NotePropertyName powerConfirmed -NotePropertyValue ($confirmed -is [bool] -and $confirmed)
    Save-Journal $tx $Ops 'removing'
    & $Ops.RunUninstaller $tx
}

function Install-User($Dir, $Ops, [switch]$NoShortcuts, [switch]$NoDesktopShortcut, [switch]$NoStartup, [switch]$NoLaunch) {
    if (& $Ops.IsAdmin) { throw '用户配置和前端启动需要普通用户权限。' }
    try { & $Ops.MigrateCommon $Dir }
    catch { Write-Warning "旧公用快捷方式迁移失败，请以管理员身份运行 Setup.cmd 更新公用入口。$_" }
    & $Ops.UserLinks $Dir (!$NoShortcuts) (!$NoShortcuts -and !$NoDesktopShortcut)
    $command = if (!$NoStartup) { '"{0}\MechrevoTray.exe"' -f $Dir }
    & $Ops.Startup $command $Dir
    if (!$NoLaunch) {
        Start-InstalledTray "$Dir\MechrevoTray.exe" '--open' $Ops.SessionApps $Ops.Launch $Ops.TrayReady
    }
}

function Uninstall-User($Dir, $Ops, [switch]$RemoveUserData) {
    if (& $Ops.IsAdmin) { throw '清理用户配置需要普通用户权限。' }
    & $Ops.UserLinks $Dir $false $false
    & $Ops.Startup $null $Dir
    if ($RemoveUserData) { & $Ops.RemoveSettings }
}

# Use the interactive desktop token, including over-the-shoulder UAC.
function Invoke-DesktopCommand($Arguments) {
    $session = (Get-Process -Id $PID).SessionId
    $shellPid = [Mechrevo.Installer.Desktop]::ShellPid()
    if (!$shellPid) {
        if ($session -eq 0) { throw '此会话无交互用户令牌。' }
        throw '无法定位当前会话的桌面用户。'
    }
    $explorer = Get-CimInstance Win32_Process -Filter "ProcessId=$shellPid AND SessionId=$session"
    $owner = Invoke-CimMethod -InputObject $explorer -MethodName GetOwnerSid
    if ($owner.ReturnValue -ne 0 -or !$owner.Sid) { throw '无法确定当前桌面用户。' }
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $folder = $scheduler.GetFolder('\')
    $name = 'MechrevoControl-Installer-' + [Guid]::NewGuid().ToString('N')
    $definition = $scheduler.NewTask(0)
    $definition.Principal.UserId = $owner.Sid
    $definition.Principal.LogonType = 3 # TASK_LOGON_INTERACTIVE_TOKEN
    $definition.Principal.RunLevel = 0 # TASK_RUNLEVEL_LUA
    $definition.Settings.DisallowStartIfOnBatteries = $false
    $definition.Settings.StopIfGoingOnBatteries = $false
    $action = $definition.Actions.Create(0)
    $action.Path = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $action.WorkingDirectory = $env:windir
    $action.Arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass ' + $Arguments
    $task = $folder.RegisterTaskDefinition($name, $definition, 2, $owner.Sid, $null, 3)
    Invoke-DesktopTask $task $folder $name $session
}

function Invoke-DesktopTask($Task,$Folder,$Name,$Session) {
    try {
        [void]$task.RunEx($null, 4, $session, $null)
        $timer = [Diagnostics.Stopwatch]::StartNew()
        while ($task.State -in @(2,4)) {
            if ($timer.Elapsed.TotalSeconds -gt 70) { $task.Stop(0); throw [IO.InvalidDataException]::new('桌面用户阶段超时，操作结果未确认。') }
            Start-Sleep -Milliseconds 100
        }
        if ($task.LastTaskResult -eq 23) { throw [IO.InvalidDataException]::new('DailySmooth 恢复未确认，请先恢复服务并关闭日用流畅。') }
        if ($task.LastTaskResult -eq 24) { throw [OperationCanceledException]::new('请从托盘退出旧版控制台后重试卸载。') }
        if ($task.LastTaskResult -eq 25) { throw '[UserCleanupStage 25] 桌面令牌仍有管理员权限，未更改个人配置。' }
        if ($task.LastTaskResult -ne 0) { throw "桌面用户阶段失败（$($task.LastTaskResult)）。" }
    } finally {
        try { $folder.DeleteTask($name, 0) }
        catch { Write-Warning "未能删除临时计划任务 $name，请手动清理。$_" -WarningAction Continue }
    }
}

function Get-ResumeArguments($Exe,[string]$CommandLine) {
    # Accept only complete, unambiguous tokens. Never replay the original text.
    # A null result means unknown, an empty string means a silent default tray.
    if ($CommandLine -cnotmatch '\A(?:"(?<exe>[^"\r\n]+)"|(?<exe>[^\s"]+))(?<tail>(?:[ \t]+(?:"[^"\s]+"|--pipe="[^"\s]+"|[^\s"]+))*)[ \t]*\z') { return }
    $name = [IO.Path]::GetFileName($Exe)
    if ($Matches.exe -ne $Exe -and $Matches.exe -ne $name) { return }
    $tray = $name -eq 'MechrevoTray.exe'
    $allowed = if ($tray) { '--open','--no-writes','--allow-elevated' } else { '--demo','--minimized','--allow-elevated','--window-only' }
    $tokens = @($Matches.tail.Replace('"','') -split '[ \t]+' | Where-Object { $_ })
    $seen = @{}
    $result = @()
    for ($i=0; $i -lt $tokens.Count; $i++) {
        $token = $tokens[$i]
        if ($token -ceq '--pipe') {
            $i++
            if ($i -ge $tokens.Count -or $tokens[$i].StartsWith('--')) { return }
            $token = '--pipe=' + $tokens[$i]
        }
        if ($token -cmatch '\A--pipe=(?!\.)[A-Za-z0-9_.-]{1,200}(?<!\.)\z') { $key = '--pipe' }
        elseif (!$tray -and $token -cmatch '\A--open-token=[0-9]{1,10}-[0-9]{1,10}\z') { $key = '--open-token' }
        elseif ($token -cmatch '\A--[a-z-]+\z' -and $allowed -ccontains $token) { $key = $token }
        else { return }
        if ($seen[$key]) { return }
        $seen[$key] = $true
        if ($key -cnotin @('--open','--open-token')) { $result += $token }
    }
    if ($seen['--open-token'] -and !$seen['--window-only']) { return }
    if (!$tray -and !$seen['--window-only'] -and !$seen['--minimized']) { $result += '--minimized' }
    return ($result -join ' ')
}

function Get-ResumeCandidates($Ops) {
    # The renderer shares the window image, but has no session to resume.
    # Keep it in the normal shutdown and file-in-use checks.
    & $Ops.SessionApps | Where-Object { !$_.PSObject.Properties['Renderer'] -or !$_.Renderer }
}

function Get-RunningEntries($Dir,$Ops) {
    $apps = @(Get-ResumeCandidates $Ops)
    foreach ($name in 'MechrevoTray.exe','MechrevoControl.exe') {
        $exe = Join-Path $Dir $name
        $running = @($apps | Where-Object { $_.Path -eq $exe })
        if ($running.Count -and [IO.File]::Exists($exe)) {
            $arguments = if ($running.Count -eq 1) { Get-ResumeArguments $exe $running[0].CommandLine }
            [pscustomobject]@{ Path=$exe; Hash=(Get-FileHash -LiteralPath $exe).Hash; Arguments=$arguments }
        }
    }
}

function Resume-InstalledEntries($Entries,$Dir,$Ops) {
    if (!$Entries.Count -or (Test-Path -LiteralPath (Join-Path $Ops.Store 'tx.json'))) { return }
    $admin = & $Ops.IsAdmin
    if ($admin) {
        & $Ops.CheckBoundary $Dir
        & $Ops.CheckPermissions $Dir
        if ((& $Ops.ReadArp).InstallLocation -ne $Dir) { return }
    }
    foreach ($entry in $Entries) {
        Assert-NoLinks $entry.Path
        if ($admin) { & $Ops.CheckPermissions $entry.Path }
        if (![IO.File]::Exists($entry.Path) -or (Get-FileHash -LiteralPath $entry.Path).Hash -ne $entry.Hash) { return }
    }
    foreach ($entry in $Entries) {
        if (@(Get-ResumeCandidates $Ops | Where-Object { $_.Path -eq $entry.Path }).Count) { continue }
        if ($null -eq $entry.Arguments) {
            Write-Warning "无法确认原启动模式或管道，已跳过自动恢复：$($entry.Path)。请按原参数手动启动。"
            continue
        }
        try { & $Ops.ResumeApp $entry.Path $Dir $admin $entry.Arguments }
        catch { Write-Warning "未能恢复原应用 $($entry.Path)，请手动启动。$_" }
    }
}

function Invoke-SetupStages($Source, $Dir, $Ops, [switch]$NoShortcuts, [switch]$NoDesktopShortcut, [switch]$NoStartup, [switch]$NoLaunch) {
    $admin = & $Ops.IsAdmin
    if (!$admin) { Assert-Payload $Source $Ops.ManifestHash }
    $entries = @(Get-RunningEntries $Dir $Ops)
    try {
        if (!$admin) { & $Ops.ExitSession $Dir (!$NoLaunch) $false }
        if ($admin -and [Environment]::Is64BitProcess) {
            & $Ops.Transaction { Install-Machine $Source $Dir $Ops }
        } else {
            & $Ops.Elevate (Join-Path $Source 'Setup.ps1') $Dir
        }
    } catch {
        $failure = $_
        try { Resume-InstalledEntries $entries $Dir $Ops }
        catch { Write-Warning "无法确认原安装完整，请检查后手动启动。$_" }
        throw $failure
    }
    if ($admin) {
        & $Ops.CommonLinks $Dir (!$NoShortcuts) (!$NoShortcuts -and !$NoDesktopShortcut)
        Write-Warning '管理员安装跳过桌面用户的个人快捷方式和 HKCU Run。若旧入口仍指向 MechrevoControl.exe，请用原用户普通双击 Setup.cmd 迁移。'
    } else {
        & $Ops.LoadNative $Dir
        try { $snapshot = & $Ops.Request $false }
        catch { throw "机器安装已提交，普通用户 IPC getSnapshot 验收失败：$_" }
        if ($snapshot.serviceVersion -cne $InstallerVersion) { throw "机器安装已提交，IPC 验收失败：serviceVersion=$($snapshot.serviceVersion)" }
        Write-Host "IPC getSnapshot 验收通过，serviceVersion=$InstallerVersion。"
        Install-User $Dir $Ops -NoShortcuts:$NoShortcuts -NoDesktopShortcut:$NoDesktopShortcut -NoStartup:$NoStartup -NoLaunch:$NoLaunch
    }
}

function Invoke-UninstallStages($ScriptPath, $Dir, $Ops, [switch]$RemoveUserData) {
    if (& $Ops.IsAdmin) {
        & $Ops.Transaction {
            Uninstall-Machine $Dir $Ops {
                param($entry)
                try {
                    & $Ops.DesktopCleanup $entry $Dir $RemoveUserData
                    Write-Host '当前桌面用户的卸载清理已完成。'
                    return $true
                }
                catch [IO.InvalidDataException] { throw }
                catch [OperationCanceledException] { throw }
                catch {
                    Write-Warning "[UserCleanupStage] 用户阶段未完成。$_ 请检查当前桌面用户的开始菜单和桌面快捷方式、HKCU Run\MechrevoControl、%APPDATA%\MechrevoControl\settings.json 及日用流畅备份。"
                    return $false
                }
            }
        }
    } else {
        & $Ops.ExitSession $Dir $false $true
        Confirm-UninstallPower $Ops
        & $Ops.Elevate $ScriptPath $Dir
        try {
            Uninstall-User $Dir $Ops -RemoveUserData:$RemoveUserData
            Write-Host '当前桌面用户的卸载清理已完成。'
        } catch { Write-Warning "机器卸载已完成，用户清理失败：$_" }
    }
}

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        return ([Security.Principal.WindowsPrincipal]::new($identity)).IsInRole(
            [Security.Principal.WindowsBuiltInRole]::Administrator)
    } finally { $identity.Dispose() }
}

function Assert-UnattendedPrivilege([bool]$Admin,[bool]$Is64Bit=[Environment]::Is64BitProcess) {
    if (!$Admin -or !$Is64Bit) {
        throw '静默模式（-Unattended）请在 64 位管理员终端中运行，避免等待 UAC 弹窗。'
    }
}

function Assert-ProtectedLocation([string]$Path,[scriptblock]$ReadAcl={ param($p) Get-Acl -LiteralPath $p },[switch]$AncestorsOnly) {
    Assert-NoLinks $Path
    # A SYSTEM service must not load executables from a user-writable location.
    $rights = [Security.AccessControl.FileSystemRights]
    $replace = 0x10000000 -bor $rights::Delete -bor $rights::DeleteSubdirectoriesAndFiles -bor $rights::ChangePermissions -bor $rights::TakeOwnership
    $missing = ![IO.Directory]::Exists($Path) -and ![IO.File]::Exists($Path)
    $parent = [IO.Path]::GetDirectoryName($Path)
    while ($parent -and ![IO.Directory]::Exists($parent)) { $parent = [IO.Path]::GetDirectoryName($parent) }
    $first = if ($AncestorsOnly) { [IO.Path]::GetDirectoryName($Path) } else { $Path }
    for ($p = $first; $p; $p = [IO.Path]::GetDirectoryName($p)) {
        if (!(Test-Path -LiteralPath $p)) { continue }
        $mask = $replace
        if ($p -eq $Path -or ($missing -and $p -eq $parent)) { $mask = $InstallerWriteMask }
        $acl = & $ReadAcl $p
        Assert-InstallerAcl $acl $mask $p
    }
}

function Assert-InstallerAcl($acl,$mask,$p,[switch]$CheckLegacy) {
    $trusted = @('S-1-5-18', $InstallerAdmins, 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
    $descriptor = [Security.AccessControl.RawSecurityDescriptor]::new($acl.GetSecurityDescriptorBinaryForm(),0)
    if ($null -eq $descriptor.DiscretionaryAcl) { throw "路径缺少受保护的 DACL：$p" }
    if ($trusted -notcontains $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value) {
        throw "服务路径必须由管理员或系统拥有：$p"
    }
    $legacy = $false
    foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        if ($rule.AccessControlType -eq 'Allow' -and !($rule.PropagationFlags -band 2) -and
            ($rule.FileSystemRights -band $mask) -and $trusted -notcontains $rule.IdentityReference.Value) {
            if ($CheckLegacy -and $acl -is [Security.AccessControl.DirectorySecurity] -and
                $rule.IsInherited -and $rule.IdentityReference.Value -eq 'S-1-5-32-545' -and
                !($rule.FileSystemRights -band $mask -band (-bnot 0x116))) {
                $legacy = $true
            } else { throw "服务路径允许普通用户修改，请选择受保护的安装位置：$p" }
        }
    }
    if ($CheckLegacy) { return $legacy }
}

function Get-LeaseAcl($Lease,[switch]$Directory) {
    $acl = if ($Directory) { [Security.AccessControl.DirectorySecurity]::new() } else { [Security.AccessControl.FileSecurity]::new() }
    $acl.SetSecurityDescriptorBinaryForm($Lease.Descriptor)
    return $acl
}

function Get-LegacyBackup($Pin,$Path,[switch]$AllowLock) {
    $backup = $null
    $lockSeen = $false
    foreach ($entry in $Pin.EntryNames()) {
        if ($AllowLock -and !$lockSeen -and [string]::Equals($entry,'installer.lock',[StringComparison]::OrdinalIgnoreCase)) {
            $lockSeen = $true
            continue
        }
        if ($backup -or ![string]::Equals($entry,'daily-smooth-backup.json',[StringComparison]::OrdinalIgnoreCase)) {
            throw "旧版数据目录含非预期项目，请先检查：$Path\$entry"
        }
        $backup = Join-Path $Path $entry
    }
    return $backup
}

function Test-StoreProtection($Acl,$Sddl) {
    $sections = [Security.AccessControl.AccessControlSections]'Owner,Access'
    $wanted = [Security.AccessControl.CommonSecurityDescriptor]::new(($Acl -is [Security.AccessControl.DirectorySecurity]),$false,$Sddl)
    return ($Acl.GetSecurityDescriptorSddlForm($sections).Replace('D:PAI','D:P') -ceq $wanted.GetSddlForm($sections))
}

function Open-InstallerStore($Path) {
    $pin = [Mechrevo.Installer.StoreLease]::new($Path)
    $writer = $null
    $backup = $null
    try {
        $acl = Get-LeaseAcl $pin -Directory
        $legacy = Assert-InstallerAcl $acl $InstallerWriteMask $Path -CheckLegacy
        $sealed = "O:${InstallerAdmins}D:P(A;;FA;;;SY)(A;;FA;;;$InstallerAdmins)(A;;0x1200a9;;;BU)"
        # A non-inheriting seal is the durable intermediate state. If interrupted
        # here, repeat the inventory before enabling inheritance or reading a journal.
        $pending = Test-StoreProtection $acl $sealed
        if ($legacy -or $pending) {
            $writer = $pin.LockForMigration($InstallerAdmins)
            $acl = Get-LeaseAcl $pin -Directory
            $legacy = Assert-InstallerAcl $acl $InstallerWriteMask $Path -CheckLegacy
            $pending = Test-StoreProtection $acl $sealed
            if (!$legacy -and !$pending) { throw "旧版数据目录权限已变化，请重试：$Path" }
            $backupPath = Get-LegacyBackup $pin $Path -AllowLock:$pending
            if ($backupPath) {
                $backup = $pin.OpenBackup()
                Assert-InstallerAcl (Get-LeaseAcl $backup) $InstallerWriteMask $backupPath
                $backup.Protect($sealed)
                $acl = Get-LeaseAcl $backup
                Assert-InstallerAcl $acl $InstallerWriteMask $backupPath
                if (!(Test-StoreProtection $acl $sealed)) { throw "备份文件权限校验失败：$backupPath" }
            }
            if (!$pending) {
                $writer.Protect($sealed)
                if (!(Test-StoreProtection (Get-LeaseAcl $pin -Directory) $sealed)) { throw "数据目录权限校验失败：$Path" }
            }
        }
        $lockSddl = "O:${InstallerAdmins}D:P(A;;FA;;;SY)(A;;FA;;;$InstallerAdmins)"
        $pin.AcquireInstallerLock($lockSddl, !$legacy)
        $lockAcl = Get-LeaseAcl $pin.InstallerLock
        Assert-InstallerAcl $lockAcl $InstallerWriteMask "$Path\installer.lock"
        if ($legacy -or $pending) {
            if (!(Test-StoreProtection $lockAcl $lockSddl)) { throw "安装锁权限校验失败：$Path\installer.lock" }
            if ((Get-LegacyBackup $pin $Path -AllowLock) -cne $backupPath) { throw "旧版数据目录内容已变化，请重新检查：$Path" }
            $protected = $sealed.Replace('(A;;','(A;OICI;')
            $writer.Protect($protected)
            $acl = Get-LeaseAcl $pin -Directory
            Assert-InstallerAcl $acl $InstallerWriteMask $Path
            if (!(Test-StoreProtection $acl $protected)) { throw "数据目录权限校验失败：$Path" }
        }
        return $pin
    } catch { $pin.Dispose(); throw }
    finally {
        if ($backup) { $backup.Dispose() }
        if ($writer) { $writer.Dispose() }
    }
}

function Get-RegisteredCommand {
    $service = Get-CimInstance -ClassName Win32_Service -Filter "Name='MechrevoControl'" -ErrorAction Stop
    if ($service) { return [string]$service.PathName }
}

function Set-ServiceRunning([bool]$Running, [scriptblock]$GetController = { Get-Service -Name MechrevoControl -ErrorAction Stop }, [scriptblock]$SendStop = { [Mechrevo.Installer.Recovery]::Stop() }) {
    $svc = & $GetController
    try {
        if ($Running) {
            if ($svc.Status -notin @('Running','StartPending')) { $svc.Start() }
            $svc.WaitForStatus('Running', [TimeSpan]::FromSeconds(20))
        } else {
            $timer = [Diagnostics.Stopwatch]::StartNew()
            while ($svc.Status -eq 'StartPending') {
                if ($timer.Elapsed.TotalSeconds -ge 20) { throw '服务启动挂起，无法正常停止。' }
                Start-Sleep -Milliseconds 100
                $svc.Refresh()
            }
            if ($svc.Status -notin @('Stopped','StopPending')) { & $SendStop $svc }
            $remaining = [Math]::Max(1, 20000 - $timer.Elapsed.TotalMilliseconds)
            $svc.WaitForStatus('Stopped', [TimeSpan]::FromMilliseconds($remaining))
        }
    } finally { $svc.Dispose() }
}

function Stop-RollbackService($Dir) {
    try { Set-ServiceRunning $false; return } catch {
        $stopError = $_
        if ($_.Exception.GetBaseException() -isnot [ServiceProcess.TimeoutException]) { throw }
    }
    Assert-NoDependentService
    # Only the newly published service may be force-stopped during rollback.
    $filter = "Name='MechrevoControl'"
    $svc = Get-CimInstance Win32_Service -Filter $filter
    if ($svc.PathName -ne (Get-ServiceCommand $Dir)) { throw $stopError }
    if ($svc.State -eq 'Stopped') { return }
    if (!$svc.ProcessId) { throw $stopError }
    $process = [Diagnostics.Process]::GetProcessById($svc.ProcessId)
    try {
        if ($process.MainModule.FileName -ne "$Dir\MechrevoCheck.exe" -or
            (Get-CimInstance Win32_Service -Filter $filter).ProcessId -ne $process.Id) { throw $stopError }
        $process.Kill()
        if (!$process.WaitForExit(5000)) { throw $stopError }
    } finally { $process.Dispose() }
    Set-ServiceRunning $false
}

function New-ProtectedDirectory($Path,[bool]$Private=$false) {
    $security = [Security.AccessControl.DirectorySecurity]::new()
    $sddl='O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)'
    if (!$Private) { $sddl+='(A;OICI;0x1200a9;;;BU)' }
    $security.SetSecurityDescriptorSddlForm($sddl)
    $directory = [IO.DirectoryInfo]::new($Path)
    if ($PSVersionTable.PSEdition -eq 'Core') {
        [IO.FileSystemAclExtensions]::Create($directory,$security)
    } else { $directory.Create($security) }
}

function Invoke-ServiceCommand([string[]]$Arguments,[int[]]$SuccessCodes=@(0)) {
    & (Join-Path ([Environment]::SystemDirectory) 'sc.exe') @Arguments | Out-Host
    if ($LASTEXITCODE -notin $SuccessCodes) { throw "sc.exe $($Arguments[0]) 失败（$LASTEXITCODE）" }
}

function Close-InstalledApps($Dir,$Ops) {
    # Named exits are local to the interactive session. Give both hosts a
    # chance to release their handles before the path-checked SCM-stage fallback.
    Stop-SessionFrontends $Dir $false $Ops.SessionApps $Ops.SignalExit 1000
    foreach ($name in 'MechrevoTray.exe','MechrevoControl.exe') {
        & $Ops.CloseFrontend (Join-Path $Dir $name)
    }
    foreach ($name in 'MechrevoTray.exe','MechrevoControl.exe') {
        & $Ops.VerifyClosed (Join-Path $Dir $name)
    }
}

function Stop-InstalledFrontend([string]$Exe, [scriptblock]$Find={ param($name) [Diagnostics.Process]::GetProcessesByName($name) },[switch]$VerifyOnly) {
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    foreach ($process in (& $Find ([IO.Path]::GetFileNameWithoutExtension($Exe)))) {
        try {
            # Retain the process handle across path verification and termination.
            [void]$process.Handle
            if ($process.HasExited -or ![string]::Equals($process.MainModule.FileName,$Exe,[StringComparison]::OrdinalIgnoreCase)) { continue }
            if ($VerifyOnly) { throw "安装目录应用仍在运行：$Exe，PID $($process.Id)" }
            if ($process.SessionId -ne $session) {
                Write-Host "正在关闭其他会话 $($process.SessionId) 中已核验路径的应用：$Exe，PID $($process.Id)"
            }
            if (!$process.CloseMainWindow() -or !$process.WaitForExit(4000)) {
                if ($process.HasExited) { continue }
                $process.Kill()
                if (!$process.WaitForExit(5000)) { throw "前端未退出：$Exe" }
            }
        } catch {
            if (!$process.HasExited) { throw }
        } finally { $process.Dispose() }
    }
}

function Get-StableService([scriptblock]$Read = { Get-CimInstance Win32_Service -Filter "Name='MechrevoControl'" }) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $svc = & $Read
        if (!$svc) { throw '原服务已消失。' }
        if ($svc.State -in @('Running','Stopped')) { return $svc }
        if ($svc.State -notin @('Start Pending','Stop Pending') -or $timer.Elapsed.TotalSeconds -ge 20) {
            throw "服务状态不允许维护：$($svc.State)"
        }
        Start-Sleep -Milliseconds 150
    } while ($true)
}

function Assert-NoDependentService {
    $svc = Get-Service MechrevoControl -ErrorAction Stop
    try {
        foreach ($dependent in $svc.DependentServices) {
            try { if ($dependent.Status -ne 'Stopped') { throw "请先停止依赖服务：$($dependent.ServiceName)" } }
            finally { $dependent.Dispose() }
        }
    } finally { $svc.Dispose() }
}

function Import-InstallerNative($Directory) {
    if (!('Mechrevo.Installer.Recovery' -as [type])) {
        [void][Reflection.Assembly]::Load([IO.File]::ReadAllBytes((Join-Path $Directory 'InstallerNative.dll')))
    }
}

function Get-RegistrySnapshot($Key) {
    foreach ($name in $Key.GetValueNames()) {
        $kind = $Key.GetValueKind($name).ToString()
        $data = $Key.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        if ($kind -in @('Binary','None')) { $data = [Convert]::ToBase64String($data) }
        if ($kind -eq 'MultiString') { $data = [string[]]@($data) }
        if ($kind -eq 'QWord') { $data = [string]$data }
        [pscustomobject]@{ Name=$name; Kind=$kind; Data=$data }
    }
}

function Read-UninstallEntry {
    $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Registry64')
    try {
        $key = $machine.OpenSubKey($ArpSubKey)
        if (!$key) { return }
        try { return @{ InstallLocation=$key.GetValue('InstallLocation'); Values=@(Get-RegistrySnapshot $key) } }
        finally { $key.Dispose() }
    } finally { $machine.Dispose() }
}

function Restore-RegistryValues($Key,$Values) {
    $names = @{}
    foreach ($v in $Values) {
        $names[$v.Name] = $true
        $data = $v.Data
        switch ($v.Kind) {
            { $_ -in @('Binary','None') } { $data = [Convert]::FromBase64String($data) }
            'DWord' { $data = [int]$data }
            'QWord' { $data = [long]$data }
            'MultiString' { $data = [string[]]$data }
        }
        $Key.SetValue($v.Name,$data,[Microsoft.Win32.RegistryValueKind]$v.Kind)
    }
    foreach ($name in $Key.GetValueNames()) { if (!$names.ContainsKey($name)) { $Key.DeleteValue($name) } }
}

function Set-InstallerArpFields($Key,$Values) {
    foreach ($name in $Values.Keys) {
        $kind = if ($Values[$name] -is [int]) { 'DWord' } else { 'String' }
        $Key.SetValue($name,$Values[$name],[Microsoft.Win32.RegistryValueKind]$kind)
    }
}

function Write-UninstallEntry($Values,[switch]$Restore) {
    $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine','Registry64')
    try {
        if ($null -eq $Values) { $machine.DeleteSubKey($ArpSubKey,$false); return }
        $key = $machine.CreateSubKey($ArpSubKey)
        try {
            if ($Restore) { Restore-RegistryValues $key $Values.Values }
            else { Set-InstallerArpFields $key $Values }
            $key.Flush()
        } finally { $key.Dispose() }
    } finally { $machine.Dispose() }
}

function Test-OwnedStartup($Command,$Dir) {
    if ($Command -isnot [string] -or $Command -notmatch '^\s*(?:"([^"]+)"|([^\s"]+))(?:\s|$)') { return $false }
    $exe = if ($Matches[1]) { $Matches[1] } else { $Matches[2] }
    return (Test-OwnedShortcut $exe $Dir)
}

function Test-OwnedShortcut($Target,$Dir) {
    return ([string]::Equals($Target,"$Dir\MechrevoTray.exe",[StringComparison]::OrdinalIgnoreCase) -or
        [string]::Equals($Target,"$Dir\MechrevoControl.exe",[StringComparison]::OrdinalIgnoreCase))
}

function Set-ShortcutFields($Link,$Dir) {
    $Link.TargetPath = "$Dir\MechrevoTray.exe"
    $Link.Arguments = '--open'
    $Link.IconLocation = "$Dir\MechrevoControl.exe,0"
    $Link.WorkingDirectory = $Dir
}

function Test-LinkUpdate($Path,$Target,$Dir,[bool]$Exists,[bool]$Enabled,[bool]$MigrateOnly) {
    if (!$Exists) { return ($Enabled -and !$MigrateOnly) }
    if (!(Test-OwnedShortcut $Target $Dir)) {
        if ($Enabled) { Write-Warning "保留非本安装目录的快捷方式：$Path，目标为 $Target" }
        return $false
    }
    return (!$MigrateOnly -or $Target -eq "$Dir\MechrevoControl.exe")
}

function Test-StartupUpdate($Current,$Dir,$Command) {
    if ($null -eq $Current) { return ($null -ne $Command) }
    if (Test-OwnedStartup $Current $Dir) { return $true }
    if ($Command) { Write-Warning '保留非本安装目录的 HKCU Run\MechrevoControl，未覆盖登录自启命令。' }
    return $false
}

function Set-InstallerLinks($Dir,[bool]$Common,[bool]$StartMenu,[bool]$Desktop,[switch]$MigrateOnly) {
    $folders = if ($Common) { 'CommonPrograms','CommonDesktopDirectory' } else { 'Programs','DesktopDirectory' }
    $enabled = @($StartMenu,$Desktop)
    for ($i=0; $i -lt 2; $i++) {
        $folder = [Environment]::GetFolderPath($folders[$i])
        if (!$folder) { throw "无法定位快捷方式目录：$($folders[$i])" }
        $path = Join-Path $folder "$ProductName.lnk"
        $exists = Test-Path -LiteralPath $path -ErrorAction Stop
        if ((!$enabled[$i] -or $MigrateOnly) -and !$exists) { continue }
        Assert-NoLinks $path
        $shell = New-Object -ComObject WScript.Shell
        try {
            $link = $shell.CreateShortcut($path)
            try {
                if (!(Test-LinkUpdate $path $link.TargetPath $Dir $exists $enabled[$i] $MigrateOnly)) { continue }
                if ($enabled[$i]) {
                    Set-ShortcutFields $link $Dir
                    $link.Save()
                } else { Invoke-FileRetry { [IO.File]::Delete($path) } }
            } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($link) }
        } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($shell) }
    }
}

function Get-SessionFrontends {
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    $filter = "SessionId=$session AND (Name='MechrevoTray.exe' OR Name='MechrevoControl.exe')"
    foreach ($p in Get-CimInstance Win32_Process -Filter $filter -Property Name,ExecutablePath,ProcessId,CreationDate,CommandLine) {
        $tray = $p.Name -eq 'MechrevoTray.exe'
        $version = $null
        if (!$tray -and $p.ExecutablePath -and $p.CommandLine -match '--allow-elevated') {
            try {
                $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($p.ExecutablePath)
                if ($info.FileVersion) { $version = [version]::new($info.FileMajorPart,$info.FileMinorPart,$info.FileBuildPart) }
            } catch { $version = $null }
        }
        $renderer = $false
        $events = [Mechrevo.Installer.Desktop]::ExitEvents($tray,$p.CommandLine,$version,[ref]$renderer)
        [pscustomobject]@{
            Id=$p.ProcessId
            Path=$p.ExecutablePath
            CreationDate=$p.CreationDate
            CommandLine=$p.CommandLine
            Events=$events
            Renderer=$renderer
            DemoOsd=($tray -and $p.CommandLine -match '(?:^|\s)"?--demo-osd"?(?:\s|$)')
        }
    }
}

function Send-SessionExit($Name) {
    try { $signal = [Threading.EventWaitHandle]::OpenExisting($Name,[Security.AccessControl.EventWaitHandleRights]::Modify) }
    catch [Threading.WaitHandleCannotBeOpenedException] { return }
    catch [UnauthorizedAccessException] { return }
    try { [void]$signal.Set() } finally { $signal.Dispose() }
}

function Test-ProductionApp($App) {
    return ($App.Events -ccontains $TrayExitEvent -or $App.Events -ccontains $WindowExitEvent)
}

function Stop-SessionFrontends($Dir,[bool]$IncludePortable,
    [scriptblock]$Read={ Get-SessionFrontends },[scriptblock]$Signal={ param($name) Send-SessionExit $name },
    [int]$Timeout=3000,[scriptblock]$WaitForUser,[switch]$RequireExit) {
    $selected = {
        (Test-OwnedShortcut $_.Path $Dir) -or ($IncludePortable -and (Test-ProductionApp $_) -and !$_.DemoOsd)
    }
    $all = @(& $Read)
    $old = @($all | Where-Object $selected)
    # A session event is shared by path-independent instances. If ownership is
    # ambiguous, leave it for the held-handle fallback, never signal by name.
    $excluded = @($all | Where-Object { !(& $selected) })
    # Signal both processes before waiting. Event names are case sensitive.
    $sent = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($app in $old) {
        foreach ($name in $app.Events) {
            if (@($excluded | Where-Object { $null -eq $_.Events -or $_.Events -ccontains $name }).Count) { continue }
            if ($sent.Add($name)) { & $Signal $name }
        }
    }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($old.Count) {
        $remaining = $Timeout - $timer.ElapsedMilliseconds
        if ($remaining -le 0) { break }
        Start-Sleep -Milliseconds ([Math]::Min(100L,$remaining))
        $old = @(& $Read | Where-Object $selected)
    }
    if ($RequireExit -and $old.Count) { throw '安装目录中的应用仍在运行，请退出托盘和主窗口后重试卸载。' }
    # Only installed paths are eligible for the subsequent administrator fallback.
    if (@($old | Where-Object { !(Test-OwnedShortcut $_.Path $Dir) }).Count) {
        if (!$WaitForUser -or !(& $WaitForUser) -or
            @(& $Read | Where-Object $selected | Where-Object { !(Test-OwnedShortcut $_.Path $Dir) }).Count) {
            throw '旧便携版仍在运行。请从托盘退出旧版控制台，然后重新运行向导。'
        }
    }
}

function Test-TrayReady {
    try {
        $ready = [Threading.EventWaitHandle]::OpenExisting('Local\MechrevoControl.Tray.HostReady.mechrevo.control.v1',
            [Security.AccessControl.EventWaitHandleRights]::Synchronize)
    } catch [Threading.WaitHandleCannotBeOpenedException] { return $false }
    try { return $ready.WaitOne(0) } finally { $ready.Dispose() }
}

function Get-InstalledHosts($Exe,[scriptblock]$Read) {
    $dir = [IO.Path]::GetDirectoryName($Exe)
    foreach ($app in (& $Read)) {
        if (!(Test-OwnedShortcut $app.Path $dir)) {
            if ($null -eq $app.Events -or (Test-ProductionApp $app)) {
                throw "目录外便携版或无法核验的实例可能占用默认管道，请退出后重试：PID $($app.Id)"
            }
        } elseif ($app.Path -eq $Exe -and $app.Events -ccontains $TrayExitEvent) {
            if (!$app.Id -or $app.CreationDate -isnot [datetime]) { throw '无法确认安装目录中的托盘进程身份。' }
            # Snapshot immutable values. A PID alone can be reused between polls.
            [pscustomobject]@{ Id=$app.Id; Identity=('{0}/{1}' -f $app.Id,$app.CreationDate.ToUniversalTime().Ticks) }
        }
    }
}

function Start-InstalledTray($Exe,$Arguments,[scriptblock]$Read,[scriptblock]$Launch,
    [scriptblock]$Ready,[int]$Timeout=3000) {
    # Recheck after UAC and the service probe, immediately before --open.
    $original = @(Get-InstalledHosts $Exe $Read)
    $process = & $Launch $Exe $Arguments
    if (!$process) { throw "未取得托盘启动进程：$Exe" }
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $previous = $null
        do {
            if ($process.HasExited -and $process.ExitCode -ne 0) { throw "托盘 --open 失败，退出码 $($process.ExitCode)。" }
            $hosts = @(Get-InstalledHosts $Exe $Read)
            $readyNow = $hosts.Count -eq 1 -and (& $Ready)
            # A still-running forwarder cannot borrow another PID's HostReady.
            $exited = $process.HasExited
            if ($exited -and $process.ExitCode -ne 0) { throw "托盘 --open 失败，退出码 $($process.ExitCode)。" }
            if ($exited -and ($original.Count -ne 1 -or
                ($hosts.Count -eq 1 -and $hosts[0].Identity -cne $original[0].Identity))) {
                throw "未确认安装目录中的原托盘宿主，无法确认 --open 转发：$Exe"
            }
            $isResident = $readyNow -and !$exited -and $hosts[0].Id -eq $process.Id
            $isForwarded = $readyNow -and $exited -and $process.ExitCode -eq 0 -and
                $hosts[0].Id -ne $process.Id -and $hosts[0].Identity -ceq $original[0].Identity
            if ($isResident -or $isForwarded) {
                if ($previous -ceq $hosts[0].Identity) {
                    # The named event carries no PID. Recheck ownership after the ready probe.
                    $current = @(Get-InstalledHosts $Exe $Read)
                    if ($current.Count -ne 1 -or $current[0].Identity -cne $previous -or
                        ($isResident -and $process.HasExited)) { throw "未确认安装目录中的托盘宿主持续运行：$Exe" }
                    Write-Host "原生托盘已在当前会话运行：$Exe，PID $($hosts[0].Id)"
                    return
                }
                $previous = $hosts[0].Identity
            } else { $previous = $null }
            Start-Sleep -Milliseconds 200
        } while ($timer.ElapsedMilliseconds -lt $Timeout)
        throw "未确认安装目录中的托盘已在当前会话稳定运行：$Exe"
    } finally { $process.Dispose() }
}

function Test-DailySmoothBackupPresent($Ops) {
    $path = Join-Path $Ops.Store 'daily-smooth-backup.json'
    try {
        $present = & $Ops.BackupPresent $path
        if ($present -isnot [bool]) { throw '备份状态未知。' }
        return $present
    } catch { throw [IO.InvalidDataException]::new("DailySmooth 恢复未确认，无法核对 $path。$_") }
}

function Assert-NoDailySmoothBackup($Ops) {
    if (Test-DailySmoothBackupPresent $Ops) {
        throw [IO.InvalidDataException]::new('DailySmooth 恢复未确认，daily-smooth-backup.json 仍在。请保留服务并关闭日用流畅后重试卸载。')
    }
}

function Restore-DailySmooth($Ops) {
    # IPC v1 reports boolean|null. Only the service removes the backup after
    # verifying the original power settings. Missing values never mean false.
    try {
        $snapshot = & $Ops.Request $false
        if ($snapshot.dailySmooth -isnot [bool]) { throw 'getSnapshot 未返回有效的 dailySmooth。' }
        if ($snapshot.dailySmooth) {
            [void](& $Ops.Request $true)
            $after = & $Ops.Request $false
            if ($after.dailySmooth -isnot [bool] -or $after.dailySmooth) { throw '关闭后读回未确认。' }
        }
    } catch {
        Assert-NoDailySmoothBackup $Ops
        throw [IO.InvalidDataException]::new("DailySmooth 恢复未确认：$_")
    }
    Assert-NoDailySmoothBackup $Ops
    Write-Host '日用流畅已关闭，服务读回已确认。'
}

function Confirm-UninstallPower($Ops) {
    # A limited desktop token cannot read the protected journal or SCM recovery
    # policy. Check current state and backup even on a previously confirmed retry.
    try {
        if ($null -eq (& $Ops.ReadService) -or (& $Ops.ServiceStatus) -eq 'Stopped') {
            Assert-NoDailySmoothBackup $Ops
            return
        }
    } catch [IO.InvalidDataException] { throw }
    catch { throw [IO.InvalidDataException]::new("DailySmooth 恢复未确认，无法核对服务状态。$_") }
    Restore-DailySmooth $Ops
}

function New-WindowsOperations {
    $store = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'MechrevoControl'
    return @{
        Store=$store
        BackupPresent={
            param($path)
            # File.Exists also returns false on access errors. Fail closed instead.
            try { [void][IO.File]::GetAttributes($path); return $true }
            catch [IO.FileNotFoundException] { return $false }
            catch [IO.DirectoryNotFoundException] { return $false }
        }
        ManifestHash=$null
        LoadNative={ param($dir) Import-InstallerNative $dir }
        PinStore={ param($path) Open-InstallerStore $path }
        IsAdmin={ Test-Administrator }
        CheckBoundary={ param($dir) Assert-TargetBoundary $dir }
        Transaction={ param($action) Invoke-MachineTransaction $action -Ops $ops }
        DesktopCleanup={ param($entry,$dir,$remove) Invoke-DesktopCleanup $entry $dir $remove }
        CheckPermissions={ param($path,[bool]$ancestorsOnly) Assert-ProtectedLocation $path -AncestorsOnly:$ancestorsOnly }
        ProtectFile={ param($path) Assert-ProtectedLocation $path }
        CreateDirectory={ param($path,[bool]$private) New-ProtectedDirectory $path $private }
        OpenFile={ param($path,[bool]$readable,$mode) New-InstallerFile $path $readable $mode }
        ReadService={ Get-RegisteredCommand }
        ServiceStatus={ (Get-StableService).State }
        ServiceState={
            $svc = Get-StableService
            [pscustomobject]@{ State=$svc.State; StartMode=$svc.StartMode; Recovery=[Mechrevo.Installer.Recovery]::Capture() }
        }
        CheckDependents={ Assert-NoDependentService }
        ClearRecovery={ [Mechrevo.Installer.Recovery]::Clear() }
        RestoreService={
            param($old,$restartOld)
            $svc = Get-StableService
            if ($old.StartMode -ne $svc.StartMode) {
                $mode = if ($old.StartMode -eq 'Auto') { 'Automatic' } else { 'Manual' }
                Set-Service MechrevoControl -StartupType $mode
            }
            [Mechrevo.Installer.Recovery]::Apply($old.Recovery)
            if ($old.State -eq 'Running' -and $svc.State -ne 'Running' -and !$restartOld) {
                throw '旧服务未由本事务停止，请确认服务状态。'
            }
            if ($old.State -ne $svc.State) { Set-ServiceRunning ($old.State -eq 'Running') }
            $svc = Get-StableService
            if ($svc.State -ne $old.State -or $svc.StartMode -ne $old.StartMode -or [Mechrevo.Installer.Recovery]::Capture() -cne $old.Recovery) { throw '原服务状态尚未恢复。' }
        }
        CloseFrontend={ param($exe) Stop-InstalledFrontend $exe }
        VerifyClosed={ param($exe) Stop-InstalledFrontend $exe -VerifyOnly }
        SessionApps={ Get-SessionFrontends }
        SignalExit={ param($name) Send-SessionExit $name }
        StartService={ Set-ServiceRunning $true }
        StopService={ Set-ServiceRunning $false }
        RollbackStop={ param($dir) Stop-RollbackService $dir }
        CreateService={ param($cmd,$type) New-Service -Name MechrevoControl -BinaryPathName $cmd -StartupType $type | Out-Null }
        ConfigureService={
            param($description,$reset,$actions)
            Invoke-ServiceCommand @('description','MechrevoControl',$description)
            Invoke-ServiceCommand @('failure','MechrevoControl','reset=',$reset,'actions=',$actions)
        }
        WaitAbsent={
            $timer = [Diagnostics.Stopwatch]::StartNew()
            while ([Mechrevo.Installer.Recovery]::Exists()) {
                if ($timer.Elapsed.TotalSeconds -ge 20) { throw '服务已标记删除，请重启后从卸载项重试。' }
                Start-Sleep -Milliseconds 200
            }
        }
        DeleteService={
            Assert-NoDailySmoothBackup $ops
            Invoke-ServiceCommand @('delete','MechrevoControl') @(0,1060,1072)
            & $ops.WaitAbsent
        }
        Publish={ param($from,$to) [IO.Directory]::Move($from,$to) }
        DiscardBackup={ param($path) Remove-CheckedTree $path $ops }
        ReadArp={ Read-UninstallEntry }
        WriteArp={ param($values) Write-UninstallEntry $values }
        RestoreArp={ param($values) Write-UninstallEntry $values -Restore }
        RunUninstaller={
            param($tx)
            & (Join-Path $tx.runnerDir 'Uninstall.ps1') -RunnerTransaction $tx -RunnerOperations $ops
            if ($LASTEXITCODE -ne 0) { throw "卸载尚未完成，请从应用和功能重试。恢复入口：$($tx.runnerDir)\Uninstall.ps1" }
        }
        CommonLinks={ param($dir,$menu,$desktop) Set-InstallerLinks $dir $true $menu $desktop }
        MigrateCommon={ param($dir) Set-InstallerLinks $dir $true $true $true -MigrateOnly }
        UserLinks={ param($dir,$menu,$desktop) Set-InstallerLinks $dir $false $menu $desktop }
        Startup={
            param($cmd,$dir)
            if (!(Test-Path -LiteralPath $RunKey -ErrorAction Stop)) {
                if (!$cmd) { return }
                New-Item $RunKey -Force | Out-Null
            }
            $key = Get-Item -LiteralPath $RunKey
            try {
                $current = $key.GetValue('MechrevoControl',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                if (!(Test-StartupUpdate $current $dir $cmd)) { return }
                if ($cmd) { New-ItemProperty -LiteralPath $RunKey -Name MechrevoControl -Value $cmd -PropertyType String -Force | Out-Null }
                else { Remove-ItemProperty -LiteralPath $RunKey -Name MechrevoControl }
            } finally { $key.Dispose() }
        }
        RemoveSettings={
            $path = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'MechrevoControl\settings.json'
            if ([IO.File]::Exists($path)) { [IO.File]::Delete($path) }
        }
        ExitSession={
            param($dir,$includePortable,$requireExit)
            $waitForUser=$null
            if ($ops.Interactive) {
                $waitForUser={ (Read-Host '请从托盘退出旧版控制台，再按回车继续。输入 N 取消') -notmatch '^(n|否)' }
            }
            Stop-SessionFrontends $dir $includePortable $ops.SessionApps $ops.SignalExit -WaitForUser $waitForUser -RequireExit:$requireExit
        }
        Launch={
            param($exe,$arguments)
            $process = Start-Process -FilePath $exe -ArgumentList $arguments -WorkingDirectory ([IO.Path]::GetDirectoryName($exe)) -PassThru
            [void]$process.Handle
            return $process
        }
        TrayReady={ Test-TrayReady }
        ResumeApp={
            param($exe,$dir,$admin,$arguments)
            $options = @{ FilePath=$exe; WorkingDirectory=$dir }
            if ($arguments) { $options.ArgumentList=$arguments }
            if (!$admin) { Start-Process @options; return }
            # No elevated GUI, even if a direct administrator upgrade fails.
            $data = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $options -Compress)))
            $command = '$ErrorActionPreference="Stop"; $o=ConvertFrom-Json ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String("' +
                $data + '"))); $p=@{FilePath=$o.FilePath;WorkingDirectory=$o.WorkingDirectory}; if($o.ArgumentList){$p.ArgumentList=$o.ArgumentList}; Start-Process @p'
            Invoke-DesktopCommand ('-EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command)))
        }
        Request={ param([bool]$disable) ConvertFrom-Json ([Mechrevo.Installer.Transport]::Request('Mechrevo.Control.v1',$disable,12000)) }
    }
}

function Invoke-MachineTransaction([scriptblock]$Action,[switch]$BothStages,$Ops) {
    if ($BothStages) {
        $mutex = [Threading.Mutex]::new($false,'Local\MechrevoControl-Installer-v1')
        try {
            try { $held=$mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $held=$true }
            if (!$held) { throw '当前会话已有安装或卸载操作。' }
            try { & $Action } finally { $mutex.ReleaseMutex() }
        } finally { $mutex.Dispose() }
    } else {
        $root = $Ops.Store
        Assert-NoLinks $root
        if (![IO.Directory]::Exists($root)) { & $Ops.CreateDirectory $root }
        & $Ops.CheckPermissions $root $true
        $pin = & $Ops.PinStore $root
        try {
            $receipts = @(Get-ChildItem -LiteralPath $Ops.Store -Filter 'cleanup-*.json' -File)
            $orphans = @(Get-ChildItem -LiteralPath $Ops.Store -Directory -Force)
            & $Action
            foreach ($orphan in $orphans) {
                if ($orphan.Name -match '^(?:stage-|uninstall-runner-)([a-f0-9]{32})$' -and
                    ![IO.File]::Exists((Join-Path $Ops.Store "cleanup-$($Matches[1]).json"))) {
                    Remove-CheckedTree $orphan.FullName $Ops
                }
            }
            foreach ($receipt in $receipts) { Clear-CommittedTransaction $receipt.FullName $Ops }
        } finally { $pin.Dispose() }
    }
}

function Get-WindowsPowerShell {
    $system = [Environment]::SystemDirectory
    if (![Environment]::Is64BitProcess -and [Environment]::Is64BitOperatingSystem) { $system = "$env:windir\Sysnative" }
    return Join-Path $system 'WindowsPowerShell\v1.0\powershell.exe'
}

function Write-ElevationFailure([string]$Message,$Name,[bool]$Quiet) {
    [Console]::Error.WriteLine($Message)
    try {
        $map = [IO.MemoryMappedFiles.MemoryMappedFile]::OpenExisting($Name,[IO.MemoryMappedFiles.MemoryMappedFileRights]::Write)
        try {
            $view = $map.CreateViewStream(0,65536,[IO.MemoryMappedFiles.MemoryMappedFileAccess]::Write)
            try {
                if ($Message.Length -gt 16000) { $Message = $Message.Substring(0,16000) + '…' }
                $bytes = [Text.Encoding]::UTF8.GetBytes($Message)
                $view.Write([BitConverter]::GetBytes($bytes.Length),0,4)
                $view.Write($bytes,0,$bytes.Length)
                $view.Flush()
            } finally { $view.Dispose() }
        } finally { $map.Dispose() }
    } catch {
        if (!$Quiet) { [void](Read-Host '按回车关闭') }
    }
}

function Invoke-ElevatedStage([string]$Command,[string[]]$StageArgs,[bool]$Quiet) {
    # Create the diagnostic channel before RunAs. It also works when the store
    # or a payload pin fails validation. No privileged write goes to a caller path.
    $name = 'Local\MechrevoControl-error-' + [guid]::NewGuid().ToString('N')
    $security = [IO.MemoryMappedFiles.MemoryMappedFileSecurity]::new()
    $user = [Security.Principal.WindowsIdentity]::GetCurrent()
    try { $security.SetSecurityDescriptorSddlForm("D:P(A;;GA;;;$($user.User.Value))(A;;GA;;;BA)(A;;GA;;;SY)") }
    finally { $user.Dispose() }
    $map = [IO.MemoryMappedFiles.MemoryMappedFile]::CreateNew($name,65536,'ReadWrite','None',$security,'None')
    try {
        $args64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $StageArgs -Compress)))
        $bootstrap = '$ErrorActionPreference="Stop"; $env:PSModulePath=[IO.Path]::Combine($PSHOME,"Modules");' +
            'function Write-ElevationFailure {' + (Get-Command Write-ElevationFailure).Definition + '};' +
            '$quiet=$' + $Quiet.ToString() + '; try { $a=ConvertFrom-Json ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String("' + $args64 + '")));' +
            $Command + '; exit 0 } catch { Write-ElevationFailure $_.Exception.Message "' + $name + '" $quiet; if ($_.Exception -is [IO.InvalidDataException]) { exit 23 }; exit 1 }'
        $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($bootstrap))
        $arguments = "-NoProfile -OutputFormat Text -ExecutionPolicy Bypass -EncodedCommand $encoded"
        if ($Quiet) { $arguments = '-NonInteractive ' + $arguments }
        $child = Start-Process -FilePath (Get-WindowsPowerShell) -ArgumentList $arguments -Verb RunAs -Wait -PassThru -WorkingDirectory $env:windir
        if ($child.ExitCode -ne 0) {
            $view = $map.CreateViewStream(0,65536,[IO.MemoryMappedFiles.MemoryMappedFileAccess]::Read)
            try {
                $reader = [IO.BinaryReader]::new($view)
                $length = $reader.ReadInt32()
                if ($length -gt 0 -and $length -le 65532) {
                    $bytes = $reader.ReadBytes($length)
                    if ($child.ExitCode -eq 23) { throw [IO.InvalidDataException]::new([Text.Encoding]::UTF8.GetString($bytes)) }
                    throw "管理员阶段失败（$($child.ExitCode)）：$([Text.Encoding]::UTF8.GetString($bytes))"
                }
            } finally { $view.Dispose() }
            if ($child.ExitCode -eq 23) { throw [IO.InvalidDataException]::new('DailySmooth 恢复未确认。') }
            throw "管理员阶段失败（$($child.ExitCode)）。"
        }
    } finally { $map.Dispose() }
}

function Get-DefaultInstallDir {
    $entry = Read-UninstallEntry
    if ($entry) { return $entry.InstallLocation }
    $pf = if ($env:ProgramW6432) { $env:ProgramW6432 } else { $env:ProgramFiles }
    return Join-Path $pf 'MechrevoControl'
}
