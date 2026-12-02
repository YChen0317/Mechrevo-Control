@echo off
setlocal DisableDelayedExpansion
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$ErrorActionPreference='Stop'; $exe=Join-Path $env:ProgramFiles 'MechrevoControl\MechrevoCheck.exe'; if ((Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\MechrevoControl') -or (Test-Path (Join-Path (Split-Path $exe) 'Uninstall.ps1'))) { throw 'Use the top-level Uninstall.cmd for the unified installation.' }; $svc=Get-CimInstance Win32_Service -Filter ('Name='+[char]39+'MechrevoControl'+[char]39); if ($svc.PathName -ne ([char]34+$exe+[char]34+' service')) { throw 'Unexpected service ImagePath.' }; Stop-Service MechrevoControl -ErrorAction Stop; & (Join-Path $env:SystemRoot 'System32\sc.exe') delete MechrevoControl; if ($LASTEXITCODE) {exit 1}; Remove-Item -LiteralPath $exe"
set "result=%errorlevel%"
pause
exit /b %result%
