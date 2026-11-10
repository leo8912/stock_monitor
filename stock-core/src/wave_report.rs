//! 阶段 5 · 波浪文案与图表数据规格（对齐 `wave_report.py` / `wave_chart.py` 的数据层）。
//!
//! 产物为确定性文本 / JSON，**不生成 PNG**：只抽取 `wave_chart.py` 的
//! `min(80, n)` / valid_swings 过滤 / 浪号循环 / fib 颜色表 / info_text 数据规格。
//! 全部为无副作用纯函数，不读时钟、不联网、不落盘。

use std::collections::BTreeMap;

use crate::wave::{
    self, CurrentWave, FibLevels, RemainingSpace, SwingKind, SwingPoint, WaveAnalysisResult,
    WaveBar, WaveDetail,
};

// ── A10 常量（S-057 ~ S-061）──

/// S-057 图表最多绘制的 K 线根数。
pub const MAX_PLOT_LEN: usize = 80;
/// S-058 浪号循环表（10 项）。
pub const WAVE_LABELS: &[&str] = &["1", "2", "3", "4", "5", "A", "B", "C", "D", "E"];
/// S-059 7 项 fib 颜色表（`wave_chart.py:166-174` 逐字）。
pub const FIB_COLORS: &[(&str, &str)] = &[
    ("0.236", "#59a14f"),
    ("0.382", "#edc948"),
    ("0.500", "#b07aa1"),
    ("0.618", "#e15759"),
    ("0.786", "#9c755f"),
    ("1.272", "#76b7b2"),
    ("1.618", "#ff9da7"),
];
/// S-060 上涨颜色。
pub const MARKET_UP_COLOR: &str = "#ff4a4a";
/// S-061 下跌颜色。
pub const MARKET_DOWN_COLOR: &str = "#2ca02c";

/// S-062 图表数据规格产物。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveChartSpec {
    /// 实际绘制的 K 线根数（`min(80, n)`）。
    pub plot_len: usize,
    /// 绘图窗口起点下标（`n - plot_len`）。
    pub start_idx: usize,
    /// 落在绘图窗口内的摆动点及其窗口内下标。
    pub valid_swings: Vec<(usize, SwingPoint)>,
    /// 极值点浪号标注（窗口内下标 + 浪号）。
    pub wave_labels: Vec<(usize, String)>,
    /// fib 位颜色表。
    pub fib_colors: BTreeMap<String, String>,
    /// 左上角信息框文本（4 行）。
    pub info_text: String,
}

// ── A09 九个纯函数（S-063 ~ S-071）──

/// S-063 获取前一浪和预计下一浪；`["1".."5","A","B","C"]` 环形，未知 → `("未知","未知")`。
pub fn get_prev_next_wave(wave: &str) -> (String, String) {
    let progression = ["1", "2", "3", "4", "5", "A", "B", "C"];
    let idx = match progression.iter().position(|w| *w == wave) {
        Some(i) => i,
        None => return ("未知".to_string(), "未知".to_string()),
    };
    let len = progression.len();
    let prev_w = progression[(idx + len - 1) % len];
    let next_w = progression[(idx + 1) % len];
    (prev_w.to_string(), next_w.to_string())
}

/// S-064 先按粗阈值 `[0.08, 0.06, 0.05]` 寻找大浪结构，再以 `0.03` 分析子浪。
pub fn analyze_major_and_sub_waves(
    bars: &[WaveBar],
) -> (Option<WaveAnalysisResult>, Option<WaveAnalysisResult>) {
    let mut major_res = None;
    for t in [0.08, 0.06, 0.05] {
        let candidate = wave::analyze(bars, t, None);
        if candidate.is_some() {
            major_res = candidate;
            break;
        }
    }
    let sub_res = wave::analyze(bars, 0.03, None);
    (major_res, sub_res)
}

/// S-065 从子浪分析结果解析浪型标识与说明，无结果或 unknown 时返回空串。
pub fn resolve_sub_wave(sub_wave: Option<&CurrentWave>) -> (String, String) {
    match sub_wave {
        Some(cw) => {
            if cw.wave.is_empty() || cw.wave == "unknown" {
                (String::new(), String::new())
            } else {
                (cw.wave.clone(), cw.desc.clone())
            }
        }
        None => (String::new(), String::new()),
    }
}

/// S-066 按斐波那契位与当前价拆分支撑位 / 阻力位字符串。
///
/// 排除 `"start"` / `"end"`，按值排序；等于当前价的关键位**计入支撑**；
/// 支撑取 `[-3:]`、阻力取 `[:3]`，空则 `"无"`。
pub fn build_fib_support_resistance(levels: &FibLevels, curr_price: f64) -> (String, String) {
    let mut items: Vec<(&str, f64)> = levels
        .iter()
        .filter(|(k, _)| k.as_str() != "start" && k.as_str() != "end")
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    items.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut supports: Vec<String> = Vec::new();
    let mut resistances: Vec<String> = Vec::new();
    for (_, value) in items {
        let text = format!("{value:.2}");
        if value < curr_price {
            supports.push(text);
        } else if value > curr_price {
            resistances.push(text);
        } else {
            // 恰好等于当前价的关键位同时计入支撑，避免被静默丢弃。
            supports.push(text);
        }
    }

    let support_str = if supports.is_empty() {
        "无".to_string()
    } else {
        supports[supports.len().saturating_sub(3)..].join(" / ")
    };
    let resistance_str = if resistances.is_empty() {
        "无".to_string()
    } else {
        resistances[..resistances.len().min(3)].join(" / ")
    };
    (support_str, resistance_str)
}

/// S-067 格式化历史波段（时间 + 空间）文本行，含当前位置标记。
pub fn format_wave_history_lines(all_waves: &[WaveDetail]) -> Vec<String> {
    let mut lines = vec![String::new(), "近期走势:".to_string()];
    for wd in all_waves {
        let duration = if wd.duration_days > 0 {
            format!("{}天", wd.duration_days)
        } else {
            "?".to_string()
        };
        let sign = if wd.pct_change >= 0.0 { "+" } else { "" };
        let arrow = if wd.direction == "down" { "↓" } else { "↑" };
        let marker = if wd.is_current {
            " ←当前位置"
        } else {
            ""
        };
        let from = wd.from_date.chars().skip(5).collect::<String>();
        let to = wd.to_date.chars().skip(5).collect::<String>();
        let label = wd.label.as_str();
        let pct = wd.pct_change;
        lines.push(format!(
            "  {arrow} {label}: {from}->{to} ({duration}) {sign}{pct:.1}%{marker}"
        ));
    }
    lines
}

/// S-068 格式化剩余空间预估（目标位 / 空间 / 预计天数）文本行；`None` → 空向量。
pub fn format_remaining_space_lines(rs: Option<&RemainingSpace>) -> Vec<String> {
    match rs {
        None => Vec::new(),
        Some(rs) => {
            let sign = if rs.remaining_pct >= 0.0 { "+" } else { "" };
            let target = rs.target_price;
            let basis = rs.basis.as_str();
            let pct = rs.remaining_pct;
            let days = rs.remaining_days_est;
            vec![
                String::new(),
                "剩余空间预估:".to_string(),
                format!("  目标位: {target:.2} ({basis})"),
                format!("  当前->目标: {sign}{pct:.1}%"),
                format!("  预计完成: 约{days}个交易日"),
            ]
        }
    }
}

/// S-069 用通俗语言解释当前浪型含义（8 条文案，逐字对齐 `wave_report.py:100-110`）。
pub fn explain_wave(wave: &str, trend: Option<&str>) -> String {
    let text = match (wave, trend) {
        ("1", Some("bullish")) => "筑底完成，刚刚启动上涨",
        ("2", Some("bullish")) => "上涨后回踩确认，正常调整",
        ("3", Some("bullish")) => "主升浪，涨幅最大、速度最快的阶段",
        ("4", Some("bullish")) => "上涨途中休整，蓄力后有望再冲高",
        ("5", Some("bullish")) => "上涨末期，动能衰减，追高风险大",
        ("A", Some("bearish")) => "上涨结束，开始下跌调整",
        ("B", Some("bearish")) => "下跌途中的反弹，空间有限",
        ("C", Some("bearish")) => "加速下跌阶段，杀伤力最大",
        _ => "",
    };
    text.to_string()
}

/// S-070 给出简洁的操作建议（8 条 + 默认 `"建议: 观望为主，等方向明确"`）。
pub fn wave_action_hint(wave: &str, trend: Option<&str>) -> String {
    let text = match (wave, trend) {
        ("1", Some("bullish")) => "建议: 底部确认后可小仓试探",
        ("2", Some("bullish")) => "建议: 回调企稳是加仓机会",
        ("3", Some("bullish")) => "建议: 持股待涨，不轻易下车",
        ("4", Some("bullish")) => "建议: 耐心持有，等调整结束再加仓",
        ("5", Some("bullish")) => "建议: 逢高减仓，锁定利润",
        ("A", Some("bearish")) => "建议: 止损离场，不要死扛",
        ("B", Some("bearish")) => "建议: 反弹是逃命机会，别追",
        ("C", Some("bearish")) => "建议: 等企稳再考虑入场",
        _ => "建议: 观望为主，等方向明确",
    };
    text.to_string()
}

/// S-071 将波浪分析结果格式化为简洁易懂的文本卡片。
///
/// `len<30` → `""`；`major_res` 为 None / `wave=="unknown"` → `""`；
/// `trend` 缺失 → `"未知"`；`conf*100` 用 `{:.0}`。
pub fn format_wave_text_analysis(
    symbol: &str,
    name: &str,
    timeframe_name: &str,
    bars: &[WaveBar],
) -> String {
    if bars.is_empty() || bars.len() < 30 {
        return String::new();
    }

    let (major_res, sub_res) = analyze_major_and_sub_waves(bars);
    let major_res = match major_res {
        Some(result) => result,
        None => return String::new(),
    };

    let mw = &major_res.current_wave;
    let wave = mw.wave.as_str();
    if wave == "unknown" {
        return String::new();
    }
    let trend_opt: Option<&str> = if mw.trend.is_empty() {
        None
    } else {
        Some(mw.trend.as_str())
    };
    let conf_pct = mw.confidence * 100.0;
    let rule_check = mw.rule_check.as_str();

    let (sub_wave, sub_desc) = resolve_sub_wave(sub_res.as_ref().map(|r| &r.current_wave));
    let curr_price = bars.last().map(|b| b.close).unwrap_or(0.0);
    let (support_str, resistance_str) =
        build_fib_support_resistance(&major_res.fib_levels, curr_price);

    let trend_tag = match trend_opt {
        Some("bullish") => "看涨",
        Some("bearish") => "看跌",
        _ => "未知",
    };

    let mut lines: Vec<String> = vec![
        format!("[波浪分析] {name} ({symbol})  {timeframe_name}"),
        format!("趋势: {trend_tag} | 当前: 第{wave}浪 | 置信度: {conf_pct:.0}%"),
    ];

    let wave_explain = explain_wave(wave, trend_opt);
    if !wave_explain.is_empty() {
        lines.push(format!("状态: {wave_explain}"));
    }
    if !sub_wave.is_empty() {
        lines.push(format!("细分: 第{sub_wave}浪 ({sub_desc})"));
    }
    if !rule_check.is_empty() {
        lines.push(format!("规则: {rule_check}"));
    }
    if !major_res.all_waves.is_empty() {
        lines.extend(format_wave_history_lines(&major_res.all_waves));
    }

    lines.extend([
        String::new(),
        format!("价格: {curr_price:.2}"),
        format!("支撑: {support_str}"),
        format!("阻力: {resistance_str}"),
    ]);

    if major_res.remaining_space.is_some() {
        lines.extend(format_remaining_space_lines(
            major_res.remaining_space.as_ref(),
        ));
    }

    lines.push(String::new());
    lines.push(wave_action_hint(wave, trend_opt));
    lines.join("\n")
}

// ── A10 数据规格纯逻辑（S-072 ~ S-077）──

/// S-072 `min(80, n)`。
pub fn plot_len(n: usize) -> usize {
    n.min(MAX_PLOT_LEN)
}

/// S-073 `sub_idx = s.index - start_idx`，保留 `0 <= sub_idx < plot_len` 的点。
pub fn filter_valid_swings(swings: &[SwingPoint], n: usize) -> Vec<(usize, SwingPoint)> {
    let pl = plot_len(n);
    let start_idx = n - pl;
    let mut valid = Vec::new();
    for s in swings {
        let sub_idx = s.index as i64 - start_idx as i64;
        if sub_idx >= 0 && (sub_idx as usize) < pl {
            valid.push((sub_idx as usize, s.clone()));
        }
    }
    valid
}

/// S-074 仅 peak/trough 标注，`label = WAVE_LABELS[idx % 10]`。
pub fn build_wave_labels(extreme_swings: &[(usize, SwingPoint)]) -> Vec<(usize, String)> {
    let mut labels = Vec::new();
    let mut idx = 0usize;
    for (sub_idx, swing) in extreme_swings {
        if swing.kind == SwingKind::Peak || swing.kind == SwingKind::Trough {
            labels.push((*sub_idx, WAVE_LABELS[idx % WAVE_LABELS.len()].to_string()));
            idx += 1;
        }
    }
    labels
}

/// S-075 返回 7 项 fib 颜色表（确定性 BTreeMap）。
pub fn fib_color_table() -> BTreeMap<String, String> {
    let mut table = BTreeMap::new();
    for &(key, color) in FIB_COLORS {
        table.insert(key.to_string(), color.to_string());
    }
    table
}

/// S-076 4 行 info_text（desc 默认 "判断中" / wave 默认 "未知" /
/// 多头·上升 vs 空头·调整 / `{conf*100:.0f}%`）。
pub fn build_info_text(cw: Option<&CurrentWave>) -> String {
    let desc = cw.map(|c| c.desc.as_str()).unwrap_or("判断中");
    let wave = cw.map(|c| c.wave.as_str()).unwrap_or("未知");
    let trend = cw.map(|c| c.trend.as_str()).unwrap_or("");
    let conf_pct = cw.map(|c| c.confidence * 100.0).unwrap_or(0.0);
    let trend_text = if trend == "bullish" {
        "多头/上升"
    } else {
        "空头/调整"
    };
    format!("当前位置: {desc}\n当前浪号: {wave}\n趋势类型: {trend_text}\n置信水平: {conf_pct:.0}%")
}

/// S-077 编排图表数据规格，产物确定性（可序列化为 JSON），**不是 PNG**。
pub fn build_chart_spec(
    bars: &[WaveBar],
    swings: &[SwingPoint],
    cw: Option<&CurrentWave>,
) -> WaveChartSpec {
    let pl = plot_len(bars.len());
    let start_idx = bars.len() - pl;
    let valid_swings = filter_valid_swings(swings, bars.len());
    let wave_labels = build_wave_labels(&valid_swings);
    WaveChartSpec {
        plot_len: pl,
        start_idx,
        valid_swings,
        wave_labels,
        fib_colors: fib_color_table(),
        info_text: build_info_text(cw),
    }
}
