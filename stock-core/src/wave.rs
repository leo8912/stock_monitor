//! 阶段 5 · 波浪理论与斐波那契纯算术引擎（对齐 `wave_analyzer.py`）。
//!
//! 只依赖 `std` / `chrono` / `serde_json`：日期以注入的 ISO `YYYY-MM-DD` 字符串
//! 等价实现 `pd.Timestamp`，非法日期解析为 `date_days = None`（等价 `NaT`）。
//! 全部为无副作用纯函数，不读时钟、不联网、不落盘。
//!
//! **有意保留的真源行为（不得「修正」）**：`1.618` 先由 ratios 循环写入、
//! 再被延伸位覆写；`1.272` 为新增键；`duration_days = max(delta.days, 1)`；
//! `升N` / `降N` 独立计数；`avg_days` 默认 20。

use std::collections::BTreeMap;

use chrono::Datelike;
use serde_json::{json, Value};

// ── 常量（S-006 ~ S-014，逐字转录 quant_engine_constants.py:99-131）──

/// S-006 ZigZag 摆动高低点检测阈值（默认 5%）。
pub const WAVE_ZIGZAG_THRESHOLD: f64 = 0.05;
/// S-007 波浪分析所需的最小 K 线数量。
pub const WAVE_MIN_K_COUNT: usize = 50;
/// S-008 全局趋势判断阈值：高点降低超过 8% 判定为下跌趋势。
pub const GLOBAL_TREND_THRESHOLD: f64 = 0.92;
/// S-009 浪段明细最多返回的段数。
pub const MAX_WAVE_SEGMENTS: usize = 6;
/// S-010 无历史浪数据时的默认平均持续天数。
pub const DEFAULT_AVG_DAYS: i64 = 20;
/// S-011 8 项斐波那契比率，顺序与 `MappingProxyType` 一致。
pub const FIBONACCI_RATIOS: &[(&str, f64)] = &[
    ("0.236", 0.236),
    ("0.382", 0.382),
    ("0.500", 0.500),
    ("0.618", 0.618),
    ("0.786", 0.786),
    ("1.000", 1.000),
    ("1.618", 1.618),
    ("2.618", 2.618),
];
/// S-012 浪 5 目标系数（浪 1 幅度 × 系数）。
pub const FIB_WAVE_5_TARGET: f64 = 0.618;
/// S-013 浪 4 回调系数（浪 3 幅度 × 系数）。
pub const FIB_WAVE_4_RETRACE: f64 = 0.382;
/// S-014 B 浪反弹系数（浪 A 幅度 × 系数）。
pub const FIB_WAVE_B_RETRACE: f64 = 0.5;

// ── 类型（S-015 ~ S-023）──

/// S-015 摆动点类型：高点 / 低点 / 最新点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwingKind {
    /// 高点。
    Peak,
    /// 低点。
    Trough,
    /// 最后一根 K 线对应的当前点。
    Current,
}

/// S-016 注入的一根 K 线（替代 pandas DataFrame）。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveBar {
    /// 最高价。
    pub high: f64,
    /// 最低价。
    pub low: f64,
    /// 收盘价。
    pub close: f64,
    /// ISO 日期字符串（等价 `df["datetime"].astype(str)` 或 `df.index.astype(str)`）。
    pub datetime: String,
}

/// S-017 对齐 `SwingPoint.to_dict()` 的 4 字段 + 日期解析结果。
#[derive(Debug, Clone, PartialEq)]
pub struct SwingPoint {
    /// 该点在 K 线序列中的下标。
    pub index: usize,
    /// 摆动点类型。
    pub kind: SwingKind,
    /// 价格。
    pub price: f64,
    /// 原始日期字符串。
    pub date: String,
    /// 解析出的纪元天数；`None` 等价 `pd.NaT`（非法日期）。
    pub date_days: Option<i64>,
}

/// S-018 `current_wave` 的 5 字段。
#[derive(Debug, Clone, PartialEq)]
pub struct CurrentWave {
    /// 浪号（"1"~"5" / "A"~"C" / "unknown"）。
    pub wave: String,
    /// 趋势（"bullish" / "bearish"）。
    pub trend: String,
    /// 通俗描述。
    pub desc: String,
    /// 置信度。
    pub confidence: f64,
    /// 规则校验说明。
    pub rule_check: String,
}

/// S-019 斐波那契位：含 "start" / "end" / 8 ratios / "1.272" / "1.618"（覆写）。
///
/// 用 `BTreeMap` 使 `insert` 天然覆写 "1.618"，与 Python dict 覆写语义一致。
pub type FibLevels = BTreeMap<String, f64>;

/// S-020 `all_waves` 的 10 字段。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveDetail {
    /// 段标签（"升N" / "降N"，独立计数）。
    pub label: String,
    /// 起始日期（原日期串前 10 字符）。
    pub from_date: String,
    /// 结束日期（原日期串前 10 字符）。
    pub to_date: String,
    /// 持续天数（`max(delta.days, 1)`；`NaT` → 0）。
    pub duration_days: i64,
    /// 起始价。
    pub from_price: f64,
    /// 结束价。
    pub to_price: f64,
    /// 价格变化。
    pub price_change: f64,
    /// 百分比变化（除零 → 0）。
    pub pct_change: f64,
    /// 方向（"up" / "down"）。
    pub direction: String,
    /// 是否当前段（仅末段为 true）。
    pub is_current: bool,
}

/// S-021 `remaining_space` 的 4 字段。
#[derive(Debug, Clone, PartialEq)]
pub struct RemainingSpace {
    /// 目标价。
    pub target_price: f64,
    /// 剩余空间百分比。
    pub remaining_pct: f64,
    /// 预计剩余交易日。
    pub remaining_days_est: i64,
    /// 计算依据。
    pub basis: String,
}

/// S-022 局部系数副本（`analyze` 内复制，不改写全局常量）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FibCoefficients {
    /// 浪 5 目标系数。
    pub wave_5_target: f64,
    /// 浪 4 回调系数。
    pub wave_4_retrace: f64,
    /// B 浪反弹系数。
    pub wave_b_retrace: f64,
}

/// S-023 `analyze` 结果容器。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveAnalysisResult {
    /// ZigZag 摆动点序列。
    pub swings: Vec<SwingPoint>,
    /// 当前浪型识别结果。
    pub current_wave: CurrentWave,
    /// 斐波那契回撤 / 延伸位。
    pub fib_levels: FibLevels,
    /// 各浪段的时间与空间明细。
    pub all_waves: Vec<WaveDetail>,
    /// 当前浪剩余空间预估（可选）。
    pub remaining_space: Option<RemainingSpace>,
}

/// 把 ISO 日期串解析为纪元天数；非法日期返回 `None`（等价 `pd.NaT`）。
///
/// 与 `pd.Timestamp(date_str)` 对齐：只取前 10 个字符按 `YYYY-MM-DD` 解析，
/// 因此 `"2026-01-01 09:30:00"` 一类带时刻的串也能得到同一天数。
fn parse_date_days(date: &str) -> Option<i64> {
    let head: String = date.chars().take(10).collect();
    let parsed = chrono::NaiveDate::parse_from_str(&head, "%Y-%m-%d").ok()?;
    Some(i64::from(parsed.num_days_from_ce()))
}

// ── impl 方法（S-051 ~ S-056）──

impl SwingKind {
    /// S-051 返回真源使用的字符串字面量（"peak" / "trough" / "current"）。
    pub fn as_str(self) -> &'static str {
        match self {
            SwingKind::Peak => "peak",
            SwingKind::Trough => "trough",
            SwingKind::Current => "current",
        }
    }
}

impl WaveBar {
    /// S-052 构造一根 K 线。
    pub fn new(high: f64, low: f64, close: f64, datetime: impl Into<String>) -> Self {
        Self {
            high,
            low,
            close,
            datetime: datetime.into(),
        }
    }
}

impl SwingPoint {
    /// S-053 构造摆动点，并解析日期（非法日期 → `date_days = None`）。
    pub fn new(index: usize, kind: SwingKind, price: f64, date: impl Into<String>) -> Self {
        let date = date.into();
        let date_days = parse_date_days(&date);
        Self {
            index,
            kind,
            price,
            date,
            date_days,
        }
    }

    /// S-054 对齐 `SwingPoint.to_dict()` 的 4 字段（键名 "index"/"type"/"price"/"date"）。
    pub fn to_dict(&self) -> Value {
        json!({
            "index": self.index,
            "type": self.kind.as_str(),
            "price": self.price,
            "date": self.date,
        })
    }
}

impl CurrentWave {
    /// S-055 极值点不足 3 个时的默认结果（对齐 `_identify_current_wave`）。
    pub fn unknown() -> Self {
        Self {
            wave: "unknown".to_string(),
            trend: "bullish".to_string(),
            desc: "数据不足，无法判断走势结构".to_string(),
            confidence: 0.3,
            rule_check: String::new(),
        }
    }
}

impl Default for FibCoefficients {
    /// S-056 默认系数 0.618 / 0.382 / 0.5（`FIB_TARGET_COEFFICIENTS` 的局部副本）。
    fn default() -> Self {
        Self {
            wave_5_target: FIB_WAVE_5_TARGET,
            wave_4_retrace: FIB_WAVE_4_RETRACE,
            wave_b_retrace: FIB_WAVE_B_RETRACE,
        }
    }
}

// ── A01 ZigZag（S-024 ~ S-029）──

/// S-024 构造一个 ZigZag 摆动点（日期取自 `bars[idx].datetime`）。
pub fn make_zigzag_point(bars: &[WaveBar], idx: usize, kind: SwingKind, price: f64) -> SwingPoint {
    SwingPoint::new(idx, kind, price, bars[idx].datetime.clone())
}

/// S-025 初始阶段：寻找第一个超过阈值的波动方向，返回 `(mode, 极值索引)`。
///
/// 真源 `:101-102` 对 `lows[0]==0` / `highs[0]==0` 有显式除零保护（结果取 0）。
pub fn zigzag_bootstrap_step(
    bars: &[WaveBar],
    swings: &mut Vec<SwingPoint>,
    i: usize,
    threshold: f64,
) -> (Option<SwingKind>, usize) {
    let h_diff = if bars[0].low != 0.0 {
        (bars[i].high - bars[0].low) / bars[0].low
    } else {
        0.0
    };
    let l_diff = if bars[0].high != 0.0 {
        (bars[0].high - bars[i].low) / bars[0].high
    } else {
        0.0
    };
    if h_diff >= threshold {
        // 首段起点（索引 0 极值）先入库，否则首段波浪整体缺失。
        swings.push(make_zigzag_point(bars, 0, SwingKind::Trough, bars[0].low));
        return (Some(SwingKind::Peak), i);
    }
    if l_diff >= threshold {
        swings.push(make_zigzag_point(bars, 0, SwingKind::Peak, bars[0].high));
        return (Some(SwingKind::Trough), i);
    }
    (None, 0)
}

/// S-026 延续阶段：更新极值或确认转折并追加摆动点，返回 `(mode, 极值索引)`。
///
/// 真源 `:128-130` / `:142` 无除零保护；Rust `f64` 除以 0.0 得 `inf`，
/// 与 numpy `float64` 的 IEEE-754 行为一致，故此处不做额外保护。
pub fn zigzag_extend_step(
    bars: &[WaveBar],
    swings: &mut Vec<SwingPoint>,
    i: usize,
    mode: SwingKind,
    last_extreme_idx: usize,
    threshold: f64,
) -> (SwingKind, usize) {
    if mode == SwingKind::Peak {
        if bars[i].high > bars[last_extreme_idx].high {
            return (SwingKind::Peak, i);
        }
        let drop = (bars[last_extreme_idx].high - bars[i].low) / bars[last_extreme_idx].high;
        if drop >= threshold {
            swings.push(make_zigzag_point(
                bars,
                last_extreme_idx,
                SwingKind::Peak,
                bars[last_extreme_idx].high,
            ));
            return (SwingKind::Trough, i);
        }
        (SwingKind::Peak, last_extreme_idx)
    } else {
        if bars[i].low < bars[last_extreme_idx].low {
            return (SwingKind::Trough, i);
        }
        let rise = (bars[i].high - bars[last_extreme_idx].low) / bars[last_extreme_idx].low;
        if rise >= threshold {
            swings.push(make_zigzag_point(
                bars,
                last_extreme_idx,
                SwingKind::Trough,
                bars[last_extreme_idx].low,
            ));
            return (SwingKind::Peak, i);
        }
        (SwingKind::Trough, last_extreme_idx)
    }
}

/// S-027 把最后一个尚未入库的极值点补入摆动序列。
pub fn zigzag_append_final(
    bars: &[WaveBar],
    swings: &mut Vec<SwingPoint>,
    mode: Option<SwingKind>,
    last_extreme_idx: usize,
) {
    match mode {
        Some(SwingKind::Peak) => swings.push(make_zigzag_point(
            bars,
            last_extreme_idx,
            SwingKind::Peak,
            bars[last_extreme_idx].high,
        )),
        Some(SwingKind::Trough) => swings.push(make_zigzag_point(
            bars,
            last_extreme_idx,
            SwingKind::Trough,
            bars[last_extreme_idx].low,
        )),
        _ => {}
    }
}

/// S-028 始终把最后一根 K 线作为 current 点；末根已是极值时不重复追加。
pub fn zigzag_append_current(bars: &[WaveBar], swings: &mut Vec<SwingPoint>) {
    if bars.is_empty() {
        return;
    }
    if let Some(last) = swings.last() {
        if last.index != bars.len() - 1 {
            let idx = bars.len() - 1;
            swings.push(make_zigzag_point(
                bars,
                idx,
                SwingKind::Current,
                bars[idx].close,
            ));
        }
    }
}

/// S-029 利用 ZigZag 算法检测 K 线的高低摆动点；空 / `len<5` → `[]`。
pub fn detect_zigzag(bars: &[WaveBar], threshold: f64) -> Vec<SwingPoint> {
    if bars.is_empty() || bars.len() < 5 {
        return Vec::new();
    }

    let mut swings: Vec<SwingPoint> = Vec::new();
    let mut mode: Option<SwingKind> = None;
    let mut last_extreme_idx = 0usize;

    for i in 1..bars.len() {
        if let Some(current_mode) = mode {
            let (next_mode, next_idx) = zigzag_extend_step(
                bars,
                &mut swings,
                i,
                current_mode,
                last_extreme_idx,
                threshold,
            );
            mode = Some(next_mode);
            last_extreme_idx = next_idx;
        } else {
            let (next_mode, next_idx) = zigzag_bootstrap_step(bars, &mut swings, i, threshold);
            mode = next_mode;
            last_extreme_idx = next_idx;
        }
    }

    zigzag_append_final(bars, &mut swings, mode, last_extreme_idx);
    zigzag_append_current(bars, &mut swings);
    swings
}

// ── A04 全局趋势（S-030）──

/// S-030 综合高低点变化判断是否处于全局下跌趋势：
/// `recent_high < prev_high*0.92` **或** `recent_low < prev_low` 任一成立即为 true。
pub fn assess_global_downtrend(extremes: &[SwingPoint]) -> bool {
    let all_peaks: Vec<&SwingPoint> = extremes
        .iter()
        .filter(|s| s.kind == SwingKind::Peak)
        .collect();
    let all_troughs: Vec<&SwingPoint> = extremes
        .iter()
        .filter(|s| s.kind == SwingKind::Trough)
        .collect();

    let mut is_global_downtrend = false;
    if all_peaks.len() >= 2 {
        let recent_high = all_peaks[all_peaks.len() - 1].price;
        let prev_high = all_peaks[all_peaks.len() - 2].price;
        if recent_high < prev_high * GLOBAL_TREND_THRESHOLD {
            is_global_downtrend = true;
        }
    }
    if all_troughs.len() >= 2 {
        let recent_low = all_troughs[all_troughs.len() - 1].price;
        let prev_low = all_troughs[all_troughs.len() - 2].price;
        if recent_low < prev_low {
            is_global_downtrend = true;
        }
    }
    is_global_downtrend
}

// ── A02 四点结构（S-031 ~ S-033）──

/// S-031 低→高→低→高（上升结构）的四点浪型判定，非该结构返回 `None`。
pub fn four_point_up(
    p3: &SwingPoint,
    p2: &SwingPoint,
    p1: &SwingPoint,
    p0: &SwingPoint,
    current_price: f64,
) -> Option<CurrentWave> {
    let w1 = p2.price - p3.price;
    if w1 <= 0.0 {
        return None;
    }

    let mut rules_ok = true;
    let mut rule_notes: Vec<&str> = Vec::new();
    if p1.price < p3.price {
        rules_ok = false;
        rule_notes.push("浪2跌破浪1起点");
    }
    if current_price < p2.price && current_price < p0.price {
        rules_ok = false;
        rule_notes.push("浪4与浪1有重叠");
    }

    if p0.price <= p2.price {
        return None;
    }

    let rule_check = if rule_notes.is_empty() {
        "符合Elliott规则".to_string()
    } else {
        rule_notes.join("；")
    };
    if current_price < p0.price {
        Some(CurrentWave {
            wave: "4".to_string(),
            trend: "bullish".to_string(),
            desc: "上涨趋势中的回调阶段".to_string(),
            confidence: if rules_ok { 0.85 } else { 0.55 },
            rule_check,
        })
    } else {
        Some(CurrentWave {
            wave: "5".to_string(),
            trend: "bullish".to_string(),
            desc: "上涨趋势的最后拉升阶段".to_string(),
            confidence: if rules_ok { 0.8 } else { 0.5 },
            rule_check,
        })
    }
}

/// S-032 高→低→高→低（下跌结构）的四点浪型判定，非该结构返回 `None`。
pub fn four_point_down(
    p3: &SwingPoint,
    p2: &SwingPoint,
    p1: &SwingPoint,
    p0: &SwingPoint,
    current_price: f64,
) -> Option<CurrentWave> {
    if !(p1.price < p3.price && p0.price < p2.price) {
        return None;
    }
    let rule_check = "高点降低，低点降低，下跌趋势确认".to_string();
    if current_price > p0.price {
        Some(CurrentWave {
            wave: "B".to_string(),
            trend: "bearish".to_string(),
            desc: "下跌趋势中的反弹阶段".to_string(),
            confidence: 0.7,
            rule_check,
        })
    } else {
        Some(CurrentWave {
            wave: "C".to_string(),
            trend: "bearish".to_string(),
            desc: "下跌趋势的加速杀跌阶段".to_string(),
            confidence: 0.8,
            rule_check,
        })
    }
}

/// S-033 基于最近 4 个极值点识别浪型，无匹配结构返回 `None`。
pub fn identify_from_four_points(quad: &[SwingPoint], current_price: f64) -> Option<CurrentWave> {
    if quad.len() < 4 {
        return None;
    }
    let n = quad.len();
    let p3 = &quad[n - 4];
    let p2 = &quad[n - 3];
    let p1 = &quad[n - 2];
    let p0 = &quad[n - 1];
    let is_up = p3.kind == SwingKind::Trough
        && p2.kind == SwingKind::Peak
        && p1.kind == SwingKind::Trough
        && p0.kind == SwingKind::Peak;
    if is_up {
        return four_point_up(p3, p2, p1, p0, current_price);
    }
    let is_down = p3.kind == SwingKind::Peak
        && p2.kind == SwingKind::Trough
        && p1.kind == SwingKind::Peak
        && p0.kind == SwingKind::Trough;
    if is_down {
        return four_point_down(p3, p2, p1, p0, current_price);
    }
    None
}

// ── A03 三点结构（S-034 ~ S-036）──

/// S-034 低→高→低（3 点）结构判定，非该结构返回 `None`。
pub fn three_point_low_high_low(
    tri: &[SwingPoint],
    current_price: f64,
    is_global_downtrend: bool,
) -> Option<CurrentWave> {
    if tri.len() < 3 {
        return None;
    }
    let n = tri.len();
    let p2 = &tri[n - 3];
    let p0 = &tri[n - 1];
    if p0.price <= p2.price {
        return None;
    }
    if is_global_downtrend {
        if current_price > p0.price {
            return Some(CurrentWave {
                wave: "B".to_string(),
                trend: "bearish".to_string(),
                desc: "下跌趋势中的反弹，高度有限".to_string(),
                confidence: 0.65,
                rule_check: "全局高点降低，局部反弹非新升浪".to_string(),
            });
        }
        return Some(CurrentWave {
            wave: "A".to_string(),
            trend: "bearish".to_string(),
            desc: "反弹结束，继续调整".to_string(),
            confidence: 0.6,
            rule_check: "全局下跌趋势，反弹后回落".to_string(),
        });
    }
    if current_price > p0.price {
        Some(CurrentWave {
            wave: "3".to_string(),
            trend: "bullish".to_string(),
            desc: "底部抬高，可能进入上涨阶段".to_string(),
            confidence: 0.7,
            rule_check: "底比底高，趋势转多".to_string(),
        })
    } else {
        Some(CurrentWave {
            wave: "2".to_string(),
            trend: "bullish".to_string(),
            desc: "上涨后的回踩确认阶段".to_string(),
            confidence: 0.55,
            rule_check: "底比底高但价格仍弱".to_string(),
        })
    }
}

/// S-035 高→低→高（3 点）结构判定，非该结构返回 `None`。
pub fn three_point_high_low_high(
    tri: &[SwingPoint],
    current_price: f64,
    is_global_downtrend: bool,
) -> Option<CurrentWave> {
    if tri.len() < 3 {
        return None;
    }
    let n = tri.len();
    let p2 = &tri[n - 3];
    let p0 = &tri[n - 1];
    if p0.price >= p2.price {
        return None;
    }
    if is_global_downtrend || p0.price < p2.price * 0.92 {
        if current_price < p0.price {
            return Some(CurrentWave {
                wave: "C".to_string(),
                trend: "bearish".to_string(),
                desc: "下跌趋势的加速杀跌阶段".to_string(),
                confidence: 0.75,
                rule_check: "高点降低，下跌趋势确认".to_string(),
            });
        }
        return Some(CurrentWave {
            wave: "B".to_string(),
            trend: "bearish".to_string(),
            desc: "下跌趋势中的反弹阶段".to_string(),
            confidence: 0.65,
            rule_check: "高点降低，下跌趋势中的反弹".to_string(),
        });
    }
    if current_price < p0.price {
        return Some(CurrentWave {
            wave: "4".to_string(),
            trend: "bullish".to_string(),
            desc: "上涨趋势中的回调阶段".to_string(),
            confidence: 0.6,
            rule_check: "高点略降，正常回调".to_string(),
        });
    }
    None
}

/// S-036 基于最近 3 个极值点识别浪型，无匹配结构返回 `None`。
pub fn identify_from_three_points(
    tri: &[SwingPoint],
    current_price: f64,
    is_global_downtrend: bool,
) -> Option<CurrentWave> {
    if tri.len() < 3 {
        return None;
    }
    let n = tri.len();
    let p2 = &tri[n - 3];
    let p1 = &tri[n - 2];
    let p0 = &tri[n - 1];
    if p2.kind == SwingKind::Trough && p1.kind == SwingKind::Peak && p0.kind == SwingKind::Trough {
        return three_point_low_high_low(tri, current_price, is_global_downtrend);
    }
    if p2.kind == SwingKind::Peak && p1.kind == SwingKind::Trough && p0.kind == SwingKind::Peak {
        return three_point_high_low_high(tri, current_price, is_global_downtrend);
    }
    None
}

/// S-037 兜底：用全局趋势对无法匹配结构的行情做最终判断。
pub fn fallback_wave(
    extremes: &[SwingPoint],
    current_price: f64,
    is_global_downtrend: bool,
) -> CurrentWave {
    let all_troughs: Vec<&SwingPoint> = extremes
        .iter()
        .filter(|s| s.kind == SwingKind::Trough)
        .collect();
    if is_global_downtrend {
        if !all_troughs.is_empty()
            && current_price <= all_troughs[all_troughs.len() - 1].price * 1.02
        {
            return CurrentWave {
                wave: "C".to_string(),
                trend: "bearish".to_string(),
                desc: "下跌趋势中，持续探底".to_string(),
                confidence: 0.55,
                rule_check: "全局下跌趋势".to_string(),
            };
        }
        return CurrentWave {
            wave: "B".to_string(),
            trend: "bearish".to_string(),
            desc: "下跌趋势中的反弹阶段".to_string(),
            confidence: 0.5,
            rule_check: "全局下跌趋势，当前为反弹".to_string(),
        };
    }
    CurrentWave {
        wave: "1".to_string(),
        trend: "bullish".to_string(),
        desc: "震荡筑底阶段，方向待确认".to_string(),
        confidence: 0.45,
        rule_check: "结构不明确".to_string(),
    }
}

/// S-038 根据摆动点序列识别当前浪型：4 点优先 → 3 点次选 → 兜底。
pub fn identify_current_wave(swings: &[SwingPoint], current_price: f64) -> CurrentWave {
    let extremes: Vec<SwingPoint> = swings
        .iter()
        .filter(|s| s.kind == SwingKind::Peak || s.kind == SwingKind::Trough)
        .cloned()
        .collect();
    if extremes.len() < 3 {
        return CurrentWave::unknown();
    }

    let is_global_downtrend = assess_global_downtrend(&extremes);
    let e_last: &[SwingPoint] = if extremes.len() >= 5 {
        &extremes[extremes.len() - 5..]
    } else {
        &extremes[..]
    };

    if e_last.len() >= 4 {
        if let Some(result) = identify_from_four_points(&e_last[e_last.len() - 4..], current_price)
        {
            return result;
        }
    }
    if e_last.len() >= 3 {
        if let Some(result) = identify_from_three_points(
            &e_last[e_last.len() - 3..],
            current_price,
            is_global_downtrend,
        ) {
            return result;
        }
    }
    fallback_wave(&extremes, current_price, is_global_downtrend)
}

// ── A05 / A06（S-039 ~ S-040）──

/// S-039 利用最近的一个显著波段计算斐波那契回撤与延伸位。
///
/// **逐字复刻真源**：`"1.618"` 先由 ratios 循环写入，再被 `:610-612` 延伸位覆写；
/// `"1.272"` 为 `:607-609` 新增键。`BTreeMap::insert` 天然实现覆写。
pub fn calculate_fibonacci(swings: &[SwingPoint]) -> FibLevels {
    let extremes: Vec<&SwingPoint> = swings
        .iter()
        .filter(|s| s.kind == SwingKind::Peak || s.kind == SwingKind::Trough)
        .collect();
    if extremes.len() < 2 {
        return FibLevels::new();
    }

    let p1 = extremes[extremes.len() - 2];
    let p0 = extremes[extremes.len() - 1];
    let high_val = p1.price.max(p0.price);
    let low_val = p1.price.min(p0.price);
    let diff = high_val - low_val;

    let mut levels = FibLevels::new();
    levels.insert("start".to_string(), p1.price);
    levels.insert("end".to_string(), p0.price);

    if p1.price > p0.price {
        // 最近是下跌段 (Peak -> Trough)：从底部反弹的阻力位。
        for &(name, r) in FIBONACCI_RATIOS {
            levels.insert(name.to_string(), low_val + diff * r);
        }
    } else {
        // 最近是上涨段 (Trough -> Peak)：从顶部回调的支撑位。
        for &(name, r) in FIBONACCI_RATIOS {
            levels.insert(name.to_string(), high_val - diff * r);
        }
    }

    levels.insert(
        "1.272".to_string(),
        if p1.price < p0.price {
            high_val + diff * 0.272
        } else {
            low_val - diff * 0.272
        },
    );
    // 覆写 ratios 循环写入的 "1.618"（真源 :610-612），不得「修正」。
    levels.insert(
        "1.618".to_string(),
        if p1.price < p0.price {
            high_val + diff * 0.618
        } else {
            low_val - diff * 0.618
        },
    );
    levels
}

/// S-040 计算最近几段浪的时间和空间信息（最多 6 段）。
pub fn calculate_wave_details(swings: &[SwingPoint]) -> Vec<WaveDetail> {
    let extremes: Vec<&SwingPoint> = swings
        .iter()
        .filter(|s| s.kind == SwingKind::Peak || s.kind == SwingKind::Trough)
        .collect();
    if extremes.len() < 2 {
        return Vec::new();
    }

    let recent: &[&SwingPoint] = if extremes.len() > MAX_WAVE_SEGMENTS + 1 {
        &extremes[extremes.len() - (MAX_WAVE_SEGMENTS + 1)..]
    } else {
        &extremes[..]
    };

    let mut details: Vec<WaveDetail> = Vec::new();
    let mut up_count = 0i64;
    let mut down_count = 0i64;

    for i in 0..recent.len() - 1 {
        let p_from = recent[i];
        let p_to = recent[i + 1];

        let duration_days = match (p_from.date_days, p_to.date_days) {
            (Some(from), Some(to)) => (to - from).max(1),
            _ => 0,
        };
        let price_change = p_to.price - p_from.price;
        let pct_change = if p_from.price != 0.0 {
            price_change / p_from.price * 100.0
        } else {
            0.0
        };
        let direction = if price_change >= 0.0 { "up" } else { "down" };
        let label = if direction == "up" {
            up_count += 1;
            format!("升{up_count}")
        } else {
            down_count += 1;
            format!("降{down_count}")
        };

        details.push(WaveDetail {
            label,
            from_date: p_from.date.chars().take(10).collect(),
            to_date: p_to.date.chars().take(10).collect(),
            duration_days,
            from_price: p_from.price,
            to_price: p_to.price,
            price_change,
            pct_change,
            direction: direction.to_string(),
            is_current: false,
        });
    }

    if let Some(last) = details.last_mut() {
        last.is_current = true;
    }
    details
}

// ── A07 剩余空间 + 8 helper（S-041 ~ S-049）──

/// S-041 收集所有 trough→peak 上升段的幅度列表。
pub fn collect_up_segments(extremes: &[SwingPoint]) -> Vec<f64> {
    let mut up_segments = Vec::new();
    if extremes.len() < 2 {
        return up_segments;
    }
    for i in 0..extremes.len() - 1 {
        if extremes[i].kind == SwingKind::Trough && extremes[i + 1].kind == SwingKind::Peak {
            up_segments.push(extremes[i + 1].price - extremes[i].price);
        }
    }
    up_segments
}

/// S-042 收集所有 peak→trough 下跌段的幅度列表。
pub fn collect_down_segments(extremes: &[SwingPoint]) -> Vec<f64> {
    let mut down_segments = Vec::new();
    if extremes.len() < 2 {
        return down_segments;
    }
    for i in 0..extremes.len() - 1 {
        if extremes[i].kind == SwingKind::Peak && extremes[i + 1].kind == SwingKind::Trough {
            down_segments.push(extremes[i].price - extremes[i + 1].price);
        }
    }
    down_segments
}

/// S-043 返回指定类型（peak/trough）最近一个极值的价格，无则 `None`。
pub fn last_price_of(extremes: &[SwingPoint], kind: SwingKind) -> Option<f64> {
    extremes
        .iter()
        .rev()
        .find(|s| s.kind == kind)
        .map(|s| s.price)
}

/// S-044 解析用于估算的当前价：优先显式传入，其次取最后一个摆动点价格。
pub fn resolve_current_price(swings: &[SwingPoint], actual: Option<f64>) -> f64 {
    match actual {
        Some(price) => price,
        None => swings.last().map(|s| s.price).unwrap_or(0.0),
    }
}

/// S-045 校验并解析估算所需输入，非法（数据不足 / 无价格）时返回 `None`。
pub fn resolve_estimate_inputs(
    swings: &[SwingPoint],
    cw: &CurrentWave,
    actual: Option<f64>,
) -> Option<(String, String, Vec<SwingPoint>, f64)> {
    let wave = cw.wave.clone();
    let trend = cw.trend.clone();
    if wave.is_empty() || wave == "unknown" || wave == "1" {
        return None;
    }
    let extremes: Vec<SwingPoint> = swings
        .iter()
        .filter(|s| s.kind == SwingKind::Peak || s.kind == SwingKind::Trough)
        .cloned()
        .collect();
    if extremes.len() < 2 {
        return None;
    }
    let curr_price = resolve_current_price(swings, actual);
    if curr_price <= 0.0 {
        return None;
    }
    Some((wave, trend, extremes, curr_price))
}

/// S-046 估计上涨趋势（浪 3/4/5）的目标价与计算依据。
pub fn estimate_bullish_target(
    extremes: &[SwingPoint],
    wave: &str,
    curr_price: f64,
    coeffs: FibCoefficients,
) -> (Option<f64>, String) {
    let tail_start = if extremes.len() >= 5 {
        extremes.len() - 5
    } else {
        0
    };
    let recent_up = collect_up_segments(&extremes[tail_start..]);

    if wave == "3" && !recent_up.is_empty() {
        if let Some(w3_start) = last_price_of(extremes, SwingKind::Trough) {
            return (
                Some(w3_start + recent_up[0] * 1.618),
                "浪1幅度×1.618".to_string(),
            );
        }
    } else if wave == "5" && recent_up.len() >= 2 {
        if let Some(w5_start) = last_price_of(extremes, SwingKind::Trough) {
            let coeff = coeffs.wave_5_target;
            return (
                Some(w5_start + recent_up[0] * coeff),
                format!("浪1幅度×{coeff}（衰减）"),
            );
        }
    } else if wave == "4" && !recent_up.is_empty() {
        let coeff = coeffs.wave_4_retrace;
        return (
            Some(curr_price - recent_up[recent_up.len() - 1] * coeff),
            format!("浪3幅度×{coeff}回调"),
        );
    }
    (None, String::new())
}

/// S-047 估计下跌趋势（浪 A/B/C）的目标价与计算依据。
pub fn estimate_bearish_target(
    extremes: &[SwingPoint],
    wave: &str,
    coeffs: FibCoefficients,
) -> (Option<f64>, String) {
    let tail_start = if extremes.len() >= 5 {
        extremes.len() - 5
    } else {
        0
    };
    let recent_down = collect_down_segments(&extremes[tail_start..]);

    if wave == "C" && !recent_down.is_empty() {
        if let Some(w_b_end) = last_price_of(extremes, SwingKind::Peak) {
            return (Some(w_b_end - recent_down[0]), "浪A幅度等长".to_string());
        }
    } else if wave == "B" && !recent_down.is_empty() {
        if let Some(w_b_start) = last_price_of(extremes, SwingKind::Peak) {
            let coeff = coeffs.wave_b_retrace;
            return (
                Some(w_b_start + recent_down[0] * coeff),
                format!("浪A幅度×{coeff}反弹"),
            );
        }
    }
    (None, String::new())
}

/// S-048 基于历史浪平均持续天数估计剩余天数，无数据时返回默认值 20。
pub fn estimate_avg_days(swings: &[SwingPoint]) -> i64 {
    let mut avg_days = DEFAULT_AVG_DAYS;
    let details = calculate_wave_details(swings);
    let durations: Vec<i64> = details
        .iter()
        .map(|d| d.duration_days)
        .filter(|d| *d > 0)
        .collect();
    if !durations.is_empty() {
        avg_days = durations.iter().sum::<i64>() / durations.len() as i64;
    }
    avg_days
}

/// S-049 预估当前浪的剩余空间（基于 Elliott 比例关系与 Fibonacci 延伸位）。
///
/// `fib` 参数对齐真源 `_estimate_remaining_space` 的形参，但真源函数体未使用它，
/// 这里同样保留形参而不参与计算。
pub fn estimate_remaining_space(
    swings: &[SwingPoint],
    cw: &CurrentWave,
    fib: &FibLevels,
    actual: Option<f64>,
    coeffs: FibCoefficients,
) -> Option<RemainingSpace> {
    let _ = fib;
    let (wave, trend, extremes, curr_price) = resolve_estimate_inputs(swings, cw, actual)?;

    let mut target_price: Option<f64> = None;
    let mut basis = String::new();
    if trend == "bullish" && (wave == "3" || wave == "4" || wave == "5") {
        let (target, text) = estimate_bullish_target(&extremes, &wave, curr_price, coeffs);
        target_price = target;
        basis = text;
    } else if trend == "bearish" && (wave == "A" || wave == "B" || wave == "C") {
        let (target, text) = estimate_bearish_target(&extremes, &wave, coeffs);
        target_price = target;
        basis = text;
    }

    let target_price = match target_price {
        Some(target) if target > 0.0 => target,
        _ => return None,
    };
    let remaining_pct = if curr_price != 0.0 {
        (target_price - curr_price) / curr_price * 100.0
    } else {
        0.0
    };

    Some(RemainingSpace {
        target_price,
        remaining_pct,
        remaining_days_est: estimate_avg_days(swings),
        basis,
    })
}

// ── A08 analyze 编排（S-050）──

/// S-050 进行波浪和斐波那契综合分析。
///
/// `len<50` → `None`；`fib_coefficients` 只覆盖已知键且仅本次生效（局部副本，
/// 不改写全局常量）；`swings<3` → `None`。
pub fn analyze(
    bars: &[WaveBar],
    threshold: f64,
    fib_coefficients: Option<&BTreeMap<String, f64>>,
) -> Option<WaveAnalysisResult> {
    if bars.is_empty() || bars.len() < WAVE_MIN_K_COUNT {
        return None;
    }

    let mut coeffs = FibCoefficients::default();
    if let Some(overrides) = fib_coefficients {
        if let Some(value) = overrides.get("wave_5_target") {
            coeffs.wave_5_target = *value;
        }
        if let Some(value) = overrides.get("wave_4_retrace") {
            coeffs.wave_4_retrace = *value;
        }
        if let Some(value) = overrides.get("wave_b_retrace") {
            coeffs.wave_b_retrace = *value;
        }
    }

    let swings = detect_zigzag(bars, threshold);
    if swings.len() < 3 {
        return None;
    }

    let current_price = bars[bars.len() - 1].close;
    let current_wave = identify_current_wave(&swings, current_price);
    let fib_levels = calculate_fibonacci(&swings);
    let all_waves = calculate_wave_details(&swings);
    let remaining_space = estimate_remaining_space(
        &swings,
        &current_wave,
        &fib_levels,
        Some(current_price),
        coeffs,
    );

    Some(WaveAnalysisResult {
        swings,
        current_wave,
        fib_levels,
        all_waves,
        remaining_space,
    })
}
