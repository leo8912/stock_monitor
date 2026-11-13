@echo off
setlocal
set "PY=D:\code\stock\.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python"
"%PY%" "%~dp0version_tool.py" rollback
if errorlevel 1 goto FAILED
echo.
pause
exit /b 0
:FAILED
echo.
echo === FAILED === See the message above.
pause
exit /b 1
