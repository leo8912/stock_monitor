//! Win32 FFI 声明层（从 `taskbar.rs` 抽出，零行为改动）。
//!
//! 全部为手写 `extern "system"` 声明，**零新依赖**（Cargo.toml/lock 有 SHA-256
//! 基线断言，不能加 crate）。这里只放类型 / 常量 / extern / 宽字符工具，
//! 不含任何业务逻辑；调用方仍是 `taskbar.rs`。
// ── Win32 FFI（手写声明，零新依赖） ────────────────────────

pub(crate) type Hwnd = isize;
pub(crate) const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub(crate) const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
pub(crate) const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
pub(crate) const SWP_NOSIZE: u32 = 0x0001;
pub(crate) const SWP_NOMOVE: u32 = 0x0002;
pub(crate) const SWP_NOACTIVATE: u32 = 0x0010;
pub(crate) const SWP_SHOWWINDOW: u32 = 0x0040;
pub(crate) const SWP_NOOWNERZORDER: u32 = 0x0200;
pub(crate) const HWND_TOPMOST: Hwnd = -1;
pub(crate) const HWND_NOTOPMOST: Hwnd = -2;
pub(crate) const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
pub(crate) const DWMWCP_DONOTROUND: u32 = 1;

// ── 【第十一轮】OS 层去边框 ────────────────────────────────
// winit 0.30.13 `WindowFlags::to_window_styles()` 对**所有**窗口无条件设置
// `WS_CAPTION | WS_BORDER` 与 `WS_EX_WINDOWEDGE`；「无边框」只是靠
// `WM_NCCALCSIZE` 把非客户区尺寸归零，DWM 仍按样式画一圈 1px 边框 / 阴影。
// `with_resizable(false)` 只影响 `WS_SIZEBOX`，去不掉这圈边框（第十轮改错了层）。
pub(crate) const SWP_NOZORDER: u32 = 0x0004;
pub(crate) const SWP_FRAMECHANGED: u32 = 0x0020;
pub(crate) const GWL_STYLE: i32 = -16;
pub(crate) const GWL_EXSTYLE: i32 = -20;
pub(crate) const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub(crate) const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub(crate) const WS_THICKFRAME: u32 = 0x0004_0000;
pub(crate) const WS_SYSMENU: u32 = 0x0008_0000;
pub(crate) const WS_DLGFRAME: u32 = 0x0040_0000;
pub(crate) const WS_BORDER: u32 = 0x0080_0000;
pub(crate) const WS_CAPTION: u32 = 0x00C0_0000;
pub(crate) const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;
pub(crate) const WS_EX_WINDOWEDGE: u32 = 0x0000_0100;
pub(crate) const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
pub(crate) const WS_EX_STATICEDGE: u32 = 0x0002_0000;
pub(crate) const DWMWA_NCRENDERING_POLICY: u32 = 2;
pub(crate) const DWMNCRP_DISABLED: u32 = 1;
pub(crate) const DWMWA_BORDER_COLOR: u32 = 34;
/// 让保留系统标题栏的视口跟随深色主题（Win10 1809+ / Win11）。
pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
/// 玻璃方案 B：系统背景笔刷 / 背景材质（Win11 专属 DWM 属性）。
/// USE_HOSTBACKDROPBRUSH=35 让系统材质可透到客户区；
/// SYSTEMBACKDROP_TYPE=38 设为 DWMSBT_TRANSIENTWINDOW(3) 即亚克力（真模糊）。
pub(crate) const DWMWA_USE_HOSTBACKDROPBRUSH: u32 = 35;
pub(crate) const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
pub(crate) const DWMSBT_TRANSIENTWINDOW: u32 = 3;
/// COLORREF 0x00BBGGRR，与第十八轮玻璃底 #10141C 一致。
pub(crate) const DWM_BORDER_DARK: u32 = 0x001C_1410;
pub(crate) const ROOT_TITLE: &str = "A股行情监控";
pub(crate) const SETTINGS_TITLE: &str = "A 股行情监控设置";

pub(crate) const FRAME_STYLE_BITS: u32 = WS_CAPTION
    | WS_SYSMENU
    | WS_THICKFRAME
    | WS_BORDER
    | WS_DLGFRAME
    | WS_MINIMIZEBOX
    | WS_MAXIMIZEBOX;
pub(crate) const FRAME_EX_STYLE_BITS: u32 =
    WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE;

#[repr(C)]
pub(crate) struct RectL {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub(crate) struct Msg {
    pub hwnd: Hwnd,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt_x: i32,
    pub pt_y: i32,
}

pub(crate) type EventHook = isize;

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    pub(crate) fn FindWindowExW(
        parent: Hwnd,
        after: Hwnd,
        class: *const u16,
        title: *const u16,
    ) -> Hwnd;
    pub(crate) fn GetWindowRect(hwnd: Hwnd, rect: *mut RectL) -> i32;
    pub(crate) fn SetWindowPos(
        hwnd: Hwnd,
        after: Hwnd,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        flags: u32,
    ) -> i32;
    pub(crate) fn SetWinEventHook(
        min: u32,
        max: u32,
        module: isize,
        proc: EventHookProc,
        process: u32,
        thread: u32,
        flags: u32,
    ) -> EventHook;
    pub(crate) fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc: TimerProc) -> usize;
    pub(crate) fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    pub(crate) fn TranslateMessage(msg: *const Msg) -> i32;
    pub(crate) fn DispatchMessageW(msg: *const Msg) -> isize;
    /// 系统主显示器 DPI（96 = 100%）；Win10 1607+ / Win11 均可用。
    pub(crate) fn GetDpiForSystem() -> u32;
    pub(crate) fn IsWindow(hwnd: Hwnd) -> i32;
    pub(crate) fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    pub(crate) fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    pub(crate) fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmSetWindowAttribute(hwnd: Hwnd, attr: u32, value: *const u32, size: u32)
        -> i32;
}

/// 回调签名按 Win32 文档一字一句声明
pub(crate) type EventHookProc = unsafe extern "system" fn(
    hook: EventHook,
    event: u32,
    hwnd: Hwnd,
    object: i32,
    child: i32,
    thread: u32,
    time_ms: u32,
);
pub(crate) type TimerProc = unsafe extern "system" fn(hwnd: Hwnd, msg: u32, id: usize, time: u32);

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
