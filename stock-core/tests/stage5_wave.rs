//! T02 · 波浪形态闭环（A01~A11）离线单测，共 38 例。
//!
//! 全部使用**固定构造数据**（≥50 根固定 OHLCV + 固定 ISO 日期），
//! 禁随机、禁真时钟、禁网络、禁写 Python 侧生产库；
//! `wave_predictions` 只用内存 SQLite。数值容差 1e-9，
//! 文本 / 枚举 / int / bool / 浪号 / SQL 文本逐字符零容差。

use std::collections::BTreeMap;

use stock_core::wave::{
    CurrentWave, FibCoefficients, FibLevels, RemainingSpace, SwingKind, SwingPoint,
    WaveAnalysisResult, WaveBar, WaveDetail,
};
use stock_core::wave_prediction::{PredictionInput, PredictionRow, PredictionStats};
use stock_core::{store, wave, wave_prediction, wave_report};

// ── 固定构造数据 helper ──

/// 由 2026-01-01 起算第 `offset` 天的固定 ISO 日期（纯 std，不读时钟）。
fn iso_date(offset: i64) -> String {
    let month_days: [i64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut days = offset;
    let mut year = 2026i64;
    let mut month = 0usize;
    loop {
        let dim = month_days[month];
        if days < dim {
            break;
        }
        days -= dim;
        month += 1;
        if month == 12 {
            month = 0;
            year += 1;
        }
    }
    let m = month + 1;
    let d = days + 1;
    format!("{year:04}-{m:02}-{d:02}")
}

/// 确定性锯齿 OHLCV：每 12 根一个 100→130→100 周期，振幅远超 5% 阈值。
fn make_bars(n: usize) -> Vec<WaveBar> {
    (0..n)
        .map(|i| {
            let phase = (i % 12) as f64;
            let base = if phase <= 6.0 {
                100.0 + phase * 5.0
            } else {
                130.0 - (phase - 6.0) * 5.0
            };
            WaveBar::new(base + 0.5, base - 0.5, base, iso_date(i as i64))
        })
        .collect()
}

/// 恒定价格（high=low=close=100）：ZigZag 不产生任何摆动点。
fn flat_bars(n: usize) -> Vec<WaveBar> {
    (0..n)
        .map(|i| WaveBar::new(100.0, 100.0, 100.0, iso_date(i as i64)))
        .collect()
}

/// 单调上涨至 i=44 后小幅回落（不足阈值）：产生 3 个 swings 但只有 2 个极值，
/// 因此 `identify_current_wave` 返回 `unknown`。
fn rising_then_dip_bars() -> Vec<WaveBar> {
    let mut bars = Vec::new();
    for i in 0..45i64 {
        let base = 100.0 + i as f64 * 1.1;
        bars.push(WaveBar::new(base + 0.5, base - 0.5, base, iso_date(i)));
    }
    for i in 45..50i64 {
        let base = 148.4 - (i - 44) as f64 * 0.4;
        bars.push(WaveBar::new(base + 0.5, base - 0.5, base, iso_date(i)));
    }
    bars
}

fn sp(index: usize, kind: SwingKind, price: f64, date: &str) -> SwingPoint {
    SwingPoint::new(index, kind, price, date)
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn cw(wave: &str, trend: &str, confidence: f64) -> CurrentWave {
    CurrentWave {
        wave: wave.to_string(),
        trend: trend.to_string(),
        desc: String::new(),
        confidence,
        rule_check: String::new(),
    }
}

// ── ZigZag 6 ──

#[test]
fn detect_zigzag_empty_and_short() {
    assert!(wave::detect_zigzag(&[], wave::WAVE_ZIGZAG_THRESHOLD).is_empty());
    assert!(wave::detect_zigzag(&make_bars(3), wave::WAVE_ZIGZAG_THRESHOLD).is_empty());
    assert!(wave::detect_zigzag(&make_bars(4), wave::WAVE_ZIGZAG_THRESHOLD).is_empty());
    // len==5 是算法下界，允许执行且必须有确定输出。
    let five = wave::detect_zigzag(&make_bars(5), wave::WAVE_ZIGZAG_THRESHOLD);
    assert!(five.iter().all(|s| s.index < 5));
}

#[test]
fn bootstrap_zero_guard() {
    // lows[0]==0 且 highs[0]==0：两个除法都被保护为 0，不产生摆动点。
    let mut zero = make_bars(6);
    zero[0].low = 0.0;
    zero[0].high = 0.0;
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_bootstrap_step(&zero, &mut swings, 1, 0.05);
    assert_eq!(mode, None);
    assert_eq!(idx, 0);
    assert!(swings.is_empty());

    // lows[0]==0：h_diff 保护为 0；highs[0]!=0：l_diff 仍可触发 trough 模式。
    let mut low_zero = make_bars(6);
    low_zero[0].low = 0.0;
    low_zero[0].high = 100.0;
    low_zero[1].low = 10.0;
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_bootstrap_step(&low_zero, &mut swings, 1, 0.05);
    assert_eq!(mode, Some(SwingKind::Trough));
    assert_eq!(idx, 1);
    assert_eq!(swings.len(), 1);
    assert_eq!(swings[0].kind, SwingKind::Peak);
    assert_close(swings[0].price, 100.0);

    // highs[0]==0：l_diff 保护为 0；lows[0]!=0：h_diff 仍可触发 peak 模式。
    let mut high_zero = make_bars(6);
    high_zero[0].high = 0.0;
    high_zero[0].low = 100.0;
    high_zero[1].high = 110.0;
    high_zero[1].low = 90.0;
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_bootstrap_step(&high_zero, &mut swings, 1, 0.05);
    assert_eq!(mode, Some(SwingKind::Peak));
    assert_eq!(idx, 1);
    assert_eq!(swings.len(), 1);
    assert_eq!(swings[0].kind, SwingKind::Trough);
    assert_close(swings[0].price, 100.0);
}

#[test]
fn extend_new_high() {
    let bars = vec![
        WaveBar::new(100.0, 90.0, 95.0, "2026-01-01"),
        WaveBar::new(110.0, 95.0, 105.0, "2026-01-02"),
    ];
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_extend_step(&bars, &mut swings, 1, SwingKind::Peak, 0, 0.05);
    assert_eq!((mode, idx), (SwingKind::Peak, 1));
    assert!(swings.is_empty());

    let bars2 = vec![
        WaveBar::new(100.0, 90.0, 95.0, "2026-01-01"),
        WaveBar::new(98.0, 80.0, 85.0, "2026-01-02"),
    ];
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_extend_step(&bars2, &mut swings, 1, SwingKind::Trough, 0, 0.05);
    assert_eq!((mode, idx), (SwingKind::Trough, 1));
    assert!(swings.is_empty());
}

#[test]
fn extend_reversal() {
    let bars = vec![
        WaveBar::new(100.0, 90.0, 95.0, "2026-01-01"),
        WaveBar::new(95.0, 89.0, 92.0, "2026-01-02"),
    ];
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_extend_step(&bars, &mut swings, 1, SwingKind::Peak, 0, 0.05);
    assert_eq!((mode, idx), (SwingKind::Trough, 1));
    assert_eq!(swings.len(), 1);
    assert_eq!(swings[0].kind, SwingKind::Peak);
    assert_eq!(swings[0].index, 0);
    assert_close(swings[0].price, 100.0);

    let bars2 = vec![
        WaveBar::new(100.0, 90.0, 95.0, "2026-01-01"),
        WaveBar::new(110.0, 91.0, 105.0, "2026-01-02"),
    ];
    let mut swings = Vec::new();
    let (mode, idx) = wave::zigzag_extend_step(&bars2, &mut swings, 1, SwingKind::Trough, 0, 0.05);
    assert_eq!((mode, idx), (SwingKind::Peak, 1));
    assert_eq!(swings.len(), 1);
    assert_eq!(swings[0].kind, SwingKind::Trough);
    assert_close(swings[0].price, 90.0);
}

#[test]
fn append_final_both_modes() {
    let bars = vec![
        WaveBar::new(100.0, 90.0, 95.0, "2026-01-01"),
        WaveBar::new(110.0, 95.0, 105.0, "2026-01-02"),
        WaveBar::new(120.0, 100.0, 115.0, "2026-01-03"),
    ];
    let mut peak = Vec::new();
    wave::zigzag_append_final(&bars, &mut peak, Some(SwingKind::Peak), 2);
    assert_eq!(peak.len(), 1);
    assert_eq!(peak[0].kind, SwingKind::Peak);
    assert_eq!(peak[0].index, 2);
    assert_close(peak[0].price, 120.0);

    let mut trough = Vec::new();
    wave::zigzag_append_final(&bars, &mut trough, Some(SwingKind::Trough), 1);
    assert_eq!(trough.len(), 1);
    assert_eq!(trough[0].kind, SwingKind::Trough);
    assert_close(trough[0].price, 95.0);

    let mut none = Vec::new();
    wave::zigzag_append_final(&bars, &mut none, None, 0);
    assert!(none.is_empty());
}

#[test]
fn append_current_no_dup_at_last() {
    let bars = make_bars(6);
    // 末根已是极值 → 不追加。
    let mut at_last = vec![sp(5, SwingKind::Peak, 100.0, "2026-01-06")];
    wave::zigzag_append_current(&bars, &mut at_last);
    assert_eq!(at_last.len(), 1);

    // 末根不是极值 → 追加 current 点，价格取最后一根 close。
    let mut earlier = vec![sp(2, SwingKind::Trough, 90.0, "2026-01-03")];
    wave::zigzag_append_current(&bars, &mut earlier);
    assert_eq!(earlier.len(), 2);
    assert_eq!(earlier[1].kind, SwingKind::Current);
    assert_eq!(earlier[1].index, 5);
    assert_close(earlier[1].price, bars[5].close);

    // swings 为空 → 不追加。
    let mut empty: Vec<SwingPoint> = Vec::new();
    wave::zigzag_append_current(&bars, &mut empty);
    assert!(empty.is_empty());
}

// ── SwingPoint 2 ──

#[test]
fn swing_point_invalid_date_is_nat() {
    let invalid = sp(0, SwingKind::Peak, 100.0, "invalid");
    assert_eq!(invalid.date_days, None);
    assert_eq!(invalid.date, "invalid");

    let jan = sp(0, SwingKind::Peak, 100.0, "2026-01-01");
    let mar = sp(10, SwingKind::Trough, 90.0, "2026-03-10");
    assert!(jan.date_days.is_some());
    assert_eq!(mar.date_days.unwrap() - jan.date_days.unwrap(), 68);

    // 带时刻的 ISO 串与纯日期解析为同一天数。
    let with_time = sp(0, SwingKind::Peak, 100.0, "2026-01-01 09:30:00");
    assert_eq!(with_time.date_days, jan.date_days);
    assert_eq!(wave::SwingKind::Peak.as_str(), "peak");
    assert_eq!(SwingKind::Trough.as_str(), "trough");
    assert_eq!(SwingKind::Current.as_str(), "current");
}

#[test]
fn to_dict_four_fields() {
    let value = sp(5, SwingKind::Trough, 80.0, "2026-02-01").to_dict();
    let obj = value.as_object().expect("to_dict 必须返回 object");
    assert_eq!(obj.len(), 4);
    assert_eq!(obj.get("index"), Some(&serde_json::json!(5)));
    assert_eq!(obj.get("type"), Some(&serde_json::json!("trough")));
    assert_eq!(obj.get("date"), Some(&serde_json::json!("2026-02-01")));
    assert_close(obj.get("price").unwrap().as_f64().unwrap(), 80.0);
    assert!(obj.get("datetime").is_none());
}

// ── 浪型 6 ──

#[test]
fn four_point_up_branches() {
    let p3 = sp(0, SwingKind::Trough, 80.0, "2026-01-01");
    let p2 = sp(10, SwingKind::Peak, 100.0, "2026-01-11");
    let p1 = sp(20, SwingKind::Trough, 90.0, "2026-01-21");
    let p0 = sp(30, SwingKind::Peak, 110.0, "2026-01-31");

    let r = wave::four_point_up(&p3, &p2, &p1, &p0, 105.0).unwrap();
    assert_eq!(r.wave, "4");
    assert_eq!(r.trend, "bullish");
    assert_eq!(r.desc, "上涨趋势中的回调阶段");
    assert_close(r.confidence, 0.85);
    assert_eq!(r.rule_check, "符合Elliott规则");

    let r = wave::four_point_up(&p3, &p2, &p1, &p0, 115.0).unwrap();
    assert_eq!(r.wave, "5");
    assert_eq!(r.desc, "上涨趋势的最后拉升阶段");
    assert_close(r.confidence, 0.8);

    // 两条铁律同时违反 → rule_check 逐字 + 低置信度。
    let p1_bad = sp(20, SwingKind::Trough, 70.0, "2026-01-21");
    let r = wave::four_point_up(&p3, &p2, &p1_bad, &p0, 50.0).unwrap();
    assert_eq!(r.wave, "4");
    assert_close(r.confidence, 0.55);
    assert_eq!(r.rule_check, "浪2跌破浪1起点；浪4与浪1有重叠");

    // 无效结构：w1<=0 / p0<=p2。
    let p2_bad = sp(10, SwingKind::Peak, 79.0, "2026-01-11");
    assert!(wave::four_point_up(&p3, &p2_bad, &p1, &p0, 105.0).is_none());
    let p0_bad = sp(30, SwingKind::Peak, 100.0, "2026-01-31");
    assert!(wave::four_point_up(&p3, &p2, &p1, &p0_bad, 105.0).is_none());

    let quad = vec![p3, p2, p1, p0];
    assert_eq!(
        wave::identify_from_four_points(&quad, 105.0).unwrap().wave,
        "4"
    );
}

#[test]
fn four_point_down_branches() {
    let p3 = sp(0, SwingKind::Peak, 120.0, "2026-01-01");
    let p2 = sp(10, SwingKind::Trough, 90.0, "2026-01-11");
    let p1 = sp(20, SwingKind::Peak, 110.0, "2026-01-21");
    let p0 = sp(30, SwingKind::Trough, 80.0, "2026-01-31");

    let r = wave::four_point_down(&p3, &p2, &p1, &p0, 85.0).unwrap();
    assert_eq!(r.wave, "B");
    assert_eq!(r.trend, "bearish");
    assert_eq!(r.desc, "下跌趋势中的反弹阶段");
    assert_close(r.confidence, 0.7);
    assert_eq!(r.rule_check, "高点降低，低点降低，下跌趋势确认");

    let r = wave::four_point_down(&p3, &p2, &p1, &p0, 75.0).unwrap();
    assert_eq!(r.wave, "C");
    assert_eq!(r.desc, "下跌趋势的加速杀跌阶段");
    assert_close(r.confidence, 0.8);

    let p1_bad = sp(20, SwingKind::Peak, 130.0, "2026-01-21");
    assert!(wave::four_point_down(&p3, &p2, &p1_bad, &p0, 85.0).is_none());
    let p0_bad = sp(30, SwingKind::Trough, 95.0, "2026-01-31");
    assert!(wave::four_point_down(&p3, &p2, &p1, &p0_bad, 85.0).is_none());

    let quad = vec![p3, p2, p1, p0];
    assert_eq!(
        wave::identify_from_four_points(&quad, 85.0).unwrap().wave,
        "B"
    );
    // 类型顺序不匹配 4 点结构 → None。
    let mixed = vec![
        sp(0, SwingKind::Peak, 120.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 90.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 110.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 100.0, "2026-01-31"),
    ];
    assert!(wave::identify_from_four_points(&mixed, 85.0).is_none());
}

#[test]
fn three_point_low_high_low_branches() {
    let tri = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
    ];
    let r = wave::three_point_low_high_low(&tri, 95.0, false).unwrap();
    assert_eq!(r.wave, "3");
    assert_eq!(r.trend, "bullish");
    assert_eq!(r.desc, "底部抬高，可能进入上涨阶段");
    assert_close(r.confidence, 0.7);
    assert_eq!(r.rule_check, "底比底高，趋势转多");

    let r = wave::three_point_low_high_low(&tri, 85.0, false).unwrap();
    assert_eq!(r.wave, "2");
    assert_close(r.confidence, 0.55);
    assert_eq!(r.rule_check, "底比底高但价格仍弱");

    let r = wave::three_point_low_high_low(&tri, 95.0, true).unwrap();
    assert_eq!(r.wave, "B");
    assert_eq!(r.trend, "bearish");
    assert_close(r.confidence, 0.65);
    assert_eq!(r.rule_check, "全局高点降低，局部反弹非新升浪");

    let r = wave::three_point_low_high_low(&tri, 85.0, true).unwrap();
    assert_eq!(r.wave, "A");
    assert_close(r.confidence, 0.6);
    assert_eq!(r.rule_check, "全局下跌趋势，反弹后回落");

    let bad = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 80.0, "2026-01-21"),
    ];
    assert!(wave::three_point_low_high_low(&bad, 95.0, false).is_none());
    assert_eq!(
        wave::identify_from_three_points(&tri, 95.0, false)
            .unwrap()
            .wave,
        "3"
    );
}

#[test]
fn three_point_high_low_high_branches() {
    let tri = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 90.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 95.0, "2026-01-21"),
    ];
    let r = wave::three_point_high_low_high(&tri, 90.0, true).unwrap();
    assert_eq!(r.wave, "C");
    assert_close(r.confidence, 0.75);
    assert_eq!(r.rule_check, "高点降低，下跌趋势确认");

    let r = wave::three_point_high_low_high(&tri, 98.0, true).unwrap();
    assert_eq!(r.wave, "B");
    assert_close(r.confidence, 0.65);
    assert_eq!(r.rule_check, "高点降低，下跌趋势中的反弹");

    let r = wave::three_point_high_low_high(&tri, 90.0, false).unwrap();
    assert_eq!(r.wave, "4");
    assert_eq!(r.trend, "bullish");
    assert_close(r.confidence, 0.6);
    assert_eq!(r.rule_check, "高点略降，正常回调");
    assert!(wave::three_point_high_low_high(&tri, 98.0, false).is_none());

    // p0 < p2*0.92 也进入明确下跌分支。
    let deep = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 90.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 90.0, "2026-01-21"),
    ];
    assert_eq!(
        wave::three_point_high_low_high(&deep, 80.0, false)
            .unwrap()
            .wave,
        "C"
    );

    let bad = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 90.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 100.0, "2026-01-21"),
    ];
    assert!(wave::three_point_high_low_high(&bad, 90.0, false).is_none());
    assert_eq!(
        wave::identify_from_three_points(&tri, 90.0, true)
            .unwrap()
            .wave,
        "C"
    );
}

#[test]
fn fallback_wave_3branches() {
    let extremes = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 85.0, "2026-01-11"),
    ];
    let r = wave::fallback_wave(&extremes, 85.0, true);
    assert_eq!(r.wave, "C");
    assert_eq!(r.trend, "bearish");
    assert_eq!(r.desc, "下跌趋势中，持续探底");
    assert_close(r.confidence, 0.55);
    assert_eq!(r.rule_check, "全局下跌趋势");

    let r = wave::fallback_wave(&extremes, 100.0, true);
    assert_eq!(r.wave, "B");
    assert_eq!(r.desc, "下跌趋势中的反弹阶段");
    assert_close(r.confidence, 0.5);
    assert_eq!(r.rule_check, "全局下跌趋势，当前为反弹");

    let r = wave::fallback_wave(&extremes, 85.0, false);
    assert_eq!(r.wave, "1");
    assert_eq!(r.trend, "bullish");
    assert_eq!(r.desc, "震荡筑底阶段，方向待确认");
    assert_close(r.confidence, 0.45);
    assert_eq!(r.rule_check, "结构不明确");

    let no_trough = vec![sp(0, SwingKind::Peak, 100.0, "2026-01-01")];
    assert_eq!(wave::fallback_wave(&no_trough, 100.0, true).wave, "B");
}

#[test]
fn identify_current_wave_priority_4_3_fallback() {
    // extremes<3 → unknown。
    let too_few = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(1, SwingKind::Current, 99.0, "2026-01-02"),
    ];
    assert_eq!(
        wave::identify_current_wave(&too_few, 99.0),
        CurrentWave::unknown()
    );

    // 4 点上升结构优先命中。
    let four = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 110.0, "2026-01-31"),
        sp(40, SwingKind::Current, 105.0, "2026-02-10"),
    ];
    assert_eq!(wave::identify_current_wave(&four, 105.0).wave, "4");

    // 3 点结构（信息较少）次选命中。
    let three = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
        sp(30, SwingKind::Current, 95.0, "2026-01-31"),
    ];
    assert_eq!(wave::identify_current_wave(&three, 95.0).wave, "3");

    // 结构均不匹配 → 兜底（全局下跌 + 价格贴近最近低点 → C）。
    let fallback = vec![
        sp(0, SwingKind::Trough, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 95.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
    ];
    assert_eq!(wave::identify_current_wave(&fallback, 90.0).wave, "C");
}

#[test]
fn assess_global_downtrend_two_branches() {
    // 高点分支：91 < 100*0.92=92。
    let high_branch = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 80.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 91.0, "2026-01-21"),
        sp(30, SwingKind::Trough, 85.0, "2026-01-31"),
    ];
    assert!(wave::assess_global_downtrend(&high_branch));

    // 低点分支：70 < 80。
    let low_branch = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 80.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 95.0, "2026-01-21"),
        sp(30, SwingKind::Trough, 70.0, "2026-01-31"),
    ];
    assert!(wave::assess_global_downtrend(&low_branch));

    // 两分支都不成立。
    let flat = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 80.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 95.0, "2026-01-21"),
        sp(30, SwingKind::Trough, 85.0, "2026-01-31"),
    ];
    assert!(!wave::assess_global_downtrend(&flat));
    assert!(!wave::assess_global_downtrend(&[]));
    assert_close(wave::GLOBAL_TREND_THRESHOLD, 0.92);
}

// ── fib 3 ──

#[test]
fn fib_empty_extremes() {
    let empty: FibLevels = wave::calculate_fibonacci(&[]);
    assert!(empty.is_empty());
    assert!(wave::calculate_fibonacci(&[sp(0, SwingKind::Peak, 100.0, "2026-01-01")]).is_empty());
    assert!(wave::calculate_fibonacci(&[
        sp(0, SwingKind::Current, 100.0, "2026-01-01"),
        sp(1, SwingKind::Current, 101.0, "2026-01-02"),
    ])
    .is_empty());
    assert!(wave::calculate_wave_details(&[]).is_empty());
    assert!(
        wave::calculate_wave_details(&[sp(0, SwingKind::Peak, 100.0, "2026-01-01")]).is_empty()
    );
}

#[test]
fn fib_down_leg() {
    // Peak(100) -> Trough(80) 下跌段。
    let swings = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 80.0, "2026-01-11"),
        sp(20, SwingKind::Current, 85.0, "2026-01-21"),
    ];
    let levels = wave::calculate_fibonacci(&swings);
    assert_eq!(levels.len(), 11);
    assert_close(*levels.get("start").unwrap(), 100.0);
    assert_close(*levels.get("end").unwrap(), 80.0);
    assert_close(*levels.get("0.236").unwrap(), 84.72);
    assert_close(*levels.get("0.382").unwrap(), 87.64);
    assert_close(*levels.get("0.500").unwrap(), 90.0);
    assert_close(*levels.get("0.618").unwrap(), 92.36);
    assert_close(*levels.get("0.786").unwrap(), 95.72);
    assert_close(*levels.get("1.000").unwrap(), 100.0);
    assert_close(*levels.get("2.618").unwrap(), 132.36);
    // 下跌段延伸位：1.272 = low - diff*0.272；1.618 被覆写为 low - diff*0.618。
    assert_close(*levels.get("1.272").unwrap(), 74.56);
    assert_close(*levels.get("1.618").unwrap(), 67.64);
}

#[test]
fn fib_1618_overwrite_and_1272() {
    // Trough(80) -> Peak(100) 上涨段：验证 ratios 写入的 1.618 被延伸位覆写。
    let swings = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Current, 95.0, "2026-01-21"),
    ];
    let levels = wave::calculate_fibonacci(&swings);
    assert_eq!(levels.len(), 11);
    assert_close(*levels.get("start").unwrap(), 80.0);
    assert_close(*levels.get("end").unwrap(), 100.0);
    assert_close(*levels.get("0.236").unwrap(), 95.28);
    assert_close(*levels.get("0.382").unwrap(), 92.36);
    assert_close(*levels.get("0.500").unwrap(), 90.0);
    assert_close(*levels.get("0.618").unwrap(), 87.64);
    assert_close(*levels.get("0.786").unwrap(), 84.28);
    assert_close(*levels.get("1.000").unwrap(), 80.0);
    assert_close(*levels.get("2.618").unwrap(), 47.64);
    // ratios 循环写入的 1.618 本应是 67.64，被 :610-612 延伸位覆写为 112.36。
    assert_close(*levels.get("1.618").unwrap(), 112.36);
    assert!((*levels.get("1.618").unwrap() - 67.64).abs() > 1e-9);
    // 1.272 是 ratios 之外的新增键。
    assert_close(*levels.get("1.272").unwrap(), 105.44);
    assert_eq!(wave::FIBONACCI_RATIOS.len(), 8);
}

// ── details 3 ──

#[test]
fn wave_details_ten_fields() {
    let swings = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Current, 95.0, "2026-01-21"),
    ];
    let details = wave::calculate_wave_details(&swings);
    assert_eq!(details.len(), 1);
    let d = &details[0];
    assert_eq!(d.label, "升1");
    assert_eq!(d.from_date, "2026-01-01");
    assert_eq!(d.to_date, "2026-01-11");
    assert_eq!(d.duration_days, 10);
    assert_close(d.from_price, 80.0);
    assert_close(d.to_price, 100.0);
    assert_close(d.price_change, 20.0);
    assert_close(d.pct_change, 25.0);
    assert_eq!(d.direction, "up");
    assert!(d.is_current);

    // 升N / 降N 独立计数；仅末段 is_current。
    let multi = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 120.0, "2026-02-01"),
    ];
    let details = wave::calculate_wave_details(&multi);
    assert_eq!(details.len(), 3);
    assert_eq!(details[0].label, "升1");
    assert_eq!(details[0].direction, "up");
    assert!(!details[0].is_current);
    assert_eq!(details[1].label, "降1");
    assert_eq!(details[1].direction, "down");
    assert!(!details[1].is_current);
    assert_eq!(details[2].label, "升2");
    assert!(details[2].is_current);
}

#[test]
fn wave_details_zero_price() {
    // p_from.price == 0 → pct_change 除零保护为 0。
    let swings = vec![
        sp(0, SwingKind::Trough, 0.0, "2026-01-01"),
        sp(1, SwingKind::Peak, 50.0, "2026-01-02"),
    ];
    let details = wave::calculate_wave_details(&swings);
    assert_close(details[0].pct_change, 0.0);
    assert_eq!(details[0].direction, "up");
    assert_eq!(details[0].duration_days, 1);

    // 非法日期 → NaT → duration_days = 0。
    let invalid = vec![
        sp(0, SwingKind::Trough, 80.0, "invalid"),
        sp(1, SwingKind::Peak, 100.0, "2026-01-11"),
    ];
    assert_eq!(wave::calculate_wave_details(&invalid)[0].duration_days, 0);

    // 同日 → max(delta.days, 1) = 1。
    let same_day = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(1, SwingKind::Peak, 100.0, "2026-01-01"),
    ];
    assert_eq!(wave::calculate_wave_details(&same_day)[0].duration_days, 1);
}

#[test]
fn wave_details_max_6_segments() {
    let mut swings = Vec::new();
    for i in 0..10i64 {
        let kind = if i % 2 == 0 {
            SwingKind::Trough
        } else {
            SwingKind::Peak
        };
        let extra = if kind == SwingKind::Peak { 10.0 } else { 0.0 };
        let price = 80.0 + extra + i as f64 * 2.0;
        swings.push(sp((i * 5) as usize, kind, price, &iso_date(i * 5)));
    }
    let details = wave::calculate_wave_details(&swings);
    assert_eq!(details.len(), 6);
    assert_eq!(wave::MAX_WAVE_SEGMENTS, 6);
    assert!(details.last().unwrap().is_current);
    assert!(details[..5].iter().all(|d| !d.is_current));

    assert_eq!(wave::collect_up_segments(&swings).len(), 5);
    assert_eq!(wave::collect_down_segments(&swings).len(), 4);
    assert!(wave::collect_up_segments(&[]).is_empty());
    assert!(wave::collect_down_segments(&[]).is_empty());
    assert_close(
        wave::last_price_of(&swings, SwingKind::Peak).unwrap(),
        108.0,
    );
    assert_eq!(wave::last_price_of(&swings, SwingKind::Current), None);
}

// ── remaining 4 ──

#[test]
fn remaining_invalid_inputs_none() {
    let swings = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 110.0, "2026-01-31"),
    ];
    let fib = FibLevels::new();
    let default = FibCoefficients::default();

    for wave_name in ["", "unknown", "1"] {
        assert!(wave::estimate_remaining_space(
            &swings,
            &cw(wave_name, "bullish", 0.7),
            &fib,
            None,
            default,
        )
        .is_none());
    }

    // extremes<2。
    let short = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(1, SwingKind::Current, 81.0, "2026-01-02"),
    ];
    assert!(
        wave::estimate_remaining_space(&short, &cw("3", "bullish", 0.7), &fib, None, default)
            .is_none()
    );

    // curr_price<=0。
    for price in [0.0, -1.0] {
        assert!(wave::estimate_remaining_space(
            &swings,
            &cw("3", "bullish", 0.7),
            &fib,
            Some(price),
            default,
        )
        .is_none());
    }

    // target_price<=0：浪4 回调 = 当前价 - 浪3幅度*0.382。
    let strong = vec![
        sp(0, SwingKind::Trough, 10.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 20.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 110.0, "2026-01-31"),
    ];
    assert!(wave::estimate_remaining_space(
        &strong,
        &cw("4", "bullish", 0.7),
        &fib,
        Some(1.0),
        default,
    )
    .is_none());

    assert_close(wave::resolve_current_price(&swings, Some(42.0)), 42.0);
    assert_close(wave::resolve_current_price(&swings, None), 110.0);
    assert_close(wave::resolve_current_price(&[], None), 0.0);
    assert!(wave::resolve_estimate_inputs(&swings, &cw("unknown", "bullish", 0.7), None).is_none());
    assert_eq!(
        wave::estimate_bullish_target(&swings, "2", 100.0, default).0,
        None
    );
}

#[test]
fn remaining_avg_days_default_20() {
    assert_eq!(wave::DEFAULT_AVG_DAYS, 20);
    assert_eq!(wave::estimate_avg_days(&[]), 20);
    let invalid = vec![
        sp(0, SwingKind::Trough, 80.0, "invalid"),
        sp(1, SwingKind::Peak, 100.0, "invalid"),
    ];
    assert_eq!(wave::estimate_avg_days(&invalid), 20);
    let dated = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
    ];
    assert_eq!(wave::estimate_avg_days(&dated), 10);
}

#[test]
fn remaining_bullish_w3() {
    // 浪1: 80→100 (+20)，浪3 起点 90，浪5 高点 110。
    let swings = vec![
        sp(0, SwingKind::Trough, 80.0, "2026-01-01"),
        sp(10, SwingKind::Peak, 100.0, "2026-01-11"),
        sp(20, SwingKind::Trough, 90.0, "2026-01-21"),
        sp(30, SwingKind::Peak, 110.0, "2026-01-31"),
    ];
    let fib = FibLevels::new();
    let default = FibCoefficients::default();

    let r = wave::estimate_remaining_space(&swings, &cw("3", "bullish", 0.7), &fib, None, default)
        .unwrap();
    assert_close(r.target_price, 122.36);
    assert!(r.remaining_pct > 0.0);
    assert_eq!(r.remaining_days_est, 10);
    assert_eq!(r.basis, "浪1幅度×1.618");

    let r5 = wave::estimate_remaining_space(&swings, &cw("5", "bullish", 0.7), &fib, None, default)
        .unwrap();
    assert_close(r5.target_price, 102.36);
    assert_eq!(r5.basis, "浪1幅度×0.618（衰减）");

    let r4 = wave::estimate_remaining_space(&swings, &cw("4", "bullish", 0.7), &fib, None, default)
        .unwrap();
    assert_close(r4.target_price, 102.36);
    assert_eq!(r4.basis, "浪3幅度×0.382回调");

    // 自定义系数仅本次生效。
    let custom = FibCoefficients {
        wave_5_target: 0.25,
        ..FibCoefficients::default()
    };
    let (target, basis) = wave::estimate_bullish_target(&swings, "5", 110.0, custom);
    assert_close(target.unwrap(), 95.0);
    assert_eq!(basis, "浪1幅度×0.25（衰减）");
}

#[test]
fn remaining_bearish_b_wave() {
    let swings = vec![
        sp(0, SwingKind::Peak, 100.0, "2026-01-01"),
        sp(10, SwingKind::Trough, 80.0, "2026-01-11"),
        sp(20, SwingKind::Peak, 90.0, "2026-01-21"),
    ];
    let fib = FibLevels::new();
    let default = FibCoefficients::default();

    let rb = wave::estimate_remaining_space(&swings, &cw("B", "bearish", 0.7), &fib, None, default)
        .unwrap();
    assert_close(rb.target_price, 100.0);
    assert_eq!(rb.basis, "浪A幅度×0.5反弹");
    assert!(rb.remaining_pct > 0.0);

    let rc = wave::estimate_remaining_space(&swings, &cw("C", "bearish", 0.7), &fib, None, default)
        .unwrap();
    assert_close(rc.target_price, 70.0);
    assert_eq!(rc.basis, "浪A幅度等长");
    assert!(rc.remaining_pct < 0.0);

    // 浪 A 无目标分支；多头趋势的 B 浪也不进入下跌分支。
    assert!(
        wave::estimate_remaining_space(&swings, &cw("A", "bearish", 0.7), &fib, None, default)
            .is_none()
    );
    assert!(
        wave::estimate_remaining_space(&swings, &cw("B", "bullish", 0.7), &fib, None, default)
            .is_none()
    );

    let custom = FibCoefficients {
        wave_b_retrace: 0.25,
        ..FibCoefficients::default()
    };
    let (target, basis) = wave::estimate_bearish_target(&swings, "B", custom);
    assert_close(target.unwrap(), 95.0);
    assert_eq!(basis, "浪A幅度×0.25反弹");
}

// ── analyze 2 ──

#[test]
fn analyze_short_bars_none() {
    assert!(wave::analyze(&[], 0.05, None).is_none());
    assert!(wave::analyze(&make_bars(10), 0.05, None).is_none());
    assert!(wave::analyze(&make_bars(49), 0.05, None).is_none());
    assert_eq!(wave::WAVE_MIN_K_COUNT, 50);
    assert_close(wave::WAVE_ZIGZAG_THRESHOLD, 0.05);

    // swings<3：恒定价格不产生任何 ZigZag 摆动点。
    let flat = flat_bars(60);
    assert!(wave::detect_zigzag(&flat, 0.05).is_empty());
    assert!(wave::analyze(&flat, 0.05, None).is_none());
}

#[test]
fn analyze_local_coeff_copy() {
    let bars = make_bars(60);
    let baseline = wave::analyze(&bars, 0.05, None).expect("60 根固定锯齿必须产出结果");
    assert!(baseline.swings.len() >= 3);
    assert!(!baseline.current_wave.wave.is_empty());
    assert!(baseline.fib_levels.contains_key("1.618"));
    assert!(baseline.fib_levels.contains_key("1.272"));
    assert!(baseline.all_waves.len() <= 6);

    let mut overrides: BTreeMap<String, f64> = BTreeMap::new();
    overrides.insert("wave_5_target".to_string(), 0.25);
    overrides.insert("wave_4_retrace".to_string(), 0.75);
    overrides.insert("wave_b_retrace".to_string(), 0.125);
    overrides.insert("unknown_key".to_string(), 99.0);

    let overridden = wave::analyze(&bars, 0.05, Some(&overrides)).unwrap();
    let after = wave::analyze(&bars, 0.05, None).unwrap();

    // 局部系数副本：不改全局，第二次无覆盖调用与基线逐字段一致。
    assert_eq!(baseline, after);
    assert_eq!(overridden.swings, baseline.swings);
    assert_eq!(overridden.current_wave, baseline.current_wave);
    assert_eq!(overridden.fib_levels, baseline.fib_levels);
    assert_eq!(overridden.all_waves, baseline.all_waves);

    // 全局常量未被改写。
    assert_close(wave::FIB_WAVE_5_TARGET, 0.618);
    assert_close(wave::FIB_WAVE_4_RETRACE, 0.382);
    assert_close(wave::FIB_WAVE_B_RETRACE, 0.5);
    assert_close(FibCoefficients::default().wave_5_target, 0.618);
    assert_close(FibCoefficients::default().wave_4_retrace, 0.382);
    assert_close(FibCoefficients::default().wave_b_retrace, 0.5);
}

// ── report 4 ──

#[test]
fn get_prev_next_wave_cycle() {
    let cases = [
        ("1", "C", "2"),
        ("2", "1", "3"),
        ("3", "2", "4"),
        ("4", "3", "5"),
        ("5", "4", "A"),
        ("A", "5", "B"),
        ("B", "A", "C"),
        ("C", "B", "1"),
    ];
    for (w, prev, next) in cases {
        assert_eq!(
            wave_report::get_prev_next_wave(w),
            (prev.to_string(), next.to_string())
        );
    }
    assert_eq!(
        wave_report::get_prev_next_wave("X"),
        ("未知".to_string(), "未知".to_string())
    );
    assert_eq!(
        wave_report::get_prev_next_wave(""),
        ("未知".to_string(), "未知".to_string())
    );
}

#[test]
fn build_fib_support_resistance_equal_price_goes_support() {
    let mut levels: FibLevels = BTreeMap::new();
    levels.insert("start".to_string(), 8.0);
    levels.insert("end".to_string(), 12.0);
    levels.insert("0.382".to_string(), 9.5);
    levels.insert("0.618".to_string(), 10.5);
    levels.insert("1.0".to_string(), 12.0);
    let (support, resistance) = wave_report::build_fib_support_resistance(&levels, 10.0);
    assert_eq!(support, "9.50");
    assert_eq!(resistance, "10.50 / 12.00");

    // 恰好等于当前价 → 计入支撑。
    let mut equal: FibLevels = BTreeMap::new();
    equal.insert("a".to_string(), 10.0);
    equal.insert("b".to_string(), 11.0);
    assert_eq!(
        wave_report::build_fib_support_resistance(&equal, 10.0),
        ("10.00".to_string(), "11.00".to_string())
    );

    // [-3:] / [:3]。
    let mut many: FibLevels = BTreeMap::new();
    for i in 1..=8 {
        many.insert(format!("k{i}"), i as f64);
    }
    assert_eq!(
        wave_report::build_fib_support_resistance(&many, 4.5),
        (
            "2.00 / 3.00 / 4.00".to_string(),
            "5.00 / 6.00 / 7.00".to_string()
        )
    );

    assert_eq!(
        wave_report::build_fib_support_resistance(&FibLevels::new(), 10.0),
        ("无".to_string(), "无".to_string())
    );
}

#[test]
fn explain_and_hint_all_8_plus_default() {
    let explanations = [
        ("1", "bullish", "筑底完成，刚刚启动上涨"),
        ("2", "bullish", "上涨后回踩确认，正常调整"),
        ("3", "bullish", "主升浪，涨幅最大、速度最快的阶段"),
        ("4", "bullish", "上涨途中休整，蓄力后有望再冲高"),
        ("5", "bullish", "上涨末期，动能衰减，追高风险大"),
        ("A", "bearish", "上涨结束，开始下跌调整"),
        ("B", "bearish", "下跌途中的反弹，空间有限"),
        ("C", "bearish", "加速下跌阶段，杀伤力最大"),
    ];
    for (w, t, text) in explanations {
        assert_eq!(wave_report::explain_wave(w, Some(t)), text);
    }
    assert_eq!(wave_report::explain_wave("3", None), "");
    assert_eq!(wave_report::explain_wave("X", Some("bullish")), "");
    assert_eq!(wave_report::explain_wave("3", Some("bearish")), "");

    let hints = [
        ("1", "bullish", "建议: 底部确认后可小仓试探"),
        ("2", "bullish", "建议: 回调企稳是加仓机会"),
        ("3", "bullish", "建议: 持股待涨，不轻易下车"),
        ("4", "bullish", "建议: 耐心持有，等调整结束再加仓"),
        ("5", "bullish", "建议: 逢高减仓，锁定利润"),
        ("A", "bearish", "建议: 止损离场，不要死扛"),
        ("B", "bearish", "建议: 反弹是逃命机会，别追"),
        ("C", "bearish", "建议: 等企稳再考虑入场"),
    ];
    for (w, t, text) in hints {
        assert_eq!(wave_report::wave_action_hint(w, Some(t)), text);
    }
    assert_eq!(
        wave_report::wave_action_hint("X", None),
        "建议: 观望为主，等方向明确"
    );
    assert_eq!(
        wave_report::wave_action_hint("X", Some("bearish")),
        "建议: 观望为主，等方向明确"
    );

    // 历史波段文本行（逐字符）。
    let waves = vec![WaveDetail {
        label: "1浪".to_string(),
        from_date: "2026-09-01".to_string(),
        to_date: "2026-09-10".to_string(),
        duration_days: 5,
        from_price: 10.0,
        to_price: 10.32,
        price_change: 0.32,
        pct_change: 3.2,
        direction: "up".to_string(),
        is_current: true,
    }];
    assert_eq!(
        wave_report::format_wave_history_lines(&waves),
        vec![
            "".to_string(),
            "近期走势:".to_string(),
            "  ↑ 1浪: 09-01->09-10 (5天) +3.2% ←当前位置".to_string(),
        ]
    );
    let mut neg = waves[0].clone();
    neg.duration_days = 0;
    neg.direction = "down".to_string();
    neg.pct_change = -2.5;
    neg.is_current = false;
    assert_eq!(
        wave_report::format_wave_history_lines(&[neg])[2],
        "  ↓ 1浪: 09-01->09-10 (?) -2.5%".to_string()
    );

    // 剩余空间文本行（逐字符）。
    let rs = RemainingSpace {
        target_price: 12.34,
        remaining_pct: 8.5,
        remaining_days_est: 10,
        basis: "斐波那契".to_string(),
    };
    assert_eq!(
        wave_report::format_remaining_space_lines(Some(&rs)),
        vec![
            "".to_string(),
            "剩余空间预估:".to_string(),
            "  目标位: 12.34 (斐波那契)".to_string(),
            "  当前->目标: +8.5%".to_string(),
            "  预计完成: 约10个交易日".to_string(),
        ]
    );
    assert!(wave_report::format_remaining_space_lines(None).is_empty());

    assert_eq!(
        wave_report::resolve_sub_wave(Some(&cw("3", "bullish", 0.7))),
        ("3".to_string(), "".to_string())
    );
    assert_eq!(
        wave_report::resolve_sub_wave(Some(&cw("unknown", "bullish", 0.7))),
        ("".to_string(), "".to_string())
    );
    assert_eq!(
        wave_report::resolve_sub_wave(None),
        ("".to_string(), "".to_string())
    );
}

#[test]
fn format_wave_text_analysis_short_and_unknown() {
    // df is None / empty / len<30 → ""。
    assert_eq!(
        wave_report::format_wave_text_analysis("000001", "平安", "日线", &[]),
        ""
    );
    assert_eq!(
        wave_report::format_wave_text_analysis("000001", "平安", "日线", &make_bars(29)),
        ""
    );
    // 数据足够但 analyze 无结果 → ""。
    assert_eq!(
        wave_report::format_wave_text_analysis("000001", "平安", "日线", &flat_bars(40)),
        ""
    );
    // wave == "unknown" → ""。
    assert_eq!(
        wave_report::format_wave_text_analysis("000001", "平安", "日线", &rising_then_dip_bars(),),
        ""
    );

    // 完整文本卡片：首行逐字符 + 结构 + 确定性。
    let bars = make_bars(60);
    let text = wave_report::format_wave_text_analysis("000001", "平安", "日线", &bars);
    assert!(!text.is_empty());
    assert!(text.starts_with("[波浪分析] 平安 (000001)  日线\n趋势: "));
    assert!(text.contains("浪 | 置信度: "));
    assert!(text.contains("\n价格: "));
    assert!(text.contains("\n支撑: "));
    assert!(text.contains("\n阻力: "));
    assert!(text.lines().last().unwrap().starts_with("建议: "));
    assert_eq!(
        text,
        wave_report::format_wave_text_analysis("000001", "平安", "日线", &bars)
    );
}

// ── chart 2 ──

#[test]
fn plot_len_min80() {
    assert_eq!(wave_report::MAX_PLOT_LEN, 80);
    assert_eq!(wave_report::plot_len(0), 0);
    assert_eq!(wave_report::plot_len(10), 10);
    assert_eq!(wave_report::plot_len(80), 80);
    assert_eq!(wave_report::plot_len(100), 80);
    assert_eq!(wave_report::plot_len(1000), 80);

    // n=100 → start_idx=20、plot_len=80；sub_idx 必须是 [0, 80)。
    let swings = vec![
        sp(19, SwingKind::Trough, 90.0, "2026-01-01"),
        sp(20, SwingKind::Peak, 100.0, "2026-01-02"),
        sp(99, SwingKind::Trough, 95.0, "2026-01-03"),
        sp(100, SwingKind::Peak, 101.0, "2026-01-04"),
    ];
    let valid = wave_report::filter_valid_swings(&swings, 100);
    assert_eq!(valid.len(), 2);
    assert_eq!(valid[0].0, 0);
    assert_eq!(valid[0].1.index, 20);
    assert_eq!(valid[1].0, 79);
    assert_eq!(valid[1].1.index, 99);

    // 浪号循环 + 仅 peak/trough。
    let mut mixed = vec![
        (0usize, sp(20, SwingKind::Peak, 100.0, "2026-01-02")),
        (1usize, sp(25, SwingKind::Current, 99.0, "2026-01-03")),
    ];
    for i in 1..11 {
        mixed.push((i + 1, sp(30 + i, SwingKind::Trough, 90.0, "2026-01-04")));
    }
    let labels = wave_report::build_wave_labels(&mixed);
    assert_eq!(labels.len(), 11);
    assert_eq!(labels[0], (0, "1".to_string()));
    assert_eq!(labels[9], (10, "E".to_string()));
    assert_eq!(labels[10], (11, "1".to_string()));

    let colors = wave_report::fib_color_table();
    assert_eq!(colors.len(), 7);
    assert_eq!(colors.get("0.236").unwrap(), "#59a14f");
    assert_eq!(colors.get("0.382").unwrap(), "#edc948");
    assert_eq!(colors.get("0.500").unwrap(), "#b07aa1");
    assert_eq!(colors.get("0.618").unwrap(), "#e15759");
    assert_eq!(colors.get("0.786").unwrap(), "#9c755f");
    assert_eq!(colors.get("1.272").unwrap(), "#76b7b2");
    assert_eq!(colors.get("1.618").unwrap(), "#ff9da7");
    assert_eq!(wave_report::MARKET_UP_COLOR, "#ff4a4a");
    assert_eq!(wave_report::MARKET_DOWN_COLOR, "#2ca02c");
    assert_eq!(wave_report::WAVE_LABELS.len(), 10);
    assert_eq!(wave_report::FIB_COLORS.len(), 7);
}

#[test]
fn build_chart_spec_deterministic_json() {
    let bars = make_bars(100);
    let swings = wave::detect_zigzag(&bars, 0.05);
    let current = CurrentWave {
        wave: "3".to_string(),
        trend: "bullish".to_string(),
        desc: "主升".to_string(),
        confidence: 0.75,
        rule_check: String::new(),
    };
    let spec = wave_report::build_chart_spec(&bars, &swings, Some(&current));
    let spec2 = wave_report::build_chart_spec(&bars, &swings, Some(&current));
    assert_eq!(spec, spec2);
    assert_eq!(spec.plot_len, 80);
    assert_eq!(spec.start_idx, 20);
    assert!(spec.valid_swings.iter().all(|(idx, _)| *idx < 80));
    assert_eq!(
        spec.info_text,
        "当前位置: 主升\n当前浪号: 3\n趋势类型: 多头/上升\n置信水平: 75%"
    );
    assert_eq!(
        wave_report::build_info_text(None),
        "当前位置: 判断中\n当前浪号: 未知\n趋势类型: 空头/调整\n置信水平: 0%"
    );

    // 产物是确定性 JSON（不是 PNG）。
    let to_json = |s: &wave_report::WaveChartSpec| -> String {
        let valid: Vec<serde_json::Value> = s
            .valid_swings
            .iter()
            .map(|(idx, p)| {
                serde_json::json!({
                    "sub_idx": idx,
                    "index": p.index,
                    "kind": p.kind.as_str(),
                    "price": p.price,
                    "date": p.date,
                })
            })
            .collect();
        let labels: Vec<serde_json::Value> = s
            .wave_labels
            .iter()
            .map(|(idx, label)| serde_json::json!({"sub_idx": idx, "label": label}))
            .collect();
        serde_json::json!({
            "plot_len": s.plot_len,
            "start_idx": s.start_idx,
            "valid_swings": valid,
            "wave_labels": labels,
            "fib_colors": s.fib_colors,
            "info_text": s.info_text,
        })
        .to_string()
    };
    let json_a = to_json(&spec);
    let json_b = to_json(&spec2);
    assert_eq!(json_a, json_b);
    assert!(json_a.contains("\"plot_len\":80"));
    assert!(json_a.contains("\"start_idx\":20"));
    assert!(json_a.contains("\"info_text\":\"当前位置: 主升"));
    assert!(json_a.contains("\"1.618\":\"#ff9da7\""));
}

// ── prediction 3 ──

#[test]
fn profit_loss_pct_zero_guard() {
    assert_close(wave_prediction::profit_loss_pct(110.0, 100.0), 10.0);
    assert_close(wave_prediction::profit_loss_pct(90.0, 100.0), -10.0);
    assert_close(wave_prediction::profit_loss_pct(110.0, 0.0), 0.0);
    assert_close(wave_prediction::success_rate(3, 4), 75.0);
    assert_close(wave_prediction::success_rate(3, 0), 0.0);
    assert_close(wave_prediction::py_round2(0.0), 0.0);
    assert_close(wave_prediction::py_round2(1.234), 1.23);
    assert_close(wave_prediction::py_round2(12.3456), 12.35);
    // 与 CPython round(x, 2) 逐值对拍的边界样本。
    assert_close(wave_prediction::py_round2(2.675), 2.67);
    assert_close(wave_prediction::py_round2(1.005), 1.0);
    assert_close(wave_prediction::py_round2(0.005), 0.01);
    assert_close(wave_prediction::py_round2(12.345), 12.35);
    assert_close(wave_prediction::py_round2(-1.235), -1.24);
    assert_close(wave_prediction::py_round2(8.333333333333334), 8.33);
    assert_close(wave_prediction::py_round2(-1.234), -1.23);
}

#[test]
fn stats_empty_all_zero() {
    assert_eq!(wave_prediction::empty_stats(), PredictionStats::default());
    assert_eq!(wave_prediction::empty_stats().total, 0);
    assert_eq!(wave_prediction::empty_stats().success_rate, 0.0);

    assert_eq!(
        wave_prediction::stats_from_row(10, 3, 2, 1, 4.567, 6),
        PredictionStats {
            total: 10,
            correct: 3,
            wrong: 2,
            partial: 1,
            success_rate: 50.0,
            avg_profit: 4.57,
            verified_count: 6,
        }
    );
    assert_eq!(
        wave_prediction::stats_from_row(5, 0, 0, 0, 0.0, 0).success_rate,
        0.0
    );
    assert_eq!(wave_prediction::unverified_days_modifier(7), "-7 days");
    assert_eq!(wave_prediction::unverified_days_modifier(0), "-0 days");

    // SQL 文本逐字符零容差（对齐 wave_prediction_service.py 原 SQL 展平后文本）。
    assert_eq!(wave_prediction::WAVE_PREDICTIONS_TABLE, "wave_predictions");
    assert_eq!(
        wave_prediction::INSERT_PREDICTION_SQL,
        "INSERT INTO wave_predictions (symbol, wave, trend, confidence, price_at_prediction, target_price, timeframe, notes) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
    );
    assert_eq!(
        wave_prediction::SELECT_PRICE_SQL,
        "SELECT price_at_prediction FROM wave_predictions WHERE id = ?"
    );
    assert_eq!(
        wave_prediction::UPDATE_VERIFY_SQL,
        "UPDATE wave_predictions SET is_verified = TRUE, verification_time = ?, actual_outcome = ?, profit_loss_pct = ?, notes = ? WHERE id = ?"
    );
    let stats_prefix = "SELECT COUNT(*) as total, SUM(CASE WHEN actual_outcome = 'correct' THEN 1 ELSE 0 END) as correct, SUM(CASE WHEN actual_outcome = 'wrong' THEN 1 ELSE 0 END) as wrong, SUM(CASE WHEN actual_outcome = 'partial' THEN 1 ELSE 0 END) as partial, AVG(profit_loss_pct) as avg_profit, COUNT(CASE WHEN is_verified = TRUE THEN 1 END) as verified_count FROM wave_predictions";
    assert_eq!(wave_prediction::STATS_SQL_ALL, stats_prefix);
    assert_eq!(
        wave_prediction::STATS_SQL_SYMBOL,
        format!("{stats_prefix} WHERE symbol = ?")
    );
    let recent_cols = "SELECT id, symbol, prediction_time, wave, trend, confidence, price_at_prediction, target_price, timeframe, is_verified, verification_time, actual_outcome, profit_loss_pct, notes FROM wave_predictions";
    assert_eq!(
        wave_prediction::RECENT_SQL_ALL,
        format!("{recent_cols} ORDER BY prediction_time DESC LIMIT ?")
    );
    assert_eq!(
        wave_prediction::RECENT_SQL_SYMBOL,
        format!("{recent_cols} WHERE symbol = ? ORDER BY prediction_time DESC LIMIT ?")
    );
    assert_eq!(
        wave_prediction::UNVERIFIED_SQL,
        "SELECT id, symbol, prediction_time, wave, trend, confidence, price_at_prediction, target_price, timeframe, notes FROM wave_predictions WHERE is_verified = FALSE AND prediction_time >= datetime('now', ?) ORDER BY prediction_time DESC"
    );
    assert_eq!(
        wave_prediction::PREDICTION_COLUMNS.to_vec(),
        vec![
            "id",
            "symbol",
            "prediction_time",
            "wave",
            "trend",
            "confidence",
            "price_at_prediction",
            "target_price",
            "timeframe",
            "is_verified",
            "verification_time",
            "actual_outcome",
            "profit_loss_pct",
            "notes",
        ]
    );
}

#[test]
fn record_args_notes_exact() {
    let result = WaveAnalysisResult {
        swings: Vec::new(),
        current_wave: CurrentWave {
            wave: "3".to_string(),
            trend: "bullish".to_string(),
            desc: "底部抬高，可能进入上涨阶段".to_string(),
            confidence: 0.7,
            rule_check: "底比底高，趋势转多".to_string(),
        },
        fib_levels: FibLevels::new(),
        all_waves: Vec::new(),
        remaining_space: Some(RemainingSpace {
            target_price: 122.36,
            remaining_pct: 11.2,
            remaining_days_est: 10,
            basis: "浪1幅度×1.618".to_string(),
        }),
    };
    let bars = make_bars(50);
    let input = wave_prediction::build_record_args(&result, &bars, "sz000001", "daily");
    assert_eq!(input.symbol, "sz000001");
    assert_eq!(input.wave, "3");
    assert_eq!(input.trend, "bullish");
    assert_close(input.confidence, 0.7);
    assert_close(input.price_at_prediction, bars[49].close);
    assert_eq!(input.target_price, Some(122.36));
    assert_eq!(input.timeframe, "daily");
    assert_eq!(input.notes, "自动记录: 主升浪，涨幅最大、速度最快的阶段");

    let mut no_space = result.clone();
    no_space.remaining_space = None;
    assert_eq!(
        wave_prediction::build_record_args(&no_space, &bars, "sh600000", "weekly").target_price,
        None
    );
    let mut unknown = result.clone();
    unknown.current_wave.wave = "X".to_string();
    assert_eq!(
        wave_prediction::build_record_args(&unknown, &bars, "sh600000", "daily").notes,
        "自动记录: "
    );
}

// ── store 2 ──

#[test]
fn wave_predictions_14cols_3indexes() {
    let db = store::StockStore::open_in_memory().unwrap();
    let conn = db.connection();
    let integrity = store::wave_predictions_integrity(conn).unwrap();
    assert_eq!(integrity.column_count, 14);
    assert_eq!(
        integrity.column_names,
        wave_prediction::PREDICTION_COLUMNS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        integrity.index_names,
        vec![
            "idx_wp_symbol".to_string(),
            "idx_wp_time".to_string(),
            "idx_wp_verified".to_string(),
        ]
    );
    assert_eq!(integrity.row_count, 0);

    // 空表 7 字段全 0，不报错。
    assert_eq!(
        store::wave_prediction_stats(conn, None).unwrap(),
        PredictionStats::default()
    );
    assert_eq!(
        store::wave_prediction_stats(conn, Some("sz000001")).unwrap(),
        PredictionStats::default()
    );
    assert!(store::recent_wave_predictions(conn, None, 10)
        .unwrap()
        .is_empty());
    assert!(store::unverified_wave_predictions(conn, 7)
        .unwrap()
        .is_empty());
}

#[test]
fn wave_predictions_memory_crud_roundtrip() {
    let db = store::StockStore::open_in_memory().unwrap();
    let conn = db.connection();

    let input1 = PredictionInput {
        symbol: "sz000001".to_string(),
        wave: "3".to_string(),
        trend: "bullish".to_string(),
        confidence: 0.75,
        price_at_prediction: 100.0,
        target_price: Some(122.36),
        timeframe: "daily".to_string(),
        notes: "自动记录: 主升浪".to_string(),
    };
    let input2 = PredictionInput {
        symbol: "sh600000".to_string(),
        wave: "C".to_string(),
        trend: "bearish".to_string(),
        confidence: 0.55,
        price_at_prediction: 50.0,
        target_price: None,
        timeframe: "weekly".to_string(),
        notes: String::new(),
    };
    let id1 = store::record_wave_prediction(conn, &input1).unwrap();
    let id2 = store::record_wave_prediction(conn, &input2).unwrap();
    assert_eq!(id1, 1);
    assert_eq!(id2, 2);

    let rows: Vec<PredictionRow> =
        store::recent_wave_predictions(conn, Some("sz000001"), 10).unwrap();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!(r.id, id1);
    assert_eq!(r.symbol, "sz000001");
    assert!(r.prediction_time.is_some());
    assert_eq!(r.wave.as_deref(), Some("3"));
    assert_eq!(r.trend.as_deref(), Some("bullish"));
    assert_close(r.confidence.unwrap(), 0.75);
    assert_close(r.price_at_prediction.unwrap(), 100.0);
    assert_eq!(r.target_price, Some(122.36));
    assert_eq!(r.timeframe.as_deref(), Some("daily"));
    assert_eq!(r.is_verified, Some(0));
    assert_eq!(r.verification_time, None);
    assert_eq!(r.actual_outcome, None);
    assert_eq!(r.profit_loss_pct, None);
    assert_eq!(r.notes.as_deref(), Some("自动记录: 主升浪"));
    assert_eq!(
        store::recent_wave_predictions(conn, None, 10)
            .unwrap()
            .len(),
        2
    );

    // verify：now_iso 注入固定值；查不到 id → false。
    assert!(store::verify_wave_prediction(
        conn,
        id1,
        "correct",
        110.0,
        "复盘",
        "2026-03-10T10:00:00",
    )
    .unwrap());
    assert!(
        !store::verify_wave_prediction(conn, 9999, "wrong", 1.0, "", "2026-03-10T10:00:00")
            .unwrap()
    );
    let verified = store::recent_wave_predictions(conn, Some("sz000001"), 10).unwrap();
    let v = &verified[0];
    assert_eq!(v.is_verified, Some(1));
    assert_eq!(v.verification_time.as_deref(), Some("2026-03-10T10:00:00"));
    assert_eq!(v.actual_outcome.as_deref(), Some("correct"));
    assert_close(v.profit_loss_pct.unwrap(), 10.0);
    assert_eq!(v.notes.as_deref(), Some("复盘"));

    assert_eq!(
        store::wave_prediction_stats(conn, None).unwrap(),
        PredictionStats {
            total: 2,
            correct: 1,
            wrong: 0,
            partial: 0,
            success_rate: 100.0,
            avg_profit: 10.0,
            verified_count: 1,
        }
    );
    assert_eq!(
        store::wave_prediction_stats(conn, Some("nonexistent")).unwrap(),
        PredictionStats::default()
    );

    // 极端固定 prediction_time 样本，保证 datetime('now', ?) 结果确定。
    conn.execute(
        "INSERT INTO wave_predictions (symbol, wave, trend, prediction_time, is_verified) VALUES (?1, ?2, ?3, ?4, 0)",
        rusqlite::params!["sz000001", "1", "bullish", "2000-01-01 00:00:00"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO wave_predictions (symbol, wave, trend, prediction_time, is_verified) VALUES (?1, ?2, ?3, ?4, 0)",
        rusqlite::params!["sz000001", "5", "bullish", "2999-12-31 00:00:00"],
    )
    .unwrap();
    let unverified = store::unverified_wave_predictions(conn, 7).unwrap();
    assert!(unverified
        .iter()
        .any(|r| r.prediction_time.as_deref() == Some("2999-12-31 00:00:00")));
    assert!(!unverified
        .iter()
        .any(|r| r.prediction_time.as_deref() == Some("2000-01-01 00:00:00")));
    assert_eq!(
        store::wave_predictions_integrity(conn).unwrap().row_count,
        4
    );
}
