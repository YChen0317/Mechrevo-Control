param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
$packages = @(
    'dist\MechrevoControl-Setup-2.1.0.exe',
    'dist\MechrevoControl-2.1.0.zip',
    'backend\dist\Mechrevo-2.1.0.zip',
    'frontend\dist\MechrevoControl-Frontend-2.1.0.zip'
)
$sums = Join-Path $Root 'SHA256SUMS.txt'
$actual = [IO.File]::ReadAllLines($sums,[Text.UTF8Encoding]::new($false,$true))
if ($actual.Count -ne $packages.Count) { throw 'Expected exactly four SHA-256 records' }
foreach ($relative in $packages) {
    $path = Join-Path $Root $relative
    $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    $line = '{0}  {1}' -f $digest,[IO.Path]::GetFileName($path)
    if ($actual -cnotcontains $line) { throw "Missing or incorrect SHA-256 for $relative" }
    Write-Host $line
}
