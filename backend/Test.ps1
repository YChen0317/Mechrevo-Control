$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    $csc = Join-Path $env:windir 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $mi = Join-Path $env:windir 'Microsoft.NET\assembly\GAC_MSIL\Microsoft.Management.Infrastructure\v4.0_1.0.0.0__31bf3856ad364e35\Microsoft.Management.Infrastructure.dll'
    $testExe = Join-Path $PSScriptRoot 'tests\BackendTests.exe'
    & $csc /nologo /langversion:5 /utf8output /codepage:65001 /warnaserror+ /main:BackendTests "/out:$testExe" "/r:$mi" /r:System.ServiceProcess.dll /r:System.Windows.Forms.dll /r:System.Web.Extensions.dll /r:System.Management.dll ControlService.cs tests\BackendTests.cs
    if ($LASTEXITCODE -ne 0) { throw 'Test compilation failed' }
    & $testExe
    if ($LASTEXITCODE -ne 0) { throw 'Backend tests failed' }
} finally { Pop-Location }

