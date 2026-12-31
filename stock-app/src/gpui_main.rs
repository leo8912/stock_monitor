//! GPUI 主行情窗（用户 2026-12-18 授权迁移：设置窗 → 主窗 → 任务栏）。
//!
//! 业务仍归 StockApp::tick()：每 50ms 取只读快照、热重载配置、翻页与替盘恢复请求。
//! 本文件只做窗口呈现与输入：透明无边框、置顶协调（Win32 同标题查找）、自绘右键菜单、
//! 拖动与位置记忆。GPUI DirectWrite 灰阶抗锯齿给行情文字更柔和的边缘。

use crate::gpui_theme as theme;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, rgb, rgba, size, AnyElement, App, Bounds, Context, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, QuitMode, Render, SharedString,
    TaskExt, TextRenderingMode, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

use crate::app::{StockApp, UiCommand, UiEffect, UiFrame};
use crate::model::{
    columns_for_font, Breadth, HEIGHT_PADDING, ROW_HEIGHT, STATUS_BAR_HEIGHT, WIDTH_PADDING,
};

const ROOT_TITLE: &str = "A股行情监控";

/// 共享弹出菜单需要读取与主窗相同的业务快照，用于其独立 PopUp 窗口里的动作。
static MAIN_APP: OnceLock<Arc<Mutex<StockApp>>> = OnceLock::new();

fn hex_rgb(h: &str) -> u32 {
    let s = h.trim_start_matches('#');
    if s.len() < 6 {
        return theme::TEXT_QUIET;
    }
    let r = u32::from_str_radix(&s[0..2], 16).unwrap_or(136);
    let g = u32::from_str_radix(&s[2..4], 16).unwrap_or(136);
    let b = u32::from_str_radix(&s[4..6], 16).unwrap_or(136);
    (r << 16) | (g << 8) | b
}

fn resolve_font_family(cfg: &crate::config::AppConfig) -> String {
    let cfg_family = cfg.font_family.trim();
    let Some(path) = std::env::var_os("STOCK_APP_FONT").filter(|s| !s.is_empty()) else {
        return if cfg_family.is_empty() {
            theme::FONT_UI.into()
        } else {
            cfg_family.to_string()
        };
    };
    let lower = path.to_string_lossy().to_lowercase();
    if lower.contains("msyh") {
        theme::FONT_UI.into()
    } else if lower.contains("simhei") {
        "SimHei".into()
    } else if lower.contains("deng") {
        "DengXian".into()
    } else if cfg_family.is_empty() {
        theme::FONT_UI.into()
    } else {
        cfg_family.to_string()
    }
}

fn clamp_saved_pos(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    use crate::win32::GetSystemMetrics;
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(76),
            GetSystemMetrics(77),
            GetSystemMetrics(78),
            GetSystemMetrics(79),
        )
    };
    if vw > 0 && vh > 0 {
        crate::window::clamp_window_pos((x, y), (w, h), (vx, vy, vx + vw, vy + vh))
    } else {
        (x, y)
    }
}

#[derive(Clone)]
struct QuoteView {
    /// 菜单目标；显示行重排或自动翻页后仍用这份身份打开波浪图。
    code: String,
    name: String,
    price: String,
    change: String,
    seal: String,
    dark: String,
    color: u32,
    seal_color: u32,
    dark_color: u32,
}

struct DragState {
    start_cursor: (i32, i32),
    origin: (i32, i32),
    moved: bool,
}

struct MainWindow {
    app: Arc<Mutex<StockApp>>,
    rows: Vec<QuoteView>,
    cols: Vec<f32>,
    has_seal: bool,
    breadth: Breadth,
    font_size: f32,
    row_h: f32,
    font_family: SharedString,
    alpha: u8,
    width: f32,
    height: f32,
    last_version: u64,
    last_size: (f32, f32),
    last_resize: Option<Instant>,
    pending_resize: Option<(f32, f32)>,
    saved_pos: Option<(i32, i32, bool)>,
    geom_restored: bool,
    last_saved_pos: Option<(i32, i32)>,
    last_pos_check: Option<Instant>,
    last_drag_move: Option<Instant>,
    drag: Option<DragState>,
}

/// 主窗逻辑尺寸：列宽必须跟随当前字号（`columns_for_font`），否则字号大于 13 后
/// 固定列会超过窗口宽度，被 flex 压缩成省略号。高度同样按实际行高计算并限制在 720 内。
fn main_window_size(
    rows: usize,
    has_seal: bool,
    font_size: u8,
    row_h: f32,
    max_height: f32,
) -> (f32, f32) {
    let width = columns_for_font(has_seal, font_size).iter().sum::<f32>() + WIDTH_PADDING;
    let natural = rows as f32 * row_h + STATUS_BAR_HEIGHT + HEIGHT_PADDING;
    let height = if max_height > 0.0 {
        natural.min(max_height)
    } else {
        natural
    }
    .max(ROW_HEIGHT + STATUS_BAR_HEIGHT + HEIGHT_PADDING);
    (width, height)
}

/// `columns_for_font` 返回的是各列宽度；布局按「列右缘」累加，不能直接把宽度当右缘，
/// 否则后续列的 `right - prev` 会为负并被截成 0，数值列只剩省略号。
fn main_column_edges(has_seal: bool, font_size: u8) -> Vec<f32> {
    let mut right = 0.0;
    columns_for_font(has_seal, font_size)
        .into_iter()
        .map(|w| {
            right += w;
            right
        })
        .collect()
}

impl MainWindow {
    fn new(cx: &mut Context<Self>, app: Arc<Mutex<StockApp>>) -> Self {
        let initial = {
            let guard = app.lock().expect("stock app lock");
            guard.frame()
        };
        let cfg = initial.app_cfg;
        let per_page = cfg.main_per_page.max(1) as usize;
        let row_h = crate::settings_logic::effective_row_height(cfg.font_size);
        let (w, h) = main_window_size(per_page, false, cfg.font_size, row_h, 720.0);
        let cols = main_column_edges(false, cfg.font_size);
        let saved_pos = crate::window::parse_window_pos(&cfg.window_pos)
            .map(|(x, y)| (x, y, cfg.window_pos_physical));
        let this = Self {
            app: Arc::clone(&app),
            rows: Vec::new(),
            cols,
            has_seal: false,
            breadth: Breadth::default(),
            font_size: f32::from(cfg.font_size),
            row_h,
            font_family: SharedString::from(resolve_font_family(&cfg)),
            alpha: (128 + (127 * u32::from(cfg.transparency) / 100).min(127)) as u8,
            width: w,
            height: h,
            last_version: u64::MAX,
            last_size: (0.0, 0.0),
            last_resize: None,
            pending_resize: None,
            saved_pos,
            geom_restored: false,
            last_saved_pos: None,
            last_pos_check: None,
            last_drag_move: None,
            drag: None,
        };
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let tick = match app.lock() {
                Ok(mut a) => a.tick(),
                Err(_) => break,
            };
            // 定时器只更新业务快照：不能用 update_in 在窗口正忙时抢占更新
            // （之前一次失败就 break，主窗从此不再消费 tick，位置也不再保存）。
            let alive = this
                .update(cx, |this, cx| this.apply_tick(tick, cx))
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
        this
    }

    fn apply_tick(&mut self, tick: UiFrame, cx: &mut Context<Self>) {
        if let Some(request) = crate::taskbar::take_menu_request() {
            let kind = match request {
                crate::taskbar::MenuRequest::Taskbar => crate::gpui_menu::MenuKind::Taskbar,
                crate::taskbar::MenuRequest::Tray => crate::gpui_menu::MenuKind::Tray,
            };
            if let Some((anchor, display)) = crate::gpui_menu::tray_menu_anchor(cx) {
                crate::trace_log("gpui menu: request from tray thread");
                crate::gpui_menu::open(kind, anchor, display, cx);
            }
        }
        if tick.version != self.last_version {
            self.last_version = tick.version;
            let cfg = &tick.app_cfg;
            self.has_seal = tick.has_seal;
            self.breadth = tick.breadth;
            self.font_size = f32::from(cfg.font_size);
            self.row_h = crate::settings_logic::effective_row_height(cfg.font_size);
            self.font_family = SharedString::from(resolve_font_family(cfg));
            self.alpha = (128 + (127 * u32::from(cfg.transparency) / 100).min(127)) as u8;
            self.cols = main_column_edges(self.has_seal, cfg.font_size);
            let per_page = (cfg.main_per_page.max(1)) as usize;
            let rows = tick.rows.as_slice();
            let pages = rows.len().div_ceil(per_page).max(1);
            let page = tick.main_page.min(pages - 1);
            let slice = &rows[page * per_page..(page * per_page + per_page).min(rows.len())];
            self.rows = slice
                .iter()
                .map(|row| {
                    use stock_core::SealKind;
                    let seal_color = match row.seal_kind {
                        Some(SealKind::Up) => hex_rgb(row.color_hex),
                        Some(SealKind::Down) => hex_rgb("#27ae60"),
                        None => theme::TEXT_QUIET,
                    };
                    QuoteView {
                        code: row.code.clone(),
                        name: row.name_text.clone(),
                        price: row.price_text.clone(),
                        change: row.change_text.clone(),
                        seal: row.seal_text.clone(),
                        dark: row.dark_text.clone(),
                        color: hex_rgb(row.color_hex),
                        seal_color,
                        dark_color: hex_rgb(row.dark_color),
                    }
                })
                .collect();
        }
        if tick.show_main {
            crate::trace_log("gpui main: show_main request");
            let _ = crate::taskbar::show_main_window();
        }
        if tick.hide_pending {
            let _ = crate::taskbar::force_hide_main_window();
        }
        self.sync_window_size();
        let _ = crate::taskbar::strip_main_window_frame();

        // 拖动过程中不写盘；松手后（或拖动事件超过 300ms 未再来）保存最终位置。
        // 后者兜住 Win32 SetWindowPos 拖动时偶尔收不到 MouseUp 的情况。
        let actively_dragging = self
            .last_drag_move
            .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        if self.geom_restored && !actively_dragging {
            let due = self
                .last_pos_check
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
            if due {
                self.last_pos_check = Some(Instant::now());
                if let Some((x, y, _, _)) = crate::taskbar::main_window_visible_rect() {
                    if self.last_saved_pos != Some((x, y)) {
                        if let Ok(mut guard) = self.app.lock() {
                            let _ = guard.dispatch(UiCommand::SaveWindowPos { x, y });
                        }
                        self.last_saved_pos = Some((x, y));
                        crate::trace_log(&format!("gpui main: saved position {x},{y}"));
                    }
                }
            }
        }
        cx.notify();
    }

    /// 首次在 GPUI 绘制线程拿到 Window 时恢复上次物理位置（需要真实 DPI）。
    fn restore_geometry(&mut self, window: &Window) {
        if self.geom_restored {
            return;
        }
        if let Some((sx, sy, physical)) = self.saved_pos {
            if let Some((_, _, ww, wh)) = crate::taskbar::main_window_visible_rect() {
                let scale = window.scale_factor();
                let (x, y) = if physical {
                    (sx, sy)
                } else {
                    (
                        (sx as f32 * scale).round() as i32,
                        (sy as f32 * scale).round() as i32,
                    )
                };
                let (x, y) = clamp_saved_pos(x, y, ww, wh);
                if crate::taskbar::move_main_window_physical(x, y) {
                    self.geom_restored = true;
                    self.last_saved_pos = Some((x, y));
                    crate::trace_log(&format!("gpui main: restored position {x},{y}"));
                }
            }
        } else if crate::taskbar::main_window_visible_rect().is_some() {
            self.geom_restored = true;
        }
    }

    fn sync_window_size(&mut self) {
        let n = self.rows.len().clamp(1, 20);
        let want = main_window_size(n, self.has_seal, self.font_size as u8, self.row_h, 720.0);
        let needs =
            (want.0 - self.last_size.0).abs() > 0.5 || (want.1 - self.last_size.1).abs() > 0.5;
        if !needs {
            return;
        }
        if let Some(t) = self.last_resize {
            if t.elapsed() < Duration::from_millis(180) {
                return;
            }
        }
        self.last_resize = Some(Instant::now());
        self.last_size = want;
        self.width = want.0;
        self.height = want.1;
        // 真正的 Window::resize 在 Render 中执行（后台任务不再直接借用 Window）。
        self.pending_resize = Some(want);
    }

    fn hide_main(&mut self, cx: &mut Context<Self>) {
        let _ = crate::taskbar::force_hide_main_window();
        crate::trace_log("gpui main: hidden by double click or menu");
        self.drag = None;
        cx.notify();
    }

    fn render_cell(
        &self,
        text: &str,
        color: u32,
        width: f32,
        left: bool,
        weight: FontWeight,
    ) -> AnyElement {
        let mut cell = div()
            .w(px(width.max(0.0)))
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            // 固定列不能参与 flex 收缩：窗口比列总宽小一点时，收缩会把数字列压成「…」。
            .flex_none()
            .overflow_hidden();
        cell = if left {
            cell.pl(px(5.0)).pr(px(2.0)).justify_start()
        } else {
            cell.justify_end()
        };
        cell.child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(self.font_size))
                .font_weight(weight)
                .text_color(rgb(color))
                .child(text.to_string()),
        )
        .into_any_element()
    }

    fn render_row(&self, row: &QuoteView) -> AnyElement {
        let mut cells: Vec<(&str, u32, bool, FontWeight)> = vec![
            (row.name.as_str(), row.color, true, FontWeight::MEDIUM),
            (row.price.as_str(), row.color, false, FontWeight::SEMIBOLD),
            (row.change.as_str(), row.color, false, FontWeight::SEMIBOLD),
        ];
        if self.has_seal {
            cells.push((
                row.seal.as_str(),
                row.seal_color,
                false,
                FontWeight::SEMIBOLD,
            ));
        }
        cells.push((
            row.dark.as_str(),
            row.dark_color,
            false,
            FontWeight::SEMIBOLD,
        ));
        let mut line = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px(self.row_h))
            .flex_none()
            .overflow_hidden();
        let mut prev = 0.0f32;
        for (i, (text, color, left, weight)) in cells.into_iter().enumerate() {
            let right = self.cols.get(i).copied().unwrap_or(prev);
            line = line.child(self.render_cell(text, color, right - prev, left, weight));
            prev = right;
        }
        line.into_any_element()
    }

    fn render_breadth(&self) -> AnyElement {
        let b = self.breadth;
        let mut strip = div().flex().flex_row().w_full().h(px(3.0)).flex_none();
        if b.total == 0 {
            strip = strip.child(div().w_full().h_full().bg(rgb(theme::QUOTE_UP)));
        } else {
            let total = b.total as f32;
            for (count, color) in [
                (b.up, theme::QUOTE_UP),
                (b.flat, theme::QUOTE_FLAT),
                (b.down, theme::QUOTE_DOWN),
            ] {
                if count > 0 {
                    strip = strip.child(
                        div()
                            .w(px(self.width * count as f32 / total))
                            .h_full()
                            .bg(rgb(color)),
                    );
                }
            }
        }
        strip.into_any_element()
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((w, h)) = self.pending_resize.take() {
            window.resize(size(px(w), px(h)));
        }
        self.restore_geometry(window);
        let bg = rgba((theme::BG_WINDOW << 8) | u32::from(self.alpha));
        let mut root = div()
            .id("main-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(bg)
            .font_family(self.font_family.clone())
            .text_size(px(self.font_size))
            .text_color(rgb(theme::TEXT_MAIN))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    let origin = window.bounds().origin;
                    let anchor = (
                        origin.x / px(1.0) + ev.position.x / px(1.0),
                        origin.y / px(1.0) + ev.position.y / px(1.0),
                    );
                    let row = ((ev.position.y / px(1.0) - 3.0) / this.row_h)
                        .floor()
                        .max(0.0) as usize;
                    let Some(code) = this.rows.get(row).map(|view| view.code.clone()) else {
                        return;
                    };
                    let display = window.display(cx).map(|d| d.id());
                    let (anchor, display) =
                        crate::gpui_menu::cursor_menu_anchor(cx).unwrap_or((anchor, display));
                    this.drag = None;
                    crate::gpui_menu::open(
                        crate::gpui_menu::MenuKind::Main { code },
                        anchor,
                        display,
                        cx,
                    );
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if ev.click_count >= 2 {
                        this.hide_main(cx);
                        return;
                    }
                    if let Some(cursor) = crate::taskbar::cursor_position_physical() {
                        if let Some((ox, oy, _, _)) = crate::taskbar::main_window_visible_rect() {
                            this.drag = Some(DragState {
                                start_cursor: cursor,
                                origin: (ox, oy),
                                moved: false,
                            });
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    if this.drag.take().is_some_and(|d| d.moved) {
                        this.last_pos_check = None;
                        cx.notify();
                    }
                    this.last_drag_move = None;
                    return;
                }
                let Some(cursor) = crate::taskbar::cursor_position_physical() else {
                    return;
                };
                let mut moved = false;
                if let Some(drag) = this.drag.as_mut() {
                    let dx = cursor.0 - drag.start_cursor.0;
                    let dy = cursor.1 - drag.start_cursor.1;
                    if !drag.moved && (dx.abs() >= 3 || dy.abs() >= 3) {
                        drag.moved = true;
                    }
                    if drag.moved {
                        moved = crate::taskbar::move_main_window_physical(
                            drag.origin.0 + dx,
                            drag.origin.1 + dy,
                        );
                        if moved {
                            this.last_drag_move = Some(Instant::now());
                        }
                    }
                }
                if moved {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    if let Some(drag) = this.drag.take() {
                        this.last_drag_move = None;
                        if drag.moved {
                            this.last_pos_check = None;
                            cx.notify();
                        }
                    }
                }),
            )
            .child(self.render_breadth());
        for row in &self.rows {
            root = root.child(self.render_row(row));
        }
        root
    }
}

/// 主行情窗入口：阻塞到 GPUI 应用退出。任务栏行情条在同一 GPUI 应用中打开第二个窗口。
pub fn run(app: Arc<Mutex<StockApp>>) -> Result<(), Box<dyn std::error::Error>> {
    crate::trace_log("main_gpui: start");
    let _ = MAIN_APP.set(Arc::clone(&app));
    let (w, h) = {
        let initial = app.lock().map_err(|_| "stock app lock poisoned")?.frame();
        let cfg = &initial.app_cfg;
        let row_h = crate::settings_logic::effective_row_height(cfg.font_size);
        main_window_size(
            cfg.main_per_page.max(1) as usize,
            false,
            cfg.font_size,
            row_h,
            720.0,
        )
    };
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            crate::gpui_menu::init(cx);
            cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
            let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
            let main_app = Arc::clone(&app);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(ROOT_TITLE.into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_background: WindowBackgroundAppearance::Transparent,
                    is_resizable: false,
                    is_minimizable: false,
                    is_movable: false,
                    ..Default::default()
                },
                move |_window, cx| cx.new(|cx| MainWindow::new(cx, main_app)),
            )
            .detach_and_log_err(cx);
            // 任务栏行情条：同进程第二个 GPUI 窗口（PopUp + 透明底，几何与置顶仍由
            // taskbar.rs 协调线程负责）。open() 内部等待异步创建结果，失败时退回托盘提示轮播。
            if crate::taskbar::enabled() {
                crate::gpui_taskbar::open(cx, Arc::clone(&app));
            }
            cx.activate(true);
        });
    crate::trace_log("main_gpui: exit");
    Ok(())
}

/// 把菜单/窗口命令交给业务层，取得动作结果；不直接读取业务字段。
fn dispatch_ui(command: UiCommand) -> Option<UiEffect> {
    let app = MAIN_APP.get()?;
    let mut guard = app.lock().ok()?;
    Some(guard.dispatch(command))
}

fn dialog_roster(roster: &[crate::app::StockRef]) -> Vec<(String, String)> {
    roster
        .iter()
        .map(|item| (item.code.clone(), item.name.clone()))
        .collect()
}

/// 设置窗入口：命令经过 StockApp；窗口显示仍由窗口层执行。
pub(crate) fn open_settings_from_menu() {
    if matches!(
        dispatch_ui(UiCommand::OpenSettings),
        Some(UiEffect::OpenSettings)
    ) {
        crate::trace_log("gpui menu: settings");
        crate::taskbar::open_settings_window();
    }
}

/// 主窗右键菜单：波浪图使用打开菜单时那一行对应的股票代码，
/// 翻页、轮播或列表重排不会改变目标；业务层只按代码解析当前股票。
pub(crate) fn open_wave_from_menu(code: &str, cx: &mut App) {
    let Some(UiEffect::OpenWave { selected, roster }) = dispatch_ui(UiCommand::OpenWave {
        code: code.to_string(),
    }) else {
        return;
    };
    crate::trace_log(&format!("gpui main menu: wave {}", selected.code));
    let pairs = dialog_roster(&roster);
    crate::gpui_dialogs::open_wave_dialog(&selected.code, &selected.name, &pairs, cx);
}

pub(crate) fn open_compare_from_menu(cx: &mut App) {
    let Some(UiEffect::OpenCompare { roster }) = dispatch_ui(UiCommand::OpenCompare) else {
        return;
    };
    crate::trace_log(&format!("gpui main menu: compare {} rows", roster.len()));
    let pairs = dialog_roster(&roster);
    crate::gpui_dialogs::open_compare_dialog(&pairs, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colors_fall_back_to_neutral_gray() {
        assert_eq!(hex_rgb("#e74c3f"), 0xE74C3F);
        assert_eq!(hex_rgb("not-a-color"), 0x888888);
        assert_eq!(hex_rgb(""), 0x888888);
    }

    #[test]
    fn saved_position_uses_virtual_screen_when_available() {
        let (x, y) = clamp_saved_pos(100, 120, 400, 300);
        // 在多屏环境仍应落在虚拟桌面附近，而不是溢出为哨兵或极端坐标。
        assert!(x > -100_000 && y > -100_000);
        assert!(x < 100_000 && y < 100_000);
    }

    #[test]
    fn main_window_width_follows_font_scaling_and_includes_seal_column() {
        let (w13, _) = main_window_size(7, false, 13, 30.0, 720.0);
        assert_eq!(w13, 309.0);
        let (w14, _) = main_window_size(7, false, 14, 30.0, 720.0);
        assert!(w14 > w13);
        assert!(w14 >= columns_for_font(false, 14).iter().sum::<f32>());
        let (w_seal, _) = main_window_size(7, true, 14, 30.0, 720.0);
        assert!(w_seal > w14);
        assert!(w_seal >= columns_for_font(true, 14).iter().sum::<f32>());
        let (_, h) = main_window_size(100, false, 14, 30.0, 720.0);
        assert_eq!(h, 720.0);
    }

    #[test]
    fn main_column_edges_are_cumulative_and_font_scaled() {
        let widths = columns_for_font(false, 14);
        let edges = main_column_edges(false, 14);
        assert_eq!(edges.len(), widths.len());
        assert_eq!(edges[0], widths[0]);
        let mut total = 0.0;
        for (edge, width) in edges.iter().zip(&widths) {
            total += width;
            assert!((*edge - total).abs() < 0.001);
        }
        let (w, _) = main_window_size(7, false, 14, 30.0, 720.0);
        assert_eq!(edges.last().copied(), Some(w - WIDTH_PADDING));
        // 每一列都获得正宽度（修复前价格列为 -24.7、后续列接近零）。
        let mut prev = 0.0;
        for edge in edges {
            assert!(edge - prev > 50.0);
            prev = edge;
        }
        assert_eq!(main_column_edges(true, 14).len(), 5);
    }
}
