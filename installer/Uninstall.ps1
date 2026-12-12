param(
    [switch]$Unattended, [switch]$RemoveUserData, [string]$InstallDir,
    [switch]$ElevatedStage, [switch]$UserCleanupStage, $RunnerTransaction, $RunnerOperations
)
$ErrorActionPreference = 'Stop'
$env:PSModulePath = Join-Path $PSHOME 'Modules'

# Apps & Features can start its uninstaller already elevated. Run profile cleanup
# with the interactive shell user's limited token, even for over-the-shoulder UAC.
function Invoke-DesktopCleanup($ScriptPath, $Dir, [bool]$RemoveData) {
    $session = (Get-Process -Id $PID).SessionId
    $shellPid = [Mechrevo.Installer.Desktop]::ShellPid()
    if (!$shellPid) {
        if ($session -eq 0) { throw '此会话无交互用户令牌。' }
        throw '请在需要卸载的用户桌面会话中运行 Uninstall.cmd。'
    }
    $explorer = Get-CimInstance Win32_Process -Filter "ProcessId=$shellPid AND SessionId=$session"
    $owner = Invoke-CimMethod -InputObject $explorer -MethodName GetOwnerSid
    if ($owner.ReturnValue -ne 0 -or !$owner.Sid) { throw '无法确定当前桌面用户。' }
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $folder = $scheduler.GetFolder('\')
    $name = 'MechrevoControl-Uninstall-' + [Guid]::NewGuid().ToString('N')
    $definition = $scheduler.NewTask(0)
    $definition.Principal.UserId = $owner.Sid
    $definition.Principal.LogonType = 3 # TASK_LOGON_INTERACTIVE_TOKEN
    $definition.Principal.RunLevel = 0 # TASK_RUNLEVEL_LUA
    $definition.Settings.DisallowStartIfOnBatteries = $false
    $definition.Settings.StopIfGoingOnBatteries = $false
    $action = $definition.Actions.Create(0)
    $action.Path = Join-Path $env:windir 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $action.WorkingDirectory = $env:windir
    $action.Arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "{0}" -UserCleanupStage -Unattended -InstallDir "{1}"' -f $ScriptPath, $Dir
    if ($RemoveData) { $action.Arguments += ' -RemoveUserData' }
    $task = $folder.RegisterTaskDefinition($name, $definition, 2, $owner.Sid, $null, 3)
    try {
        [void]$task.RunEx($null, 4, $session, $null)
        $timer = [Diagnostics.Stopwatch]::StartNew()
        while ($task.State -in @(2,4)) {
            if ($timer.Elapsed.TotalSeconds -gt 70) { $task.Stop(0); throw [IO.InvalidDataException]::new('用户清理超时，无法确认电源恢复结果。') }
            Start-Sleep -Milliseconds 100
        }
        if ($task.LastTaskResult -eq 23) { throw [IO.InvalidDataException]::new('日用流畅恢复未确认。') }
        if ($task.LastTaskResult -ne 0) { throw "用户清理失败（$($task.LastTaskResult)）。" }
    } finally { $folder.DeleteTask($name, 0) }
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
    $ops.Elevate = {
        param($entry,$target)
        Invoke-ElevatedStage '& $a[0] -ElevatedStage -InstallDir $a[1] -Unattended:$quiet' @($entry,$target) $Unattended
    }
    Assert-NoLinks $PSScriptRoot
    Assert-ProtectedLocation (Join-Path $PSScriptRoot 'Uninstall.ps1')
    Assert-ProtectedLocation (Join-Path $PSScriptRoot 'InstallerNative.dll')
    Import-InstallerNative $PSScriptRoot
    if ($UserCleanupStage) {
        if ($admin) { throw '需要普通用户令牌。' }
        try { Restore-DailySmooth $ops } catch { [Console]::Error.WriteLine($_); exit 23 }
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
    [Console]::Error.WriteLine($_.Exception.Message)
    if (!$Unattended -and !$ElevatedStage -and !$UserCleanupStage -and !$RunnerTransaction) { [void](Read-Host '按回车关闭') }
    exit 1
}
