param([string]$OutputZip)
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\..\installer\Cargo-Gnu.ps1" -Project $PSScriptRoot
$exe = Join-Path $PSScriptRoot 'MechrevoCheck.exe'
Copy-Item -LiteralPath "$PSScriptRoot\target\release\MechrevoCheck.exe" -Destination $exe -Force
$manifest = Get-Content -LiteralPath "$PSScriptRoot\Cargo.toml" -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$version = $Matches[1]
$blocked = 'd3d|dxgi|d2d|direct2d|opengl32|vulkan|webview2|mscoree|mscorwks|clr'
& "$PSScriptRoot\..\installer\Test-Pe.ps1" -Exe $exe -Version $version -Subsystem 3 -Forbidden $blocked
if ($OutputZip) {
    $files = @('MechrevoCheck.exe','Install.cmd','Update.cmd','Update.ps1','Uninstall.cmd','Probe.cmd',
        'ServiceSwitchTest.cmd','OemPowerTest.cmd','OemPowerTest.ps1','SwitchTest.cmd','SwitchTest.ps1')
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($OutputZip,'Create')
    try {
        foreach ($file in $files) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,"$PSScriptRoot\$file",$file)
        }
    } finally { $zip.Dispose() }
}
