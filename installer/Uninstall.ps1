param(
    [switch]$Unattended, [switch]$RemoveUserData, [string]$InstallDir,
    [switch]$ElevatedStage, [switch]$UserCleanupStage, $RunnerTransaction, $RunnerOperations
)
$ErrorActionPreference = 'Stop'
$env:PSModulePath = Join-Path $PSHOME 'Modules'

function Invoke-DesktopCleanup($ScriptPath, $Dir, [bool]$RemoveData) {
    $command = '-File "{0}" -UserCleanupStage -Unattended -InstallDir "{1}"' -f $ScriptPath, $Dir
    if ($RemoveData) { $command += ' -RemoveUserData' }
    Invoke-DesktopCommand $command
}

function Read-PinnedCore($Path,$Pin,[switch]$Library) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $hash = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-','') }
    finally { $sha.Dispose() }
    if ($hash -cne $Pin) { throw '安装器核心 SHA-256 不匹配，请核对发布包。' }
    if ($Library) {
        if (!('Mechrevo.Installer.StoreLease' -as [type])) { [void][Reflection.Assembly]::Load($bytes) }
        return
    }
    return [scriptblock]::Create([Text.Encoding]::UTF8.GetString($bytes).TrimStart([char]0xfeff))
}
$corePin = '__CORE_SHA256__'
$nativePin = '__NATIVE_SHA256__'
try {
    Read-PinnedCore (Join-Path $PSScriptRoot 'InstallerNative.dll') $nativePin -Library
    . (Read-PinnedCore (Join-Path $PSScriptRoot 'InstallerCore.ps1') $corePin)
    $admin = Test-Administrator
    # The desktop cleanup stage already has its intended limited token.
    if ($Unattended -and (!$UserCleanupStage -or $RunnerTransaction)) { Assert-UnattendedPrivilege $admin }
    if ($RunnerTransaction) {
        if (!$admin -or $RunnerTransaction.runnerDir -ne $PSScriptRoot) { throw '卸载恢复入口无效。' }
        Complete-Uninstall $RunnerTransaction $RunnerOperations
        exit 0
    }
    # Both the wrapper and the two PowerShell processes release the install directory.
    Set-Location -LiteralPath $env:windir
    [Environment]::CurrentDirectory = $env:windir
    if (!$InstallDir) { $InstallDir = Get-DefaultInstallDir }
    $dir = Get-InstallPath $InstallDir
    $ops = New-WindowsOperations
    $ops.Interactive = !$Unattended
    $ops.Elevate = {
        param($entry,$target)
        Invoke-ElevatedStage '& $a[0] -ElevatedStage -InstallDir $a[1] -Unattended:$quiet' @($entry,$target) $Unattended
    }
    Assert-NoLinks $PSScriptRoot
    Assert-ProtectedLocation (Join-Path $PSScriptRoot 'Uninstall.ps1')
    Assert-ProtectedLocation (Join-Path $PSScriptRoot 'InstallerNative.dll')
    Import-InstallerNative $PSScriptRoot
    if ($UserCleanupStage) {
        # With UAC disabled even TASK_RUNLEVEL_LUA may receive an elevated
        # interactive token. Never use it to change a profile.
        if ($admin) {
            [Console]::Error.WriteLine('桌面令牌仍有管理员权限，未执行用户清理。')
            exit 25
        }
        try { & $ops.ExitSession $dir $false $true } catch { [Console]::Error.WriteLine($_); exit 24 }
        try { Confirm-UninstallPower $ops } catch { [Console]::Error.WriteLine($_); exit 23 }
        Uninstall-User $dir $ops -RemoveUserData:$RemoveUserData
        exit 0
    }
    if ($ElevatedStage) {
        if (!$admin) { throw '管理员阶段需要 Windows 提权。' }
        Invoke-MachineTransaction -Ops $ops { Uninstall-Machine $dir $ops }
        exit 0
    }
    if (!$Unattended) {
        if ((Read-Host "确认卸载 $dir 中的机械革命控制台？[y/N]") -notmatch '^(y|是)') { exit 0 }
        if (!$RemoveUserData) { $RemoveUserData = (Read-Host '一并删除当前用户的 settings.json？[y/N]') -match '^(y|是)' }
    }
    $uninstaller = $PSCommandPath
    Invoke-MachineTransaction -BothStages -Ops $ops {
        Invoke-UninstallStages $uninstaller $dir $ops -RemoveUserData:$RemoveUserData
    }
    Write-Host '机器卸载已完成，已确认服务、安装目录和卸载项清理完毕。'
    exit 0
} catch {
    if ($ElevatedStage -or $RunnerTransaction) { throw }
    $code = if ($_.Exception -is [IO.InvalidDataException]) { 23 }
            elseif ($_.Exception -is [OperationCanceledException]) { 24 }
            else { 1 }
    [Console]::Error.WriteLine($_.Exception.Message)
    if (!$Unattended -and !$ElevatedStage -and !$UserCleanupStage -and !$RunnerTransaction) { [void](Read-Host '按回车关闭') }
    exit $code
}
