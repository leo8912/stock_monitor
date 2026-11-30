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
call %PY% "%~dp0version_tool.py" release
if errorlevel 1 goto FAILED
echo.
pause
exit /b 0
:FAILED
echo.
echo === FAILED === See the message above. Nothing was shipped.
pause
exit /b 1
