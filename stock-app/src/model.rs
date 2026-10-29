//! 行模型与取数（复刻 stock_monitor 主窗口的 4/5 列布局）。
//!
//! 显示规则逐条对齐 `stock_monitor/ui/models/stock_model.py`：
//! - 名称：左对齐，前面带一个空格；港股名含 `:` 取冒号后、含 `-` 取横线前
//! - 价格：右对齐，两位小数
//! - 涨跌幅：右对齐，`+6.35%` 后补一个空格
//! - 封单：仅当任意一行为封板状态时才出现该列；文本 `封单量 + 空格`
//! - 暗盘流：`+2.0亿` / `-6014万` / `--`，按连续流入/流出天数换色

use std::collections::HashMap;
use std::time::Instant;

use easyquotation::{HkStockClient, Tencent};
use stock_core::{calc, seal_info, SealInputs, SealKind};

// ── 与 Python 版一致的 UI 常量 ──────────────────────────────
pub const ROW_HEIGHT: f32 = 30.0;
pub const STATUS_BAR_HEIGHT: f32 = 3.0;
pub const COL_NAME: f32 = 90.0;
pub const COL_PRICE: f32 = 66.0;
pub const COL_CHANGE: f32 = 70.0;
pub const COL_SEAL: f32 = 70.0;
pub const COL_DARK: f32 = 78.0;
/// 表格宽度外预留（对应 Python 的 `table_width + 5`）
pub const WIDTH_PADDING: f32 = 5.0;
/// 高度外预留（对应 Python 的 `new_height + 5`）
pub const HEIGHT_PADDING: f32 = 5.0;
pub const FONT_SIZE: f32 = 13.0;

/// 暗盘列颜色（对应 stock_model.py）
pub const DARK_UP_STRONG: &str = "#CC0000";
pub const DARK_UP: &str = "#e74c3f";
pub const DARK_DOWN_STRONG: &str = "#145a32";
pub const DARK_DOWN: &str = "#27ae60";
pub const DARK_GRAY: &str = "#888888";
/// 封板行背景
pub const BG_SEAL_UP: &str = "#ffecec";
pub const BG_SEAL_DOWN: &str = "#e8f5e9";

#[derive(Debug, Clone)]
pub struct Row {
    /// 已按港股规则裁剪、并带前导空格的显示名
    pub name_text: String,
    pub price_text: String,
    pub change_text: String,
    pub color_hex: &'static str,

    /// 封单显示（`"2k "`），无封板为空串
    pub seal_text: String,
    pub seal_kind: Option<SealKind>,

    /// 暗盘显示（已含首尾空格），无数据为 `" -- "`
    pub dark_text: String,
    pub dark_color: &'static str,
}

impl Row {
    /// 整行背景（封板高亮）
    pub fn bg_hex(&self) -> Option<&'static str> {
        match self.seal_kind {
            Some(SealKind::Up) => Some(BG_SEAL_UP),
            Some(SealKind::Down) => Some(BG_SEAL_DOWN),
            None => None,
        }
    }
}

/// 全市场涨跌家数（顶部 3px 状态条）
#[derive(Debug, Clone, Copy, Default)]
pub struct Breadth {
    pub up: usize,
    pub down: usize,
    pub flat: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    /// 是否存在封板行（决定是否显示封单列）
    pub has_seal: bool,
    pub breadth: Breadth,
    pub elapsed_ms: u64,
    pub errors: Vec<String>,
}

/// 规范化用户输入（`600519` / `sz000559` / `hk00700`）
pub fn normalize_code(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("hk") {
        let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 5 {
            return None;
        }
        return Some(format!("hk{:0>5}", digits));
    }
    let digits: String = s
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.len() != 6 {
        return None;
    }
    Some(easyquotation::helpers::with_market_prefix(&digits))
}

/// 暗盘索引：`{纯代码: (净流入万元, 连续天数)}`
pub type DarkIndex = HashMap<String, (f64, i32)>;

/// 拉取自选股行情（A 股/指数走腾讯，港股走腾讯 utf8 通道）
pub async fn fetch(codes: &[String], dark: &DarkIndex) -> Snapshot {
    let started = Instant::now();
    let mut snapshot = Snapshot::default();

    let mut a_codes = Vec::new();
    let mut hk_codes = Vec::new();
    for c in codes {
        if c.starts_with("hk") {
            hk_codes.push(c.clone());
        } else {
            a_codes.push(c.clone());
        }
    }

    let mut a_quotes: HashMap<String, easyquotation::TencentQuote> = HashMap::new();
    if !a_codes.is_empty() {
        let refs: Vec<&str> = a_codes.iter().map(String::as_str).collect();
        match Tencent::new() {
            Ok(client) => match client.real(&refs, true).await {
                Ok(map) => a_quotes = map,
                Err(e) => snapshot.errors.push(format!("A股/指数: {e}")),
            },
            Err(e) => snapshot.errors.push(format!("A股/指数客户端: {e}")),
        }
    }

    let mut hk_quotes: HashMap<String, easyquotation::HkQuote> = HashMap::new();
    if !hk_codes.is_empty() {
        let bare: Vec<String> = hk_codes
            .iter()
            .map(|c| c.trim_start_matches("hk").to_string())
            .collect();
        let refs: Vec<&str> = bare.iter().map(String::as_str).collect();
        match HkStockClient::new() {
            Ok(client) => match client.real(&refs, false).await {
                Ok(map) => hk_quotes = map,
                Err(e) => snapshot.errors.push(format!("港股: {e}")),
            },
            Err(e) => snapshot.errors.push(format!("港股客户端: {e}")),
        }
    }

    for code in codes {
        let pure = pure_of(code);
        // 指数没有暗盘数据。注意 Python 版用的是 6 位代码黑名单（含 "000001"），
        // 会把平安银行(sz000001)也误当指数隐藏；这里按市场前缀判定，只排除真指数。
        let dark_entry = if is_index_code(code) {
            None
        } else {
            dark.get(&pure).copied()
        };
        let dark_text = format_dark(dark_entry);
        let dark_color = dark_color(dark_entry);

        if code.starts_with("hk") {
            let Some(q) = hk_quotes.get(&pure) else {
                continue;
            };
            let info = calc::price_info(Some(q.price), Some(q.last_price));
            let (price_text, change_text, color) = match info {
                Some(p) => (p.price, p.change, p.color),
                None => ("--".into(), "--".into(), calc::colors::NEUTRAL),
            };
            snapshot.rows.push(Row {
                name_text: format!(" {}", hk_display_name(&q.name)),
                price_text,
                // Python 版在涨跌幅末尾补一个空格（右对齐时会占位，影响观感）
                change_text: format!("{change_text} "),
                color_hex: color,
                seal_text: String::new(),
                seal_kind: None,
                dark_text,
                dark_color,
            });
        } else if let Some(q) = a_quotes.get(code) {
            let info = calc::price_info(Some(q.now), Some(q.close));
            let (price_text, change_text, color) = match info {
                Some(p) => (p.price, p.change, p.color),
                None => ("--".into(), "--".into(), calc::colors::NEUTRAL),
            };
            let (seal_vol, seal_kind) = seal_info(&SealInputs {
                now: q.now,
                high: q.high,
                low: q.low,
                bid1: q.bid1,
                ask1: q.ask1,
                bid1_volume: q.bid1_volume as f64,
                ask1_volume: q.ask1_volume as f64,
            });
            let seal_text = if seal_vol.is_empty() {
                String::new()
            } else {
                format!("{seal_vol} ")
            };
            snapshot.has_seal |= seal_kind.is_some();
            let name = calc::corrected_name(code, &calc::display_name(code, Some(&q.name)));
            snapshot.rows.push(Row {
                name_text: format!(" {name}"),
                price_text,
                change_text: format!("{change_text} "),
                color_hex: color,
                seal_text,
                seal_kind,
                dark_text,
                dark_color,
            });
        }
    }

    snapshot.elapsed_ms = started.elapsed().as_millis() as u64;
    snapshot
}

/// 全市场涨跌家数（口径与 `market_worker._calculate_stats` 一致）
pub async fn fetch_breadth() -> Option<Breadth> {
    let sina = easyquotation::Sina::new().ok()?;
    let map = sina.market_snapshot(false).await.ok()?;
    let mut b = Breadth::default();
    for q in map.values() {
        // 跳过指数类聚合行
        if q.name.contains("指数") {
            continue;
        }
        // now/close 缺失或无成交时不参与统计
        if q.now <= 0.0 || q.close <= 0.0 {
            continue;
        }
        if q.now > q.close {
            b.up += 1;
        } else if q.now < q.close {
            b.down += 1;
        } else {
            b.flat += 1;
        }
        b.total += 1;
    }
    Some(b)
}

/// 取暗盘索引：今天 + 前 2 个交易日 → `(净流入, 连续天数)`
///
/// 连续天数规则与 `dark_trade/service.py::_fetch_history_and_update` 一致：
/// 从今天往前数，连续同向的天数；流出为负数（最多 -3）。
pub async fn fetch_dark_index() -> (DarkIndex, Option<String>) {
    let Ok(em) = easyquotation::Eastmoney::new() else {
        return (HashMap::new(), None);
    };
    let dates = stock_core::recent_trade_dates_now(3);
    if dates.is_empty() {
        return (HashMap::new(), None);
    }

    let mut history: Vec<HashMap<String, f64>> = Vec::new();
    for date in &dates {
        match em.dark_trade_index(Some(date)).await {
            Ok(map) if !map.is_empty() => history.push(map),
            // 当天还没生成时，后续日期同样没有，直接返回
            _ => return (HashMap::new(), None),
        }
    }

    let today = &history[0];
    let mut index: DarkIndex = HashMap::with_capacity(today.len());
    for (code, &net) in today {
        let mut consecutive = 0i32;
        if net > 0.0 {
            for m in &history {
                if m.get(code).copied().unwrap_or(0.0) > 0.0 {
                    consecutive += 1;
                } else {
                    break;
                }
            }
        } else if net < 0.0 {
            for m in &history {
                if m.get(code).copied().unwrap_or(0.0) < 0.0 {
                    consecutive -= 1;
                } else {
                    break;
                }
            }
        }
        index.insert(code.clone(), (net, consecutive));
    }
    (index, dates.first().cloned())
}

/// 是否为指数代码（`sh000xxx` 上证系列 / `sz399xxx` 深证系列）
///
/// 与 Python 版 `_INDEX_CODES` 的**意图**一致，但按市场前缀判定，
/// 避免把 `sz000001`（平安银行）误判为 `sh000001`（上证指数）。
pub fn is_index_code(code: &str) -> bool {
    code.starts_with("sh000") || code.starts_with("sz399")
}

fn pure_of(code: &str) -> String {
    code.trim_start_matches("sh")
        .trim_start_matches("sz")
        .trim_start_matches("hk")
        .to_string()
}

/// 港股名称显示：含 `:` 取冒号后，含 `-` 取横线前
fn hk_display_name(name: &str) -> String {
    if let Some((_, rest)) = name.split_once(':') {
        return rest.trim().to_string();
    }
    if let Some((head, _)) = name.split_once('-') {
        return head.trim().to_string();
    }
    name.to_string()
}

/// 暗盘显示文本（对应 stock_model.py 的格式化分支）
pub fn format_dark(entry: Option<(f64, i32)>) -> String {
    let Some((v, _)) = entry else {
        return " -- ".to_string();
    };
    let sign = if v >= 0.0 { "+" } else { "" };
    if v.abs() >= 10_000.0 {
        format!(" {sign}{:.1}亿 ", v / 10_000.0)
    } else if v.abs() >= 1_000.0 {
        format!(" {sign}{v:.0}万 ")
    } else {
        format!(" {sign}{v:.1}万 ")
    }
}

/// 暗盘颜色（对应 stock_model.py 的连续天数着色）
pub fn dark_color(entry: Option<(f64, i32)>) -> &'static str {
    let Some((v, days)) = entry else {
        return DARK_GRAY;
    };
    if v > 0.0 {
        if days >= 3 {
            DARK_UP_STRONG
        } else {
            DARK_UP
        }
    } else if v < 0.0 {
        if days <= -3 {
            DARK_DOWN_STRONG
        } else {
            DARK_DOWN
        }
    } else {
        DARK_GRAY
    }
}

/// 列宽（含封单列时多一列）
pub fn columns(has_seal: bool) -> Vec<f32> {
    let mut cols = vec![COL_NAME, COL_PRICE, COL_CHANGE];
    if has_seal {
        cols.push(COL_SEAL);
    }
    cols.push(COL_DARK);
    cols
}

/// 窗口尺寸（对应 `adjust_window_height`）
pub fn window_size(rows: usize, has_seal: bool) -> (f32, f32) {
    let w: f32 = columns(has_seal).iter().sum::<f32>() + WIDTH_PADDING;
    let h = rows as f32 * ROW_HEIGHT + STATUS_BAR_HEIGHT + HEIGHT_PADDING;
    (w, h.max(STATUS_BAR_HEIGHT + HEIGHT_PADDING + ROW_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_text_branches() {
        assert_eq!(format_dark(None), " -- ");
        assert_eq!(format_dark(Some((20_000.0, 1))), " +2.0亿 ");
        assert_eq!(format_dark(Some((-20_000.0, -1))), " -2.0亿 ");
        assert_eq!(format_dark(Some((-6_014_000.0, -1))), " -601.4亿 ");
        assert_eq!(format_dark(Some((-6014.0, -1))), " -6014万 ");
        assert_eq!(format_dark(Some((-56.1, -1))), " -56.1万 ");
        assert_eq!(format_dark(Some((475.0, 2))), " +475.0万 ");
    }

    #[test]
    fn dark_color_branches() {
        assert_eq!(dark_color(None), DARK_GRAY);
        assert_eq!(dark_color(Some((1.0, 0))), DARK_UP);
        assert_eq!(dark_color(Some((1.0, 3))), DARK_UP_STRONG);
        assert_eq!(dark_color(Some((-1.0, 0))), DARK_DOWN);
        assert_eq!(dark_color(Some((-1.0, -3))), DARK_DOWN_STRONG);
    }

    #[test]
    fn layout_matches_python() {
        // 与 measure_main_window.py 实测一致：4 列 90/66/70/78 + 5 = 309
        assert_eq!(columns(false), vec![90.0, 66.0, 70.0, 78.0]);
        assert_eq!(window_size(7, false), (309.0, 218.0));
        assert_eq!(columns(true), vec![90.0, 66.0, 70.0, 70.0, 78.0]);
    }

    #[test]
    fn index_detection() {
        assert!(is_index_code("sh000001")); // 上证指数
        assert!(is_index_code("sh000300")); // 沪深300
        assert!(is_index_code("sz399001")); // 深证成指
        assert!(!is_index_code("sz000001")); // 平安银行（不是指数）
        assert!(!is_index_code("sh600000"));
        assert!(!is_index_code("hk00700"));
    }

    #[test]
    fn hk_names() {
        assert_eq!(hk_display_name("腾讯控股-R"), "腾讯控股");
        assert_eq!(hk_display_name("小米集团-W"), "小米集团");
        assert_eq!(hk_display_name("hk:腾讯控股"), "腾讯控股");
        assert_eq!(hk_display_name("腾讯控股"), "腾讯控股");
    }
}
