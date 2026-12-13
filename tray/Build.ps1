param([string]$OutputExe = (Join-Path $PSScriptRoot 'build\MechrevoTray.exe'))
$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'Cargo.ps1')
$exe = [IO.Path]::GetFullPath($OutputExe)
$dir = [IO.Path]::GetDirectoryName($exe)
New-Item -Path $dir -ItemType Directory -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target\release\MechrevoTray.exe') -Destination $exe -Force

# Native RT_VERSION without a resource compiler or a runtime dependency.
if (-not ('TrayVersionResource' -as [type])) {
    $options = @{}
    if ($PSVersionTable.PSVersion.Major -eq 5) {
        $compiler = [CodeDom.Compiler.CompilerParameters]::new()
        $compiler.GenerateInMemory = $true
        $compiler.CompilerOptions = '/langversion:5 /utf8output /codepage:65001 /warnaserror+'
        [void]$compiler.ReferencedAssemblies.Add('System.dll')
        $options.CompilerParameters = $compiler
    }
    Add-Type @options -TypeDefinition @'
using System;
using System.IO;
using System.Text;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class TrayVersionResource {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr BeginUpdateResource(string path, bool clear);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool UpdateResource(IntPtr h, IntPtr type, IntPtr id, ushort lang, byte[] data, uint length);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    static extern bool EndUpdateResource(IntPtr h, bool discard);
    static byte[] Block(string key, bool text, byte[] value, params byte[][] children) {
        using (var ms = new MemoryStream())
        using (var w = new BinaryWriter(ms)) {
            w.Write((ushort)0);
            w.Write((ushort)(text ? value.Length / 2 : value.Length));
            w.Write((ushort)(text ? 1 : 0));
            w.Write(Encoding.Unicode.GetBytes(key + "\0"));
            while (ms.Position % 4 != 0) w.Write((byte)0);
            w.Write(value);
            foreach (var b in children) {
                while (ms.Position % 4 != 0) w.Write((byte)0);
                w.Write(b);
            }
            ms.Position = 0;
            w.Write(checked((ushort)ms.Length));
            return ms.ToArray();
        }
    }
    static byte[] Field(string key, string s) {
        return Block(key, true, Encoding.Unicode.GetBytes(s + "\0"));
    }
    public static void Stamp(string path, string version) {
        Version v = new Version(version);
        uint hi = (uint)(v.Major << 16 | v.Minor), lo = (uint)(v.Build << 16);
        uint[] info = {0xFEEF04BD,0x10000,hi,lo,hi,lo,0x3F,0,0x40004,1,0,0,0};
        byte[] fixedInfo = new byte[info.Length * 4], empty = new byte[0];
        Buffer.BlockCopy(info, 0, fixedInfo, 0, fixedInfo.Length);
        byte[] table = Block("040904B0",true,empty,Field("FileVersion",version),Field("ProductVersion",version),
            Field("FileDescription","MechrevoTray"),Field("OriginalFilename","MechrevoTray.exe"));
        byte[] bytes = Block("VS_VERSION_INFO",false,fixedInfo,Block("StringFileInfo",true,empty,table),
            Block("VarFileInfo",true,empty,Block("Translation",false,new byte[]{9,4,176,4})));
        IntPtr h = BeginUpdateResource(path,false);
        if (h == IntPtr.Zero) throw new Win32Exception();
        if (!UpdateResource(h,(IntPtr)16,(IntPtr)1,0x409,bytes,(uint)bytes.Length)) {
            var e = new Win32Exception();
            EndUpdateResource(h,true);
            throw e;
        }
        if (!EndUpdateResource(h,false)) throw new Win32Exception();
    }
}
'@
}
$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$version = $Matches[1]
[TrayVersionResource]::Stamp($exe, $version)
if ([Diagnostics.FileVersionInfo]::GetVersionInfo($exe).FileVersion -ne $version) { throw 'Incorrect file version' }

# Parse the PE32+ import descriptors, not strings from the executable body.
$bytes = [IO.File]::ReadAllBytes($exe)
function Read-Word([int]$offset) { [BitConverter]::ToUInt16($bytes, $offset) }
function Read-Dword([int]$offset) { [BitConverter]::ToUInt32($bytes, $offset) }
$pe = Read-Dword 60
$opt = $pe + 24
if ((Read-Word 0) -ne 0x5A4D -or (Read-Dword $pe) -ne 0x4550 -or
    (Read-Word ($pe+4)) -ne 0x8664 -or (Read-Word $opt) -ne 0x20B -or
    (Read-Word ($opt+68)) -ne 2) { throw 'Expected x64 Windows GUI executable' }
$sections = $opt + (Read-Word ($pe+20))
$count = Read-Word ($pe+6)
function Resolve-TrayRva([long]$rva) {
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
$start = Resolve-TrayRva (Read-Dword ($opt+120))
$terminated = $false
for ($pos=$start; $pos+20 -le $start+$size; $pos+=20) {
    $rva = Read-Dword ($pos+12)
    if (!$rva) { $terminated = $true; break }
    $name = Resolve-TrayRva $rva
    $end = [Array]::IndexOf($bytes, [byte]0, [int]$name)
    if ($end -le $name) { throw 'Invalid import name' }
    $imports += [Text.Encoding]::ASCII.GetString($bytes,$name,($end-$name))
}
if (!$terminated -or !$imports.Count) { throw 'Invalid or empty import table' }
$blocked = @($imports | Where-Object { $_ -match 'd3d|dxgi|d2d|direct2d|wbem|wmi|fastprox|pdh|clr|mscoree|mscorwks|webview2' })
if ($blocked.Count -or (Read-Dword ($opt+224))) { throw "Forbidden imports or CLR header: $blocked" }
Write-Output "MechrevoTray $version | Windows GUI (x64) | $($bytes.Length) bytes"
Write-Output "Imports: $($imports -join ', ')"
Write-Output "SHA-256: $((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)"
Write-Output $exe
