param([string]$OutputZip = (Join-Path $PSScriptRoot 'dist\Mechrevo-1.0.0.zip'))
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $framework = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319'
    $mi = Join-Path $env:windir 'Microsoft.NET\assembly\GAC_MSIL\Microsoft.Management.Infrastructure\v4.0_1.0.0.0__31bf3856ad364e35\Microsoft.Management.Infrastructure.dll'
    & (Join-Path $framework 'csc.exe') /nologo /langversion:5 /utf8output /codepage:65001 /warnaserror+ /out:MechrevoCheck.exe "/r:$mi" /r:System.ServiceProcess.dll /r:System.Windows.Forms.dll /r:System.Web.Extensions.dll /r:System.Management.dll ControlService.cs
    if ($LASTEXITCODE -ne 0) { throw "Compilation failed ($LASTEXITCODE)" }
    $files = @('MechrevoCheck.exe','Install.cmd','Update.cmd','Update.ps1','Uninstall.cmd','Probe.cmd','ServiceSwitchTest.cmd','OemPowerTest.cmd','OemPowerTest.ps1','SwitchTest.cmd','SwitchTest.ps1')
    New-Item -ItemType Directory -Path dist -Force | Out-Null
    Compress-Archive -LiteralPath $files -DestinationPath $OutputZip -Force
} finally { Pop-Location }
