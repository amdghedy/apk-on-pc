@echo off
rem Double-click this file to start DroidDock.
rem Nothing is installed, no administrator rights are needed.
setlocal
set "ROOT=%~dp0"
set "PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
"%PS%" -NoProfile -STA -ExecutionPolicy Bypass -WindowStyle Hidden -File "%ROOT%app\Main.ps1" -Root "%ROOT%"
if errorlevel 1 (
  echo.
  echo The window could not start. The message above says why.
  echo The same message is saved in droiddock-error.log next to this file.
  pause
)
endlocal
