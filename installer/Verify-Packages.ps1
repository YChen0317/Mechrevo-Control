param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\InstallerCore.ps1"
if ($InstallerVersion -cnotmatch '^\d+\.\d+\.\d+$') { throw 'Invalid installer version' }
$packages = @(
    "dist\MechrevoControl-$InstallerVersion.zip",
    "backend\dist\Mechrevo-$InstallerVersion.zip",
    "frontend\dist\MechrevoControl-Frontend-$InstallerVersion.zip"
)
$sums = Join-Path $Root 'SHA256SUMS.txt'
$actual = [IO.File]::ReadAllLines($sums,[Text.UTF8Encoding]::new($false,$true))
if ($actual.Count -ne $packages.Count) { throw 'Expected exactly three SHA-256 records' }
foreach ($relative in $packages) {
    $path = Join-Path $Root $relative
    $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    $line = '{0}  {1}' -f $digest,[IO.Path]::GetFileName($path)
    if ($actual -cnotcontains $line) { throw "Missing or incorrect SHA-256 for $relative" }
    Write-Host $line
}
