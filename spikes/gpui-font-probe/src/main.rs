// Independent GPUI Windows font-rendering probe for easyquotation-rs.
// Deliberately self-contained: no stock-app imports or workspace changes.

use gpui::{
    App, AppContext, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, QuitMode, Render,
    SharedString, Styled, TaskExt, TextRenderingMode, TitlebarOptions, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};
use gpui_platform::application;

const FONT_FAMILY: &str = "Microsoft YaHei UI";

// Dark, cool-neutral settings palette. Saturated colours are reserved for
// tiny state indicators and the rising/falling numbers.
const BG: u32 = 0x0E131A;
const SIDEBAR_BG: u32 = 0x101720;
const PANEL_BG: u32 = 0x151E29;
const TILE_BG: u32 = 0x101923;
const ROW_BG: u32 = 0x111923;
const ROW_SELECTED_BG: u32 = 0x192634;
const BORDER: u32 = 0x243142;
const BORDER_SOFT: u32 = 0x1D2938;
const BORDER_SELECTED: u32 = 0x2C4359;
const TEXT: u32 = 0xEAF0F7;
const MUTED: u32 = 0x9AA9BD;
const MUTED_DIM: u32 = 0x7F8FA5;
const ACCENT: u32 = 0x4CC2FF;
const RED: u32 = 0xFF6B78;
const GREEN: u32 = 0x35D39B;
const NEUTRAL: u32 = 0xC8D3E1;

struct AppearanceProbe {
    mode: TextRenderingMode,
    mode_label: &'static str,
}

impl Render for AppearanceProbe {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .font_family(SharedString::new_static(FONT_FAMILY))
            .child(sidebar(self.mode_label))
            .child(div().w(px(1.0)).h_full().flex_none().bg(rgb(BORDER_SOFT)))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .px(px(30.0))
                    .py(px(25.0))
                    .child(header())
                    .child(font_card())
                    .child(market_card()),
            )
    }
}

fn header() -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(rgb(MUTED_DIM))
                .child("设置   /   Windows 桌面"),
        )
        .child(
            div()
                .text_size(px(32.0))
                .line_height(px(42.0))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(TEXT))
                .child("外观"),
        )
        .child(
            div()
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(rgb(MUTED))
                .child("为深色界面选择清晰、耐读的中文字体与字号。"),
        )
}

fn sidebar(mode_label: &'static str) -> impl IntoElement {
    div()
        .w(px(204.0))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .px(px(18.0))
        .py(px(22.0))
        .bg(rgb(SIDEBAR_BG))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .size(px(30.0))
                        .rounded(px(8.0))
                        .bg(rgb(0x163B4D))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(ACCENT))
                        .child("G"),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("GPUI 探针"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(16.0))
                                .text_color(rgb(MUTED_DIM))
                                .child("Windows 字体渲染"),
                        ),
                ),
        )
        .child(div().h(px(26.0)))
        .child(
            div()
                .px(px(10.0))
                .text_size(px(11.5))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child("设置"),
        )
        .child(div().h(px(7.0)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(nav_item("自选股", false))
                .child(nav_item("常规", false))
                .child(nav_item("外观", true))
                .child(nav_item("提醒", false))
                .child(nav_item("关于", false)),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .bg(rgb(0x121B25))
                .border_1()
                .border_color(rgb(BORDER_SOFT))
                .rounded(px(11.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgb(MUTED_DIM))
                        .child("当前渲染"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().size(px(6.0)).rounded(px(99.0)).bg(rgb(ACCENT)))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .line_height(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("DirectWrite"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(rgb(MUTED))
                        .child(mode_label),
                )
                .child(div().h(px(1.0)).w_full().bg(rgb(BORDER_SOFT)))
                .child(
                    div()
                        .font_family(SharedString::new_static("Consolas"))
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgb(MUTED_DIM))
                        .child("GPUI 0.3.0  ·  D3D11"),
                ),
        )
        .child(div().h(px(10.0)))
        .child(
            div()
                .px(px(2.0))
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child("独立探针 · 不连接行情"),
        )
}

fn nav_item(label: &'static str, selected: bool) -> impl IntoElement {
    div()
        .id(label)
        .w_full()
        .h(px(38.0))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .bg(if selected { rgb(0x1A2B3A) } else { rgb(SIDEBAR_BG) })
        .text_size(px(13.5))
        .line_height(px(20.0))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if selected { rgb(TEXT) } else { rgb(MUTED) })
        .child(
            div()
                .w(px(3.0))
                .h(px(16.0))
                .rounded(px(2.0))
                .flex_none()
                .bg(if selected {
                    rgb(ACCENT)
                } else {
                    rgb(SIDEBAR_BG)
                }),
        )
        .child(label)
}

fn font_card() -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(13.0))
        .p(px(18.0))
        .bg(rgb(PANEL_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .text_size(px(15.0))
                                .line_height(px(22.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(TEXT))
                                .child("字体与字重"),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .text_color(rgb(MUTED))
                                .child("Microsoft YaHei UI  ·  DirectWrite"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(99.0))
                        .bg(rgb(0x122A24))
                        .child(div().size(px(6.0)).rounded(px(99.0)).bg(rgb(GREEN)))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(16.0))
                                .text_color(rgb(0x8DE3C0))
                                .child("本地字体"),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(10.0))
                .child(weight_tile("常规 400", "贵州茅台", FontWeight::NORMAL))
                .child(weight_tile("中等 500", "贵州茅台", FontWeight::MEDIUM))
                .child(weight_tile("粗体 700", "贵州茅台", FontWeight::BOLD))
                .child(large_number_tile()),
        )
}

fn weight_tile(label: &'static str, sample: &'static str, weight: FontWeight) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(12.0))
        .py(px(9.0))
        .bg(rgb(TILE_BG))
        .border_1()
        .border_color(rgb(BORDER_SOFT))
        .rounded(px(9.0))
        .child(
            div()
                .text_size(px(11.5))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child(label),
        )
        .child(
            div()
                .text_size(px(18.0))
                .line_height(px(25.0))
                .font_weight(weight)
                .text_color(rgb(TEXT))
                .child(sample),
        )
}

fn large_number_tile() -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(12.0))
        .py(px(9.0))
        .bg(rgb(TILE_BG))
        .border_1()
        .border_color(rgb(BORDER_SOFT))
        .rounded(px(9.0))
        .child(
            div()
                .text_size(px(11.5))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child("大数字 · Bold 700"),
        )
        .child(
            div()
                .text_size(px(24.0))
                .line_height(px(29.0))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(TEXT))
                .child("1,486.20"),
        )
}

fn market_card() -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(18.0))
        .bg(rgb(PANEL_BG))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded(px(14.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child("行情样例"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(rgb(MUTED))
                        .child("红涨绿跌  ·  仅作渲染示意"),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .px(px(12.0))
                .pb(px(2.0))
                .text_size(px(11.5))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child(div().flex_1().child("名称"))
                .child(div().w(px(150.0)).flex().justify_end().child("现价 CNY"))
                .child(div().w(px(100.0)).flex().justify_end().child("涨跌幅")),
        )
        .child(stock_row(
            "贵州茅台", "600519 · 沪市", "1,486.20", "+1.28%", RED, true,
        ))
        .child(stock_row(
            "宁德时代", "300750 · 深市", "246.38", "−0.64%", GREEN, false,
        ))
        .child(stock_row(
            "中国移动", "600941 · 沪市", "107.42", "0.00%", NEUTRAL, false,
        ))
        .child(
            div()
                .pt(px(2.0))
                .text_size(px(11.5))
                .line_height(px(16.0))
                .text_color(rgb(MUTED_DIM))
                .child("原生 GPUI 文本元素绘制 · 样例不是实时行情"),
        )
}

fn stock_row(
    name: &'static str,
    code: &'static str,
    price: &'static str,
    change: &'static str,
    number_color: u32,
    selected: bool,
) -> impl IntoElement {
    div()
        .w_full()
        .h(px(52.0))
        .flex_none()
        .flex()
        .items_center()
        .px(px(12.0))
        .rounded(px(9.0))
        .bg(if selected {
            rgb(ROW_SELECTED_BG)
        } else {
            rgb(ROW_BG)
        })
        .border_1()
        .border_color(if selected {
            rgb(BORDER_SELECTED)
        } else {
            rgb(BORDER_SOFT)
        })
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(0.0))
                .child(
                    div()
                        .text_size(px(16.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(16.0))
                        .text_color(rgb(MUTED_DIM))
                        .child(code),
                ),
        )
        .child(
            div()
                .w(px(150.0))
                .flex()
                .justify_end()
                .text_size(px(20.0))
                .line_height(px(26.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(number_color))
                .child(price),
        )
        .child(
            div()
                .w(px(100.0))
                .flex()
                .justify_end()
                .text_size(px(15.0))
                .line_height(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(number_color))
                .child(change),
        )
}

fn main() {
    let requested = std::env::var("GPUI_PROBE_TEXT_MODE")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let (mode, mode_label) = match requested.as_str() {
        "" | "default" | "platform" => (TextRenderingMode::PlatformDefault, "平台默认抗锯齿"),
        "subpixel" | "cleartype" => (TextRenderingMode::Subpixel, "次像素 ClearType"),
        "grayscale" | "grey" | "gray" => (TextRenderingMode::Grayscale, "灰度抗锯齿"),
        other => {
            eprintln!(
                "[gpui-font-probe] unknown GPUI_PROBE_TEXT_MODE={other:?}; using PlatformDefault"
            );
            (TextRenderingMode::PlatformDefault, "平台默认抗锯齿")
        }
    };

    println!("[gpui-font-probe] mode={requested:?} ({mode_label}); font={FONT_FAMILY}");
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.set_text_rendering_mode(mode);
            let bounds = Bounds::centered(None, size(px(900.0), px(620.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("GPUI 字体探针 — 外观".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |_window, cx| {
                    cx.new(|_| AppearanceProbe {
                        mode,
                        mode_label,
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
