@echo off
setlocal DisableDelayedExpansion
rem Mechrevo Control 2.1.0 - isolated demo, standard user
start "" /d "%~dp0." "%~dp0MechrevoControl.exe" --demo
