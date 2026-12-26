param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -ne 5 -or $PSVersionTable.PSVersion.Minor -ne 1) { throw 'Windows PowerShell 5.1 required' }
$research = @('analysis\Read-OemIl.ps1','analysis\Get-Dove4PowerMode.ps1')
$utf8 = [Text.UTF8Encoding]::new($false,$true)
$required = @('Build-Release.ps1','tray\Build.ps1','tray\Test.ps1','tray\Cargo.ps1','tray\Measure-Idle.ps1',
    'backend\Build.ps1','backend\Test.ps1','frontend\Build.ps1','frontend\Test.ps1','frontend\Cargo.ps1',
    'installer\Test-Pe.ps1','installer\Cargo-Gnu.ps1','installer\Test-HostedUpgrade.ps1',
    'installer\New-Draft.ps1','installer\Verify-Packages.ps1','analysis\Measure-Native.ps1',
    'installer\InstallerCore.ps1','installer\Setup.ps1','installer\Uninstall.ps1','installer\Test-Installer.ps1')
foreach ($cmd in Get-ChildItem -LiteralPath $Root -Recurse -File -Filter '*.cmd') {
    if ([IO.File]::ReadAllText($cmd.FullName) -match '(?<!\r)\n|\r(?!\n)') { throw "Invalid CMD line endings: $cmd" }
}
foreach ($file in Get-ChildItem -LiteralPath $Root -Recurse -File -Filter '*.ps1') {
    $relative = $file.FullName.Substring($Root.Length+1)
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    if ($utf8.GetString($bytes) -match '[^\x00-\x7f]' -and [BitConverter]::ToString($bytes,0,3) -ne 'EF-BB-BF') { throw "Missing UTF-8 BOM: $file" }
    if ($research -contains $relative) {
        if ([IO.File]::ReadAllText($file.FullName) -notmatch '(?im)^#Requires -Version 7\s*$') { throw "Missing research runtime declaration: $relative" }
        continue
    }
    $tokens = $errors = $null
    [void][Management.Automation.Language.Parser]::ParseFile($file.FullName,[ref]$tokens,[ref]$errors)
    if ($errors.Count) { throw "$file : $($errors -join ' ')" }
    $required = @($required | Where-Object { $_ -ne $relative })
}
if ($required.Count) { throw "Scripts missing from Windows PowerShell 5.1 AST checks: $required" }
