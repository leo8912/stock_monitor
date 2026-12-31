//! AI 解读纯逻辑（阶段 6 新增；桌面层新能力，无 Python 真源对应，不做 parity 对拍）。
//!
//! 职责链：封单预警事件 → 紧凑证据快照 → 组装 OpenAI 兼容 `/chat/completions`
//! 请求体（`response_format = json_schema` 强约束输出）→ 解析并校验模型回答 →
//! 排版弹窗文案。
//!
//! **本模块只含纯函数：不发 HTTP、不读时钟、不落盘**（与 [`crate::notify`] 同等
//! 硬约束）。HTTP 客户端与触发编排放在 `stock-app/src/ai.rs`。
//!
//! 防幻觉约束（对齐 PanWatch 调研结论的裁剪版）：
//! - 模型只看本地行情与事件数据，提示词禁止提及/推测账户资金与持仓；
//! - 只输出倾向与风险，不给具体买卖数量或操作指令；
//! - 解析层做归一化兜底（越界置信度收敛、空结论兜底、条数截断），
//!   失败时调用方静默降级为纯规则提醒，不影响原有弹窗。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 默认 AI 端点：用户本机离线模型（2026-12-23 实测 `GET /v1/models` 唯一 id）。
pub const DEFAULT_AI_ENDPOINT: &str = "http://127.0.0.1:47831/v1";
/// 默认模型 id。
pub const DEFAULT_AI_MODEL: &str = "qwen4-35b-a3b-compact";
/// 输出 token 预算。该模型是思考型：思考 token 也计入输出预算，
/// 给小预算会返回空正文（2026-12-23 实测 16/64 token 下 content 为空或 502）。
pub const DEFAULT_AI_MAX_TOKENS: u32 = 1200;
/// 单次调用超时（秒）。混合推理下 300~500 字正文预估 15~40 秒，留足余量。
pub const DEFAULT_AI_TIMEOUT_SECS: u64 = 90;

/// AI 解读运行参数（`stock-app` 从 `AppConfig` 的 `ai_*` 字段构造）。
#[derive(Debug, Clone, PartialEq)]
pub struct AiConfig {
    /// OpenAI 兼容端点根，如 `http://127.0.0.1:47831/v1`（仅支持 http，本机不走 TLS）。
    pub endpoint: String,
    /// 模型 id。
    pub model: String,
    /// 输出 token 预算（含思考）。
    pub max_tokens: u32,
    /// 单次调用超时（秒）。
    pub timeout_secs: u64,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_AI_ENDPOINT.to_string(),
            model: DEFAULT_AI_MODEL.to_string(),
            max_tokens: DEFAULT_AI_MAX_TOKENS,
            timeout_secs: DEFAULT_AI_TIMEOUT_SECS,
        }
    }
}

/// 喂给模型的证据快照。全部来自本地行情与预警事件，**不含任何账户信息**
/// （PanWatch 的 `market_input` 同款思路：模型只知道盘面，不知道资金）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiEvidence {
    /// 股票代码（带市场前缀，如 `sh600519`）。
    pub code: String,
    /// 股票名称（可能为空）。
    pub name: String,
    /// 事件类型：`SEAL_DECAY`（封单骤减）或 `OPEN_BOARD`（开板）。
    pub kind: String,
    /// 封单方向：`涨停` / `跌停`。
    pub side: String,
    /// 窗口峰值封单量（股）。
    pub seal_peak: f64,
    /// 当前封单量（股）。
    pub seal_now: f64,
    /// 缩水比 R（0..1）。
    pub decay_ratio: f64,
    /// 估算净撤离额（元）。
    pub net_outflow_amt: f64,
    /// 本次封板内累计开板次数。
    pub open_times: u32,
    /// 现价（元）；行情缺失为 `None`。
    pub price: Option<f64>,
    /// 涨跌幅（%）；行情缺失为 `None`。
    pub change_pct: Option<f64>,
}

impl AiEvidence {
    /// 紧凑证据 JSON（用户消息正文）。
    pub fn to_evidence_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// 从封单预警事件构造证据快照。
pub fn evidence_from_event(
    event: &crate::seal_alert::SealAlertEvent,
    price: Option<f64>,
    change_pct: Option<f64>,
) -> AiEvidence {
    AiEvidence {
        code: event.code.clone(),
        name: event.name.clone(),
        kind: event.kind.as_str().to_string(),
        side: match event.side {
            crate::calc::SealKind::Up => "涨停",
            crate::calc::SealKind::Down => "跌停",
        }
        .to_string(),
        seal_peak: event.seal_peak,
        seal_now: event.seal_now,
        decay_ratio: event.decay_ratio,
        net_outflow_amt: event.net_outflow_amt,
        open_times: event.open_times,
        price: price.filter(|v| v.is_finite() && *v > 0.0),
        change_pct: change_pct.filter(|v| v.is_finite()),
    }
}

/// 系统提示词：角色 + 防幻觉约束 + 输出口径。
pub const SYSTEM_PROMPT: &str = "\
你是 A 股盘面解读助手。只依据用户给出的盘面数据解读本次封单异动，不要臆造数据之外的任何信息。\n\
硬性约束：\n\
1. 绝不提及或推测账户资金、持仓数量、可用资金、购买力；\n\
2. 不给出具体买卖数量或操作指令，只给倾向（看多/中性/看空）与风险；\n\
3. conclusion 不超过 40 字；reasons 与 risks 各不超过 3 条，每条不超过 30 字；\n\
4. invalidation 写清楚“什么情况出现说明这个判断不再成立”；\n\
5. 数据缺失（null）就如实说证据不足，不要编数字。";

/// 输出 JSON Schema（strict；端点实测支持 `json_schema` 强约束输出）。
pub const AI_RESPONSE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "conclusion": {"type": "string", "description": "一句话结论，不超过 40 字"},
    "bias": {"type": "string", "enum": ["bullish", "neutral", "bearish"]},
    "confidence": {"type": "number", "minimum": 0, "maximum": 1},
    "reasons": {"type": "array", "items": {"type": "string"}, "maxItems": 3},
    "risks": {"type": "array", "items": {"type": "string"}, "maxItems": 3},
    "invalidation": {"type": "string", "description": "判断失效条件"}
  },
  "required": ["conclusion", "bias", "confidence", "reasons", "risks", "invalidation"],
  "additionalProperties": false
}"#;

/// 组装 `/chat/completions` 请求体（纯函数；发送由 stock-app 完成）。
pub fn request_body(evidence: &AiEvidence, cfg: &AiConfig) -> serde_json::Value {
    let schema: serde_json::Value =
        serde_json::from_str(AI_RESPONSE_SCHEMA).expect("AI_RESPONSE_SCHEMA 必须是合法 JSON");
    serde_json::json!({
        "model": cfg.model,
        "messages": [
            {"role": "system", "content": SYSTEM_PROMPT},
            {"role": "user", "content": user_prompt(evidence)},
        ],
        "temperature": 0.2,
        "max_tokens": cfg.max_tokens,
        "response_format": {
            "type": "json_schema",
            "json_schema": {"name": "ai_interpret", "strict": true, "schema": schema},
        },
    })
}

/// 用户消息：紧凑证据 JSON + 任务说明。
pub fn user_prompt(evidence: &AiEvidence) -> String {
    format!(
        "盘面数据（JSON）：{}\n\n请按 schema 输出本次封单异动的解读。",
        evidence.to_evidence_json()
    )
}

/// 倾向（模型输出 `bullish` / `neutral` / `bearish`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiBias {
    Bullish,
    Neutral,
    Bearish,
}

impl AiBias {
    /// 中文标签。
    pub fn label(self) -> &'static str {
        match self {
            Self::Bullish => "看多",
            Self::Neutral => "中性",
            Self::Bearish => "看空",
        }
    }

    /// 解析模型输出；无法识别时回退中性（调用方不做二次追问）。
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bullish" => Self::Bullish,
            "bearish" => Self::Bearish,
            _ => Self::Neutral,
        }
    }
}

/// 模型原始输出结构（schema 强约束下字段必在，仍全部 `default` 兜底）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiInterpretation {
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub bias: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub reasons: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
    #[serde(default)]
    pub invalidation: String,
}

/// 归一化后的解读结果（弹窗文案的数据源）。
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedInterpretation {
    pub conclusion: String,
    pub bias: AiBias,
    pub confidence: f64,
    pub reasons: Vec<String>,
    pub risks: Vec<String>,
    pub invalidation: String,
}

/// 解析失败（含 JSON 提取失败）。
#[derive(Debug, Clone, PartialEq)]
pub struct AiParseError(pub String);

impl std::fmt::Display for AiParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AI 解读解析失败：{}", self.0)
    }
}

impl std::error::Error for AiParseError {}

/// 从模型正文提取 JSON 并归一化。
///
/// 容错：剥离 ```json 代码围栏；取首个 `{` 到末个 `}` 之间的内容；
/// 置信度越界收敛到 0..=1（NaN → 0.5）；空结论兜底；条目截断到 3 条。
pub fn parse_interpretation(text: &str) -> Result<NormalizedInterpretation, AiParseError> {
    let payload = json_object_slice(text)?;
    let raw: AiInterpretation =
        serde_json::from_str(payload).map_err(|e| AiParseError(format!("JSON 解析失败：{e}")))?;
    Ok(normalize(raw))
}

/// 从模型正文里取出 JSON 对象文本：剥离代码围栏，取首个 { 到末个 }。
fn json_object_slice(text: &str) -> Result<&str, AiParseError> {
    let trimmed = text.trim();
    let unfenced = if trimmed.starts_with("```") {
        trimmed
            .trim_start_matches("`")
            .trim_start_matches("json")
            .trim_end_matches("`")
            .trim()
    } else {
        trimmed
    };
    match (unfenced.find('{'), unfenced.rfind('}')) {
        (Some(s), Some(e)) if e > s => Ok(&unfenced[s..e + 1]),
        _ => Err(AiParseError("正文里没有 JSON 对象".to_string())),
    }
}

/// 归一化：收敛越界值、兜底空值、截断条数。
pub fn normalize(raw: AiInterpretation) -> NormalizedInterpretation {
    let conclusion = raw.conclusion.trim().to_string();
    let confidence = if raw.confidence.is_finite() {
        raw.confidence.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let clean_list = |items: &[String]| -> Vec<String> {
        items
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(3)
            .collect()
    };
    let invalidation = raw.invalidation.trim().to_string();
    NormalizedInterpretation {
        conclusion: if conclusion.is_empty() {
            "模型未给出结论".to_string()
        } else {
            conclusion
        },
        bias: AiBias::parse(&raw.bias),
        confidence,
        reasons: clean_list(&raw.reasons),
        risks: clean_list(&raw.risks),
        invalidation: if invalidation.is_empty() {
            "未提供".to_string()
        } else {
            invalidation
        },
    }
}

/// 排版弹窗正文（标题用 [`ai_toast_title`]）。
pub fn format_ai_body(result: &NormalizedInterpretation) -> String {
    let mut lines = vec![result.conclusion.clone()];
    lines.push(format!(
        "倾向：{}（置信 {:.0}%）",
        result.bias.label(),
        result.confidence * 100.0,
    ));
    let numbered = |items: &[String]| -> String {
        if items.is_empty() {
            "无".to_string()
        } else {
            items
                .iter()
                .enumerate()
                .map(|(i, s)| format!("{}. {}", i + 1, s))
                .collect::<Vec<_>>()
                .join("  ")
        }
    };
    lines.push(format!("依据：{}", numbered(&result.reasons)));
    lines.push(format!("风险：{}", numbered(&result.risks)));
    lines.push(format!("失效：{}", result.invalidation));
    lines.join("\n")
}

// ── 页面解读（指标观察 / 波浪分析）────────────────────────────────────────

/// 页面解读的输出预算：比封单解读多给要点与关键价位留余量（思考 token 也计入）。
pub const AI_NOTE_MAX_TOKENS: u32 = 2000;

/// 页面解读共用的输出 JSON Schema（strict）。
pub const AI_NOTE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "conclusion": {"type": "string", "description": "一句话结论，不超过 60 字"},
    "points": {"type": "array", "items": {"type": "string"}, "maxItems": 4, "description": "依据或要点，每条不超过 40 字"},
    "risks": {"type": "array", "items": {"type": "string"}, "maxItems": 3, "description": "风险或局限，每条不超过 30 字"},
    "invalidation": {"type": "string", "description": "失效或需要重新评估的条件，不超过 60 字"}
  },
  "required": ["conclusion", "points", "risks", "invalidation"],
  "additionalProperties": false
}"#;

/// 页面解读的模型原始输出（schema 强约束下字段必在，仍全部 default 兜底）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiNote {
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub points: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
    #[serde(default)]
    pub invalidation: String,
}

/// 归一化后的页面解读结果。
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedAiNote {
    pub conclusion: String,
    pub points: Vec<String>,
    pub risks: Vec<String>,
    pub invalidation: String,
}

/// 页面解读归一化：去空、截断（要点 4 条、风险 3 条）、空值兜底。
pub fn normalize_ai_note(raw: AiNote) -> NormalizedAiNote {
    let clean = |items: &[String], cap: usize| -> Vec<String> {
        items
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .take(cap)
            .collect()
    };
    let conclusion = raw.conclusion.trim().to_string();
    let invalidation = raw.invalidation.trim().to_string();
    NormalizedAiNote {
        conclusion: if conclusion.is_empty() {
            "模型未给出结论".to_string()
        } else {
            conclusion
        },
        points: clean(&raw.points, 4),
        risks: clean(&raw.risks, 3),
        invalidation: if invalidation.is_empty() {
            "未提供".to_string()
        } else {
            invalidation
        },
    }
}

/// 解析页面解读（指标 / 波浪）的模型正文。
pub fn parse_ai_note(text: &str) -> Result<NormalizedAiNote, AiParseError> {
    let payload = json_object_slice(text)?;
    let raw: AiNote =
        serde_json::from_str(payload).map_err(|e| AiParseError(format!("JSON 解析失败：{e}")))?;
    Ok(normalize_ai_note(raw))
}

/// 排版页面解读正文（弹窗内的纯文本）。
pub fn format_ai_note(note: &NormalizedAiNote) -> String {
    let mut lines = vec![note.conclusion.clone()];
    let section = |title: &str, items: &[String], lines: &mut Vec<String>| {
        if items.is_empty() {
            lines.push(format!("{title}：无"));
            return;
        }
        lines.push(format!("{title}："));
        for (i, s) in items.iter().enumerate() {
            lines.push(format!("{}. {}", i + 1, s));
        }
    };
    section("依据", &note.points, &mut lines);
    section("风险", &note.risks, &mut lines);
    lines.push(format!("失效/局限：{}", note.invalidation));
    lines.join("\n")
}

/// 页面解读请求体：沿用 OpenAI 兼容 /chat/completions + strict json_schema。
/// 页面解读要点更多，预算至少取页面解读常量（不低于配置值）。
pub fn note_request_body(
    cfg: &AiConfig,
    schema_name: &str,
    system_prompt: &str,
    user_prompt: &str,
) -> serde_json::Value {
    let schema: serde_json::Value =
        serde_json::from_str(AI_NOTE_SCHEMA).expect("AI_NOTE_SCHEMA 必须是合法 JSON");
    serde_json::json!({
        "model": cfg.model,
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt},
        ],
        "temperature": 0.2,
        "max_tokens": cfg.max_tokens.max(AI_NOTE_MAX_TOKENS),
        "response_format": {
            "type": "json_schema",
            "json_schema": {"name": schema_name, "strict": true, "schema": schema},
        },
    })
}

// ── 波浪分析页的证据 ────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaveAiSpace {
    pub target_price: f64,
    pub remaining_pct: f64,
    pub remaining_days_est: i64,
    pub basis: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaveAiSwing {
    pub date: String,
    pub price: f64,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaveAiSegment {
    pub label: String,
    pub from_date: String,
    pub to_date: String,
    pub pct_change: f64,
    pub direction: String,
    pub is_current: bool,
}

/// 波浪弹窗当时显示的识别结果快照（交给模型的全部数据，无账户信息）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaveAiEvidence {
    /// 股票代码（带市场前缀）。
    pub code: String,
    pub name: String,
    /// 日线或 60分钟。
    pub period: String,
    /// 弹窗「显示子浪」是否勾选（勾选时结果来自 0.03 子浪阈值）。
    pub subwave: bool,
    /// 最后一根 K 线日期。
    pub data_as_of: String,
    pub bar_count: usize,
    pub latest_close: f64,
    /// 最后一根相对前一根的涨跌幅（%）。
    pub latest_change_pct: Option<f64>,
    /// 程序识别的当前浪号（1~5 / A~C / unknown）。
    pub wave: String,
    /// bullish / bearish。
    pub trend: String,
    pub confidence: f64,
    /// 程序附带的通俗描述。
    pub description: String,
    pub rule_check: String,
    pub fib_levels: BTreeMap<String, f64>,
    pub remaining_space: Option<WaveAiSpace>,
    /// 程序给出的子浪细分提示（无则 None）。
    pub sub_wave: Option<String>,
    /// 最近最多 8 个摆动点（按时间升序）。
    pub recent_swings: Vec<WaveAiSwing>,
    /// 最近最多 6 段浪（按时间升序）。
    pub recent_segments: Vec<WaveAiSegment>,
}

/// 从波浪弹窗已有结果构造证据快照（纯函数）。
pub fn wave_ai_evidence(
    code: &str,
    name: &str,
    period: &str,
    subwave: bool,
    bars: &[crate::wave::WaveBar],
    result: &crate::wave::WaveAnalysisResult,
    sub_result: Option<&crate::wave::WaveAnalysisResult>,
) -> WaveAiEvidence {
    let latest_close = bars.last().map(|b| b.close).unwrap_or(0.0);
    let latest_change_pct = if bars.len() >= 2 {
        let last = bars[bars.len() - 1].close;
        let prev = bars[bars.len() - 2].close;
        if prev.is_finite() && prev != 0.0 && last.is_finite() {
            Some((last / prev - 1.0) * 100.0)
        } else {
            None
        }
    } else {
        None
    };
    let mut recent_swings: Vec<WaveAiSwing> = result
        .swings
        .iter()
        .rev()
        .take(8)
        .map(|s| WaveAiSwing {
            date: s.date.clone(),
            price: s.price,
            kind: s.kind.as_str().to_string(),
        })
        .collect();
    recent_swings.reverse();
    let mut recent_segments: Vec<WaveAiSegment> = result
        .all_waves
        .iter()
        .rev()
        .take(6)
        .map(|w| WaveAiSegment {
            label: w.label.clone(),
            from_date: w.from_date.clone(),
            to_date: w.to_date.clone(),
            pct_change: w.pct_change,
            direction: w.direction.clone(),
            is_current: w.is_current,
        })
        .collect();
    recent_segments.reverse();
    let remaining_space = result.remaining_space.as_ref().map(|r| WaveAiSpace {
        target_price: r.target_price,
        remaining_pct: r.remaining_pct,
        remaining_days_est: r.remaining_days_est,
        basis: r.basis.clone(),
    });
    let sub_wave = sub_result.and_then(|sub| {
        let (wave, desc) = crate::wave_report::resolve_sub_wave(Some(&sub.current_wave));
        if wave.is_empty() {
            None
        } else {
            Some(format!("第{wave}浪 ({desc})"))
        }
    });
    WaveAiEvidence {
        code: code.to_string(),
        name: name.to_string(),
        period: period.to_string(),
        subwave,
        data_as_of: bars.last().map(|b| b.datetime.clone()).unwrap_or_default(),
        bar_count: bars.len(),
        latest_close,
        latest_change_pct,
        wave: result.current_wave.wave.clone(),
        trend: result.current_wave.trend.clone(),
        confidence: result.current_wave.confidence,
        description: result.current_wave.desc.clone(),
        rule_check: result.current_wave.rule_check.clone(),
        fib_levels: result.fib_levels.clone(),
        remaining_space,
        sub_wave,
        recent_swings,
        recent_segments,
    }
}

/// 波浪页解读的系统提示词。
pub const WAVE_AI_SYSTEM_PROMPT: &str = "\
你是 A 股「波浪分析」页面的解读助手。只依据用户给出的程序识别结果（ZigZag 摆动点 + 斐波那契规则）做中文解读，不要自己重新数浪，也不要补充给定 JSON 之外的行情、消息或基本面。\n\
硬性约束：\n\
1. 必须说明这是程序按规则机械识别的一种数法，不是唯一答案；末端浪可能随新数据变化；\n\
2. conclusion 不超过 60 字：当前程序识别的浪号、方向参考（bullish=看涨，bearish=看跌）与置信度（0~1），并点明是规则识别；\n\
3. points 不超过 4 条、每条不超过 40 字：可引用当前浪的规则说明/rule_check、最近涨跌、斐波那契关键位、剩余空间（目标价、剩余%）等，数字必须来自给定 JSON；\n\
4. risks 不超过 3 条、每条不超过 30 字：数浪多解、置信度低、数据或规则局限等；\n\
5. invalidation 不超过 60 字：写清什么价位或走势会推翻当前计数/使解读失效，优先引用 fib_levels 或 remaining_space 的价位；没有合适价位就直说缺少失效价位；\n\
6. 不预测必然走势，不承诺收益；不给买卖数量或具体操作指令。\n\
只输出 JSON。";

/// 波浪页用户消息：证据 JSON + 任务。
pub fn wave_ai_user_prompt(evidence: &WaveAiEvidence) -> String {
    format!(
        "当前波浪识别结果（JSON）：{}\n\n请按 schema 解读这次波浪结构。",
        serde_json::to_string(evidence).unwrap_or_else(|_| "{}".to_string())
    )
}

/// 波浪页 /chat/completions 请求体。
pub fn wave_ai_request_body(evidence: &WaveAiEvidence, cfg: &AiConfig) -> serde_json::Value {
    note_request_body(
        cfg,
        "wave_ai_note",
        WAVE_AI_SYSTEM_PROMPT,
        &wave_ai_user_prompt(evidence),
    )
}

// ── 指标观察页的证据 ────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndicatorAiEvent {
    pub kind: String,
    pub signal_date: String,
    pub first_date: String,
    pub first_price: f64,
    pub second_date: String,
    pub second_price: f64,
    pub hist1: f64,
    pub hist2: f64,
    pub bars_between: usize,
    pub evaluated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net_return_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benchmark_return_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excess_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_adverse_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_favourable_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndicatorAiReview {
    pub events: usize,
    pub evaluated: usize,
    pub pending: usize,
    pub wins: usize,
    pub win_rate_pct: Option<f64>,
    pub mean_net_pct: Option<f64>,
    pub median_net_pct: Option<f64>,
    pub mean_benchmark_pct: Option<f64>,
    pub mean_excess_pct: Option<f64>,
    pub benchmark_matched: usize,
    pub worst_adverse_pct: Option<f64>,
    pub best_favourable_pct: Option<f64>,
    /// 已结算样本是否少于 20 笔（页面同口径的「样本不足」提示）。
    pub small_sample: bool,
    pub sample_note: String,
}

/// 指标观察页的当前读数、规则与历史事件统计快照（交给模型的全部数据）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndicatorAiEvidence {
    pub code: String,
    pub name: String,
    /// 最后一根已完成日线的日期。
    pub data_as_of: String,
    pub bar_count: usize,
    pub close: f64,
    /// 相对前一根收盘的涨跌幅（%）。
    pub change_pct: f64,
    pub rsi14: Option<f64>,
    pub atr14: Option<f64>,
    /// 最后一根 MACD 柱（histogram）。
    pub macd_hist: Option<f64>,
    pub rule_name: String,
    pub rule_note: String,
    pub rule_version: String,
    pub horizon_days: usize,
    /// none / bottom / top：当前待确认的背离雏形（未确认，不是信号）。
    pub pending_divergence: String,
    pub review: IndicatorAiReview,
    /// 最近最多 4 个历史事件（新的在前）。
    pub recent_events: Vec<IndicatorAiEvent>,
}

/// 构造指标页证据所需的当前读数（由指标弹窗在计算分支里填入）。
pub struct IndicatorAiInput<'a> {
    pub code: &'a str,
    pub name: &'a str,
    pub data_as_of: &'a str,
    pub bar_count: usize,
    pub close: f64,
    pub change_pct: f64,
    pub rsi14: Option<f64>,
    pub atr14: Option<f64>,
    pub macd_hist: Option<f64>,
    pub rule_name: &'a str,
    pub rule_note: &'a str,
    pub rule_version: &'a str,
    pub horizon_days: usize,
    pub pending: Option<crate::indicator_lab::DivergenceKind>,
}

/// 从指标弹窗已有计算结果构造证据快照（纯函数）。
pub fn indicator_ai_evidence(
    input: IndicatorAiInput<'_>,
    report: &crate::indicator_lab::BacktestReport,
) -> IndicatorAiEvidence {
    let benchmark_matched = report
        .events
        .iter()
        .filter(|e| e.benchmark_return_pct.is_some())
        .count();
    let small_sample = report.evaluated < 20;
    let sample_note = if small_sample {
        format!(
            "已结算 {} 笔，少于 20 笔：只描述本次样本，不能证明规律。",
            report.evaluated
        )
    } else {
        "同一段历史，可能受市场状态和多重比较影响，需要独立样本外验证。".to_string()
    };
    let recent_events = report
        .events
        .iter()
        .rev()
        .take(4)
        .map(|e| IndicatorAiEvent {
            kind: e.signal.kind.label().to_string(),
            signal_date: e.signal.signal_date.clone(),
            first_date: e.signal.first_date.clone(),
            first_price: e.signal.price1,
            second_date: e.signal.second_date.clone(),
            second_price: e.signal.price2,
            hist1: e.signal.hist1,
            hist2: e.signal.hist2,
            bars_between: e.signal.second_index.saturating_sub(e.signal.first_index),
            evaluated: e.evaluated(),
            entry_date: e.entry_date.clone(),
            entry_price: e.entry_price,
            exit_date: e.exit_date.clone(),
            exit_price: e.exit_price,
            net_return_pct: e.net_return_pct,
            benchmark_return_pct: e.benchmark_return_pct,
            excess_pct: e.excess_pct,
            max_adverse_pct: e.max_adverse_pct,
            max_favourable_pct: e.max_favourable_pct,
        })
        .collect();
    IndicatorAiEvidence {
        code: input.code.to_string(),
        name: input.name.to_string(),
        data_as_of: input.data_as_of.to_string(),
        bar_count: input.bar_count,
        close: input.close,
        change_pct: input.change_pct,
        rsi14: input.rsi14,
        atr14: input.atr14,
        macd_hist: input.macd_hist,
        rule_name: input.rule_name.to_string(),
        rule_note: input.rule_note.to_string(),
        rule_version: input.rule_version.to_string(),
        horizon_days: input.horizon_days,
        pending_divergence: input
            .pending
            .map(|k| k.key().to_string())
            .unwrap_or_else(|| "none".to_string()),
        review: IndicatorAiReview {
            events: report.events.len(),
            evaluated: report.evaluated,
            pending: report.pending,
            wins: report.wins,
            win_rate_pct: report.win_rate_pct,
            mean_net_pct: report.mean_net_pct,
            median_net_pct: report.median_net_pct,
            mean_benchmark_pct: report.mean_benchmark_pct,
            mean_excess_pct: report.mean_excess_pct,
            benchmark_matched,
            worst_adverse_pct: report.worst_adverse_pct,
            best_favourable_pct: report.best_favourable_pct,
            small_sample,
            sample_note,
        },
        recent_events,
    }
}

pub const INDICATOR_AI_SYSTEM_PROMPT: &str = "\
你是 A 股「指标观察 · 单股历史复盘」页面的解读助手。只依据用户给出的程序计算结果做中文解读，不要自行重新计算指标，也不要补充给定 JSON 之外的行情或消息。\n\
硬性约束：\n\
1. 必须区分三件事：当前只是「背离雏形」（第二个摆点未确认，不是信号）、历史上已确认并结算的事件、以及尚无确认事件；不要把雏形说成信号或买点；\n\
2. conclusion 不超过 60 字：概括当前指标读数与背离状态；历史统计已结算少于 20 笔时必须明确说「样本不足」；\n\
3. points 不超过 4 条、每条不超过 40 字：可引用 RSI14、ATR14、MACD柱（macd_hist）读数及其一般含义；引用历史事件的胜率、扣费后平均/中位数收益、超额、最大不利等统计，说明对应持有期 horizon_days；\n\
4. risks 不超过 3 条、每条不超过 30 字：历史样本少、同一段历史的事后统计、指标不代表未来、单一规则局限等；\n\
5. invalidation 不超过 60 字：写出什么情况出现说明这个解读或统计参考不再成立（例如出现新的已确认事件、规则或持有期改变、样本外失效等）；\n\
6. 历史统计只描述过去，不预测价格，不承诺收益；不要给买卖指令、仓位建议或目标价；\n\
7. 数据为 null 或未提供就如实说缺失，不要编数字。\n\
只输出 JSON。";

/// 指标页用户消息：证据 JSON + 任务。
pub fn indicator_ai_user_prompt(evidence: &IndicatorAiEvidence) -> String {
    format!(
        "指标观察页当前数据（JSON）：{}\n\n请按 schema 解读当前指标、背离状态与历史复盘统计。",
        serde_json::to_string(evidence).unwrap_or_else(|_| "{}".to_string())
    )
}

/// 指标页 /chat/completions 请求体。
pub fn indicator_ai_request_body(
    evidence: &IndicatorAiEvidence,
    cfg: &AiConfig,
) -> serde_json::Value {
    note_request_body(
        cfg,
        "indicator_ai_note",
        INDICATOR_AI_SYSTEM_PROMPT,
        &indicator_ai_user_prompt(evidence),
    )
}

/// AI 解读弹窗标题（规则提醒之后追加的第二条通知）。
pub fn ai_toast_title(code: &str, name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        format!("🤖 AI解读: {code}")
    } else {
        format!("🤖 AI解读: {name} ({code})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_config_defaults_match_local_endpoint() {
        let cfg = AiConfig::default();
        assert_eq!(cfg.endpoint, DEFAULT_AI_ENDPOINT);
        assert_eq!(cfg.model, DEFAULT_AI_MODEL);
        assert_eq!(cfg.max_tokens, DEFAULT_AI_MAX_TOKENS);
        assert_eq!(cfg.timeout_secs, DEFAULT_AI_TIMEOUT_SECS);
    }
}
