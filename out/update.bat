@echo off
setlocal
set "PY=D:\code\stock\.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python"
if "%~1"=="" (
  echo Usage:
  echo   update.bat "path\to\new\stock-app.exe" [--sha256 HEX]
  echo   rollback.bat                 (restore the previous exe)
  echo.
  pause
  exit /b 1
)
"%PY%" "%~dp0version_tool.py" update %*
if errorlevel 1 goto FAILED
echo.
pause
exit /b 0
:FAILED
echo.
echo === FAILED === The previous exe was restored automatically where possible.
pause
exit /b 1
