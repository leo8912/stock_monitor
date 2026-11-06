//! 任务栏行情条（Win11 overlay 模式）—— python 版 `taskbar_quote_bar.py` 的 Rust 复刻。
//!
//! 与 Python 版的**关键差异（z 序管理）**：不再用「轮询探测是否被遮挡」的启发式
//! （该方案的失败态是"永远不抬"——v4.8.3 回归根因），改为两层保险：
//! 1. **事件驱动**：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`，前台一切换就
//!    静默重抢（`NOTOPMOST→TOPMOST`，不带 SHOWWINDOW，不闪屏），节流 300ms；
//! 2. **低频兜底**：每 2s 无条件静默重抢 + 必要时重新定位，即使事件全漏也能恢复。
//!
//! 开始菜单/搜索是 Shell 沉浸层，画在一切置顶窗口之上——这是系统设计，任何
//! 应用都盖不住；我们只保证「菜单一关就回来」，这是事件驱动能 100% 做到的。
//!
//! 结构：
//! - [`spawn_coordinator`]：独立 Win32 线程（GetMessage 循环），独占几何与 z 序；
//! - [`bar_ui`]：egui 二级视口渲染内容（透明窗口，仅绘制文字 + 顶部 2px 红绿条）。
//!
//! Win32 全部手写 FFI，零新依赖。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, Sense, Vec2, ViewportId};

use crate::app::{h_gradient, hex};
use crate::model::{self, Breadth};

// ── 配置（环境变量） ────────────────────────────────────────

pub const VIEWPORT_TITLE: &str = "stock-app-taskbar";

/// 是否启用（`STOCK_APP_TASKBAR=0` 关闭）
pub fn enabled() -> bool {
    !std::env::var("STOCK_APP_TASKBAR")
        .map(|v| v == "0")
        .unwrap_or(false)
}

fn per_page() -> usize {
    std::env::var("STOCK_APP_BAR_PER_PAGE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n >= 1)
        .unwrap_or(3)
}

fn carousel_secs() -> u64 {
    std::env::var("STOCK_APP_BAR_CAROUSEL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n >= 1)
        .unwrap_or(5)
}

fn show_dark() -> bool {
    std::env::var("STOCK_APP_BAR_DARK")
        .map(|v| v == "1")
        .unwrap_or(false)
}

// ── egui 二级视口 ───────────────────────────────────────────

pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of(VIEWPORT_TITLE)
}

fn default_logical_size() -> (f32, f32) {
    (220.0, 40.0)
}

/// 初次创建时的位置（物理像素按 DPR≈1.5 折成逻辑用，2s 内由协调线程校正）
pub fn initial_position() -> Option<Pos2> {
    let (w, h) = default_logical_size();
    let (w_phys, h_phys) = ((w * 1.5) as i32, (h * 1.5) as i32);
    compute_bar_rect(w_phys, h_phys).map(|(x, y, _, _)| Pos2::new(x as f32, y as f32))
}

pub(crate) fn builder() -> egui::ViewportBuilder {
    let mut b = egui::ViewportBuilder::default()
        .with_title(VIEWPORT_TITLE)
        .with_decorations(false)
        // 透明窗口 + alpha≈1 底色填充（同 Python：让整块区域都能接住点击）
        .with_transparent(true)
        .with_always_on_top()
        .with_resizable(true) // 必须 true：winit 会在非 resizable 时拦截程序化改尺寸
        .with_taskbar(false) // 不出现在任务栏/Alt-Tab（WS_EX_TOOLWINDOW）
        .with_active(false); // 不抢焦点（WS_EX_NOACTIVATE）
    if let Some(pos) = initial_position() {
        b = b.with_position(pos);
    }
    b
}

// ── 内容状态 ────────────────────────────────────────────────

/// 单只股票在行情条中的一行
struct BarRow {
    name: String,
    price: String,
    change: String,
    dark: Option<String>,
    color: Color32,
    dark_color: Color32,
}

impl BarRow {
    /// 列文本（名称/价格/涨跌幅[/暗盘]，同 Python `_stock_columns`）
    fn texts(&self) -> Vec<String> {
        let mut v = vec![self.name.clone(), self.price.clone(), self.change.clone()];
        if let Some(d) = &self.dark {
            v.push(d.clone());
        }
        v
    }
}

struct PrevPage {
    rows: Vec<BarRow>,
    started: Instant,
}

#[derive(Default)]
pub struct BarState {
    page: usize,
    last_flip: Option<Instant>,
    prev: Option<PrevPage>,
}

impl BarState {
    pub fn new() -> Self {
        Self::default()
    }
}

impl From<&model::Row> for BarRow {
    fn from(r: &model::Row) -> Self {
        Self {
            // model::Row 带 UI 装饰空格，这里去掉（Python 行情条也不用带空格文本）
            name: r.name_text.trim().to_string(),
            price: r.price_text.trim().to_string(),
            change: r.change_text.trim().to_string(),
            dark: (show_dark() && r.dark_text.trim() != "--")
                .then(|| r.dark_text.trim().to_string()),
            color: hex(r.color_hex),
            dark_color: hex(r.dark_color),
        }
    }
}

/// 列布局（同 Python：名称左对齐，其余右对齐；_COL_GAP=10 / _EDGE_PAD=4）
const COL_GAP: f32 = 10.0;
const EDGE_PAD: f32 = 4.0;
const STRIP_H: f32 = 2.0;
const FONT_SIZE: f32 = 12.0; // Python: Microsoft YaHei 9pt bold
const NEUTRAL: Color32 = Color32::from_rgb(136, 136, 136);

fn row_font() -> FontId {
    FontId::new(FONT_SIZE, FontFamily::Name("cjk_bold".into()))
}

/// 行情条渲染，由 app.rs 的主 ui 通过 show_viewport_immediate 驱动。
pub fn bar_ui(state: &mut BarState, ui: &mut egui::Ui, all: &[model::Row], breadth: Breadth) {
    let rect = ui.max_rect();
    let painter = ui.painter().clone();

    // 把本视口逻辑尺寸告诉协调线程（几何完全由它管）
    push_size_to_coordinator(rect.width(), rect.height());

    // 几乎不可见的底色：保证整块窗口区域可接收鼠标（同 Python alpha=1 填充）
    painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 1));

    // 顶部 2px 全市场红绿盘比例条
    paint_market_strip(&painter, rect, breadth);

    let per_page = per_page();
    let pages = all.len().div_ceil(per_page).max(1);

    // 轮播翻页：先把当前页快照成过渡帧，再翻页（含 outcubic 滑动+淡入动画）
    let due = state
        .last_flip
        .is_none_or(|t| t.elapsed() >= Duration::from_secs(carousel_secs()));
    if due && pages > 1 {
        let current: Vec<BarRow> = all
            .iter()
            .skip(state.page * per_page)
            .take(per_page)
            .map(BarRow::from)
            .collect();
        state.prev = Some(PrevPage {
            rows: current,
            started: Instant::now(),
        });
        state.page = (state.page + 1) % pages;
        state.last_flip = Some(Instant::now());
    }

    let page_rows: Vec<BarRow> = all
        .iter()
        .skip(state.page * per_page)
        .take(per_page)
        .map(BarRow::from)
        .collect();

    if page_rows.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "行情加载中…",
            row_font(),
            NEUTRAL,
        );
        return;
    }

    // 列宽按全部自选股计算（同 Python _recalc_width）
    let all_rows: Vec<BarRow> = all.iter().map(BarRow::from).collect();
    let col_w = column_widths(&painter, &all_rows);
    let col_right: Vec<f32> = col_right_edges(rect, &col_w);

    // 翻页过渡：新页从底部滑入淡入，旧页上滑淡出（OutCubic, 220ms）
    let anim = state.prev.take();
    match anim {
        Some(prev) if prev.started.elapsed() < ANIM_MS => {
            let t = (prev.started.elapsed().as_secs_f32() / ANIM_SECS).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - t).powi(3);
            let h = rect.height() - STRIP_H;
            paint_rows(
                &painter,
                &rect,
                &col_w,
                &col_right,
                &page_rows,
                h * (1.0 - eased),
                eased,
            );
            paint_rows(
                &painter,
                &rect,
                &col_w,
                &col_right,
                &prev.rows,
                -h * eased,
                1.0 - eased,
            );
            state.prev = Some(prev);
        }
        _ => paint_rows(&painter, &rect, &col_w, &col_right, &page_rows, 0.0, 1.0),
    }

    // 交互：左键/滚轮翻页，右键菜单（同 Python wheelEvent/mousePressEvent）
    let resp = ui.interact(rect, ui.scope_id(), Sense::click());
    if resp.clicked() {
        state.next_page(pages);
    }
    let wheel = ui.input(|i| i.smooth_scroll_delta.y);
    if wheel < -1.0 {
        state.next_page(pages);
    } else if wheel > 1.0 {
        state.prev_page(pages);
    }
    resp.context_menu(|ui| {
        if ui.button("显示主界面").clicked() {
            send_to_main(egui::ViewportCommand::Focus);
            ui.close();
        }
        if ui.button("设置").clicked() {
            SETTINGS.store(true, Ordering::Relaxed);
            send_to_main(egui::ViewportCommand::Focus);
            ui.close();
        }
        ui.separator();
        if ui.button("退出").clicked() {
            send_to_main(egui::ViewportCommand::Close);
            ui.close();
        }
    });
}

const ANIM_MS: Duration = Duration::from_millis(220);
const ANIM_SECS: f32 = 0.220;

fn send_to_main(cmd: egui::ViewportCommand) {
    let ui_ctx = egui_ctx();
    if let Some(c) = ui_ctx {
        c.send_viewport_cmd_to(egui::ViewportId::ROOT, cmd);
    }
}

impl BarState {
    fn next_page(&mut self, pages: usize) {
        if pages > 1 {
            self.page = (self.page + 1) % pages;
        }
    }
    fn prev_page(&mut self, pages: usize) {
        if pages > 1 {
            self.page = (self.page + pages - 1) % pages;
        }
    }
}

fn paint_market_strip(painter: &egui::Painter, rect: Rect, b: Breadth) {
    if b.total == 0 {
        return;
    }
    let total = b.total as f32;
    let up_w = rect.width() * b.up as f32 / total;
    let down_w = rect.width() * b.down as f32 / total;
    let flat_w = rect.width() - up_w - down_w;
    let mut x = rect.left();
    if up_w > 0.0 {
        h_gradient(
            painter,
            Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(up_w, STRIP_H)),
            Color32::from_rgba_unmultiplied(255, 69, 0, 220),
            Color32::from_rgba_unmultiplied(231, 76, 60, 200),
        );
        x += up_w;
    }
    if flat_w > 0.0 {
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(flat_w, STRIP_H)),
            0.0,
            Color32::from_rgba_unmultiplied(128, 128, 128, 120),
        );
        x += flat_w;
    }
    if down_w > 0.0 {
        h_gradient(
            painter,
            Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(down_w, STRIP_H)),
            Color32::from_rgba_unmultiplied(39, 174, 96, 200),
            Color32::from_rgba_unmultiplied(30, 132, 73, 220),
        );
    }
}

fn column_widths(painter: &egui::Painter, rows: &[BarRow]) -> Vec<f32> {
    let font = row_font();
    let n_cols = 3 + usize::from(show_dark());
    let mut w = vec![0.0f32; n_cols];
    for r in rows {
        for (i, t) in r.texts().iter().enumerate() {
            let tw = painter
                .layout_no_wrap(t.clone(), font.clone(), Color32::WHITE)
                .size()
                .x;
            w[i] = w[i].max(tw);
        }
    }
    w
}

/// 各列**右边界**（名称列左对齐用 col_left；数字列右对齐用右边界）
fn col_right_edges(rect: Rect, col_w: &[f32]) -> Vec<f32> {
    let mut x = rect.left() + EDGE_PAD;
    let mut out = Vec::with_capacity(col_w.len());
    for w in col_w {
        x += w;
        out.push(x);
        x += COL_GAP;
    }
    out
}

/// 绘制一页行（垂直偏移 `y_offset`、整体透明度 `opacity`，用于翻页过渡）
fn paint_rows(
    painter: &egui::Painter,
    rect: &Rect,
    col_w: &[f32],
    col_right: &[f32],
    rows: &[BarRow],
    y_offset: f32,
    opacity: f32,
) {
    if rows.is_empty() {
        return;
    }
    let font = row_font();
    let h = rect.height() - STRIP_H;
    let row_h = h / rows.len() as f32;

    for (i, r) in rows.iter().enumerate() {
        let cy = STRIP_H + i as f32 * row_h + row_h / 2.0 + y_offset;
        // 名称列左对齐（列左边界 = 右边界 - 列宽），其余右对齐（同 Python）
        painter.text(
            Pos2::new(col_right[0] - col_w[0], cy),
            Align2::LEFT_CENTER,
            &r.name,
            font.clone(),
            fade(r.color, opacity),
        );
        painter.text(
            Pos2::new(col_right[1], cy),
            Align2::RIGHT_CENTER,
            &r.price,
            font.clone(),
            fade(r.color, opacity),
        );
        painter.text(
            Pos2::new(col_right[2], cy),
            Align2::RIGHT_CENTER,
            &r.change,
            font.clone(),
            fade(r.color, opacity),
        );
        if let Some(d) = &r.dark {
            painter.text(
                Pos2::new(col_right[3], cy),
                Align2::RIGHT_CENTER,
                d,
                font.clone(),
                fade(r.dark_color, opacity),
            );
        }
    }
}

/// 文字淡出：缩 alpha（透明窗口上等价于淡出）
fn fade(c: Color32, t: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (t * 255.0) as u8)
}

// ── 跨线程共享（egui ↔ Win32 协调线程） ────────────────────

/// 行情条逻辑尺寸（w<<32|h），bar_ui 每帧写入；|1 避免 0 当哨兵
static BAR_LOGICAL: AtomicU64 = AtomicU64::new(0);
/// 主窗口「设置」请求（行情条右键菜单）
static SETTINGS: AtomicBool = AtomicBool::new(false);
/// egui Context（供回调读 DPR / 请求重绘 / 转发命令）
static EGUI_CTX: OnceLock<Mutex<Option<egui::Context>>> = OnceLock::new();

/// 主窗口每帧轮询一次：行情条是否点了「设置」
pub fn take_settings_request() -> bool {
    SETTINGS.swap(false, Ordering::Relaxed)
}

fn push_size_to_coordinator(w: f32, h: f32) {
    let packed = ((w as u32 as u64) << 32) | (h as u32 as u64);
    if packed != 0 {
        BAR_LOGICAL.store(packed, Ordering::Relaxed);
    }
}

fn logical_size() -> (f32, f32) {
    match BAR_LOGICAL.load(Ordering::Relaxed) {
        0 => default_logical_size(),
        packed => ((packed >> 32) as u32 as f32, packed as u32 as f32),
    }
}

fn egui_ctx() -> Option<egui::Context> {
    EGUI_CTX
        .get_or_init(|| Mutex::new(None))
        .lock()
        .ok()?
        .clone()
}

/// 启动协调线程（在 app 创建时调用一次）
pub fn spawn_coordinator(ctx: egui::Context) {
    std::thread::Builder::new()
        .name("taskbar-coordinator".into())
        .spawn(move || {
            if let Ok(mut g) = EGUI_CTX.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(ctx);
            }
            run_message_loop();
        })
        .expect("spawn taskbar coordinator");
}

// ── Win32 FFI（手写声明，零新依赖） ────────────────────────

type Hwnd = isize;
const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_SHOWWINDOW: u32 = 0x0040;
const SWP_NOOWNERZORDER: u32 = 0x0200;
const HWND_TOPMOST: Hwnd = -1;
const HWND_NOTOPMOST: Hwnd = -2;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWCP_DONOTROUND: u32 = 1;

#[repr(C)]
struct RectL {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
}

type EventHook = isize;

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class: *const u16, title: *const u16) -> Hwnd;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut RectL) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn SetWinEventHook(
        min: u32,
        max: u32,
        module: isize,
        proc: EventHookProc,
        process: u32,
        thread: u32,
        flags: u32,
    ) -> EventHook;
    fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc: TimerProc) -> usize;
    fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: Hwnd, attr: u32, value: *const u32, size: u32) -> i32;
}

/// 回调签名按 Win32 文档一字一句声明
type EventHookProc = unsafe extern "system" fn(
    hook: EventHook,
    event: u32,
    hwnd: Hwnd,
    object: i32,
    child: i32,
    thread: u32,
    time_ms: u32,
);
type TimerProc = unsafe extern "system" fn(hwnd: Hwnd, msg: u32, id: usize, time: u32);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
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

fn find_bar_window() -> Hwnd {
    unsafe { FindWindowW(std::ptr::null(), wide(VIEWPORT_TITLE).as_ptr()) }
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
}

fn run_message_loop() {
    unsafe {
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
        SetTimer(0, 1, 2000, on_tick as TimerProc);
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

/// 静默重抢 topmost（NOMOVE|NOSIZE，无几何变化 => 不打 DWM 合成，不闪屏）
fn silent_repin() {
    const FLAGS: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return;
        }
        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, FLAGS);
        SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, FLAGS);
    }
    if let Some(ctx) = egui_ctx() {
        ctx.request_repaint();
    }
}

/// 重新定位（几何变化才需要真正动窗口），随后静默重抢
fn reposition_and_pin() {
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return;
        }
        // 关闭 Win11 自动圆角（消除行情条圆角边框，同 Python `_disable_dwm_round_corners`）
        let pref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref,
            std::mem::size_of::<u32>() as u32,
        );

        let dpr = egui_ctx().map(|c| c.pixels_per_point()).unwrap_or(1.0);
        let (w_l, h_l) = logical_size();
        let w_l = w_l.max(120.0);
        let h_phys_target = (h_l * dpr).round() as i32;
        // 高度取 max(24*dpr, tb_h-4)，同 Python `bar_h_phys`
        let (tb_w, tb_h) = match window_rect(FindWindowW(
            wide("Shell_TrayWnd").as_ptr(),
            std::ptr::null(),
        )) {
            Some(t) => (t.2 - t.0, t.3 - t.1),
            None => (w_l as i32, h_phys_target + 100),
        };
        let h_phys = h_phys_target
            .max((24.0 * dpr) as i32)
            .min((tb_h - 4).max(1));
        let w_phys = (w_l * dpr).round() as i32;
        let w_phys = w_phys.min(tb_w.max(120));
        let Some((x, y, w, h)) = compute_bar_rect(w_phys, h_phys) else {
            return;
        };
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
    if let Some(ctx) = egui_ctx() {
        ctx.request_repaint();
    }
}

/// 单调毫秒（引擎在本线程内只做节流比较，GetTickCount wrap 用 wrapping_sub 抵御）
fn tick_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let s = START.get_or_init(Instant::now);
    s.elapsed().as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_strings_null_terminated() {
        assert_eq!(wide("ab"), vec![b'a' as u16, b'b' as u16, 0]);
    }

    #[test]
    fn pack_unpack_size() {
        push_size_to_coordinator(320.0, 40.0);
        let (w, h) = logical_size();
        assert_eq!(w, 320.0);
        assert_eq!(h, 40.0);
    }

    #[test]
    fn fade_alpha() {
        assert_eq!(
            fade(Color32::WHITE, 0.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 0)
        );
        assert_eq!(fade(Color32::WHITE, 1.0), Color32::WHITE);
    }

    #[test]
    fn bar_row_from_model_row_trims_decoration() {
        let r = model::Row {
            name_text: " 万向钱潮".into(),
            price_text: "13.12".into(),
            change_text: "-0.46% ".into(),
            color_hex: "#27ae60",
            seal_text: String::new(),
            seal_kind: None,
            dark_text: " -6014万 ".into(),
            dark_color: "#27ae60",
        };
        let b = BarRow::from(&r);
        assert_eq!(b.name, "万向钱潮");
        assert_eq!(b.change, "-0.46%");
        assert_eq!(b.price, "13.12");
    }
}
