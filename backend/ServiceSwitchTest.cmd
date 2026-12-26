@echo off
setlocal DisableDelayedExpansion
"%~dp0MechrevoCheck.exe" --switch-test
exit /b %ERRORLEVEL%
