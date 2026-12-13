param(
    [switch]$LiveVerify
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$srcDir = Join-Path $root 'src'
$testSrc = Join-Path $root 'tests\ClientTests.cs'
$buildDir = Join-Path $root 'build'
New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

$framework = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319'
$csc = Join-Path $framework 'csc.exe'

$coreSources = @(
    (Join-Path $srcDir 'Models.cs'),
    (Join-Path $srcDir 'App.cs'),
    (Join-Path $srcDir 'OsdWindow.cs'),
    (Join-Path $srcDir 'SessionHardware.cs'),
    (Join-Path $srcDir 'SessionWork.cs'),
    (Join-Path $srcDir 'SessionEntry.cs'),
    (Join-Path $srcDir 'MainWindow.cs'),
    (Join-Path $srcDir 'TrayManager.cs'),
    (Join-Path $srcDir 'Theme.cs'),
    (Join-Path $srcDir 'WindowsRadios.cs'),
    (Join-Path $srcDir 'WindowsWlan.cs'),
    (Join-Path $srcDir 'WinKeyLocker.cs'),
    (Join-Path $srcDir 'Formatting.cs'),
    (Join-Path $srcDir 'IpcProtocol.cs'),
    (Join-Path $srcDir 'RevisionTracker.cs'),
    (Join-Path $srcDir 'IDeviceClient.cs'),
    (Join-Path $srcDir 'NamedPipeDeviceClient.cs'),
    (Join-Path $srcDir 'DemoDeviceClient.cs'),
    $testSrc
)

$testExe = Join-Path $buildDir 'ClientTests.exe'
$cscArgs = @(
    '/nologo',
    '/target:exe',
    '/main:ClientTests',
    '/platform:x64',
    '/langversion:5',
    '/utf8output',
    '/warnaserror+',
    '/codepage:65001',
    "/out:$testExe",
    "/r:$(Join-Path $framework 'WPF\PresentationCore.dll')",
    "/r:$(Join-Path $framework 'WPF\PresentationFramework.dll')",
    "/r:$(Join-Path $framework 'WPF\WindowsBase.dll')",
    '/r:System.Xaml.dll',
    '/r:System.Windows.Forms.dll',
    '/r:System.Drawing.dll',
    '/r:System.Core.dll',
    '/r:System.Management.dll',
    '/r:System.Web.Extensions.dll'
) + $(if (-not $LiveVerify) { @('/define:ISOLATED_TESTS') } else { @() }) + $coreSources

& $csc @cscArgs
if ($LASTEXITCODE -ne 0) {
    throw "Test compilation failed ($LASTEXITCODE)"
}

if ($LiveVerify) {
    & $testExe --live
} else {
    & $testExe
}

if ($LASTEXITCODE -ne 0) {
    throw "Tests failed ($LASTEXITCODE)"
}
