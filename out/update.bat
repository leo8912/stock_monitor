@echo off
setlocal
rem Python auto-discovery: prefer py -3.11, fall back to python on PATH.
set "PY=python"
where py >nul 2>&1
if errorlevel 1 goto PY_READY
py -3.11 -c "import sys" >nul 2>&1
if errorlevel 1 goto PY_READY
set "PY=py -3.11"
:PY_READY
if "%~1"=="" (
  echo Usage:
  echo   update.bat "path\to\new\stock-app.exe" [--sha256 HEX]
  echo   rollback.bat                 (restore the previous exe)
  echo.
  pause
  exit /b 1
)
call %PY% "%~dp0version_tool.py" update %*
if errorlevel 1 goto FAILED
echo.
pause
exit /b 0
:FAILED
echo.
echo === FAILED === The previous exe was restored automatically where possible.
pause
exit /b 1
