@echo off
setlocal
rem 路径相对本脚本 + PATH 发现；不硬编码开发机绝对路径。
set "REPO=%~dp0.."
for %%I in ("%REPO%") do set "REPO=%%~fI"
cd /d "%REPO%"
if errorlevel 1 goto FAILED

where cargo >nul 2>&1
if errorlevel 1 (
  echo Cannot find cargo in PATH. Add %%USERPROFILE%%\.cargo\bin to PATH.
  goto FAILED
)
where git >nul 2>&1
if errorlevel 1 (
  echo Cannot find git in PATH.
  goto FAILED
)
set "PY=python"
where py >nul 2>&1
if errorlevel 1 goto PY_READY
py -3.11 -c "import sys" >nul 2>&1
if errorlevel 1 goto PY_READY
set "PY=py -3.11"
:PY_READY

set "LOG=%REPO%\out\round10_gate.log"
set "RESULT=%REPO%\out\round10_result.txt"
set CARGO_INCREMENTAL=0
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
if not exist "out" mkdir "out"
echo Round 9-14 rebuild gate > "%LOG%"
echo %DATE% %TIME% >> "%LOG%"
echo. >> "%LOG%"
echo python=%PY% >> "%LOG%"

echo [1/8] cargo fmt --all -- --check
echo === [1] fmt check === >> "%LOG%"
call cargo fmt --all -- --check >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [2/8] cargo clippy --all-targets -- -D warnings
echo === [2] clippy === >> "%LOG%"
call cargo clippy --all-targets -- -D warnings >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [3/8] cargo test --workspace --exclude pyeasyquotation
echo === [3] test === >> "%LOG%"
call cargo test --workspace --exclude pyeasyquotation >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [4/8] cargo build -p stock-app --release
echo === [4] release build === >> "%LOG%"
call cargo build -p stock-app --release >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [5/8] CLI smoke on target exe (before touching out\dist)
echo === [5] smoke === >> "%LOG%"
call "target\release\stock-app.exe" --help >nul 2>&1
if errorlevel 1 goto FAILED
call "target\release\stock-app.exe" --quant-dry-run >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [6/8] copy exe to out\dist
if not exist "out\dist" mkdir "out\dist"
copy /Y "target\release\stock-app.exe" "out\dist\stock-app.exe" >nul
if errorlevel 1 goto FAILED
call "out\dist\stock-app.exe" --help >nul 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [7/8] Python gates (BLOCKING: any failure is fatal)
for %%S in (check_contract.py parity_stage3_exports.py parity_stage4_signals.py parity_stage5_longtail.py check_publish_ready.py) do (
  echo       %%S
  echo === [7] %%S === >> "%LOG%"
  call %PY% scripts\%%S >> "%LOG%" 2>&1
  if errorlevel 1 goto FAILED
  echo       OK
)
echo === [7] sync_ui_spec.py --check === >> "%LOG%"
call %PY% out\sync_ui_spec.py --check >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [8/8] result (NO auto commit)
echo === Result === > "%RESULT%"
echo date=%DATE% %TIME% >> "%RESULT%"
for %%F in ("%REPO%\out\dist\stock-app.exe") do echo exe_size=%%~zF >> "%RESULT%"
echo gate_log=%LOG% >> "%RESULT%"
echo.
echo === DONE: all gates passed ===
echo Updated exe: %REPO%\out\dist\stock-app.exe
echo Gate log   : %LOG%
echo Result     : %RESULT%
echo.
echo Commit is NOT automatic. Stage only the rebuilt artifacts explicitly:
echo   git add -- out/dist/stock-app.exe
echo   git commit -m "chore(rebuild): local gate passed"
pause
exit /b 0

:FAILED
echo.
echo === FAILED ===
echo A gate above returned non-zero. This script never commits on failure.
echo Fix the error below (see %LOG%), then run this file again.
echo.
type "%LOG%"
echo.
pause
exit /b 1
