param([string]$OutputZip)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$srcDir = Join-Path $root 'src'
$buildDir = Join-Path $root 'build'
$distDir = Join-Path $root 'dist'

New-Item -ItemType Directory -Force -Path $buildDir | Out-Null
New-Item -ItemType Directory -Force -Path $distDir | Out-Null

# Generate a clean multi-size .ico using System.Drawing so no binary asset needs separate tooling
$icoPath = Join-Path $buildDir 'MechrevoControl.ico'
Add-Type -AssemblyName System.Drawing
$bmp = New-Object System.Drawing.Bitmap(64, 64)
$g = [System.Drawing.Graphics]::FromImage($bmp)
try {
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.Clear([System.Drawing.Color]::Transparent)
    $bgBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 14, 165, 233))
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::White, 5.0)
    $pen.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $pen.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $pen.LineJoin = [System.Drawing.Drawing2D.LineJoin]::Round
    $g.FillEllipse($bgBrush, 4, 4, 56, 56)
    $pts = [System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF(17, 44)),
        (New-Object System.Drawing.PointF(21, 20)),
        (New-Object System.Drawing.PointF(32, 33)),
        (New-Object System.Drawing.PointF(43, 20)),
        (New-Object System.Drawing.PointF(47, 44))
    )
    $g.DrawLines($pen, $pts)
    $bgBrush.Dispose()
    $pen.Dispose()

    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngBytes = $ms.ToArray()
    $ms.Dispose()

    $fs = [System.IO.File]::Create($icoPath)
    $bw = New-Object System.IO.BinaryWriter($fs)
    $bw.Write([UInt16]0)
    $bw.Write([UInt16]1)
    $bw.Write([UInt16]1)
    $bw.Write([Byte]64)
    $bw.Write([Byte]64)
    $bw.Write([Byte]0)
    $bw.Write([Byte]0)
    $bw.Write([UInt16]1)
    $bw.Write([UInt16]32)
    $bw.Write([UInt32]$pngBytes.Length)
    $bw.Write([UInt32]22)
    $bw.Write($pngBytes)
    $bw.Close()
    $fs.Close()
} finally {
    $g.Dispose()
    $bmp.Dispose()
}

$framework = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319'
$wpf = Join-Path $framework 'WPF'
$csc = Join-Path $framework 'csc.exe'

$sources = Get-ChildItem -Path $srcDir -Filter '*.cs' | Sort-Object Name | Select-Object -ExpandProperty FullName
$outExe = Join-Path $buildDir 'MechrevoControl.exe'
$modelSource = Get-Content -LiteralPath (Join-Path $srcDir 'Models.cs') -Raw -Encoding UTF8
if ($modelSource -notmatch 'public const string Version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"') {
    throw 'AppInfo.Version is missing or invalid'
}
$appVersion = $Matches[1]
$manifest = Join-Path $buildDir 'app.manifest'
[xml]$manifestXml = Get-Content -LiteralPath (Join-Path $root 'app.manifest') -Raw -Encoding UTF8
$manifestXml.assembly.assemblyIdentity.SetAttribute('version', "$appVersion.0")
$manifestXml.Save($manifest)

$cscArgs = @(
    '/nologo',
    '/target:winexe',
    '/platform:x64',
    '/optimize+',
    '/langversion:5',
    '/utf8output',
    '/warnaserror+',
    '/codepage:65001',
    "/out:$outExe",
    "/win32manifest:$manifest",
    "/win32icon:$icoPath",
    "/r:$(Join-Path $wpf 'PresentationCore.dll')",
    "/r:$(Join-Path $wpf 'PresentationFramework.dll')",
    "/r:$(Join-Path $wpf 'WindowsBase.dll')",
    '/r:System.Xaml.dll',
    '/r:System.Core.dll',
    '/r:System.Management.dll',
    '/r:System.Drawing.dll',
    '/r:System.Windows.Forms.dll',
    '/r:System.Web.Extensions.dll'
) + $sources

& $csc @cscArgs
if ($LASTEXITCODE -ne 0) {
    throw "Compilation failed ($LASTEXITCODE)"
}

Copy-Item -Force (Join-Path $root 'Start-Demo.cmd') (Join-Path $buildDir 'Start-Demo.cmd')

$guide = @"
机械革命控制台 Windows 前端 $appVersion (IPC v1)
========================================

1. 实机启动（普通权限，无需管理员）：
   - 支持 MechrevoControl 服务 0.3.1、0.4.0、0.5.0、0.6.0、1.0.0 和 1.1.0，控件按服务报告的能力开放。
   - 统一包请先解压并普通双击 Setup.cmd 安装或升级。可在 Windows「应用和功能」或通过安装目录的 Uninstall.cmd 卸载。独立前端包可直接双击 MechrevoControl.exe。
   - 同目录有 MechrevoTray.exe 时，运行 MechrevoTray.exe --open 可常驻原生托盘并打开主窗口。重复运行会激活窗口。托管时关闭窗口将退出 WPF 进程，最小化保留任务栏入口。
   - 独立前端包不含原生托盘。独立模式默认关闭或最小化主窗口后进入托盘待机。热键提示继续工作，打开主窗口即恢复实时状态。用 --minimized 启动会先获取一次确认快照。
   - 统一版的开始菜单及桌面快捷方式使用 MechrevoTray.exe --open。登录自启只运行托盘，不打开主窗口。
   - 配合 1.1.0 服务，所有状态订阅断开且智能选档关闭后，后台采样间隔为 20 秒。
   - 在「会话快捷控制」中可开启按电源切换刷新率。开启时、下次启动及供电变化时自动应用：插电选最高，离电选不低于 60 Hz 的最低值。当前分辨率需支持至少两个符合条件的刷新率。

2. 演示模式（无需本机服务）：
   - 双击 Start-Demo.cmd 启动（等价于 MechrevoControl.exe --demo）。
   - 界面会显著标注「演示数据」，可测试正常态、双烤参考功耗、读回失败、只读受限、断线/重连、不可用读数、零值读数和热键 OSD。

3. OSD 验证说明：
   - 新配置默认开启热键和会话操作 OSD，可通过托盘或主窗口调整。升级会保留原有设置。
   - 在「设备与传感器」可选择 1.2、1.8 或 2.5 秒的显示时长。
   - 在「会话快捷控制」查看 Wi-Fi、SSID 和蓝牙状态。系统允许时可切换无线电，操作结果以读回为准。写入受限时可打开对应的 Windows 设置页。
"@
[System.IO.File]::WriteAllText((Join-Path $buildDir 'README-运行说明.txt'), $guide, (New-Object System.Text.UTF8Encoding($false)))

$zipPath = if ($OutputZip) { $OutputZip } else { Join-Path $distDir "MechrevoControl-Frontend-$appVersion.zip" }
if (Test-Path $zipPath) {
    Remove-Item -Force $zipPath
}

$stageFiles = @(
    (Join-Path $buildDir 'MechrevoControl.exe'),
    (Join-Path $buildDir 'Start-Demo.cmd'),
    (Join-Path $buildDir 'README-运行说明.txt')
)
Compress-Archive -Path $stageFiles -DestinationPath $zipPath -CompressionLevel Optimal

$hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash
Write-Output "Build succeeded: $outExe"
Write-Output "Package created: $zipPath"
Write-Output "Package SHA-256: $hash"
