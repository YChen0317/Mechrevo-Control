param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet(2,3)][int]$Subsystem,
    [Parameter(Mandatory)][string]$Forbidden,
    [string]$Manifest
)
$ErrorActionPreference = 'Stop'
$exe = [IO.Path]::GetFullPath($Exe)
if (-not ('NativeResources' -as [type])) {
    $compiler = [CodeDom.Compiler.CompilerParameters]::new()
    $compiler.GenerateInMemory = $true
    $compiler.CompilerOptions = '/langversion:5 /utf8output /codepage:65001 /warnaserror+'
    foreach ($ref in 'System.dll','System.Drawing.dll') { [void]$compiler.ReferencedAssemblies.Add($ref) }
    Add-Type -TypeDefinition ([IO.File]::ReadAllText("$PSScriptRoot\NativeResources.cs")) -CompilerParameters $compiler
}
[NativeResources]::Stamp($exe,$Version,$Manifest)
$info = [Diagnostics.FileVersionInfo]::GetVersionInfo($exe)
if ($info.FileVersion -cne $Version -or $info.ProductVersion -cne $Version) { throw "Invalid native version for $exe" }

$bytes = [IO.File]::ReadAllBytes($exe)
function Read-Word([int]$offset) { [BitConverter]::ToUInt16($bytes, $offset) }
function Read-Dword([int]$offset) { [BitConverter]::ToUInt32($bytes, $offset) }
$pe = Read-Dword 60
$opt = $pe + 24
if ((Read-Word 0) -ne 0x5A4D -or (Read-Dword $pe) -ne 0x4550 -or
    (Read-Word ($pe+4)) -ne 0x8664 -or (Read-Word $opt) -ne 0x20B -or
    (Read-Word ($opt+68)) -ne $Subsystem -or (Read-Dword ($opt+108)) -lt 15) {
    throw "Expected AMD64 PE32+ Windows subsystem $Subsystem"
}
if ((Read-Dword ($opt+224)) -or (Read-Dword ($opt+228))) { throw 'CLR COM descriptor present' }
$sections = $opt + (Read-Word ($pe+20))
$count = Read-Word ($pe+6)
function Resolve-PeRva([long]$rva) {
    for ($i=0; $i -lt $count; $i++) {
        $s = $sections + $i*40
        $delta = $rva - (Read-Dword ($s+12))
        if ($delta -ge 0 -and $delta -lt (Read-Dword ($s+16))) {
            return (Read-Dword ($s+20)) + $delta
        }
    }
    throw "Unmapped RVA $rva"
}
$imports = @()
$size = Read-Dword ($opt+124)
$start = Resolve-PeRva (Read-Dword ($opt+120))
$terminated = $false
for ($pos=$start; $pos+20 -le $start+$size; $pos+=20) {
    $rva = Read-Dword ($pos+12)
    if (!$rva) { $terminated = $true; break }
    $name = Resolve-PeRva $rva
    $end = [Array]::IndexOf($bytes, [byte]0, [int]$name)
    if ($end -le $name) { throw 'Invalid import name' }
    $imports += [Text.Encoding]::ASCII.GetString($bytes,$name,($end-$name))
}
if (!$terminated -or !$imports.Count) { throw 'Invalid or empty import table' }
$blocked = @($imports | Where-Object { $_ -match $Forbidden })
if ($blocked.Count) { throw "Forbidden static imports in $exe : $blocked" }
Write-Host "$exe $Version | x64 | $($bytes.Length) bytes | native, subsystem $Subsystem"
Write-Host "Imports: $($imports -join ', ')"
Write-Host "SHA-256: $((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)"
