# -*- coding: utf-8 -*-
"""Capture a window of the Rust GUI by physical pixels (DPI aware).

PowerShell 5.1 is DPI-unaware by default; declare Per-Monitor DPI awareness
*before* importing any GUI library, otherwise a 463x327 window is measured as
309x218 and the screenshot is cropped.

IMPORTANT (2026-11-12): every ctypes call below has an explicit ``argtypes`` /
``restype``. On 64-bit Windows an undeclared HWND/HDC is silently truncated to
``c_int`` (32-bit), which corrupts the pointer and can crash the calling
process with 0xC0000005. Do not remove these declarations.

Usage::

    python scripts/capture_window.py out/egui.png
    python scripts/capture_window.py out/settings.png  mode=settings
    python scripts/capture_window.py out/taskbar.png   mode=taskbar
    python scripts/capture_window.py out/main.png      mode=main
    python scripts/capture_window.py out/egui.png     pid=12345
    python scripts/capture_window.py out/egui.png     class=Qt5
    python scripts/capture_window.py out/egui.png     "Some title"
"""

import ctypes
import ctypes.wintypes as wt
import sys

# ---- Must run before any GUI-related import ----
try:
    _shcore = ctypes.WinDLL("shcore", use_last_error=True)
    _shcore.SetProcessDpiAwareness.argtypes = [ctypes.c_int]
    _shcore.SetProcessDpiAwareness.restype = ctypes.c_int
    _shcore.SetProcessDpiAwareness(2)  # PER_MONITOR_AWARE_V2
except Exception:  # noqa: BLE001
    _u32 = ctypes.WinDLL("user32", use_last_error=True)
    _u32.SetProcessDPIAware.argtypes = []
    _u32.SetProcessDPIAware.restype = wt.BOOL
    _u32.SetProcessDPIAware()

from PIL import Image  # noqa: E402

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

PW_RENDERFULLCONTENT = 0x00000002
SRCCOPY = 0x00CC0020

# Window titles used by stock-app. Kept here (UTF-8 source) so callers can pass
# an ASCII-only ``mode=...`` selector from a .bat file without encoding issues.
MODES = {
    "settings": "A \u80a1\u884c\u60c5\u76d1\u63a7\u8bbe\u7f6e",  # A 股行情监控设置
    "main": "A\u80a1\u884c\u60c5\u76d1\u63a7",                  # A股行情监控
    "taskbar": "stock-app-taskbar",
}


class RECT(ctypes.Structure):
    _fields_ = [("left", wt.LONG), ("top", wt.LONG),
                ("right", wt.LONG), ("bottom", wt.LONG)]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wt.DWORD),
        ("biWidth", wt.LONG),
        ("biHeight", wt.LONG),
        ("biPlanes", wt.WORD),
        ("biBitCount", wt.WORD),
        ("biCompression", wt.DWORD),
        ("biSizeImage", wt.DWORD),
        ("biXPelsPerMeter", wt.LONG),
        ("biYPelsPerMeter", wt.LONG),
        ("biClrUsed", wt.DWORD),
        ("biClrImportant", wt.DWORD),
    ]


WNDENUMPROC = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)

# ---- Explicit 64-bit-safe signatures ----
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.IsWindowVisible.restype = wt.BOOL
user32.GetWindowTextLengthW.argtypes = [wt.HWND]
user32.GetWindowTextLengthW.restype = ctypes.c_int
user32.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.GetWindowTextW.restype = ctypes.c_int
user32.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
user32.GetClassNameW.restype = ctypes.c_int
user32.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
user32.GetWindowThreadProcessId.restype = wt.DWORD
user32.EnumWindows.argtypes = [WNDENUMPROC, wt.LPARAM]
user32.EnumWindows.restype = wt.BOOL
user32.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(RECT)]
user32.GetWindowRect.restype = wt.BOOL
user32.GetWindowDC.argtypes = [wt.HWND]
user32.GetWindowDC.restype = ctypes.c_void_p
user32.ReleaseDC.argtypes = [wt.HWND, ctypes.c_void_p]
user32.ReleaseDC.restype = ctypes.c_int
user32.PrintWindow.argtypes = [wt.HWND, ctypes.c_void_p, wt.UINT]
user32.PrintWindow.restype = wt.BOOL

gdi32.CreateCompatibleDC.argtypes = [ctypes.c_void_p]
gdi32.CreateCompatibleDC.restype = ctypes.c_void_p
gdi32.CreateCompatibleBitmap.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = ctypes.c_void_p
gdi32.SelectObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
gdi32.SelectObject.restype = ctypes.c_void_p
gdi32.GetDIBits.argtypes = [
    ctypes.c_void_p, ctypes.c_void_p, wt.UINT, wt.UINT,
    ctypes.c_void_p, ctypes.POINTER(BITMAPINFOHEADER), wt.UINT,
]
gdi32.GetDIBits.restype = ctypes.c_int
gdi32.DeleteObject.argtypes = [ctypes.c_void_p]
gdi32.DeleteObject.restype = wt.BOOL
gdi32.DeleteDC.argtypes = [ctypes.c_void_p]
gdi32.DeleteDC.restype = wt.BOOL


def find_window(pid=None, title=None, class_prefix=None):
    found = []

    @WNDENUMPROC
    def cb(hwnd, _):
        if not user32.IsWindowVisible(hwnd):
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length == 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buf, length + 1)
        wpid = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(wpid))
        if class_prefix is not None:
            cbuf = ctypes.create_unicode_buffer(256)
            user32.GetClassNameW(hwnd, cbuf, 256)
            if not cbuf.value.startswith(class_prefix):
                return True
        if (pid is None or wpid.value == pid) and (title is None or title in buf.value):
            found.append((hwnd, buf.value, wpid.value))
        return True

    user32.EnumWindows(cb, 0)
    return found


def capture(hwnd):
    rect = RECT()
    if not user32.GetWindowRect(hwnd, ctypes.byref(rect)):
        raise RuntimeError("GetWindowRect failed")
    w = rect.right - rect.left
    h = rect.bottom - rect.top
    if w <= 0 or h <= 0:
        raise RuntimeError(f"bad rect {w}x{h}")

    hdc_win = user32.GetWindowDC(hwnd)
    hdc_mem = gdi32.CreateCompatibleDC(hdc_win)
    bmp = gdi32.CreateCompatibleBitmap(hdc_win, w, h)
    gdi32.SelectObject(hdc_mem, bmp)

    ok = user32.PrintWindow(hwnd, hdc_mem, PW_RENDERFULLCONTENT)

    bi = BITMAPINFOHEADER()
    bi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.biWidth = w
    bi.biHeight = -h  # negative = top-down
    bi.biPlanes = 1
    bi.biBitCount = 32
    bi.biCompression = 0

    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(
        hdc_mem, bmp, 0, h, ctypes.cast(buf, ctypes.c_void_p),
        ctypes.byref(bi), 0,
    )
    img = Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1)

    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(hdc_mem)
    user32.ReleaseDC(hwnd, hdc_win)
    return img, ok, (w, h)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "out/egui.png"
    sel = sys.argv[2] if len(sys.argv) > 2 else ""

    pid_filter = None
    class_filter = None
    title_filter = None
    if sel.startswith("pid="):
        pid_filter = int(sel[4:])
    elif sel.startswith("class="):
        class_filter = sel[6:]
    elif sel.startswith("mode="):
        mode = sel[5:]
        if mode not in MODES:
            print(f"unknown mode {mode!r}; choose from {sorted(MODES)}")
            sys.exit(1)
        title_filter = MODES[mode]
    elif sel:
        title_filter = sel

    wins = find_window(pid=pid_filter, title=title_filter, class_prefix=class_filter)
    if not wins:
        print(f"no visible window found (selector={sel!r})")
        sys.exit(1)

    def area(item):
        r = RECT()
        user32.GetWindowRect(item[0], ctypes.byref(r))
        return (r.right - r.left) * (r.bottom - r.top)

    # Largest matching window (skips small tool windows).
    hwnd, title, pid = max(wins, key=area)
    img, ok, size = capture(hwnd)
    img.save(out)
    print(f"saved {out} {img.width}x{img.height} title={title!r} pid={pid} "
          f"printwindow_ok={ok} rect={size[0]}x{size[1]}")


if __name__ == "__main__":
    main()
