# -*- coding: utf-8 -*-
"""按物理像素抓取指定进程的窗口（DPI 感知），用于和 Qt 版界面逐像素对比。

PowerShell 5.1 默认 DPI-unaware，会把 463x327 的窗口量成 309x218 并裁掉内容；
Python 进程启动时还没绑定 DPI，因此这里在导入 GUI 库之前声明 Per-Monitor DPI 感知。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts/capture_window.py out/egui.png
"""

import ctypes
import ctypes.wintypes as wt
import sys

# ---- 必须在任何 GUI 相关调用之前设置 DPI 感知 ----
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(2)  # PER_MONITOR_AWARE_V2
except Exception:  # noqa: BLE001
    ctypes.windll.user32.SetProcessDPIAware()

from PIL import Image  # noqa: E402

user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32

PW_RENDERFULLCONTENT = 0x00000002
SRCCOPY = 0x00CC0020


class RECT(ctypes.Structure):
    _fields_ = [("left", wt.LONG), ("top", wt.LONG), ("right", wt.LONG), ("bottom", wt.LONG)]


def find_window(pid=None, title=None, class_prefix=None):
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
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
            class_name = cbuf.value
            # Qt 窗口类名形如 "Qt5152QWindowIcon"，用它避开控制台窗口
            if not class_name.startswith(class_prefix):
                return True
        if (pid is None or wpid.value == pid) and (title is None or title in buf.value):
            found.append((hwnd, buf.value, wpid.value))
        return True

    user32.EnumWindows(cb, 0)
    return found


def capture(hwnd):
    rect = RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    w = rect.right - rect.left
    h = rect.bottom - rect.top
    if w <= 0 or h <= 0:
        raise RuntimeError(f"bad rect {w}x{h}")

    hdc_win = user32.GetWindowDC(hwnd)
    hdc_mem = gdi32.CreateCompatibleDC(hdc_win)
    bmp = gdi32.CreateCompatibleBitmap(hdc_win, w, h)
    gdi32.SelectObject(hdc_mem, bmp)

    ok = user32.PrintWindow(hwnd, hdc_mem, PW_RENDERFULLCONTENT)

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

    bi = BITMAPINFOHEADER()
    bi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.biWidth = w
    bi.biHeight = -h  # 负值 = 自上而下
    bi.biPlanes = 1
    bi.biBitCount = 32
    bi.biCompression = 0

    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(hdc_mem, bmp, 0, h, buf, ctypes.byref(bi), 0)

    img = Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1)

    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(hdc_mem)
    user32.ReleaseDC(hwnd, hdc_win)
    return img, ok


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "out/egui.png"
    sel = sys.argv[2] if len(sys.argv) > 2 else ""
    pid_filter = int(sel[4:]) if sel.startswith("pid=") else None
    class_filter = sel[6:] if sel.startswith("class=") else None
    title_filter = None if (pid_filter or class_filter) else (sel or None)

    wins = find_window(pid=pid_filter, title=title_filter, class_prefix=class_filter)
    if not wins:
        print("no visible window found")
        sys.exit(1)

    def area(item):
        r = RECT()
        user32.GetWindowRect(item[0], ctypes.byref(r))
        return (r.right - r.left) * (r.bottom - r.top)

    # 取面积最大的那个（排除工具窗口之类的小窗）
    hwnd, title, pid = max(wins, key=area)
    img, ok = capture(hwnd)
    img.save(out)
    print(f"saved {out} {img.width}x{img.height} title={title!r} pid={pid} printwindow_ok={ok}")


if __name__ == "__main__":
    main()
