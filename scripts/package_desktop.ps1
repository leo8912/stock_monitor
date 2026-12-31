#requires -Version 5.1
<#
.SYNOPSIS
Build, verify, and package the Windows desktop app into a fresh versioned zip.

.DESCRIPTION
Runs repository gates, then builds stock-app release, reads the generated build
version from --help, and writes dist/stock-app-<version>/ plus zip and checksums.
It never copies user data and never deploys to the installed directory.
The source is UTF-8 with BOM so Windows PowerShell 5.1 reads it correctly.

.PARAMETER SkipChecks
Skip fmt, clippy, tests and static Python gates for a repack of the current release build.

.PARAMETER SkipBuild
Do not build; package the existing target\release\stock-app.exe.

.PARAMETER OutputRoot
Output root for package folders and zips. Defaults to <repo>\dist.
#>
param(
    [switch]$SkipChecks,
    [switch]$SkipBuild,
    [string]$PinyinDb = '',
    [string]$OutputRoot = ''
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
if (-not (Test-Path -LiteralPath $cargo)) { throw "cargo.exe not found at $cargo" }
$env:Path = (Join-Path $env:USERPROFILE '.cargo\bin') + ';' + $env:Path

# 拼音源库（名称/全拼/首字母搜索的数据源）。默认取本机 Python 真源仓库的
# stock_monitor\resources\stocks_base.db；也可用 -PinyinDb 指定。缺失时打包出警告，
# 包内程序仍可运行，但只支持代码搜索。
$pinyinDbSource = $null
if ($PinyinDb) {
    $pinyinDbSource = (Resolve-Path -LiteralPath $PinyinDb).Path
} else {
    $defaultPinyin = 'D:\code\stock\_archive\2026-12-31-python-legacy\stock_monitor\resources\stocks_base.db'
    if (Test-Path -LiteralPath $defaultPinyin -PathType Leaf) {
        $pinyinDbSource = $defaultPinyin
    }
}
$started = [DateTime]::UtcNow

function Invoke-Gate {
    param([string]$Label, [string]$Exe, [string[]]$Arguments)
    Write-Host "[gate] $Label"
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Gate failed ($Label), exit $LASTEXITCODE" }
}

if (-not $SkipChecks) {
    Invoke-Gate 'cargo fmt --check' $cargo @('fmt','--all','--','--check')
    Invoke-Gate 'cargo clippy -D warnings' $cargo @('clippy','--workspace','--all-targets','--exclude','pyeasyquotation','--','-D','warnings')
    Invoke-Gate 'cargo test workspace' $cargo @('test','--workspace','--exclude','pyeasyquotation')
    $python = (Get-Command python -ErrorAction SilentlyContinue).Source
    if (-not $python) { throw 'python not found on PATH; required for static gates (or pass -SkipChecks)' }
    Invoke-Gate 'contract' $python @('scripts\check_contract.py')
    Invoke-Gate 'desktop settings IA' $python @('scripts\check_desktop_settings.py')
    Invoke-Gate 'UI spec sync' $python @('out\sync_ui_spec.py','--check')
    Invoke-Gate 'publish readiness' $python @('scripts\check_publish_ready.py')
}

if (-not $SkipBuild) {
    if (-not $env:GPUI_FXC_PATH) {
        $kitsBase = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
        $kits = Join-Path $kitsBase 'Windows Kits\10\bin'
        $fxc = Get-ChildItem -Path (Join-Path $kits '*\x64\fxc.exe') -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | Select-Object -First 1
        if (-not $fxc) { throw "fxc.exe not found under $kits; set GPUI_FXC_PATH to Windows SDK x64 fxc.exe" }
        $env:GPUI_FXC_PATH = $fxc.FullName
    }
    Write-Host "[build] stock-app release (GPUI_FXC_PATH=$env:GPUI_FXC_PATH)"
    Push-Location $repo
    try { & $cargo build -p stock-app --release } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw "Release build failed, exit $LASTEXITCODE" }
}

$exe = Join-Path $repo 'target\release\stock-app.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "Built executable not found: $exe" }
$help = (& $exe --help 2>&1 | Out-String)
if ($LASTEXITCODE -ne 0) { throw "stock-app --help failed, exit $LASTEXITCODE" }
$match = [regex]::Match($help, '\d+\.\d+\.\d+\+build\d+\.\d{8}-\d{6}')
if (-not $match.Success) { throw 'Could not read MAJOR.MINOR.PATCH+buildN.YYYYMMDD-HHMMSS from --help' }
$version = $match.Value
$baseVersion = ($version -split '\+')[0]
$buildMatch = [regex]::Match($version, '\+build(\d+)\.(\d{8}-\d{6})')
$buildNumber = [int]$buildMatch.Groups[1].Value
$buildStamp = $buildMatch.Groups[2].Value
$exeFile = Get-Item -LiteralPath $exe
$sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLowerInvariant()

if (-not $OutputRoot) { $OutputRoot = Join-Path $repo 'dist' }
$OutputRoot = [IO.Path]::GetFullPath($OutputRoot)
New-Item -ItemType Directory -Force -Path $OutputRoot | Out-Null
$folderName = "stock-app-$version"
$staging = Join-Path $OutputRoot $folderName
$zip = Join-Path $OutputRoot ($folderName + '.zip')
if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
New-Item -ItemType Directory -Path $staging | Out-Null

$readme = @"
A股行情监控（桌面版） $version

本包是独立可执行文件，不需要 Python、Node 或安装程序。

使用：
1. 解压整个文件夹到任意目录。
2. 双击 stock-app.exe 启动主窗；也可在命令行运行 stock-app.exe --help 查看动作。
3. 右键主窗或任务栏行情条可打开菜单。设置窗、波浪分析、指标对比由程序按需打开。

数据与配置：
- 程序会在自身所在目录旁保存 config.json、自选股、历史通知等运行数据；本包不包含开发机上的任何用户数据或配置。
- 升级时请保留原目录里的数据和配置，再替换 exe；不要用本包覆盖其他文件夹。

版本：
- 完整运行版本：$version
- 语义版本：$baseVersion
- 构建号：$buildNumber
- 构建时间（UTC+08:00）：$buildStamp
- stock-app.exe SHA-256：$sha

校验：
- SHA256SUMS.txt 列出包内文件的 SHA-256（格式：小写十六进制，两空格，星号，相对路径）。
- 压缩包旁另有 .zip.sha256，可用 certutil -hashfile stock-app-$version.zip SHA256 或 Get-FileHash 复核。
"@
[IO.File]::WriteAllText((Join-Path $staging 'README.txt'), $readme, [Text.UTF8Encoding]::new($true))
Copy-Item -LiteralPath $exe -Destination (Join-Path $staging 'stock-app.exe')
if ($pinyinDbSource) {
    New-Item -ItemType Directory -Force -Path (Join-Path $staging 'resources') | Out-Null
    Copy-Item -LiteralPath $pinyinDbSource -Destination (Join-Path $staging 'resources\stocks_base.db')
    Write-Host "[package] bundled resources\stocks_base.db from $pinyinDbSource"
} else {
    Write-Warning "stocks_base.db not found; package will lack name/pinyin search. Pass -PinyinDb <path>."
}

$manifest = [ordered]@{
    name = 'stock-app'
    version = $version
    semantic_version = $baseVersion
    build_number = $buildNumber
    build_stamp = $buildStamp
    executable = 'stock-app.exe'
    sha256 = $sha
    bytes = [int64]$exeFile.Length
    built_at_utc = $exeFile.LastWriteTimeUtc.ToString('yyyy-MM-ddTHH:mm:ssZ')
    generated_at_utc = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
    platform = 'windows'
    packaged_from = 'cargo build -p stock-app --release'
}
$manifestPath = Join-Path $staging 'version.json'
[IO.File]::WriteAllText($manifestPath, ($manifest | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))

$sumLines = @()
foreach ($file in (Get-ChildItem -LiteralPath $staging -File -Recurse | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | Sort-Object FullName)) {
    $fileHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
    $relative = $file.FullName.Substring($staging.Length).TrimStart('\') -replace '\\', '/'
    $sumLines += ($fileHash + ' *' + $relative)
}
$sums = Join-Path $staging 'SHA256SUMS.txt'
[IO.File]::WriteAllText($sums, ([string]::Join([Environment]::NewLine, $sumLines) + [Environment]::NewLine), [Text.UTF8Encoding]::new($false))

Compress-Archive -LiteralPath $staging -DestinationPath $zip -CompressionLevel Optimal
$zipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash.ToLowerInvariant()
[IO.File]::WriteAllText(($zip + '.sha256'), ($zipHash + '  ' + (Split-Path -Leaf $zip) + [Environment]::NewLine), [Text.UTF8Encoding]::new($false))

# Verify the zip by extracting it away from dist and checking every listed file.
$verifyRoot = Join-Path ([IO.Path]::GetTempPath()) ('stock-app-pkg-verify-' + [guid]::NewGuid().ToString('N'))
Expand-Archive -LiteralPath $zip -DestinationPath $verifyRoot
try {
    $inner = Join-Path $verifyRoot $folderName
    if (-not (Test-Path -LiteralPath $inner)) { throw 'Zip verification failed: package folder missing' }
    $innerExe = Join-Path $inner 'stock-app.exe'
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $innerExe).Hash.ToLowerInvariant() -ne $sha) { throw 'Zip verification failed: executable hash mismatch' }
    $listed = @(Get-Content -LiteralPath (Join-Path $inner 'SHA256SUMS.txt') | Where-Object { $_.Trim() })
    $expectedNames = @('stock-app.exe', 'README.txt', 'version.json')
    if (Test-Path -LiteralPath (Join-Path $inner 'resources\stocks_base.db')) { $expectedNames += 'resources/stocks_base.db' }
    if ($listed.Count -ne $expectedNames.Count) { throw 'Zip verification failed: checksum list incomplete' }
    $listedNames = @()
    foreach ($line in $listed) {
        $m = [regex]::Match($line, '^([0-9a-f]{64}) \*(.+)$')
        if (-not $m.Success) { throw "Bad checksum line: $line" }
        $entryName = $m.Groups[2].Value
        $listedNames += $entryName
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $inner $entryName)).Hash.ToLowerInvariant()
        if ($actual -ne $m.Groups[1].Value) { throw "Zip verification failed for $entryName" }
    }
    foreach ($requiredName in $expectedNames) {
        if ($listedNames -notcontains $requiredName) { throw "Zip verification failed: $requiredName not listed" }
    }
    $parsed = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $inner 'version.json') | ConvertFrom-Json
    if ($parsed.version -ne $version -or $parsed.sha256 -ne $sha -or $parsed.semantic_version -ne $baseVersion -or [int]$parsed.build_number -ne $buildNumber) { throw 'Zip verification failed: manifest mismatch' }
} finally {
    Remove-Item -LiteralPath $verifyRoot -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host ''
Write-Host "PACKAGED stock-app $version"
Write-Host "Folder: $staging"
Write-Host "Zip:    $zip"
Write-Host "SHA256: $zipHash"
Write-Host "Elapsed: $([math]::Round(([DateTime]::UtcNow - $started).TotalSeconds, 1))s"
