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
//!
//! 本轮接线：`config.json` 的 7 个 `taskbar_*` 配置位通过 [`configure`] 下发到
//! [`BAR_CONFIG`]，优先级为「环境变量显式设置 > configure 的值 > 旧默认值」。
//! 其中 `taskbar_show_seal` 默认 true，控制「封单」列（位于涨跌幅与暗盘之间）。
//! **重要决策**：`taskbar::enabled()` 的语义（`STOCK_APP_TASKBAR=0` 关闭、未设置时
//! 默认开启视口）零改动；绝不拿 `taskbar_quote_enabled`（第九轮起默认 true）去替换
//! `enabled()`，否则会造成 GUI 默认不再显示行情条的回退。`quote_enabled` 只管
//! 「视口内的内容列」：false 时视口照常创建，只是只显示名称、不显示价格 /
//! 涨跌幅 / 暗盘三列。
//!
//! 【第九轮实机修复】此前 builder 未给 `with_inner_size`，eframe 默认按
//! `800×600` 建视口；`bar_ui` 又把这个尺寸写回协调线程，最终任务栏上出现
//! 一条 **800 物理像素宽的透明空窗**（实测 rect 989..1789），并与同时运行的
//! Python 版行情条重叠。现在显式给出逻辑尺寸、修正 DPR/坐标换算与高度策略。
//!
//! 口径订正：本文件原本是 4 个 env（`STOCK_APP_TASKBAR` / `BAR_PER_PAGE` /
//! `BAR_CAROUSEL_SECS` / `BAR_DARK`）+ 3 个 getter（`per_page` / `carousel_secs` /
//! `show_dark`）；「7」指 config.json 的 7 个 `taskbar_*` 字段，不是 env 数。
//! 7 项全部有真实渲染效果：`per_page` / `carousel_secs` 影响分页与轮播；
//! `quote_enabled` 与 4 个 `show_*`（含 `show_seal`）经 `visible_columns()` 决定
//! `column_widths()`（列数联动）与 `paint_rows()` 实际输出的列，勾选无效即属虚报。

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, Sense, Vec2, ViewportId};

use crate::config::AppConfig;
use crate::model::{self, Breadth};
use crate::render::{h_gradient, hex};
use crate::settings_logic;

// ── 配置（进程级下发 + 环境变量覆盖） ────────────────────────

pub const VIEWPORT_TITLE: &str = "stock-app-taskbar";

/// 任务栏行情条的 7 个可下发配置位。默认值与 `AppConfig::default()` 逐项对齐，
/// 保证「未调用 configure」时与既有 env-only 行为零回退。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarConfig {
    pub per_page: usize,
    pub carousel_secs: u64,
    pub quote_enabled: bool,
    pub show_price: bool,
    pub show_change: bool,
    pub show_dark: bool,
    /// 封单列；默认 true（用户明确要求任务栏显示封单）。
    pub show_seal: bool,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            per_page: 3,
            carousel_secs: 5,
            // 第九轮实机修订：开箱即显示价格 / 涨跌幅（原 false 只剩名称，
            // 用户实机反馈「行情条坏了」）。与 Python 真源默认值的一项有意差异。
            quote_enabled: true,
            show_price: true,
            show_change: true,
            // 第十二轮：与 AppConfig::default() 同步，默认显示暗盘列。
            show_dark: true,
            // 封单列默认开启（用户明确要求显示），与 AppConfig::default() 一致。
            show_seal: true,
        }
    }
}

impl BarConfig {
    /// 从 AppConfig 映射 7 个 `taskbar_*` 字段（唯一映射点，避免散落）。
    pub fn from_app_config(cfg: &AppConfig) -> Self {
        Self {
            per_page: cfg.taskbar_per_page as usize,
            carousel_secs: cfg.taskbar_carousel_interval,
            quote_enabled: cfg.taskbar_quote_enabled,
            show_price: cfg.taskbar_show_price,
            show_change: cfg.taskbar_show_change,
            show_dark: cfg.taskbar_show_dark_flow,
            show_seal: cfg.taskbar_show_seal,
        }
    }
}

/// 用 `OnceLock<Mutex<BarConfig>>` 而非裸 `OnceLock<BarConfig>`：OnceLock 只能
/// set 一次，而设置窗口点「确定」时需要在运行时**热更新**这 6 项。
static BAR_CONFIG: OnceLock<Mutex<BarConfig>> = OnceLock::new();

/// 下发 7 个 `taskbar_*` 配置位。`StockApp::new()` 与设置窗口「确定」时调用。
pub fn configure(cfg: &AppConfig) {
    let next = BarConfig::from_app_config(cfg);
    let lock = BAR_CONFIG.get_or_init(|| Mutex::new(BarConfig::default()));
    if let Ok(mut guard) = lock.lock() {
        *guard = next;
    }
}

fn bar_config() -> BarConfig {
    BAR_CONFIG
        .get_or_init(|| Mutex::new(BarConfig::default()))
        .lock()
        .map(|g| *g)
        .unwrap_or_default()
}

/// 是否启用（`STOCK_APP_TASKBAR=0` 关闭）。
/// 【零回退】此函数只管视口创建，与 `taskbar_quote_enabled` 完全无关。
pub fn enabled() -> bool {
    !std::env::var("STOCK_APP_TASKBAR")
        .map(|v| v == "0")
        .unwrap_or(false)
}

/// env 显式设置时 env 优先（既有 CLI 行为零回退），否则读 configure 的值。
fn per_page() -> usize {
    let env = std::env::var("STOCK_APP_BAR_PER_PAGE").ok();
    settings_logic::resolve_env_usize(env.as_deref(), bar_config().per_page, 3)
}

/// env 显式设置时 env 优先，否则读 configure 的值。
fn carousel_secs() -> u64 {
    let env = std::env::var("STOCK_APP_BAR_CAROUSEL_SECS").ok();
    settings_logic::resolve_env_u64(env.as_deref(), bar_config().carousel_secs, 5)
}

/// `STOCK_APP_BAR_DARK=1/0` 显式设置时优先，否则读 configure 的值。
fn show_dark() -> bool {
    let env = std::env::var("STOCK_APP_BAR_DARK").ok();
    settings_logic::resolve_env_bool(env.as_deref(), bar_config().show_dark, false)
}

// ── egui 二级视口 ───────────────────────────────────────────

pub fn viewport_id() -> ViewportId {
    ViewportId::from_hash_of(VIEWPORT_TITLE)
}

/// 行情条初始逻辑尺寸。**必须显式下发**：eframe 缺省按 800×600 建二级视口，
/// `bar_ui` 又把 `ui.max_rect()` 写回协调线程，于是任务栏上出现 800px 宽的
/// 透明空窗（第九轮实机实测）。最终高度由协调线程按 `tb_h - 4` 校正。
fn default_logical_size() -> (f32, f32) {
    (320.0, 40.0)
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

/// 物理像素 → 逻辑坐标（winit 的 `with_position` 期望逻辑坐标）。抽成纯函数，
/// 让坐标换算可离线断言；dpr 为 0 时兜底，避免产生 inf。
fn physical_to_logical(v: i32, dpr: f32) -> f32 {
    v as f32 / dpr.max(1e-3)
}

/// 初次创建时的位置。`compute_bar_rect()` 返回**物理像素**，而
/// `with_position()` 期望**逻辑坐标**；旧实现把物理值直接当逻辑值用，
/// 在非 100% 缩放下会被 winit 再乘一次 DPR，窗口偏到屏幕右侧/下方。
pub fn initial_position() -> Option<Pos2> {
    let (w, h) = default_logical_size();
    let dpr = system_dpr();
    let (w_phys, h_phys) = ((w * dpr).round() as i32, (h * dpr).round() as i32);
    compute_bar_rect(w_phys, h_phys)
        .map(|(x, y, _, _)| Pos2::new(physical_to_logical(x, dpr), physical_to_logical(y, dpr)))
}

pub(crate) fn builder() -> egui::ViewportBuilder {
    let (w, h) = default_logical_size();
    let mut b = egui::ViewportBuilder::default()
        .with_title(VIEWPORT_TITLE)
        .with_inner_size([w, h])
        .with_decorations(false)
        // 透明窗口 + alpha≈1 底色填充（同 Python：让整块区域都能接住点击）
        .with_transparent(true)
        .with_always_on_top()
        // 【第十轮】去掉 WS_THICKFRAME resize 边框（用户反馈「任务栏有边框」）。
        // 协调线程用 Win32 SetWindowPos 直接改 HWND 尺寸，不经 winit，
        // 因此无需 resizable=true 也能持续校正几何。
        .with_resizable(false)
        .with_taskbar(false) // 不出现在任务栏/Alt-Tab（WS_EX_TOOLWINDOW）
        // 【第二十七轮修复】恢复 WS_EX_NOACTIVATE（with_active(false)）：行情条
        // 点击不再激活窗口。第二十五轮去掉它是因为当时 egui context_menu 需要
        // 激活才能收右键；如今左键翻页有 WH_GETMESSAGE 钩子（BAR_CLICK 位）兜底、
        // 右键菜单走托盘线程原生菜单，都不需要激活。激活透明 glow 窗口反而会
        // 触发整面重绘（点击行情条时「闪白一下」），还会抢走用户前台焦点。
        // 轮播 / 刷新 / 协调线程几何调整全部带 SWP_NOACTIVATE，行为不变。
        .with_active(false);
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
    /// 封单文本（trim 后）；非封板为空串，显示时回落 "--"。
    seal: String,
    dark: Option<String>,
    color: Color32,
    /// 封单颜色：涨封用现价色、跌封用绿、无封板用灰（对齐主窗口 app.rs）。
    seal_color: Color32,
    dark_color: Color32,
}

/// 行情条列。`quote_enabled=false` 时只保留 Name；
/// 为 true 时再按 4 个 show_* 开关（含 show_seal）决定附加列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarColumn {
    Name,
    Price,
    Change,
    Seal,
    Dark,
}

/// `has_seal`：当前快照是否有涨停/跌停股（对齐主窗口 `Snapshot.has_seal`）。
/// 封单列只在「配置开启 且 确有封板」时出现——无涨跌停时整列收起（含宽度计算）。
fn visible_columns(cfg: &BarConfig, has_seal: bool) -> Vec<BarColumn> {
    let mut cols = vec![BarColumn::Name];
    if cfg.quote_enabled {
        if cfg.show_price {
            cols.push(BarColumn::Price);
        }
        if cfg.show_change {
            cols.push(BarColumn::Change);
        }
        if cfg.show_seal && has_seal {
            cols.push(BarColumn::Seal);
        }
        if cfg.show_dark {
            cols.push(BarColumn::Dark);
        }
    }
    cols
}

/// 按列集合取一行文本；暗盘 / 封单无数据时该列显示 "--"（宽量测与绘制共用）。
fn column_texts(row: &BarRow, cols: &[BarColumn]) -> Vec<String> {
    cols.iter()
        .map(|c| match c {
            BarColumn::Name => row.name.clone(),
            BarColumn::Price => row.price.clone(),
            BarColumn::Change => row.change.clone(),
            // 非封板时 seal_text 为空串，与暗盘列一致回落到 "--"。
            BarColumn::Seal => {
                if row.seal.is_empty() {
                    "--".to_string()
                } else {
                    row.seal.clone()
                }
            }
            BarColumn::Dark => row.dark.clone().unwrap_or_else(|| "--".to_string()),
        })
        .collect()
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
            // 封单文本 trim 后保留原样；空串由 column_texts()/paint_rows() 回落 "--"。
            seal: r.seal_text.trim().to_string(),
            // 是否显示暗盘列由 visible_columns() 统一决定；这里只保留原始文本。
            dark: (r.dark_text.trim() != "--").then(|| r.dark_text.trim().to_string()),
            color: hex(r.color_hex),
            // 与主窗口 app.rs:1251-1260 同口径：涨封现价色 / 跌封绿 / 无封板灰。
            seal_color: match r.seal_kind {
                Some(stock_core::SealKind::Up) => hex(r.color_hex),
                Some(stock_core::SealKind::Down) => hex("#27ae60"),
                None => hex("#888888"),
            },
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

/// 配置 / 行情条数变化后 `pages` 可能变小，越界的 `state.page` 会让
/// `skip(page * per_page)` 落到末尾之外、显示空页（"行情加载中…"）。
/// 纯函数：返回收敛后的页码与是否需要重置轮播计时，便于离线断言。
fn converge_page(page: usize, pages: usize) -> (usize, bool) {
    if page >= pages {
        (0, true)
    } else {
        (page, false)
    }
}

/// 行情条渲染，由 app.rs 的主 ui 通过 show_viewport_immediate 驱动。
pub fn bar_ui(
    state: &mut BarState,
    ui: &mut egui::Ui,
    all: &[model::Row],
    breadth: Breadth,
    has_seal: bool,
) {
    let rect = ui.max_rect();
    let painter = ui.painter().clone();

    // 把本视口逻辑尺寸告诉协调线程（几何完全由它管）
    push_size_to_coordinator(rect.width(), rect.height());

    // 几乎不可见的底色：保证整块窗口区域可接收鼠标（同 Python alpha=1 填充）
    painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 1));

    // 顶部 2px 全市场红绿盘比例条
    paint_market_strip(&painter, rect, breadth);

    // 6 个配置位：env 显式设置优先（show_dark 的 env 覆盖在此合成）。
    let mut cfg = bar_config();
    cfg.show_dark = show_dark();
    let cols = visible_columns(&cfg, has_seal);

    let per_page = per_page();
    let pages = all.len().div_ceil(per_page).max(1);

    // 配置 / 数据变化使 pages 变小时，当前页可能越界：收敛回 0 并从现在
    // 重新计时，避免空页（"行情加载中…"）一直显示到下一次轮播。
    let (page, reset_page) = converge_page(state.page, pages);
    if reset_page {
        state.page = page;
        state.last_flip = Some(Instant::now());
        state.prev = None;
    }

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
        // 触发翻页动画首帧：任务栏窗口静止时 egui 默认不重绘，
        // 不主动请求会让 220ms 动画卡在第一帧（半透明 / 半位移文字）。
        ui.ctx().request_repaint();
    }

    let page_rows: Vec<BarRow> = all
        .iter()
        .skip(state.page * per_page)
        .take(per_page)
        .map(BarRow::from)
        .collect();

    // 【交互注册】左键翻页用 WM_LBUTTONUP 钩子原子位 + egui clicked() 双保险。
    // 右键菜单走原生 Win32 菜单（钩子截获 WM_RBUTTONUP → 托盘线程弹菜单），
    // 不在 egui 里注册 context_menu：嵌任务栏的无激活窗口收不到 egui 右键，
    // 且 egui 菜单与原生菜单并存会抢焦点、点击桌面时白闪。
    let resp = ui.interact(rect, ui.scope_id(), Sense::click());
    let bit_click = take_bar_click();
    if should_flip_page(bit_click, resp.clicked()) {
        state.next_page(pages);
    }
    let wheel = ui.input(|i| i.smooth_scroll_delta.y);
    if wheel < -1.0 {
        state.next_page(pages);
    } else if wheel > 1.0 {
        state.prev_page(pages);
    }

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
    let col_w = column_widths(&painter, &all_rows, &cols);
    // 【第十轮】把期望宽度回写给协调线程：按全部自选股的最宽文本计算，
    // 不再把当前 rect 宽度原样锁死，消除右侧大片空白。
    // 开头那次 push 保留为「行情尚未加载」时的初始值，这里随即覆盖。
    push_size_to_coordinator(content_width(&col_w), rect.height());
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
                &cols,
                &page_rows,
                h * (1.0 - eased),
                eased,
            );
            paint_rows(
                &painter,
                &rect,
                &col_w,
                &col_right,
                &cols,
                &prev.rows,
                -h * eased,
                1.0 - eased,
            );
            state.prev = Some(prev);
            // 动画未结束：持续请求下一帧，直到 220ms 走完，
            // 避免文字停在半透明 / 半位移的中间态造成卡顿错觉。
            ui.ctx().request_repaint();
        }
        _ => paint_rows(
            &painter, &rect, &col_w, &col_right, &cols, &page_rows, 0.0, 1.0,
        ),
    }
}

const ANIM_MS: Duration = Duration::from_millis(220);
const ANIM_SECS: f32 = 0.220;

fn send_to_main(cmd: egui::ViewportCommand) {
    if matches!(cmd, egui::ViewportCommand::Close) {
        crate::trace_log("send_to_main: Close -> ROOT");
    }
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

/// 列宽向量长度恒等于 `cols.len()`：`quote_enabled=false` 时为 1，5 列全开时为 5。
/// `column_texts()` 与 `col_right_edges()` 同长度，`paint_rows()` 的索引因此不越界。
fn column_widths(painter: &egui::Painter, rows: &[BarRow], cols: &[BarColumn]) -> Vec<f32> {
    let font = row_font();
    let mut w = vec![0.0f32; cols.len()];
    for r in rows {
        for (i, t) in column_texts(r, cols).iter().enumerate() {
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

/// 行情条内容实际需要的逻辑宽度：各列最宽文本 + 列间隙 + 左右边距 + 余量。
/// 【第十轮】旧实现每帧把 `rect.width()` 原样回写给协调线程，初始 320 逻辑宽
/// 被永久锁死，右侧空出近一半（用户反馈「任务栏很宽，有一半空白」）。
/// 下限 120 与协调线程 `w_l.max(120.0)` 一致，无数据时也不会塌成一条线。
fn content_width(col_w: &[f32]) -> f32 {
    let text: f32 = col_w.iter().sum();
    let gaps = COL_GAP * col_w.len().saturating_sub(1) as f32;
    (EDGE_PAD * 2.0 + text + gaps + 8.0).ceil().max(120.0)
}

/// 绘制一页行（垂直偏移 `y_offset`、整体透明度 `opacity`，用于翻页过渡）。
/// 只绘制 `cols` 里的列：名称左对齐，其余右对齐。
// 本轮新增 `cols` 参数使参数达到 8 个；保持既有绘制参数形状，不为 lint 大改渲染结构。
#[allow(clippy::too_many_arguments)]
fn paint_rows(
    painter: &egui::Painter,
    rect: &Rect,
    col_w: &[f32],
    col_right: &[f32],
    cols: &[BarColumn],
    rows: &[BarRow],
    y_offset: f32,
    opacity: f32,
) {
    // 【自查 3】col_w / col_right 长度恒等于 cols.len()：1 列时 ci 恒为 0，
    // 5 列时 ci 取 0..=4，均不越界；名称列左对齐起点 col_right[0]-col_w[0]
    // 在两种极端下都等于 rect.left()+EDGE_PAD，列宽按 cols 逐项求和，右侧
    // 剩余留白符合「只显示名称 / 显示全部列」语义。h_gradient 只用于顶部 2px
    // 涨跌条（paint_market_strip），与 cols 完全无关。
    debug_assert_eq!(col_w.len(), cols.len());
    debug_assert_eq!(col_right.len(), cols.len());
    if rows.is_empty() {
        return;
    }
    let font = row_font();
    let h = rect.height() - STRIP_H;
    let row_h = h / rows.len() as f32;

    for (i, r) in rows.iter().enumerate() {
        let cy = STRIP_H + i as f32 * row_h + row_h / 2.0 + y_offset;
        for (ci, col) in cols.iter().enumerate() {
            let (text, color): (&str, Color32) = match col {
                BarColumn::Name => (r.name.as_str(), r.color),
                BarColumn::Price => (r.price.as_str(), r.color),
                BarColumn::Change => (r.change.as_str(), r.color),
                BarColumn::Seal => (
                    if r.seal.is_empty() {
                        "--"
                    } else {
                        r.seal.as_str()
                    },
                    r.seal_color,
                ),
                BarColumn::Dark => (r.dark.as_deref().unwrap_or("--"), r.dark_color),
            };
            let (x, align) = if ci == 0 {
                (col_right[0] - col_w[0], Align2::LEFT_CENTER)
            } else {
                (col_right[ci], Align2::RIGHT_CENTER)
            };
            painter.text(
                Pos2::new(x, cy),
                align,
                text,
                font.clone(),
                fade(color, opacity),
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
/// 主窗口「显示主界面」请求（行情条右键菜单）
static SHOW_MAIN: AtomicBool = AtomicBool::new(false);
/// 【第二十五轮】左键单击翻页请求：主线程 WH_GETMESSAGE 钩子捕获行情条窗口的
/// WM_LBUTTONUP 后置位，egui 帧首消费，保证单击必翻页（不依赖 NOACTIVATE 窗口
/// 能否可靠把 clicked() 送进 egui）。
static BAR_CLICK: AtomicBool = AtomicBool::new(false);
/// 原生菜单打开期间冻结行情条 z 序 / 几何调整：否则定时 SetWindowPos 会把菜单挤掉。
static MENU_OPEN: AtomicBool = AtomicBool::new(false);
/// 主线程消息钩子 HHOOK（0 = 未安装）
static BAR_HOOK: AtomicIsize = AtomicIsize::new(0);
/// egui Context（供回调读 DPR / 请求重绘 / 转发命令）
static EGUI_CTX: OnceLock<Mutex<Option<egui::Context>>> = OnceLock::new();

/// 主窗口每帧轮询一次：行情条是否点了「设置」
pub fn take_settings_request() -> bool {
    SETTINGS.swap(false, Ordering::Relaxed)
}

/// 主窗口每帧轮询一次：行情条是否点了「显示主界面」
pub fn take_show_main_request() -> bool {
    SHOW_MAIN.swap(false, Ordering::Relaxed)
}

/// 取走一次「左键单击翻页」请求。一次性 swap，避免同一次点击在相邻帧重复翻页。
pub fn take_bar_click() -> bool {
    BAR_CLICK.swap(false, Ordering::Relaxed)
}

/// egui clicked() 与 WM_LBUTTONUP 原子位同指一次点击：OR 合并天然去重，
/// 抽成纯函数便于离线锁定「一次点击至多翻一页」。
fn should_flip_page(bit_click: bool, egui_clicked: bool) -> bool {
    bit_click || egui_clicked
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

/// 启动恢复隐藏态：由独立线程按 OS 可见性重试，不依赖 egui 帧率（窗口隐藏后
/// eframe 会把 ROOT 降到 100ms 节流循环，只靠 ui() 补发命令不可靠）。
static STARTUP_HIDE: AtomicBool = AtomicBool::new(false);

pub fn cancel_startup_hide() {
    STARTUP_HIDE.store(false, Ordering::Relaxed);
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

/// 启动协调线程（在 app 创建时调用一次）
pub fn spawn_coordinator(ctx: egui::Context, start_hidden: bool) {
    // 行情条 HWND 由主线程 winit 创建，其鼠标消息只在主线程消息泵里投递。
    // 钩子绑定主线程；跨线程 SetWindowLongPtr(GWLP_WNDPROC) 会被系统拒绝。
    let main_thread_id = unsafe { GetCurrentThreadId() };
    if start_hidden {
        STARTUP_HIDE.store(true, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("startup-hide".into())
            .spawn(keep_hidden_until_confirmed)
            .ok();
    }
    std::thread::Builder::new()
        .name("taskbar-coordinator".into())
        .spawn(move || {
            if let Ok(mut g) = EGUI_CTX.get_or_init(|| Mutex::new(None)).lock() {
                *g = Some(ctx);
            }
            // 失败静默降级：egui 原生 clicked() 路径依旧可用，钩子只是可靠性兜底。
            let hook = unsafe {
                SetWindowsHookExW(WH_GETMESSAGE, bar_get_message_hook, 0, main_thread_id)
            };
            BAR_HOOK.store(hook, Ordering::Relaxed);
            run_message_loop();
        })
        .expect("spawn taskbar coordinator");
}

// Win32 FFI 声明层已抽到 `win32.rs`（零行为改动）；这里沿用其类型 / 常量 / extern。
use crate::win32::*;

// ── 【第二十五轮】主线程消息钩子：WM_LBUTTONUP 翻页兜底 ──────
// 协调线程只拥有托盘隐藏窗口；行情条 HWND 由主线程 winit 创建，鼠标消息只在
// 主线程消息泵投递。跨线程 SetWindowLongPtr(GWLP_WNDPROC) 会被系统拒绝，故用
// 线程专用 WH_GETMESSAGE 钩子只读截获，不替换 / 不打断 winit 的消息链。
const WH_GETMESSAGE: i32 = 3;

extern "system" {
    fn SetWindowsHookExW(
        id_hook: i32,
        lpfn: unsafe extern "system" fn(i32, usize, isize) -> isize,
        hmod: isize,
        dw_thread_id: u32,
    ) -> isize;
    fn CallNextHookEx(hhook: isize, code: i32, wparam: usize, lparam: isize) -> isize;
    fn GetCurrentThreadId() -> u32;
}

/// 只读截获行情条 HWND 的鼠标消息：WM_LBUTTONUP 置位翻页请求；WM_RBUTTONUP
/// PostMessage 给托盘线程弹原生菜单（唯一一份，不再有 egui context_menu 抢焦点）。
/// 其余消息原样 CallNextHookEx 透传，winit 输入状态机零改动。
unsafe extern "system" fn bar_get_message_hook(code: i32, wparam: usize, lparam: isize) -> isize {
    if code >= 0 {
        let msg = &*(lparam as *const Msg);
        if msg.hwnd != 0 && msg.hwnd == find_bar_window() {
            if msg.message == WM_LBUTTONUP {
                BAR_CLICK.store(true, Ordering::Relaxed);
            } else if msg.message == WM_RBUTTONUP {
                crate::trace_log("hook: bar RBUTTONUP -> BAR_MENU_REQUEST");
                let class = wide(TRAY_CLASS);
                let tray = FindWindowW(class.as_ptr(), class.as_ptr());
                if tray != 0 {
                    PostMessageW(tray, BAR_MENU_REQUEST, 0, 0);
                }
            }
        }
    }
    CallNextHookEx(BAR_HOOK.load(Ordering::Relaxed), code, wparam, lparam)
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
/// 导致 strip_main_window_frame 从未执行：ROOT 一直带着 WS_CAPTION/WS_BORDER/
/// WS_EX_WINDOWEDGE，系统按默认浅色主题画标题栏 + 1px 边框（用户看到的白边，
/// 激活时还会闪一下）。统一改用 EnumWindows 枚举 + 标题/PID 精确过滤。
struct TitleLookup {
    title: Vec<u16>,
    found: Hwnd,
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
        if pid == unsafe { GetCurrentProcessId() } {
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
    };
    unsafe { EnumWindows(enum_find_title, &mut s as *mut _ as isize) };
    s.found
}

/// 行情条 HWND（按标题 + PID 过滤，排除同名外部窗口）。
fn find_bar_window() -> Hwnd {
    find_window_by_title(VIEWPORT_TITLE)
}

/// 剥掉 OS 层残留的 1px 边框样式并关闭 DWM 非客户区渲染。
/// 幂等：样式已干净时不发任何 Win32 写调用，可安全地每轮（2s）调用；
/// 窗口被 explorer / eframe 重建后样式会回到带边框状态，届时自动重做。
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
                }
            }
        }
    }
    1
}

fn scan_main_windows(hide: bool) -> MainWindowScan {
    let mut s = MainWindowScan {
        hide,
        found: 0,
        visible: 0,
    };
    unsafe { EnumWindows(enum_main_window, &mut s as *mut _ as isize) };
    s
}

/// 逐个隐藏所有同标题 ROOT 窗口。
pub fn force_hide_main_window() -> bool {
    scan_main_windows(true).found > 0
}

/// 所有同标题窗口都不可见才算隐藏成功；HWND 未就绪返回 false 继续重试。
pub fn main_window_is_hidden() -> bool {
    let s = scan_main_windows(false);
    s.found > 0 && s.visible == 0
}

/// 主行情窗 ROOT：按标题找 HWND，用进程 ID 排除同名外部窗口（如 Python 版）。
/// 窗口创建完成才有 HWND；调用方在失败时下帧重试。
pub fn strip_main_window_frame() -> bool {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    let hwnd = find_window_by_title(ROOT_TITLE);
    if !LOGGED.swap(true, Ordering::Relaxed) {
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 };
        crate::trace_log(&format!("strip_main hwnd={hwnd} style=0x{style:X}"));
    }
    if hwnd == 0 {
        return false;
    }
    strip_window_frame(hwnd)
}

/// 设置视口要保留系统标题栏（可拖动 / ✕），不能清 `WS_CAPTION`；
/// 只把 DWM 边框染成窗口底色并关掉 Win11 圆角，消掉边缘那圈亮色描边。
/// 窗口关闭时自动复位，下次打开会重新处理。
pub fn tint_settings_border() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let hwnd = find_window_by_title(SETTINGS_TITLE);
    if hwnd == 0 {
        DONE.store(false, Ordering::Relaxed);
        return;
    }
    if DONE.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        let color = DWM_BORDER_DARK;
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &color, 4);
        let pref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref, 4);
        // 第十八轮：设置视口保留系统标题栏（要能拖动 / 关闭），默认却是浅色
        // chrome，与深色玻璃内容区割裂。DWM 沉浸式深色模式让标题栏跟随变深，
        // 不改 decorations、不碰第十一轮修好的无边框逻辑。不支持时返回非 0，无害。
        let dark = 1u32;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark, 4);
    }
    DONE.store(true, Ordering::Relaxed);
}

/// 玻璃方案 B（真模糊）：给设置视口申请 Win11 系统亚克力背景。
///
/// egui 无法采样窗口背后像素，真正的 backdrop-filter 只能由 DWM 承载。
/// 仅在支持该属性的系统（Win11）生效；不支持时 DwmSetWindowAttribute 返回非 0，
/// 无害降级为方案 A 的纯色玻璃观感，保留系统标题栏 / 拖动 / ✕ 与既有边框修复。
///
/// 设 `STOCK_APP_GLASS=0` 可整体关闭本效果，回到方案 A 原状。
/// 注意：CentralPanel 以 UI_BG 不透明填充，系统材质主要从标题栏 / 非客户区透出；
/// 让整个客户区都透出亚克力需要透明视口 + 自绘标题栏（docs/GLASS_UI.md §4，
/// 会动到已修好的边框逻辑，风险较高，作为待确认项暂不启用）。
pub fn apply_settings_backdrop() {
    if std::env::var("STOCK_APP_GLASS")
        .map(|v| v == "0")
        .unwrap_or(false)
    {
        return;
    }
    static DONE: AtomicBool = AtomicBool::new(false);
    let hwnd = find_window_by_title(SETTINGS_TITLE);
    if hwnd == 0 {
        DONE.store(false, Ordering::Relaxed);
        return;
    }
    if DONE.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        let host = 1u32;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &host, 4);
        let acrylic = DWMSBT_TRANSIENTWINDOW;
        DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &acrylic, 4);
    }
    DONE.store(true, Ordering::Relaxed);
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

// ── 托盘图标 / 全局热键（第二十四轮） ────────────────────────
// 控制面：Ctrl+Shift+S 全局唤起主界面；托盘图标左键显示主界面、右键菜单
// （显示主界面 / 设置 / 退出）。全部复用现有 SHOW_MAIN / SETTINGS 信号与
// send_to_main(Close) 退出路径，与行情条右键菜单完全同构。
/// 菜单项命令 ID（两个菜单共用同一组 ID，但 bar_mode 下不追加 SHOW 项）。
const TRAY_MENU_SHOW: usize = 1;
const TRAY_MENU_SETTINGS: usize = 2;
const TRAY_MENU_EXIT: usize = 3;
/// 自绘暗色菜单：深底 / 浅字，选中项略亮；分隔条用不可选自绘占位项。
const MENU_BG: u32 = 0x001E_1E1E;
const MENU_BG_HOVER: u32 = 0x0034_2D2A; // #2A2D34 (COLORREF 0x00BBGGRR)
const MENU_TEXT: u32 = 0x00ED_EAE8; // #E8EAED
const MENU_LINE: u32 = 0x0044_4444;

/// 行情条右键菜单请求：主线程 WH_GETMESSAGE 钩子只读截获 WM_RBUTTONUP 后，
/// PostMessage 到托盘线程，由 tray_wndproc 统一弹原生菜单（唯一一份，不与 egui 抢焦点）。
const BAR_MENU_REQUEST: u32 = WM_APP + 2;

/// 在 `hwnd` 所在线程上弹原生右键菜单，唯一入口（托盘图标 / 行情条共用）。
/// `bar_mode=true`（行情条）只显示「设置 / 退出」两项；false（托盘图标）显示
/// 「显示主界面 / 设置 / 退出」三项。
///
/// **根因修复**：此前 egui context_menu 与原生菜单并存，两个菜单抢焦点导致
/// 一闪而过；且菜单点击后未发 WM_NULL，菜单仍持有鼠标捕获，下一次点击“穿透”
/// 到下面的窗口，表现为点「设置」却误触「退出」。现在：
/// 1) 菜单唯一（egui 那份已删除）；
/// 2) TrackPopupMenu(TPM_RETURNCMD) 之后 PostMessage(WM_NULL) 让菜单正确消散；
/// 3) 命令 ID 用守卫臂精确匹配，SHOW 项在 bar_mode 下不会出现也不会被误派发。
/// 方案B M1：拉起自身 `--settings-ui` 子进程（独立 Slint 事件循环，与主进程
/// eframe 的 winit loop 互斥，必须分进程）。失败只写 trace_log，不影响主窗。
fn spawn_settings_ui() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            crate::trace_log(&format!("settings spawn failed (current_exe): {e}"));
            return;
        }
    };
    match std::process::Command::new(exe).arg("--settings-ui").spawn() {
        Ok(child) => {
            crate::trace_log(&format!("settings child spawned pid={}", child.id()));
            // 不 join：子进程生命周期独立，主进程继续跑 egui 事件循环。
        }
        Err(e) => crate::trace_log(&format!("settings spawn failed: {e}")),
    }
}

unsafe fn popup_context_menu(hwnd: Hwnd, bar_mode: bool) {
    crate::trace_log(&format!("popup enter bar_mode={bar_mode}"));
    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    // 自绘项：lpNewItem 传宽字符串指针，WM_DRAWITEM 从 item_data 取文本绘制。
    // 宽字符串必须绑定到局部变量，TrackPopupMenu 模态期间不能悬垂。
    let label_show = wide("显示主界面");
    let label_settings = wide("设置");
    let label_exit = wide("退出");
    // 行情条菜单按用户要求不显示「显示主界面」；托盘菜单保留。
    if !bar_mode {
        AppendMenuW(menu, MF_OWNERDRAW, TRAY_MENU_SHOW, label_show.as_ptr());
    }
    AppendMenuW(
        menu,
        MF_OWNERDRAW,
        TRAY_MENU_SETTINGS,
        label_settings.as_ptr(),
    );
    // 不可选自绘占位项（item_data=0）画分隔线：即使误点第二行也不会触发退出。
    AppendMenuW(menu, MF_OWNERDRAW | MF_DISABLED, 0, std::ptr::null());
    AppendMenuW(menu, MF_OWNERDRAW, TRAY_MENU_EXIT, label_exit.as_ptr());
    let mut p = Point { x: 0, y: 0 };
    if GetCursorPos(&mut p) != 0 {
        // 菜单打开时冻结行情条重定位：250ms 定时器的 SetWindowPos 会让
        // 菜单失去前台并在约 1s 后「跑到后台 / 自动消失」（用户实机反馈）。
        MENU_OPEN.store(true, Ordering::Relaxed);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            p.x,
            p.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        // 关键：菜单消散。否则菜单继续捕获鼠标，点击“穿透”误触其它控件。
        PostMessageW(hwnd, WM_NULL, 0, 0);
        MENU_OPEN.store(false, Ordering::Relaxed);
        DestroyMenu(menu);
        crate::trace_log(&format!("popup cmd={cmd} bar_mode={bar_mode}"));
        match cmd as usize {
            TRAY_MENU_SHOW => {
                crate::trace_log("dispatch SHOW");
                SHOW_MAIN.store(true, Ordering::Relaxed);
                if let Some(c) = egui_ctx() {
                    c.request_repaint();
                }
            }
            TRAY_MENU_SETTINGS => {
                crate::trace_log("dispatch SETTINGS");
                // 方案B M1：设置窗改为独立 Slint 进程（--settings-ui）。
                // 绝不发送 Close / 退出；egui 主窗渲染零改动。
                spawn_settings_ui();
            }
            TRAY_MENU_EXIT => {
                crate::trace_log("dispatch EXIT");
                send_to_main(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    } else {
        DestroyMenu(menu);
    }
}

/// 自绘暗色菜单项：深底 + 浅字；选中项亮一档；item_data=0 画分隔线。
unsafe fn draw_dark_menu_item(d: &DrawItemStruct) {
    let hover = (d.item_state & ODS_SELECTED) != 0;
    let brush = CreateSolidBrush(if hover { MENU_BG_HOVER } else { MENU_BG });
    FillRect(d.hdc, &d.rc_item, brush);
    DeleteObject(brush);
    if d.item_data == 0 {
        let mid = (d.rc_item.top + d.rc_item.bottom) / 2;
        let line = RectL {
            left: d.rc_item.left + 12,
            top: mid,
            right: d.rc_item.right - 12,
            bottom: mid + 1,
        };
        let brush = CreateSolidBrush(MENU_LINE);
        FillRect(d.hdc, &line, brush);
        DeleteObject(brush);
        return;
    }
    let text = d.item_data as *const u16;
    let mut len = 0usize;
    while *text.add(len) != 0 {
        len += 1;
    }
    SetBkMode(d.hdc, TRANSPARENT_BK);
    SetTextColor(d.hdc, MENU_TEXT);
    let mut r = RectL {
        left: d.rc_item.left + 14,
        top: d.rc_item.top,
        right: d.rc_item.right - 10,
        bottom: d.rc_item.bottom,
    };
    DrawTextW(d.hdc, text, len as i32, &mut r, DT_SINGLELINE | DT_VCENTER);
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
            if let Some(ctx) = egui_ctx() {
                ctx.request_repaint();
            }
            0
        }
        TRAY_CALLBACK => {
            match lparam as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    SHOW_MAIN.store(true, Ordering::Relaxed);
                    if let Some(ctx) = egui_ctx() {
                        ctx.request_repaint();
                    }
                }
                WM_RBUTTONUP => {
                    // 托盘图标：三项菜单（显示主界面 / 设置 / 退出）。
                    crate::trace_log("tray RBUTTONUP");
                    popup_context_menu(hwnd, false);
                }
                _ => {}
            }
            0
        }
        // 自绘菜单的尺寸 / 绘制：系统默认菜单是白底，与暗色 UI 不符。
        WM_MEASUREITEM => {
            let m = &mut *(lparam as *mut MeasureItemStruct);
            crate::trace_log(&format!(
                "MEASURE ctl_type={} item_id={}",
                m.ctl_type, m.item_id
            ));
            if m.ctl_type == ODT_MENU {
                m.item_width = 168;
                m.item_height = 26;
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DRAWITEM => {
            let d = &*(lparam as *const DrawItemStruct);
            crate::trace_log(&format!(
                "DRAW ctl_type={} item_id={} data={} rect={},{},{},{}",
                d.ctl_type,
                d.item_id,
                d.item_data,
                d.rc_item.left,
                d.rc_item.top,
                d.rc_item.right,
                d.rc_item.bottom
            ));
            if d.ctl_type == ODT_MENU {
                draw_dark_menu_item(d);
                1
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        // 行情条右键：主线程钩子 PostMessage 委托到这里（设置 / 分隔线 / 退出）。
        BAR_MENU_REQUEST => {
            crate::trace_log("BAR_MENU_REQUEST received");
            popup_context_menu(hwnd, true);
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
        // 托盘图标 + 全局热键（失败静默降级，不影响原有行情条）。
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
/// 依据：每 2s 的 `reposition_and_pin` 一直就是这样重申的，实机从未闪屏；而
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

/// 重新定位（几何变化才需要真正动窗口），随后静默重抢
fn reposition_and_pin() {
    if MENU_OPEN.load(Ordering::Relaxed) {
        return; // 菜单打开期间不动窗口，避免菜单被 z 序变化挤掉
    }
    unsafe {
        let hwnd = find_bar_window();
        if hwnd == 0 {
            return;
        }
        // 【第十一轮】先剥掉 winit 残留的 WS_BORDER / WS_EX_WINDOWEDGE（幂等）。
        strip_window_frame(hwnd);
        // 关闭 Win11 自动圆角（消除行情条圆角边框，同 Python `_disable_dwm_round_corners`）
        let pref = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref,
            std::mem::size_of::<u32>() as u32,
        );

        let dpr = egui_ctx().map(|c| c.pixels_per_point()).unwrap_or(1.0);
        let (w_l, _h_l) = logical_size();
        let w_l = w_l.max(120.0);
        // 高度贴任务栏（同 Python `bar_h_phys = tb_h - 4`）。旧实现取
        // min(h_l*dpr, tb_h-4)：在 builder 显式给出较小的初始高度后会把
        // 行情条压成一条细线，故改为直接采用任务栏可用高度。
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
    fn converge_page_clamps_out_of_range_page() {
        // 页数未变：保持当前页，不重置轮播
        assert_eq!(converge_page(0, 3), (0, false));
        assert_eq!(converge_page(2, 3), (2, false));
        // pages 变小（per_page 增大 / 自选股减少）：越界页收敛回 0
        assert_eq!(converge_page(3, 3), (0, true));
        assert_eq!(converge_page(3, 2), (0, true));
        assert_eq!(converge_page(9, 1), (0, true));
        // 防御：pages=0 也收敛
        assert_eq!(converge_page(5, 0), (0, true));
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
    fn pack_unpack_size() {
        push_size_to_coordinator(320.0, 40.0);
        let (w, h) = logical_size();
        assert_eq!(w, 320.0);
        assert_eq!(h, 40.0);
    }

    #[test]
    fn content_width_tracks_text_and_has_floor() {
        // 8(边距) + 140(三列文本) + 20(两个间隙) + 8(余量) = 176
        assert_eq!(content_width(&[60.0, 40.0, 40.0]), 176.0);
        assert!(content_width(&[60.0, 40.0, 40.0]) < content_width(&[90.0, 40.0, 40.0]));
        // 无数据时也不塌成一条线，且与协调线程下限一致
        assert_eq!(content_width(&[]), 120.0);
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
            code: "sz000559".into(),
            name_text: " 万向钱潮".into(),
            price_text: "13.12".into(),
            change_text: "-0.46% ".into(),
            color_hex: "#27ae60",
            seal_text: " 385k ".into(),
            seal_kind: None,
            seal_volume: 0.0,
            now: 13.12,
            cum_vol: 0.0,
            dark_text: " -6014万 ".into(),
            dark_color: "#27ae60",
        };
        let b = BarRow::from(&r);
        assert_eq!(b.name, "万向钱潮");
        assert_eq!(b.change, "-0.46%");
        assert_eq!(b.price, "13.12");
        assert_eq!(b.seal, "385k");
        assert_eq!(b.seal_color, hex("#888888"));
        assert_eq!(b.dark.as_deref(), Some("-6014万"));
    }

    #[test]
    fn bar_row_seal_color_follows_seal_kind() {
        let mut r = model::Row {
            code: "sh600519".into(),
            name_text: "测试".into(),
            price_text: "10.00".into(),
            change_text: "+10.00%".into(),
            color_hex: "#f43146",
            seal_text: "385k".into(),
            seal_kind: Some(stock_core::SealKind::Up),
            seal_volume: 0.0,
            now: 10.0,
            cum_vol: 0.0,
            dark_text: " -- ".into(),
            dark_color: "#888888",
        };
        assert_eq!(BarRow::from(&r).seal_color, hex("#f43146"));
        r.seal_kind = Some(stock_core::SealKind::Down);
        assert_eq!(BarRow::from(&r).seal_color, hex("#27ae60"));
    }

    // ── 本轮新增：BarConfig 7 项接线 / env 优先 / 列开关 ──

    #[test]
    fn bar_config_defaults_match_app_config_defaults() {
        // 未调用 configure() 时，默认 BarConfig 必须与 AppConfig 默认值逐项一致，
        // 保证既有 env-only 行为零回退。
        let b = BarConfig::default();
        let c = AppConfig::default();
        assert_eq!(b.per_page, c.taskbar_per_page as usize);
        assert_eq!(b.carousel_secs, c.taskbar_carousel_interval);
        assert_eq!(b.quote_enabled, c.taskbar_quote_enabled);
        assert_eq!(b.show_price, c.taskbar_show_price);
        assert_eq!(b.show_change, c.taskbar_show_change);
        assert_eq!(b.show_dark, c.taskbar_show_dark_flow);
        assert_eq!(b.show_seal, c.taskbar_show_seal);
    }

    #[test]
    fn bar_config_from_app_config_maps_seven_fields() {
        let c = AppConfig {
            taskbar_quote_enabled: true,
            taskbar_per_page: 7,
            taskbar_carousel_interval: 13,
            taskbar_show_price: false,
            taskbar_show_change: true,
            taskbar_show_dark_flow: true,
            taskbar_show_seal: false,
            ..AppConfig::default()
        };
        let b = BarConfig::from_app_config(&c);
        assert_eq!(b.per_page, 7);
        assert_eq!(b.carousel_secs, 13);
        assert!(b.quote_enabled);
        assert!(!b.show_price);
        assert!(b.show_change);
        assert!(b.show_dark);
        assert!(!b.show_seal);
    }

    #[test]
    fn configure_updates_bar_config_repeatedly() {
        // 「确定」需要热更新：证明 OnceLock<Mutex<_>> 可被重复 configure 覆盖。
        let a = AppConfig {
            taskbar_per_page: 9,
            ..AppConfig::default()
        };
        configure(&a);
        assert_eq!(bar_config().per_page, 9);
        let b = AppConfig {
            taskbar_per_page: 2,
            ..AppConfig::default()
        };
        configure(&b);
        assert_eq!(bar_config().per_page, 2);
        // 复位为默认，避免影响同进程内其它测试。
        configure(&AppConfig::default());
        assert_eq!(bar_config().per_page, 3);
        assert_eq!(bar_config().carousel_secs, 5);
    }

    #[test]
    fn visible_columns_hides_numbers_when_quote_disabled() {
        // 3 个 show_* 全开也不会在总开关关闭时出现数字列
        let c = BarConfig {
            quote_enabled: false,
            show_price: true,
            show_change: true,
            show_dark: true,
            show_seal: true,
            ..BarConfig::default()
        };
        assert_eq!(visible_columns(&c, false), vec![BarColumn::Name]);
    }

    #[test]
    fn visible_columns_respects_four_toggles() {
        let c1 = BarConfig {
            quote_enabled: true,
            show_price: true,
            show_change: false,
            show_dark: true,
            show_seal: true,
            ..BarConfig::default()
        };
        assert_eq!(
            visible_columns(&c1, true),
            vec![
                BarColumn::Name,
                BarColumn::Price,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
        let c2 = BarConfig {
            quote_enabled: true,
            show_price: false,
            show_change: true,
            show_dark: false,
            show_seal: false,
            ..BarConfig::default()
        };
        assert_eq!(
            visible_columns(&c2, false),
            vec![BarColumn::Name, BarColumn::Change]
        );
    }

    #[test]
    fn column_texts_falls_back_for_missing_dark_and_seal() {
        let r = BarRow {
            name: "贵州茅台".to_string(),
            price: "1800.50".to_string(),
            change: "+1.20%".to_string(),
            seal: String::new(),
            dark: None,
            color: Color32::WHITE,
            seal_color: Color32::WHITE,
            dark_color: Color32::WHITE,
        };
        let cols = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        assert_eq!(
            column_texts(&r, &cols),
            vec![
                "贵州茅台".to_string(),
                "1800.50".to_string(),
                "+1.20%".to_string(),
                "--".to_string(), // 非封板：seal 空串回落 "--"
                "--".to_string(),
            ]
        );
        assert_eq!(
            column_texts(&r, &[BarColumn::Name]),
            vec!["贵州茅台".to_string()]
        );
    }

    #[test]
    fn price_and_change_toggles_are_independent_and_widths_follow_columns() {
        // C-07：show_price / show_change 各自独立控制列输出；
        // column_widths() 按 cols.len() 分配列宽，column_texts() 长度随之联动。
        // 第十二轮起默认 show_dark=true；本锁只验证 price / change 两项独立性，
        // 故显式关掉暗盘列，保持原有 3 列口径不变。
        let base = BarConfig {
            quote_enabled: true,
            show_dark: false,
            show_seal: false,
            ..BarConfig::default()
        };
        let r = BarRow {
            name: "贵州茅台".to_string(),
            price: "1800.50".to_string(),
            change: "+1.20%".to_string(),
            seal: String::new(),
            dark: None,
            color: Color32::WHITE,
            seal_color: Color32::WHITE,
            dark_color: Color32::WHITE,
        };
        let full = visible_columns(&base, true);
        assert_eq!(
            full,
            vec![BarColumn::Name, BarColumn::Price, BarColumn::Change]
        );
        assert_eq!(column_texts(&r, &full).len(), full.len());

        let no_price = BarConfig {
            show_price: false,
            ..base
        };
        let cols = visible_columns(&no_price, true);
        assert_eq!(cols, vec![BarColumn::Name, BarColumn::Change]);
        assert_eq!(
            column_texts(&r, &cols),
            vec!["贵州茅台".to_string(), "+1.20%".to_string()]
        );

        let no_change = BarConfig {
            show_change: false,
            ..base
        };
        assert_eq!(
            visible_columns(&no_change, true),
            vec![BarColumn::Name, BarColumn::Price]
        );

        let neither = BarConfig {
            show_price: false,
            show_change: false,
            ..base
        };
        let only_name = visible_columns(&neither, true);
        assert_eq!(only_name, vec![BarColumn::Name]);
        assert_eq!(column_texts(&r, &only_name).len(), 1);
    }

    #[test]
    fn all_seven_config_bits_have_render_effect() {
        // C-07/C-08：7 个 taskbar_* 全部落到可观测行为，且默认值锁定。
        let c = AppConfig {
            taskbar_per_page: 6,
            taskbar_carousel_interval: 9,
            taskbar_quote_enabled: true,
            taskbar_show_price: false,
            taskbar_show_change: true,
            taskbar_show_dark_flow: true,
            taskbar_show_seal: true,
            ..AppConfig::default()
        };
        let b = BarConfig::from_app_config(&c);
        // ① per_page / ② carousel：config 回落生效；env 显式值优先（零回退）
        assert_eq!(settings_logic::resolve_env_usize(None, b.per_page, 3), 6);
        assert_eq!(settings_logic::resolve_env_u64(None, b.carousel_secs, 5), 9);
        assert_eq!(
            settings_logic::resolve_env_usize(Some("2"), b.per_page, 3),
            2
        );
        assert_eq!(
            settings_logic::resolve_env_u64(Some("7"), b.carousel_secs, 5),
            7
        );
        // ③ quote_enabled + ④⑤⑥⑦ 四个 show_*：列集合真实变化
        assert_eq!(
            visible_columns(&b, true),
            vec![
                BarColumn::Name,
                BarColumn::Change,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
        assert!(settings_logic::resolve_env_bool(None, b.show_dark, false));
        assert!(!settings_logic::resolve_env_bool(
            Some("0"),
            b.show_dark,
            false
        ));
        let off = BarConfig {
            quote_enabled: false,
            ..b
        };
        assert_eq!(visible_columns(&off, true), vec![BarColumn::Name]);
        // 7 项默认值锁定 3 / 5 / true / true / true / true / true
        // （第九轮：quote_enabled 默认开启；第十三轮：封单列默认开启）
        let d = BarConfig::default();
        assert_eq!(
            (
                d.per_page,
                d.carousel_secs,
                d.quote_enabled,
                d.show_price,
                d.show_change,
                d.show_dark,
                d.show_seal
            ),
            (3, 5, true, true, true, true, true)
        );
    }

    #[test]
    fn column_layout_is_safe_for_one_and_five_columns() {
        // cols 从 5 列变 1 列（quote_enabled=false）时，
        // column_widths() / col_right_edges() / paint_rows() 的索引与列宽求和
        // 全部按 cols.len() 联动，既无越界也无留白错位。
        let r = BarRow {
            name: "贵州茅台".to_string(),
            price: "1800.50".to_string(),
            change: "+1.20%".to_string(),
            seal: "385k".to_string(),
            dark: Some("-6014万".to_string()),
            color: Color32::WHITE,
            seal_color: Color32::WHITE,
            dark_color: Color32::WHITE,
        };
        let five = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        let one = vec![BarColumn::Name];
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(220.0, 40.0));

        for cols in [&five, &one] {
            // column_texts() 长度 == cols.len() → column_widths() 的 w[i] 不越界
            assert_eq!(column_texts(&r, cols).len(), cols.len());
            // 模拟 column_widths() 产出（避免构造 egui::Painter）：长度 == cols.len()
            let col_w: Vec<f32> = cols.iter().map(|_| 42.0).collect();
            let col_right = col_right_edges(rect, &col_w);
            assert_eq!(col_right.len(), cols.len());
            // 右边界严格递增；paint_rows() 里 ci < cols.len() 恒可索引
            for pair in col_right.windows(2) {
                assert!(pair[1] > pair[0]);
            }
            // 名称列左对齐起点 = col_right[0] - col_w[0] = rect.left() + EDGE_PAD
            assert!((col_right[0] - col_w[0] - (rect.left() + EDGE_PAD)).abs() < 1e-6);
            for (ci, _) in cols.iter().enumerate() {
                assert!(ci < col_right.len(), "paint_rows 索引越界");
                assert!(ci < col_w.len(), "paint_rows 列宽索引越界");
            }
            // paint_rows 开头 debug_assert 的前提：三者长度一致
            assert_eq!(col_w.len(), cols.len());
            assert_eq!(col_right.len(), cols.len());
        }
        assert_eq!(five.len(), 5);
        assert_eq!(one.len(), 1);
        // 关闭总开关时确实只剩 1 列（第九轮起默认已开启，故显式构造）
        let off = BarConfig {
            quote_enabled: false,
            ..BarConfig::default()
        };
        assert_eq!(visible_columns(&off, true), one);
        // 默认开启时是 5 列：名称 / 价格 / 涨跌幅 / 封单 / 暗盘
        assert_eq!(
            visible_columns(&BarConfig::default(), true),
            vec![
                BarColumn::Name,
                BarColumn::Price,
                BarColumn::Change,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
    }

    #[test]
    fn seal_column_toggle_and_nonempty_text() {
        let r = BarRow {
            name: "万向钱潮".to_string(),
            price: "13.12".to_string(),
            change: "-0.46%".to_string(),
            seal: "385k".to_string(),
            dark: None,
            color: Color32::WHITE,
            seal_color: Color32::WHITE,
            dark_color: Color32::WHITE,
        };
        let on = BarConfig::default();
        assert!(on.show_seal);
        let cols = visible_columns(&on, true);
        assert_eq!(cols[3], BarColumn::Seal);
        assert_eq!(column_texts(&r, &cols)[3], "385k");
        let off = BarConfig {
            show_seal: false,
            ..BarConfig::default()
        };
        assert!(!visible_columns(&off, true).contains(&BarColumn::Seal));
        let quote_off = BarConfig {
            quote_enabled: false,
            ..BarConfig::default()
        };
        assert!(!visible_columns(&quote_off, true).contains(&BarColumn::Seal));
    }

    #[test]
    fn seal_column_only_when_sealed_stocks_present() {
        // 【第二十七轮】封单列只在「配置开启 且 快照确有涨停/跌停」时出现；
        // 无涨跌停时整列收起（含宽度），与主窗口 has_seal 口径一致。
        let cfg = BarConfig::default();
        assert!(cfg.show_seal);
        assert!(!visible_columns(&cfg, false).contains(&BarColumn::Seal));
        assert!(visible_columns(&cfg, true).contains(&BarColumn::Seal));
    }

    // ── 第九轮实机修复的离线锁 ──

    #[test]
    fn builder_declares_explicit_inner_size_not_eframe_default() {
        // eframe 缺省按 800×600 建视口，会造出 800px 宽透明空窗（实机实测）。
        let (w, h) = default_logical_size();
        let b = builder();
        assert_eq!(b.inner_size, Some(Vec2::new(w, h)));
        assert!((160.0..800.0).contains(&w), "宽度必须显式且远小于缺省 800");
        assert!((24.0..600.0).contains(&h), "高度必须显式且远小于缺省 600");
    }

    #[test]
    fn physical_position_converts_to_logical_coordinates() {
        // with_position() 要逻辑坐标；物理值直接传会被 winit 再乘一次 DPR。
        assert!((physical_to_logical(1000, 1.5) - 1000.0 / 1.5).abs() < 1e-4);
        assert_eq!(physical_to_logical(1000, 1.0), 1000.0);
        assert_eq!(physical_to_logical(1500, 2.0), 750.0);
        assert!(
            physical_to_logical(100, 0.0).is_finite(),
            "dpr=0 兜底不产生 inf"
        );
    }

    // ── 第二十五轮：任务栏视口鼠标交互可靠性 ──

    #[test]
    fn builder_keeps_bar_non_activating() {
        // 【第二十七轮】恢复 WS_EX_NOACTIVATE：左键翻页由钩子 BAR_CLICK 兜底、
        // 右键菜单走托盘线程原生菜单，均不需要激活；激活透明 glow 窗口会
        // 触发整面重绘（点击「闪白一下」）且抢前台。
        assert_eq!(builder().active, Some(false));
    }

    #[test]
    fn bar_click_bit_is_consumed_exactly_once() {
        BAR_CLICK.store(true, Ordering::Relaxed);
        assert!(take_bar_click());
        assert!(!take_bar_click(), "一次性消费，避免相邻帧重复翻页");
    }

    #[test]
    fn one_click_flips_at_most_one_page() {
        // 两条翻页路径同指一次点击时 OR 去重：任一路径单独到达也恰好翻一页。
        assert!(!should_flip_page(false, false));
        assert!(should_flip_page(true, false));
        assert!(should_flip_page(false, true));
        assert!(should_flip_page(true, true));

        let mut state = BarState::new();
        state.page = 0;
        if should_flip_page(true, true) {
            state.next_page(3);
        }
        assert_eq!(state.page, 1);
    }
}
