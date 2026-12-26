param([string]$OutputExe = (Join-Path $PSScriptRoot 'build\MechrevoTray.exe'))
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\Cargo.ps1"
$exe = [IO.Path]::GetFullPath($OutputExe)
[void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($exe))
Copy-Item -LiteralPath "$PSScriptRoot\target\release\MechrevoTray.exe" -Destination $exe -Force
$manifest = Get-Content -LiteralPath "$PSScriptRoot\Cargo.toml" -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$version = $Matches[1]
$blocked = 'd3d|dxgi|d2d|direct2d|opengl32|vulkan|wbem|wmi|fastprox|pdh|clr|mscoree|mscorwks|webview2'
& "$PSScriptRoot\..\installer\Test-Pe.ps1" -Exe $exe -Version $version -Subsystem 2 -Forbidden $blocked
Write-Output $exe
