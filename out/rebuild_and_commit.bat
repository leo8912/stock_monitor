@echo off
setlocal
set "REPO=D:\code\easyquotation-rs"
set "CARGO=C:\Users\leo89\.cargo\bin\cargo.exe"
set "PY=D:\code\stock\.venv\Scripts\python.exe"
set "LOG=%REPO%\out\round10_gate.log"
set "RESULT=%REPO%\out\round10_result.txt"
cd /d "%REPO%"
if errorlevel 1 goto FAILED
if not exist "%CARGO%" (
  echo Cannot find cargo.exe: %CARGO%
  goto FAILED
)
where git >nul 2>&1
if errorlevel 1 set "PATH=%PATH%;C:\Program Files\Git\cmd;C:\Program Files (x86)\Git\cmd"
set CARGO_INCREMENTAL=0
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
if not exist "out" mkdir "out"
echo Round 9-14 rebuild gate > "%LOG%"
echo %DATE% %TIME% >> "%LOG%"
echo. >> "%LOG%"

echo [1/9] cargo fmt --all
echo === [1] fmt === >> "%LOG%"
call "%CARGO%" fmt --all >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [2/9] cargo fmt --all -- --check
echo === [2] fmt check === >> "%LOG%"
call "%CARGO%" fmt --all -- --check >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [3/9] cargo clippy --all-targets -- -D warnings
echo === [3] clippy === >> "%LOG%"
call "%CARGO%" clippy --all-targets -- -D warnings >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [4/9] cargo test --workspace --exclude pyeasyquotation
echo === [4] test === >> "%LOG%"
call "%CARGO%" test --workspace --exclude pyeasyquotation >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [5/9] cargo build -p stock-app --release
echo === [5] release build === >> "%LOG%"
call "%CARGO%" build -p stock-app --release >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [6/9] CLI smoke on target exe (before touching out\dist)
echo === [6] smoke === >> "%LOG%"
call "target\release\stock-app.exe" --help >nul 2>&1
if errorlevel 1 goto FAILED
call "target\release\stock-app.exe" --quant-dry-run >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [7/9] copy exe to out\dist
if not exist "out\dist" mkdir "out\dist"
copy /Y "target\release\stock-app.exe" "out\dist\stock-app.exe" >nul
if errorlevel 1 goto FAILED
call "out\dist\stock-app.exe" --help >nul 2>&1
if errorlevel 1 goto FAILED
echo       OK

echo [8/9] git add + local commit (no push, no publish)
echo === [8] git === >> "%LOG%"
call git add -A >> "%LOG%" 2>&1
if errorlevel 1 goto FAILED
call git commit -m "chore(rebuild): local gate passed" >> "%LOG%" 2>&1
if errorlevel 1 echo       (nothing to commit - exe is still updated)
call git log --oneline -2 >> "%LOG%" 2>&1
call git status --porcelain >> "%LOG%" 2>&1
echo       OK

echo [9/9] extra parity gates (non-blocking, warnings only)
if not exist "%PY%" (
  echo       SKIP: python not found: %PY%
  echo === [9] SKIP python not found === >> "%LOG%"
  goto RESULT
)
for %%S in (check_contract.py parity_stage3_exports.py parity_stage4_signals.py parity_stage5_longtail.py check_publish_ready.py) do (
  echo       %%S
  echo === [9] %%S === >> "%LOG%"
  call "%PY%" scripts\%%S >> "%LOG%" 2>&1
  if errorlevel 1 (
    echo       WARN: %%S failed - see log
    echo WARN %%S FAILED >> "%LOG%"
  ) else (
    echo       OK
  )
)

:RESULT
echo === Result === > "%RESULT%"
echo date=%DATE% %TIME% >> "%RESULT%"
for %%F in ("%REPO%\out\dist\stock-app.exe") do echo exe_size=%%~zF >> "%RESULT%"
call git log --oneline -1 >> "%RESULT%" 2>&1
echo gate_log=%LOG% >> "%RESULT%"
echo.
echo === DONE ===
echo Updated exe: %REPO%\out\dist\stock-app.exe
echo Gate log   : %LOG%
echo Result     : %RESULT%
echo.
echo Next: double-click the exe, right-click main window - Settings.
echo       Check: glass theme (deep blue-grey + system blue), 3 tabs
echo       (taskbar / watchlist / appearance); settings is NOT topmost.
echo       Double-click the main window to minimize it; click its taskbar
echo       button to restore, or right-click the taskbar strip and choose
echo       Show main window. No window borders.
echo.
pause
exit /b 0

:FAILED
echo.
echo === FAILED ===
echo A gate above returned non-zero. Old out\dist\stock-app.exe is untouched if the
echo failure happened before step 7. Fix the error below, then run this file again.
echo.
type "%LOG%"
echo.
pause
exit /b 1
