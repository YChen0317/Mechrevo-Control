param([switch]$Tests)
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\..\installer\Cargo-Gnu.ps1" -Project $PSScriptRoot -Tests:$Tests
