@echo off
setlocal
set "PY=D:\code\stock\.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python"
"%PY%" "%~dp0sync_ui_spec.py"
if errorlevel 1 goto FAILED
echo.
echo Open ui\preview.html in a browser, then compare with out\ui\settings_latest.png
pause
exit /b 0
:FAILED
echo.
echo === FAILED === Fix ui\settings.spec.js and run again.
pause
exit /b 1
