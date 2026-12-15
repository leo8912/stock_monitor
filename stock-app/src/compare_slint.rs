//! 股票技术指标对比弹窗（方案B / Slint）。
//! 对齐 Python 真源 stock_comparison_dialog.py：7 列（股票/当前价/涨跌幅/RSI/趋势/信号/强度）。
//! 真源该 dialog 无主界面入口（仅测试引用），Rust 侧接右键菜单「对比…」使其可达。

slint::slint! {
    import { Button } from "std-widgets.slint";

    struct CompareRow {
        name: string, price: string, change: string, rsi: string,
        trend: string, signal: string, strength: string,
        change-color: color, rsi-color: color, trend-color: color,
    }
    export global CompareBridge {
        callback close-window();
    }
    export component CompareWindow inherits Window {
        title: "股票技术指标对比";
        preferred-width: 1000px;
        preferred-height: 600px;
        min-width: 800px;
        min-height: 500px;
        default-font-family: "Microsoft YaHei";
        in property <[CompareRow]> rows: [];
        in property <string> status-text: "";
        VerticalLayout {
            padding: 16px;
            spacing: 10px;
            Text {
                text: "📊 股票技术指标对比";
                font-size: 18px; font-weight: 700; color: #ffcc00;
            }
            Text { text: root.status-text; font-size: 12px; color: #cccccc; }
            Rectangle {
                background: #2a2a2a; border-radius: 4px;
                HorizontalLayout {
                    padding: 8px; spacing: 4px;
                    Text { text: "股票"; width: 180px; color: #ffffff; font-weight: 700; }
                    Text { text: "当前价"; width: 90px; color: #ffffff; font-weight: 700; }
                    Text { text: "涨跌幅"; width: 90px; color: #ffffff; font-weight: 700; }
                    Text { text: "RSI"; width: 70px; color: #ffffff; font-weight: 700; }
                    Text { text: "趋势"; width: 100px; color: #ffffff; font-weight: 700; }
                    Text { text: "信号"; horizontal-stretch: 1; color: #ffffff; font-weight: 700; }
                    Text { text: "强度"; width: 140px; color: #ffffff; font-weight: 700; }
                }
            }
            Flickable {
                content-height: Math.max(40px, root.rows.length * 44px);
                VerticalLayout {
                    alignment: start;
                    for r in root.rows: Rectangle {
                        height: 44px;
                        background: #1e1e1e;
                        border-width: 1px; border-color: #333333;
                        HorizontalLayout {
                            padding: 8px; spacing: 4px; alignment: center;
                            Text { text: r.name; width: 180px; color: #ffffff; wrap: word-wrap; }
                            Text { text: r.price; width: 90px; color: #ffffff; }
                            Text { text: r.change; width: 90px; color: r.change-color; }
                            Text { text: r.rsi; width: 70px; color: r.rsi-color; }
                            Text { text: r.trend; width: 100px; color: r.trend-color; }
                            Text { text: r.signal; horizontal-stretch: 1; color: #cccccc; wrap: word-wrap; }
                            Text { text: r.strength; width: 140px; color: #cccccc; }
                        }
                    }
                }
            }
            HorizontalLayout {
                alignment: end;
                Button {
                    text: "关闭";
                    clicked => { CompareBridge.close-window(); }
                }
            }
        }
    }
}

use slint::ComponentHandle as _;
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex};

struct CompareSession { codes: Vec<(String, String)>, generation: Arc<AtomicU64> }

struct ComparePayload { generation: u64, rows: Vec<CompareRow>, error: Option<String> }

thread_local! {
    static KEEPALIVE: std::cell::RefCell<Vec<slint::Timer>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn open_compare_dialog(codes: &[(String, String)]) -> Result<(), Box<dyn std::error::Error>> {
    let ui = CompareWindow::new()?;
    let session = Arc::new(CompareSession {
        codes: codes.to_vec(), generation: Arc::new(AtomicU64::new(0)),
    });
    let results: Arc<Mutex<Vec<ComparePayload>>> = Arc::new(Mutex::new(Vec::new()));
    if codes.is_empty() {
        ui.set_status_text(slint::SharedString::from("当前无可对比的自选股"));
    }
    ui.global::<CompareBridge>().on_close_window({
        let weak = ui.as_weak();
        move || { if let Some(u) = weak.upgrade() { let _ = u.window().hide(); } }
    });
    let pump = slint::Timer::default();
    pump.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(100), {
        let weak = ui.as_weak();
        let gen = Arc::clone(&session.generation);
        let results = Arc::clone(&results);
        move || {
            let Some(u) = weak.upgrade() else { return };
            // 关闭后只 hide：不可见时不再加锁/消费队列（性能整改 2026-12-15）
            if !u.window().is_visible() { return; }
            let mut q = match results.lock() { Ok(g) => g, Err(_) => return };
            while let Some(p) = q.pop() {
                if p.generation != gen.load(Ordering::SeqCst) { continue }
                if let Some(e) = &p.error {
                    u.set_status_text(slint::SharedString::from(e.clone()));
                } else {
                    u.set_rows(slint::ModelRc::new(slint::VecModel::from(p.rows)));
                    u.set_status_text(slint::SharedString::from(""));
                }
            }
        }
    });
    ui.show()?;
    let g = session.generation.fetch_add(1, Ordering::SeqCst) + 1;
    ui.set_status_text(slint::SharedString::from("加载中…"));
    spawn_fetch(session, g, results, ui.as_weak());
    KEEPALIVE.with(|k| k.borrow_mut().push(pump));
    Ok(())
}

fn spawn_fetch(
    session: Arc<CompareSession>, gen: u64,
    results: Arc<Mutex<Vec<ComparePayload>>>, weak: slint::Weak<CompareWindow>,
) {
    std::thread::spawn(move || {
        let codes: Vec<String> = session.codes.iter().map(|(c, _)| c.clone()).collect();
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
            Ok(rt) => rt,
            Err(e) => { push(&results, ComparePayload { generation: gen, rows: vec![], error: Some(format!("运行时失败: {e}")) }); return; }
        };
        let map = rt.block_on(crate::model::fetch_daily_bars(&codes, 120));
        let mut rows = Vec::new();
        for (code, name) in &session.codes {
            let bars = map.get(code).cloned().unwrap_or_default();
            if let Some(r) = build_row(code, name, &bars) { rows.push(r); }
        }
        let err = if rows.is_empty() { Some("无有效数据（需至少60根日线）".to_string()) } else { None };
        push(&results, ComparePayload { generation: gen, rows, error: err });
        let _ = slint::invoke_from_event_loop(move || { let _ = weak.upgrade(); });
    });
}

fn push(results: &Arc<Mutex<Vec<ComparePayload>>>, p: ComparePayload) {
    if let Ok(mut q) = results.lock() { q.push(p); }
}

fn build_row(code: &str, name: &str, bars: &[easyquotation::KlineBar]) -> Option<CompareRow> {
    if bars.len() < 60 { return None }
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let last = *closes.last()?;
    let prev = closes[closes.len() - 2];
    let change_pct = if prev != 0.0 { (last - prev) / prev * 100.0 } else { 0.0 };
    let rsi = rsi_wilder(&closes, 14).unwrap_or(50.0);
    let e5 = ema(&closes, 5); let e20 = ema(&closes, 20); let e60 = ema(&closes, 60);
    let (trend, trend_color) = if last > e20 && e20 > e60 {
        ("🔴 多头".to_string(), slint::Color::from_rgb_u8(255, 74, 74))
    } else if last < e20 && e20 < e60 {
        ("🟢 空头".to_string(), slint::Color::from_rgb_u8(44, 160, 44))
    } else {
        ("🟡 震荡".to_string(), slint::Color::from_rgb_u8(255, 204, 0))
    };
    let rsi_color = if rsi > 70.0 { slint::Color::from_rgb_u8(255,74,74) }
        else if rsi < 30.0 { slint::Color::from_rgb_u8(44,160,44) }
        else { slint::Color::from_rgb_u8(204,204,204) };
    let change_color = if change_pct > 0.0 { slint::Color::from_rgb_u8(255,74,74) }
        else if change_pct < 0.0 { slint::Color::from_rgb_u8(44,160,44) }
        else { slint::Color::from_rgb_u8(204,204,204) };
    let strength = if rsi > 70.0 { "🔥 极强/超买".to_string() }
        else if rsi < 30.0 { "❄️ 极弱/超卖".to_string() }
        else { format!("⚡ 强弱度:{:.0}", rsi) };
    let macd = crate::quant_jobs::macd_hist_aligned(&closes);
    let pos_desc = stock_core::boll::boll_position_desc(&closes);
    let scan = stock_core::scan_daily_snapshot(code, bars, &macd, &pos_desc);
    let mut sigs: Vec<String> = scan.signals.iter().map(|s| s.name.clone()).collect();
    if scan.divergence_bottom.is_some() { sigs.push("MACD底背离".into()); }
    if scan.divergence_top.is_some() { sigs.push("MACD顶背离".into()); }
    sigs.sort(); sigs.dedup();
    let signal = if sigs.is_empty() { "-".to_string() } else { sigs.join(", ") };
    Some(CompareRow {
        name: slint::SharedString::from(format!("{}\n{}", name.trim(), code)),
        price: slint::SharedString::from(format!("{:.2}", last)),
        change: slint::SharedString::from(format!("{:+.2}%", change_pct)),
        rsi: slint::SharedString::from(format!("{:.1}", rsi)),
        trend: slint::SharedString::from(trend),
        signal: slint::SharedString::from(signal),
        strength: slint::SharedString::from(strength),
        change_color: change_color, rsi_color: rsi_color, trend_color: trend_color,
    })
}

fn ema(closes: &[f64], period: usize) -> f64 {
    if closes.is_empty() { return 0.0 }
    let k = 2.0 / (period as f64 + 1.0);
    let mut out = closes[0];
    for &c in &closes[1..] { out = c * k + out * (1.0 - k); }
    out
}

fn rsi_wilder(closes: &[f64], period: usize) -> Option<f64> {
    if closes.len() <= period { return None }
    let mut gain = 0.0; let mut loss = 0.0;
    for i in 1..=period {
        let d = closes[i] - closes[i - 1];
        if d > 0.0 { gain += d } else { loss -= d }
    }
    gain /= period as f64; loss /= period as f64;
    for i in (period + 1)..closes.len() {
        let d = closes[i] - closes[i - 1];
        gain = (gain * (period - 1) as f64 + d.max(0.0)) / period as f64;
        loss = (loss * (period - 1) as f64 + (-d).max(0.0)) / period as f64;
    }
    if loss == 0.0 { return Some(100.0) }
    let rs = gain / loss;
    Some(100.0 - 100.0 / (1.0 + rs))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ema_trends_up() {
        let c: Vec<f64> = (1..=60).map(|i| i as f64).collect();
        assert!(ema(&c, 20) > ema(&c, 60));
    }
    #[test]
    fn rsi_wilder_monotonic() {
        let up: Vec<f64> = (1..=30).map(|i| i as f64).collect();
        assert!(rsi_wilder(&up, 14).unwrap() > 99.0);
        let down: Vec<f64> = (1..=30).map(|i| (31 - i) as f64).collect();
        assert!(rsi_wilder(&down, 14).unwrap() < 1.0);
    }
    #[test]
    fn build_row_rejects_short_bars() {
        let bars: Vec<easyquotation::KlineBar> = (0..10).map(|i| easyquotation::KlineBar {
            date: format!("d{i}"), open: 1.0, close: 1.0, high: 1.0, low: 1.0, volume: 1.0, extra: vec![],
        }).collect();
        assert!(build_row("sh600000", "测试", &bars).is_none());
    }
}
