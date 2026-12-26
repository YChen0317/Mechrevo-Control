$ErrorActionPreference = 'Stop'
# Includes native powercfg /aliases comparison, fake device trajectories,
# private named-pipe clients, COM ABI, generation and cancellation tests.
& "$PSScriptRoot\..\installer\Cargo-Gnu.ps1" -Project $PSScriptRoot -Tests
$exe = Join-Path $PSScriptRoot 'MechrevoCheck.exe'
if (Test-Path -LiteralPath $exe -PathType Leaf) {
    $out = & $exe --once
    if ($LASTEXITCODE) { throw "Read-only diagnostic failed ($LASTEXITCODE)" }
    $row = $out | ConvertFrom-Json
    if ($row.serviceVersion -cne '2.0.1' -or $row.revision -ne 1 -or !$row.instanceId -or
        $row.deviceGeneration -ne 0 -or $null -ne $row.keyboardBacklight) {
        throw 'Unexpected --once snapshot'
    }
    Write-Host 'Read-only --once snapshot verified.'
}
