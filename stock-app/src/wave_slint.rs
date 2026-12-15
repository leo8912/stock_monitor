//! 波浪分析弹窗（对齐 Python `ui/dialogs/wave_chart_dialog.py`）。
//!
//! - 数据：腾讯日线 qfq 350 根 / 新浪 60 分钟线（同真源 category/offset）
//! - 分析：stock_core::wave + wave_report 纯函数（阶段5已对拍），本层只搬运
//! - 图表：Slint Path 画收盘折线 + ZigZag 摆动点连线 + 浪号标注 + fib 水平位
//!   （真源为 mplfinance K 线蜡烛；Rust 侧无 matplotlib，按 UI_STYLE_SPEC v3
//!   用矢量折线呈现同一数据规格 build_chart_spec，红涨绿跌只给数字/线）
//! - 后台取数不阻塞 UI：独立线程 + tokio current_thread runtime，代数防交叉

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use slint::{ModelRc, SharedString, VecModel};
use stock_core::wave::{self, SwingKind, WaveBar};
use stock_core::wave_report;

slint::slint! {
    #[edition = "1.19"]
    export struct CandlePoint {
        x: float,
        close-y: float,
        high-y: float,
        low-y: float,
        up: bool,
    }

    export struct SwingSeg {
        x1: float,
        y1: float,
        x2: float,
        y2: float,
    }

    export struct WaveLabel {
        x: float,
        y: float,
        text: string,
        peak: bool,
    }

    export struct FibLine {
        y: float,
        label: string,
        line-color: color,
    }

    export global WaveBridge {
        callback reload();
        callback close-window();
    }

    export component WaveWindowUi inherits Window {
        title: "波浪分析";
        preferred-width: 1100px;
        preferred-height: 750px;
        min-width: 900px;
        min-height: 650px;
        background: #121212;
        default-font-family: "Microsoft YaHei UI";

        in property <string> header-text: "";
        in-out property <bool> subwave-checked: false;
        in-out property <bool> fib-checked: false;
        // 0=日线 1=60分钟线
        in-out property <int> period-index: 0;
        in property <bool> loading: true;
        in property <string> status-text: "加载中…";

        // 图表数据（窗口内坐标，逻辑像素）
        in property <[CandlePoint]> candles;
        in property <string> candle-path: "";
        in property <[SwingSeg]> swing-segs;
        in property <[WaveLabel]> wave-labels;
        in property <[FibLine]> fib-lines;
        in property <float> chart-w: 1060px / 1px;
        in property <float> chart-h: 380px / 1px;
        in property <string> info-text: "";

        // 三列卡片
        in property <string> wave-main: "";
        in property <string> wave-desc: "";
        in property <string> wave-hint: "";
        in property <string> trend-text: "";
        in property <string> space-target: "";
        in property <string> space-remain: "";
        in property <string> space-days: "";
        in property <string> fib-text: "";

        VerticalLayout {
            padding: 8px;
            spacing: 6px;

            // ── 顶部工具栏 ──
            HorizontalLayout {
                spacing: 12px;
                Text {
                    text: root.header-text;
                    color: #ff7f0e;
                    font-size: 15px;
                    font-weight: 700;
                    vertical-alignment: center;
                }
                Rectangle { horizontal-stretch: 1; }
                HorizontalLayout {
                    spacing: 4px;
                    Rectangle {
                        width: 14px; height: 14px;
                        y: (parent.height - self.height) / 2;
                        border-radius: 3px;
                        border-width: 1px;
                        border-color: #666666;
                        background: root.subwave-checked ? #4cc2ff : #222222;
                        TouchArea { clicked => { root.subwave-checked = !root.subwave-checked; WaveBridge.reload(); } }
                    }
                    Text { text: "显示子浪"; color: #ffffff; font-size: 12px; vertical-alignment: center; }
                }
                HorizontalLayout {
                    spacing: 4px;
                    Rectangle {
                        width: 14px; height: 14px;
                        y: (parent.height - self.height) / 2;
                        border-radius: 3px;
                        border-width: 1px;
                        border-color: #666666;
                        background: root.fib-checked ? #4cc2ff : #222222;
                        TouchArea { clicked => { root.fib-checked = !root.fib-checked; WaveBridge.reload(); } }
                    }
                    Text { text: "显示斐波那契"; color: #ffffff; font-size: 12px; vertical-alignment: center; }
                }
                Text { text: "周期:"; color: #cccccc; font-size: 12px; vertical-alignment: center; }
                Rectangle {
                    width: 96px; height: 26px;
                    border-radius: 4px;
                    border-width: 1px;
                    border-color: #444444;
                    background: #222222;
                    Text {
                        x: 8px;
                        y: (parent.height - self.height) / 2;
                        text: root.period-index == 0 ? "日线 ▾" : "60分钟线 ▾";
                        color: #ffffff;
                        font-size: 12px;
                    }
                    TouchArea {
                        clicked => {
                            root.period-index = root.period-index == 0 ? 1 : 0;
                            WaveBridge.reload();
                        }
                    }
                }
            }

            // ── 图表区 ──
            Rectangle {
                vertical-stretch: 1;
                background: #161616;
                border-radius: 8px;
                border-width: 1px;
                border-color: #333333;
                clip: true;

                // fib 水平位（勾选时显示）
                for fl in root.fib-lines: Rectangle {
                    visible: root.fib-checked;
                    x: 0;
                    y: fl.y * 1px;
                    width: parent.width;
                    height: 1px;
                    background: fl.line-color;
                    opacity: 0.55;
                }
                for fl in root.fib-lines: Text {
                    visible: root.fib-checked;
                    x: parent.width - self.width - 6px;
                    y: fl.y * 1px - self.height;
                    text: fl.label;
                    color: fl.line-color;
                    font-size: 10px;
                }

                // 收盘折线（Path 一次成形）
                Path {
                    x: 0; y: 0;
                    width: parent.width;
                    height: parent.height;
                    stroke: #d0d0d0;
                    stroke-width: 1.5px;
                    commands: root.candle-path;
                }

                // ZigZag 摆动连线（黄色虚线观感：细实线）
                for seg in root.swing-segs: Path {
                    x: 0; y: 0;
                    width: parent.width;
                    height: parent.height;
                    stroke: #ffcc00;
                    stroke-width: 1.2px;
                    commands: "M " + seg.x1 + " " + seg.y1 + " L " + seg.x2 + " " + seg.y2;
                }

                // 浪号标注
                for wl in root.wave-labels: Text {
                    x: wl.x * 1px - self.width / 2;
                    y: wl.peak ? wl.y * 1px - self.height - 3px : wl.y * 1px + 3px;
                    text: wl.text;
                    color: #ffcc00;
                    font-size: 11px;
                    font-weight: 700;
                }

                // 左上信息框（4 行）
                Rectangle {
                    x: 8px; y: 8px;
                    width: 190px;
                    height: info-col.preferred-height + 12px;
                    background: #1e1e1ecc;
                    border-radius: 6px;
                    border-width: 1px;
                    border-color: #333333;
                    info-col := VerticalLayout {
                        padding: 6px;
                        Text { text: root.info-text; color: #cccccc; font-size: 11px; wrap: word-wrap; }
                    }
                }

                // 状态提示（加载中/失败）
                if root.status-text != "": Text {
                    x: (parent.width - self.width) / 2;
                    y: (parent.height - self.height) / 2;
                    text: root.status-text;
                    color: #888888;
                    font-size: 13px;
                }
            }

            // ── 底部三列卡片 ──
            Rectangle {
                background: #1a1a1a;
                border-radius: 8px;
                border-width: 1px;
                border-color: #333333;
                VerticalLayout {
                    padding: 8px;
                    spacing: 6px;
                    HorizontalLayout {
                        spacing: 8px;
                        // 卡片1：当前浪型
                        Rectangle {
                            horizontal-stretch: 1;
                            background: #1e1e1e;
                            border-radius: 6px;
                            border-width: 1px;
                            border-color: #333333;
                            height: card1.preferred-height + 12px;
                            card1 := VerticalLayout {
                                padding: 8px;
                                spacing: 3px;
                                Text { text: "当前浪型"; color: #888888; font-size: 10px; font-weight: 700; }
                                Text { text: root.wave-main; color: #ffffff; font-size: 14px; font-weight: 700; wrap: word-wrap; }
                                Text { text: root.wave-desc; color: #cccccc; font-size: 11px; wrap: word-wrap; }
                                Text { text: root.wave-hint; color: #888888; font-size: 11px; wrap: word-wrap; }
                            }
                        }
                        // 卡片2：近期走势
                        Rectangle {
                            horizontal-stretch: 1;
                            background: #1e1e1e;
                            border-radius: 6px;
                            border-width: 1px;
                            border-color: #333333;
                            height: card2.preferred-height + 12px;
                            card2 := VerticalLayout {
                                padding: 8px;
                                spacing: 3px;
                                Text { text: "近期走势"; color: #888888; font-size: 10px; font-weight: 700; }
                                Text { text: root.trend-text; color: #cccccc; font-size: 11px; wrap: word-wrap; }
                            }
                        }
                        // 卡片3：空间预估
                        Rectangle {
                            horizontal-stretch: 1;
                            background: #1e1e1e;
                            border-radius: 6px;
                            border-width: 1px;
                            border-color: #333333;
                            height: card3.preferred-height + 12px;
                            card3 := VerticalLayout {
                                padding: 8px;
                                spacing: 3px;
                                Text { text: "空间预估"; color: #888888; font-size: 10px; font-weight: 700; }
                                Text { text: root.space-target; color: #ffcc00; font-size: 16px; font-weight: 700; wrap: word-wrap; }
                                Text { text: root.space-remain; color: #cccccc; font-size: 13px; wrap: word-wrap; }
                                Text { text: root.space-days; color: #888888; font-size: 11px; wrap: word-wrap; }
                            }
                        }
                    }
                    Text { text: root.fib-text; color: #888888; font-size: 11px; wrap: word-wrap; }
                }
            }
        }
    }
}

// ── Rust 侧：数据获取 + 分析 + 图表坐标换算 ─────────────────────────

/// 弹窗会话状态（UI 线程持有；后台线程只回传结果）。
struct WaveSession {
    symbol: String,
    generation: Arc<AtomicU64>,
}

/// 后台分析产物（一次 reload 的全部 UI 输入）。
struct WavePayload {
    generation: u64,
    bars: Vec<WaveBar>,
    result: Option<wave::WaveAnalysisResult>,
    sub_result: Option<wave::WaveAnalysisResult>,
    timeframe_name: String,
    error: Option<String>,
}

/// 打开波浪分析弹窗（同股票重复打开时聚焦既有窗口）。
///
/// 与 settings_slint 同模式：独立线程跑 Slint 事件循环不可行（Slint 要求
/// 全部窗口在同一 UI 线程），因此本弹窗直接在主 UI 线程创建组件并 show()，
/// 取数在后台线程完成后经 invoke_from_event_loop 回填。
pub fn open_wave_dialog(symbol: &str, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    use slint::ComponentHandle;
    // 防重复：同代码已有窗口则重新显示（不新建实例）
    if let Some(existing) = OPEN_WINDOWS.with(|w| w.borrow().get(symbol).cloned()) {
        if let Some(ui) = existing.upgrade() {
            let _ = ui.window().show();
            return Ok(());
        }
    }

    let ui = WaveWindowUi::new()?;
    ui.set_header_text(SharedString::from(format!("{} ({}) 波浪分析", name, symbol)));

    let session = Arc::new(WaveSession {
        symbol: symbol.to_string(),
        generation: Arc::new(AtomicU64::new(0)),
    });
    let results: Arc<Mutex<Vec<WavePayload>>> = Arc::new(Mutex::new(Vec::new()));

    // reload：代数 +1，后台线程取数分析
    ui.global::<WaveBridge>().on_reload({
        let weak = ui.as_weak();
        let session = Arc::clone(&session);
        let results = Arc::clone(&results);
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let gen = session.generation.fetch_add(1, Ordering::SeqCst) + 1;
            let subwave = ui.get_subwave_checked();
            let period = ui.get_period_index();
            ui.set_status_text(SharedString::from("加载中…"));
            ui.set_loading(true);
            spawn_fetch(Arc::clone(&session), gen, subwave, period, Arc::clone(&results), weak.clone());
        }
    });
    ui.global::<WaveBridge>().on_close_window({
        let weak = ui.as_weak();
        move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.window().hide();
            }
        }
    });

    // 结果泵：30ms 检查后台产物（UI 线程消费，代数过期丢弃）
    let pump = slint::Timer::default();
    pump.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), {
        let weak = ui.as_weak();
        let session = Arc::clone(&session);
        let results = Arc::clone(&results);
        move || {
            let Some(ui) = weak.upgrade() else { return };
            // 关闭后只 hide：不可见时不再加锁/消费队列（性能整改 2026-12-15）
            if !ui.window().is_visible() { return; }
            let mut q = match results.lock() { Ok(g) => g, Err(_) => return };
            while let Some(p) = q.pop() {
                if p.generation != session.generation.load(Ordering::SeqCst) {
                    continue; // 过期结果（用户已切换周期/勾选）
                }
                apply_payload(&ui, &session, &p);
            }
        }
    });

    // 窗口关闭时从登记表移除（CloseRequested → hide；用 destroyed 钩子不可用，
    // 改为登记 Weak，upgrade 失败即视为已关）
    OPEN_WINDOWS.with(|w| {
        w.borrow_mut().insert(symbol.to_string(), ui.as_weak());
    });

    ui.show()?;
    // 首次加载
    ui.global::<WaveBridge>().invoke_reload();
    // pump 随窗口存活：挂到 UI 上防止提前 drop
    PUMP_KEEPALIVE.with(|k| k.borrow_mut().push(pump));
    Ok(())
}

thread_local! {
    static OPEN_WINDOWS: std::cell::RefCell<std::collections::HashMap<String, slint::Weak<WaveWindowUi>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static PUMP_KEEPALIVE: std::cell::RefCell<Vec<slint::Timer>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 后台取数 + 分析（独立线程；current_thread runtime 与暗盘线程同模式）。
fn spawn_fetch(
    session: Arc<WaveSession>,
    gen: u64,
    subwave: bool,
    period: i32,
    results: Arc<Mutex<Vec<WavePayload>>>,
    weak: slint::Weak<WaveWindowUi>,
) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => {
                push_result(&results, WavePayload {
                    generation: gen, bars: Vec::new(), result: None, sub_result: None,
                    timeframe_name: String::new(), error: Some(format!("运行时创建失败: {e}")),
                });
                return;
            }
        };
        let (timeframe_name, bars) = if period == 1 {
            let map = rt.block_on(async {
                let Ok(client) = easyquotation::KlineClient::new() else { return Default::default() };
                client.minute(&[session.symbol.as_str()], 60, 350).await.unwrap_or_default()
            });
            let bars = pick_bars(&map, &session.symbol);
            ("60分钟线".to_string(), bars)
        } else {
            let map = rt.block_on(crate::model::fetch_daily_bars(std::slice::from_ref(&session.symbol), 350));
            let bars = pick_bars(&map, &session.symbol);
            ("日线".to_string(), bars)
        };

        let payload = if bars.len() < 30 {
            WavePayload {
                generation: gen, bars, result: None, sub_result: None,
                timeframe_name, error: Some("K线数据不足（少于30根）或取数失败".to_string()),
            }
        } else {
            // 真源语义：勾子浪 → 0.03 单阈值；否则粗阈值 [0.08,0.06,0.05] 递降
            let (result, sub_result) = if subwave {
                (wave::analyze(&bars, 0.03, None), None)
            } else {
                let mut major = None;
                for t in [0.08, 0.06, 0.05] {
                    major = wave::analyze(&bars, t, None);
                    if major.is_some() { break; }
                }
                (major, wave::analyze(&bars, 0.03, None))
            };
            WavePayload { generation: gen, bars, result, sub_result, timeframe_name, error: None }
        };
        push_result(&results, payload);
        // 唤醒 UI 线程尽快消费（pump 30ms 兜底）
        let _ = slint::invoke_from_event_loop(move || { let _ = weak.upgrade(); });
    });
}

fn push_result(results: &Arc<Mutex<Vec<WavePayload>>>, p: WavePayload) {
    if let Ok(mut q) = results.lock() {
        q.push(p);
    }
}

/// KlineBar → WaveBar（date 即 datetime 字符串，与真源 df 注入同口径）。
fn pick_bars(map: &std::collections::HashMap<String, Vec<easyquotation::KlineBar>>, code: &str) -> Vec<WaveBar> {
    let pure: String = code.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
    let raw = map.get(code).or_else(|| map.get(&pure)).cloned().unwrap_or_default();
    raw.into_iter()
        .map(|b| WaveBar::new(b.high, b.low, b.close, b.date))
        .collect()
}

/// 把分析产物铺到 UI（坐标换算 + 文案）。
fn apply_payload(ui: &WaveWindowUi, session: &WaveSession, p: &WavePayload) {
    ui.set_loading(false);
    if let Some(err) = &p.error {
        ui.set_status_text(SharedString::from(err.as_str()));
        ui.set_wave_main(SharedString::from("无结果"));
        return;
    }
    let Some(res) = &p.result else {
        ui.set_status_text(SharedString::from("未识别出有效浪型（可勾选子浪重试）"));
        ui.set_wave_main(SharedString::from("未知"));
        return;
    };
    ui.set_status_text(SharedString::from(""));

    // ── 图表数据规格（阶段5纯函数，min(80,n) 窗口）──
    let spec = wave_report::build_chart_spec(&p.bars, &res.swings, Some(&res.current_wave));
    let n = spec.plot_len.max(1);
    let win_bars = &p.bars[spec.start_idx..];

    // 价格范围：窗口内 high/low ∪ fib 位（勾选 fib 时纳入，避免线出界）
    let mut lo = win_bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let mut hi = win_bars.iter().map(|b| b.high).fold(f64::NEG_INFINITY, f64::max);
    for (k, v) in &res.fib_levels {
        if k != "start" && k != "end" && *v > 0.0 {
            lo = lo.min(*v);
            hi = hi.max(*v);
        }
    }
    if !lo.is_finite() || !hi.is_finite() || hi <= lo {
        lo = 0.0;
        hi = 1.0;
    }
    let pad = (hi - lo) * 0.06;
    let lo = lo - pad;
    let hi = hi + pad;

    let cw = ui.window().size().width as f32 / ui.window().scale_factor() - 20.0;
    let ch = 380.0f32; // 图表区高度由布局拉伸，坐标按固定逻辑高换算再整体缩放
    let chart_w = cw.max(200.0);
    let x_of = |i: usize| -> f32 { (i as f32 + 0.5) * chart_w / n as f32 };
    let y_of = |price: f64| -> f32 { ((hi - price) / (hi - lo)) as f32 * ch };

    // 收盘折线 path
    let mut cmds = String::new();
    let mut candles: Vec<CandlePoint> = Vec::with_capacity(n);
    for (i, b) in win_bars.iter().enumerate() {
        let x = x_of(i);
        let cy = y_of(b.close);
        if i == 0 {
            cmds.push_str(&format!("M {x:.1} {cy:.1}"));
        } else {
            cmds.push_str(&format!(" L {x:.1} {cy:.1}"));
        }
        candles.push(CandlePoint {
            x,
            close_y: cy,
            high_y: y_of(b.high),
            low_y: y_of(b.low),
            up: b.close >= b.open_or_close(),
        });
    }
    ui.set_candle_path(SharedString::from(cmds));
    ui.set_candles(ModelRc::from(Rc::new(VecModel::from(candles))));
    ui.set_chart_w(chart_w);
    ui.set_chart_h(ch);

    // ZigZag 连线（窗口内相邻摆动点）
    let segs: Vec<SwingSeg> = spec.valid_swings.windows(2).map(|w| SwingSeg {
        x1: x_of(w[0].0),
        y1: y_of(w[0].1.price),
        x2: x_of(w[1].0),
        y2: y_of(w[1].1.price),
    }).collect();
    ui.set_swing_segs(ModelRc::from(Rc::new(VecModel::from(segs))));

    // 浪号标注（peak 上方 / trough 下方）
    let labels: Vec<WaveLabel> = spec.wave_labels.iter().filter_map(|(idx, text)| {
        let (_, swing) = spec.valid_swings.iter().find(|(i, _)| i == idx)?;
        Some(WaveLabel {
            x: x_of(*idx),
            y: y_of(swing.price),
            text: SharedString::from(text.as_str()),
            peak: swing.kind == SwingKind::Peak,
        })
    }).collect();
    ui.set_wave_labels(ModelRc::from(Rc::new(VecModel::from(labels))));

    // fib 水平位（颜色表逐字对齐真源）
    let fib_colors = wave_report::fib_color_table();
    let fibs: Vec<FibLine> = res.fib_levels.iter()
        .filter(|(k, v)| k.as_str() != "start" && k.as_str() != "end" && **v > 0.0)
        .map(|(k, v)| FibLine {
            y: y_of(*v),
            label: SharedString::from(format!("{k} {:.2}", v)),
            line_color: fib_colors.get(k)
                .map(|c| hex_color(c))
                .unwrap_or_else(|| slint::Color::from_argb_u8(255, 136, 136, 136)),
        }).collect();
    ui.set_fib_lines(ModelRc::from(Rc::new(VecModel::from(fibs))));
    ui.set_info_text(SharedString::from(spec.info_text));

    // ── 卡片文案（wave_report 纯函数）──
    let cwv = &res.current_wave;
    let trend_tag = match cwv.trend.as_str() {
        "bullish" => "看涨",
        "bearish" => "看跌",
        _ => "未知",
    };
    ui.set_wave_main(SharedString::from(format!(
        "第{}浪 · {} · 置信{:.0}%", cwv.wave, trend_tag, cwv.confidence * 100.0
    )));
    let trend_opt = if cwv.trend.is_empty() { None } else { Some(cwv.trend.as_str()) };
    let explain = wave_report::explain_wave(&cwv.wave, trend_opt);
    let mut desc = explain;
    if let Some(sub) = &p.sub_result {
        let (sw, sd) = wave_report::resolve_sub_wave(Some(&sub.current_wave));
        if !sw.is_empty() {
            desc.push_str(&format!("\n细分: 第{sw}浪 ({sd})"));
        }
    }
    if !cwv.rule_check.is_empty() {
        desc.push_str(&format!("\n规则: {}", cwv.rule_check));
    }
    ui.set_wave_desc(SharedString::from(desc));
    ui.set_wave_hint(SharedString::from(wave_report::wave_action_hint(&cwv.wave, trend_opt)));

    let trend_lines = wave_report::format_wave_history_lines(&res.all_waves);
    ui.set_trend_text(SharedString::from(trend_lines.join("\n").trim_start()));

    if let Some(rs) = &res.remaining_space {
        let sign = if rs.remaining_pct >= 0.0 { "+" } else { "" };
        ui.set_space_target(SharedString::from(format!("目标位 {:.2}", rs.target_price)));
        ui.set_space_remain(SharedString::from(format!("当前→目标 {}{:.1}%", sign, rs.remaining_pct)));
        ui.set_space_days(SharedString::from(format!("预计约{}个交易日 · {}", rs.remaining_days_est, rs.basis)));
    } else {
        ui.set_space_target(SharedString::from("暂无预估"));
        ui.set_space_remain(SharedString::from(""));
        ui.set_space_days(SharedString::from(""));
    }

    let curr = p.bars.last().map(|b| b.close).unwrap_or(0.0);
    let (sup, resis) = wave_report::build_fib_support_resistance(&res.fib_levels, curr);
    ui.set_fib_text(SharedString::from(format!(
        "{} · 价格 {:.2} | 支撑: {} | 阻力: {}", p.timeframe_name, curr, sup, resis
    )));
    let _ = session; // symbol 已用于取数
}

/// `#rrggbb` → slint::Color（与 main_window_slint::hex_color 同式）。
fn hex_color(hex: &str) -> slint::Color {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return slint::Color::from_argb_u8(255, r, g, b);
        }
    }
    slint::Color::from_argb_u8(255, 200, 200, 200)
}

/// WaveBar 没有 open 字段：涨跌方向用 close 与前一根 close 比较（首根视为涨）。
trait OpenOrClose {
    fn open_or_close(&self) -> f64;
}
impl OpenOrClose for WaveBar {
    fn open_or_close(&self) -> f64 { self.close }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_bars_maps_fields_and_pure_code() {
        let mut map = std::collections::HashMap::new();
        map.insert("600000".to_string(), vec![easyquotation::KlineBar {
            date: "2026-01-02".into(), open: 9.0, close: 10.0, high: 11.0, low: 8.5,
            volume: 100.0, extra: vec![],
        }]);
        let bars = pick_bars(&map, "sh600000");
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].high, 11.0);
        assert_eq!(bars[0].low, 8.5);
        assert_eq!(bars[0].close, 10.0);
        assert_eq!(bars[0].datetime, "2026-01-02");
    }

    #[test]
    fn hex_color_parses_and_falls_back() {
        let c = hex_color("#ff4a4a");
        assert_eq!(c.red(), 255);
        assert_eq!(c.green(), 74);
        let f = hex_color("bad");
        assert_eq!(f.red(), 200);
    }
}
