//! GPUI 任务栏行情条（2026-12-18 迁移：设置窗 → 主窗 → 任务栏）。
//!
//! 沿用迁移前行情条的交互契约：顶部 2px 涨跌家数条、透明无边框、
//! 微软雅黑 10px 粗体、固定列宽右对齐、轮播 / 左键点击 / 滚轮翻页、右键委托托盘原生菜单、
//! 按下拖动超过 4 逻辑像素才移窗（纯单击不误翻页）。业务数据只读 `StockApp::bar_snapshot()`，
//! 不推进业务帧；窗口标题 `stock-app-taskbar` 供 `taskbar.rs` 协调线程查找、
//! 剥离边框、保持置顶并按内容逻辑宽度调整几何。

use crate::gpui_theme as theme;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    div, point, prelude::*, px, rgb, size, AnyElement, App, Bounds, Context, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, ScrollDelta, ScrollEvent,
    SharedString, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};

use crate::app::{BarSnapshot, StockApp};
use crate::taskbar;
use crate::taskbar_data::{self, BarColumn, BarConfig, BarRow};

/// 与协调线程查找 / 剥离样式时使用的标题常量保持一致。
const BAR_TITLE: &str = taskbar_data::VIEWPORT_TITLE;
/// 行情条沿用 10 逻辑像素、700 字重的字号口径。
const BAR_FONT_SIZE: f32 = 10.0;
const BAR_FONT_FAMILY: &str = theme::FONT_UI;
/// 拖动阈值（逻辑像素）：与旧版行情条的 4px 判据一致。
const DRAG_THRESHOLD_PX: f32 = 4.0;

/// 渲染缓存签名：快照版本、页码、配置或列布局任何一个变化都要重绘。
#[derive(Clone, Debug, PartialEq, Eq)]
struct BarSig {
    version: u64,
    page: usize,
    per_page: usize,
    config_version: u64,
    has_seal: bool,
    breadth: [usize; 4],
    columns: Vec<BarColumn>,
}

#[derive(Clone, Copy)]
struct DragState {
    start_cursor: (i32, i32),
    origin: (i32, i32),
    moved: bool,
}

/// hex 字符串 → 0xRRGGBB（解析失败回落中性灰，与 gpui_main 同容错）。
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

fn column_width(col: BarColumn) -> f32 {
    match col {
        BarColumn::Name => taskbar_data::NAME_W,
        BarColumn::Price => taskbar_data::PRICE_W,
        BarColumn::Change => taskbar_data::CHANGE_W,
        BarColumn::Seal => taskbar_data::SEAL_W,
        BarColumn::Dark => taskbar_data::DARK_W,
    }
}

/// 生效配置（env 覆盖后口径，与旧 bar_ui / current_bar_config 对齐）。
fn effective_config() -> BarConfig {
    let mut cfg = taskbar_data::bar_config();
    cfg.show_dark = taskbar_data::show_dark();
    cfg
}

/// GPUI 滚轮沿用 WM_MOUSEWHEEL 原始符号：正 = 上一页，负 = 下一页。
fn wheel_direction(dy: f32) -> Option<i32> {
    if dy > 0.0 {
        Some(-1)
    } else if dy < 0.0 {
        Some(1)
    } else {
        None
    }
}

struct TaskbarWindow {
    app: Arc<Mutex<StockApp>>,
    cfg: BarConfig,
    cfg_version: u64,
    page: usize,
    last_flip: Option<Instant>,
    last_sig: Option<BarSig>,
    cols: Vec<BarColumn>,
    rows: Vec<BarRow>,
    has_seal: bool,
    breadth: crate::model::Breadth,
    last_viewport_h: Option<f32>,
    drag: Option<DragState>,
}

impl TaskbarWindow {
    fn new(cx: &mut Context<Self>, app: Arc<Mutex<StockApp>>) -> Self {
        let cfg_version = taskbar_data::config_version();
        let cfg = effective_config();
        let cols = taskbar_data::visible_columns(&cfg, false);
        let tick_app = Arc::clone(&app);
        let this = Self {
            app,
            cfg,
            cfg_version,
            page: 0,
            last_flip: None,
            last_sig: None,
            cols,
            rows: Vec::new(),
            has_seal: false,
            breadth: crate::model::Breadth::default(),
            last_viewport_h: None,
            drag: None,
        };
        // 50ms 一拍只读快照；轮播到点自动翻页，跨越越界页收敛回第一页。
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let snap = match tick_app.lock() {
                Ok(guard) => guard.bar_snapshot(),
                Err(_) => break,
            };
            let alive = this
                .update(cx, |this, cx| this.apply_snapshot(snap, cx))
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
        this
    }

    fn apply_snapshot(&mut self, snap: BarSnapshot, cx: &mut Context<Self>) {
        let now = Instant::now();
        let config_version = taskbar_data::config_version();
        if config_version != self.cfg_version {
            self.cfg_version = config_version;
            self.cfg = effective_config();
        }
        let per_page = taskbar_data::per_page().max(1);
        let pages = snap.rows.len().div_ceil(per_page).max(1);
        let (page, reset) = taskbar_data::converge_page(self.page, pages);
        if reset {
            self.page = page;
            self.last_flip = Some(now);
        }
        let due = self
            .last_flip
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(taskbar_data::carousel_secs()));
        if due && pages > 1 {
            self.page = (self.page + 1) % pages;
            self.last_flip = Some(now);
        }
        let page = self.page;
        let cols = taskbar_data::visible_columns(&self.cfg, snap.has_seal);
        let breadth = [
            snap.breadth.up,
            snap.breadth.down,
            snap.breadth.flat,
            snap.breadth.total,
        ];
        let sig = BarSig {
            version: snap.version,
            page,
            per_page,
            config_version,
            has_seal: snap.has_seal,
            breadth,
            columns: cols.clone(),
        };
        if self.last_sig.as_ref() == Some(&sig) {
            return;
        }
        self.last_sig = Some(sig);
        self.has_seal = snap.has_seal;
        self.breadth = snap.breadth;
        self.cols = cols;
        self.rows = snap
            .rows
            .iter()
            .skip(page * per_page)
            .take(per_page)
            .map(BarRow::from)
            .collect();
        taskbar::set_bar_has_seal(self.has_seal);
        taskbar::push_bar_logical_size(
            taskbar_data::content_width(&self.cols),
            self.last_viewport_h.unwrap_or(40.0),
        );
        cx.notify();
    }

    /// 翻页（dir < 0 上一页 / 其余下一页）：收敛越界页 → 翻页 → 仅变化时重绘。
    fn flip_page(&mut self, dir: i32, cx: &mut Context<Self>) {
        let snap = match self.app.lock() {
            Ok(guard) => guard.bar_snapshot(),
            Err(_) => return,
        };
        let now = Instant::now();
        let per_page = taskbar_data::per_page().max(1);
        let pages = snap.rows.len().div_ceil(per_page).max(1);
        let before = self.page;
        let (page, reset) = taskbar_data::converge_page(self.page, pages);
        if reset {
            self.page = page;
            self.last_flip = Some(now);
        }
        let next = if pages > 1 {
            if dir < 0 {
                (self.page + pages - 1) % pages
            } else {
                (self.page + 1) % pages
            }
        } else {
            self.page
        };
        if next != self.page {
            self.page = next;
            self.last_flip = Some(now);
        }
        if next != before {
            self.apply_snapshot(snap, cx);
        }
    }

    fn begin_drag(&mut self) {
        self.drag = taskbar::cursor_position_physical().and_then(|cursor| {
            taskbar::bar_window_visible_rect().map(|(x, y, _, _)| DragState {
                start_cursor: cursor,
                origin: (x, y),
                moved: false,
            })
        });
    }

    /// 返回是否真的移动了窗口（需要重绘时由调用方 notify）。
    fn update_drag(&mut self, window: &Window) -> bool {
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        let Some(cursor) = taskbar::cursor_position_physical() else {
            return false;
        };
        let dx = cursor.0 - drag.start_cursor.0;
        let dy = cursor.1 - drag.start_cursor.1;
        let threshold = (DRAG_THRESHOLD_PX * window.scale_factor()).max(1.0) as i32;
        if !drag.moved && (dx.abs() > threshold || dy.abs() > threshold) {
            drag.moved = true;
        }
        if drag.moved {
            return taskbar::move_bar_window_physical(drag.origin.0 + dx, drag.origin.1 + dy);
        }
        false
    }

    /// 结束拖动；返回是否属于未移动的纯单击（可翻页）。
    fn end_drag(&mut self) -> bool {
        self.drag.take().is_some_and(|drag| !drag.moved)
    }

    fn render_cell(&self, text: &str, color: u32, width: f32, left: bool) -> AnyElement {
        let mut cell = div()
            .w(px(width.max(0.0)))
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .overflow_hidden();
        cell = if left {
            cell.justify_start()
        } else {
            cell.justify_end()
        };
        cell.child(
            div()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(BAR_FONT_SIZE))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(text.to_string()),
        )
        .into_any_element()
    }

    fn render_row(&self, row: &BarRow) -> AnyElement {
        let mut line = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .pl(px(taskbar_data::EDGE_PAD))
            .gap(px(taskbar_data::COL_GAP))
            .overflow_hidden();
        for col in &self.cols {
            let (text, color, left) = match col {
                BarColumn::Name => (row.name.as_str(), row.color_hex.as_str(), true),
                BarColumn::Price => (row.price.as_str(), row.color_hex.as_str(), false),
                BarColumn::Change => (row.change.as_str(), row.color_hex.as_str(), false),
                BarColumn::Seal => (
                    if row.seal.is_empty() {
                        "--"
                    } else {
                        row.seal.as_str()
                    },
                    row.seal_color_hex.as_str(),
                    false,
                ),
                BarColumn::Dark => (
                    row.dark.as_deref().unwrap_or("--"),
                    row.dark_color_hex.as_str(),
                    false,
                ),
            };
            line = line.child(self.render_cell(text, hex_rgb(color), column_width(*col), left));
        }
        line.into_any_element()
    }

    fn render_strip(&self, width: f32) -> AnyElement {
        let b = self.breadth;
        let mut strip = div()
            .flex()
            .flex_row()
            .w_full()
            .h(px(taskbar_data::STRIP_H))
            .flex_none()
            .overflow_hidden();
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
                            .w(px(width * count as f32 / total))
                            .h_full()
                            .flex_none()
                            .bg(rgb(color)),
                    );
                }
            }
        }
        strip.into_any_element()
    }
}

impl Render for TaskbarWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let vw = viewport.width / px(1.0);
        let vh = viewport.height / px(1.0);
        self.last_viewport_h = Some(vh);
        // 协调线程共享量：每帧回写内容逻辑宽度 / DPR / has_seal。
        taskbar::push_bar_logical_size(taskbar_data::content_width(&self.cols), vh);
        taskbar::set_bar_dpr(window.scale_factor());
        taskbar::set_bar_has_seal(self.has_seal);

        let mut root = div()
            .id("gpui-taskbar-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(SharedString::from(BAR_FONT_FAMILY))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, ev: &MouseDownEvent, window, cx| {
                    crate::trace_log("gpui taskbar: menu requested");
                    let origin = window.bounds().origin;
                    let anchor = (
                        origin.x / px(1.0) + ev.position.x / px(1.0),
                        origin.y / px(1.0) + ev.position.y / px(1.0),
                    );
                    let display = window.display(cx).map(|d| d.id());
                    let (anchor, display) =
                        crate::gpui_menu::cursor_menu_anchor(cx).unwrap_or((anchor, display));
                    crate::gpui_menu::open(
                        crate::gpui_menu::MenuKind::Taskbar,
                        anchor,
                        display,
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, _window, cx| {
                    this.begin_drag();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    if this.drag.take().is_some_and(|drag| drag.moved) {
                        cx.notify();
                    }
                    return;
                }
                if this.update_drag(window) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    if this.end_drag() {
                        crate::trace_log("gpui taskbar: click flip");
                        this.flip_page(1, cx);
                    } else {
                        cx.notify();
                    }
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let dy = match ev.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => p.y / px(1.0),
                };
                if let Some(dir) = wheel_direction(dy) {
                    crate::trace_log(&format!("gpui taskbar: wheel dy={dy:.2} dir={dir}"));
                    this.flip_page(dir, cx);
                }
            }));

        root = root.child(self.render_strip(vw));
        if self.rows.is_empty() {
            root = root.child(
                div()
                    .flex()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_QUIET))
                            .child("行情加载中…"),
                    ),
            );
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .flex_1()
                .w_full()
                .min_h(px(0.0))
                .overflow_hidden();
            for row in &self.rows {
                list = list.child(self.render_row(row));
            }
            root = root.child(list);
        }
        root
    }
}

/// 在既有 GPUI 应用中打开任务栏行情条窗口（与主窗共用唯一事件循环与业务状态）。
/// `open_window` 是异步 Task：创建失败时记录原因并启动托盘行情轮播降级。
pub fn open(cx: &mut App, app: Arc<Mutex<StockApp>>) {
    let (x, y) = taskbar::initial_bar_position_logical().unwrap_or((0.0, 0.0));
    let bounds = Bounds::new(point(px(x), px(y)), size(px(320.0), px(40.0)));
    let window_app = Arc::clone(&app);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(BAR_TITLE.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |_window, cx| cx.new(|cx| TaskbarWindow::new(cx, window_app)),
    );
    cx.spawn(async move |_cx| match opening.await {
        Ok(_) => crate::trace_log("gpui taskbar: window opened"),
        Err(e) => {
            crate::trace_log(&format!(
                "gpui taskbar open failed: {e}; enabling tray fallback"
            ));
            taskbar::enable_tray_quote_fallback();
            spawn_tray_fallback(app);
        }
    })
    .detach();
}

/// 任务栏行情条不可用时的兜底：每 2 秒把当前页行情写入托盘提示。
pub fn spawn_tray_fallback(app: Arc<Mutex<StockApp>>) {
    let _ = std::thread::Builder::new()
        .name("tray-quote-fallback".into())
        .spawn(move || loop {
            let text = match app.lock() {
                Ok(guard) => {
                    let snap = guard.bar_snapshot();
                    let per = taskbar_data::per_page().max(1);
                    snap.rows
                        .iter()
                        .take(per)
                        .map(BarRow::from)
                        .map(|r| format!("{} {} {}", r.name.trim(), r.price, r.change))
                        .collect::<Vec<_>>()
                        .join("  ")
                }
                Err(_) => String::new(),
            };
            taskbar::set_tray_quote_text(text);
            std::thread::sleep(Duration::from_secs(2));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig() -> BarSig {
        BarSig {
            version: 1,
            page: 0,
            per_page: 3,
            config_version: 0,
            has_seal: false,
            breadth: [1, 2, 3, 6],
            columns: vec![BarColumn::Name, BarColumn::Price],
        }
    }

    #[test]
    fn wheel_positive_goes_previous_and_negative_next() {
        assert_eq!(wheel_direction(1.0), Some(-1));
        assert_eq!(wheel_direction(-3.0), Some(1));
        assert_eq!(wheel_direction(0.0), None);
    }

    #[test]
    fn signature_tracks_page_columns_and_config() {
        let base = sig();
        let mut other = sig();
        other.page = 1;
        assert_ne!(base, other);
        let mut other = sig();
        other.columns.push(BarColumn::Change);
        assert_ne!(base, other);
        let mut other = sig();
        other.config_version = 1;
        assert_ne!(base, other);
        assert_eq!(base, sig());
    }

    #[test]
    fn column_widths_cover_all_visible_columns() {
        let cols = [
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        let sum: f32 = cols.into_iter().map(column_width).sum();
        let expected = taskbar_data::content_width(&cols);
        let gaps = taskbar_data::COL_GAP * (cols.len() - 1) as f32;
        assert!((expected - (taskbar_data::EDGE_PAD * 2.0 + sum + gaps + 8.0)).abs() < 1e-6);
    }

    #[test]
    fn hex_colors_fall_back_to_neutral_gray() {
        assert_eq!(hex_rgb("#e74c3f"), 0xE74C3F);
        assert_eq!(hex_rgb("not-a-color"), 0x888888);
        assert_eq!(hex_rgb(""), 0x888888);
    }
}
