@echo off
setlocal
chcp 65001 >nul 2>&1
set "PS=powershell"
set "SCRIPT=%~dp0fix_process_blocker.ps1"
if "%~1"=="--apply" goto apply
if "%~1"=="--restore" goto restore
goto dry

:apply
net session >nul 2>&1
if errorlevel 1 (
  echo.
  echo [!] Administrator rights are required to edit C:\Program Files\MacType.
  echo     Right-click this file -^> "Run as administrator".
  echo     Or do the zero-change A/B test first: just double-click without arguments.
  echo.
  pause
  exit /b 1
)
"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT%" -Apply
echo.
pause
exit /b 0

:restore
if "%~2"=="" (
  echo Usage: %~nx0 --restore "path\to\MacType.ini.bak-YYYYMMDD-HHMMSS"
  pause
  exit /b 1
)
net session >nul 2>&1
if errorlevel 1 (
  echo [!] Administrator rights required. Right-click -^> "Run as administrator".
  pause
  exit /b 1
)
"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT%" -Restore "%~2"
echo.
pause
exit /b 0

:dry
"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT%"
echo.
pause
exit /b 0
