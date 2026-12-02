param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -ne 5 -or $PSVersionTable.PSVersion.Minor -ne 1) { throw 'Windows PowerShell 5.1 required' }
$excluded = @('analysis\Read-OemIl.ps1','analysis\Get-Dove4PowerMode.ps1')
$utf8 = [Text.UTF8Encoding]::new($false,$true)
foreach ($file in Get-ChildItem -LiteralPath $Root -Recurse -File -Filter '*.ps1') {
    $relative = $file.FullName.Substring($Root.Length+1)
    if ($excluded -contains $relative) {
        if ([IO.File]::ReadAllText($file.FullName) -notmatch '(?im)^#Requires -Version 7\s*$') { throw "Missing research exception declaration: $relative" }
        continue
    }
    $tokens = $errors = $null
    [void][Management.Automation.Language.Parser]::ParseFile($file.FullName,[ref]$tokens,[ref]$errors)
    if ($errors.Count) { throw "$file : $($errors -join ' ')" }
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    if ($utf8.GetString($bytes) -match '[\u3400-\u9fff]' -and [BitConverter]::ToString($bytes,0,3) -ne 'EF-BB-BF') { throw "Missing UTF-8 BOM: $file" }
}
