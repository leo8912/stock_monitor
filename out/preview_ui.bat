@echo off
setlocal
set "REPO=D:\code\easyquotation-rs"
set "PY=D:\code\stock\.venv\Scripts\python.exe"
set "EXE=%REPO%\out\dist\stock-app.exe"
set "OUTDIR=%REPO%\out\ui"
if not exist "%EXE%" (
  echo ERROR: %EXE% not found. Run rebuild_and_commit.bat first.
  pause
  exit /b 1
)
if not exist "%PY%" (
  echo ERROR: python not found: %PY%
  pause
  exit /b 1
)
if not exist "%OUTDIR%" mkdir "%OUTDIR%"
cd /d "%REPO%"

echo If an older stock-app is already running, close it first to avoid two taskbar strips.
echo Launching GUI with STOCK_APP_OPEN_SETTINGS=1 ...
set "STOCK_APP_OPEN_SETTINGS=1"
start "stock-app-preview" "%EXE%"

echo Waiting 8s for the settings viewport and the taskbar strip ...
ping -n 9 127.0.0.1 >nul

echo Capturing settings window ...
"%PY%" "scripts\capture_window.py" "%OUTDIR%\settings_latest.png" "mode=settings"
if errorlevel 1 echo       WARN: settings capture failed (window may still be opening).

echo Capturing taskbar strip ...
"%PY%" "scripts\capture_window.py" "%OUTDIR%\taskbar_latest.png" "mode=taskbar"
if errorlevel 1 echo       WARN: taskbar capture failed.

echo.
echo Saved to %OUTDIR%
echo Compare settings_latest.png with ui\preview.html (open in a browser).
echo The GUI is still running - close its windows manually when done.
echo.
pause
exit /b 0
