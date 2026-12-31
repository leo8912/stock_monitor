//! 波浪分析 / 指标观察活动弹窗（GPUI 同进程窗口）。
//!
//! 取代独立 Slint 子进程：对话窗口由主 GPUI 应用直接打开，共用唯一事件循环。
//! 后台取数仍在线程中完成，100ms 轮询按 generation 只接收最新请求的结果。

use crate::gpui_theme as theme;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    canvas, div, point, prelude::*, px, rgb, size, App, Bounds, Context, FontWeight, PathBuilder,
    Render, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
use stock_core::wave::{self, WaveBar};
use stock_core::wave_report;

use crate::indicator_lab::{
    is_supported_code, load_choice, save_choice, CAVEAT, HORIZONS, PRESETS,
};

const FONT_UI: &str = theme::FONT_UI;

/// 弹窗内「AI 解读」的显示状态。
enum AiUiState {
    Idle,
    Loading,
    Done(String),
    Failed(String),
}

// ── 公共小构件 ─────────────────────────────────────────────────────────

fn action_button(id: &'static str, label: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(6.0))
        .bg(rgb(theme::SURFACE_MENU))
        .border_1()
        .border_color(rgb(theme::BORDER_BUTTON))
        .text_size(px(12.0))
        .text_color(rgb(theme::TEXT_PRIMARY))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::SURFACE_BUTTON_HOVER)))
        .child(label)
}

fn label(text: impl Into<SharedString>, size: f32, color: u32) -> gpui::Div {
    div()
        .child(text.into())
        .text_size(px(size))
        .text_color(rgb(color))
}

// ── 波浪分析 ───────────────────────────────────────────────────────────

/// 弹窗会话状态（UI 线程持有；后台线程只回传结果）。
struct WaveSession {
    codes: Vec<(String, String)>,
    index: AtomicUsize,
    generation: Arc<AtomicU64>,
}

impl WaveSession {
    fn new(symbol: &str, name: &str, roster: &[(String, String)]) -> Self {
        let mut codes = roster.to_vec();
        let start = match codes.iter().position(|(code, _)| code == symbol) {
            Some(i) => i,
            None => {
                codes.insert(0, (symbol.to_string(), name.to_string()));
                0
            }
        };
        Self {
            codes,
            index: AtomicUsize::new(start),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    fn current(&self) -> (String, String) {
        self.codes
            .get(self.index.load(Ordering::SeqCst))
            .cloned()
            .unwrap_or_default()
    }

    fn step(&self, delta: isize) -> (String, String) {
        let n = self.codes.len();
        if n == 0 {
            return (String::new(), String::new());
        }
        let i = self.index.load(Ordering::SeqCst).min(n - 1);
        let next = (i as isize + delta).rem_euclid(n as isize) as usize;
        self.index.store(next, Ordering::SeqCst);
        self.codes[next].clone()
    }

    fn heading(&self) -> String {
        let (sym, name) = self.current();
        format!("{} ({}) 波浪分析", name, sym)
    }
}

/// 后台分析产物（一次 reload 的全部 UI 输入）。
struct WavePayload {
    generation: u64,
    bars: Vec<WaveBar>,
    result: Option<wave::WaveAnalysisResult>,
    sub_result: Option<wave::WaveAnalysisResult>,
    error: Option<String>,
}

struct WaveChart {
    points: Arc<Vec<(f32, f32)>>,
    info: String,
    width: f32,
    height: f32,
}

struct WaveDialog {
    symbol: String,
    session: Arc<WaveSession>,
    results: Arc<Mutex<Vec<WavePayload>>>,
    heading: String,
    subwave: bool,
    period: usize,
    loading: bool,
    status: String,
    chart: Option<WaveChart>,
    wave_main: String,
    wave_desc: String,
    wave_hint: String,
    trend_text: String,
    ai_evidence: Option<stock_core::ai::WaveAiEvidence>,
    ai_state: AiUiState,
    ai_token: u64,
}

pub(crate) fn open_wave_dialog(
    symbol: &str,
    name: &str,
    roster: &[(String, String)],
    cx: &mut App,
) {
    let session = Arc::new(WaveSession::new(symbol, name, roster));
    let results = Arc::new(Mutex::new(Vec::new()));
    let bounds = Bounds::centered(None, size(px(1120.0), px(780.0)), cx);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("波浪分析".into()),
                appears_transparent: false,
                ..Default::default()
            }),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        },
        move |_window, cx| {
            cx.new(|cx| WaveDialog::new(cx, Arc::clone(&session), Arc::clone(&results)))
        },
    );
    let logged_symbol = symbol.to_string();
    cx.spawn(async move |_| match opening.await {
        Ok(_) => crate::trace_log(&format!("gpui wave dialog: {logged_symbol}")),
        Err(error) => crate::trace_log(&format!("gpui wave dialog open failed: {error}")),
    })
    .detach();
}

impl WaveDialog {
    fn new(
        cx: &mut Context<Self>,
        session: Arc<WaveSession>,
        results: Arc<Mutex<Vec<WavePayload>>>,
    ) -> Self {
        let heading = session.heading();
        let symbol = session.current().0;
        let mut this = Self {
            symbol,
            session,
            results,
            heading,
            subwave: false,
            period: 0,
            loading: true,
            status: "加载中…".into(),
            chart: None,
            wave_main: "加载中…".into(),
            wave_desc: String::new(),
            wave_hint: String::new(),
            trend_text: String::new(),
            ai_evidence: None,
            ai_state: AiUiState::Idle,
            ai_token: 0,
        };
        this.reload(cx);
        this.start_pump(cx);
        this
    }

    fn reload(&mut self, _cx: &mut Context<Self>) {
        let gen = self.session.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.loading = true;
        self.status = "加载中…".into();
        self.chart = None;
        self.wave_main = "加载中…".into();
        self.wave_desc.clear();
        self.wave_hint.clear();
        self.trend_text.clear();
        self.ai_evidence = None;
        self.ai_state = AiUiState::Idle;
        self.ai_token = self.ai_token.wrapping_add(1);
        let symbol = self.session.current().0;
        spawn_wave_fetch(
            symbol,
            gen,
            self.subwave,
            self.period,
            Arc::clone(&self.results),
        );
    }

    fn start_pump(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let batch = match this.update(cx, |this, _cx| {
                this.results
                    .lock()
                    .map(|mut q| q.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default()
            }) {
                Ok(batch) => batch,
                Err(_) => break,
            };
            if batch.is_empty() {
                continue;
            }
            let alive = this
                .update(cx, |this, cx| {
                    let current = this.session.generation.load(Ordering::SeqCst);
                    let mut changed = false;
                    for payload in batch {
                        if payload.generation == current {
                            this.apply_payload(payload);
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (new_sym, _) = self.session.step(delta);
        if new_sym.is_empty() {
            return;
        }
        self.symbol = new_sym;
        self.heading = self.session.heading();
        self.reload(cx);
        cx.notify();
    }

    fn apply_payload(&mut self, p: WavePayload) {
        self.loading = false;
        if let Some(err) = &p.error {
            self.status = err.clone();
            self.wave_main = "无结果".into();
            self.chart = None;
            return;
        }
        let Some(res) = &p.result else {
            self.status = "未识别出有效浪型（可勾选子浪重试）".into();
            self.wave_main = "未知".into();
            self.chart = None;
            return;
        };
        self.status.clear();

        // 图表规格来自阶段5纯函数，窗口取 min(80, n)。
        let spec = wave_report::build_chart_spec(&p.bars, &res.swings, Some(&res.current_wave));
        let n = spec.plot_len.max(1);
        let win_bars = p.bars.get(spec.start_idx..).unwrap_or(&[]);
        let mut lo = win_bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let mut hi = win_bars
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            lo = 0.0;
            hi = 1.0;
        }
        let pad = (hi - lo) * 0.06;
        let lo = lo - pad;
        let hi = hi + pad;
        let chart_w = 1050.0f32;
        let chart_h = 360.0f32;
        let points: Vec<(f32, f32)> = win_bars
            .iter()
            .enumerate()
            .take(n)
            .map(|(i, b)| {
                let x = (i as f32 + 0.5) * chart_w / n as f32;
                let y = ((hi - b.close) / (hi - lo)) as f32 * chart_h;
                (x, y)
            })
            .collect();
        let data_date = p
            .bars
            .last()
            .map(|bar| bar.datetime.as_str())
            .unwrap_or("未知");
        self.chart = Some(WaveChart {
            points: Arc::new(points),
            info: format!(
                "收盘价走势\n数据截至：{}\n波浪阶段见下方；末端判断可能随新数据变化。",
                data_date
            ),
            width: chart_w,
            height: chart_h,
        });

        let cwv = &res.current_wave;
        let trend_tag = match cwv.trend.as_str() {
            "bullish" => "看涨",
            "bearish" => "看跌",
            _ => "未知",
        };
        self.wave_main = format!("识别阶段：第{}浪 · 方向参考：{}", cwv.wave, trend_tag);
        let trend_opt = if cwv.trend.is_empty() {
            None
        } else {
            Some(cwv.trend.as_str())
        };
        let mut desc = wave_report::explain_wave(&cwv.wave, trend_opt);
        if let Some(sub) = &p.sub_result {
            let (sw, sd) = wave_report::resolve_sub_wave(Some(&sub.current_wave));
            if !sw.is_empty() {
                desc.push_str(&format!("\n细分: 第{sw}浪 ({sd})"));
            }
        }
        if !cwv.rule_check.is_empty() {
            desc.push_str(&format!("\n规则: {}", cwv.rule_check));
        }
        self.wave_desc = desc;
        self.wave_hint = "仅供结构观察，不作为买卖建议。".into();
        self.trend_text = wave_report::format_wave_history_lines(&res.all_waves)
            .join("\n")
            .trim_start()
            .to_string();
        let (sym, name) = self.session.current();
        self.ai_evidence = Some(stock_core::ai::wave_ai_evidence(
            &sym,
            &name,
            if self.period == 1 {
                "60分钟"
            } else {
                "日线"
            },
            self.subwave,
            &p.bars,
            res,
            p.sub_result.as_ref(),
        ));
    }

    /// 后台线程调本机模型解读当前弹窗里的波浪识别结果；token 防止切换标的后旧结果落屏。
    fn start_ai(&mut self, cx: &mut Context<Self>) {
        let Some(evidence) = self.ai_evidence.clone() else {
            return;
        };
        if matches!(self.ai_state, AiUiState::Loading) {
            return;
        }
        self.ai_token = self.ai_token.wrapping_add(1);
        let token = self.ai_token;
        self.ai_state = AiUiState::Loading;
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
        std::thread::spawn(move || {
            let out = crate::ai::interpret_wave(&evidence);
            let _ = tx.send(out);
        });
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            match rx.try_recv() {
                Ok(result) => {
                    this.update(cx, |this, cx| {
                        if this.ai_token == token {
                            this.ai_state = match result {
                                Ok(body) => AiUiState::Done(body),
                                Err(err) => AiUiState::Failed(err),
                            };
                            cx.notify();
                        }
                    })
                    .ok();
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    this.update(cx, |this, cx| {
                        if this.ai_token == token {
                            this.ai_state = AiUiState::Failed("AI 解读线程异常结束".into());
                            cx.notify();
                        }
                    })
                    .ok();
                    break;
                }
            }
        })
        .detach();
    }
}

impl Render for WaveDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .w_full()
            .flex_none()
            .child(
                label(self.heading.clone(), 15.0, theme::SIGNAL_WARN)
                    .font_weight(FontWeight::BOLD)
                    .flex_1(),
            )
            .child(
                action_button("wave-prev", "上一只")
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(
                action_button("wave-next", "下一只")
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            );
        let ai_label = if matches!(self.ai_state, AiUiState::Loading) {
            "AI 解读中…"
        } else if self.ai_evidence.is_none() {
            "等待数据…"
        } else {
            "AI 解读"
        };
        toolbar = toolbar.child(
            action_button("wave-ai", ai_label)
                .on_click(cx.listener(|this, _, _, cx| this.start_ai(cx))),
        );
        let sub_on = self.subwave;
        toolbar = toolbar.child(
            div()
                .id("wave-subwave")
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.subwave = !this.subwave;
                    this.reload(cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(14.0))
                        .h(px(14.0))
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(rgb(theme::TEXT_DISABLED))
                        .bg(if sub_on {
                            rgb(theme::ACCENT)
                        } else {
                            rgb(theme::SURFACE_CONTROL_OFF)
                        }),
                )
                .child(label("显示子浪", 12.0, theme::TEXT_BRIGHT)),
        );
        let period_label = if self.period == 0 {
            "日线 ▾"
        } else {
            "60分钟线 ▾"
        };
        toolbar = toolbar
            .child(label("周期:", 12.0, theme::TEXT_ON_DARK))
            .child(
                div()
                    .id("wave-period")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(96.0))
                    .h(px(26.0))
                    .rounded(px(4.0))
                    .bg(rgb(theme::SURFACE_CONTROL_OFF))
                    .border_1()
                    .border_color(rgb(theme::BORDER_FAINT))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(rgb(theme::TEXT_BRIGHT))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.period = if this.period == 0 { 1 } else { 0 };
                        this.reload(cx);
                        cx.notify();
                    }))
                    .child(period_label),
            );

        let mut area = div()
            .relative()
            .flex()
            .w_full()
            .flex_1()
            .min_h(px(360.0))
            .rounded(px(8.0))
            .bg(rgb(theme::BG_CHART))
            .border_1()
            .border_color(rgb(theme::BORDER_PANEL))
            .overflow_hidden();
        if let Some(chart) = &self.chart {
            let points = Arc::clone(&chart.points);
            let cw = chart.width;
            let ch = chart.height;
            area = area
                .child(
                    div().w(px(cw)).h(px(ch)).flex_none().child(
                        canvas(
                            move |_, _, _| {},
                            move |_, _, window, _| {
                                if points.len() < 2 {
                                    return;
                                }
                                let mut builder = PathBuilder::stroke(px(1.5));
                                builder.move_to(point(px(points[0].0), px(points[0].1)));
                                for (x, y) in points.iter().skip(1) {
                                    builder.line_to(point(px(*x), px(*y)));
                                }
                                if let Ok(path) = builder.build() {
                                    window.paint_path(path, rgb(theme::TEXT_AXIS_BRIGHT));
                                }
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(8.0))
                        .left(px(8.0))
                        .w(px(200.0))
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(rgb(theme::BG_WINDOW))
                        .border_1()
                        .border_color(rgb(theme::BORDER_PANEL))
                        .text_size(px(11.0))
                        .text_color(rgb(theme::TEXT_ON_DARK))
                        .flex()
                        .flex_col()
                        .child(chart.info.clone()),
                );
        }
        if !self.status.is_empty() {
            area = area.child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(rgb(theme::TEXT_QUIET))
                    .child(self.status.clone()),
            );
        }

        let wave_card = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .gap(px(3.0))
            .p(px(10.0))
            .rounded(px(6.0))
            .bg(rgb(theme::BG_WINDOW))
            .border_1()
            .border_color(rgb(theme::BORDER_PANEL))
            .child(
                label("波浪阶段（规则识别）", 10.0, theme::TEXT_QUIET)
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                label(self.wave_main.clone(), 14.0, theme::TEXT_BRIGHT)
                    .font_weight(FontWeight::BOLD),
            )
            .child(label(self.wave_desc.clone(), 11.0, theme::TEXT_ON_DARK))
            .child(label(self.wave_hint.clone(), 11.0, theme::TEXT_QUIET));
        let trend_card = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .gap(px(3.0))
            .p(px(10.0))
            .rounded(px(6.0))
            .bg(rgb(theme::BG_WINDOW))
            .border_1()
            .border_color(rgb(theme::BORDER_PANEL))
            .child(label("近期涨跌", 10.0, theme::TEXT_QUIET).font_weight(FontWeight::BOLD))
            .child(label(self.trend_text.clone(), 11.0, theme::TEXT_ON_DARK));

        let ai_card = div()
            .id("wave-ai-card")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .gap(px(3.0))
            .p(px(10.0))
            .rounded(px(6.0))
            .bg(rgb(theme::BG_WINDOW))
            .border_1()
            .border_color(rgb(theme::BORDER_PANEL))
            .max_h(px(170.0))
            .overflow_y_scroll()
            .child(
                label("AI 解读（本机模型）", 10.0, theme::TEXT_QUIET).font_weight(FontWeight::BOLD),
            )
            .child(match &self.ai_state {
                AiUiState::Idle => label(
                    "点击上方「AI 解读」，把当前识别结果交给本机模型解释。",
                    11.0,
                    theme::TEXT_QUIET,
                ),
                AiUiState::Loading => {
                    label("模型思考中，通常需要 10~40 秒…", 11.0, theme::TEXT_ON_DARK)
                }
                AiUiState::Done(body) => label(body.clone(), 11.0, theme::TEXT_ON_DARK),
                AiUiState::Failed(err) => {
                    label(format!("解读失败：{err}"), 11.0, theme::SIGNAL_WARN)
                }
            });

        div()
            .id("wave-root")
            .flex()
            .flex_col()
            .size_full()
            .gap(px(8.0))
            .p(px(14.0))
            .bg(rgb(theme::BG_PLOT))
            .font_family(FONT_UI)
            .text_color(rgb(theme::TEXT_BRIGHT))
            .child(toolbar)
            .child(area)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .w_full()
                    .flex_none()
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(rgb(theme::BG_CODE_DARK))
                    .border_1()
                    .border_color(rgb(theme::BORDER_PANEL))
                    .child(wave_card)
                    .child(trend_card)
                    .child(ai_card),
            )
    }
}

/// 后台取数 + 分析，不阻塞 UI。
fn spawn_wave_fetch(
    symbol: String,
    gen: u64,
    subwave: bool,
    period: usize,
    results: Arc<Mutex<Vec<WavePayload>>>,
) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                push_wave_result(
                    &results,
                    WavePayload {
                        generation: gen,
                        bars: Vec::new(),
                        result: None,
                        sub_result: None,
                        error: Some(format!("运行时创建失败: {e}")),
                    },
                );
                return;
            }
        };
        let bars = if period == 1 {
            let map = rt.block_on(async {
                let Ok(client) = easyquotation::KlineClient::new() else {
                    return Default::default();
                };
                client
                    .minute(&[symbol.as_str()], 60, 350)
                    .await
                    .unwrap_or_default()
            });
            pick_wave_bars(&map, &symbol)
        } else {
            let map = rt.block_on(crate::model::fetch_daily_bars(
                std::slice::from_ref(&symbol),
                350,
            ));
            pick_wave_bars(&map, &symbol)
        };
        let payload = if bars.len() < 30 {
            WavePayload {
                generation: gen,
                bars,
                result: None,
                sub_result: None,
                error: Some("K线数据不足（少于30根）或取数失败".to_string()),
            }
        } else {
            // 真源语义：勾子浪 → 0.03 单阈值；否则粗阈值 [0.08,0.06,0.05] 递降。
            let (result, sub_result) = if subwave {
                (wave::analyze(&bars, 0.03, None), None)
            } else {
                let mut major = None;
                for t in [0.08, 0.06, 0.05] {
                    major = wave::analyze(&bars, t, None);
                    if major.is_some() {
                        break;
                    }
                }
                (major, wave::analyze(&bars, 0.03, None))
            };
            WavePayload {
                generation: gen,
                bars,
                result,
                sub_result,
                error: None,
            }
        };
        push_wave_result(&results, payload);
    });
}

fn push_wave_result(results: &Arc<Mutex<Vec<WavePayload>>>, p: WavePayload) {
    if let Ok(mut q) = results.lock() {
        q.push(p);
    }
}

/// KlineBar → WaveBar（date 即 datetime 字符串，与真源 df 注入同口径）。
fn pick_wave_bars(map: &HashMap<String, Vec<easyquotation::KlineBar>>, code: &str) -> Vec<WaveBar> {
    let pure: String = code
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let raw = map
        .get(code)
        .or_else(|| map.get(&pure))
        .cloned()
        .unwrap_or_default();
    raw.into_iter()
        .map(|b| WaveBar::new(b.high, b.low, b.close, b.date))
        .collect()
}

// ── 指标观察（单股历史复盘） ───────────────────────────────────────────

#[derive(Clone, Copy)]
pub(crate) struct UiState {
    pub index: usize,
    pub preset: usize,
    pub horizon: usize,
}

struct CompareSession {
    codes: Vec<(String, String)>,
    generation: Arc<AtomicU64>,
}

struct ReviewRow {
    title: String,
    detail: String,
    outcome: String,
    result: String,
    result_color: u32,
}

struct ComparePayload {
    generation: u64,
    heading: String,
    data_line: String,
    metrics: String,
    regime_line: String,
    rule_label: String,
    horizon_label: String,
    review_summary: String,
    caveat: String,
    empty_text: String,
    rows: Vec<ReviewRow>,
    ai_evidence: Option<stock_core::ai::IndicatorAiEvidence>,
}

impl ComparePayload {
    fn blank() -> Self {
        Self {
            generation: 0,
            heading: String::new(),
            data_line: String::new(),
            metrics: String::new(),
            regime_line: String::new(),
            rule_label: String::new(),
            horizon_label: String::new(),
            review_summary: String::new(),
            caveat: String::new(),
            empty_text: String::new(),
            rows: Vec::new(),
            ai_evidence: None,
        }
    }
}

struct CompareDialog {
    session: Arc<CompareSession>,
    state: Arc<Mutex<UiState>>,
    results: Arc<Mutex<Vec<ComparePayload>>>,
    view: ComparePayload,
    ai_state: AiUiState,
    ai_token: u64,
}

pub(crate) fn open_compare_dialog(codes: &[(String, String)], cx: &mut App) {
    let session = Arc::new(CompareSession {
        codes: codes.to_vec(),
        generation: Arc::new(AtomicU64::new(0)),
    });
    let saved = load_choice();
    // 自选股里常有指数：直接定位到第一只可观察的 A 股。
    let initial_index = codes
        .iter()
        .position(|(code, _)| is_supported_code(code))
        .unwrap_or(0);
    let state = Arc::new(Mutex::new(UiState {
        index: initial_index,
        preset: saved.preset,
        horizon: saved.horizon,
    }));
    let results = Arc::new(Mutex::new(Vec::new()));
    let bounds = Bounds::centered(None, size(px(1120.0), px(780.0)), cx);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("指标观察 · 单股历史复盘".into()),
                appears_transparent: false,
                ..Default::default()
            }),
            window_background: WindowBackgroundAppearance::Opaque,
            window_min_size: Some(size(px(880.0), px(620.0))),
            ..Default::default()
        },
        move |_window, cx| {
            cx.new(|cx| {
                CompareDialog::new(
                    cx,
                    Arc::clone(&session),
                    Arc::clone(&state),
                    Arc::clone(&results),
                )
            })
        },
    );
    let row_count = codes.len();
    cx.spawn(async move |_| match opening.await {
        Ok(_) => crate::trace_log(&format!("gpui compare dialog: {row_count} rows")),
        Err(error) => crate::trace_log(&format!("gpui compare dialog open failed: {error}")),
    })
    .detach();
}

impl CompareDialog {
    fn new(
        cx: &mut Context<Self>,
        session: Arc<CompareSession>,
        state: Arc<Mutex<UiState>>,
        results: Arc<Mutex<Vec<ComparePayload>>>,
    ) -> Self {
        let empty = session.codes.is_empty();
        let mut view = ComparePayload::blank();
        if empty {
            view.heading = "指标观察".into();
            view.data_line = "自选股为空，请先在设置中添加股票。".into();
            view.empty_text = "没有可分析的标的。".into();
        }
        let mut this = Self {
            session,
            state,
            results,
            view,
            ai_state: AiUiState::Idle,
            ai_token: 0,
        };
        if !empty {
            this.request_fetch(cx);
            this.start_pump(cx);
        }
        this
    }

    fn request_fetch(&mut self, _cx: &mut Context<Self>) {
        if self.session.codes.is_empty() {
            return;
        }
        let Ok(snapshot) = self.state.lock().map(|s| *s) else {
            return;
        };
        let gen = self.session.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.ai_state = AiUiState::Idle;
        self.ai_token = self.ai_token.wrapping_add(1);
        self.view.empty_text = "正在获取日线并计算…".into();
        self.view.metrics = "计算中…".into();
        self.view.review_summary = "正在重放历史，只使用当时已确认的摆点。".into();
        self.view.rows.clear();
        self.view.ai_evidence = None;
        spawn_compare_fetch(
            Arc::clone(&self.session),
            snapshot,
            gen,
            Arc::clone(&self.results),
        );
    }

    fn start_pump(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let batch = match this.update(cx, |this, _cx| {
                this.results
                    .lock()
                    .map(|mut q| q.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default()
            }) {
                Ok(batch) => batch,
                Err(_) => break,
            };
            if batch.is_empty() {
                continue;
            }
            let alive = this
                .update(cx, |this, cx| {
                    let current = this.session.generation.load(Ordering::SeqCst);
                    let mut changed = false;
                    for payload in batch {
                        if payload.generation == current {
                            this.view = payload;
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }

    fn previous(&mut self, cx: &mut Context<Self>) {
        let len = self.session.codes.len();
        if let Ok(mut state) = self.state.lock() {
            if len > 0 {
                state.index = (state.index + len - 1) % len;
            }
        }
        self.request_fetch(cx);
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        let len = self.session.codes.len();
        if let Ok(mut state) = self.state.lock() {
            if len > 0 {
                state.index = (state.index + 1) % len;
            }
        }
        self.request_fetch(cx);
        cx.notify();
    }

    fn cycle_rule(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut state) = self.state.lock() {
            state.preset = (state.preset + 1) % PRESETS.len();
            save_choice(state.preset, state.horizon);
        }
        self.request_fetch(cx);
        cx.notify();
    }

    fn cycle_horizon(&mut self, cx: &mut Context<Self>) {
        if let Ok(mut state) = self.state.lock() {
            state.horizon = (state.horizon + 1) % HORIZONS.len();
            save_choice(state.preset, state.horizon);
        }
        self.request_fetch(cx);
        cx.notify();
    }

    /// 后台线程调本机模型解读当前指标观察结果；token 防止切换标的/规则后旧结果落屏。
    fn start_ai(&mut self, cx: &mut Context<Self>) {
        let Some(evidence) = self.view.ai_evidence.clone() else {
            return;
        };
        if matches!(self.ai_state, AiUiState::Loading) {
            return;
        }
        self.ai_token = self.ai_token.wrapping_add(1);
        let token = self.ai_token;
        self.ai_state = AiUiState::Loading;
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
        std::thread::spawn(move || {
            let out = crate::ai::interpret_indicator(&evidence);
            let _ = tx.send(out);
        });
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            match rx.try_recv() {
                Ok(result) => {
                    this.update(cx, |this, cx| {
                        if this.ai_token == token {
                            this.ai_state = match result {
                                Ok(body) => AiUiState::Done(body),
                                Err(err) => AiUiState::Failed(err),
                            };
                            cx.notify();
                        }
                    })
                    .ok();
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    this.update(cx, |this, cx| {
                        if this.ai_token == token {
                            this.ai_state = AiUiState::Failed("AI 解读线程异常结束".into());
                            cx.notify();
                        }
                    })
                    .ok();
                    break;
                }
            }
        })
        .detach();
    }
}

impl Render for CompareDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ai_label = if matches!(self.ai_state, AiUiState::Loading) {
            "AI 解读中…"
        } else if self.view.ai_evidence.is_none() {
            "等待数据…"
        } else {
            "AI 解读"
        };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .flex_none()
            .child(
                label(self.view.heading.clone(), 20.0, theme::TEXT_STRONG)
                    .font_weight(FontWeight::BOLD)
                    .flex_1(),
            )
            .child(
                action_button("compare-prev", "上一只")
                    .on_click(cx.listener(|this, _, _, cx| this.previous(cx))),
            )
            .child(
                action_button("compare-next", "下一只")
                    .on_click(cx.listener(|this, _, _, cx| this.next(cx))),
            )
            .child(
                action_button("compare-reload", "重新计算").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.request_fetch(cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                action_button("compare-ai", ai_label)
                    .on_click(cx.listener(|this, _, _, cx| this.start_ai(cx))),
            )
            .child(
                action_button("compare-close", "关闭")
                    .on_click(cx.listener(|_, _, window, _| window.remove_window())),
            );

        let summary = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(rgb(theme::SURFACE_MENU))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        action_button("compare-rule", "切换规则")
                            .on_click(cx.listener(|this, _, _, cx| this.cycle_rule(cx))),
                    )
                    .child(label(self.view.rule_label.clone(), 13.0, theme::TEXT_PRIMARY).flex_1())
                    .child(
                        action_button("compare-horizon", "切换持有期")
                            .on_click(cx.listener(|this, _, _, cx| this.cycle_horizon(cx))),
                    )
                    .child(label(
                        self.view.horizon_label.clone(),
                        13.0,
                        theme::TEXT_PRIMARY,
                    )),
            )
            .child(label(self.view.metrics.clone(), 14.0, theme::TEXT_PRIMARY))
            .child(label(
                self.view.regime_line.clone(),
                12.0,
                theme::ACCENT_SOFT,
            ));

        let review_head = div()
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .gap(px(6.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(rgb(theme::SURFACE_NOTICE))
            .child(
                label("历史事件复盘（不是策略回测）", 14.0, theme::TEXT_STRONG)
                    .font_weight(FontWeight::BOLD),
            )
            .child(label(
                self.view.review_summary.clone(),
                13.0,
                theme::TEXT_BODY,
            ))
            .child(label(self.view.caveat.clone(), 11.0, theme::TEXT_TERTIARY));

        let ai_card = div()
            .id("compare-ai-card")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .gap(px(4.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .bg(rgb(theme::SURFACE_MENU))
            .max_h(px(160.0))
            .overflow_y_scroll()
            .child(
                label("AI 解读（本机模型）", 11.0, theme::TEXT_QUIET).font_weight(FontWeight::BOLD),
            )
            .child(match &self.ai_state {
                AiUiState::Idle => label(
                    "点击上方「AI 解读」，把当前指标、规则与历史复盘统计交给本机模型解释。",
                    12.0,
                    theme::TEXT_SECONDARY,
                ),
                AiUiState::Loading => {
                    label("模型思考中，通常需要 10~40 秒…", 12.0, theme::TEXT_PRIMARY)
                }
                AiUiState::Done(body) => label(body.clone(), 12.0, theme::TEXT_BODY),
                AiUiState::Failed(err) => {
                    label(format!("解读失败：{err}"), 12.0, theme::SIGNAL_WARN)
                }
            });

        let mut rows = div()
            .id("compare-rows")
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(6.0))
            .overflow_y_scroll();
        for row in &self.view.rows {
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .flex_none()
                    .gap(px(2.0))
                    .p(px(8.0))
                    .rounded(px(8.0))
                    .bg(rgb(theme::BG_WINDOW))
                    .border_1()
                    .border_color(rgb(theme::BORDER_CARD))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(label(row.title.clone(), 12.0, theme::TEXT_STRONG).flex_1())
                            .child(label(row.result.clone(), 12.0, row.result_color)),
                    )
                    .child(label(row.detail.clone(), 11.0, theme::TEXT_SECONDARY))
                    .child(label(row.outcome.clone(), 11.0, theme::TEXT_SECONDARY)),
            );
        }

        div()
            .id("compare-root")
            .flex()
            .flex_col()
            .size_full()
            .gap(px(9.0))
            .p(px(18.0))
            .bg(rgb(theme::BG_PLOT))
            .font_family(FONT_UI)
            .text_color(rgb(theme::TEXT_PRIMARY))
            .child(header)
            .child(label(
                self.view.data_line.clone(),
                12.0,
                theme::TEXT_SECONDARY,
            ))
            .child(summary)
            .child(review_head)
            .child(ai_card)
            .child(label(
                self.view.empty_text.clone(),
                12.0,
                theme::TEXT_SECONDARY,
            ))
            .child(rows)
    }
}

/// 后台取日线、指标与历史复盘事件；只回传 ComparePayload，不接触 UI。
fn spawn_compare_fetch(
    session: Arc<CompareSession>,
    snapshot: UiState,
    gen: u64,
    results: Arc<Mutex<Vec<ComparePayload>>>,
) {
    std::thread::spawn(move || {
        let (code, name) = match session.codes.get(snapshot.index) {
            Some(v) => v.clone(),
            None => return,
        };
        let preset = &PRESETS[snapshot.preset];
        let rules = preset.rules;
        let horizon = HORIZONS[snapshot.horizon];
        let version = rules.version();
        let rule_label = format!("规则：{}（{}）", preset.name, preset.note);
        let horizon_label = format!("持有期：{horizon} 根日线");
        if !is_supported_code(&code) {
            push_compare_result(
                &results,
                ComparePayload {
                    generation: gen,
                    heading: format!("{name}  {code}"),
                    data_line: "仅支持 A 股日线；该标的未纳入本次指标观察。".into(),
                    metrics: "没有可用的指标数据。".into(),
                    regime_line: String::new(),
                    rule_label,
                    horizon_label,
                    review_summary: "该标的不在规则适用范围内，无事件统计。".into(),
                    caveat: CAVEAT.into(),
                    empty_text: "请用上方左右按钮切换到 A 股自选股。".into(),
                    rows: vec![],
                    ai_evidence: None,
                },
            );
            return;
        }
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            push_compare_result(
                &results,
                ComparePayload {
                    generation: gen,
                    heading: format!("{name}  {code}"),
                    data_line: "运行时初始化失败。".into(),
                    metrics: String::new(),
                    regime_line: String::new(),
                    rule_label,
                    horizon_label,
                    review_summary: "未计算。".into(),
                    caveat: CAVEAT.into(),
                    empty_text: String::new(),
                    rows: vec![],
                    ai_evidence: None,
                },
            );
            return;
        };
        // KlineClient 以六位纯代码为键；基准与个股分开取，避免 sz000001 与 sh000001 互相覆盖。
        let pure = |c: &str| {
            c.chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        };
        let stock_map = rt.block_on(crate::model::fetch_daily_bars(
            std::slice::from_ref(&code),
            350,
        ));
        let raw = stock_map
            .get(&pure(&code))
            .or_else(|| stock_map.get(&code))
            .cloned()
            .unwrap_or_default();
        let bars = stock_core::quant_review::completed_daily_bars(&raw).to_vec();
        let bench_raw = rt.block_on(crate::model::fetch_index_daily_bars(350));
        let benchmark = stock_core::quant_review::completed_daily_bars(&bench_raw).to_vec();
        let _ = stock_core::indicator_journal::IndicatorJournal::open(
            crate::config::data_dir().join("indicator_lab.sqlite"),
        )
        .map(|j| {
            let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            j.record_rule_version(
                &version,
                &serde_json::to_string(&rules).unwrap_or_default(),
                &now,
            )
        });
        let minimum = (rules.pivot_span * 2 + rules.atr_period + 2).max(40);
        let metrics: String;
        let regime_line: String;
        let review_summary: String;
        let empty_text: String;
        let mut rows = Vec::new();
        let mut ai_evidence: Option<stock_core::ai::IndicatorAiEvidence> = None;
        if bars.len() < minimum {
            regime_line = String::new();
            metrics = if bars.is_empty() {
                "未取得日线数据：接口可能暂不可用或该代码无日线。".into()
            } else {
                format!(
                    "样本不足：仅有 {} 根已收盘日线，至少需要 {} 根；不计算背离事件。",
                    bars.len(),
                    minimum
                )
            };
            review_summary = "没有足够数据，不显示胜率或收益。".into();
            empty_text = "未计算。".into();
        } else {
            use stock_core::indicator_lab::{
                atr_wilder, pending_candidate, review_events, rsi_wilder, DivergenceKind,
            };
            let closes = bars.iter().map(|b| b.close).collect::<Vec<_>>();
            let last = closes[closes.len() - 1];
            let prev = closes[closes.len() - 2];
            let change = if prev != 0.0 {
                (last / prev - 1.0) * 100.0
            } else {
                0.0
            };
            let hist = stock_core::macd::macd_histogram(&closes);
            let rsi = rsi_wilder(&closes, 14);
            let atr = atr_wilder(&bars, 14).last().copied().flatten();
            metrics = format!(
                "收盘 {last:.2}  {change:+.2}%    RSI(14) {}    ATR(14) {}    MACD柱 {}",
                rsi.map_or("—".into(), |v| format!("{v:.1}")),
                atr.map_or("—".into(), |v| format!("{v:.2}")),
                hist.last()
                    .copied()
                    .flatten()
                    .map_or("—".into(), |v| format!("{v:+.4}"))
            );
            regime_line = match pending_candidate(&bars, &rules) {
                Some(DivergenceKind::Bottom) => "观察：出现底背离雏形。第二个低点尚未确认（仍可能变化），不计入历史事件、不发送提醒。".into(),
                Some(DivergenceKind::Top) => "观察：出现顶背离雏形。第二个高点尚未确认（仍可能变化），不计入历史事件、不发送提醒。".into(),
                None => "当前没有等待确认的背离雏形；只显示已确认事件，不把雏形当成信号。".into(),
            };
            let report = review_events(&bars, &benchmark, horizon, &rules);
            ai_evidence = Some(stock_core::ai::indicator_ai_evidence(
                stock_core::ai::IndicatorAiInput {
                    code: &code,
                    name: &name,
                    data_as_of: bars.last().map_or("", |b| b.date.as_str()),
                    bar_count: bars.len(),
                    close: last,
                    change_pct: change,
                    rsi14: rsi,
                    atr14: atr,
                    macd_hist: hist.last().copied().flatten(),
                    rule_name: preset.name,
                    rule_note: preset.note,
                    rule_version: &version,
                    horizon_days: horizon,
                    pending: pending_candidate(&bars, &rules),
                },
                &report,
            ));
            let fmt = |v: Option<f64>| v.map_or("—".into(), |x| format!("{x:+.2}%"));
            let bench_count = report
                .events
                .iter()
                .filter(|e| e.benchmark_return_pct.is_some())
                .count();
            let warning = if report.evaluated < 20 {
                format!(
                    "样本不足（已结算 {} 笔，少于20笔），下列数字只描述本次样本，不能证明规律。",
                    report.evaluated
                )
            } else {
                "样本仍为同一段历史，可能受市场状态和多重比较影响，需要独立样本外验证。".into()
            };
            review_summary = format!(
                "事件 {} 个：已结算 {}，等待后续数据 {}。扣费后为正 {} 笔；胜率 {}。\n扣费后平均 {}，中位数 {}；同期上证指数平均 {}（匹配 {} 笔），扣费后超额平均 {}。\n持有期内最大不利 {}、最大有利 {}（逐笔极值，不是止盈止损结果）。\n{}",
                report.events.len(),
                report.evaluated,
                report.pending,
                report.wins,
                report.win_rate_pct.map_or("—".into(), |v| format!("{v:.1}%")),
                fmt(report.mean_net_pct),
                fmt(report.median_net_pct),
                fmt(report.mean_benchmark_pct),
                bench_count,
                fmt(report.mean_excess_pct),
                fmt(report.worst_adverse_pct),
                fmt(report.best_favourable_pct),
                warning
            );
            if report.events.is_empty() {
                empty_text =
                    "当前历史区间没有已确认的背离事件。没有触发样本不等于指标有效或无效。".into();
            } else {
                empty_text = format!("以下列出最近 {} 个事件（共 {} 个）。早期事件只有快照末尾的已收盘日线，不代表完整上市历史。", report.events.len().min(8), report.events.len());
            }
            for e in report.events.iter().rev().take(8) {
                let s = &e.signal;
                let title = format!(
                    "{}｜确认日 {}｜{}",
                    s.kind.label(),
                    s.signal_date,
                    if e.evaluated() {
                        "已结算"
                    } else {
                        "等待后续数据"
                    }
                );
                let detail = format!(
                    "摆点 {}（{:.2}）→ {}（{:.2}）；MACD柱 {:+.4} → {:+.4}；两摆点相隔 {} 根日线",
                    s.first_date,
                    s.price1,
                    s.second_date,
                    s.price2,
                    s.hist1,
                    s.hist2,
                    s.second_index - s.first_index
                );
                let (outcome, result, color) = match (
                    e.evaluated(),
                    e.entry_date.as_ref(),
                    e.entry_price,
                    e.exit_date.as_ref(),
                    e.exit_price,
                    e.net_return_pct,
                ) {
                    (true, Some(ed), Some(ep), Some(xd), Some(xp), Some(net)) => {
                        let raw = format!(
                            "下一日 {ed} 开盘 {ep:.2} → {xd} 收盘 {xp:.2}；最大不利 {}，最大有利 {}",
                            e.max_adverse_pct.map_or("—".into(), |x| format!("{x:+.2}%")),
                            e.max_favourable_pct.map_or("—".into(), |x| format!("{x:+.2}%"))
                        );
                        let result = match (e.benchmark_return_pct, e.excess_pct) {
                            (Some(b), Some(x)) => {
                                format!("扣费 {net:+.2}%｜基准 {b:+.2}%｜超额 {x:+.2}%")
                            }
                            _ => format!("扣费 {net:+.2}%｜基准数据未匹配"),
                        };
                        let color = if net > 0.0 {
                            theme::SIGNAL_BAD
                        } else if net < 0.0 {
                            theme::SIGNAL_GOOD
                        } else {
                            theme::TEXT_ON_DARK
                        };
                        (raw, result, color)
                    }
                    _ => (
                        "尚未走到退出日，等待后续已收盘日线；不进入统计。".into(),
                        "待观察".into(),
                        theme::TEXT_SECONDARY,
                    ),
                };
                rows.push(ReviewRow {
                    title,
                    detail,
                    outcome,
                    result,
                    result_color: color,
                });
            }
        }
        let data_line = format!(
            "日线截至 {}｜当前收盘与指标均来自这根已完成日线｜规则版本 {}｜仅做历史事件统计",
            bars.last().map_or("未知".into(), |b| b.date.clone()),
            version
        );
        push_compare_result(
            &results,
            ComparePayload {
                generation: gen,
                heading: format!("{name}  {code}"),
                data_line,
                metrics,
                regime_line,
                rule_label,
                horizon_label,
                review_summary,
                caveat: CAVEAT.into(),
                empty_text,
                rows,
                ai_evidence,
            },
        );
    });
}

fn push_compare_result(results: &Arc<Mutex<Vec<ComparePayload>>>, p: ComparePayload) {
    if let Ok(mut q) = results.lock() {
        q.push(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_wave_bars_maps_fields_and_pure_code() {
        let mut map = HashMap::new();
        map.insert(
            "600000".to_string(),
            vec![easyquotation::KlineBar {
                date: "2026-01-02".into(),
                open: 9.0,
                close: 10.0,
                high: 11.0,
                low: 8.5,
                volume: 100.0,
                extra: vec![],
            }],
        );
        let bars = pick_wave_bars(&map, "sh600000");
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].high, 11.0);
        assert_eq!(bars[0].low, 8.5);
        assert_eq!(bars[0].close, 10.0);
        assert_eq!(bars[0].datetime, "2026-01-02");
    }
}
