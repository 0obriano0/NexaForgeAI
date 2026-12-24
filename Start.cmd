@echo off
setlocal
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\NexaForge.ps1" -Mode Dev
set "NEXA_EXIT_CODE=%ERRORLEVEL%"
if not "%NEXA_EXIT_CODE%"=="0" if not "%NEXA_AUTOMATION%"=="1" pause
exit /b %NEXA_EXIT_CODE%
