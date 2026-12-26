param([switch]$ReleaseTests)
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\Cargo.ps1" -Tests -ReleaseTests:$ReleaseTests
