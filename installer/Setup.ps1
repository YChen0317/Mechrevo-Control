param(
    [switch]$Unattended, [switch]$NoShortcuts, [switch]$NoDesktopShortcut,
    [switch]$NoStartup, [switch]$NoLaunch, [string]$InstallDir, [switch]$ElevatedStage
)
$ErrorActionPreference = 'Stop'
$env:PSModulePath = Join-Path $PSHOME 'Modules'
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
$manifestPin = '__MANIFEST_SHA256__'
try {
    Read-PinnedCore (Join-Path $PSScriptRoot 'InstallerNative.dll') $nativePin -Library
    . (Read-PinnedCore (Join-Path $PSScriptRoot 'InstallerCore.ps1') $corePin)
    $admin = Test-Administrator
    if ($Unattended) { Assert-UnattendedPrivilege $admin }
    if (!$InstallDir) { $InstallDir = Get-DefaultInstallDir }
    $dir = Get-InstallPath $InstallDir
    $ops = New-WindowsOperations
    $ops.Interactive = !$Unattended
    $ops.ManifestHash = $manifestPin
    $source = $PSScriptRoot
    $ops.Elevate = {
        param($entry,$target)
        # Carry the already-loaded bootstrap and its pins across UAC. The elevated
        # process never executes a script directly from the extraction directory.
        $command = 'function Read-PinnedCore {' + (Get-Command Read-PinnedCore).Definition + '};' +
            'Read-PinnedCore (Join-Path $a[0] "InstallerNative.dll") $a[4] -Library; . (Read-PinnedCore (Join-Path $a[0] "InstallerCore.ps1") $a[2]); $ops=New-WindowsOperations; $ops.ManifestHash=$a[3];' +
            'Invoke-MachineTransaction -Ops $ops { Install-Machine $a[0] $a[1] $ops }'
        Invoke-ElevatedStage $command @($source,$target,$corePin,$manifestPin,$nativePin) $Unattended
    }
    if ($ElevatedStage) {
        if (!$admin) { throw '管理员阶段需要 Windows 提权。' }
        Invoke-MachineTransaction -Ops $ops { Install-Machine $PSScriptRoot $dir $ops }
        exit 0
    }
    if (!$Unattended) {
        Write-Host "机械革命控制台 $InstallerVersion 将安装或就地升级到 $dir"
        if ($admin) {
            Write-Host '当前为管理员窗口。将按选项创建公共快捷方式，不会以管理员身份启动托盘或主窗口。用户自启可在前端设置中开启。'
        } else {
            Write-Host "开始菜单：$(!$NoShortcuts)   桌面：$(!$NoShortcuts -and !$NoDesktopShortcut)   托盘自启：$(!$NoStartup)   安装后启动：$(!$NoLaunch)"
        }
        $choice = Read-Host '按回车继续，输入 C 自定义选项，输入 N 取消'
        if ($choice -match '^(n|否)') { exit 0 }
        if ($choice -eq 'C') {
            if (!$NoShortcuts) { $NoShortcuts = (Read-Host '创建开始菜单快捷方式？[Y/n]') -match '^(n|否)' }
            if (!$NoShortcuts -and !$NoDesktopShortcut) {
                $NoDesktopShortcut = (Read-Host '同时创建桌面快捷方式？[Y/n]') -match '^(n|否)'
            }
            if (!$admin -and !$NoStartup) { $NoStartup = (Read-Host '登录时自动启动托盘？[Y/n]') -match '^(n|否)' }
            if (!$admin -and !$NoLaunch) { $NoLaunch = (Read-Host '安装后立即启动？[Y/n]') -match '^(n|否)' }
        }
    }
    Invoke-MachineTransaction -BothStages -Ops $ops {
        Invoke-SetupStages $PSScriptRoot $dir $ops -NoShortcuts:$NoShortcuts -NoDesktopShortcut:$NoDesktopShortcut -NoStartup:$NoStartup -NoLaunch:$NoLaunch
    }
    if ($admin) {
        Write-Host '安装已完成。请用普通用户权限启动托盘和主窗口。'
        if (!$NoShortcuts) { Write-Host '请普通双击开始菜单或桌面上的「机械革命控制台」快捷方式。' }
        Write-Host ('启动命令："{0}\MechrevoTray.exe" --open' -f $dir)
        if (!$Unattended) { [void](Read-Host '按回车关闭') }
    } else {
        Write-Host '机械革命控制台安装完成。'
    }
    exit 0
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    if (!$Unattended -and !$ElevatedStage) { [void](Read-Host '按回车关闭') }
    exit 1
}
