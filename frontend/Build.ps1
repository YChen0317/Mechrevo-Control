param([string]$OutputZip)
$ErrorActionPreference = 'Stop'
$version = '2.0.0'
$build = Join-Path $PSScriptRoot 'build'
[void][IO.Directory]::CreateDirectory($build)
& "$PSScriptRoot\Cargo.ps1"
$exe = Join-Path $build 'MechrevoControl.exe'
Copy-Item -LiteralPath "$PSScriptRoot\target\x86_64-pc-windows-msvc\release\MechrevoControl.exe" -Destination $exe -Force
$blocked = 'd3d|dxgi|opengl32|vulkan|webview2|mscoree|mscorwks|clr'
& "$PSScriptRoot\..\installer\Test-Pe.ps1" -Exe $exe -Version $version -Subsystem 2 -Forbidden $blocked -Manifest "$PSScriptRoot\app.manifest"
foreach ($file in 'Start-Demo.cmd','README-运行说明.txt') {
    Copy-Item -LiteralPath "$PSScriptRoot\$file" -Destination "$build\$file" -Force
}
if ($OutputZip) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::Open($OutputZip,'Create')
    try {
        foreach ($file in 'MechrevoControl.exe','Start-Demo.cmd','README-运行说明.txt') {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,"$build\$file",$file)
        }
    } finally { $zip.Dispose() }
}
