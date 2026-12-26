# Preserve the legacy entry point. All switches now go through the same
# authenticated service transaction and require an explicit SWITCH prompt.
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\MechrevoCheck.exe" --switch-test
if ($LASTEXITCODE) { throw "Service switch test failed ($LASTEXITCODE)" }
