//! # 阶段 4「量化预警最小闭环」纯函数层（新增模块）
//!
//! 对齐 Python 真源 `stock_monitor/core/engine/quant_indicators.py`、
//! `quant_engine.py`、`core/workers/quant_worker.py` / `signal_cache.py` /
//! `alert_text.py` 与 `quant_engine_constants.py` 的**可对拍子集**。
//!
//! ## 分层
//! - L1 判定层：MACD 底/顶背离 6 字段与逐字符文案、放量脉冲快照、信号名归一化。
//! - L2 组装层：日线扫描 4 字段信号、稳定排序、背离详情快照。
//! - L2' 评分层：9 条权重段 + `clamp[-5,5]`（**不做** `quant_engine.py:434-486` 辅助段）。
//! - L3 决策层：防抖 5 分支、合并文案、信号缓存解析/构建/原子写、复盘触发。
//! - L4 出口层：dry-run payload 预览（零外发）、`quant_alerts_log` 落库（默认关闭）。
//! - L5 编排层：`run_quant_pipeline` 一条确定性闭环、`emit_parity_artifact` 对拍发射。
//!
//! ## 硬约束
//! - **零新增 crate**：只复用既有 `chrono` / `serde` / `serde_json` / `rusqlite` /
//!   `easyquotation`，以及同 crate 的 `indicators::rolling_mean`、`calendar::{cn_offset,hms}`、
//!   `notify` 的 4 个纯函数、`store::StockStore::connection`。
//! - **纯函数**：所有 `pub fn` 无 `&mut self` 全局状态、无锁、无后台线程、不读系统时钟；
//!   `now` 一律由调用方注入。仅 `atomic_write_json` / `insert_quant_alert` /
//!   `emit_parity_artifact` 是显式 IO 出口。
//! - **零外发**：生产区代码不引入任何网络客户端、不建立出站连接、不读取凭据；
//!   `build_dry_run_preview` 只构造 payload，`emitted` 恒 `false`。
//! - **输出确定性**：`ParsedCache` 用 `Vec` 且按 `(symbol, sig_name)` 字典序排序。
//!
//! ## 有意偏差 / 范围收缩（详见 `docs/endpoint-contract.md` 第十六节）
//! - `desc`（布林位置描述）为注入输入，Rust 侧透传不加工；布林真实计算顺延 D1。
//! - MACD 柱序列为注入输入，不自算（`df.ta.macd` 口径未定，顺延 D8）。
//! - `vol`→`volume` 补列：修正真源 `market_data_adapter.py` 产 `vol`、
//!   `quant_indicators.py` 读 `volume` 的列名缺陷（F1）。
//! - 信号名 `.replace(" ", "")` 归一化修正 F4 空格事故。
//! - 评分只做 9 条权重段，不做 `:434-486` 辅助段（F6 静默吞异常，随环境而变）。
//! - `quant_alerts_log` 落库为「新增能力，无可对拍基准」（F2 真源空表）。
//! - 复盘触发独立纯函数，**不复用/不改** `schedule.rs`（其窗口固定 15:05–15:30，
//!   会把 11:35 判窗外，Q-E）。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDateTime};
use easyquotation::KlineBar;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::calendar::{cn_offset, hms};
use crate::indicators::rolling_mean;
use crate::notify::{
    build_payload, build_webhook_payload, clean_dispatch_text, select_channel, PushConfig,
};

// ─────────────────────────────────────────────────────────────────────────────
// §3.1 常量（逐字转录真源）
// ─────────────────────────────────────────────────────────────────────────────

/// `quant_engine_constants.py:46` `MACD_WINDOW = 30`。
pub const MACD_WINDOW: usize = 30;
/// `quant_engine_constants.py:47` `MACD_FAST_PERIOD = 12`。
pub const MACD_FAST_PERIOD: usize = 12;
/// `quant_engine_constants.py:48` `MACD_SLOW_PERIOD = 26`。
pub const MACD_SLOW_PERIOD: usize = 26;
/// `quant_engine_constants.py:49` `MACD_SIGNAL_PERIOD = 9`。
pub const MACD_SIGNAL_PERIOD: usize = 9;
/// `quant_engine_constants.py:59` `FreqMap["daily"] = 9`。
pub const DAILY_CATEGORY: i32 = 9;
/// `quant_engine_constants.py:59` `FreqMap` 的键名 `"daily"`。
pub const DAILY_TF: &str = "daily";
/// `quant_engine_constants.py:73` `SIGNAL_COOLDOWN_MINUTES = 30`。
pub const SIGNAL_COOLDOWN_MINUTES: i64 = 30;
/// `quant_engine.py:786` `order = {"daily":0,...}` 的 daily 项。
pub const TF_ORDER_DAILY: i32 = 0;

/// 12 个信号名常量逐字转录（`quant_engine_constants.py:78-89`，无空格、含全角括号）。
pub const SIGNAL_MACD_BOTTOM: &str = "MACD底背离";
pub const SIGNAL_MACD_TOP: &str = "MACD顶背离";
pub const SIGNAL_OBV_ACCUM: &str = "OBV碎步吸筹";
pub const SIGNAL_RSRS_EXTREME: &str = "RSRS极强";
pub const SIGNAL_RSRS_STRONG: &str = "RSRS走强";
pub const SIGNAL_BB_SQUEEZE: &str = "BB收口变盘";
pub const SIGNAL_VOL_PRICE_TOP: &str = "量价背离(顶)";
pub const SIGNAL_VOL_PRICE_BOTTOM: &str = "量价背离(底)";
pub const SIGNAL_KDJ_GOLDEN: &str = "KDJ金叉";
pub const SIGNAL_KDJ_DEAD: &str = "KDJ死叉";
pub const SIGNAL_EMA_GOLDEN: &str = "均线金叉";
pub const SIGNAL_EMA_DEAD: &str = "均线死叉";

/// 12 个常量的静态切片，供单测逐字锁定（F4）与 parity 全量遍历。
pub const ALL_SIGNAL_NAMES: [&str; 12] = [
    SIGNAL_MACD_BOTTOM,
    SIGNAL_MACD_TOP,
    SIGNAL_OBV_ACCUM,
    SIGNAL_RSRS_EXTREME,
    SIGNAL_RSRS_STRONG,
    SIGNAL_BB_SQUEEZE,
    SIGNAL_VOL_PRICE_TOP,
    SIGNAL_VOL_PRICE_BOTTOM,
    SIGNAL_KDJ_GOLDEN,
    SIGNAL_KDJ_DEAD,
    SIGNAL_EMA_GOLDEN,
    SIGNAL_EMA_DEAD,
];

/// 评分权重段共 **9 条**（5 正 + 4 负），逐条对齐 `quant_engine.py:413-432`。
/// 上游 PRD/任务摘要称「10 条」，实读源码为 9 条，以源码为准（X2 / 16-10）。
pub const SCORE_WEIGHTS: [(&str, i32); 9] = [
    (SIGNAL_MACD_BOTTOM, 3),
    (SIGNAL_OBV_ACCUM, 2),
    (SIGNAL_VOL_PRICE_BOTTOM, 2),
    (SIGNAL_KDJ_GOLDEN, 1),
    (SIGNAL_EMA_GOLDEN, 1),
    (SIGNAL_MACD_TOP, -3),
    (SIGNAL_VOL_PRICE_TOP, -2),
    (SIGNAL_KDJ_DEAD, -1),
    (SIGNAL_EMA_DEAD, -1),
];

/// `quant_engine.py:489` `max(-5, min(5, score))`。
pub const SCORE_CLAMP_MIN: i32 = -5;
/// `quant_engine.py:489`。
pub const SCORE_CLAMP_MAX: i32 = 5;
/// `quant_engine.py:405-406` `len(curr) < 20 → return 0`。
pub const MIN_BARS_FOR_SCORE: usize = 20;
/// `quant_engine.py:659` `len(df) < 50 → continue`。
pub const MIN_BARS_FOR_SCAN: usize = 50;
/// `quant_indicators.py:70/:76` `latest_ok = ri >= curr.index[-5]`。
pub const LATEST_OK_WINDOW: usize = 5;
/// `quant_indicators.py:59-62` 注入的柱列名前缀（本轮恒 `MACDh_12_26_9`）。
pub const MACD_HIST_COL_PREFIX: &str = "MACDh_";
/// `quant_indicators.py:367` `df["volume"].rolling(20).mean()`。
pub const VOLUME_LOOKBACK: usize = 20;
/// `quant_indicators.py:370` `vol_curr > vol_avg20 * 2.0`（严格大于）。
pub const VOLUME_PULSE_MULTIPLIER: f64 = 2.0;
/// `quant_indicators.py:371` `f"🚀 异常放量 (x{...:.1f})"` 的固定前缀。
pub const VOLUME_PULSE_TEXT_PREFIX: &str = "🚀 异常放量 (x";
/// `signal_cache.py:17` `KEY_SEPARATOR = "::"`。
pub const KEY_SEPARATOR: &str = "::";
/// `quant_worker.py:45` `SIGNAL_CACHE_EXPIRY_SECONDS = 86400`（24h 滑动过期，Q-D）。
pub const SIGNAL_CACHE_EXPIRY_SECONDS: f64 = 86_400.0;
/// `quant_worker.py:44` / `quant_page.py:70` `DEFAULT_DAILY_REPORT_TIMES`。
pub const DEFAULT_DAILY_REPORT_TIMES: [&str; 2] = ["11:35", "15:05"];
/// `quant_worker.py:243` / `quant_page.py:464` 复盘窗口 30min。
pub const DEFAULT_REPORT_WINDOW_MINUTES: i64 = 30;
/// `quant_worker.py:821` `quant_alert_cooldown` 默认 1800。
pub const DEFAULT_COOLDOWN_SECONDS: f64 = 1_800.0;
/// `quant_worker.py:822` `quant_alert_score_threshold` 默认 2。
pub const DEFAULT_SCORE_THRESHOLD: i32 = 2;
/// `quant_page.py:459` / `quant_worker.py:1185-1190` `quant_min_push_score` 默认 2。
pub const DEFAULT_MIN_PUSH_SCORE: i32 = 2;
/// `quant_page.py:69` `DEFAULT_SCAN_INTERVAL = 300`。
pub const DEFAULT_SCAN_INTERVAL: u64 = 300;
/// `quant_worker.py:261` `report_type = "morning" if int(hh) < 13 else "afternoon"`。
pub const REPORT_MORNING_HOUR_CUTOFF: u32 = 13;
/// `quant_page.py:523` `re.fullmatch(r"([01]?\d|2[0-3]):([0-5]\d)", ...)`。
/// 本轮**不引入 regex crate**，`parse_report_time` 手写等价状态机。
pub const REPORT_TIME_RE: &str = r"([01]?\d|2[0-3]):([0-5]\d)";
/// `stock_db.py:303` / `store.rs:82` 表名。
pub const QUANT_ALERTS_LOG_TABLE: &str = "quant_alerts_log";

// ─────────────────────────────────────────────────────────────────────────────
// §3.2 `pub enum`（5 个）
// ─────────────────────────────────────────────────────────────────────────────

/// 背离方向，对齐 `describe_macd_divergence(..., top: bool)`（`quant_indicators.py:37`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DivergenceKind {
    /// `top=false`：低点对比、柱抬升。
    Bottom,
    /// `top=true`：高点对比、柱回落。
    Top,
}

/// 复盘报告类型，对齐 `quant_worker.py:261` `hh < 13 → morning`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportType {
    Morning,
    Afternoon,
}

/// 复盘未触发原因（Rust 新增枚举；真源只 `return` / `continue` 无返回值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportSkipReason {
    /// `quant_worker.py:233-235` `now.weekday() >= 5`。
    Weekend,
    /// `quant_worker.py:237-241` `marker_date > today`（时钟回拨 / 脏状态）。
    FutureMarker,
    /// `quant_worker.py:257` `now < target || now > target + window`。
    OutsideWindow,
    /// `quant_worker.py:263` `_last_report_date == report_key`。
    AlreadyGenerated,
    /// `quant_worker.py:253-255` 时间串解析失败。
    InvalidTimeConfig,
    /// 注入时刻无法构造（防御）。
    InvalidNow,
}

/// 防抖放行 / 拦截原因（`quant_worker.py:829/:840/:842/:845`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushReason {
    /// `:829` 「新信号」。
    NewSignal,
    /// `:840` 「评分显著变化 (+a→+b)」。
    ScoreChanged { from: i32, to: i32 },
    /// `:842` 「冷却中 (剩余Ns)」。
    CoolingDown { remain_secs: i64 },
    /// `:845` 「冷却结束」。
    CooldownEnded,
}

/// 缓存 value 格式，对齐 `signal_cache.py:43-49`（新格式 dict / 旧格式裸时间戳）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheValueKind {
    /// `{"last_score": int, "last_push_ts": float}`。
    StateObject,
    /// 裸时间戳。
    LegacyTimestamp,
}

// ─────────────────────────────────────────────────────────────────────────────
// §3.3 `pub struct`（20 个 + §3.4 Q-26 的 1 个 = 21 个）
// ─────────────────────────────────────────────────────────────────────────────

/// 背离详情 6 字段，逐字对齐 `quant_indicators.py:82-93` 返回 dict。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DivergenceDetail {
    pub price_a: f64,
    pub price_b: f64,
    pub price_change_pct: f64,
    pub hist_a: f64,
    pub hist_b: f64,
    pub hist_change_pct: f64,
}

/// 放量脉冲快照（F3：**不是 signal**，只是指标字段），对齐 `quant_indicators.py:369-371`。
/// 注：`pulse_text: Option<String>` 非 `Copy`，故不 derive `Copy`（设计 §3.3 的 `Copy`
/// 标注与字段类型冲突，此处按编译事实修正，见交付偏差登记）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolumePulse {
    /// `vol_curr / vol_avg20`；avg=0 或样本不足 → 0.0。
    pub volume_ratio: f64,
    /// `vol_curr > vol_avg20 * 2.0`。
    pub is_pulse: bool,
    /// `Some("🚀 异常放量 (x2.7)")` / `None`。
    pub pulse_text: Option<String>,
}

/// 信号记录 4 字段，逐字对齐 `quant_engine.py:665-670` / `:673-680` 的 results 元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignalRecord {
    /// 恒 `"daily"`。
    pub tf: String,
    /// 恒 9。
    pub category: i32,
    pub name: String,
    /// Q-A 注入的 `pos_desc` 透传。
    pub desc: String,
}

/// 日线扫描完整产物（信号序列 + 指标快照 + 详情）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DailyScan {
    pub symbol: String,
    pub bars_len: usize,
    pub tf: String,
    pub category: i32,
    pub pos_desc: String,
    /// 排序后的信号序列。
    pub signals: Vec<SignalRecord>,
    pub volume_pulse: VolumePulse,
    pub divergence_bottom: Option<DivergenceDetail>,
    pub divergence_top: Option<DivergenceDetail>,
    pub divergence_bottom_text: String,
    pub divergence_top_text: String,
    /// `bars_len < 50` → true（对齐 `:659`）。
    pub skipped_short: bool,
}

/// 信号状态键 `(symbol, sig_name)`，对齐 `quant_worker.py:818` `state_key`。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SignalKey {
    pub symbol: String,
    pub sig_name: String,
}

/// 信号状态，对齐 `quant_worker.py:848-851` / `signal_cache.py:44-46` 的 dict。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SignalState {
    pub last_score: i32,
    pub last_push_ts: f64,
}

/// 防抖决策配置（投影 8 个配置位中相关的 3 个）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DebounceConfig {
    pub cooldown_seconds: f64,
    pub score_threshold: i32,
    pub min_push_score: i32,
}

/// 防抖判定结果，对齐 `(bool, reason)` 二元组 + 放行占位状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushOutcome {
    pub allow: bool,
    pub reason: PushReason,
    /// 逐字符文案，供 parity 直接比对。
    pub reason_text: String,
    /// `allow=true` 时 Some（同锁写占位）；否则 None。
    pub placeholder: Option<SignalState>,
}

/// 缓存解析结果，对齐 `signal_cache.py:34-64` 的三元组。
/// 用 `Vec` 而非 `HashMap` 保证 parity 输出顺序确定（按 `(symbol, sig_name)` 排序）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ParsedCache {
    pub last_signal_time: Vec<(SignalKey, f64)>,
    pub signal_states: Vec<(SignalKey, SignalState)>,
    pub expired_count: usize,
    /// `len(parts) != 2` 的坏键数（真源静默跳过，不计入 expired_count）。
    pub skipped_bad_keys: usize,
}

/// 复盘触发配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportConfig {
    /// `["11:35","15:05"]`。
    pub report_times: Vec<String>,
    /// 30。
    pub window_minutes: i64,
}

/// 复盘触发决策（纯函数返回，含新 marker；真源为方法内直接改 `self._last_report_date`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportDecision {
    pub triggered: Option<ReportType>,
    /// `f"{today}_{report_type}"`。
    pub report_key: Option<String>,
    pub skip_reason: Option<ReportSkipReason>,
    /// 由调用方写回状态；纯函数不改 `&mut`。
    pub next_marker: Option<String>,
}

/// 合并文案的单条信号输入，对齐 `alert_text.py:54` 的 signals_data 元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeSignalItem {
    pub sig_name: String,
    pub score: i32,
    pub is_confluence: bool,
    pub is_priority: bool,
    pub p_info: PriceInfo,
    pub audit: AuditInfo,
}

/// 价格信息，对齐 `alert_text.py:78-84` 的 p_info。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PriceInfo {
    pub price: f64,
    pub pct: f64,
}

/// 财务审计信息，对齐 `alert_text.py:97-102`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditInfo {
    /// 默认 `"[财务稳健]"`。
    pub label: String,
    pub reasons: Vec<String>,
    /// 取 max 的依据。
    pub score_offset: f64,
}

impl Default for AuditInfo {
    fn default() -> Self {
        Self {
            label: "[财务稳健]".to_string(),
            reasons: Vec::new(),
            score_offset: 0.0,
        }
    }
}

/// 今日轨迹条目，逐字对齐真源 `alert_text.py:14-20` 的 `format_history_text`：
/// 输入条目为 `{time, name}`，取最后 5 条、用 `" → "` 连接。
///
/// Q-23 Round 1 修正：此前把该类型错当成「历史复盘统计」（`win_rate` /
/// `avg_profit_pct`），使 `merge_signals_text` 追加「历史复盘」而真源追加
/// 「今日轨迹」，属**确定性行为不等价**。现字段口径改为 `{time, name}`，
/// 历史复盘统计另见 `BacktestStats` / `format_backtest_stats`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// 时间文本（原样拼接，真源 `f"{h['time']} {h['name']}"`）。
    pub time: String,
    /// 信号名（原样拼接）。
    pub name: String,
}

/// 历史复盘统计，逐字对齐真源 `alert_text.py:35-42` 的 `format_backtest_stats`。
///
/// `win_rate` / `avg_profit` 为**小数比例**（真源内部 `* 100`），
/// `total_signals < 3` 时真源直接返回空串。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BacktestStats {
    /// 样本数；小于 3 时返回空串。
    pub total_signals: i32,
    /// 小数比例（如 0.62 → 62%）。
    pub win_rate: f64,
    /// 小数比例（如 0.123 → +12.3%）。
    pub avg_profit: f64,
}

/// 合并文案输出 5 字段，逐字对齐 `alert_text.py:117-123`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergedAlert {
    pub title: String,
    pub signals_text: String,
    pub cycle_info: String,
    pub p_info: PriceInfo,
    pub max_score: i32,
}

/// `quant_alerts_log` 一行记录（9 列中除 id/timestamp 由 DB 生成，其余 7 列显式给出）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantAlertRecord {
    pub symbol: String,
    pub name: Option<String>,
    pub signal_type: String,
    pub timeframe: String,
    pub status: String,
    pub price: Option<f64>,
    pub win_rate: Option<f64>,
}

/// dry-run 预览输出（零外发，只打印）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRunPreview {
    /// `"webhook"` / `"app"` / `"disabled"`。
    pub channel: String,
    pub title: String,
    /// `clean_dispatch_text` 结果。
    pub cleaned_content: String,
    /// `build_webhook_payload` 产物（仅构造）。
    pub payload: Value,
    /// 恒 false（零 HTTP）。
    pub emitted: bool,
}

/// 一条闭环的完整输入（全部注入，无网络/时钟/DB）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineInput {
    pub symbol: String,
    pub stock_name: String,
    pub closes: Vec<f64>,
    pub volumes: Vec<f64>,
    pub macd_hist: Vec<f64>,
    /// Q-A 注入。
    pub pos_desc: String,
    /// Q-D/N4 注入（防抖用 epoch）。
    pub now_epoch: f64,
    /// `"YYYY-MM-DD HH:MM:SS"` UTC+8（复盘用，避免 chrono 序列化差异）。
    pub now_cn: String,
    pub prior_states: Vec<(SignalKey, SignalState)>,
    /// 磁盘缓存 JSON 注入。
    pub cache_data: Value,
    pub merge_items: Vec<MergeSignalItem>,
    pub history_list: Option<Vec<HistoryEntry>>,
    pub last_report_marker: Option<String>,
}

/// 一条闭环的完整输出（确定性 JSON，parity 逐字段比对）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipelineOutput {
    pub scan: DailyScan,
    pub score: i32,
    pub push_outcomes: Vec<(SignalKey, PushOutcome)>,
    pub parsed_cache: ParsedCache,
    pub cache_payload: Value,
    pub report_decision: ReportDecision,
    pub merged_alert: Option<MergedAlert>,
    pub dry_run: DryRunPreview,
}

/// Q-26 返回：落库验收辅助（验 9 字段 / 2 索引 / 可回读，**不验与真源一致**，F2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantLogIntegrity {
    pub table_exists: bool,
    /// 期望 9。
    pub column_count: usize,
    pub column_names: Vec<String>,
    pub index_names: Vec<String>,
    pub row_count: i64,
}

// ─────────────────────────────────────────────────────────────────────────────
// 私有辅助（全部被公开函数调用，避免 dead_code）
// ─────────────────────────────────────────────────────────────────────────────

/// `top` 布尔 → 背离方向枚举（让 `DivergenceKind` 成为真实使用的 API）。
fn divergence_kind(top: bool) -> DivergenceKind {
    if top {
        DivergenceKind::Top
    } else {
        DivergenceKind::Bottom
    }
}

/// 缓存 value 格式判定（让 `CacheValueKind` 成为真实使用的 API）。
fn cache_value_kind(value: &Value) -> CacheValueKind {
    if value.is_object() {
        CacheValueKind::StateObject
    } else {
        CacheValueKind::LegacyTimestamp
    }
}

/// `ReportType` → 真源 snake_case 字符串（用于 `report_key`）。
fn report_type_str(rt: ReportType) -> &'static str {
    match rt {
        ReportType::Morning => "morning",
        ReportType::Afternoon => "afternoon",
    }
}

/// 极值下标：`top=true` 取 argmax、否则 argmin；**ties 取第一个**
/// （对齐 pandas `idxmax` / `idxmin` 返回首个极值 label）。
fn arg_extreme(values: &[f64], kind: DivergenceKind) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, &v) in values.iter().enumerate() {
        match best {
            None => best = Some(i),
            Some(b) => {
                let better = match kind {
                    DivergenceKind::Top => v > values[b],
                    DivergenceKind::Bottom => v < values[b],
                };
                if better {
                    best = Some(i);
                }
            }
        }
    }
    best
}

/// 构造「未触发」决策。
fn skip_report(reason: ReportSkipReason) -> ReportDecision {
    ReportDecision {
        triggered: None,
        report_key: None,
        skip_reason: Some(reason),
        next_marker: None,
    }
}

/// 构造「放行」决策（占位与放行判定同锁完成，`:847-851`）。
fn allow_push(reason: PushReason, current_score: i32, now: f64) -> PushOutcome {
    let reason_text = push_reason_text(&reason);
    PushOutcome {
        allow: true,
        reason,
        reason_text,
        placeholder: Some(SignalState {
            last_score: current_score,
            last_push_ts: now,
        }),
    }
}

/// 解析注入的 `"YYYY-MM-DD HH:MM:SS"`（UTC+8）。
fn parse_now_cn(text: &str) -> Option<DateTime<FixedOffset>> {
    let naive = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok()?;
    naive.and_local_timezone(cn_offset()).single()
}

// ─────────────────────────────────────────────────────────────────────────────
// L1 判定层（Q-01 ~ Q-07，7 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-01] 对齐 `describe_macd_divergence(df, window=30, end_idx=None, top=False)`
/// (`quant_indicators.py:36-97`) 的纯 Rust 算术实现。
///
/// - `closes.len() != macd_hist.len()` / `len < window*2` / 前置不满足 → `None`
///   （**不做**真源 `:95-97` 的静默吞异常，D-09 登记）。
/// - `latest_ok` 用绝对下标 `ri_abs >= curr.len() - 5`（默认 RangeIndex 语义）。
/// - `hist_change_pct` 分母是 `abs(hist_a)`（`:90-92`）。
pub fn describe_macd_divergence(
    closes: &[f64],
    macd_hist: &[f64],
    window: usize,
    end_idx: Option<usize>,
    top: bool,
) -> Option<DivergenceDetail> {
    if closes.len() != macd_hist.len() || window == 0 {
        return None;
    }
    let end = match end_idx {
        Some(i) => i.saturating_add(1).min(closes.len()),
        None => closes.len(),
    };
    let curr = &closes[..end];
    let curr_hist = &macd_hist[..end];
    let n = curr.len();
    if n < window.saturating_mul(2) {
        return None;
    }
    let kind = divergence_kind(top);
    let recent = &curr[n - window..];
    let prev = &curr[n - 2 * window..n - window];
    let recent_hist = &curr_hist[n - window..];
    let prev_hist = &curr_hist[n - 2 * window..n - window];
    let ri_rel = arg_extreme(recent, kind)?;
    let pi_rel = arg_extreme(prev, kind)?;
    let ri_abs = n - window + ri_rel;
    let price_ok = match kind {
        DivergenceKind::Top => recent[ri_rel] > prev[pi_rel],
        DivergenceKind::Bottom => recent[ri_rel] < prev[pi_rel],
    };
    let hist_ok = match kind {
        DivergenceKind::Top => recent_hist[ri_rel] < prev_hist[pi_rel],
        DivergenceKind::Bottom => recent_hist[ri_rel] > prev_hist[pi_rel],
    };
    let latest_ok = ri_abs >= n.saturating_sub(LATEST_OK_WINDOW);
    if !(price_ok && hist_ok && latest_ok) {
        return None;
    }
    let price_a = prev[pi_rel];
    let price_b = recent[ri_rel];
    let hist_a = prev_hist[pi_rel];
    let hist_b = recent_hist[ri_rel];
    let price_change_pct = if price_a != 0.0 {
        (price_b - price_a) / price_a * 100.0
    } else {
        0.0
    };
    let hist_change_pct = if hist_a != 0.0 {
        (hist_b - hist_a) / hist_a.abs() * 100.0
    } else {
        0.0
    };
    Some(DivergenceDetail {
        price_a,
        price_b,
        price_change_pct,
        hist_a,
        hist_b,
        hist_change_pct,
    })
}

/// [Q-02] 对齐 `check_macd_bullish_divergence`（`quant_indicators.py:20-25`）。
pub fn check_macd_bullish_divergence(
    closes: &[f64],
    macd_hist: &[f64],
    window: usize,
    end_idx: Option<usize>,
) -> bool {
    describe_macd_divergence(closes, macd_hist, window, end_idx, false).is_some()
}

/// [Q-03] 对齐 `check_macd_bearish_divergence`（`quant_indicators.py:28-33`）。
pub fn check_macd_bearish_divergence(
    closes: &[f64],
    macd_hist: &[f64],
    window: usize,
    end_idx: Option<usize>,
) -> bool {
    describe_macd_divergence(closes, macd_hist, window, end_idx, true).is_some()
}

/// [Q-04] 对齐 `format_divergence_detail(detail, top=False)`（`:100-112`），逐字符模板。
/// 分隔符为全角 `：` / `（` / `）` / `，`；箭头 ` → ` 两侧各一个空格。
pub fn format_divergence_detail(detail: Option<&DivergenceDetail>, top: bool) -> String {
    let Some(d) = detail else {
        return String::new();
    };
    let kind = if top { "顶背离" } else { "底背离" };
    let hist_dir = if top { "回落" } else { "抬升" };
    let point_lbl = if top { "高点" } else { "低点" };
    format!(
        "{kind}：{point_lbl}A {:.2} → {point_lbl}B {:.2}（{:+.1}%），MACD 柱 {:.3} → {:.3}（{hist_dir} {:.0}%）",
        d.price_a,
        d.price_b,
        d.price_change_pct,
        d.hist_a,
        d.hist_b,
        d.hist_change_pct.abs()
    )
}

/// [Q-05] 放量脉冲纯函数（`quant_indicators.py:366-371`），复用 `indicators::rolling_mean`。
///
/// F1：真源生产链路列名是 `vol` 而此处读 `volume`（`KeyError` 被 `:374-376` 吞掉），
/// Rust 侧 `KlineBar.volume` 无二义性，直接补 `volume` 列 —— **修正真源缺陷的有意偏差**，
/// parity 一律走「注入 `volume` 列」路径。
pub fn volume_pulse(volumes: &[f64], lookback: usize) -> VolumePulse {
    let avg = rolling_mean(volumes, lookback).last().copied().flatten();
    let curr = volumes.last().copied().unwrap_or(0.0);
    match avg {
        Some(a) if a != 0.0 => {
            let ratio = curr / a;
            let is_pulse = curr > a * VOLUME_PULSE_MULTIPLIER;
            let pulse_text = if is_pulse {
                Some(format!("{VOLUME_PULSE_TEXT_PREFIX}{ratio:.1})"))
            } else {
                None
            };
            VolumePulse {
                volume_ratio: ratio,
                is_pulse,
                pulse_text,
            }
        }
        // avg=0 且 curr>0：`is_pulse` 由 `curr > avg*2` 决定，但文案必须避免除零
        // （D-10 显式决策：ratio=0、pulse_text=None）。
        Some(_) => VolumePulse {
            volume_ratio: 0.0,
            is_pulse: curr > 0.0 * VOLUME_PULSE_MULTIPLIER,
            pulse_text: None,
        },
        // 样本不足（rolling_mean 返回 None，等价真源 `NaN`）：`NaN > NaN*2` 恒 false。
        None => VolumePulse {
            volume_ratio: 0.0,
            is_pulse: false,
            pulse_text: None,
        },
    }
}

/// [Q-06] 渲染 pulse 文案；`None` 返回空串。
pub fn format_volume_pulse(pulse: &VolumePulse) -> String {
    pulse.pulse_text.clone().unwrap_or_default()
}

/// [Q-07] 信号名归一化（`quant_engine.py:410` / `scan_rules.py:30-32` 的
/// `.replace(" ", "")`），修正 F4「带空格名导致策略共振从未触发」缺陷。
pub fn normalize_signal_name(name: &str) -> String {
    name.replace(' ', "")
}

// ─────────────────────────────────────────────────────────────────────────────
// L2 组装层（Q-08 ~ Q-11，4 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-08] 对齐 `scan_all_timeframes` 的 daily 子集（`quant_engine.py:650-787`）：
/// `len(bars)<50` 跳过；底/顶背离各自 append 4 字段；`order` 排序保留。
/// `symbol` 为注入参数（上层日志用），不写入 4 字段信号记录。
pub fn scan_daily(
    symbol: &str,
    bars: &[KlineBar],
    macd_hist: &[f64],
    pos_desc: &str,
) -> Vec<SignalRecord> {
    let _ = symbol;
    if bars.len() < MIN_BARS_FOR_SCAN {
        return Vec::new();
    }
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let mut signals: Vec<SignalRecord> = Vec::new();
    if check_macd_bullish_divergence(&closes, macd_hist, MACD_WINDOW, None) {
        signals.push(build_signal(
            DAILY_TF,
            DAILY_CATEGORY,
            SIGNAL_MACD_BOTTOM,
            pos_desc,
        ));
    }
    if check_macd_bearish_divergence(&closes, macd_hist, MACD_WINDOW, None) {
        signals.push(build_signal(
            DAILY_TF,
            DAILY_CATEGORY,
            SIGNAL_MACD_TOP,
            pos_desc,
        ));
    }
    sort_signals(&mut signals);
    signals
}

/// [Q-09] 组装 `DailyScan`（Q-08 + Q-05 + Q-01/Q-04），供 parity emit 与编排层。
pub fn scan_daily_snapshot(
    symbol: &str,
    bars: &[KlineBar],
    macd_hist: &[f64],
    pos_desc: &str,
) -> DailyScan {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let signals = scan_daily(symbol, bars, macd_hist, pos_desc);
    let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
    let bottom = describe_macd_divergence(&closes, macd_hist, MACD_WINDOW, None, false);
    let top = describe_macd_divergence(&closes, macd_hist, MACD_WINDOW, None, true);
    DailyScan {
        symbol: symbol.to_string(),
        bars_len: bars.len(),
        tf: DAILY_TF.to_string(),
        category: DAILY_CATEGORY,
        pos_desc: pos_desc.to_string(),
        signals,
        volume_pulse: pulse,
        divergence_bottom: bottom,
        divergence_top: top,
        divergence_bottom_text: format_divergence_detail(bottom.as_ref(), false),
        divergence_top_text: format_divergence_detail(top.as_ref(), true),
        skipped_short: bars.len() < MIN_BARS_FOR_SCAN,
    }
}

/// [Q-10] 构造单条 `SignalRecord`（对齐 `:665-670` 的 dict 字面量）。
pub fn build_signal(tf: &str, category: i32, name: &str, desc: &str) -> SignalRecord {
    SignalRecord {
        tf: tf.to_string(),
        category,
        name: name.to_string(),
        desc: desc.to_string(),
    }
}

/// [Q-11] 对齐 `order = {"daily":0,...}` 的 `sorted(results, key=...)`（`:785-787`）。
/// Rust `sort_by_key` 为稳定排序。
///
/// 设计 §3.4 标注 `&mut Vec<SignalRecord>`，但 G03 `clippy -D warnings` 的
/// `clippy::ptr_arg` 要求用切片；按「定位根因、不加 `#[allow]` 掩盖 lint」修正为
/// `&mut [SignalRecord]`，行为等价（所有调用点传 `&mut Vec` 自动解引用为切片）。
pub fn sort_signals(signals: &mut [SignalRecord]) {
    signals.sort_by_key(|s| if s.tf == DAILY_TF { TF_ORDER_DAILY } else { 9 });
}

// ─────────────────────────────────────────────────────────────────────────────
// L2' 评分（Q-12 / Q-13，2 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-12] ★ 核心评分：对齐 `calculate_intensity_score` 权重段 + clamp
/// （`quant_engine.py:393-432` / `:489`）。**明确不做** `:434-486` 辅助段（F6）。
///
/// - `curr_len == 0` → 0（`df.empty`，`:399-400`）；`curr_len < 20` → 0（`:405-406`）。
/// - 信号名先 `normalize_signal_name`（`:410`）。
/// - 9 条权重用 `contains` 判定（真源 `in signal_names`，重复不累加）。
/// - `clamp[-5,5]`（`:489`）。
pub fn calculate_intensity_score<'a, I>(signal_names: I, curr_len: usize) -> i32
where
    I: IntoIterator<Item = &'a str>,
{
    if curr_len == 0 || curr_len < MIN_BARS_FOR_SCORE {
        return 0;
    }
    let normalized: Vec<String> = signal_names
        .into_iter()
        .map(normalize_signal_name)
        .collect();
    let mut score: i32 = 0;
    for (name, weight) in SCORE_WEIGHTS {
        if normalized.iter().any(|n| n == name) {
            score += weight;
        }
    }
    score.clamp(SCORE_CLAMP_MIN, SCORE_CLAMP_MAX)
}

/// [Q-13] 便利封装：从 `&[SignalRecord]` 提取 name 后调 Q-12。
pub fn intensity_score_for_signals(signals: &[SignalRecord], curr_len: usize) -> i32 {
    calculate_intensity_score(signals.iter().map(|s| s.name.as_str()), curr_len)
}

// ─────────────────────────────────────────────────────────────────────────────
// L3 决策层（Q-14 ~ Q-23，10 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-14] 对齐 `_should_push_signal`（`quant_worker.py:804-852`）的 5 分支。
/// `now` 一律注入（真源 `:817` `time.time()`）；`allow` 时返回占位 `SignalState`。
/// `min_push_score` 不在本函数内拦截（真源在 `:1185-1190` 外层），由编排层过滤（D-11）。
pub fn should_push_signal(
    state: Option<&SignalState>,
    current_score: i32,
    now: f64,
    cfg: &DebounceConfig,
) -> PushOutcome {
    let cooldown = cfg.cooldown_seconds;
    let threshold = cfg.score_threshold;
    let Some(s) = state else {
        return allow_push(PushReason::NewSignal, current_score, now);
    };
    let elapsed = now - s.last_push_ts;
    if elapsed < cooldown {
        let score_diff = (current_score - s.last_score).abs();
        if score_diff >= threshold {
            allow_push(
                PushReason::ScoreChanged {
                    from: s.last_score,
                    to: current_score,
                },
                current_score,
                now,
            )
        } else {
            let remain_secs = (cooldown - elapsed) as i64;
            let reason = PushReason::CoolingDown { remain_secs };
            let reason_text = push_reason_text(&reason);
            PushOutcome {
                allow: false,
                reason,
                reason_text,
                placeholder: None,
            }
        }
    } else {
        allow_push(PushReason::CooldownEnded, current_score, now)
    }
}

/// [Q-15] 渲染 reason 逐字符文案（真源 4 类字符串），供 parity 直接比对。
pub fn push_reason_text(reason: &PushReason) -> String {
    match reason {
        PushReason::NewSignal => "新信号".to_string(),
        PushReason::ScoreChanged { from, to } => {
            format!("评分显著变化 ({from:+}→{to:+})")
        }
        PushReason::CoolingDown { remain_secs } => {
            format!("冷却中 (剩余{remain_secs}s)")
        }
        PushReason::CooldownEnded => "冷却结束".to_string(),
    }
}

/// [Q-16] 发送失败回滚：对齐 `quant_worker.py:1010` / `:1108` 的
/// `self._signal_states.pop((symbol, ps["sig_name"]), None)`。返回是否真的删掉了 key。
pub fn rollback_push_state(states: &mut Vec<(SignalKey, SignalState)>, key: &SignalKey) -> bool {
    let before = states.len();
    states.retain(|(k, _)| k != key);
    states.len() < before
}

/// [Q-17] 对齐 `parse_cache_payload(data, now, expiry_seconds)`（`signal_cache.py:20-64`）：
/// - `key.split("::")` 必须恰好 2 段，否则 `skipped_bad_keys += 1`（真源 `continue`）。
/// - 新格式 dict → `signal_states` + `last_signal_time`；旧格式裸数字 → 只 `last_signal_time`。
/// - 非数值 / 非有限（NaN/Inf）/ `now - v > expiry`（**严格大于**）三项均剔除并计入
///   `expired_count`；剔除项同时从两个集合删。
/// - 输出按 `(symbol, sig_name)` 字典序排序，保证 parity 确定性（K8）。
///
/// 注：serde_json 的 `Value::Number` 不可能是 NaN/Inf，故 Rust 侧对「非有限值」
/// 以「非数值 JSON 类型」等价验证剔除语义；Python golden 用真 `float('nan')` /
/// `float('inf')`，两边输出（三元组）一致。
pub fn parse_cache_payload(data: &Value, now: f64, expiry_seconds: f64) -> ParsedCache {
    let mut out = ParsedCache::default();
    let Some(obj) = data.as_object() else {
        return out;
    };
    // (key, ts, invalid_number, state)
    let mut entries: Vec<(SignalKey, f64, bool, Option<SignalState>)> = Vec::new();
    for (key_str, value) in obj {
        let parts: Vec<&str> = key_str.split(KEY_SEPARATOR).collect();
        if parts.len() != 2 {
            out.skipped_bad_keys += 1;
            continue;
        }
        let key = SignalKey {
            symbol: parts[0].to_string(),
            sig_name: parts[1].to_string(),
        };
        match cache_value_kind(value) {
            CacheValueKind::StateObject => {
                // 取 owned Map，避免 `unwrap_or(&Map::new())` 的临时值借用（E0716）。
                let state_obj = value.as_object().cloned().unwrap_or_default();
                let last_score = state_obj
                    .get("last_score")
                    .and_then(Value::as_i64)
                    .unwrap_or(0) as i32;
                let ts_value = state_obj.get("last_push_ts");
                let (ts, invalid) = match ts_value {
                    // 缺省 last_push_ts → 0（对齐 `value.get("last_push_ts", 0)`）
                    None => (0.0, false),
                    Some(v) => match v.as_f64() {
                        Some(x) if x.is_finite() => (x, false),
                        _ => (f64::NAN, true),
                    },
                };
                entries.push((
                    key,
                    ts,
                    invalid,
                    Some(SignalState {
                        last_score,
                        last_push_ts: ts,
                    }),
                ));
            }
            CacheValueKind::LegacyTimestamp => {
                let (ts, invalid) = match value.as_f64() {
                    Some(x) if x.is_finite() => (x, false),
                    _ => (f64::NAN, true),
                };
                entries.push((key, ts, invalid, None));
            }
        }
    }
    for (key, ts, invalid, state) in entries {
        if invalid || (now - ts) > expiry_seconds {
            out.expired_count += 1;
            continue;
        }
        out.last_signal_time.push((key.clone(), ts));
        if let Some(st) = state {
            out.signal_states.push((key, st));
        }
    }
    let cmp_key = |a: &SignalKey, b: &SignalKey| {
        a.symbol
            .cmp(&b.symbol)
            .then_with(|| a.sig_name.cmp(&b.sig_name))
    };
    out.last_signal_time.sort_by(|a, b| cmp_key(&a.0, &b.0));
    out.signal_states.sort_by(|a, b| cmp_key(&a.0, &b.0));
    out
}

/// [Q-18] 对齐 `build_cache_payload(signal_states)`（`signal_cache.py:67-72`）：
/// key = `"{symbol}::{sig_name}"`，值序列化 `SignalState`。
pub fn build_cache_payload(states: &[(SignalKey, SignalState)]) -> Value {
    let mut sorted: Vec<&(SignalKey, SignalState)> = states.iter().collect();
    sorted.sort_by(|a, b| {
        a.0.symbol
            .cmp(&b.0.symbol)
            .then_with(|| a.0.sig_name.cmp(&b.0.sig_name))
    });
    let mut map = Map::new();
    for (key, state) in sorted {
        map.insert(
            format!("{}{}{}", key.symbol, KEY_SEPARATOR, key.sig_name),
            json!({"last_score": state.last_score, "last_push_ts": state.last_push_ts}),
        );
    }
    Value::Object(map)
}

/// [Q-19] 对齐 `atomic_write_json(path, data)`（`signal_cache.py:75-91`）：
/// 临时文件 `"{name}.tmp{pid}"` + `std::fs::rename`（`os.replace` 语义）；
/// `ensure_ascii=False` → `serde_json::to_string_pretty`（中文不转义）；
/// `finally` 清理残留临时文件。只写调用方显式传入的 Rust 侧路径。
pub fn atomic_write_json(path: &Path, data: &Value) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "payload.json".to_string());
    let tmp_path = path.with_file_name(format!("{name}.tmp{}", std::process::id()));
    let text =
        serde_json::to_string_pretty(data).map_err(|e| std::io::Error::other(e.to_string()))?;
    let write_result = std::fs::write(&tmp_path, text);
    let result = match write_result {
        Ok(()) => std::fs::rename(&tmp_path, path),
        Err(e) => Err(e),
    };
    // finally：清理残留临时文件（替换成功时 tmp 已不存在）。
    if tmp_path.exists() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    result
}

/// [Q-21] 解析 `"HH:MM"`（对齐 `quant_worker.py:249-255` 与
/// `quant_page.py:519-524` 的 `re.fullmatch(r"([01]?\d|2[0-3]):([0-5]\d)")`）。
/// **不引入 regex crate**，手写等价状态机（先例 `notify.rs:156-159`）。
/// 非法 → `None`。
pub fn parse_report_time(value: &str) -> Option<(u32, u32)> {
    let text = value.trim();
    let mut parts = text.split(':');
    let hour_text = parts.next()?;
    let minute_text = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let hb = hour_text.as_bytes();
    if hb.is_empty() || hb.len() > 2 || !hb.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // `[01]?\d | 2[0-3]`：2 位时首位须 0/1/2，且首位 2 时次位须 0-3。
    if hb.len() == 2 {
        match hb[0] {
            b'0' | b'1' => {}
            b'2' if hb[1] <= b'3' => {}
            _ => return None,
        }
    }
    let mb = minute_text.as_bytes();
    // `[0-5]\d`：分钟恰好 2 位，首位 0-5。
    if mb.len() != 2 || !mb.iter().all(u8::is_ascii_digit) || mb[0] > b'5' {
        return None;
    }
    let hour: u32 = hour_text.parse().ok()?;
    let minute: u32 = minute_text.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

/// [Q-22] 对齐 `merge_signals_text(symbol, stock_name, signals_data, history_list)`
/// （`alert_text.py:45-123`）：空 → `None`；`max(score)` 取主评分（并列取第一个，
/// 对齐 Python `max`）；前缀三选一；`price_suffix`；`score_summary`；
/// `cycle_info` 三段模板 + 历史段；返回 5 字段。
pub fn merge_signals_text(
    symbol: &str,
    stock_name: &str,
    signals_data: &[MergeSignalItem],
    history_list: Option<&[HistoryEntry]>,
) -> Option<MergedAlert> {
    if signals_data.is_empty() {
        return None;
    }
    // Python `max` 对并列返回第一个 → 只在严格更大时更新。
    let mut max_sig = &signals_data[0];
    for item in &signals_data[1..] {
        if item.score > max_sig.score {
            max_sig = item;
        }
    }
    let is_confluence = signals_data.iter().any(|s| s.is_confluence);
    let is_priority = signals_data.iter().any(|s| s.is_priority);
    let prefix = if is_confluence {
        "💎【策略共振】"
    } else if is_priority {
        "🔥【精细关注】"
    } else {
        "🚨"
    };
    let p_info = max_sig.p_info;
    let price_suffix = if p_info.price > 0.0 {
        let sign = if p_info.pct >= 0.0 { "+" } else { "" };
        format!(" {sign}{:.2}%", p_info.pct)
    } else {
        " (价格待更新)".to_string()
    };
    let title = format!("{prefix}{stock_name} ({symbol}){price_suffix}");
    let score_summary = signals_data
        .iter()
        .map(|s| format!("{}({:+})", s.sig_name, s.score))
        .collect::<Vec<String>>()
        .join(", ");
    let mut best_audit = &signals_data[0];
    for item in &signals_data[1..] {
        if item.audit.score_offset > best_audit.audit.score_offset {
            best_audit = item;
        }
    }
    let fin_reasons = best_audit.audit.reasons.join(" / ");
    let fin_info = if fin_reasons.is_empty() {
        best_audit.audit.label.clone()
    } else {
        format!("{} {}", best_audit.audit.label, fin_reasons)
    };
    let mut cycle_info = format!(
        "信号组合：{score_summary}\n\n🚀 综合强度：{:+}分\n\n🏥 财务审计：{fin_info}",
        max_sig.score
    );
    let history_text = format_history_text(history_list);
    if !history_text.is_empty() {
        cycle_info.push('\n');
        cycle_info.push_str(&history_text);
    }
    Some(MergedAlert {
        title,
        signals_text: format!("检测到 {} 个技术信号", signals_data.len()),
        cycle_info,
        p_info,
        max_score: max_sig.score,
    })
}

/// [Q-23 修正] 今日轨迹文案：逐字对齐真源 `alert_text.py:14-20`。
///
/// 真源：`if not history_list: return ""`，否则
/// `"\n今日轨迹：" + " → ".join([f"{h['time']} {h['name']}" for h in history_list[-5:]])`。
/// `merge_signals_text`（`:104-115`）在 `history_text` 非空时执行
/// `cycle_info += f"\n{history_text}"`，故最终追加的是「今日轨迹」。
pub fn format_history_text(history_list: Option<&[HistoryEntry]>) -> String {
    let Some(list) = history_list else {
        return String::new();
    };
    if list.is_empty() {
        return String::new();
    }
    let start = list.len().saturating_sub(5);
    let parts: Vec<String> = list[start..]
        .iter()
        .map(|entry| format!("{} {}", entry.time, entry.name))
        .collect();
    let joined = parts.join(" → ");
    format!("\n今日轨迹：{joined}")
}

/// [Q-23 修正] 历史复盘文案：逐字对齐真源 `alert_text.py:35-42` 的
/// `format_backtest_stats`。
///
/// 门槛 `total_signals >= 3`；`wr = win_rate * 100`、`ap = avg_profit * 100`；
/// icon 三档 `wr >= 60 → ✅` / `wr >= 45 → ⚡` / else `⚠️`；
/// 输出 `f"\n历史复盘：{icon} 同类评分胜率 {wr:.0f}% (均益 {ap:+.1f}%)"`。
pub fn format_backtest_stats(stats: Option<&BacktestStats>) -> String {
    let Some(stats) = stats else {
        return String::new();
    };
    if stats.total_signals < 3 {
        return String::new();
    }
    let wr = stats.win_rate * 100.0;
    let ap = stats.avg_profit * 100.0;
    let icon = if wr >= 60.0 {
        "✅"
    } else if wr >= 45.0 {
        "⚡"
    } else {
        "⚠️"
    };
    format!("\n历史复盘：{icon} 同类评分胜率 {wr:.0}% (均益 {ap:+.1}%)")
}

/// [Q-20] ★ 复盘触发纯函数（Q-E：**不复用/不改** `schedule.rs`），
/// 对齐 `check_and_trigger_reports`（`quant_worker.py:220-272`）：
/// - `now` 注入 `DateTime<FixedOffset>`（UTC+8，复用 `cn_offset()` / `hms()`）。
/// - `weekday>=5` → Weekend；`marker_date > today` → FutureMarker。
/// - 闭区间 `[target, target + window_minutes]`（右端含等号）。
/// - `hh<13` → Morning；`report_key = "{today}_{type}"`；`== last_marker` → AlreadyGenerated。
/// - 命中后 `break`（只触发一次），返回 `next_marker` 由调用方写回。
pub fn check_and_trigger_reports(
    now: DateTime<FixedOffset>,
    cfg: &ReportConfig,
    last_marker: Option<&str>,
) -> ReportDecision {
    let today = now.format("%Y-%m-%d").to_string();
    if now.weekday().num_days_from_monday() >= 5 {
        return skip_report(ReportSkipReason::Weekend);
    }
    if let Some(marker) = last_marker {
        if !marker.is_empty() {
            let marker_date = marker.split('_').next().unwrap_or("");
            if marker_date > today.as_str() {
                return skip_report(ReportSkipReason::FutureMarker);
            }
        }
    }
    let times: Vec<String> = if cfg.report_times.is_empty() {
        DEFAULT_DAILY_REPORT_TIMES
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        cfg.report_times.clone()
    };
    let mut invalid_seen = false;
    let mut already_seen = false;
    for time_str in &times {
        let Some((hh, mm)) = parse_report_time(time_str) else {
            invalid_seen = true;
            continue;
        };
        let target_naive = now.date_naive().and_time(hms(hh, mm, 0));
        let Some(target) = target_naive.and_local_timezone(cn_offset()).single() else {
            return skip_report(ReportSkipReason::InvalidNow);
        };
        let upper = target + Duration::minutes(cfg.window_minutes);
        if now < target || now > upper {
            continue;
        }
        let report_type = if hh < REPORT_MORNING_HOUR_CUTOFF {
            ReportType::Morning
        } else {
            ReportType::Afternoon
        };
        let report_key = format!("{today}_{}", report_type_str(report_type));
        if last_marker == Some(report_key.as_str()) {
            already_seen = true;
            continue;
        }
        return ReportDecision {
            triggered: Some(report_type),
            report_key: Some(report_key.clone()),
            skip_reason: None,
            next_marker: Some(report_key),
        };
    }
    let reason = if already_seen {
        ReportSkipReason::AlreadyGenerated
    } else if invalid_seen {
        ReportSkipReason::InvalidTimeConfig
    } else {
        ReportSkipReason::OutsideWindow
    };
    skip_report(reason)
}

// ─────────────────────────────────────────────────────────────────────────────
// L4 出口层（Q-24 ~ Q-26，3 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-24] dry-run 预览（S4-08）：复用**不改** `notify.rs` ——
/// `clean_dispatch_text` / `select_channel` / `build_payload` / `build_webhook_payload`。
/// `push_enabled=false` + `has_*` 恒 false → `PushChannel::Disabled`，`emitted` 恒 false。
/// 全程零 HTTP / 零凭据。
pub fn build_dry_run_preview(title: &str, content: &str) -> DryRunPreview {
    let cleaned = clean_dispatch_text(content);
    let push_cfg = PushConfig {
        push_enabled: false,
        push_mode: None,
        has_app_credentials: false,
        has_webhook: false,
    };
    let channel = select_channel(&push_cfg);
    // `Disabled` 通道恒不构造真实 payload；只调用以复用既有纯函数并断言零外发。
    let disabled_payload = build_payload(channel, title, content, "");
    debug_assert!(disabled_payload.is_none());
    let preview_payload = build_webhook_payload(title, content);
    DryRunPreview {
        channel: "disabled".to_string(),
        title: title.to_string(),
        cleaned_content: cleaned,
        payload: preview_payload,
        emitted: false,
    }
}

/// [Q-25] Q-C：经 `StockStore::connection()` 拿到的 `&Connection` INSERT 7 个显式列；
/// `id` / `timestamp` 由 DB 生成（对齐 `store.rs:82-92` 共 9 列）。
/// **仅 `--quant-log` 显式触发，默认关闭**；`store.rs` 一行不改。
/// 因 F2（真源从未写入），该功能属「新增能力，无可对拍基准」。
pub fn insert_quant_alert(
    conn: &rusqlite::Connection,
    record: &QuantAlertRecord,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO quant_alerts_log (symbol, name, signal_type, timeframe, status, price, win_rate) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            &record.symbol,
            &record.name,
            &record.signal_type,
            &record.timeframe,
            &record.status,
            &record.price,
            &record.win_rate
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// [Q-26] 落库验收辅助：验 9 字段 / 2 索引 / 可回读（**不验与真源一致**，F2）。
pub fn quant_alerts_log_integrity(
    conn: &rusqlite::Connection,
) -> rusqlite::Result<QuantLogIntegrity> {
    let mut col_stmt = conn.prepare("PRAGMA table_info(quant_alerts_log)")?;
    let column_names: Vec<String> = col_stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    drop(col_stmt);
    let mut idx_stmt = conn.prepare("PRAGMA index_list(quant_alerts_log)")?;
    let index_names: Vec<String> = idx_stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    drop(idx_stmt);
    let row_count: i64 = conn.query_row("SELECT COUNT(*) FROM quant_alerts_log", [], |row| {
        row.get(0)
    })?;
    Ok(QuantLogIntegrity {
        table_exists: !column_names.is_empty(),
        column_count: column_names.len(),
        column_names,
        index_names,
        row_count,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// L5 编排层（Q-27 / Q-28，2 个）
// ─────────────────────────────────────────────────────────────────────────────

/// [Q-27] 把 L1~L4 串成一条确定性闭环；全部输入注入，输出确定性 JSON。
pub fn run_quant_pipeline(
    input: &PipelineInput,
    debounce: &DebounceConfig,
    report_cfg: &ReportConfig,
    expiry_seconds: f64,
) -> PipelineOutput {
    let len = input.closes.len();
    let bars: Vec<KlineBar> = (0..len)
        .map(|i| KlineBar {
            date: format!("bar-{i:04}"),
            open: input.closes[i],
            close: input.closes[i],
            high: input.closes[i] + 0.1,
            low: input.closes[i] - 0.1,
            volume: input.volumes.get(i).copied().unwrap_or(0.0),
            extra: Vec::new(),
        })
        .collect();
    let scan = scan_daily_snapshot(&input.symbol, &bars, &input.macd_hist, &input.pos_desc);
    let score = intensity_score_for_signals(&scan.signals, scan.bars_len);

    let mut push_outcomes: Vec<(SignalKey, PushOutcome)> = Vec::new();
    for sig in &scan.signals {
        let key = SignalKey {
            symbol: input.symbol.clone(),
            sig_name: sig.name.clone(),
        };
        // D-11：`min_push_score` 外层拦截，与真源 `:1185-1190` 一致。
        if score < debounce.min_push_score {
            continue;
        }
        let state = input
            .prior_states
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, s)| s);
        push_outcomes.push((
            key,
            should_push_signal(state, score, input.now_epoch, debounce),
        ));
    }

    let parsed_cache = parse_cache_payload(&input.cache_data, input.now_epoch, expiry_seconds);
    let cache_payload = build_cache_payload(&parsed_cache.signal_states);
    let report_decision = match parse_now_cn(&input.now_cn) {
        Some(now) => {
            check_and_trigger_reports(now, report_cfg, input.last_report_marker.as_deref())
        }
        None => skip_report(ReportSkipReason::InvalidNow),
    };
    let merged_alert = merge_signals_text(
        &input.symbol,
        &input.stock_name,
        &input.merge_items,
        input.history_list.as_deref(),
    );
    let (title, content) = match &merged_alert {
        Some(m) => (m.title.clone(), m.cycle_info.clone()),
        None => (
            format!("{} 量化信号", input.stock_name),
            scan.divergence_bottom_text.clone(),
        ),
    };
    let dry_run = build_dry_run_preview(&title, &content);
    PipelineOutput {
        scan,
        score,
        push_outcomes,
        parsed_cache,
        cache_payload,
        report_decision,
        merged_alert,
        dry_run,
    }
}

/// [Q-28] parity emit 入口：写固定 case 的对拍产物到
/// `out_dir/stage4_signals.json`；由 `STAGE4_EMIT=1 cargo test -p stock-core
/// --test stage4_signals` 或 `--quant-parity-emit` CLI 调用。
/// 只写调用方传入的 Rust 侧目录，不写 Python 侧生产库。
pub fn emit_parity_artifact(out_dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    let fixture_path = out_dir
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("stage4_golden")
        .join("fixture.json");
    let fixture_text = std::fs::read_to_string(&fixture_path).map_err(|e| {
        std::io::Error::other(format!(
            "缺少真源 fixture（请先跑 gen_stage4_golden.py）：{}：{e}",
            fixture_path.display()
        ))
    })?;
    let fixture: Value =
        serde_json::from_str(&fixture_text).map_err(|e| std::io::Error::other(e.to_string()))?;
    let cases = build_parity_cases(&fixture)?;
    let artifact = json!({
        "source": "rust_emit",
        "cases": cases,
    });
    let out_path = out_dir.join("stage4_signals.json");
    std::fs::write(
        &out_path,
        serde_json::to_string_pretty(&artifact)
            .map_err(|e| std::io::Error::other(e.to_string()))?,
    )?;
    Ok(out_path)
}

// ─────────────────────────────────────────────────────────────────────────────
// parity case 构造（私有；与 gen_stage4_golden.py 的固定输入逐项对称）
// ─────────────────────────────────────────────────────────────────────────────

/// 从 fixture 的 `cases.<name>.{closes,hist,volumes}` 读确定性数组。
fn fixture_floats(fixture: &Value, case: &str, field: &str) -> std::io::Result<Vec<f64>> {
    let raw = fixture
        .get("cases")
        .and_then(|c| c.get(case))
        .and_then(|c| c.get(field))
        .and_then(Value::as_array)
        .ok_or_else(|| std::io::Error::other(format!("fixture 缺少 cases.{case}.{field}")))?;
    Ok(raw.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
}

fn fixture_pos_desc(fixture: &Value) -> std::io::Result<String> {
    fixture
        .get("pos_desc")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| std::io::Error::other("fixture 缺少 pos_desc"))
}

fn detail_value(detail: Option<&DivergenceDetail>) -> Value {
    match detail {
        Some(d) => json!({
            "price_a": d.price_a,
            "price_b": d.price_b,
            "price_change_pct": d.price_change_pct,
            "hist_a": d.hist_a,
            "hist_b": d.hist_b,
            "hist_change_pct": d.hist_change_pct,
        }),
        None => Value::Null,
    }
}

fn pulse_value(pulse: &VolumePulse) -> Value {
    json!({
        "volume_ratio": pulse.volume_ratio,
        "is_pulse": pulse.is_pulse,
        "pulse_text": pulse.pulse_text,
    })
}

fn parsed_cache_value(cache: &ParsedCache) -> Value {
    let last: Vec<Value> = cache
        .last_signal_time
        .iter()
        .map(|(k, v)| json!([[k.symbol, k.sig_name], v]))
        .collect();
    let states: Vec<Value> = cache
        .signal_states
        .iter()
        .map(|(k, s)| {
            json!([[k.symbol, k.sig_name], {"last_score": s.last_score, "last_push_ts": s.last_push_ts}])
        })
        .collect();
    json!({
        "last_signal_time": last,
        "signal_states": states,
        "expired_count": cache.expired_count,
        "skipped_bad_keys": cache.skipped_bad_keys,
    })
}

fn report_decision_value(decision: &ReportDecision) -> Value {
    json!({
        "triggered": decision.triggered.map(report_type_str),
        "report_key": decision.report_key,
        "skip_reason": decision.skip_reason.map(|r| match r {
            ReportSkipReason::Weekend => "weekend",
            ReportSkipReason::FutureMarker => "future_marker",
            ReportSkipReason::OutsideWindow => "outside_window",
            ReportSkipReason::AlreadyGenerated => "already_generated",
            ReportSkipReason::InvalidTimeConfig => "invalid_time_config",
            ReportSkipReason::InvalidNow => "invalid_now",
        }),
        "next_marker": decision.next_marker,
    })
}

/// 构造全部固定 case 的 Rust 侧 output（与 golden 的 `case` 逐项同名）。
fn build_parity_cases(fixture: &Value) -> std::io::Result<Map<String, Value>> {
    let mut cases = Map::new();
    let window = fixture
        .get("window")
        .and_then(Value::as_u64)
        .unwrap_or(MACD_WINDOW as u64) as usize;
    let lookback = fixture
        .get("lookback")
        .and_then(Value::as_u64)
        .unwrap_or(VOLUME_LOOKBACK as u64) as usize;
    let score_len = fixture
        .get("score_df_len")
        .and_then(Value::as_u64)
        .unwrap_or(60) as usize;
    let now_epoch = fixture
        .get("now_epoch")
        .and_then(Value::as_f64)
        .unwrap_or(1000.0);
    let pos_desc = fixture_pos_desc(fixture)?;

    // ── signal_names_12 ──
    cases.insert(
        "signal_names_12".to_string(),
        json!({"names": ALL_SIGNAL_NAMES}),
    );

    // ── MACD 背离 6 字段 / None ──
    for (case, top) in [
        ("macd_bottom_60", false),
        ("macd_price_a_zero", false),
        ("macd_hist_a_zero", false),
        ("macd_short_59", false),
        ("macd_latest_fail", false),
        ("macd_top_60", true),
    ] {
        let closes = fixture_floats(fixture, case, "closes")?;
        let hist = fixture_floats(fixture, case, "hist")?;
        let detail = describe_macd_divergence(&closes, &hist, window, None, top);
        cases.insert(case.to_string(), detail_value(detail.as_ref()));
    }

    // ── 背离文案 ──
    let bottom_closes = fixture_floats(fixture, "macd_bottom_60", "closes")?;
    let bottom_hist = fixture_floats(fixture, "macd_bottom_60", "hist")?;
    let top_closes = fixture_floats(fixture, "macd_top_60", "closes")?;
    let top_hist = fixture_floats(fixture, "macd_top_60", "hist")?;
    let bottom_detail = describe_macd_divergence(&bottom_closes, &bottom_hist, window, None, false);
    let top_detail = describe_macd_divergence(&top_closes, &top_hist, window, None, true);
    cases.insert(
        "div_text_bottom".to_string(),
        json!({"text": format_divergence_detail(bottom_detail.as_ref(), false)}),
    );
    cases.insert(
        "div_text_top".to_string(),
        json!({"text": format_divergence_detail(top_detail.as_ref(), true)}),
    );
    cases.insert(
        "div_text_none".to_string(),
        json!({"text": format_divergence_detail(None, false)}),
    );

    // ── 放量脉冲 4 条 ──
    for case in ["vol_const", "vol_pulse", "vol_exact_2x", "vol_avg_zero"] {
        let volumes = fixture_floats(fixture, case, "volumes")?;
        let pulse = volume_pulse(&volumes, lookback);
        cases.insert(case.to_string(), pulse_value(&pulse));
    }

    // ── 评分（权重段 + clamp）──
    let score_cases: [(&str, &[&str]); 15] = [
        ("score_empty", &[]),
        ("score_short", &[SIGNAL_MACD_BOTTOM]),
        ("score_macd_bottom", &[SIGNAL_MACD_BOTTOM]),
        ("score_obv_accum", &[SIGNAL_OBV_ACCUM]),
        ("score_vol_price_bottom", &[SIGNAL_VOL_PRICE_BOTTOM]),
        ("score_kdj_golden", &[SIGNAL_KDJ_GOLDEN]),
        ("score_ema_golden", &[SIGNAL_EMA_GOLDEN]),
        ("score_macd_top", &[SIGNAL_MACD_TOP]),
        ("score_vol_price_top", &[SIGNAL_VOL_PRICE_TOP]),
        ("score_kdj_dead", &[SIGNAL_KDJ_DEAD]),
        ("score_ema_dead", &[SIGNAL_EMA_DEAD]),
        (
            "score_clamp_up",
            &[
                SIGNAL_MACD_BOTTOM,
                SIGNAL_OBV_ACCUM,
                SIGNAL_VOL_PRICE_BOTTOM,
                SIGNAL_KDJ_GOLDEN,
                SIGNAL_EMA_GOLDEN,
            ],
        ),
        (
            "score_clamp_down",
            &[
                SIGNAL_MACD_TOP,
                SIGNAL_VOL_PRICE_TOP,
                SIGNAL_KDJ_DEAD,
                SIGNAL_EMA_DEAD,
            ],
        ),
        ("score_spaced_name", &["MACD 底背离"]),
        (
            "score_all_nine",
            &[
                SIGNAL_MACD_BOTTOM,
                SIGNAL_OBV_ACCUM,
                SIGNAL_VOL_PRICE_BOTTOM,
                SIGNAL_KDJ_GOLDEN,
                SIGNAL_EMA_GOLDEN,
                SIGNAL_MACD_TOP,
                SIGNAL_VOL_PRICE_TOP,
                SIGNAL_KDJ_DEAD,
                SIGNAL_EMA_DEAD,
            ],
        ),
    ];
    for (case, names) in score_cases {
        let curr_len = if case == "score_empty" {
            0
        } else if case == "score_short" {
            19
        } else {
            score_len
        };
        let score = calculate_intensity_score(names.iter().copied(), curr_len);
        cases.insert(case.to_string(), json!({"score": score}));
    }

    // ── 信号记录 4 字段 + 排序 ──
    let make_bars = |closes: &Vec<f64>, volumes: &[f64]| -> Vec<KlineBar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| KlineBar {
                date: format!("bar-{i:04}"),
                open: c,
                close: c,
                high: c + 0.1,
                low: c - 0.1,
                volume: volumes.get(i).copied().unwrap_or(1000.0),
                extra: Vec::new(),
            })
            .collect()
    };
    let const_volumes = fixture_floats(fixture, "vol_const", "volumes")?;
    let bars = make_bars(&bottom_closes, &const_volumes);
    let signals = scan_daily("sh600519", &bars, &bottom_hist, &pos_desc);
    cases.insert(
        "signal_records_bottom".to_string(),
        json!({"signals": signals}),
    );
    let short_closes = fixture_floats(fixture, "macd_short_59", "closes")?;
    let short_hist = fixture_floats(fixture, "macd_short_59", "hist")?;
    let short_bars = make_bars(&short_closes, &const_volumes);
    let short_signals = scan_daily("sh600519", &short_bars, &short_hist, &pos_desc);
    cases.insert(
        "signal_records_short".to_string(),
        json!({"signals": short_signals}),
    );
    // 底 + 顶同时命中（两个独立构造合并）→ 验证 4 字段与稳定排序。
    let mut both = scan_daily("sh600519", &bars, &bottom_hist, &pos_desc);
    both.push(build_signal(
        DAILY_TF,
        DAILY_CATEGORY,
        SIGNAL_MACD_TOP,
        &pos_desc,
    ));
    sort_signals(&mut both);
    cases.insert(
        "signal_records_sorted".to_string(),
        json!({"signals": both}),
    );

    // ── 防抖 5 分支 ──
    let debounce = DebounceConfig {
        cooldown_seconds: DEFAULT_COOLDOWN_SECONDS,
        score_threshold: DEFAULT_SCORE_THRESHOLD,
        min_push_score: DEFAULT_MIN_PUSH_SCORE,
    };
    let prior = SignalState {
        last_score: 3,
        last_push_ts: 1000.0,
    };
    let ended = SignalState {
        last_score: 3,
        last_push_ts: 1000.0 - DEFAULT_COOLDOWN_SECONDS,
    };
    let push_specs: [(&str, Option<&SignalState>, i32, f64); 4] = [
        ("push_new_signal", None, 3, now_epoch),
        ("push_cooldown_small_diff", Some(&prior), 3, now_epoch),
        ("push_cooldown_score_changed", Some(&prior), 5, now_epoch),
        ("push_cooldown_ended", Some(&ended), 3, now_epoch),
    ];
    for (case, state, score, now) in push_specs {
        let outcome = should_push_signal(state, score, now, &debounce);
        cases.insert(
            case.to_string(),
            json!({
                "allow": outcome.allow,
                "reason_text": outcome.reason_text,
                "placeholder": outcome.placeholder,
            }),
        );
    }

    // ── 缓存解析 ──
    let cache_specs: [(&str, Value, f64, f64); 6] = [
        (
            "cache_new_format",
            json!({"sh600519::MACD底背离": {"last_score": 3, "last_push_ts": 900.0}}),
            now_epoch,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
        (
            "cache_legacy_timestamp",
            json!({"sh600519::MACD底背离": 900.0}),
            now_epoch,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
        (
            "cache_bad_key",
            json!({"good": 900.0, "a::b::c": 900.0, "ok::key": 900.0}),
            now_epoch,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
        (
            "cache_non_finite",
            json!({
                "a::nan": "NaN",
                "b::inf": "Infinity",
                "c::str": "oops",
                "d::ok": 900.0
            }),
            now_epoch,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
        (
            "cache_expiry_strictly_greater",
            json!({
                "a::exact": 13600.0,
                "b::over": 13599.0
            }),
            100000.0,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
        (
            "cache_24h_sliding",
            json!({
                "a::cross_day": 1600.0,
                "b::old": 1599.0
            }),
            88000.0,
            SIGNAL_CACHE_EXPIRY_SECONDS,
        ),
    ];
    for (case, data, now, expiry) in cache_specs {
        let parsed = parse_cache_payload(&data, now, expiry);
        cases.insert(case.to_string(), parsed_cache_value(&parsed));
    }

    // ── 合并文案 + 历史复盘 ──
    let item_a = MergeSignalItem {
        sig_name: SIGNAL_MACD_BOTTOM.to_string(),
        score: 3,
        is_confluence: false,
        is_priority: false,
        p_info: PriceInfo {
            price: 1800.5,
            pct: 1.2,
        },
        audit: AuditInfo {
            label: "🟢 优质 ROE稳定".to_string(),
            reasons: Vec::new(),
            score_offset: 0.0,
        },
    };
    let item_b = MergeSignalItem {
        sig_name: SIGNAL_OBV_ACCUM.to_string(),
        score: 2,
        is_confluence: false,
        is_priority: false,
        p_info: PriceInfo {
            price: 1800.5,
            pct: 1.2,
        },
        audit: AuditInfo::default(),
    };
    let merged = merge_signals_text(
        "sh600519",
        "贵州茅台",
        &[item_a.clone(), item_b.clone()],
        None,
    );
    cases.insert("merge_two_signals".to_string(), json!({"merged": merged}));
    cases.insert(
        "merge_empty".to_string(),
        json!({"merged": merge_signals_text("sh600519", "贵州茅台", &[], None)}),
    );
    // ── Q-23 Round 1：今日轨迹 / 历史复盘语义拆分 + merge history 非空覆盖 ──
    // 6 条 → 真源取 `[-5:]` 截断到后 5 条，连接符与前缀逐字符对齐。
    let history: Vec<HistoryEntry> = [
        ("09:35", SIGNAL_MACD_BOTTOM),
        ("10:02", SIGNAL_KDJ_GOLDEN),
        ("10:47", SIGNAL_OBV_ACCUM),
        ("11:05", SIGNAL_EMA_GOLDEN),
        ("11:20", SIGNAL_RSRS_STRONG),
        ("11:31", SIGNAL_VOL_PRICE_BOTTOM),
    ]
    .iter()
    .map(|(time, name)| HistoryEntry {
        time: (*time).to_string(),
        name: (*name).to_string(),
    })
    .collect();
    cases.insert(
        "history_text_nonempty".to_string(),
        json!({"text": format_backtest_stats(Some(&BacktestStats {
            total_signals: 3,
            win_rate: 0.62,
            avg_profit: 0.123,
        }))}),
    );
    cases.insert(
        "today_track_nonempty".to_string(),
        json!({"text": format_history_text(Some(&history))}),
    );
    cases.insert(
        "today_track_empty".to_string(),
        json!({"text": format_history_text(Some(&[]))}),
    );
    cases.insert(
        "merge_with_history".to_string(),
        json!({"merged": merge_signals_text(
            "sh600519",
            "贵州茅台",
            &[item_a, item_b],
            Some(&history),
        )}),
    );
    cases.insert(
        "backtest_stats_icon_bolt".to_string(),
        json!({"text": format_backtest_stats(Some(&BacktestStats {
            total_signals: 3,
            win_rate: 0.50,
            avg_profit: 0.05,
        }))}),
    );
    cases.insert(
        "backtest_stats_icon_warn".to_string(),
        json!({"text": format_backtest_stats(Some(&BacktestStats {
            total_signals: 3,
            win_rate: 0.30,
            avg_profit: -0.02,
        }))}),
    );
    cases.insert(
        "backtest_stats_below_threshold".to_string(),
        json!({"text": format_backtest_stats(Some(&BacktestStats {
            total_signals: 2,
            win_rate: 0.62,
            avg_profit: 0.123,
        }))}),
    );

    // ── 复盘触发 6+2 边界 ──
    let report_cfg = ReportConfig {
        report_times: DEFAULT_DAILY_REPORT_TIMES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        window_minutes: DEFAULT_REPORT_WINDOW_MINUTES,
    };
    let report_specs: [(&str, &str, Option<&str>); 8] = [
        ("report_1135_morning", "2026-11-06 11:35:00", None),
        ("report_1505_afternoon", "2026-11-06 15:05:00", None),
        ("report_1535_right_boundary", "2026-11-06 15:35:00", None),
        ("report_1536_outside", "2026-11-06 15:36:00", None),
        ("report_weekend", "2026-11-07 11:35:00", None),
        (
            "report_already_generated",
            "2026-11-06 11:35:00",
            Some("2026-11-06_morning"),
        ),
        (
            "report_future_marker",
            "2026-11-06 11:35:00",
            Some("2026-11-07_morning"),
        ),
        ("report_invalid_time", "2026-11-06 11:35:00", None),
    ];
    for (case, now_cn, marker) in report_specs {
        let now = parse_now_cn(now_cn)
            .ok_or_else(|| std::io::Error::other(format!("{case} 注入时刻无法解析")))?;
        let cfg = if case == "report_invalid_time" {
            ReportConfig {
                report_times: vec!["bad-time".to_string()],
                window_minutes: DEFAULT_REPORT_WINDOW_MINUTES,
            }
        } else {
            report_cfg.clone()
        };
        cases.insert(
            case.to_string(),
            report_decision_value(&check_and_trigger_reports(now, &cfg, marker)),
        );
    }

    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::StockStore;

    const EPS: f64 = 1e-9;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= EPS
    }

    /// 平台序列（close 全 base、柱全 0.0），保证 idxmin/idxmax 落在唯一注入极值点。
    fn platform(n: usize, base: f64) -> (Vec<f64>, Vec<f64>) {
        (vec![base; n], vec![0.0; n])
    }

    /// §3.5.1 离线验证过的底背离样例（price_a=10.0 / hist_a=-0.5 / price_b=9.5 / hist_b=-0.3）。
    fn bottom_case() -> (Vec<f64>, Vec<f64>) {
        let (mut closes, mut hist) = platform(60, 11.0);
        closes[25] = 10.0;
        hist[25] = -0.5;
        closes[55] = 9.5;
        hist[55] = -0.3;
        (closes, hist)
    }

    /// §3.5.1 离线验证过的顶背离样例。
    fn top_case() -> (Vec<f64>, Vec<f64>) {
        let (mut closes, mut hist) = platform(60, 11.0);
        closes[25] = 12.0;
        hist[25] = 0.5;
        closes[57] = 13.0;
        hist[57] = 0.3;
        (closes, hist)
    }

    fn debounce() -> DebounceConfig {
        DebounceConfig {
            cooldown_seconds: DEFAULT_COOLDOWN_SECONDS,
            score_threshold: DEFAULT_SCORE_THRESHOLD,
            min_push_score: DEFAULT_MIN_PUSH_SCORE,
        }
    }

    fn report_cfg() -> ReportConfig {
        ReportConfig {
            report_times: DEFAULT_DAILY_REPORT_TIMES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            window_minutes: DEFAULT_REPORT_WINDOW_MINUTES,
        }
    }

    fn now_cn(text: &str) -> DateTime<FixedOffset> {
        parse_now_cn(text).expect("固定注入时刻合法")
    }

    fn merge_items() -> Vec<MergeSignalItem> {
        vec![
            MergeSignalItem {
                sig_name: SIGNAL_MACD_BOTTOM.to_string(),
                score: 3,
                is_confluence: false,
                is_priority: false,
                p_info: PriceInfo {
                    price: 1800.5,
                    pct: 1.2,
                },
                audit: AuditInfo {
                    label: "🟢 优质 ROE稳定".to_string(),
                    reasons: Vec::new(),
                    score_offset: 0.0,
                },
            },
            MergeSignalItem {
                sig_name: SIGNAL_OBV_ACCUM.to_string(),
                score: 2,
                is_confluence: false,
                is_priority: false,
                p_info: PriceInfo {
                    price: 1800.5,
                    pct: 1.2,
                },
                audit: AuditInfo::default(),
            },
        ]
    }

    fn pipeline_input() -> PipelineInput {
        let (closes, hist) = bottom_case();
        PipelineInput {
            symbol: "sh600519".to_string(),
            stock_name: "贵州茅台".to_string(),
            closes,
            volumes: vec![1000.0; 60],
            macd_hist: hist,
            pos_desc: " 🟡 中位震荡（注入）".to_string(),
            now_epoch: 1000.0,
            now_cn: "2026-11-06 11:35:00".to_string(),
            prior_states: Vec::new(),
            cache_data: json!({}),
            merge_items: merge_items(),
            history_list: None,
            last_report_marker: None,
        }
    }

    // ═══════════════════════════════════════════════════════════════════════
    // T01 · 判定层 / 组装层 / 评分（18 个）
    // ═══════════════════════════════════════════════════════════════════════

    #[test]
    fn macd_bottom_detail_six_fields() {
        let (closes, hist) = bottom_case();
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false)
            .expect("底背离应命中");
        assert!(near(d.price_a, 10.0));
        assert!(near(d.price_b, 9.5));
        assert!(near(d.price_change_pct, -5.0));
        assert!(near(d.hist_a, -0.5));
        assert!(near(d.hist_b, -0.3));
        assert!(near(d.hist_change_pct, 40.0));
        assert!(check_macd_bullish_divergence(
            &closes,
            &hist,
            MACD_WINDOW,
            None
        ));
        assert!(!check_macd_bearish_divergence(
            &closes,
            &hist,
            MACD_WINDOW,
            None
        ));
    }

    #[test]
    fn macd_top_detail_six_fields() {
        let (closes, hist) = top_case();
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, true)
            .expect("顶背离应命中");
        assert!(near(d.price_a, 12.0));
        assert!(near(d.price_b, 13.0));
        assert!(near(d.price_change_pct, 8.333333333333332));
        assert!(near(d.hist_a, 0.5));
        assert!(near(d.hist_b, 0.3));
        // 分母是 abs(hist_a)：(0.3-0.5)/0.5*100 = -40.0
        assert!(near(d.hist_change_pct, -40.0));
        assert!(check_macd_bearish_divergence(
            &closes,
            &hist,
            MACD_WINDOW,
            None
        ));
    }

    #[test]
    fn macd_len_less_than_2window_none() {
        let (closes, hist) = platform(59, 11.0);
        assert!(describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false).is_none());
        assert!(describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, true).is_none());
        // 不等长双切片也返回 None（不 panic）
        assert!(describe_macd_divergence(&closes, &hist[..58], MACD_WINDOW, None, false).is_none());
    }

    #[test]
    fn macd_latest_ok_boundary() {
        // 极值落在 n-5=55 → latest_ok 命中
        let (closes, hist) = bottom_case();
        assert!(describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false).is_some());
        // 极值落在 n-6=54 → latest_ok 失败
        let (mut c2, mut h2) = platform(60, 11.0);
        c2[25] = 10.0;
        h2[25] = -0.5;
        c2[54] = 9.5;
        h2[54] = -0.3;
        assert!(describe_macd_divergence(&c2, &h2, MACD_WINDOW, None, false).is_none());
    }

    #[test]
    fn macd_price_a_zero_guard() {
        let (mut closes, mut hist) = platform(60, 11.0);
        closes[25] = 0.0;
        hist[25] = -0.5;
        closes[55] = -1.0;
        hist[55] = -0.3;
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false)
            .expect("price_a=0 仍可命中");
        assert!(near(d.price_a, 0.0));
        assert!(near(d.price_change_pct, 0.0));
        assert!(near(d.hist_change_pct, 40.0));
    }

    #[test]
    fn macd_hist_a_zero_guard() {
        let (mut closes, mut hist) = platform(60, 11.0);
        closes[25] = 10.0;
        hist[25] = 0.0;
        closes[55] = 9.5;
        hist[55] = 0.3;
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false)
            .expect("hist_a=0 仍可命中");
        assert!(near(d.hist_a, 0.0));
        assert!(near(d.hist_change_pct, 0.0));
    }

    #[test]
    fn macd_idxmax_ties_first() {
        // prev 段两个并列最小值：下标 10(hist=-0.5) 与 20(hist=-0.9)。
        // pandas idxmin 取首个 → hist_a 应为 -0.5。
        let (mut closes, mut hist) = platform(60, 11.0);
        closes[10] = 10.0;
        hist[10] = -0.5;
        closes[20] = 10.0;
        hist[20] = -0.9;
        closes[55] = 9.5;
        hist[55] = -0.3;
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false)
            .expect("并列极值仍应命中");
        assert!(near(d.hist_a, -0.5));
        assert_eq!(
            arg_extreme(&[3.0, 1.0, 1.0, 9.0], DivergenceKind::Bottom),
            Some(1)
        );
        assert_eq!(
            arg_extreme(&[3.0, 9.0, 9.0, 1.0], DivergenceKind::Top),
            Some(1)
        );
    }

    #[test]
    fn format_divergence_bottom_exact() {
        let (closes, hist) = bottom_case();
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false);
        assert_eq!(
            format_divergence_detail(d.as_ref(), false),
            "底背离：低点A 10.00 → 低点B 9.50（-5.0%），MACD 柱 -0.500 → -0.300（抬升 40%）"
        );
    }

    #[test]
    fn format_divergence_top_exact() {
        let (closes, hist) = top_case();
        let d = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, true);
        assert_eq!(
            format_divergence_detail(d.as_ref(), true),
            "顶背离：高点A 12.00 → 高点B 13.00（+8.3%），MACD 柱 0.500 → 0.300（回落 40%）"
        );
    }

    #[test]
    fn format_divergence_none_empty() {
        assert_eq!(format_divergence_detail(None, false), "");
        assert_eq!(format_divergence_detail(None, true), "");
    }

    #[test]
    fn volume_pulse_ratio_1e9() {
        // 19 根 1000 + 末根 3000 → avg=1100, ratio=3000/1100
        let mut volumes = vec![1000.0; 19];
        volumes.push(3000.0);
        let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
        assert!(near(pulse.volume_ratio, 3000.0 / 1100.0));
        assert!(pulse.is_pulse);
    }

    #[test]
    fn volume_pulse_avg_zero() {
        // F1：真源生产链路列名 vol，此处注入 volume 序列（有意偏差）。
        let volumes = vec![0.0; 20];
        let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
        assert!(near(pulse.volume_ratio, 0.0));
        assert!(!pulse.is_pulse);
        assert_eq!(pulse.pulse_text, None);
    }

    #[test]
    fn volume_pulse_short_sample() {
        let volumes = vec![1000.0; 19];
        let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
        assert!(near(pulse.volume_ratio, 0.0));
        assert!(!pulse.is_pulse);
        assert_eq!(format_volume_pulse(&pulse), "");
    }

    #[test]
    fn volume_pulse_exactly_2x_false() {
        // 19 根 900 + 末根 1900 → avg=(19*900+1900)/20=950，ratio 恰为 2.0。
        // 真源是严格大于 `vol_curr > vol_avg20 * 2.0`，故 == 2.0 不触发。
        let mut volumes = vec![900.0; 19];
        volumes.push(1900.0);
        let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
        assert!(near(pulse.volume_ratio, 2.0));
        assert!(!pulse.is_pulse);
        assert_eq!(pulse.pulse_text, None);
    }

    #[test]
    fn volume_pulse_text_exact() {
        let mut volumes = vec![1000.0; 19];
        volumes.push(3000.0);
        let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
        assert_eq!(format_volume_pulse(&pulse), "🚀 异常放量 (x2.7)");
    }

    #[test]
    fn signal_names_all_12_locked() {
        // F4：12 个常量逐字、无空格；归一化后带空格名可命中。
        assert_eq!(ALL_SIGNAL_NAMES.len(), 12);
        for name in ALL_SIGNAL_NAMES {
            assert!(!name.contains(' '), "信号名 {name} 不应含空格");
        }
        assert_eq!(ALL_SIGNAL_NAMES[0], "MACD底背离");
        assert_eq!(ALL_SIGNAL_NAMES[11], "均线死叉");
        assert_eq!(ALL_SIGNAL_NAMES[6], "量价背离(顶)");
        assert_eq!(ALL_SIGNAL_NAMES[7], "量价背离(底)");
    }

    #[test]
    fn normalize_signal_name_spaces() {
        assert_eq!(normalize_signal_name("MACD 底背离"), SIGNAL_MACD_BOTTOM);
        assert_eq!(normalize_signal_name("均线 死叉"), SIGNAL_EMA_DEAD);
        assert_eq!(normalize_signal_name("MACD底背离"), SIGNAL_MACD_BOTTOM);
        assert_eq!(normalize_signal_name(" KDJ 金叉 "), "KDJ金叉");
    }

    #[test]
    fn score_weights_9_branches_and_clamp() {
        assert_eq!(SCORE_WEIGHTS.len(), 9);
        let singles: [(&str, i32); 9] = [
            (SIGNAL_MACD_BOTTOM, 3),
            (SIGNAL_OBV_ACCUM, 2),
            (SIGNAL_VOL_PRICE_BOTTOM, 2),
            (SIGNAL_KDJ_GOLDEN, 1),
            (SIGNAL_EMA_GOLDEN, 1),
            (SIGNAL_MACD_TOP, -3),
            (SIGNAL_VOL_PRICE_TOP, -2),
            (SIGNAL_KDJ_DEAD, -1),
            (SIGNAL_EMA_DEAD, -1),
        ];
        for (name, expected) in singles {
            assert_eq!(
                calculate_intensity_score([name], 60),
                expected,
                "{name} 权重应为 {expected}"
            );
        }
        // clamp 上界：5 正全给 = 9 → 5
        assert_eq!(
            calculate_intensity_score(
                [
                    SIGNAL_MACD_BOTTOM,
                    SIGNAL_OBV_ACCUM,
                    SIGNAL_VOL_PRICE_BOTTOM,
                    SIGNAL_KDJ_GOLDEN,
                    SIGNAL_EMA_GOLDEN,
                ],
                60
            ),
            SCORE_CLAMP_MAX
        );
        // clamp 下界：4 负全给 = -7 → -5
        assert_eq!(
            calculate_intensity_score(
                [
                    SIGNAL_MACD_TOP,
                    SIGNAL_VOL_PRICE_TOP,
                    SIGNAL_KDJ_DEAD,
                    SIGNAL_EMA_DEAD,
                ],
                60
            ),
            SCORE_CLAMP_MIN
        );
        // df.empty / len(curr) < 20 → 0
        assert_eq!(calculate_intensity_score([SIGNAL_MACD_BOTTOM], 0), 0);
        assert_eq!(calculate_intensity_score([SIGNAL_MACD_BOTTOM], 19), 0);
        // 带空格名归一化后计分
        assert_eq!(calculate_intensity_score(["MACD 底背离"], 60), 3);
        // 9 条全给：3+2+2+1+1-3-2-1-1 = 2
        assert_eq!(calculate_intensity_score(ALL_SIGNAL_NAMES, 60), 2);
        // 便利封装
        let records = vec![build_signal(
            DAILY_TF,
            DAILY_CATEGORY,
            SIGNAL_MACD_BOTTOM,
            "",
        )];
        assert_eq!(intensity_score_for_signals(&records, 60), 3);
    }

    // ═══════════════════════════════════════════════════════════════════════
    // T02 · 防抖 7 + 缓存 8 + 复盘 5 + 合并 2 = 22 个
    // ═══════════════════════════════════════════════════════════════════════

    #[test]
    fn push_new_signal() {
        let out = should_push_signal(None, 3, 1000.0, &debounce());
        assert!(out.allow);
        assert_eq!(out.reason_text, "新信号");
        assert!(matches!(out.reason, PushReason::NewSignal));
        assert!(out.placeholder.is_some());
    }

    #[test]
    fn push_cooldown_small_diff() {
        let state = SignalState {
            last_score: 3,
            last_push_ts: 1000.0,
        };
        let out = should_push_signal(Some(&state), 3, 1000.0, &debounce());
        assert!(!out.allow);
        assert_eq!(out.reason_text, "冷却中 (剩余1800s)");
        assert_eq!(out.placeholder, None);
    }

    #[test]
    fn push_cooldown_score_changed() {
        let state = SignalState {
            last_score: 3,
            last_push_ts: 1000.0,
        };
        let out = should_push_signal(Some(&state), 5, 1000.0, &debounce());
        assert!(out.allow);
        assert_eq!(out.reason_text, "评分显著变化 (+3→+5)");
        assert!(out.placeholder.is_some());
    }

    #[test]
    fn push_cooldown_ended() {
        let state = SignalState {
            last_score: 3,
            last_push_ts: 1000.0 - DEFAULT_COOLDOWN_SECONDS,
        };
        let out = should_push_signal(Some(&state), 3, 1000.0, &debounce());
        assert!(out.allow);
        assert_eq!(out.reason_text, "冷却结束");
    }

    #[test]
    fn push_reason_four_texts_exact() {
        assert_eq!(push_reason_text(&PushReason::NewSignal), "新信号");
        assert_eq!(
            push_reason_text(&PushReason::ScoreChanged { from: 3, to: 5 }),
            "评分显著变化 (+3→+5)"
        );
        assert_eq!(
            push_reason_text(&PushReason::CoolingDown { remain_secs: 1800 }),
            "冷却中 (剩余1800s)"
        );
        assert_eq!(push_reason_text(&PushReason::CooldownEnded), "冷却结束");
        // 负分也强制带符号
        assert_eq!(
            push_reason_text(&PushReason::ScoreChanged { from: -3, to: -5 }),
            "评分显著变化 (-3→-5)"
        );
    }

    #[test]
    fn push_placeholder_written() {
        let out = should_push_signal(None, 5, 1000.0, &debounce());
        assert_eq!(
            out.placeholder,
            Some(SignalState {
                last_score: 5,
                last_push_ts: 1000.0,
            })
        );
    }

    #[test]
    fn push_rollback_on_failure() {
        let key = SignalKey {
            symbol: "sh600519".to_string(),
            sig_name: SIGNAL_MACD_BOTTOM.to_string(),
        };
        let mut states = vec![(
            key.clone(),
            SignalState {
                last_score: 5,
                last_push_ts: 1000.0,
            },
        )];
        assert!(rollback_push_state(&mut states, &key));
        assert!(states.is_empty());
        // 删不存在的 key → false
        assert!(!rollback_push_state(&mut states, &key));
    }

    #[test]
    fn cache_parse_new_format() {
        let data = json!({"sh600519::MACD底背离": {"last_score": 3, "last_push_ts": 900.0}});
        let parsed = parse_cache_payload(&data, 1000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert!(near(parsed.last_signal_time[0].1, 900.0));
        assert_eq!(parsed.signal_states.len(), 1);
        assert_eq!(parsed.signal_states[0].1.last_score, 3);
        assert_eq!(parsed.expired_count, 0);
        assert_eq!(parsed.skipped_bad_keys, 0);
    }

    #[test]
    fn cache_parse_legacy_timestamp() {
        let data = json!({"sh600519::MACD底背离": 900.0});
        let parsed = parse_cache_payload(&data, 1000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert!(parsed.signal_states.is_empty());
        assert_eq!(parsed.expired_count, 0);
    }

    #[test]
    fn cache_parse_bad_key_skipped() {
        let data = json!({"good": 900.0, "a::b::c": 900.0, "ok::key": 900.0});
        let parsed = parse_cache_payload(&data, 1000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.skipped_bad_keys, 2);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert_eq!(parsed.expired_count, 0);
    }

    #[test]
    fn cache_parse_non_finite_removed() {
        // serde_json 无 NaN/Inf 字面量，用非数值 JSON 类型等价验证「剔除语义」。
        let data = json!({
            "a::nan": "NaN",
            "b::inf": "Infinity",
            "c::str": "oops",
            "d::null": Value::Null,
            "e::ok": 900.0
        });
        let parsed = parse_cache_payload(&data, 1000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.expired_count, 4);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert_eq!(parsed.last_signal_time[0].0.sig_name, "ok");
    }

    #[test]
    fn cache_expiry_strictly_greater() {
        // now=100000，now-v == 86400 保留（严格大于才剔除），86401 剔除。
        let data = json!({"a::exact": 13600.0, "b::over": 13599.0});
        let parsed = parse_cache_payload(&data, 100000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.expired_count, 1);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert!(near(parsed.last_signal_time[0].1, 13600.0));
    }

    #[test]
    fn cache_24h_sliding_not_natural_day() {
        // Q-D：跨自然日但 elapsed < 86400 仍保留，不按自然日清零。
        let data = json!({"a::cross_day": 1600.0, "b::old": 1599.0});
        let parsed = parse_cache_payload(&data, 88000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.expired_count, 1);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert_eq!(parsed.last_signal_time[0].0.sig_name, "cross_day");
    }

    #[test]
    fn cache_build_roundtrip() {
        let key = SignalKey {
            symbol: "sh600519".to_string(),
            sig_name: SIGNAL_MACD_BOTTOM.to_string(),
        };
        let states = vec![(
            key.clone(),
            SignalState {
                last_score: 4,
                last_push_ts: 900.0,
            },
        )];
        let payload = build_cache_payload(&states);
        assert_eq!(payload["sh600519::MACD底背离"]["last_score"], json!(4));
        let parsed = parse_cache_payload(&payload, 1000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
        assert_eq!(parsed.signal_states, states);
        assert_eq!(parsed.last_signal_time.len(), 1);
        assert!(near(parsed.last_signal_time[0].1, 900.0));
    }

    #[test]
    fn cache_atomic_write_no_tmp_left() {
        let dir = std::env::temp_dir().join(format!("stage4_atomic_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("临时目录可创建");
        let path = dir.join("cache.json");
        atomic_write_json(&path, &json!({"中文": "值", "n": 1})).expect("原子写成功");
        let text = std::fs::read_to_string(&path).expect("产物可读");
        assert!(text.contains("中文"));
        assert!(text.contains("\"n\": 1"));
        // 覆盖写（os.replace 语义）
        atomic_write_json(&path, &json!({"n": 2})).expect("覆盖写成功");
        let text2 = std::fs::read_to_string(&path).expect("覆盖产物可读");
        assert!(text2.contains("\"n\": 2"));
        let leftovers: Vec<String> = std::fs::read_dir(&dir)
            .expect("目录可读")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn report_1135_morning() {
        let d = check_and_trigger_reports(now_cn("2026-11-06 11:35:00"), &report_cfg(), None);
        assert_eq!(d.triggered, Some(ReportType::Morning));
        assert_eq!(d.report_key.as_deref(), Some("2026-11-06_morning"));
        assert_eq!(d.next_marker.as_deref(), Some("2026-11-06_morning"));
        assert_eq!(d.skip_reason, None);
    }

    #[test]
    fn report_1505_afternoon() {
        let d = check_and_trigger_reports(now_cn("2026-11-06 15:05:00"), &report_cfg(), None);
        assert_eq!(d.triggered, Some(ReportType::Afternoon));
        assert_eq!(d.report_key.as_deref(), Some("2026-11-06_afternoon"));
    }

    #[test]
    fn report_1535_right_boundary() {
        // 闭区间右端含等号：15:05 + 30min = 15:35 应触发
        let d = check_and_trigger_reports(now_cn("2026-11-06 15:35:00"), &report_cfg(), None);
        assert_eq!(d.triggered, Some(ReportType::Afternoon));
    }

    #[test]
    fn report_1536_outside_and_weekend() {
        let outside = check_and_trigger_reports(now_cn("2026-11-06 15:36:00"), &report_cfg(), None);
        assert_eq!(outside.triggered, None);
        assert_eq!(outside.skip_reason, Some(ReportSkipReason::OutsideWindow));
        let weekend = check_and_trigger_reports(now_cn("2026-11-07 11:35:00"), &report_cfg(), None);
        assert_eq!(weekend.triggered, None);
        assert_eq!(weekend.skip_reason, Some(ReportSkipReason::Weekend));
    }

    #[test]
    fn report_already_generated_dedup() {
        let d = check_and_trigger_reports(
            now_cn("2026-11-06 11:35:00"),
            &report_cfg(),
            Some("2026-11-06_morning"),
        );
        assert_eq!(d.triggered, None);
        assert_eq!(d.skip_reason, Some(ReportSkipReason::AlreadyGenerated));
        assert_eq!(d.next_marker, None);
        // 未来日期 marker → FutureMarker
        let future = check_and_trigger_reports(
            now_cn("2026-11-06 11:35:00"),
            &report_cfg(),
            Some("2026-11-07_morning"),
        );
        assert_eq!(future.skip_reason, Some(ReportSkipReason::FutureMarker));
    }

    #[test]
    fn merge_five_fields_exact() {
        let items = merge_items();
        let merged =
            merge_signals_text("sh600519", "贵州茅台", &items, None).expect("非空信号应合并");
        assert_eq!(merged.title, "🚨贵州茅台 (sh600519) +1.20%");
        assert_eq!(merged.signals_text, "检测到 2 个技术信号");
        assert_eq!(
            merged.cycle_info,
            "信号组合：MACD底背离(+3), OBV碎步吸筹(+2)\n\n🚀 综合强度：+3分\n\n🏥 财务审计：🟢 优质 ROE稳定"
        );
        assert_eq!(
            merged.p_info,
            PriceInfo {
                price: 1800.5,
                pct: 1.2
            }
        );
        assert_eq!(merged.max_score, 3);
        // Q-23 Round 1：history 非空 → 逐字符追加「今日轨迹」（真源 :104-115），
        // 绝不再追加「历史复盘」（那是 format_backtest_stats 的语义）。
        let with_history = merge_signals_text(
            "sh600519",
            "贵州茅台",
            &items,
            Some(&[HistoryEntry {
                time: "11:31".to_string(),
                name: SIGNAL_VOL_PRICE_BOTTOM.to_string(),
            }]),
        )
        .expect("非空信号应合并");
        assert!(with_history
            .cycle_info
            .ends_with("\n\n今日轨迹：11:31 量价背离(底)"));
        assert!(!with_history.cycle_info.contains("历史复盘"));
    }

    #[test]
    fn merge_empty_none() {
        assert_eq!(merge_signals_text("sh600519", "贵州茅台", &[], None), None);
        assert_eq!(format_history_text(None), "");
        assert_eq!(format_history_text(Some(&[])), "");
    }

    #[test]
    fn q23_today_track_exact_text() {
        // 6 条 → 取最后 5 条；前缀 / 连接符逐字符对齐 `alert_text.py:14-20`。
        let history: Vec<HistoryEntry> = [
            ("09:35", "MACD底背离"),
            ("10:02", "KDJ金叉"),
            ("10:47", "OBV碎步吸筹"),
            ("11:05", "均线金叉"),
            ("11:20", "RSRS走强"),
            ("11:31", "量价背离(底)"),
        ]
        .iter()
        .map(|(time, name)| HistoryEntry {
            time: (*time).to_string(),
            name: (*name).to_string(),
        })
        .collect();
        let expected = "\n今日轨迹：10:02 KDJ金叉 → 10:47 OBV碎步吸筹 → 11:05 均线金叉 → 11:20 RSRS走强 → 11:31 量价背离(底)";
        assert_eq!(format_history_text(Some(&history)), expected);
        assert_eq!(format_history_text(Some(&history[1..])), expected);
        assert!(
            !expected.contains("历史复盘"),
            "今日轨迹不得串入历史复盘语义"
        );
        assert_eq!(format_history_text(None), "");
        assert_eq!(format_history_text(Some(&[])), "");
    }

    #[test]
    fn q23_backtest_stats_icons_and_threshold() {
        let base = BacktestStats {
            total_signals: 3,
            win_rate: 0.62,
            avg_profit: 0.123,
        };
        assert_eq!(
            format_backtest_stats(Some(&base)),
            "\n历史复盘：✅ 同类评分胜率 62% (均益 +12.3%)"
        );
        let bolt = BacktestStats {
            win_rate: 0.50,
            avg_profit: 0.05,
            ..base
        };
        assert_eq!(
            format_backtest_stats(Some(&bolt)),
            "\n历史复盘：⚡ 同类评分胜率 50% (均益 +5.0%)"
        );
        let warn = BacktestStats {
            win_rate: 0.30,
            avg_profit: -0.02,
            ..base
        };
        assert_eq!(
            format_backtest_stats(Some(&warn)),
            "\n历史复盘：⚠️ 同类评分胜率 30% (均益 -2.0%)"
        );
        assert_eq!(format_backtest_stats(None), "");
        assert_eq!(
            format_backtest_stats(Some(&BacktestStats {
                total_signals: 2,
                ..base
            })),
            ""
        );
        assert_eq!(
            format_history_text(Some(&[HistoryEntry {
                time: "09:35".to_string(),
                name: "MACD底背离".to_string(),
            }])),
            "\n今日轨迹：09:35 MACD底背离"
        );
    }

    #[test]
    fn q23_merge_history_appends_today_track() {
        let items = merge_items();
        let history = vec![HistoryEntry {
            time: "11:31".to_string(),
            name: SIGNAL_VOL_PRICE_BOTTOM.to_string(),
        }];
        let merged = merge_signals_text("sh600519", "贵州茅台", &items, Some(&history))
            .expect("非空信号应合并");
        assert!(merged
            .cycle_info
            .ends_with("\n\n今日轨迹：11:31 量价背离(底)"));
        assert!(!merged.cycle_info.contains("历史复盘"));
        // 无历史时 cycle_info 不含任何轨迹 / 复盘段。
        let plain =
            merge_signals_text("sh600519", "贵州茅台", &items, None).expect("非空信号应合并");
        assert!(!plain.cycle_info.contains("今日轨迹"));
        assert!(!plain.cycle_info.contains("历史复盘"));
    }

    // ═══════════════════════════════════════════════════════════════════════
    // T04 · dry-run 4 + 落库 4 + 编排 2 = 10 个
    // ═══════════════════════════════════════════════════════════════════════

    #[test]
    fn dry_run_clean_dispatch_text_exact() {
        let preview = build_dry_run_preview("标题", "**A**\n## 标题");
        assert_eq!(preview.cleaned_content, "A\n标题");
        assert_eq!(preview.title, "标题");
    }

    #[test]
    fn dry_run_webhook_payload_structure() {
        let preview = build_dry_run_preview("T", "**正文**");
        assert_eq!(
            preview.payload,
            json!({"msgtype": "text", "text": {"content": "【T】\n\n正文"}})
        );
    }

    #[test]
    fn dry_run_channel_disabled() {
        let preview = build_dry_run_preview("T", "正文");
        assert_eq!(preview.channel, "disabled");
    }

    #[test]
    fn dry_run_emitted_false_and_no_http() {
        let preview = build_dry_run_preview("T", "正文");
        assert!(!preview.emitted);
        // 静态核对：quant.rs 生产区代码行（排除注释 / 文档 / 测试模块）零网络调用。
        let source =
            std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/quant.rs"))
                .expect("quant.rs 可读");
        let production = source.split("#[cfg(test)]").next().unwrap_or("");
        let forbidden = [
            concat!("req", "west"),
            concat!("std::", "net"),
            concat!("Tcp", "Stream"),
            concat!("http", "s://"),
        ];
        for line in production.lines() {
            let code = line.trim();
            if code.starts_with("//") || code.starts_with("//!") {
                continue;
            }
            for token in forbidden {
                assert!(
                    !code.contains(token),
                    "生产区代码行不应含网络调用 {token:?}：{code}"
                );
            }
        }
    }

    #[test]
    fn insert_quant_alert_9_columns() {
        let store = StockStore::open_in_memory().expect("内存库可建");
        let integrity = quant_alerts_log_integrity(store.connection()).expect("integrity 可查");
        assert!(integrity.table_exists);
        assert_eq!(integrity.column_count, 9);
        assert_eq!(
            integrity.column_names,
            vec![
                "id",
                "timestamp",
                "symbol",
                "name",
                "signal_type",
                "timeframe",
                "status",
                "price",
                "win_rate",
            ]
        );
    }

    #[test]
    fn insert_quant_alert_2_indexes() {
        let store = StockStore::open_in_memory().expect("内存库可建");
        let mut names = quant_alerts_log_integrity(store.connection())
            .expect("integrity 可查")
            .index_names;
        names.sort();
        assert_eq!(names, vec!["idx_qlog_symbol", "idx_qlog_time"]);
    }

    #[test]
    fn insert_quant_alert_readback() {
        let store = StockStore::open_in_memory().expect("内存库可建");
        let record = QuantAlertRecord {
            symbol: "sh600519".to_string(),
            name: Some("贵州茅台".to_string()),
            signal_type: SIGNAL_MACD_BOTTOM.to_string(),
            timeframe: DAILY_TF.to_string(),
            status: "dry-run".to_string(),
            price: Some(1800.5),
            win_rate: Some(0.62),
        };
        let id = insert_quant_alert(store.connection(), &record).expect("INSERT 成功");
        assert!(id > 0);
        let row: (String, Option<String>, String, String, String, Option<f64>, Option<f64>) = store
            .connection()
            .query_row(
                "SELECT symbol, name, signal_type, timeframe, status, price, win_rate FROM quant_alerts_log WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .expect("可回读");
        assert_eq!(row.0, "sh600519");
        assert_eq!(row.1.as_deref(), Some("贵州茅台"));
        assert_eq!(row.2, SIGNAL_MACD_BOTTOM);
        assert_eq!(row.3, DAILY_TF);
        assert_eq!(row.4, "dry-run");
        assert!(near(row.5.unwrap_or(0.0), 1800.5));
        assert!(near(row.6.unwrap_or(0.0), 0.62));
        assert_eq!(
            quant_alerts_log_integrity(store.connection())
                .expect("integrity 可查")
                .row_count,
            1
        );
    }

    #[test]
    fn quant_log_default_disabled() {
        // Q-C：默认关闭 —— 纯函数层不写库；新建内存库 row_count 恒 0。
        let store = StockStore::open_in_memory().expect("内存库可建");
        assert_eq!(
            quant_alerts_log_integrity(store.connection())
                .expect("integrity 可查")
                .row_count,
            0
        );
        assert_eq!(QUANT_ALERTS_LOG_TABLE, "quant_alerts_log");
        // 编排层输出也零外发
        let output = run_quant_pipeline(
            &pipeline_input(),
            &debounce(),
            &report_cfg(),
            SIGNAL_CACHE_EXPIRY_SECONDS,
        );
        assert!(!output.dry_run.emitted);
        assert_eq!(output.dry_run.channel, "disabled");
    }

    #[test]
    fn pipeline_output_deterministic_json() {
        let input = pipeline_input();
        let a = run_quant_pipeline(
            &input,
            &debounce(),
            &report_cfg(),
            SIGNAL_CACHE_EXPIRY_SECONDS,
        );
        let b = run_quant_pipeline(
            &input,
            &debounce(),
            &report_cfg(),
            SIGNAL_CACHE_EXPIRY_SECONDS,
        );
        assert_eq!(a, b);
        assert_eq!(
            serde_json::to_string_pretty(&a).expect("可序列化"),
            serde_json::to_string_pretty(&b).expect("可序列化")
        );
    }

    #[test]
    fn pipeline_skips_short_bars() {
        let mut input = pipeline_input();
        input.closes = vec![11.0; 49];
        input.volumes = vec![1000.0; 49];
        input.macd_hist = vec![0.0; 49];
        let output = run_quant_pipeline(
            &input,
            &debounce(),
            &report_cfg(),
            SIGNAL_CACHE_EXPIRY_SECONDS,
        );
        assert!(output.scan.skipped_short);
        assert_eq!(output.scan.bars_len, 49);
        assert!(output.scan.signals.is_empty());
        assert_eq!(output.score, 0);
        assert!(output.push_outcomes.is_empty());
    }
}
