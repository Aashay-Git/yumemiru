@echo off
rem Fetches everything YumeMiru needs. What it does is in setup\setup.ps1.
if not exist "%~dp0setup\setup.ps1" (
  echo Unpack the whole zip file first, then start Setup.cmd from the unpacked folder.
  pause
  exit /b 1
)
rem A newer PowerShell may have left its own folders of modules here.
set "PSModulePath="
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup\setup.ps1" %*
pause
