//! 任务栏行情条（Win11 overlay 模式）—— python 版 `taskbar_quote_bar.py` 的 Rust 复刻。
//!
//! 与 Python 版的**关键差异（z 序管理）**：不再用「轮询探测是否被遮挡」的启发式
//! （该方案的失败态是"永远不抬"——v4.8.3 回归根因），改为两层保险：
//! 1. **事件驱动**：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`，前台一切换就
//!    静默重抢（`NOTOPMOST→TOPMOST`，不带 SHOWWINDOW，不闪屏），节流 300ms；
//! 2. **低频兜底**：每 250ms 无条件静默重抢 + 必要时重新定位，即使事件全漏也能恢复。
//!
//! 开始菜单/搜索是 Shell 沉浸层，画在一切置顶窗口之上——这是系统设计，任何
//! 应用都盖不住；我们只保证「菜单一关就回来」，这是事件驱动能 100% 做到的。
//!
//! 结构：
//! - `gpui_taskbar.rs`：GPUI 行情条（行情行 + 涨跌色 + 顶部红绿条，
//!   左键翻页 / 滚轮翻页 / 右键菜单 / 拖拽）；
//! - `taskbar_data.rs`：与渲染栈无关的纯数据层（配置下发 / 行数据 / 列布局）；
//! - 本文件：Win32 协调线程（托盘 / 热键 / 边框剥离 / 几何与 z 序独占 /
//!   显隐兜底），通过窗口标题和 PID 查找 GPUI 创建的 HWND。
//! - 退出路径：右键菜单「退出」结束整个进程，由 OS 释放单实例互斥锁。
//!
//! 本轮接线：`config.json` 的 7 个 `taskbar_*` 配置位通过 `configure` 下发到
//! `taskbar_data::BAR_CONFIG`，优先级为「环境变量显式设置 > configure 的值 > 旧默认值」。
//! 其中 `taskbar_show_seal` 默认 true，控制「封单」列（位于涨跌幅与暗盘之间）。
//! **重要决策**：`enabled()` 的语义（`STOCK_APP_TASKBAR=0` 关闭、未设置时
//! 默认开启）零改动；绝不拿 `taskbar_quote_enabled`（第九轮起默认 true）去替换
//! `enabled()`，否则会造成 GUI 默认不再显示行情条的回退。`quote_enabled` 只管
//! 「视口内的内容列」：false 时行情条照常创建，只是只显示名称、不显示价格 /
//! 涨跌幅 / 暗盘三列。

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::config::AppConfig;
use crate::taskbar_data;

// Win32 FFI 声明层在 `win32.rs`（零行为改动）；这里沿用其类型 / 常量 / extern。
use crate::win32::*;

// ── 跨线程共享（GPUI 渲染线程 ↔ Win32 协调线程） ──────────────

/// 行情条逻辑尺寸（w<<32|h），渲染线程每帧写入；0 = 尚未写入（哨兵）。
static BAR_LOGICAL: AtomicU64 = AtomicU64::new(0);
/// 行情条 DPR（f32 位模式），渲染线程每帧写入；0 = 未写入。
static BAR_DPR: AtomicU64 = AtomicU64::new(0);
/// 当前快照是否有涨停/跌停股（封单列显隐口径，对齐主窗口 Snapshot.has_seal）。
static BAR_HAS_SEAL: AtomicBool = AtomicBool::new(false);
/// T6：协调线程缓存行情条 HWND 与上次几何，未变化不再枚举窗口 / 写窗口。
static BAR_HWND_CACHE: AtomicI64 = AtomicI64::new(0);
/// 托盘行情轮播降级开关：任务栏行情条 setup 失败时由 main.rs 打开。
/// 对齐 Python 真源 system_tray.TrayQuotePanel 的「任务栏不可用 → 托盘兜底」语义。
static TRAY_QUOTE_ON: AtomicBool = AtomicBool::new(false);
/// 降级时用于托盘 tip 的行情文本（降级线程每秒刷新）。
static TRAY_QUOTE_TEXT: Mutex<String> = Mutex::new(String::new());
/// 上一次写入托盘的文本，避免 250ms tick 重复 NIM_MODIFY。
static TRAY_LAST_TIP: Mutex<String> = Mutex::new(String::new());
/// 主窗口「显示主界面」请求（行情条右键菜单）
static SHOW_MAIN: AtomicBool = AtomicBool::new(false);
/// 原生菜单打开期间冻结行情条 z 序 / 几何调整：否则定时 SetWindowPos 会把菜单挤掉。
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
/// 设置窗已打开：主窗临时让出 TOPMOST，避免把独立的设置窗压到后面。
static SETTINGS_MAIN_DEMOTED: AtomicBool = AtomicBool::new(false);
/// 设置子进程从 spawn 到创建出可见窗口之间的保护期（tick_ms 截止时刻，0 = 无）。
static SETTINGS_LAUNCH_DEADLINE: AtomicU64 = AtomicU64::new(0);

/// 渲染线程每帧回写内容逻辑尺寸（协调线程据此换算物理宽度）。
pub(crate) fn push_bar_logical_size(w: f32, h: f32) {
    let packed = ((w.max(0.0) as u32 as u64) << 32) | (h.max(0.0) as u32 as u64);
    if packed != 0 {
        BAR_LOGICAL.store(packed, Ordering::Relaxed);
    }
}

/// 渲染线程每帧回写 DPR（Slint scale_factor）。
pub(crate) fn set_bar_dpr(dpr: f32) {
    BAR_DPR.store(f32::to_bits(dpr.max(0.0)) as u64, Ordering::Relaxed);
}

/// 渲染线程每帧回写 has_seal（封单列显隐）。
pub(crate) fn set_bar_has_seal(has_seal: bool) {
    BAR_HAS_SEAL.store(has_seal, Ordering::Relaxed);
}

/// 协调线程读取逻辑宽高（未写入时回落旧默认 320×40）。
fn bar_logical_size() -> (f32, f32) {
    match BAR_LOGICAL.load(Ordering::Relaxed) {
        0 => (320.0, 40.0),
        packed => ((packed >> 32) as u32 as f32, packed as u32 as f32),
    }
}

/// 协调线程读取 DPR（未写入时回落系统 DPI，再兜底 1.0）。
fn bar_dpr() -> f32 {
    match BAR_DPR.load(Ordering::Relaxed) {
        0 => system_dpr(),
        bits => f32::from_bits(bits as u32),
    }
}

/// 主窗口每帧轮询一次：行情条是否点了「显示主界面」
pub fn take_show_main_request() -> bool {
    SHOW_MAIN.swap(false, Ordering::Relaxed)
}

/// 启动恢复隐藏态：由独立线程按 OS 可见性重试，不依赖渲染帧率；
/// 几何确认必须走 OS 层 ShowWindow 语义。
static STARTUP_HIDE: AtomicBool = AtomicBool::new(false);

pub fn cancel_startup_hide() {
    STARTUP_HIDE.store(false, Ordering::Relaxed);
}

/// 开机启动（`--autostart`）：在协调线程已运行的前提下追加隐藏重试线程。
/// 与 `spawn_coordinator(true)` 互斥使用，避免重复启动协调消息循环。
pub fn begin_startup_hide() {
    if STARTUP_HIDE.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::Builder::new()
        .name("startup-hide".into())
        .spawn(keep_hidden_until_confirmed)
        .ok();
}

fn keep_hidden_until_confirmed() {
    for _ in 0..80 {
        if !STARTUP_HIDE.load(Ordering::Relaxed) {
            return;
        }
        force_hide_main_window();
        if main_window_is_hidden() {
            cancel_startup_hide();
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    cancel_startup_hide();
}

/// 启动协调线程（在 app 创建时调用一次）。
/// GPUI 主应用负责绘制行情条；本线程只做托盘 / 热键 / 边框剥离 / 显隐兜底 / 几何与 z 序。
pub fn spawn_coordinator(start_hidden: bool) {
    if start_hidden {
        STARTUP_HIDE.store(true, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("startup-hide".into())
            .spawn(keep_hidden_until_confirmed)
            .ok();
    }
    std::thread::Builder::new()
        .name("taskbar-coordinator".into())
        .spawn(run_message_loop)
        .expect("spawn taskbar coordinator");
}

/// 系统 DPI 缩放（96 = 100%）。旧实现硬编码 1.5，在其它缩放比下都会偏。
fn system_dpr() -> f32 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi >= 96 {
        (dpi as f32 / 96.0).clamp(1.0, 3.0)
    } else {
        1.0
    }
}

/// 行情条初次创建时的逻辑位置。`compute_bar_rect()` 返回**物理像素**，
/// 窗口 API 期望逻辑坐标；旧实现把物理值直接当逻辑值用，在非 100% 缩放下
/// 会被 winit 再乘一次 DPR，窗口偏到屏幕右侧/下方。
pub(crate) fn initial_bar_position_logical() -> Option<(f32, f32)> {
    let dpr = system_dpr();
    let (w, h) = (320.0_f32, 40.0_f32);
    let (w_phys, h_phys) = ((w * dpr).round() as i32, (h * dpr).round() as i32);
    compute_bar_rect(w_phys, h_phys)
        .map(|(x, y, _, _)| (x as f32 / dpr.max(1e-3), y as f32 / dpr.max(1e-3)))
}

/// 通知区（TrayNotifyWnd）左侧的行栏矩形（物理像素，同 Python `_reposition` 的 overlay 分支）
fn compute_bar_rect(w_phys: i32, h_phys: i32) -> Option<(i32, i32, i32, i32)> {
    let taskbar = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null()) };
    if taskbar == 0 {
        return None;
    }
    let notify =
        unsafe { FindWindowExW(taskbar, 0, wide("TrayNotifyWnd").as_ptr(), std::ptr::null()) };
    let tb = window_rect(taskbar)?;
    // 贴通知区左侧，留 6 逻辑像素（6*dpr≈9 物理像素）间距
    let notify_left = window_rect(notify).map(|r| r.0).unwrap_or(tb.2);
    let mut x = notify_left - 9 - w_phys;
    if x < tb.0 {
        x = tb.0;
    }
    let mut y = tb.1 + ((tb.3 - tb.1) - h_phys) / 2;
    if y < tb.1 {
        y = tb.1;
    }
    Some((x, y, w_phys, h_phys))
}

fn window_rect(hwnd: Hwnd) -> Option<(i32, i32, i32, i32)> {
    let mut r = RectL {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
        return None;
    }
    Some((r.left, r.top, r.right, r.bottom))
}

/// 通用按「标题 + 本进程 PID」找顶层窗口。
/// 【白边根因修复】FindWindowW / FindWindowExW 对这些 winit 窗口实测返回 0，
/// 导致边框剥离从未执行：ROOT 一直带着 WS_CAPTION/WS_BORDER/
/// WS_EX_WINDOWEDGE，系统按默认浅色主题画标题栏 + 1px 边框（用户看到的白边，
/// 激活时还会闪一下）。统一改用 EnumWindows 枚举 + 标题/PID 精确过滤。
struct TitleLookup {
    title: Vec<u16>,
    found: Hwnd,
    /// false：只查本进程窗口（主窗 / 行情条）；true：跨进程查（设置窗在独立子进程）。
    any_process: bool,
    /// true：还要核对窗口所属进程与当前进程是同一可执行文件（排除同名外部窗口）。
    same_executable: bool,
}

unsafe extern "system" fn enum_find_title(hwnd: Hwnd, lparam: isize) -> i32 {
    let s = &mut *(lparam as *mut TitleLookup);
    let mut buf = [0u16; 256];
    // 必须挑「可见」的那个：winit 还会建一个同标题的隐藏辅助窗，
    // 首个匹配常是它（style 少了 WS_VISIBLE），剥它的边框对真窗口无效。
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return 1;
    }
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), 256) };
    let tlen = s.title.len().saturating_sub(1); // wide() 末尾的 0
    if n as usize == tlen && tlen > 0 && buf[..tlen] == s.title[..tlen] {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let pid_matches = if s.same_executable {
            pid != unsafe { GetCurrentProcessId() }
                && same_executable_path(
                    process_exe_path(pid).as_deref(),
                    process_exe_path(unsafe { GetCurrentProcessId() }).as_deref(),
                )
        } else {
            s.any_process || pid == unsafe { GetCurrentProcessId() }
        };
        if pid_matches {
            s.found = hwnd;
            return 0;
        }
    }
    1
}

fn find_window_by_title(title: &str) -> Hwnd {
    let mut s = TitleLookup {
        title: wide(title),
        found: 0,
        any_process: false,
        same_executable: false,
    };
    unsafe { EnumWindows(enum_find_title, &mut s as *mut _ as isize) };
    s.found
}

/// 跨进程查找「设置 · A股行情监控」的可见顶层窗口。
/// 设置窗由独立进程承载，不能用本进程 PID 过滤（旧激活路径正是因此失效）。
fn find_window_by_title_any_process(title: &str) -> Hwnd {
    let mut s = TitleLookup {
        title: wide(title),
        found: 0,
        any_process: true,
        same_executable: false,
    };
    unsafe { EnumWindows(enum_find_title, &mut s as *mut _ as isize) };
    s.found
}

/// 查询进程完整 exe 路径（只申请查询权限，不读写目标进程）。失败返回 None。
fn process_exe_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return None;
        }
        let mut buf = vec![0u16; 32_768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// 比较两个进程的 exe 路径；查询失败（None）绝不匹配，路径按 Windows 规则忽略 ASCII 大小写。
fn same_executable_path(candidate: Option<&str>, current: Option<&str>) -> bool {
    matches!((candidate, current), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
}

/// 跨进程找主行情窗时不能只认标题：本机另一个 Qt 应用也用了同名标题。
/// 设置窗与主窗是同一个 stock-app.exe，按「标题 + 同 exe + 非本 PID」找。
fn find_main_window_for_settings(title: &str) -> Hwnd {
    let mut s = TitleLookup {
        title: wide(title),
        found: 0,
        any_process: true,
        same_executable: true,
    };
    unsafe { EnumWindows(enum_find_title, &mut s as *mut _ as isize) };
    s.found
}

/// GPUI 主行情窗共用同一物理坐标约定：鼠标屏幕位置 / 顶层窗口矩形。
pub fn cursor_position_physical() -> Option<(i32, i32)> {
    let mut p = Point { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut p) } != 0 {
        Some((p.x, p.y))
    } else {
        None
    }
}

/// 当前进程可见主行情窗的物理屏幕矩形：(left, top, width, height)。
pub fn main_window_visible_rect() -> Option<(i32, i32, i32, i32)> {
    let hwnd = find_window_by_title(ROOT_TITLE);
    if hwnd == 0 || unsafe { IsWindowVisible(hwnd) } == 0 {
        return None;
    }
    let mut r = RectL {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
        return None;
    }
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// GPUI 主窗在自绘区域拖动时更新物理位置；不改变尺寸、Z 序和焦点。
pub fn move_main_window_physical(x: i32, y: i32) -> bool {
    let hwnd = find_window_by_title(ROOT_TITLE);
    if hwnd == 0 {
        return false;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}

/// 当前进程行情条窗口的物理屏幕矩形：(left, top, width, height)。
pub fn bar_window_visible_rect() -> Option<(i32, i32, i32, i32)> {
    let hwnd = find_bar_window();
    if hwnd == 0 || unsafe { IsWindowVisible(hwnd) } == 0 {
        return None;
    }
    window_rect(hwnd)
}

/// GPUI 行情条拖动：仅改位置，尺寸与置顶由协调线程维持。
pub fn move_bar_window_physical(x: i32, y: i32) -> bool {
    let hwnd = find_bar_window();
    if hwnd == 0 {
        return false;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}

/// GPUI 主窗沿用本应用统一的无边框剥离去掉 WS_CAPTION 残留；可安全每拍调用。
pub fn strip_main_window_frame() -> bool {
    let hwnd = find_window_by_title(ROOT_TITLE);
    hwnd != 0 && strip_window_frame(hwnd)
}

/// 设置窗已存在时激活原窗口（防重复打开的第二条路径）。
pub fn activate_existing_settings_window() -> bool {
    let hwnd = find_window_by_title_any_process(SETTINGS_TITLE);
    if hwnd == 0 {
        return false;
    }
    unsafe {
        ShowWindow(hwnd, crate::win32::SW_RESTORE);
        style_settings_glass(hwnd);
        SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetForegroundWindow(hwnd);
    }
    true
}

/// 设置窗的天然玻璃底层：Windows 11 Acrylic 透底模糊 + 深色标题栏 + 圆角。
/// GPUI 画半透明烟雾渐变与卡片；此处让 DWM 提供桌面背景的轻柔模糊。
/// 旧版 Windows / 不支持 Acrylic 时 DWM 调用静默忽略，GPUI 自己的半透明层仍生效。
unsafe fn style_settings_glass(hwnd: Hwnd) {
    if hwnd == 0 {
        return;
    }
    let dark = 1u32;
    let backdrop = DWMSBT_TRANSIENTWINDOW;
    let corner = DWMWCP_ROUND;
    let caption = 0x0022_201E; // #1E2022 (COLORREF 0x00BBGGRR)
    let caption_text = 0x00F4_F3F2; // #F2F3F4
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &caption_text, 4);
        restore_settings_taskbar_button(hwnd);
    }
}

const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
/// `GWLP_HWNDPARENT` 按文档在对话框语义下表示 owner（拥有者），不是父窗口。
const GWLP_HWNDPARENT: i32 = -8;

/// 设置窗的扩展样式：普通标题栏窗口，但不由任务栏单独建标签。
///
/// 旧 Slint/winit 版为了让设置窗不占任务栏按钮，曾强行加上 `WS_EX_TOOLWINDOW`；
/// 但 Windows 会把工具窗当小标题栏窗处理，原生标题栏只画关闭按钮，
/// 最小化/最大化即使 `WS_BORDER` 的 `WS_MINIMIZEBOX`/`WS_MAXIMIZEBOX` 都在也不显示，
/// 命中测试同样只返回 `HTCLOSE`。
///
/// 改为：清掉 `WS_EX_TOOLWINDOW`（恢复全部原生标题栏按钮），同时清掉
/// `WS_EX_APPWINDOW`（owned window 不强制在任务栏建标签；实测只设 owner
/// 而保留 APPWINDOW 时，启动早于显示的窗口仍可能在任务栏留下按钮，且 owner
/// 设置后不会自行刷新）。其它扩展位（含 NOREDIRECTIONBITMAP）保持不变。
fn settings_window_ex_style(ex_style: u32) -> u32 {
    ex_style & !(WS_EX_TOOLWINDOW | WS_EX_APPWINDOW)
}

/// 选择设置窗的 owner：只接受行情主窗，忽略无效值和自引用。
/// owned window 不单独占任务栏按钮，同时保留普通窗口的完整原生标题栏。
fn settings_window_owner(settings: Hwnd, main: Hwnd, current_owner: Hwnd) -> Option<Hwnd> {
    (main != 0 && main != settings && current_owner != main).then_some(main)
}

/// 去掉工具窗/强制任务栏样式，并把设置窗挂到同 exe 的行情主窗名下。
/// 样式与 owner 分别幂等，可被启动流程与 `present_settings_window` 重复调用。
unsafe fn restore_settings_taskbar_button(hwnd: Hwnd) {
    if hwnd == 0 {
        return;
    }
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
    let wanted = settings_window_ex_style(ex);
    if ex != wanted {
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize);
            // NOMOVE|NOSIZE|NOZORDER|NOACTIVATE|FRAMECHANGED
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020,
            );
        }
    }
    let main = find_main_window_for_settings(ROOT_TITLE);
    let current_owner = unsafe { GetWindowLongPtrW(hwnd, GWLP_HWNDPARENT) as Hwnd };
    if let Some(owner) = settings_window_owner(hwnd, main, current_owner) {
        unsafe { SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner) };
    }
}

/// 设置子进程在 `ui.show()` 之后调用：把自己的普通层级窗口提到 Z 序顶端并请求焦点。
/// 主窗已由协调线程暂时降为普通层级，因此这里的 HWND_TOP 足以让设置窗显示在最前；
/// 之后用户点击其他窗口，系统会按普通窗口规则把设置窗放到后面，不会强行粘在最前。
pub fn present_settings_window() {
    let hwnd = find_window_by_title(SETTINGS_TITLE);
    if hwnd == 0 {
        crate::trace_log("settings front: own hwnd not found");
        return;
    }
    unsafe {
        style_settings_glass(hwnd);
        SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetForegroundWindow(hwnd);
    }
    crate::trace_log("settings front: own window presented");
}

/// 行情条 HWND（按标题 + PID 过滤，排除同名外部窗口）。
/// HWND 由 GPUI 窗口创建，协调线程按窗口标题 + PID 查找。
pub(crate) fn find_bar_window() -> Hwnd {
    find_window_by_title(taskbar_data::VIEWPORT_TITLE)
}

/// 剥掉 OS 层残留的 1px 边框样式并关闭 DWM 非客户区渲染。
/// 幂等：样式已干净时不发任何 Win32 写调用，可安全地每轮（250ms）调用；
/// 窗口被 explorer / GPUI 重建后样式会回到带边框状态，届时自动重做。
pub fn strip_window_frame(hwnd: Hwnd) -> bool {
    // 回退开关：某台机器若因 DWM 表现异常需保留原样，设此 env 即完全跳过剥离。
    if std::env::var("STOCK_APP_KEEP_BORDER").is_ok() {
        return true;
    }
    if hwnd == 0 || unsafe { IsWindow(hwnd) } == 0 {
        return false;
    }
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (style & FRAME_STYLE_BITS) == 0 && (ex_style & FRAME_EX_STYLE_BITS) == 0 {
            return true;
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !FRAME_STYLE_BITS) as isize);
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (ex_style & !FRAME_EX_STYLE_BITS) as isize,
        );
        let disabled = DWMNCRP_DISABLED;
        DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &disabled, 4);
        let pref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref, 4);
        // 即便样式已剥掉，DWM 仍可能按默认亮色画 1px 边框 / 标题栏残留：
        // 显式把边框染成窗口底色并切沉浸式深色，彻底消掉白边。
        let border = DWM_BORDER_DARK;
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border, 4);
        let dark = 1u32;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark, 4);
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
    true
}

/// 启动恢复隐藏态：builder/首帧 egui 命令在 eframe 0.37 不一定生效，
/// 直接在 OS 层 ShowWindow(SW_HIDE) 兜底（幂等；恢复时 ROOT 的 Visible(true) 会再显示）。
/// FindWindowW / FindWindowExW 在这些 winit 窗口上不稳定，改用 EnumWindows
/// 枚举全部顶层窗口，按「标题 + 进程 ID」精确过滤（实机验证可行）。
struct MainWindowScan {
    hide: bool,
    restore: bool,
    topmost: bool,
    demote: bool,
    found: usize,
    visible: usize,
}

unsafe extern "system" fn enum_main_window(hwnd: Hwnd, lparam: isize) -> i32 {
    let s = &mut *(lparam as *mut MainWindowScan);
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), 256) };
    if n > 0 {
        let target = wide(ROOT_TITLE);
        let tlen = target.len() - 1; // 去掉 wide() 的结尾 0
        if n as usize == tlen && buf[..tlen] == target[..tlen] {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid == unsafe { GetCurrentProcessId() } {
                s.found += 1;
                if unsafe { IsWindowVisible(hwnd) } != 0 {
                    s.visible += 1;
                }
                if s.hide {
                    unsafe { ShowWindow(hwnd, 0) }; // SW_HIDE
                } else if s.restore {
                    unsafe {
                        ShowWindow(hwnd, SW_RESTORE);
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                        );
                        SetForegroundWindow(hwnd);
                    }
                } else if s.topmost {
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                } else if s.demote {
                    // 设置窗打开期间主窗回到普通层级：设置窗可被正常聚焦 / 交互，
                    // 用户点击其他窗口时设置窗也会按系统普通层级退到后面。
                    unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
        }
    }
    1
}

fn scan_main_windows(hide: bool, restore: bool, topmost: bool, demote: bool) -> MainWindowScan {
    let mut s = MainWindowScan {
        hide,
        restore,
        topmost,
        demote,
        found: 0,
        visible: 0,
    };
    unsafe { EnumWindows(enum_main_window, &mut s as *mut _ as isize) };
    s
}

/// 逐个隐藏所有同标题 ROOT 窗口。
pub fn force_hide_main_window() -> bool {
    scan_main_windows(true, false, false, false).found > 0
}

/// 所有同标题窗口都不可见才算隐藏成功；HWND 未就绪返回 false 继续重试。
pub fn main_window_is_hidden() -> bool {
    let s = scan_main_windows(false, false, false, false);
    s.found > 0 && s.visible == 0
}

/// Restore, activate and pin the main window after a tray request.
pub fn show_main_window() -> bool {
    scan_main_windows(false, true, false, false).found > 0
}

/// Reassert main-window topmost state without moving or activating it.
fn pin_main_window() {
    let _ = scan_main_windows(false, false, true, false);
}

/// 设置窗打开期间把主窗从 TOPMOST 带回普通层级；只在状态切换时调用。
fn demote_main_window_for_settings() {
    let _ = scan_main_windows(false, false, false, true);
}

/// 设置窗存在 / 启动保护期内暂停主窗置顶，关闭后恢复 MAIN 的 TOPMOST。
/// 250ms 协调线程每拍调用；幂等，状态未变时只读窗口标题枚举。
fn sync_main_window_for_settings() {
    if MENU_OPEN.load(Ordering::Relaxed) {
        return; // 弹出菜单位于主窗之上时，暂停每拍置顶，避免遮住菜单
    }
    let settings_visible = find_window_by_title_any_process(SETTINGS_TITLE) != 0;
    if settings_visible {
        SETTINGS_LAUNCH_DEADLINE.store(0, Ordering::Relaxed);
        if !SETTINGS_MAIN_DEMOTED.swap(true, Ordering::Relaxed) {
            crate::trace_log("settings front: visible; main demoted");
            demote_main_window_for_settings();
        }
        return;
    }
    let deadline = SETTINGS_LAUNCH_DEADLINE.load(Ordering::Relaxed);
    if deadline != 0 && tick_ms() < deadline {
        // 子进程刚 spawn，native 窗口可能尚未出现：维持让出状态直到它可见。
        if !SETTINGS_MAIN_DEMOTED.swap(true, Ordering::Relaxed) {
            demote_main_window_for_settings();
        }
        return;
    }
    SETTINGS_LAUNCH_DEADLINE.store(0, Ordering::Relaxed);
    if SETTINGS_MAIN_DEMOTED.swap(false, Ordering::Relaxed) {
        crate::trace_log("settings front: closed; main topmost restored");
    }
    pin_main_window();
}

// ── 协调线程核心 ────────────────────────────────────────────

unsafe extern "system" fn on_foreground(
    _: EventHook,
    _: u32,
    _: Hwnd,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    // 前台一切换就静默重抢（节流 300ms）。这是"被开始菜单打断后 100% 恢复"的关键
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = tick_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now.wrapping_sub(last) < 300 {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    silent_repin();
}

unsafe extern "system" fn on_tick(_: Hwnd, _: u32, _: usize, _: u32) {
    reposition_and_pin();
    sync_main_window_for_settings();
    tick_tray_quote_fallback();
}

// ── 托盘图标 / 全局热键（第二十四轮） ────────────────────────
// 控制面：Ctrl+Shift+S 全局唤起主界面；托盘图标左键显示主界面、右键菜单
// （显示主界面 / 设置 / 退出）。设置走 spawn_settings_ui，其余复用 SHOW_MAIN
// 信号与退出路径，与行情条右键菜单完全同构。
/// 托盘线程只上报菜单请求，由 GPUI 主窗 tick 在 UI 线程创建共享弹出窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuRequest {
    Taskbar,
    Tray,
}
static MENU_REQUEST: AtomicU8 = AtomicU8::new(0);

pub(crate) fn take_menu_request() -> Option<MenuRequest> {
    match MENU_REQUEST.swap(0, Ordering::Relaxed) {
        1 => Some(MenuRequest::Taskbar),
        2 => Some(MenuRequest::Tray),
        _ => None,
    }
}

/// 共享 GPUI 菜单已显示：继续冻结行情条的置顶与几何调整直到菜单关闭。
pub(crate) fn set_popup_menu_open(open: bool) {
    MENU_OPEN.store(open, Ordering::Relaxed);
}

/// GPUI 菜单窗口创建后按捕获的原生屏幕坐标定位并提升到 HWND_TOPMOST。
pub(crate) fn pin_popup_menu(cursor: Option<(i32, i32)>) {
    // GPUI 的 open_window future 在原生 HWND 变为 WS_VISIBLE 之前就可能完成；
    // 延后短暂重试，避免 EnumWindows 因窗口尚不可见而漏掉菜单。
    let _ = std::thread::Builder::new()
        .name("popup-topmost".into())
        .spawn(move || {
            for _ in 0..20 {
                let hwnd = find_window_by_title(crate::gpui_menu::popup_title());
                if hwnd != 0 {
                    let point = cursor.or_else(|| {
                        let mut point = Point { x: 0, y: 0 };
                        (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
                    });
                    let mut rect = RectL {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    let has_rect = unsafe { GetWindowRect(hwnd, &mut rect) } != 0;
                    let Some((cursor_x, cursor_y)) = point else {
                        crate::trace_log("gpui menu: cursor position unavailable; kept initial bounds");
                        return;
                    };
                    let width = (rect.right - rect.left).max(1);
                    let height = (rect.bottom - rect.top).max(1);
                    let monitor = unsafe {
                        MonitorFromPoint(
                            Point {
                                x: cursor_x,
                                y: cursor_y,
                            },
                            MONITOR_DEFAULTTONEAREST,
                        )
                    };
                    let mut info = MonitorInfo {
                        cb_size: std::mem::size_of::<MonitorInfo>() as u32,
                        rc_monitor: RectL {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        },
                        rc_work: RectL {
                            left: 0,
                            top: 0,
                            right: 0,
                            bottom: 0,
                        },
                        dw_flags: 0,
                    };
                    let has_work_area = monitor != 0
                        && unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
                    let (mut x, mut y) = (cursor_x, cursor_y);
                    if has_rect && has_work_area {
                        if x + width > info.rc_work.right {
                            x -= width;
                        }
                        if y + height > info.rc_work.bottom {
                            y -= height;
                        }
                        x = x.clamp(info.rc_work.left, (info.rc_work.right - width).max(info.rc_work.left));
                        y = y.clamp(info.rc_work.top, (info.rc_work.bottom - height).max(info.rc_work.top));
                    }
                    let ok = unsafe {
                        SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            x,
                            y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        ) != 0
                    };
                    crate::trace_log(&format!(
                        "gpui menu: positioned at {x},{y} for cursor {cursor_x},{cursor_y}; topmost ok={ok}"
                    ));
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            crate::trace_log("gpui menu: popup HWND not found for topmost after retry");
        });
}

/// 鼠标在物理像素中的位置与所在显示器；GPUI 用同一 HMONITOR 标识显示器并换算逻辑坐标。
pub(crate) fn cursor_monitor_rect(x: i32, y: i32) -> Option<(gpui::DisplayId, i32, i32, i32, i32)> {
    let mut info = crate::win32::MonitorInfo {
        cb_size: std::mem::size_of::<crate::win32::MonitorInfo>() as u32,
        rc_monitor: RectL {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        rc_work: RectL {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        dw_flags: 0,
    };
    // SAFETY: monitor 由系统按坐标返回；info 为正确布局的可写结构且尺寸由 cb_size 指定。
    unsafe {
        let monitor =
            crate::win32::MonitorFromPoint(Point { x, y }, crate::win32::MONITOR_DEFAULTTONEAREST);
        if monitor == 0 || crate::win32::GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let r = info.rc_monitor;
        Some((
            gpui::DisplayId::new(monitor as u64),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
        ))
    }
}

/// 拉起自身 `--settings-ui` 子进程（独立 GPUI 事件循环，与主窗各占一个进程）。
/// 返回是否成功创建进程；成功后把设置子进程加入前台授权名单。
fn spawn_settings_ui() -> bool {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            crate::trace_log(&format!("settings spawn failed (current_exe): {e}"));
            return false;
        }
    };
    // 主进程与设置窗都是 GUI 子系统，本身不分配控制台（CLI 输出由入口单独接回）。
    // 仍为子进程保留 CREATE_NO_WINDOW，避免 console 父进程拉起时额外分配控制台。
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--settings-ui");
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match cmd.spawn() {
        Ok(child) => {
            let pid = child.id();
            // 允许设置子进程把自身窗口设为前台；不改变它的窗口层级。
            unsafe {
                AllowSetForegroundWindow(pid);
            }
            crate::trace_log(&format!("settings child spawned pid={pid}"));
            // 不 join：子进程生命周期独立，主进程继续跑 GPUI 事件循环。
            true
        }
        Err(e) => {
            crate::trace_log(&format!("settings spawn failed: {e}"));
            false
        }
    }
}

/// 打开设置窗（主窗右键菜单与托盘 / 行情条菜单共用唯一入口）。
/// 先临时让出主窗的 TOPMOST，再拉起 / 激活设置窗；设置窗关闭后由协调线程恢复置顶。
pub fn open_settings_window() {
    if find_window_by_title_any_process(SETTINGS_TITLE) != 0 {
        SETTINGS_LAUNCH_DEADLINE.store(0, Ordering::Relaxed);
        if !SETTINGS_MAIN_DEMOTED.swap(true, Ordering::Relaxed) {
            demote_main_window_for_settings();
        }
        let activated = activate_existing_settings_window();
        crate::trace_log(&format!(
            "settings front: existing window activated ok={activated}"
        ));
        return;
    }
    // 先在协调线程看到设置窗之前就让出置顶，并保留 4s 启动保护期，
    // 避免子进程创建窗口前的 250ms tick 把主窗重新置顶。
    SETTINGS_LAUNCH_DEADLINE.store(tick_ms().saturating_add(4000), Ordering::Relaxed);
    if !SETTINGS_MAIN_DEMOTED.swap(true, Ordering::Relaxed) {
        demote_main_window_for_settings();
    }
    if !spawn_settings_ui() {
        SETTINGS_LAUNCH_DEADLINE.store(0, Ordering::Relaxed);
    }
}

/// 托盘隐藏窗口的 WndProc。热键与托盘消息都投递到这个窗口。
unsafe extern "system" fn tray_wndproc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    match msg {
        WM_HOTKEY => {
            // Ctrl+Shift+S：与行情条「显示主界面」同构，只置请求位。
            SHOW_MAIN.store(true, Ordering::Relaxed);
            0
        }
        TRAY_CALLBACK => {
            match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    SHOW_MAIN.store(true, Ordering::Relaxed);
                }
                WM_RBUTTONUP => {
                    // 托盘图标：三项菜单（显示主界面 / 设置 / 退出）。
                    crate::trace_log("tray RBUTTONUP");
                    MENU_REQUEST.store(2, Ordering::Relaxed);
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => 0,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 从 exe 同目录 `resources/app_icon.ico` 加载自定义托盘图标。
/// 缺失 / 损坏时回退到编译期嵌入的 `assets/app_icon.ico`（`CreateIconFromResourceEx`
/// 从内存创建，双击 exe 直接运行也能显示），再不行返回 None 交给调用方回退系统默认。
fn load_tray_icon() -> Option<isize> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let res = dir.join("resources").join("app_icon.ico");
    let side = dir.join("app_icon.ico");
    // 优先 exe 同目录 resources/，其次 exe 同目录。
    for candidate in [res, side] {
        let s = candidate.to_str()?;
        let w = wide(s);
        // IMAGE_ICON=1, LR_LOADFROMFILE=0x10，宽高 0 用图标原始尺寸。
        let h = unsafe { LoadImageW(0, w.as_ptr(), 1, 0, 0, 0x10) };
        if h != 0 {
            return Some(h);
        }
    }
    hicon_from_embedded_ico()
}

/// 编译期嵌入的托盘图标（与 assets/app_icon.ico、主窗口图标同源）。
const EMBEDDED_TRAY_ICO: &[u8] = include_bytes!("../../assets/app_icon.ico");

/// 解析内存中的 .ico（ICONDIR + 目录项），取最大帧用 CreateIconFromResourceEx 建 HICON。
/// 纯静态数据解析，无分配、无文件 IO；失败返回 None（headless 亦安全）。
fn hicon_from_embedded_ico() -> Option<isize> {
    if EMBEDDED_TRAY_ICO.len() < 6 {
        return None;
    }
    // ICONDIR: reserved(2) type(2, 必须 1=icon) count(2)
    let count = u16::from_le_bytes([EMBEDDED_TRAY_ICO[4], EMBEDDED_TRAY_ICO[5]]) as usize;
    let mut best: Option<(usize, usize, usize)> = None; // (宽度, 数据偏移, 数据长度)
    for i in 0..count {
        let e = 6 + i * 16;
        if e + 16 > EMBEDDED_TRAY_ICO.len() {
            return None;
        }
        let entry = &EMBEDDED_TRAY_ICO[e..e + 16];
        let width = if entry[0] == 0 {
            256usize
        } else {
            entry[0] as usize
        };
        let bytes = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        if offset.saturating_add(bytes) > EMBEDDED_TRAY_ICO.len() {
            return None;
        }
        if best.is_none() || width > best.unwrap().0 {
            best = Some((width, offset, bytes));
        }
    }
    let (_, offset, bytes) = best?;
    let frame = &EMBEDDED_TRAY_ICO[offset..offset + bytes];
    // LR_DEFAULTSIZE=0x40：cx/cy 传 0 用系统默认托盘尺寸。
    let h = unsafe {
        CreateIconFromResourceEx(frame.as_ptr(), bytes as u32, 1, 0x0003_0000, 0, 0, 0x40)
    };
    (h != 0).then_some(h)
}

/// 在协调线程上安装托盘图标与全局热键。失败静默降级（headless / 老系统）。
unsafe fn install_tray_and_hotkey() -> Option<Hwnd> {
    let instance = GetModuleHandleW(std::ptr::null());
    // wide() 返回临时 Vec；必须先绑定到变量，否则 as_ptr() 在语句末悬垂。
    let class_name = wide(TRAY_CLASS);
    let window_name = wide(TRAY_CLASS);
    let cls = WndClassExW {
        cb_size: std::mem::size_of::<WndClassExW>() as u32,
        style: 0,
        wnd_proc: Some(tray_wndproc),
        cls_extra: 0,
        wnd_extra: 0,
        instance,
        icon: 0,
        cursor: 0,
        background: 0,
        menu: std::ptr::null(),
        class_name: class_name.as_ptr(),
        icon_sm: 0,
    };
    if RegisterClassExW(&cls) == 0 {
        return None;
    }
    let hwnd = CreateWindowExW(
        0,
        class_name.as_ptr(),
        window_name.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        instance,
        std::ptr::null(),
    );
    if hwnd == 0 {
        return None;
    }
    // Ctrl+Shift+S；若被其它程序占用则仅托盘可用，不阻断启动。
    RegisterHotKey(hwnd, HOTKEY_ID, MOD_CONTROL | MOD_SHIFT, VK_S);

    // 自定义托盘图标：exe 同目录 resources/app_icon.ico；缺失或损坏时回退系统默认。
    let icon =
        load_tray_icon().unwrap_or_else(|| unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) });
    let tip = wide("A股行情监控");
    let mut data = NotifyIconDataW {
        cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
        hwnd,
        u_id: 0,
        u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        u_callback_message: TRAY_CALLBACK,
        h_icon: icon,
        sz_tip: [0; 128],
        dw_state: 0,
        dw_state_mask: 0,
        sz_info: [0; 256],
        u_version: 0,
        sz_info_title: [0; 64],
        dw_info_flags: 0,
        guid_item: Guid {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0; 8],
        },
        h_balloon_icon: 0,
    };
    let n = tip.len().min(data.sz_tip.len());
    data.sz_tip[..n].copy_from_slice(&tip[..n]);
    Shell_NotifyIconW(NIM_ADD, &data);
    Some(hwnd)
}

fn run_message_loop() {
    unsafe {
        // 托盘图标 + 全局热键（失败静默降级，不影响行情条）。
        let _tray_hwnd = install_tray_and_hotkey();
        // 前台切换事件（WINEVENT_OUTOFCONTEXT 要求安装线程泵消息，回调才会被送达）
        let _hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            0,
            on_foreground as EventHookProc,
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        // 250ms：任务栏沉浸层压住行情条后尽快恢复；菜单打开期间由 MENU_OPEN 冻结。
        SetTimer(0, 1, 250, on_tick as TimerProc);
        reposition_and_pin();

        loop {
            let mut msg = Msg {
                hwnd: 0,
                message: 0,
                wparam: 0,
                lparam: 0,
                time: 0,
                pt_x: 0,
                pt_y: 0,
            };
            let r = GetMessageW(&mut msg, 0, 0, 0);
            if r <= 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// 启用托盘行情轮播降级（任务栏行情条 setup 失败时的兜底）。
/// 对齐 Python 真源 `SystemTray.enable_quote_fallback`：任务栏不可用时
/// 仍让用户在托盘 tip 看到行情，保证信息不丢。
pub(crate) fn enable_tray_quote_fallback() {
    TRAY_QUOTE_ON.store(true, Ordering::SeqCst);
    crate::trace_log("tray quote fallback: enabled");
}

/// 由主窗 tick 线程写入最新行情文本（降级开启时才有意义）。
pub(crate) fn set_tray_quote_text(text: String) {
    if let Ok(mut g) = TRAY_QUOTE_TEXT.lock() {
        *g = text;
    }
}

/// 250ms 协调线程调用：文本变化时用 NIM_MODIFY + NIF_TIP 刷新托盘提示。
/// 仅降级开启时工作；托盘窗口缺失或未变化则静默跳过。
fn tick_tray_quote_fallback() {
    if !TRAY_QUOTE_ON.load(Ordering::SeqCst) {
        return;
    }
    let text = match TRAY_QUOTE_TEXT.lock() {
        Ok(g) => g.clone(),
        Err(_) => return,
    };
    if text.is_empty() {
        return;
    }
    {
        let mut last = match TRAY_LAST_TIP.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if *last == text {
            return;
        }
        *last = text.clone();
    }
    unsafe {
        let class = wide(TRAY_CLASS);
        let name = wide(TRAY_CLASS);
        let hwnd = FindWindowW(class.as_ptr(), name.as_ptr());
        if hwnd == 0 {
            return;
        }
        let icon = load_tray_icon().unwrap_or_else(|| LoadIconW(0, IDI_APPLICATION as *const u16));
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            u_id: 0,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: TRAY_CALLBACK,
            h_icon: icon,
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: Guid {
                data1: 0,
                data2: 0,
                data3: 0,
                data4: [0; 8],
            },
            h_balloon_icon: 0,
        };
        let tip = wide(&text);
        let n = tip.len().saturating_sub(1).min(data.sz_tip.len());
        data.sz_tip[..n].copy_from_slice(&tip[..n]);
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// 用现有托盘图标弹出封单骤减提醒（NIM_MODIFY + NIF_INFO）。
/// 纯 Win32 消息，零新依赖；托盘窗口缺失时静默返回，不影响行情刷新。
pub(crate) fn show_seal_alert(title: &str, body: &str) {
    unsafe {
        let class = wide(TRAY_CLASS);
        let name = wide(TRAY_CLASS);
        let hwnd = FindWindowW(class.as_ptr(), name.as_ptr());
        if hwnd == 0 {
            return;
        }
        let icon = load_tray_icon().unwrap_or_else(|| LoadIconW(0, IDI_APPLICATION as *const u16));
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            u_id: 0,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_INFO,
            u_callback_message: TRAY_CALLBACK,
            h_icon: icon,
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: NIIF_WARNING,
            guid_item: Guid {
                data1: 0,
                data2: 0,
                data3: 0,
                data4: [0; 8],
            },
            h_balloon_icon: 0,
        };
        let info = wide(body);
        let n = info.len().saturating_sub(1).min(data.sz_info.len());
        data.sz_info[..n].copy_from_slice(&info[..n]);
        let tit = wide(title);
        let m = tit.len().saturating_sub(1).min(data.sz_info_title.len());
        data.sz_info_title[..m].copy_from_slice(&tit[..m]);
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// 静默重抢 topmost：**单次** `HWND_TOPMOST` 重申，不 NOTOPMOST→TOPMOST 双跳。
/// 依据：每 250ms 的 `reposition_and_pin` 一直就是这样重申的，实机从未闪屏；而
/// 双跳会让透明窗口瞬间掉出 topmost 带，DWM 重排表现为点击桌面 / 切换前台时
/// 「闪白一下」（第二十七轮），条件化跳过又会使行情条被任务栏沉浸层压住后
/// 不再回来（第二十八轮）。单次重申兼得「不闪屏」与「点击任务栏后必回来」。
fn silent_repin() {
    if MENU_OPEN.load(Ordering::Relaxed) {
        return; // 不打扰正在显示的原生菜单
    }
    const FLAGS: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return;
        }
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, FLAGS);
    }
}

/// 行情条扩展样式目标值：WS_EX_TOOLWINDOW（不在任务栏 / Alt-Tab 出现）+
/// WS_EX_NOACTIVATE（点击不激活、不抢前台）。恢复旧 egui builder 的
/// with_taskbar(false) / with_active(false) 语义，由协调线程在 Win32 层补齐。
/// 幂等：已合规时返回原值，调用方据此跳过写。
fn bar_ex_style(ex_style: u32) -> u32 {
    const WS_EX_APPWINDOW: u32 = 0x0004_0000;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    (ex_style & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
}

/// 重新定位（几何变化才需要真正动窗口），随后静默重抢
fn reposition_and_pin() {
    if MENU_OPEN.load(Ordering::Relaxed) {
        return; // 菜单打开期间不动窗口，避免菜单被 z 序变化挤掉
    }
    // Win11（build>=22000）任务栏为 XAML 合成层，SetParent 子窗口会被
    // DesktopWindowContentBridge 盖住不可见（Python 版 _is_windows_11 同判）。
    // 悬浮路径与嵌入路径在此分流。
    if !is_windows_11() && embed_bar_into_taskbar() {
        reposition_embedded_child();
        return;
    }
    reposition_overlay();
}

fn is_windows_11() -> bool {
    #[cfg(windows)]
    {
        os_build() >= 22000
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn os_build() -> u32 {
    let mut ver = OSVERSIONINFOW {
        dwOSVersionInfoSize: 0,
        dwMajorVersion: 0,
        dwMinorVersion: 0,
        dwBuildNumber: 0,
        dwPlatformId: 0,
        szCSDVersion: [0; 128],
    };
    ver.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    let ok = unsafe { crate::win32::RtlGetVersion(&mut ver as *mut _ as *mut std::ffi::c_void) };
    if ok == 0 {
        ver.dwBuildNumber
    } else {
        0
    }
}

#[cfg(not(windows))]
fn os_build() -> u32 {
    0
}

/// Win10 及更早：SetParent 嵌入 Shell_TrayWnd（一次性，幂等）。
fn embed_bar_into_taskbar() -> bool {
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return false;
        }
        let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), std::ptr::null());
        if tray == 0 {
            return false;
        }
        static EMBEDDED: AtomicBool = AtomicBool::new(false);
        if EMBEDDED.load(Ordering::Relaxed) {
            return true;
        }
        const GWL_STYLE: i32 = -16;
        const WS_CHILD: isize = 0x4000_0000;
        const WS_POPUP: isize = 0x8000_0000;
        crate::win32::SetLastError(0);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_CHILD) & !WS_POPUP);
        let parent = crate::win32::SetParent(hwnd, tray);
        let err = crate::win32::GetLastError();
        if parent == 0 && err != 0 {
            crate::trace_log(&format!("taskbar embed failed: err={err}"));
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            return false;
        }
        EMBEDDED.store(true, Ordering::Relaxed);
        crate::trace_log("taskbar embed: embedded");
    }
    true
}

/// 嵌入成功后：子窗口用 SetWindowPos 在父坐标内定位（无 TOPMOST）。
fn reposition_embedded_child() {
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return;
        }
        let dpr = bar_dpr();
        let (w_l, _h_l) = bar_logical_size();
        let w_l = w_l.max(120.0);
        let (tb_w, tb_h) = match window_rect(FindWindowW(
            wide("Shell_TrayWnd").as_ptr(),
            std::ptr::null(),
        )) {
            Some(t) => (t.2 - t.0, t.3 - t.1),
            None => (w_l as i32, 80),
        };
        let h_phys = (tb_h - 4).max((24.0 * dpr) as i32).max(1);
        let w_phys = (w_l * dpr).round() as i32;
        let w_phys = w_phys.min(tb_w.max(120));
        let Some((x, y, w, h)) = compute_bar_rect(w_phys, h_phys) else {
            return;
        };
        SetWindowPos(hwnd, 0, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

/// 原有 TOPMOST 悬浮路径（Win11 或嵌入失败时用）。
fn reposition_overlay() {
    unsafe {
        let mut hwnd = BAR_HWND_CACHE.load(Ordering::Relaxed) as Hwnd;
        if hwnd == 0 || IsWindow(hwnd) == 0 {
            hwnd = find_bar_window();
            BAR_HWND_CACHE.store(hwnd as i64, Ordering::Relaxed);
        }
        if hwnd == 0 {
            return;
        }
        // 先剥掉窗口残留的 WS_BORDER / WS_EX_WINDOWEDGE（幂等）。
        strip_window_frame(hwnd);
        // 补齐 WS_EX_TOOLWINDOW + WS_EX_NOACTIVATE（见 bar_ex_style）；
        // 写回后 SetWindowPos FRAMECHANGED 触发重算非客户区。
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let want = bar_ex_style(ex_style);
        if ex_style != want {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want as isize);
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
        // 关闭 Win11 自动圆角（消除行情条圆角边框，同 Python `_disable_dwm_round_corners`）
        let pref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref,
            std::mem::size_of::<u32>() as u32,
        );

        // DPR 由 GPUI 渲染线程每帧回写；未就绪时回落系统 DPI。
        let dpr = bar_dpr();
        let (w_l, _h_l) = bar_logical_size();
        let w_l = w_l.max(120.0);
        // 高度贴任务栏（同 Python `bar_h_phys = tb_h - 4`）。旧实现取
        // min(h_l*dpr, tb_h-4)：在初始高度较小后会把行情条压成一条细线，故改为
        // 直接采用任务栏可用高度。
        let (tb_w, tb_h) = match window_rect(FindWindowW(
            wide("Shell_TrayWnd").as_ptr(),
            std::ptr::null(),
        )) {
            Some(t) => (t.2 - t.0, t.3 - t.1),
            None => (w_l as i32, 80),
        };
        let h_phys = (tb_h - 4).max((24.0 * dpr) as i32).max(1);
        let w_phys = (w_l * dpr).round() as i32;
        let w_phys = w_phys.min(tb_w.max(120));
        let Some((x, y, w, h)) = compute_bar_rect(w_phys, h_phys) else {
            return;
        };
        // 直接读当前矩形比对：几何未变跳过 SetWindowPos，用户拖动后仍能钉回。
        if let Some((l, t, rr, b)) = window_rect(hwnd) {
            if l == x && t == y && rr - l == w && b - t == h {
                return;
            }
        }
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// 单调毫秒（引擎在本线程内只做节流比较，GetTickCount wrap 用 wrapping_sub 抵御）
fn tick_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let s = START.get_or_init(Instant::now);
    s.elapsed().as_millis() as u64
}

/// 配置下发转发（app.rs / 设置窗热重载调用；实现在 taskbar_data）。
pub fn configure(cfg: &AppConfig) {
    taskbar_data::configure(cfg)
}

/// 是否启用（`STOCK_APP_TASKBAR=0` 关闭）。转发至 taskbar_data。
pub fn enabled() -> bool {
    taskbar_data::enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_strings_null_terminated() {
        assert_eq!(wide("ab"), vec![b'a' as u16, b'b' as u16, 0]);
    }

    #[test]
    fn frame_style_bits_cover_winit_border_flags() {
        // winit 0.30.13 `to_window_styles()` 对**所有**窗口无条件带：
        //   style    = WS_CAPTION | WS_BORDER | WS_CLIPSIBLINGS | WS_SYSMENU
        //   style_ex = WS_EX_WINDOWEDGE | WS_EX_ACCEPTFILES
        // 第十轮改 `with_resizable(false)` 只动 WS_SIZEBOX，覆盖不到这些位。
        let winit_base = WS_CAPTION | WS_BORDER | WS_SYSMENU;
        assert_eq!(winit_base & FRAME_STYLE_BITS, winit_base);
        assert_ne!(WS_EX_WINDOWEDGE & FRAME_EX_STYLE_BITS, 0);
        assert_ne!(WS_THICKFRAME & FRAME_STYLE_BITS, 0);
        // 必须保留的位不能被误清
        const WS_POPUP: u32 = 0x8000_0000;
        const WS_VISIBLE: u32 = 0x1000_0000;
        const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
        assert_eq!((WS_POPUP | WS_VISIBLE) & FRAME_STYLE_BITS, 0);
        assert_eq!(WS_EX_TOOLWINDOW & FRAME_EX_STYLE_BITS, 0);
    }

    #[test]
    fn pack_unpack_bar_logical_size() {
        push_bar_logical_size(320.0, 40.0);
        let (w, h) = bar_logical_size();
        assert_eq!(w, 320.0);
        assert_eq!(h, 40.0);
        // 未写入时回落旧默认
        BAR_LOGICAL.store(0, Ordering::Relaxed);
        assert_eq!(bar_logical_size(), (320.0, 40.0));
    }

    #[test]
    fn bar_ex_style_adds_toolwindow_and_noactivate() {
        // 裸样式：补齐两个扩展位，且不误清其它位
        assert_eq!(
            bar_ex_style(0),
            WS_EX_TOOLWINDOW_LOCAL | WS_EX_NOACTIVATE_LOCAL
        );
        // APPWINDOW 必须被压掉（任务栏按钮根因）
        assert_eq!(
            bar_ex_style(WS_EX_APPWINDOW_LOCAL),
            WS_EX_TOOLWINDOW_LOCAL | WS_EX_NOACTIVATE_LOCAL
        );
        // 已合规时幂等（调用方据此跳过 Win32 写）
        let good = WS_EX_TOOLWINDOW_LOCAL | WS_EX_NOACTIVATE_LOCAL;
        assert_eq!(bar_ex_style(good), good);
        // 保留无关位
        assert_eq!(
            bar_ex_style(WS_EX_TOOLWINDOW_LOCAL | 0x0000_0100),
            WS_EX_TOOLWINDOW_LOCAL | WS_EX_NOACTIVATE_LOCAL | 0x0000_0100
        );
    }

    #[test]
    fn settings_window_ex_style_keeps_caption_without_taskbar_tab() {
        // GPUI 创建普通窗口时的扩展样式（含 NOREDIRECTIONBITMAP）。
        let gpui_normal = 0x0020_0000 | WS_EX_APPWINDOW | 0x0000_0100;
        // 旧设置窗守卫的产物：清掉 APPWINDOW 并塞入 TOOLWINDOW。
        let legacy_toolwindow = (gpui_normal & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW;
        // 期望：普通标题栏窗口，无 TOOLWINDOW（不会少最小化/最大化），无 APPWINDOW（不占任务栏标签）。
        let expected = 0x0020_0000 | 0x0000_0100;
        assert_eq!(
            settings_window_ex_style(gpui_normal),
            expected,
            "GPUI 普通窗口只清 APPWINDOW，应保留 NOREDIRECTIONBITMAP 等其它位"
        );
        assert_eq!(
            settings_window_ex_style(legacy_toolwindow),
            expected,
            "旧工具窗样式应恢复为普通标题栏窗口，并由 owner 避免任务栏标签"
        );
        let restored = settings_window_ex_style(legacy_toolwindow);
        assert_eq!(restored & WS_EX_TOOLWINDOW, 0);
        assert_eq!(restored & WS_EX_APPWINDOW, 0);
        assert_eq!(restored & 0x0000_0100, 0x0000_0100);
        assert_eq!(settings_window_ex_style(restored), restored, "幂等");
    }

    #[test]
    fn settings_window_owner_is_main_window_once() {
        assert_eq!(settings_window_owner(20, 10, 0), Some(10));
        assert_eq!(settings_window_owner(20, 10, 10), None);
        assert_eq!(settings_window_owner(20, 0, 0), None);
        assert_eq!(settings_window_owner(20, 20, 0), None);
    }

    #[test]
    fn owner_lookup_accepts_only_same_executable() {
        let ours = r"D:\软件\stock-app\stock-app.exe";
        assert!(same_executable_path(Some(ours), Some(ours)));
        assert!(same_executable_path(
            Some(ours),
            Some(r"d:\软件\STOCK-APP\stock-app.exe")
        ));
        // 同名标题但另一个 Qt 应用：不是同一个 exe，不能当成行情主窗。
        assert!(!same_executable_path(
            Some(ours),
            Some(r"D:\software\qingjian\qingjian.exe")
        ));
        // 进程查询失败不得把两个 None 误判为同一程序。
        assert!(!same_executable_path(None, None));
        assert!(!same_executable_path(Some(ours), None));
        assert_eq!(process_exe_path(u32::MAX), None);
    }

    #[test]
    fn bar_dpr_roundtrip() {
        set_bar_dpr(1.5);
        assert_eq!(bar_dpr(), 1.5);
        set_bar_dpr(0.0); // 渲染线程未就绪 → 回落（此处系统 DPI 或 1.0，恒正）
        assert!(bar_dpr() > 0.0);
    }

    const WS_EX_TOOLWINDOW_LOCAL: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE_LOCAL: u32 = 0x0800_0000;
    const WS_EX_APPWINDOW_LOCAL: u32 = 0x0004_0000;
}
