$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'Cargo.ps1') -Tests
