# =====================================================================
# fix_process_blocker.ps1
# Diagnose / fix the "external process blocked (0xC0000005)" problem.
#
# ROOT CAUSE (measured 2026-11-12):
#   MacType (C:\Program Files\MacType) globally injects MacType64.dll into
#   nearly every process by hooking CreateProcess. WorkBuddy's sandbox-cli.exe
#   also intercepts process creation. The two hooks collide inside
#   CreateProcess -> STATUS_ACCESS_VIOLATION (0xC0000005) before any shell
#   code runs. node.exe is already in MacType's [UnloadDll] list, which is
#   why the IDE host works while Bash / native commands all crash.
#
# FIX: add the tool-chain executables to [UnloadDll] so MacType skips them.
#      Font smoothing for all other apps is unchanged.
#
# USAGE (double-click fix_process_blocker.bat, or run manually):
#   powershell -NoProfile -ExecutionPolicy Bypass -File fix_process_blocker.ps1
#       -> DRY RUN: report only, writes nothing
#   powershell -NoProfile -ExecutionPolicy Bypass -File fix_process_blocker.ps1 -Apply
#       -> backup MacType.ini, append missing entries, report
#   powershell -NoProfile -ExecutionPolicy Bypass -File fix_process_blocker.ps1 -Restore <backup-path>
#       -> restore a previous MacType.ini
#
# SAFETY: never deletes anything; always backs up first; [UnloadDll] is the
#         LAST section in the file so we only APPEND lines at EOF.
# =====================================================================
param(
    [switch]$Apply,
    [string]$Restore
)

$ErrorActionPreference = 'Stop'
$Ini  = 'C:\Program Files\MacType\MacType.ini'
$Entries = @(
    'sandbox-cli.exe',
    'sandbox-center.exe',
    'powershell.exe',
    'pwsh.exe',
    'bash.exe',
    'sh.exe',
    'git.exe',
    'cmd.exe',
    'conhost.exe',
    'cargo.exe',
    'rustc.exe',
    'python.exe',
    'pythonw.exe'
)

function Say([string]$s) { Write-Host $s }

if (-not (Test-Path $Ini)) {
    Say "ERROR: $Ini not found. MacType may not be installed."
    exit 1
}

# --- Restore mode -------------------------------------------------------
if ($Restore) {
    if (-not (Test-Path $Restore)) { Say "ERROR: backup not found: $Restore"; exit 1 }
    $bytes = [System.IO.File]::ReadAllBytes($Restore)
    [System.IO.File]::WriteAllBytes($Ini, $bytes)
    Say "=== RESTORED ==="
    Say "from : $Restore"
    Say "to   : $Ini"
    Say "Restart MacType (MacTray) and WorkBuddy to take effect."
    exit 0
}

# --- Diagnosis ----------------------------------------------------------
$bytes = [System.IO.File]::ReadAllBytes($Ini)
$bom = ($bytes.Length -ge 2 -and $bytes[0] -eq 0xFF -and $bytes[1] -eq 0xFE)
# IMPORTANT: Encoding.GetString() KEEPS the BOM as U+FEFF. Writing that string
# back with File.WriteAllText (which prepends its own preamble) would produce a
# DOUBLE BOM and corrupt the ini. Decode past the BOM, then write with an
# encoding that emits exactly one preamble matching the original format.
# Verification must be byte-level: "abc".StartsWith([string][char]0xFEFF)
# returns TRUE under culture-aware comparison (U+FEFF is ignorable), so it is
# NOT a valid BOM test. Use [System.StringComparison]::Ordinal or read bytes.
if ($bom) {
    $dec = New-Object System.Text.UnicodeEncoding($false, $false)
    $text = $dec.GetString($bytes, 2, $bytes.Length - 2)
    $enc = New-Object System.Text.UnicodeEncoding($false, $true)
} else {
    $enc = New-Object System.Text.UTF8Encoding($false)
    $text = $enc.GetString($bytes)
}
$hasSection = $text -match '(?m)^\s*\[UnloadDll\]'

Say "=== DIAGNOSIS ==="
Say ("ini           : {0}" -f $Ini)
Say ("size / BOM    : {0} bytes / UTF16LE={1}" -f $bytes.Length, $bom)
Say ("UnloadDll     : {0}" -f $(if ($hasSection) { 'present' } else { 'MISSING' }))
$existing = @()
foreach ($line in ($text -split "`r?`n")) {
    $t = $line.Trim().TrimStart(';').Trim()
    if ($t) { $existing += $t.ToLowerInvariant() }
}
$missing = @($Entries | Where-Object { $existing -notcontains $_.ToLowerInvariant() })
Say ("already listed: {0}/{1}" -f ($Entries.Count - $missing.Count), $Entries.Count)
Say ("missing       : {0}" -f $missing.Count)
foreach ($m in $missing) { Say ("  + {0}" -f $m) }

# Live evidence: is MacType actually injected right now?
$self = Get-Process -Id $PID -ErrorAction SilentlyContinue
if ($self) {
    $injected = @($self.Modules | Where-Object { $_.ModuleName -match '(?i)^MacType' } | ForEach-Object { $_.ModuleName })
    Say ("this process  : injected=[{0}]" -f ($injected -join ','))
}
$tray = @(Get-Process -Name 'MacTray' -ErrorAction SilentlyContinue)
Say ("MacTray       : {0} running" -f $(if ($tray.Count -gt 0) { 'YES' } else { 'no' }))

if (-not $Apply) {
    Say ""
    Say "=== DRY RUN (nothing written) ==="
    Say "Quick A/B test, zero file changes:"
    Say "  1. Right-click the MacType tray icon -> Exit / Disable"
    Say "  2. Restart WorkBuddy (injected DLLs live in existing processes)"
    Say "  3. Ask the agent to run: pwd"
    Say "  If it works, the root cause is confirmed."
    Say ""
    Say "Permanent fix: run fix_process_blocker.bat --apply (needs Administrator)."
    exit 0
}

# --- Apply --------------------------------------------------------------
if ($missing.Count -eq 0) {
    Say "=== NOTHING TO DO (all entries already present) ==="
    exit 0
}
if (-not $hasSection) {
    Say "ERROR: [UnloadDll] section not found; refusing to guess the file layout."
    exit 1
}
# We append at EOF, so [UnloadDll] MUST be the last section. Otherwise the
# new entries would silently land in a different section and do nothing.
$sections = @([regex]::Matches($text, '(?m)^\s*\[([^\]]+)\]') | ForEach-Object { $_.Groups[1].Value })
if ($sections.Count -eq 0 -or $sections[-1] -ne 'UnloadDll') {
    Say "ERROR: [UnloadDll] is not the last section (last = '$($sections[-1])')."
    Say "       Appending at EOF would corrupt the ini. Nothing written."
    exit 1
}
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$backup = "$Ini.bak-$stamp"
[System.IO.File]::WriteAllBytes($backup, $bytes)
if (-not (Test-Path $backup) -or (Get-Item $backup).Length -ne $bytes.Length) {
    Say "ERROR: backup verification failed; original file untouched."
    exit 1
}
Say ("backup        : {0}" -f $backup)

$nl = "`r`n"
if ($text -notmatch "`r`n") { $nl = "`n" }
$append = $nl + ($missing -join $nl) + $nl
$newText = $text.TrimEnd("`r", "`n") + $append
[System.IO.File]::WriteAllText($Ini, $newText, $enc)
$check = $enc.GetString([System.IO.File]::ReadAllBytes($Ini))
foreach ($m in $missing) {
    if ($check -notmatch [regex]::Escape($m)) {
        Say "ERROR: verification failed for $m. Restoring backup automatically."
        [System.IO.File]::WriteAllBytes($Ini, $bytes)
        exit 1
    }
}
Say "=== APPLIED ==="
Say ("added         : {0} entries" -f $missing.Count)
Say ("backup        : {0}" -f $backup)
Say ""
Say "NEXT (required, otherwise already-injected DLLs stay loaded):"
Say "  1. Restart MacType: exit MacTray, then start it again from Start Menu"
Say "     (or simply reboot the machine)"
Say "  2. Restart WorkBuddy completely (all WorkBuddy processes)"
Say "  3. Ask the agent to run: pwd"
Say ""
Say "ROLLBACK: fix_process_blocker.bat --restore `"$backup`""
Say "WARNING: MacType stays active for every other app; only these tool"
Say "         executables stop receiving font smoothing (CLI apps have no UI)."
exit 0
