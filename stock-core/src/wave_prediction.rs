//! 阶段 5 · 波浪预测服务纯逻辑（对齐 `wave_prediction_service.py`）。
//!
//! SQL 文本逐字符复刻真源，供 SQL 文本 golden 对拍；`profit_loss_pct` /
//! `success_rate` / `round(...,2)` / 14 列映射 / 空表全 0 均为零副作用纯函数。
//! 真实写库由 `store.rs` 追加的访问函数在**内存 SQLite** 上完成（A11 / 裁决 8）。

use crate::wave::{WaveAnalysisResult, WaveBar};

// ── SQL 文本常量（S-078 ~ S-087，逐字符对齐真源）──

/// S-078 表名。
pub const WAVE_PREDICTIONS_TABLE: &str = "wave_predictions";
/// S-079 `wave_prediction_service.py:53-69`。
pub const INSERT_PREDICTION_SQL: &str = "INSERT INTO wave_predictions (symbol, wave, trend, confidence, price_at_prediction, target_price, timeframe, notes) VALUES (?, ?, ?, ?, ?, ?, ?, ?)";
/// S-080 `wave_prediction_service.py:105`。
pub const SELECT_PRICE_SQL: &str = "SELECT price_at_prediction FROM wave_predictions WHERE id = ?";
/// S-081 `wave_prediction_service.py:125-141`。
pub const UPDATE_VERIFY_SQL: &str = "UPDATE wave_predictions SET is_verified = TRUE, verification_time = ?, actual_outcome = ?, profit_loss_pct = ?, notes = ? WHERE id = ?";
/// S-082 `wave_prediction_service.py:168-180`（带 `WHERE symbol = ?`）。
pub const STATS_SQL_SYMBOL: &str = "SELECT COUNT(*) as total, SUM(CASE WHEN actual_outcome = 'correct' THEN 1 ELSE 0 END) as correct, SUM(CASE WHEN actual_outcome = 'wrong' THEN 1 ELSE 0 END) as wrong, SUM(CASE WHEN actual_outcome = 'partial' THEN 1 ELSE 0 END) as partial, AVG(profit_loss_pct) as avg_profit, COUNT(CASE WHEN is_verified = TRUE THEN 1 END) as verified_count FROM wave_predictions WHERE symbol = ?";
/// S-083 `wave_prediction_service.py:184-193`（无 WHERE）。
pub const STATS_SQL_ALL: &str = "SELECT COUNT(*) as total, SUM(CASE WHEN actual_outcome = 'correct' THEN 1 ELSE 0 END) as correct, SUM(CASE WHEN actual_outcome = 'wrong' THEN 1 ELSE 0 END) as wrong, SUM(CASE WHEN actual_outcome = 'partial' THEN 1 ELSE 0 END) as partial, AVG(profit_loss_pct) as avg_profit, COUNT(CASE WHEN is_verified = TRUE THEN 1 END) as verified_count FROM wave_predictions";
/// S-084 `wave_prediction_service.py:258-268`。
pub const RECENT_SQL_SYMBOL: &str = "SELECT id, symbol, prediction_time, wave, trend, confidence, price_at_prediction, target_price, timeframe, is_verified, verification_time, actual_outcome, profit_loss_pct, notes FROM wave_predictions WHERE symbol = ? ORDER BY prediction_time DESC LIMIT ?";
/// S-085 `wave_prediction_service.py:271-280`。
pub const RECENT_SQL_ALL: &str = "SELECT id, symbol, prediction_time, wave, trend, confidence, price_at_prediction, target_price, timeframe, is_verified, verification_time, actual_outcome, profit_loss_pct, notes FROM wave_predictions ORDER BY prediction_time DESC LIMIT ?";
/// S-086 `wave_prediction_service.py:323-333`（**逐字保留 `datetime('now', ?)`**）。
pub const UNVERIFIED_SQL: &str = "SELECT id, symbol, prediction_time, wave, trend, confidence, price_at_prediction, target_price, timeframe, notes FROM wave_predictions WHERE is_verified = FALSE AND prediction_time >= datetime('now', ?) ORDER BY prediction_time DESC";
/// S-087 14 列，与 `store.rs:96-111` DDL 列名 / 顺序逐字一致。
pub const PREDICTION_COLUMNS: &[&str] = &[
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
];

// ── 类型（S-088 ~ S-090）──

/// S-088 `record_prediction` 的 8 参数。
#[derive(Debug, Clone, PartialEq)]
pub struct PredictionInput {
    /// 股票代码。
    pub symbol: String,
    /// 波浪标识。
    pub wave: String,
    /// 趋势方向。
    pub trend: String,
    /// 置信度。
    pub confidence: f64,
    /// 预测时的价格。
    pub price_at_prediction: f64,
    /// 目标价格（可为 None）。
    pub target_price: Option<f64>,
    /// 时间周期。
    pub timeframe: String,
    /// 备注。
    pub notes: String,
}

/// S-089 `get_prediction_stats` 的 7 字段（空表全 0）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PredictionStats {
    /// 总数。
    pub total: i64,
    /// 正确数。
    pub correct: i64,
    /// 错误数。
    pub wrong: i64,
    /// 部分正确数。
    pub partial: i64,
    /// 成功率（百分数，保留 2 位）。
    pub success_rate: f64,
    /// 平均盈亏（百分数，保留 2 位）。
    pub avg_profit: f64,
    /// 已验证数。
    pub verified_count: i64,
}

/// S-090 `get_recent_predictions` 的 14 列映射。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PredictionRow {
    /// 记录 ID。
    pub id: i64,
    /// 股票代码。
    pub symbol: String,
    /// 预测时间。
    pub prediction_time: Option<String>,
    /// 波浪标识。
    pub wave: Option<String>,
    /// 趋势方向。
    pub trend: Option<String>,
    /// 置信度。
    pub confidence: Option<f64>,
    /// 预测时价格。
    pub price_at_prediction: Option<f64>,
    /// 目标价。
    pub target_price: Option<f64>,
    /// 时间周期。
    pub timeframe: Option<String>,
    /// 是否已验证。
    pub is_verified: Option<i64>,
    /// 验证时间。
    pub verification_time: Option<String>,
    /// 实际结果。
    pub actual_outcome: Option<String>,
    /// 盈亏百分比。
    pub profit_loss_pct: Option<f64>,
    /// 备注。
    pub notes: Option<String>,
}

// ── 纯函数（S-091 ~ S-097）──

/// S-091 `price_at_prediction` 为 0 → `0.0`（真源 `:114-122` 除零保护）。
pub fn profit_loss_pct(current_price: f64, price_at_prediction: f64) -> f64 {
    if price_at_prediction != 0.0 {
        (current_price - price_at_prediction) / price_at_prediction * 100.0
    } else {
        0.0
    }
}

/// S-092 `verified_count == 0` → `0`（真源 `:214-216`）。
pub fn success_rate(correct: i64, verified_count: i64) -> f64 {
    if verified_count > 0 {
        correct as f64 / verified_count as f64 * 100.0
    } else {
        0.0
    }
}

/// S-093 对齐 Python `round(x, 2)`（ties-to-even）。
///
/// 【实读订正】设计建议的 `(x*100.0).round_ties_even()/100.0` 在 `x=2.675`
/// 处会先把乘积舍入成精确的 `267.5`，从而得到 `2.68`；而 Python
/// `round(2.675, 2) == 2.67`（按 f64 的精确二进制值 `2.67499999...` 舍入）。
/// 这里改用 Rust 浮点格式化（对精确二进制值做 ties-to-even 的正确舍入）
/// 再解析回 f64，逐值对齐 Python `round(x, 2)`；函数签名保持不变。
pub fn py_round2(x: f64) -> f64 {
    let text = format!("{x:.2}");
    text.parse::<f64>().unwrap_or(x)
}

/// S-094 空表 7 字段全 0（真源 `:197-205`）。
pub fn empty_stats() -> PredictionStats {
    PredictionStats::default()
}

/// S-095 由 SQL 行的 6 个聚合值组装 + `round(...,2)`。
pub fn stats_from_row(
    total: i64,
    correct: i64,
    wrong: i64,
    partial: i64,
    avg_profit: f64,
    verified_count: i64,
) -> PredictionStats {
    PredictionStats {
        total,
        correct,
        wrong,
        partial,
        success_rate: py_round2(success_rate(correct, verified_count)),
        avg_profit: py_round2(avg_profit),
        verified_count,
    }
}

/// S-096 `f"-{days} days"` 参数组装（真源 `:332`）。
pub fn unverified_days_modifier(days: i64) -> String {
    format!("-{days} days")
}

/// S-097 `analyze_and_record` 参数组装：
/// `notes = format!("自动记录: {}", wave_report::explain_wave(wave, trend))`（`:936`）。
pub fn build_record_args(
    result: &WaveAnalysisResult,
    bars: &[WaveBar],
    symbol: &str,
    timeframe: &str,
) -> PredictionInput {
    let wave = result.current_wave.wave.clone();
    let trend = result.current_wave.trend.clone();
    let current_price = bars.last().map(|b| b.close).unwrap_or(0.0);
    let explain = crate::wave_report::explain_wave(&wave, Some(trend.as_str()));
    let notes = format!("自动记录: {explain}");
    PredictionInput {
        symbol: symbol.to_string(),
        wave,
        trend,
        confidence: result.current_wave.confidence,
        price_at_prediction: current_price,
        target_price: result.remaining_space.as_ref().map(|rs| rs.target_price),
        timeframe: timeframe.to_string(),
        notes,
    }
}
