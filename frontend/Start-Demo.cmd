@echo off
setlocal DisableDelayedExpansion
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "if (([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { Write-Host 'Please start Demo as a standard user.'; exit 1 }"
if errorlevel 1 exit /b 1
start "" /d "%~dp0." "%~dp0MechrevoControl.exe" --demo
