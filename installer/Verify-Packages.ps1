param([Parameter(Mandatory)][string]$Root)
$ErrorActionPreference = 'Stop'
$packages = @(
    'dist\MechrevoControl-2.0.0.zip',
    'backend\dist\Mechrevo-2.0.0.zip',
    'frontend\dist\MechrevoControl-Frontend-2.0.0.zip'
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
