param(
    [Parameter(Mandatory = $true)][string]$OutFile,
    [int]$ProcessId = 0,
    [string]$Title = "GPUI",
    [string]$ClassName = "Zed::Window",
    [switch]$NoScreenshot
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms

if (-not ("ProbeWin32" -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public sealed class ProbeWindowInfo {
    public long Handle { get; set; }
    public uint ProcessId { get; set; }
    public string Title { get; set; }
    public string ClassName { get; set; }
    public int X { get; set; }
    public int Y { get; set; }
    public int Width { get; set; }
    public int Height { get; set; }
    public int ClientX { get; set; }
    public int ClientY { get; set; }
    public int ClientWidth { get; set; }
    public int ClientHeight { get; set; }
}

public static class ProbeWin32 {
    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [StructLayout(LayoutKind.Sequential)] private struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] private struct POINT { public int X, Y; }
    [DllImport("user32.dll")] private static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lParam);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] private static extern bool ClientToScreen(IntPtr hWnd, ref POINT point);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr hWnd, int command);
    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError = true)] private static extern bool SetWindowPos(IntPtr hWnd, IntPtr insertAfter, int x, int y, int cx, int cy, uint flags);

    public static void EnablePerMonitorDpi() {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
    }

    public static ProbeWindowInfo[] Find(uint pid, string titlePart, string classFilter) {
        var found = new List<ProbeWindowInfo>();
        EnumWindows((hWnd, _) => {
            if (!IsWindowVisible(hWnd)) return true;
            uint windowPid; GetWindowThreadProcessId(hWnd, out windowPid);
            if (pid != 0 && windowPid != pid) return true;
            var cls = new StringBuilder(256);
            GetClassName(hWnd, cls, cls.Capacity);
            string className = cls.ToString();
            if (!String.IsNullOrEmpty(classFilter) && className != classFilter) return true;
            var titleBuffer = new StringBuilder(512);
            GetWindowText(hWnd, titleBuffer, titleBuffer.Capacity);
            string title = titleBuffer.ToString();
            if (title.IndexOf(titlePart, StringComparison.OrdinalIgnoreCase) < 0) return true;
            RECT outer; GetWindowRect(hWnd, out outer);
            RECT client; GetClientRect(hWnd, out client);
            POINT origin = new POINT();
            ClientToScreen(hWnd, ref origin);
            found.Add(new ProbeWindowInfo {
                Handle = hWnd.ToInt64(), ProcessId = windowPid, Title = title, ClassName = className,
                X = outer.Left, Y = outer.Top, Width = outer.Right - outer.Left, Height = outer.Bottom - outer.Top,
                ClientX = origin.X, ClientY = origin.Y,
                ClientWidth = client.Right - client.Left, ClientHeight = client.Bottom - client.Top,
            });
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    public static void BringToFront(long handle) {
        var h = new IntPtr(handle);
        ShowWindow(h, 9);
        // A background process is usually denied SetForegroundWindow by the
        // Windows foreground lock. Temporarily making only our probe topmost
        // guarantees the screen crop shows the probe, not a covering browser.
        SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040);
        SetForegroundWindow(h);
    }

    public static void RestoreNormal(long handle) {
        SetWindowPos(new IntPtr(handle), new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0040);
    }

    public static long ForegroundWindow() {
        return GetForegroundWindow().ToInt64();
    }
}
'@
}

[ProbeWin32]::EnablePerMonitorDpi()
$windows = [ProbeWin32]::Find([uint32]$ProcessId, $Title, $ClassName)
if ($windows.Count -eq 0) {
    Write-Output "NO_VISIBLE_MATCHING_WINDOW pid=$ProcessId titlePart=$Title className=$ClassName"
    exit 2
}
$w = $windows[0]
[ProbeWin32]::BringToFront($w.Handle)
Start-Sleep -Milliseconds 400

$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$dir = Split-Path -Parent $OutFile
if ($dir -and -not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$foregroundAtCapture = [ProbeWin32]::ForegroundWindow()
if ($w.Handle -ne $foregroundAtCapture) { Write-Output "WARNING_FOREGROUND_MISMATCH expected=$('0x{0:X}' -f $w.Handle) actual=$('0x{0:X}' -f $foregroundAtCapture)" }
if (-not $NoScreenshot) {
    $bmp = New-Object System.Drawing.Bitmap($w.Width, $w.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    try {
        $graphics.CopyFromScreen($w.X, $w.Y, 0, 0, $bmp.Size, [System.Drawing.CopyPixelOperation]::SourceCopy)
        $bmp.Save($OutFile, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bmp.Dispose()
    }
}
[ProbeWin32]::RestoreNormal($w.Handle)

$info = [ordered]@{
    capturedAt = (Get-Date).ToString("o")
    pid = $w.ProcessId
    hwnd = ("0x{0:X}" -f $w.Handle)
    foregroundAtCapture = ("0x{0:X}" -f $foregroundAtCapture)
    title = $w.Title
    className = $w.ClassName
    outerRect = [ordered]@{ x = $w.X; y = $w.Y; width = $w.Width; height = $w.Height }
    clientRect = [ordered]@{ x = $w.ClientX; y = $w.ClientY; width = $w.ClientWidth; height = $w.ClientHeight }
    screen = [ordered]@{ x = $screen.X; y = $screen.Y; width = $screen.Width; height = $screen.Height }
    screenshot = if ($NoScreenshot) { $null } else { (Resolve-Path -LiteralPath $OutFile).Path }
}
$json = $info | ConvertTo-Json -Depth 5
$jsonPath = [System.IO.Path]::ChangeExtension($OutFile, ".json")
Set-Content -LiteralPath $jsonPath -Value $json -Encoding UTF8
Write-Output $json
