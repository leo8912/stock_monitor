//! 阶段 6：AI 解读纯逻辑测试（桌面层新能力，无 Python 真源，不做 parity）。

use chrono::NaiveDateTime;
use stock_core::calc::SealKind;
use stock_core::seal_alert::{SealAlertEvent, SealAlertKind};
use stock_core::{
    ai_toast_title, evidence_from_event, format_ai_body, normalize, parse_interpretation,
    request_body, user_prompt, AiBias, AiConfig, AiEvidence, AiInterpretation, AI_RESPONSE_SCHEMA,
    DEFAULT_AI_ENDPOINT, DEFAULT_AI_MAX_TOKENS, DEFAULT_AI_MODEL, DEFAULT_AI_TIMEOUT_SECS,
    SYSTEM_PROMPT,
};

fn sample_event() -> SealAlertEvent {
    SealAlertEvent {
        code: "sh600519".to_string(),
        name: "贵州茅台".to_string(),
        kind: SealAlertKind::SealDecay,
        side: SealKind::Up,
        ts: NaiveDateTime::parse_from_str("2026-12-23 10:30:00", "%Y-%m-%d %H:%M:%S").unwrap(),
        seal_peak: 12_000_000.0,
        seal_now: 3_600_000.0,
        decay_ratio: 0.7,
        net_outflow_amt: 21_000_000.0,
        open_times: 2,
    }
}

fn sample_evidence() -> AiEvidence {
    evidence_from_event(&sample_event(), Some(152.3), Some(6.35))
}

#[test]
fn evidence_from_event_maps_fields_and_sides() {
    let ev = sample_evidence();
    assert_eq!(ev.code, "sh600519");
    assert_eq!(ev.name, "贵州茅台");
    assert_eq!(ev.kind, "SEAL_DECAY");
    assert_eq!(ev.side, "涨停");
    assert!((ev.seal_peak - 12_000_000.0).abs() < 1e-9);
    assert!((ev.decay_ratio - 0.7).abs() < 1e-9);
    assert_eq!(ev.open_times, 2);
    assert_eq!(ev.price, Some(152.3));
    assert_eq!(ev.change_pct, Some(6.35));

    let mut down = sample_event();
    down.side = SealKind::Down;
    down.kind = SealAlertKind::OpenBoard;
    let ev2 = evidence_from_event(&down, None, None);
    assert_eq!(ev2.side, "跌停");
    assert_eq!(ev2.kind, "OPEN_BOARD");
    assert_eq!(ev2.price, None);
    assert_eq!(ev2.change_pct, None);
}

#[test]
fn evidence_rejects_non_finite_price() {
    let ev = evidence_from_event(&sample_event(), Some(f64::NAN), Some(f64::INFINITY));
    assert_eq!(ev.price, None);
    assert_eq!(ev.change_pct, None);
}

#[test]
fn request_body_carries_schema_prompt_and_evidence() {
    let cfg = AiConfig::default();
    let body = request_body(&sample_evidence(), &cfg);
    assert_eq!(body["model"], DEFAULT_AI_MODEL);
    assert_eq!(body["temperature"], 0.2);
    assert_eq!(body["max_tokens"], cfg.max_tokens);
    let msgs = body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], "system");
    assert!(msgs[0]["content"]
        .as_str()
        .unwrap()
        .contains("绝不提及或推测账户资金"));
    let user = msgs[1]["content"].as_str().unwrap();
    assert!(user.contains("盘面数据（JSON）"));
    assert!(user.contains("SEAL_DECAY"));
    assert!(user.contains("贵州茅台"));
    let rf = &body["response_format"];
    assert_eq!(rf["type"], "json_schema");
    assert_eq!(rf["json_schema"]["name"], "ai_interpret");
    assert_eq!(rf["json_schema"]["strict"], true);
    assert_eq!(rf["json_schema"]["schema"]["type"], "object");
}

#[test]
fn ai_response_schema_is_valid_json_with_required_fields() {
    let v: serde_json::Value =
        serde_json::from_str(AI_RESPONSE_SCHEMA).expect("AI_RESPONSE_SCHEMA 必须是合法 JSON");
    let required = v["required"].as_array().unwrap();
    for key in [
        "conclusion",
        "bias",
        "confidence",
        "reasons",
        "risks",
        "invalidation",
    ] {
        assert!(required.iter().any(|r| r == key), "missing required: {key}");
    }
    assert_eq!(v["additionalProperties"], false);
    assert_eq!(v["properties"]["bias"]["enum"].as_array().unwrap().len(), 3);
}

#[test]
fn parse_interpretation_accepts_plain_json() {
    let text = r#"{"conclusion": "封单缩水加速，短线分歧加大", "bias": "neutral", "confidence": 0.62, "reasons": ["缩水比 0.70", "净撤离 2100 万"], "risks": ["若回封则判断失效"], "invalidation": "十分钟内回封"}"#;
    let r = parse_interpretation(text).unwrap();
    assert_eq!(r.conclusion, "封单缩水加速，短线分歧加大");
    assert_eq!(r.bias, AiBias::Neutral);
    assert!((r.confidence - 0.62).abs() < 1e-9);
    assert_eq!(r.reasons.len(), 2);
    assert_eq!(r.invalidation, "十分钟内回封");
}

#[test]
fn parse_interpretation_strips_code_fence() {
    let text = "```json\n{\"conclusion\":\"开板\",\"bias\":\"bearish\",\"confidence\":0.8,\"reasons\":[],\"risks\":[],\"invalidation\":\"\"}\n```";
    let r = parse_interpretation(text).unwrap();
    assert_eq!(r.bias, AiBias::Bearish);
    assert_eq!(r.invalidation, "未提供");
}

#[test]
fn parse_interpretation_extracts_json_from_prose() {
    let text = "好的，这是我的分析：{\"conclusion\":\"观察\",\"bias\":\"neutral\",\"confidence\":0.5,\"reasons\":[],\"risks\":[],\"invalidation\":\"x\"} 以上。";
    let r = parse_interpretation(text).unwrap();
    assert_eq!(r.conclusion, "观察");
}

#[test]
fn parse_interpretation_rejects_missing_json() {
    assert!(parse_interpretation("没有任何 JSON").is_err());
    assert!(parse_interpretation("").is_err());
}

#[test]
fn normalize_clamps_confidence_and_caps_items() {
    let raw = AiInterpretation {
        conclusion: "  ".to_string(),
        bias: "BULLISH".to_string(),
        confidence: 1.7,
        reasons: vec!["a".into(), " b ".into(), "".into(), "c".into(), "d".into()],
        risks: vec![],
        invalidation: "".into(),
    };
    let r = normalize(raw);
    assert_eq!(r.conclusion, "模型未给出结论");
    assert_eq!(r.bias, AiBias::Bullish);
    assert!((r.confidence - 1.0).abs() < 1e-9);
    assert_eq!(r.reasons, vec!["a", "b", "c"]);
    assert_eq!(r.risks.len(), 0);
    assert_eq!(r.invalidation, "未提供");

    let raw2 = AiInterpretation {
        conclusion: "x".into(),
        bias: "weird".into(),
        confidence: f64::NAN,
        reasons: vec![],
        risks: vec![],
        invalidation: "y".into(),
    };
    let r2 = normalize(raw2);
    assert_eq!(r2.bias, AiBias::Neutral);
    assert!((r2.confidence - 0.5).abs() < 1e-9);
}

#[test]
fn format_ai_body_matches_layout() {
    let r = normalize(AiInterpretation {
        conclusion: "封单缩水加速".into(),
        bias: "bearish".into(),
        confidence: 0.7,
        reasons: vec!["缩水比 0.70".into()],
        risks: vec!["资金撤离".into()],
        invalidation: "回封".into(),
    });
    let body = format_ai_body(&r);
    let want =
        "封单缩水加速\n倾向：看空（置信 70%）\n依据：1. 缩水比 0.70\n风险：1. 资金撤离\n失效：回封";
    assert_eq!(body, want);

    let empty = normalize(AiInterpretation {
        conclusion: "c".into(),
        bias: "neutral".into(),
        confidence: 0.0,
        reasons: vec![],
        risks: vec![],
        invalidation: "i".into(),
    });
    assert!(format_ai_body(&empty).contains("依据：无"));
    assert!(format_ai_body(&empty).contains("风险：无"));
}

#[test]
fn ai_toast_title_prefers_name_falls_back_to_code() {
    assert_eq!(
        ai_toast_title("sh600519", "贵州茅台"),
        "🤖 AI解读: 贵州茅台 (sh600519)"
    );
    assert_eq!(ai_toast_title("sh600519", "  "), "🤖 AI解读: sh600519");
}

#[test]
fn config_defaults_and_prompts_expose_public_consts() {
    let cfg = AiConfig::default();
    assert_eq!(cfg.endpoint, DEFAULT_AI_ENDPOINT);
    assert_eq!(cfg.model, DEFAULT_AI_MODEL);
    assert_eq!(cfg.max_tokens, DEFAULT_AI_MAX_TOKENS);
    assert_eq!(cfg.timeout_secs, DEFAULT_AI_TIMEOUT_SECS);
    assert!(SYSTEM_PROMPT.contains("不超过 40 字"));
    assert!(SYSTEM_PROMPT.contains("不要编数字"));
    assert!(user_prompt(&sample_evidence()).starts_with("盘面数据（JSON）：{"));
}
