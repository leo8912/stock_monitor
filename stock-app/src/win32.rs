//! Win32 FFI 声明层（从 `taskbar.rs` 抽出，零行为改动）。
//!
//! 全部为手写 `extern "system"` 声明，**零新依赖**（Cargo.toml/lock 有 SHA-256
//! 基线断言，不能加 crate）。这里只放类型 / 常量 / extern / 宽字符工具，
//! 不含任何业务逻辑；调用方仍是 `taskbar.rs`。
// 部分 Win32 常量供兼容路径保留，dead_code 先放行。
#![allow(dead_code)]
// ── Win32 FFI（手写声明，零新依赖） ────────────────────────

pub(crate) type Hwnd = isize;
pub(crate) const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub(crate) const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
pub(crate) const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
pub(crate) const SWP_NOSIZE: u32 = 0x0001;
pub(crate) const SW_RESTORE: i32 = 9;
pub(crate) const SWP_NOMOVE: u32 = 0x0002;
pub(crate) const SWP_NOACTIVATE: u32 = 0x0010;
pub(crate) const SWP_SHOWWINDOW: u32 = 0x0040;
pub(crate) const SWP_NOOWNERZORDER: u32 = 0x0200;
pub(crate) const HWND_TOPMOST: Hwnd = -1;
pub(crate) const HWND_NOTOPMOST: Hwnd = -2;
pub(crate) const HWND_TOP: Hwnd = 0;
pub(crate) const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
pub(crate) const DWMWCP_DONOTROUND: u32 = 1;
pub(crate) const DWMWCP_ROUND: u32 = 2;
/// Win11 系统背景材质：Acrylic（Transient）只用于设置窗这类临时窗口。
pub(crate) const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
pub(crate) const DWMSBT_TRANSIENTWINDOW: u32 = 3;
pub(crate) const DWMWA_CAPTION_COLOR: u32 = 35;
pub(crate) const DWMWA_TEXT_COLOR: u32 = 36;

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
/// COLORREF 0x00BBGGRR，与第十八轮玻璃底 #10141C 一致。
pub(crate) const DWM_BORDER_DARK: u32 = 0x001C_1410;
// ── 托盘图标 / 全局热键（第二十四轮，零新依赖） ──────────────
// 全局热键 Ctrl+Shift+S 复用 taskbar.rs 的 SHOW_MAIN 路径；
// 托盘图标优先用 exe 同目录 resources/app_icon.ico（LoadImageW 从文件加载），
// 缺失/损坏时回退系统默认应用图标（LoadIconW(IDI_APPLICATION)）。
pub(crate) const WM_HOTKEY: u32 = 0x0312;
pub(crate) const WM_APP: u32 = 0x8000;
pub(crate) const WM_LBUTTONUP: u32 = 0x0202;
pub(crate) const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub(crate) const WM_RBUTTONUP: u32 = 0x0205;
pub(crate) const WM_DESTROY: u32 = 0x0002;
pub(crate) const MOD_CONTROL: u32 = 0x0002;
pub(crate) const MOD_SHIFT: u32 = 0x0004;
pub(crate) const NIM_ADD: u32 = 0;
pub(crate) const NIM_MODIFY: u32 = 1;
pub(crate) const NIF_MESSAGE: u32 = 0x0000_0001;
pub(crate) const NIF_ICON: u32 = 0x0000_0002;
pub(crate) const NIF_TIP: u32 = 0x0000_0004;
/// NIF_INFO：使用 sz_info / sz_info_title 显示气球通知
pub(crate) const NIF_INFO: u32 = 0x0000_0010;
/// NIIF_WARNING：气球通知使用警告图标
pub(crate) const NIIF_WARNING: u32 = 0x0000_0002;
pub(crate) const IDI_APPLICATION: usize = 32512;
pub(crate) const HOTKEY_ID: i32 = 1;
pub(crate) const TRAY_CALLBACK: u32 = WM_APP + 1;
/// 菜单消散：TrackPopupMenu(TPM_RETURNCMD) 后投递 WM_NULL 给拥有者窗口，
/// 强制菜单释放鼠标捕获（否则下一次点击可能被菜单吞掉）。
pub(crate) const WM_NULL: u32 = 0x0000;
/// Ctrl+Shift+S 的虚拟键码（S）。
pub(crate) const VK_S: u32 = 0x53;
/// 隐藏托盘窗口的类名。
pub(crate) const TRAY_CLASS: &str = "StockAppTrayWnd";
/// MF_STRING：菜单项为字符串。
pub(crate) const MF_STRING: u32 = 0x0000;
/// 自绘暗色菜单（系统默认白底与暗色 UI 不符）。
pub(crate) const MF_OWNERDRAW: u32 = 0x0000_0100;
pub(crate) const MF_DISABLED: u32 = 0x0000_0002;
pub(crate) const WM_MEASUREITEM: u32 = 0x002C;
pub(crate) const WM_DRAWITEM: u32 = 0x002B;
// WinUser.h: ODT_MENU=1（此前误写成 8，导致自绘项尺寸/绘制分支被跳过，菜单退回系统白色小菜单）。
pub(crate) const ODT_MENU: u32 = 1;
pub(crate) const ODS_SELECTED: u32 = 0x0001;
pub(crate) const DT_SINGLELINE: u32 = 0x0000_0020;
pub(crate) const DT_VCENTER: u32 = 0x0000_0004;
pub(crate) const TRANSPARENT_BK: i32 = 1;
/// TPM_RIGHTBUTTON：右键也触发菜单项选择。
pub(crate) const TPM_RIGHTBUTTON: u32 = 0x0002;
/// TPM_RETURNCMD：菜单命令由 TrackPopupMenu 的返回值直接给出，
/// 不再向窗口投递 WM_COMMAND；必须与 TPM_RIGHTBUTTON 组合使用。
pub(crate) const TPM_RETURNCMD: u32 = 0x0100;
pub(crate) const ROOT_TITLE: &str = "A股行情监控";
/// 必须与 settings_gpui.rs 的设置窗标题完全一致；否则跨进程查找
/// 永远返回 0（旧值 "A 股行情监控设置" 会导致设置窗无法被激活 / 检测）。
pub(crate) const SETTINGS_TITLE: &str = "设置 · A股行情监控";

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

#[repr(C)]
pub(crate) struct Point {
    pub x: i32,
    pub y: i32,
}

/// RtlGetVersion 参数（不受兼容性清单影响，判 Win11 用）。
#[repr(C)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
pub(crate) struct OSVERSIONINFOW {
    pub dwOSVersionInfoSize: u32,
    pub dwMajorVersion: u32,
    pub dwMinorVersion: u32,
    pub dwBuildNumber: u32,
    pub dwPlatformId: u32,
    pub szCSDVersion: [u16; 128],
}

/// WM_MEASUREITEM 附带的 MEASUREITEMSTRUCT（仅菜单用）。
#[repr(C)]
pub(crate) struct MeasureItemStruct {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_width: u32,
    pub item_height: u32,
    pub item_data: usize,
}

/// WM_DRAWITEM 附带的 DRAWITEMSTRUCT（仅菜单用）。
#[repr(C)]
pub(crate) struct DrawItemStruct {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_action: u32,
    pub item_state: u32,
    pub hwnd_item: Hwnd,
    pub hdc: isize,
    pub rc_item: RectL,
    pub item_data: usize,
}

#[repr(C)]
pub(crate) struct WndClassExW {
    pub cb_size: u32,
    pub style: u32,
    pub wnd_proc: Option<WndProc>,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: isize,
    pub icon: isize,
    pub cursor: isize,
    pub background: isize,
    pub menu: *const u16,
    pub class_name: *const u16,
    pub icon_sm: isize,
}

#[repr(C)]
pub(crate) struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// Shell_NotifyIconW 的完整 NOTIFYICONDATAW（Vista+ 布局）。
/// cb_size 必须等于本结构大小；dwState / szInfo 等字段留零，只用 MESSAGE|ICON|TIP。
#[repr(C)]
pub(crate) struct NotifyIconDataW {
    pub cb_size: u32,
    pub hwnd: Hwnd,
    pub u_id: u32,
    pub u_flags: u32,
    pub u_callback_message: u32,
    pub h_icon: isize,
    pub sz_tip: [u16; 128],
    pub dw_state: u32,
    pub dw_state_mask: u32,
    pub sz_info: [u16; 256],
    pub u_version: u32,
    pub sz_info_title: [u16; 64],
    pub dw_info_flags: u32,
    pub guid_item: Guid,
    pub h_balloon_icon: isize,
}

pub(crate) type EventHook = isize;

#[link(name = "user32")]
unsafe extern "system" {
    pub(crate) fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    /// 行情条 WM_MOUSEWHEEL 子类化：补齐滚轮翻页输入。
    pub(crate) fn CallWindowProcW(
        proc: isize,
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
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
    /// 异步投递消息（不阻塞）：行情条钩子把右键委托给托盘线程弹原生菜单；
    /// 也用于 TrackPopupMenu(TPM_RETURNCMD) 后的 WM_NULL 菜单消散。
    pub(crate) fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    /// 系统主显示器 DPI（96 = 100%）；Win10 1607+ / Win11 均可用。
    pub(crate) fn GetDpiForSystem() -> u32;
    /// 虚拟桌面矩形（跨全部显示器，物理像素）：SM_XVIRTUALSCREEN=76 /
    /// SM_YVIRTUALSCREEN=77 / SM_CXVIRTUALSCREEN=78 / SM_CYVIRTUALSCREEN=79。
    /// 用于窗口位置恢复/保存时拒绝离屏坐标（含旧版隐藏窗口留下的 -21333 哨兵）。
    pub(crate) fn GetSystemMetrics(index: i32) -> i32;
    pub(crate) fn IsWindow(hwnd: Hwnd) -> i32;
    /// WS_VISIBLE 状态（启动恢复隐藏态时判断是否真的隐藏成功）。
    pub(crate) fn IsWindowVisible(hwnd: Hwnd) -> i32;
    /// 枚举顶层窗口（FindWindowW/FindWindowExW 对 winit 窗口不稳定，改用它）。
    pub(crate) fn EnumWindows(
        proc: unsafe extern "system" fn(hwnd: Hwnd, lparam: isize) -> i32,
        lparam: isize,
    ) -> i32;
    pub(crate) fn GetWindowTextW(hwnd: Hwnd, text: *mut u16, max: i32) -> i32;
    pub(crate) fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    pub(crate) fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    /// Win10 及更早：把行情条嵌入 Shell_TrayWnd（Win11 XAML 任务栏不适用）。
    pub(crate) fn SetParent(hwnd_child: Hwnd, hwnd_new_parent: Hwnd) -> Hwnd;
    /// 显示状态切换：SW_HIDE=0 / SW_SHOW=5；改任务栏按钮样式后用于强制重算。
    pub(crate) fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    pub(crate) fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
    /// 全局热键：hwnd=0 时热键消息（WM_HOTKEY）投递到调用线程消息队列。
    pub(crate) fn RegisterHotKey(hwnd: Hwnd, id: i32, modifiers: u32, vk: u32) -> i32;
    pub(crate) fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: isize,
        instance: isize,
        param: *const std::ffi::c_void,
    ) -> Hwnd;
    pub(crate) fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub(crate) fn LoadIconW(instance: isize, icon: *const u16) -> isize;
    /// 从文件加载图标：IMAGE_ICON=1, LR_LOADFROMFILE=0x10。
    pub(crate) fn LoadImageW(
        instance: isize,
        name: *const u16,
        kind: u32,
        cx: i32,
        cy: i32,
        load: u32,
    ) -> isize;
    pub(crate) fn GetModuleHandleW(module: *const u16) -> isize;
    /// 从内存中的单帧图标资源（RT_ICON 数据，含 BITMAPINFOHEADER）创建 HICON。
    /// f_icon=1 表示图标；dw_ver=0x00030000；flags 用 LR_DEFAULTSIZE=0x40。
    pub(crate) fn CreateIconFromResourceEx(
        presbits: *const u8,
        dwresbitssize: u32,
        ficon: i32,
        dwver: u32,
        cxdesired: i32,
        cydesired: i32,
        flags: u32,
    ) -> isize;
    pub(crate) fn RegisterClassExW(class: *const WndClassExW) -> u16;
    /// 用于 WM_RBUTTONUP 弹菜单时的光标定位。
    pub(crate) fn GetCursorPos(point: *mut Point) -> i32;
    pub(crate) fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    /// 前台进程授权子进程（设置窗）取得前台焦点，避免 SetForegroundWindow 被拒。
    pub(crate) fn AllowSetForegroundWindow(process_id: u32) -> i32;
    pub(crate) fn TrackPopupMenu(
        menu: isize,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const RectL,
    ) -> i32;
    pub(crate) fn CreatePopupMenu() -> isize;
    pub(crate) fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
    pub(crate) fn DestroyMenu(menu: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    /// 当前进程 ID，用于校验 FindWindowW 找到的 HWND 是否属于本进程。
    pub(crate) fn GetCurrentProcessId() -> u32;
    /// 读取其它 stock-app 进程的完整可执行文件路径（设置窗识别自己的主窗）。
    pub(crate) fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> isize;
    pub(crate) fn QueryFullProcessImageNameW(
        process: isize,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
    /// 配置读改写跨进程互斥（主进程与 --settings-ui 子进程共用）。
    pub(crate) fn CreateMutexW(
        attrs: *const std::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> isize;
    pub(crate) fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
    pub(crate) fn ReleaseMutex(handle: isize) -> i32;
    pub(crate) fn CloseHandle(handle: isize) -> i32;
    /// SetParent 返回原父句柄；顶层窗口原父为桌面(NULL)时成功也返回 0，
    /// 必须用 GetLastError 区分真失败。
    pub(crate) fn GetLastError() -> u32;
    pub(crate) fn SetLastError(err: u32);
    /// 判 Win11：RtlGetVersion 返回 0 表示成功。
    pub(crate) fn RtlGetVersion(info: *mut std::ffi::c_void) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    pub(crate) fn DwmSetWindowAttribute(hwnd: Hwnd, attr: u32, value: *const u32, size: u32)
        -> i32;
}

// 开机启动项：当前用户注册表，无需管理员权限，也不写入应用配置文件。
pub(crate) const HKEY_CURRENT_USER: isize = -2_147_483_647; // 0xFFFFFFFF80000001
pub(crate) const KEY_QUERY_VALUE: u32 = 0x0001;
pub(crate) const KEY_SET_VALUE: u32 = 0x0002;
pub(crate) const REG_SZ: u32 = 1;
pub(crate) const REG_EXPAND_SZ: u32 = 2;
pub(crate) const ERROR_SUCCESS: i32 = 0;
pub(crate) const ERROR_FILE_NOT_FOUND: i32 = 2;

#[link(name = "advapi32")]
unsafe extern "system" {
    pub(crate) fn RegOpenKeyExW(
        key: isize,
        sub_key: *const u16,
        options: u32,
        sam_desired: u32,
        result: *mut isize,
    ) -> i32;
    pub(crate) fn RegQueryValueExW(
        key: isize,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> i32;
    pub(crate) fn RegSetValueExW(
        key: isize,
        value_name: *const u16,
        reserved: u32,
        value_type: u32,
        data: *const u8,
        data_size: u32,
    ) -> i32;
    pub(crate) fn RegDeleteValueW(key: isize, value_name: *const u16) -> i32;
    pub(crate) fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    /// 托盘菜单锚点：按光标所在显示器换算 GPUI 逻辑坐标（多屏 / 高 DPI）。
    pub(crate) fn MonitorFromPoint(point: Point, flags: u32) -> isize;
    pub(crate) fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
}

pub(crate) const MONITOR_DEFAULTTONEAREST: u32 = 2;

#[repr(C)]
pub(crate) struct MonitorInfo {
    pub cb_size: u32,
    pub rc_monitor: RectL,
    pub rc_work: RectL,
    pub dw_flags: u32,
}

#[link(name = "shell32")]
unsafe extern "system" {
    /// 添加 / 删除通知区图标；data 指向 NOTIFYICONDATAW，由 cb_size 决定版本。
    pub(crate) fn Shell_NotifyIconW(message: u32, data: *const NotifyIconDataW) -> i32;
}

// 自绘暗色菜单需要的 GDI 原语（零新 crate）。
#[link(name = "gdi32")]
unsafe extern "system" {
    pub(crate) fn CreateSolidBrush(color: u32) -> isize;
    pub(crate) fn DeleteObject(obj: isize) -> i32;
    pub(crate) fn FillRect(hdc: isize, rect: *const RectL, brush: isize) -> i32;
    pub(crate) fn SetTextColor(hdc: isize, color: u32) -> u32;
    pub(crate) fn SetBkMode(hdc: isize, mode: i32) -> i32;
    pub(crate) fn DrawTextW(
        hdc: isize,
        text: *const u16,
        len: i32,
        rect: *mut RectL,
        flags: u32,
    ) -> i32;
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
pub(crate) type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
// ── ABI 静态断言（headless 门禁无法跑托盘，用单测锁死结构体布局） ──
#[cfg(test)]
mod tests {
    use super::*;

    /// NOTIFYICONDATAW 在 x64 的 Vista+ 布局固定 976 字节。
    /// Shell_NotifyIconW 按 cb_size 判断版本，尺寸错则静默失败。
    #[test]
    fn notify_icon_data_abi() {
        assert_eq!(std::mem::size_of::<NotifyIconDataW>(), 976);
    }

    /// WNDCLASSEXW(x64)=80、POINT=8，错位会让 RegisterClassExW 失败。
    #[test]
    fn wnd_class_and_point_abi() {
        assert_eq!(std::mem::size_of::<WndClassExW>(), 80);
        assert_eq!(std::mem::size_of::<Point>(), 8);
    }

    #[test]
    fn hotkey_and_tray_constants() {
        assert_eq!(VK_S, 0x53);
        assert_eq!(MOD_CONTROL | MOD_SHIFT, 0x0006);
        assert_eq!(HOTKEY_ID, 1);
        assert_eq!(TRAY_CALLBACK, WM_APP + 1);
        assert_eq!(WM_HOTKEY, 0x0312);
    }

    #[test]
    fn track_popup_menu_flags() {
        // TrackPopupMenu 必须带 TPM_RETURNCMD，否则返回值只是 BOOL（是否成功），
        // 无法据其分派「显示 / 设置 / 退出」菜单命令。
        assert_eq!(TPM_RIGHTBUTTON, 0x0002);
        assert_eq!(TPM_RETURNCMD, 0x0100);
        assert_eq!(TPM_RIGHTBUTTON | TPM_RETURNCMD, 0x0102);
    }

    #[test]
    fn wide_is_nul_terminated_utf16() {
        assert_eq!(wide("abc"), vec![0x0061u16, 0x0062, 0x0063, 0]);
    }
}
