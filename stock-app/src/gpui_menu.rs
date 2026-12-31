//! 共享 GPUI 弹出菜单：主窗口、任务栏行情条、托盘共用同一份视觉与交互。
//! 每次打开独立透明 PopUp 窗口，失焦 / Esc / 选择后自动收起；不占用主窗口布局。
//! 视觉与 settings_gpui.rs 同一套 Fluent 暗色令牌（card #26262A、描边 white 10%、
//! 8px 圆角、13px 字号、悬停 white 8%），与设置窗观感一致。

use crate::gpui_theme as theme;
use gpui::{
    div, point, prelude::*, px, rgb, rgba, Bounds, BoxShadow, Context, DisplayId, KeyDownEvent,
    Render, SharedString, Subscription, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions,
};

/// 菜单令牌：与 settings_gpui.rs 的 group / setting_row 同源，供单测与渲染共用。
pub(crate) const MENU_W: f32 = 136.0;
pub(crate) const MENU_PAD: f32 = 4.0;
pub(crate) const ROW_H: f32 = 30.0;
pub(crate) const SEP_H: f32 = 6.0;
pub(crate) const MENU_RADIUS: f32 = 8.0;
pub(crate) const MENU_BG: u32 = theme::SURFACE_MENU;
pub(crate) const MENU_STROKE: u32 = theme::OVERLAY_10;
pub(crate) const MENU_HOVER: u32 = theme::OVERLAY_08;
const FONT: &str = theme::FONT_UI;
const POPUP_TITLE: &str = "stock-app-popup-menu";
pub(crate) fn popup_title() -> &'static str {
    POPUP_TITLE
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuKind {
    /// 打开菜单时行情行的股票代码；不保存会随后翻页变化的行号。
    Main {
        code: String,
    },
    Taskbar,
    Tray,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MenuAction {
    Wave(String),
    Settings,
    Compare,
    ShowMain,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MenuEntry {
    Item {
        label: &'static str,
        action: MenuAction,
        danger: bool,
    },
    Separator,
}

fn entries(kind: MenuKind) -> Vec<MenuEntry> {
    let show = item("显示", MenuAction::ShowMain);
    let settings = item("设置", MenuAction::Settings);
    let quit = danger("退出");
    let sep = MenuEntry::Separator;
    match kind {
        MenuKind::Main { code } => vec![
            item("波浪", MenuAction::Wave(code)),
            item("指标", MenuAction::Compare),
            settings,
            quit,
        ],
        MenuKind::Taskbar => vec![settings, sep, quit],
        MenuKind::Tray => vec![show, settings, sep, quit],
    }
}

fn item(label: &'static str, action: MenuAction) -> MenuEntry {
    MenuEntry::Item {
        label,
        action,
        danger: false,
    }
}

fn danger(label: &'static str) -> MenuEntry {
    MenuEntry::Item {
        label,
        action: MenuAction::Quit,
        danger: true,
    }
}

fn menu_height(entries: &[MenuEntry]) -> f32 {
    MENU_PAD * 2.0
        + entries
            .iter()
            .map(|entry| match entry {
                MenuEntry::Item { .. } => ROW_H,
                MenuEntry::Separator => SEP_H,
            })
            .sum::<f32>()
}

/// 以鼠标所在点为锚点摆放菜单：空间不足时向左/上翻转，最后钳制在可见工作区内。
fn place_menu(anchor: (f32, f32), size: (f32, f32), work: (f32, f32, f32, f32)) -> (f32, f32) {
    let (anchor_x, anchor_y) = anchor;
    let (width, height) = size;
    let (left, top, right, bottom) = work;
    let max_x = (right - width).max(left);
    let max_y = (bottom - height).max(top);
    let x = if anchor_x + width > right {
        anchor_x - width
    } else {
        anchor_x
    };
    let y = if anchor_y + height > bottom {
        anchor_y - height
    } else {
        anchor_y
    };
    (x.clamp(left, max_x), y.clamp(top, max_y))
}

#[derive(Default)]
pub(crate) struct MenuState {
    open: Option<gpui::WindowHandle<PopupMenu>>,
}
impl gpui::Global for MenuState {}

pub(crate) fn init(cx: &mut gpui::App) {
    cx.set_global(MenuState { open: None });
}

pub(crate) struct PopupMenu {
    entries: Vec<MenuEntry>,
    ever_active: bool,
    _activation_sub: Option<Subscription>,
    /// 系统关闭菜单窗口（Alt+F4、桌面切换等）也要释放菜单状态。
    _closed_sub: Option<Subscription>,
}

impl PopupMenu {
    fn new(kind: MenuKind) -> Self {
        Self {
            entries: entries(kind),
            ever_active: false,
            _activation_sub: None,
            _closed_sub: None,
        }
    }
}

type MenuCx<'a> = Context<'a, PopupMenu>;

/// 仅在仍是当前菜单时释放置顶冻结并移除窗口，避免旧窗口的失焦回调干扰新菜单。
fn dismiss(window: &mut Window, cx: &mut MenuCx<'_>) {
    let window_id = window.window_handle().window_id();
    let is_current = cx
        .try_global::<MenuState>()
        .is_some_and(|state| state.open.is_some_and(|open| open.window_id() == window_id));
    if is_current {
        cx.default_global::<MenuState>().open = None;
        crate::taskbar::set_popup_menu_open(false);
        window.remove_window();
    }
}

/// 菜单窗口被系统直接关闭时，GPUI 的关窗观察者仍会调用这里，
/// 释放置顶标志与当前菜单句柄，避免下次失焦/打开时残留旧状态。
fn release_closed_menu(window_id: gpui::WindowId, cx: &mut gpui::App) {
    let is_current = cx
        .try_global::<MenuState>()
        .is_some_and(|state| state.open.is_some_and(|open| open.window_id() == window_id));
    if is_current {
        cx.default_global::<MenuState>().open = None;
        crate::taskbar::set_popup_menu_open(false);
    }
}

fn run_action(action: MenuAction, window: &mut Window, cx: &mut MenuCx<'_>) {
    dismiss(window, cx);
    match action {
        MenuAction::Wave(code) => crate::gpui_main::open_wave_from_menu(&code, cx),
        MenuAction::Settings => crate::gpui_main::open_settings_from_menu(),
        MenuAction::Compare => crate::gpui_main::open_compare_from_menu(cx),
        MenuAction::ShowMain => {
            crate::trace_log("gpui menu: show main");
            crate::taskbar::show_main_window();
        }
        MenuAction::Quit => {
            crate::trace_log("gpui menu: quit");
            cx.quit();
        }
    }
}

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut MenuCx<'_>) -> impl IntoElement {
        if self._activation_sub.is_none() {
            self._activation_sub =
                Some(cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.ever_active = true;
                    } else if this.ever_active {
                        dismiss(window, cx);
                    }
                }));
        }
        if self._closed_sub.is_none() {
            self._closed_sub = Some(cx.on_window_closed(|cx, window_id| {
                release_closed_menu(window_id, cx);
            }));
        }
        if window.is_window_active() {
            self.ever_active = true;
        }
        let card_h = menu_height(&self.entries);
        let mut card = div()
            .id("app-menu-card")
            .flex()
            .flex_col()
            .w(px(MENU_W))
            .h(px(card_h))
            .p(px(MENU_PAD))
            .rounded(px(MENU_RADIUS))
            .bg(rgba((MENU_BG << 8) | 0xF2))
            .border_1()
            .border_color(rgba(MENU_STROKE))
            .font_family(SharedString::from(FONT))
            .text_size(px(13.0))
            .text_color(rgb(theme::TEXT_PRIMARY))
            .shadow(vec![BoxShadow::new(
                px(0.0),
                px(8.0),
                rgba(theme::SHADOW_MENU).into(),
            )
            .blur_radius(px(22.0))]);
        let mut item_index = 0usize;
        for entry in &self.entries {
            match entry {
                MenuEntry::Separator => {
                    card = card.child(
                        div()
                            .flex()
                            .items_center()
                            .w_full()
                            .h(px(SEP_H))
                            .px(px(8.0))
                            .child(div().w_full().h(px(1.0)).bg(rgba(theme::OVERLAY_07))),
                    );
                }
                MenuEntry::Item {
                    label,
                    action,
                    danger,
                } => {
                    let action = action.clone();
                    let danger = *danger;
                    let id = SharedString::from(format!("app-menu-item-{item_index}"));
                    item_index += 1;
                    let item = div()
                        .id(id)
                        .flex()
                        .items_center()
                        .justify_center()
                        .w_full()
                        .h(px(ROW_H))
                        .px(px(12.0))
                        .rounded(px(MENU_RADIUS))
                        .cursor_pointer()
                        .text_size(px(13.0))
                        .text_color(if danger {
                            rgb(theme::DANGER_TEXT)
                        } else {
                            rgb(theme::TEXT_PRIMARY)
                        })
                        .hover(|style| {
                            style.bg(if danger {
                                rgba(theme::DANGER_14)
                            } else {
                                rgba(MENU_HOVER)
                            })
                        });
                    card = card.child(
                        item.on_click(cx.listener(
                            move |_this, _: &gpui::ClickEvent, window, cx| {
                                run_action(action.clone(), window, cx);
                            },
                        ))
                        .child(*label),
                    );
                }
            }
        }
        div()
            .id("app-menu-root")
            .size_full()
            .on_key_down(cx.listener(|_this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    dismiss(window, cx);
                }
            }))
            .child(card)
    }
}

/// 打开共享菜单。anchor 为鼠标的屏幕逻辑坐标；display_id 优先用于确定工作区。
pub(crate) fn open(
    kind: MenuKind,
    anchor: (f32, f32),
    display_id: Option<DisplayId>,
    cx: &mut gpui::App,
) {
    // Keep the native screen point alongside the logical fallback. The popup's
    // final HWND placement uses this captured point to avoid DPI round-trip drift.
    let cursor_physical = crate::taskbar::cursor_position_physical();
    let display = display_id
        .and_then(|id| cx.find_display(id))
        .or_else(|| cx.primary_display());
    let (vx, vy, vw, vh) = match display {
        Some(display) => {
            let bounds = display.visible_bounds();
            (
                bounds.origin.x / px(1.0),
                bounds.origin.y / px(1.0),
                bounds.size.width / px(1.0),
                bounds.size.height / px(1.0),
            )
        }
        None => (0.0, 0.0, 1280.0, 720.0),
    };
    let height = menu_height(&entries(kind.clone()));
    if vw <= 0.0 || vh <= 0.0 {
        return;
    }
    let (x, y) = place_menu(
        (anchor.0, anchor.1),
        (MENU_W, height),
        (vx, vy, vx + vw, vy + vh),
    );
    if let Some(old) = cx.default_global::<MenuState>().open.take() {
        let _ = old.update(cx, |_, window, _| window.remove_window());
    }
    let outer = Bounds::new(point(px(x), px(y)), gpui::size(px(MENU_W), px(height)));
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(outer)),
            titlebar: Some(TitlebarOptions {
                title: Some(POPUP_TITLE.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            display_id,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        move |_window, cx| cx.new(|_| PopupMenu::new(kind)),
    );
    crate::taskbar::set_popup_menu_open(true);
    cx.spawn(async move |cx| match opening.await {
        Ok(handle) => {
            crate::taskbar::pin_popup_menu(cursor_physical);
            let replaced = cx.update(|cx| {
                let state = cx.default_global::<MenuState>();
                let replaced = state.open.replace(handle);
                replaced.is_some()
            });
            if replaced {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        }
        Err(error) => {
            crate::trace_log(&format!("gpui menu open failed: {error}"));
            cx.update(|cx| {
                if cx.default_global::<MenuState>().open.is_none() {
                    crate::taskbar::set_popup_menu_open(false);
                }
            });
        }
    })
    .detach();
}

/// 托盘位于系统通知区，由 Win32 线程上报光标位置；这里换算成 GPUI 逻辑坐标与显示器。
pub(crate) fn cursor_menu_anchor(cx: &gpui::App) -> Option<((f32, f32), Option<DisplayId>)> {
    let (px_x, px_y) = crate::taskbar::cursor_position_physical()?;
    let (display, monitor_x, monitor_y, monitor_w, monitor_h) =
        crate::taskbar::cursor_monitor_rect(px_x, px_y)?;
    let display = cx.find_display(display).or_else(|| cx.primary_display());
    let display = display?;
    let bounds = display.bounds();
    let logical_w = bounds.size.width / px(1.0);
    if logical_w <= 0.0 || monitor_w <= 0 || monitor_h <= 0 {
        return None;
    }
    let scale = logical_w / monitor_w as f32;
    let x = bounds.origin.x / px(1.0) + (px_x - monitor_x) as f32 / scale;
    let y = bounds.origin.y / px(1.0) + (px_y - monitor_y) as f32 / scale;
    Some(((x, y), Some(display.id())))
}

pub(crate) fn tray_menu_anchor(cx: &gpui::App) -> Option<((f32, f32), Option<DisplayId>)> {
    cursor_menu_anchor(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_menu_has_exactly_the_four_requested_actions() {
        assert_eq!(entries(MenuKind::Taskbar).len(), 3);
        assert_eq!(entries(MenuKind::Tray).len(), 4);
        let main = entries(MenuKind::Main {
            code: "sh600519".to_string(),
        });
        assert_eq!(main.len(), 4);
        assert_eq!(
            main,
            vec![
                MenuEntry::Item {
                    label: "波浪",
                    action: MenuAction::Wave("sh600519".to_string()),
                    danger: false
                },
                MenuEntry::Item {
                    label: "指标",
                    action: MenuAction::Compare,
                    danger: false
                },
                MenuEntry::Item {
                    label: "设置",
                    action: MenuAction::Settings,
                    danger: false
                },
                MenuEntry::Item {
                    label: "退出",
                    action: MenuAction::Quit,
                    danger: true
                },
            ]
        );
    }

    /// 菜单与设置窗共用同一套令牌：圆角 8px、card 底、白 10% 描边、8% 悬停。
    #[test]
    fn menu_tokens_match_settings_window_fluent_style() {
        assert_eq!(MENU_RADIUS, 8.0);
        assert_eq!(MENU_BG, 0x26262A);
        assert_eq!(MENU_STROKE, 0xFFFFFF1A);
        assert_eq!(MENU_HOVER, 0xFFFFFF14);
        assert_eq!(ROW_H, 30.0);
        assert_eq!(MENU_W, 136.0);
        assert_eq!(MENU_PAD, 4.0);
    }

    #[test]
    fn every_item_is_short_and_quit_is_the_only_danger_entry() {
        for kind in [
            MenuKind::Taskbar,
            MenuKind::Tray,
            MenuKind::Main {
                code: "sz000001".to_string(),
            },
        ] {
            let list = entries(kind);
            assert!(list.iter().all(|e| match e {
                MenuEntry::Item { label, .. } => (2..=4).contains(&label.chars().count()),
                MenuEntry::Separator => true,
            }));
            assert_eq!(
                list.iter()
                    .filter(|e| matches!(e, MenuEntry::Item { danger: true, .. }))
                    .count(),
                1,
                "每个菜单只有「退出」是危险项"
            );
            assert!(matches!(
                list.last(),
                Some(MenuEntry::Item {
                    action: MenuAction::Quit,
                    ..
                })
            ));
        }
        // 托盘菜单第一项是「显示主界面」；任务栏菜单没有该项。
        assert!(matches!(
            entries(MenuKind::Tray).first(),
            Some(MenuEntry::Item {
                action: MenuAction::ShowMain,
                ..
            })
        ));
        assert!(!entries(MenuKind::Taskbar).iter().any(|e| matches!(
            e,
            MenuEntry::Item {
                action: MenuAction::ShowMain,
                ..
            }
        )));
    }

    #[test]
    fn opens_below_and_flips_above_near_bottom() {
        let (x, y) = place_menu((100.0, 200.0), (208.0, 150.0), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!((x, y), (100.0, 200.0));
        let (_, y) = place_menu((100.0, 1050.0), (208.0, 150.0), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(y, 900.0);
    }

    #[test]
    fn flips_left_on_right_edge_and_clamps_to_work_area() {
        let (x, _) = place_menu((1900.0, 100.0), (208.0, 150.0), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(x, 1692.0);
        let (x, y) = place_menu((-50.0, -50.0), (208.0, 150.0), (0.0, 40.0, 1920.0, 1040.0));
        assert_eq!((x, y), (0.0, 40.0));
        let (x, y) = place_menu((100.0, 100.0), (500.0, 500.0), (0.0, 0.0, 300.0, 250.0));
        assert_eq!((x, y), (0.0, 0.0));
    }
}
