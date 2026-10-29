# Build pyeasyquotation (PyO3 extension) and place it at python/pyeasyquotation.pyd
#
# NOTE: keep this file ASCII-only. Windows PowerShell 5.1 reads BOM-less
# .ps1 files as ANSI, so non-ASCII characters would corrupt the script.
#
# Usage (repo root):
#   powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1 -Python "C:\Python313\python.exe"

param(
    [string]$Python = "D:\code\stock\.venv\Scripts\python.exe"
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$env:PYO3_PYTHON = $Python

if (-not (Test-Path $Python)) {
    Write-Error "Python interpreter not found: $Python"
}

$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
Push-Location $repo
try {
    & $cargo build -p pyeasyquotation --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit=$LASTEXITCODE)" }

    $outDir = Join-Path $repo "python"
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    Copy-Item (Join-Path $repo "target\release\pyeasyquotation.dll") (Join-Path $outDir "pyeasyquotation.pyd") -Force

    Write-Host ""
    Write-Host "built: $outDir\pyeasyquotation.pyd"
    Write-Host ""
    Write-Host "verify:  & '$Python' scripts\verify_bridge.py"
    Write-Host "bench:   & '$Python' scripts\bench_bridge.py"
}
finally {
    Pop-Location
}
