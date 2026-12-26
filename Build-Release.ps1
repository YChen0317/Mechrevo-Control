param()
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -eq 5) {
    $env:PSModulePath = (Join-Path $PSHOME 'Modules') + ';' + $env:PSModulePath
}
$root = $PSScriptRoot
. (Join-Path $root 'installer\InstallerCore.ps1')
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Test-ReleaseZip($Path, $Files) {
    $seen = @{}
    $expectedCrcs = [ReleaseFiles]::ReadZipCentralDirectoryCrcs($Path)
    $archive = [IO.Compression.ZipFile]::OpenRead($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        foreach ($entry in $archive.Entries) {
            $name = $entry.FullName.Replace('\','/')
            if (!$Files.ContainsKey($name) -or $seen.ContainsKey($name)) { throw "Unexpected ZIP entry in $Path : $name" }
            if (!$expectedCrcs.ContainsKey($name)) { throw "Missing central directory CRC in $Path : $name" }
            $seen[$name] = $true
            $stream = $entry.Open()
            try { $hash = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','') }
            finally { $stream.Dispose() }
            if ($hash -ne (Get-FileHash -LiteralPath $Files[$name] -Algorithm SHA256).Hash) {
                throw "ZIP content mismatch in $Path : $name"
            }
            $crcStream = $entry.Open()
            try { $crc = [ReleaseFiles]::ComputeCrc32($crcStream) }
            finally { $crcStream.Dispose() }
            if ($crc -ne $expectedCrcs[$name]) {
                throw "ZIP CRC-32 mismatch in $Path : $name"
            }
        }
        if ($seen.Count -ne $Files.Count -or $expectedCrcs.Count -ne $Files.Count) { throw "Missing entries in $Path" }
    } finally { $sha.Dispose(); $archive.Dispose() }
}


$dist = Join-Path $root 'dist'
[void][IO.Directory]::CreateDirectory($dist)
$lock = [IO.FileStream]::new((Join-Path $dist '.release.lock'),'OpenOrCreate','ReadWrite','None',4096,'DeleteOnClose')
$work = Join-Path $dist ('release-' + [guid]::NewGuid().ToString('N'))
$back = Join-Path $work "Mechrevo-$InstallerVersion.zip"
$front = Join-Path $work "MechrevoControl-Frontend-$InstallerVersion.zip"
$tray = Join-Path $work 'MechrevoTray.exe'
$bundle = Join-Path $work "MechrevoControl-Setup-$InstallerVersion.exe"
$package = Join-Path $work "MechrevoControl-$InstallerVersion.zip"
try {
    [void][IO.Directory]::CreateDirectory($work)
    & (Join-Path $root 'backend\Build.ps1') -OutputZip $back
    & (Join-Path $root 'frontend\Build.ps1') -OutputZip $front
    & (Join-Path $root 'tray\Build.ps1') -OutputExe $tray
    foreach ($exe in $tray,"$root\frontend\build\MechrevoControl.exe","$root\backend\MechrevoCheck.exe") {
        if ([Diagnostics.FileVersionInfo]::GetVersionInfo($exe).FileVersion -cne $InstallerVersion) {
            throw "Component version disagrees with $InstallerVersion : $exe"
        }
    }
    if ($PayloadFiles.Count -ne 15 -or ($PayloadFiles | Sort-Object -Unique).Count -ne 15) {
        throw 'Expected 15 distinct payload files'
    }
    $csc = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    foreach ($class in 'InstallerNative','ReleaseFiles') {
        & $csc /nologo /langversion:5 /utf8output /codepage:65001 /warnaserror+ /target:library /r:System.Web.Extensions.dll "/out:$work\$class.dll" "$root\installer\$class.cs"
        if ($LASTEXITCODE) { throw "$class compilation failed" }
    }
    $backMap = @{}
    $frontMap = @{}
    $packageMap = @{}
    foreach ($file in $BackendFiles) { $backMap[$file] = Join-Path $root "backend\$file" }
    foreach ($file in $UnifiedTools) { $packageMap["backend-tools/$file"] = $backMap[$file] }
    foreach ($file in $StandaloneFrontendFiles) {
        $frontMap[$file] = Join-Path $root "frontend\build\$file"
        $packageMap[$file] = $frontMap[$file]
    }
    $packageMap['MechrevoTray.exe'] = $tray
    foreach ($file in $InstalledScripts + @('Setup.cmd')) {
        $packageMap[$file] = Join-Path $root "installer\$file"
    }
    $packageMap['InstallerNative.dll'] = Join-Path $work 'InstallerNative.dll'
    $core = (Get-FileHash -LiteralPath $packageMap['InstallerCore.ps1']).Hash
    $nativePin = (Get-FileHash -LiteralPath $packageMap['InstallerNative.dll']).Hash
    $utf8 = [Text.UTF8Encoding]::new($true)
    $uninstall = [IO.File]::ReadAllText($packageMap['Uninstall.ps1']).Replace('__CORE_SHA256__',$core).Replace('__NATIVE_SHA256__',$nativePin)
    $packageMap['Uninstall.ps1'] = Join-Path $work 'Uninstall.ps1'
    [IO.File]::WriteAllText($packageMap['Uninstall.ps1'],$uninstall,$utf8)
    $entries = foreach ($file in $PayloadFiles) {
        $hash = (Get-FileHash -LiteralPath $packageMap[$file.Replace('\','/')]).Hash
        "    '$file' = '$hash'"
    }
    $manifest = Join-Path $work 'PayloadManifest.psd1'
    [IO.File]::WriteAllLines($manifest,(@('@{') + $entries + @('}')),$utf8)
    $packageMap['PayloadManifest.psd1'] = $manifest
    $setup = [IO.File]::ReadAllText("$root\installer\Setup.ps1").Replace('__CORE_SHA256__',$core).Replace('__NATIVE_SHA256__',$nativePin).Replace('__MANIFEST_SHA256__',(Get-FileHash $manifest).Hash)
    $packageMap['Setup.ps1'] = Join-Path $work 'Setup.ps1'
    [IO.File]::WriteAllText($packageMap['Setup.ps1'],$setup,$utf8)
    $archive = [IO.Compression.ZipFile]::Open($package, 'Create')
    try {
        foreach ($name in ($packageMap.Keys | Sort-Object)) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$packageMap[$name],$name)
        }
    } finally { $archive.Dispose() }
    $candidates = @($package,$back,$front)
    $digests = @{}
    foreach ($zip in $candidates) { $digests[$zip] = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash }
    [void][Reflection.Assembly]::Load([IO.File]::ReadAllBytes("$work\ReleaseFiles.dll"))
    Test-ReleaseZip $package $packageMap
    Test-ReleaseZip $back $backMap
    Test-ReleaseZip $front $frontMap
    foreach ($zip in $candidates) {
        $out = Join-Path $work ([IO.Path]::GetFileNameWithoutExtension($zip))
        [void][IO.Directory]::CreateDirectory($out)
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $out)
        if ((Get-FileHash -LiteralPath $zip).Hash -ne $digests[$zip]) { throw "Candidate changed during verification: $zip" }
        Write-Host "Verified file SHA-256 and CRC: $zip"
    }
    # The complete, verified ZIP is a managed resource, not a separate download.
    $source = [IO.File]::ReadAllText("$root\installer\SetupBundle.cs").Replace('__ZIP_SHA256__',$digests[$package])
    [IO.File]::WriteAllText("$work\SetupBundle.cs",$source,$utf8)
    $xml = [IO.File]::ReadAllText("$root\frontend\app.manifest").Replace('MechrevoControl.Frontend','MechrevoControl.Setup')
    $manifestPath = "$work\Setup.manifest"
    [IO.File]::WriteAllText($manifestPath,$xml,[Text.UTF8Encoding]::new($false))
    & $csc /nologo /langversion:5 /utf8output /codepage:65001 /warnaserror+ /target:exe /platform:x64 /optimize+ /r:System.IO.Compression.dll "/resource:$package,MechrevoControl.zip" "/out:$bundle" "$work\SetupBundle.cs"
    if ($LASTEXITCODE) { throw 'Single-file installer compilation failed' }
    # Reuse the window's full icon group and asInvoker manifest. Only the
    # existing, pinned machine stage in Setup.ps1 requests UAC.
    [NativeResources]::Stamp($bundle,$InstallerVersion,$manifestPath)
    $embedded = & $bundle --verify
    if ($LASTEXITCODE -ne 0 -or [string]$embedded -cne $digests[$package]) {
        throw 'Embedded package failed verification'
    }
    $candidates += $bundle
    $digests[$bundle] = (Get-FileHash -LiteralPath $bundle -Algorithm SHA256).Hash
    & (Join-Path $root 'backend\Test.ps1')
    & (Join-Path $root 'frontend\Test.ps1') -ReleaseTests
    & (Join-Path $root 'tray\Test.ps1')
    & (Get-WindowsPowerShell) -NoProfile -ExecutionPolicy Bypass -File "$root\installer\Test-Installer.ps1" -PackageRoot (Join-Path $work "MechrevoControl-$InstallerVersion")
    if ($LASTEXITCODE) { throw 'Installer tests failed' }
    $final = @("$dist\MechrevoControl-$InstallerVersion.zip","$root\backend\dist\Mechrevo-$InstallerVersion.zip","$root\frontend\dist\MechrevoControl-Frontend-$InstallerVersion.zip")
    $final += Join-Path $dist ([IO.Path]::GetFileName($bundle))
    $expected = @(foreach ($file in $candidates) { $digests[$file] })
    [ReleaseFiles]::Publish($candidates,$final,$expected)
    try {
        for ($i=0; $i -lt $final.Count; $i++) {
            $hash = (Get-FileHash -LiteralPath $final[$i]).Hash
            if ($hash -ne $expected[$i]) { throw "Published package mismatch: $($final[$i])" }
            Write-Host ("{0}  {1}" -f $hash,$final[$i])
        }
        $lines = @(foreach ($file in $final) {
            '{0}  {1}' -f (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLowerInvariant(), [IO.Path]::GetFileName($file)
        })
        [IO.File]::WriteAllLines("$root\SHA256SUMS.txt", [string[]]$lines, [Text.UTF8Encoding]::new($false))
    } catch { throw "Post-commit verification failed. New packages may already be on disk. No rollback was performed. $_" }
} finally {
    try {
        if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($work)) -eq $dist -and [IO.Path]::GetFileName($work) -match '^release-[a-f0-9]{32}$') {
            Remove-Item -Recurse -Force -LiteralPath $work
        }
    } finally { $lock.Dispose() }
}
