@echo off
rem Takes YumeMiru off this PC. What it does is in setup\uninstall.ps1.
if not exist "%~dp0setup\uninstall.ps1" (
  echo The folder "setup" isn't here any more. Delete this folder yourself: YumeMiru has nothing outside of it,
  echo except its line in the list of programs that start with Windows and its shortcut in the Start menu, if you
  echo switched them on. They do nothing without the program.
  pause
  exit /b 1
)
rem A newer PowerShell may have left its own folders of modules here.
set "PSModulePath="
rem A folder can't be deleted while a window works in it.
cd /d "%SystemRoot%"
rem When its window is closed, PowerShell ends with a number below 0. That's an error too.
rem One line, because Windows reads this file line by line and it's gone at the end of it.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup\uninstall.ps1" %* & if errorlevel 1 (pause) else if errorlevel 0 (pause & (goto) 2>nul & del "%~f0" & rd "%~dp0" 2>nul) else (pause)
