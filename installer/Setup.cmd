@echo off
setlocal EnableDelayedExpansion
set "cmdcmdline="
set "MechrevoWrapperInvocation=!cmdcmdline!"
setlocal DisableDelayedExpansion
set "ps=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if exist "%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe" set "ps=%SystemRoot%\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
set "MechrevoWrapperPath=%~f0"
"%ps%" -NoProfile -Command "$s=$env:MechrevoWrapperInvocation; $q=[char]34; if ($s -match '^(?:\x22[^\x22]+\x22|[^\s\x22]+)\s+(?:(?:/d|/s|/v:off)\s+)*/c\s+(.+?)\s*$') { $c=$Matches[1]; if ($c.StartsWith([string]$q+$q) -and $c.EndsWith($q)) { $c=$c.Substring(1,$c.Length-2).TrimEnd() }; $p=$env:MechrevoWrapperPath; if ($c -in @($p,([string]$q+$p+$q))) {exit 0} }; exit 2"
if not errorlevel 1 goto launch
chcp 65001 >nul
echo 命令行传参请直接调用 Setup.ps1 / Uninstall.ps1。
exit /b 2
:launch
cd /d "%SystemRoot%" || exit /b 1
"%ps%" -NoProfile -ExecutionPolicy Bypass -File "%~dp0Setup.ps1"
exit /b %errorlevel%
