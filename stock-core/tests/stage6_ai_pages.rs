//! 阶段 6 页面解读（波浪 / 指标）：证据快照、提示词请求体、通用 AiNote 解析与排版。

use std::collections::BTreeMap;

use stock_core::ai::{
    format_ai_note, indicator_ai_evidence, indicator_ai_request_body, normalize_ai_note,
    parse_ai_note, wave_ai_evidence, wave_ai_request_body, AiConfig, AiNote, IndicatorAiInput,
};
use stock_core::indicator_lab::{BacktestReport, Divergence, DivergenceKind, EventOutcome};
use stock_core::wave::{
    CurrentWave, RemainingSpace, SwingKind, SwingPoint, WaveAnalysisResult, WaveBar, WaveDetail,
};

fn sample_result() -> WaveAnalysisResult {
    let swings = (0..10)
        .map(|i| SwingPoint {
            index: i,
            kind: if i % 2 == 0 {
                SwingKind::Trough
            } else {
                SwingKind::Peak
            },
            price: 10.0 + i as f64,
            date: format!("2026-01-{:02}", i + 1),
            date_days: None,
        })
        .collect();
    let all_waves = (0..8)
        .map(|i| WaveDetail {
            label: format!("升{}", i + 1),
            from_date: format!("2026-01-{:02}", i + 1),
            to_date: format!("2026-01-{:02}", i + 2),
            duration_days: 1,
            from_price: 10.0,
            to_price: 11.0,
            price_change: 1.0,
            pct_change: 10.0,
            direction: "up".to_string(),
            is_current: i == 7,
        })
        .collect();
    let mut fib_levels = BTreeMap::new();
    fib_levels.insert("0.5".to_string(), 10.5);
    fib_levels.insert("end".to_string(), 12.0);
    WaveAnalysisResult {
        swings,
        current_wave: CurrentWave {
            wave: "3".to_string(),
            trend: "bullish".to_string(),
            desc: "第三浪上升".to_string(),
            confidence: 0.62,
            rule_check: "规则满足".to_string(),
        },
        fib_levels,
        all_waves,
        remaining_space: Some(RemainingSpace {
            target_price: 15.0,
            remaining_pct: 20.0,
            remaining_days_est: 5,
            basis: "1.618 延伸".to_string(),
        }),
    }
}

fn sample_wave_evidence() -> stock_core::ai::WaveAiEvidence {
    let bars = vec![
        WaveBar::new(12.0, 9.0, 10.0, "2026-01-09"),
        WaveBar::new(12.5, 9.0, 11.0, "2026-01-10"),
    ];
    wave_ai_evidence(
        "sh600000",
        "浦发银行",
        "日线",
        false,
        &bars,
        &sample_result(),
        None,
    )
}

#[test]
fn wave_evidence_takes_recent_window_and_keeps_structure() {
    let ev = sample_wave_evidence();
    assert_eq!(ev.code, "sh600000");
    assert_eq!(ev.name, "浦发银行");
    assert_eq!(ev.period, "日线");
    assert!(!ev.subwave);
    assert_eq!(ev.data_as_of, "2026-01-10");
    assert_eq!(ev.bar_count, 2);
    assert_eq!(ev.latest_close, 11.0);
    assert!((ev.latest_change_pct.unwrap() - 10.0).abs() < 1e-9);
    assert_eq!(ev.wave, "3");
    assert_eq!(ev.trend, "bullish");
    assert_eq!(ev.confidence, 0.62);
    assert_eq!(ev.description, "第三浪上升");
    assert_eq!(ev.rule_check, "规则满足");
    assert_eq!(ev.fib_levels.get("end"), Some(&12.0));
    let space = ev.remaining_space.as_ref().unwrap();
    assert_eq!(space.target_price, 15.0);
    assert_eq!(space.remaining_days_est, 5);
    assert!(ev.sub_wave.is_none());
    assert_eq!(ev.recent_swings.len(), 8);
    // 10 个摆动点取最后 8 个，并保持时间升序。
    assert_eq!(ev.recent_swings[0].date, "2026-01-03");
    assert_eq!(ev.recent_swings[7].date, "2026-01-10");
    assert_eq!(ev.recent_swings[7].kind, "peak");
    assert_eq!(ev.recent_swings[0].kind, "trough");
    assert_eq!(ev.recent_segments.len(), 6);
    assert_eq!(ev.recent_segments[0].label, "升3");
    assert_eq!(ev.recent_segments[5].label, "升8");
    assert!(ev.recent_segments[5].is_current);
    assert_eq!(ev.recent_segments[0].pct_change, 10.0);
}

#[test]
fn wave_request_body_uses_note_schema_and_evidence() {
    let cfg = AiConfig::default();
    let ev = sample_wave_evidence();
    let body = wave_ai_request_body(&ev, &cfg);
    assert_eq!(body["model"], serde_json::json!("qwen4-35b-a3b-compact"));
    assert_eq!(body["max_tokens"], serde_json::json!(2000));
    assert_eq!(body["temperature"], serde_json::json!(0.2));
    assert_eq!(
        body["response_format"]["json_schema"]["name"],
        serde_json::json!("wave_ai_note")
    );
    assert_eq!(
        body["response_format"]["json_schema"]["strict"],
        serde_json::json!(true)
    );
    assert_eq!(
        body["messages"][0]["content"],
        serde_json::json!(stock_core::ai::WAVE_AI_SYSTEM_PROMPT)
    );
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("sh600000"));
    assert!(user.contains("第三浪上升"));
    let schema = &body["response_format"]["json_schema"]["schema"];
    assert_eq!(schema["additionalProperties"], serde_json::json!(false));
    assert_eq!(
        schema["properties"]["points"]["maxItems"],
        serde_json::json!(4)
    );
    assert_eq!(
        schema["properties"]["risks"]["maxItems"],
        serde_json::json!(3)
    );
    assert_eq!(schema["required"].as_array().unwrap().len(), 4);
}

#[test]
fn parse_ai_note_truncates_normalizes_and_reads_fenced_json() {
    let raw = r#"{"conclusion":" 测试结论 ","points":[" a "," ","b","c","d","e"],"risks":["r1","r2","r3","r4"],"invalidation":"  "}"#;
    let tick = char::from_u32(96).unwrap();
    let fence: String = std::iter::repeat_n(tick, 3).collect();
    let fenced = format!("{fence}json\n{raw}\n{fence}");
    let note = parse_ai_note(&fenced).unwrap();
    assert_eq!(note.conclusion, "测试结论");
    assert_eq!(note.points, vec!["a", "b", "c", "d"]);
    assert_eq!(note.risks, vec!["r1", "r2", "r3"]);
    assert_eq!(note.invalidation, "未提供");

    let empty =
        parse_ai_note(r#"{"conclusion":"","points":[],"risks":[],"invalidation":""}"#).unwrap();
    assert_eq!(empty.conclusion, "模型未给出结论");
    assert!(empty.points.is_empty());
    assert_eq!(empty.invalidation, "未提供");

    assert!(parse_ai_note("not json").is_err());
    assert!(parse_ai_note("{}").is_ok());
}

#[test]
fn format_ai_note_matches_layout() {
    let note = normalize_ai_note(AiNote {
        conclusion: "结论X".to_string(),
        points: vec!["a".to_string(), "b".to_string()],
        risks: vec![],
        invalidation: "未提供".to_string(),
    });
    assert_eq!(
        format_ai_note(&note),
        "结论X\n依据：\n1. a\n2. b\n风险：无\n失效/局限：未提供"
    );
}

fn sample_divergence(kind: DivergenceKind, date: &str) -> Divergence {
    Divergence {
        kind,
        confirmed_index: 5,
        signal_date: date.to_string(),
        first_date: "2026-01-01".to_string(),
        second_date: date.to_string(),
        first_index: 2,
        second_index: 5,
        price1: 10.0,
        price2: 9.0,
        hist1: -0.1,
        hist2: -0.2,
        atr: 0.3,
    }
}

fn sample_report() -> BacktestReport {
    let older = EventOutcome {
        signal: sample_divergence(DivergenceKind::Bottom, "2026-02-01"),
        entry_date: None,
        entry_price: None,
        exit_date: None,
        exit_price: None,
        gross_return_pct: None,
        net_return_pct: None,
        benchmark_return_pct: None,
        excess_pct: None,
        max_adverse_pct: None,
        max_favourable_pct: None,
    };
    let newer = EventOutcome {
        signal: sample_divergence(DivergenceKind::Top, "2026-03-01"),
        entry_date: Some("2026-03-02".to_string()),
        entry_price: Some(10.0),
        exit_date: Some("2026-03-10".to_string()),
        exit_price: Some(9.0),
        gross_return_pct: Some(-10.0),
        net_return_pct: Some(-10.3),
        benchmark_return_pct: Some(-1.0),
        excess_pct: Some(-9.3),
        max_adverse_pct: Some(-12.0),
        max_favourable_pct: Some(1.0),
    };
    BacktestReport {
        events: vec![older, newer],
        evaluated: 1,
        pending: 1,
        wins: 0,
        win_rate_pct: Some(0.0),
        mean_net_pct: Some(-10.3),
        median_net_pct: Some(-10.3),
        mean_benchmark_pct: Some(-1.0),
        mean_excess_pct: Some(-9.3),
        worst_adverse_pct: Some(-12.0),
        best_favourable_pct: Some(1.0),
    }
}

#[test]
fn indicator_evidence_maps_readings_review_and_latest_events() {
    let ev = indicator_ai_evidence(
        IndicatorAiInput {
            code: "sh600000",
            name: "浦发银行",
            data_as_of: "2026-03-10",
            bar_count: 350,
            close: 10.5,
            change_pct: 1.2,
            rsi14: Some(55.5),
            atr14: Some(0.31),
            macd_hist: Some(0.012),
            rule_name: "均衡",
            rule_note: "摆点3",
            rule_version: "v1",
            horizon_days: 5,
            pending: Some(DivergenceKind::Bottom),
        },
        &sample_report(),
    );
    assert_eq!(ev.code, "sh600000");
    assert_eq!(ev.data_as_of, "2026-03-10");
    assert_eq!(ev.bar_count, 350);
    assert_eq!(ev.close, 10.5);
    assert_eq!(ev.change_pct, 1.2);
    assert_eq!(ev.rsi14, Some(55.5));
    assert_eq!(ev.atr14, Some(0.31));
    assert_eq!(ev.macd_hist, Some(0.012));
    assert_eq!(ev.rule_name, "均衡");
    assert_eq!(ev.rule_version, "v1");
    assert_eq!(ev.horizon_days, 5);
    assert_eq!(ev.pending_divergence, "bottom");
    assert_eq!(ev.review.events, 2);
    assert_eq!(ev.review.evaluated, 1);
    assert_eq!(ev.review.pending, 1);
    assert_eq!(ev.review.benchmark_matched, 1);
    assert_eq!(ev.review.mean_net_pct, Some(-10.3));
    assert!(ev.review.small_sample);
    assert!(ev.review.sample_note.contains("少于 20 笔"));
    // 新的在前；未结算事件只有信号字段。
    assert_eq!(ev.recent_events.len(), 2);
    assert_eq!(ev.recent_events[0].kind, "顶背离");
    assert!(ev.recent_events[0].evaluated);
    assert_eq!(ev.recent_events[0].net_return_pct, Some(-10.3));
    assert_eq!(ev.recent_events[0].bars_between, 3);
    assert_eq!(ev.recent_events[1].kind, "底背离");
    assert!(!ev.recent_events[1].evaluated);
    assert!(ev.recent_events[1].entry_date.is_none());
    let value = serde_json::to_value(&ev).unwrap();
    assert!(value["recent_events"][1].get("net_return_pct").is_none());
    assert_eq!(value["pending_divergence"], serde_json::json!("bottom"));
}

#[test]
fn indicator_evidence_keeps_latest_four_events_and_none_pending() {
    let mut report = sample_report();
    let base = report.events[1].clone();
    report.events = (0..6)
        .map(|i| {
            let mut e = base.clone();
            e.signal.signal_date = format!("2026-04-0{}", i + 1);
            e
        })
        .collect();
    report.evaluated = 25;
    report.pending = 0;
    let ev = indicator_ai_evidence(
        IndicatorAiInput {
            code: "sh600000",
            name: "",
            data_as_of: "2026-04-06",
            bar_count: 100,
            close: 9.0,
            change_pct: -1.0,
            rsi14: None,
            atr14: None,
            macd_hist: None,
            rule_name: "谨慎",
            rule_note: "",
            rule_version: "v2",
            horizon_days: 10,
            pending: None,
        },
        &report,
    );
    assert_eq!(ev.recent_events.len(), 4);
    assert_eq!(ev.recent_events[0].signal_date, "2026-04-06");
    assert_eq!(ev.recent_events[3].signal_date, "2026-04-03");
    assert_eq!(ev.pending_divergence, "none");
    assert!(!ev.review.small_sample);
    assert!(ev.review.sample_note.contains("样本外验证"));
    assert_eq!(ev.recent_events[0].kind, "顶背离");
}

#[test]
fn indicator_request_body_uses_note_schema_and_prompt() {
    let ev = indicator_ai_evidence(
        IndicatorAiInput {
            code: "sz000001",
            name: "平安银行",
            data_as_of: "2026-03-10",
            bar_count: 350,
            close: 10.0,
            change_pct: 0.5,
            rsi14: Some(50.0),
            atr14: Some(0.2),
            macd_hist: Some(-0.01),
            rule_name: "均衡",
            rule_note: "摆点3",
            rule_version: "v1",
            horizon_days: 5,
            pending: None,
        },
        &sample_report(),
    );
    let body = indicator_ai_request_body(&ev, &AiConfig::default());
    assert_eq!(body["max_tokens"], serde_json::json!(2000));
    assert_eq!(
        body["response_format"]["json_schema"]["name"],
        serde_json::json!("indicator_ai_note")
    );
    let user = body["messages"][1]["content"].as_str().unwrap();
    assert!(user.contains("sz000001"));
    assert!(user.contains("平安银行"));
    assert_eq!(
        body["messages"][0]["content"],
        serde_json::json!(stock_core::ai::INDICATOR_AI_SYSTEM_PROMPT)
    );
    assert!(stock_core::ai::INDICATOR_AI_SYSTEM_PROMPT.contains("背离雏形"));
}
