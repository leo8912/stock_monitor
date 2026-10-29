//! 行情业务计算（移植自 stock_monitor `core/data/stock_data_processor.py`
//! 与 `stock_data_validator.py`）。
//!
//! 这些规则看着“简单”，但全是产品行为的实际约定（颜色阈值、封单判定的浮点容差、
//! 大单的万/亿进位、港股的名称裁剪），所以逐条按 Python 版还原，并用
//! `scripts/parity_calc.py` 做同输入对拍。

/// 涨跌颜色（与 `ui.constants.COLORS` 同步）
pub mod colors {
    /// 涨停（≥ +10%）
    pub const UP_LIMIT: &str = "#FF0000";
    /// 大涨（≥ +5%）
    pub const UP_BRIGHT: &str = "#FF4500";
    /// 上涨（0 < p < 5%）
    pub const UP: &str = "#e74c3f";
    /// 平盘（|p| ≤ 1e-9）
    pub const NEUTRAL: &str = "#e6eaf3";
    /// 下跌（-5% < p < 0）
    pub const DOWN: &str = "#27ae60";
    /// 大跌（-10% < p ≤ -5%）
    pub const DOWN_DEEP: &str = "#1e8449";
    /// 跌停（≤ -10%）
    pub const DOWN_LIMIT: &str = "#145a32";
}

/// 封单方向
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealKind {
    /// 涨停封单
    Up,
    /// 跌停封单
    Down,
}

impl SealKind {
    /// 与 Python 版一致的字符串表示（`"up"` / `"down"`）
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

/// 涨跌幅（%）；`close == 0` 时按 Python 版返回 0
pub fn change_percent(now: f64, close: f64) -> f64 {
    if close != 0.0 {
        (now - close) / close * 100.0
    } else {
        0.0
    }
}

/// 按涨跌幅取颜色（阈值与 Python 版逐条一致）
///
/// | 条件 | 颜色 |
/// |---|---|
/// | `p >= 10` | `UP_LIMIT` |
/// | `p >= 5` | `UP_BRIGHT` |
/// | `\|p\| <= 1e-9` | `NEUTRAL` |
/// | `p > 0` | `UP` |
/// | `p > -5` | `DOWN` |
/// | `p > -10` | `DOWN_DEEP` |
/// | 其余 | `DOWN_LIMIT` |
pub fn color_for_percent(percent: f64) -> &'static str {
    if percent >= 10.0 {
        colors::UP_LIMIT
    } else if percent >= 5.0 {
        colors::UP_BRIGHT
    } else if is_close_abs(percent, 0.0, 1e-9) {
        colors::NEUTRAL
    } else if percent > 0.0 {
        colors::UP
    } else if percent > -5.0 {
        colors::DOWN
    } else if percent > -10.0 {
        colors::DOWN_DEEP
    } else {
        colors::DOWN_LIMIT
    }
}

/// 价格显示：`"{:.2f}"`
pub fn format_price(price: f64) -> String {
    format!("{price:.2}")
}

/// 涨跌幅显示：`"{:+.2f}%"`
pub fn format_change(percent: f64) -> String {
    format!("{percent:+.2}%")
}

/// 价格信息提取结果
#[derive(Debug, Clone, PartialEq)]
pub struct PriceInfo {
    /// 现价显示，如 `"10.50"`
    pub price: String,
    /// 涨跌幅显示，如 `"+5.00%"`
    pub change: String,
    /// 颜色
    pub color: &'static str,
    pub now: f64,
    pub close: f64,
}

/// 提取价格信息（含 Python 版的回退链）
///
/// 对齐 Python 的 `now = info.get("now") or info.get("price")` 语义：
/// **`now` 为 `None` 或 `0` 都算“缺失”**。
///
/// - `now` 缺失/不为正 且 `close > 0` → 用 `close` 当现价
/// - `now` 缺失/不为正 且 `close <= 0` → `None`（整行显示 `--`）
/// - `close` 缺失 → `None`
pub fn price_info(now: Option<f64>, close: Option<f64>) -> Option<PriceInfo> {
    let close = close?;
    let mut now = now.unwrap_or(0.0);
    if !is_positive(now) {
        if is_positive(close) {
            now = close;
        } else {
            return None;
        }
    }
    let percent = change_percent(now, close);
    Some(PriceInfo {
        price: format_price(now),
        change: format_change(percent),
        color: color_for_percent(percent),
        now,
        close,
    })
}

/// 封单计算输入（缺失字段按 0 处理，与 Python 版 `info.get(k, 0)` 一致）
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SealInputs {
    pub now: f64,
    pub high: f64,
    pub low: f64,
    pub bid1: f64,
    pub ask1: f64,
    pub bid1_volume: f64,
    pub ask1_volume: f64,
}

/// 计算封单信息，返回 `(显示字符串, 方向)`；非封板状态返回 `("", None)`
///
/// 判定规则（与 Python 版一致）：
/// - 涨停：`now ≈ high`、`now ≈ bid1`、`bid1_volume > 0`、`ask1 <= 1e-6`
/// - 跌停：`now ≈ low`、`now ≈ ask1`、`ask1_volume > 0`、`bid1 <= 1e-6`
/// - 数量 ≥ 100000 时显示 `"{vol/100000 取整}k"`，否则显示原始整数
pub fn seal_info(i: &SealInputs) -> (String, Option<SealKind>) {
    if is_close_rel(i.now, i.high, 1e-5)
        && is_close_rel(i.now, i.bid1, 1e-5)
        && i.bid1_volume > 0.0
        && i.ask1 <= 1e-6
    {
        return (format_seal_volume(i.bid1_volume), Some(SealKind::Up));
    }
    if is_close_rel(i.now, i.low, 1e-5)
        && is_close_rel(i.now, i.ask1, 1e-5)
        && i.ask1_volume > 0.0
        && i.bid1 <= 1e-6
    {
        return (format_seal_volume(i.ask1_volume), Some(SealKind::Down));
    }
    (String::new(), None)
}

fn format_seal_volume(vol: f64) -> String {
    let v = vol as i64;
    if v >= 100_000 {
        format!("{}k", v / 100_000)
    } else {
        v.to_string()
    }
}

/// 大单净流入显示结果
#[derive(Debug, Clone, PartialEq)]
pub struct LargeOrderInfo {
    /// 如 `"+3.82亿"` / `"-2745万"`；无大单时为 `""`
    pub text: String,
    /// 透传给 UI 的实时净流入（手）
    pub recent_net: f64,
}

/// 大单信息：`net = buy - sell`，按 亿/万/个 三档进位
///
/// 与 Python 版一致：`buy` 与 `sell` 都为 0 时不显示。
pub fn large_order_info(buy_volume: f64, sell_volume: f64, recent_net: f64) -> LargeOrderInfo {
    if !(is_positive(buy_volume) || is_positive(sell_volume)) {
        return LargeOrderInfo {
            text: String::new(),
            recent_net: 0.0,
        };
    }
    let net = buy_volume - sell_volume;
    let abs_net = net.abs();
    let val = if abs_net >= 100_000_000.0 {
        format!("{:.2}亿", abs_net / 100_000_000.0)
    } else if abs_net >= 10_000.0 {
        format!("{:.1}万", abs_net / 10_000.0)
    } else {
        format!("{}", abs_net as i64)
    };
    let sign = if net >= 0.0 { "+" } else { "-" };
    LargeOrderInfo {
        text: format!("{sign}{val}"),
        recent_net,
    }
}

/// 股票名称提取（与 Python 版 `_extract_name` 一致）
///
/// - 港股（`hk` 前缀）名称含 `-` 时只保留前半段（`腾讯控股-R` → `腾讯控股`）
/// - 无名称时回退为代码
pub fn display_name(code: &str, name: Option<&str>) -> String {
    let mut name = name.unwrap_or(code).to_string();
    if code.starts_with("hk") && name.contains('-') {
        name = name.split('-').next().unwrap_or("").trim().to_string();
    }
    name
}

/// 特殊代码的名称兜底（与 Python 版 `handle_special_cases` 一致）
///
/// `sh000001` 与 `sz000001` 纯代码都是 `000001`，容易被上游混淆，
/// 这里按完整代码强制纠正名称。
pub fn corrected_name(code: &str, name: &str) -> String {
    let pure = pure_code(code);
    if pure == "000001" {
        if code == "sh000001" && name != "上证指数" {
            return "上证指数".to_string();
        }
        if code == "sz000001" && name != "平安银行" {
            return "平安银行".to_string();
        }
    }
    name.to_string()
}

/// 去掉 `sh`/`sz` 前缀（与 Python 版 `code[2:] if code.startswith(("sh","sz"))` 一致）
pub fn pure_code(code: &str) -> String {
    if code.starts_with("sh") || code.starts_with("sz") {
        code[2..].to_string()
    } else {
        code.to_string()
    }
}

/// 清理股票代码：仅在剥前缀后剩余部分**全为数字**时才剥离（与 Python 版一致）
///
/// 例：`sh600519` → `600519`；`hk00700` → `00700`；
/// 异常输入 `shh600519` 原样返回，避免产出半截代码。
pub fn clean_code(code: &str) -> String {
    if code.is_empty() {
        return String::new();
    }
    for prefix in ["sh", "sz", "hk", "SH", "SZ", "HK"] {
        if let Some(rest) = code.strip_prefix(prefix) {
            return if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                rest.to_string()
            } else {
                code.to_string()
            };
        }
    }
    code.to_string()
}

/// `x > 0`，NaN 视为 `false`（与 Python 比较语义一致，不要写成 `x <= 0` 取反）
fn is_positive(x: f64) -> bool {
    x.partial_cmp(&0.0) == Some(std::cmp::Ordering::Greater)
}

/// `math.isclose(a, b, rel_tol, abs_tol=0)`：`|a-b| <= rel_tol * max(|a|,|b|)`
fn is_close_rel(a: f64, b: f64, rel_tol: f64) -> bool {
    if a == b {
        return true;
    }
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    (a - b).abs() <= rel_tol * a.abs().max(b.abs())
}

/// `math.isclose(a, b, abs_tol)` 的绝对值版本
fn is_close_abs(a: f64, b: f64, abs_tol: f64) -> bool {
    if !a.is_finite() || !b.is_finite() {
        return false;
    }
    (a - b).abs() <= abs_tol
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_thresholds() {
        assert_eq!(color_for_percent(10.0), colors::UP_LIMIT);
        assert_eq!(color_for_percent(11.2), colors::UP_LIMIT);
        assert_eq!(color_for_percent(5.0), colors::UP_BRIGHT);
        assert_eq!(color_for_percent(9.99), colors::UP_BRIGHT);
        assert_eq!(color_for_percent(0.0), colors::NEUTRAL);
        assert_eq!(color_for_percent(1e-10), colors::NEUTRAL);
        assert_eq!(color_for_percent(0.01), colors::UP);
        assert_eq!(color_for_percent(-0.01), colors::DOWN);
        assert_eq!(color_for_percent(-4.99), colors::DOWN);
        assert_eq!(color_for_percent(-5.0), colors::DOWN_DEEP);
        assert_eq!(color_for_percent(-9.99), colors::DOWN_DEEP);
        assert_eq!(color_for_percent(-10.0), colors::DOWN_LIMIT);
    }

    #[test]
    fn percent_and_format() {
        assert!((change_percent(11.0, 10.0) - 10.0).abs() < 1e-9);
        assert_eq!(change_percent(11.0, 0.0), 0.0);
        assert_eq!(format_price(10.5), "10.50");
        assert_eq!(format_change(5.0), "+5.00%");
        assert_eq!(format_change(-3.333), "-3.33%");
    }

    #[test]
    fn price_info_falls_back_to_close() {
        let p = price_info(Some(0.0), Some(10.0)).unwrap();
        assert_eq!(p.now, 10.0);
        assert_eq!(p.change, "+0.00%");
        assert_eq!(p.color, colors::NEUTRAL);
    }

    #[test]
    fn price_info_none_when_missing() {
        // 缺 now → 回退到 close
        assert_eq!(price_info(None, Some(1.0)).unwrap().now, 1.0);
        // 缺 close → None（Python 版同样返回 None）
        assert!(price_info(Some(1.0), None).is_none());
        // now=0 且 close=0 → None（Python: `0 or 0` → 假值 → 回退失败）
        assert!(price_info(Some(0.0), Some(0.0)).is_none());
        // now=0 且 close 为负 → None
        assert!(price_info(Some(0.0), Some(-1.0)).is_none());
        // now>0 且 close=0 → 正常显示 +0.00%
        assert_eq!(price_info(Some(5.0), Some(0.0)).unwrap().change, "+0.00%");
    }

    #[test]
    fn seal_up_and_down() {
        let up = SealInputs {
            now: 11.0,
            high: 11.0,
            low: 10.0,
            bid1: 11.0,
            ask1: 0.0,
            bid1_volume: 12_345.0,
            ask1_volume: 0.0,
        };
        assert_eq!(seal_info(&up), ("12345".to_string(), Some(SealKind::Up)));

        let big = SealInputs {
            bid1_volume: 250_000.0,
            ..up
        };
        assert_eq!(seal_info(&big), ("2k".to_string(), Some(SealKind::Up)));

        let down = SealInputs {
            now: 9.0,
            high: 10.0,
            low: 9.0,
            bid1: 0.0,
            ask1: 9.0,
            bid1_volume: 0.0,
            ask1_volume: 150_000.0,
        };
        assert_eq!(seal_info(&down), ("1k".to_string(), Some(SealKind::Down)));

        // 有卖一挂单 → 不是封板
        let busy = SealInputs { ask1: 11.01, ..up };
        assert_eq!(seal_info(&busy), (String::new(), None));
    }

    #[test]
    fn large_order_units() {
        assert_eq!(
            large_order_info(382_000_000.0, 0.0, 12.0),
            LargeOrderInfo {
                text: "+3.82亿".to_string(),
                recent_net: 12.0
            }
        );
        assert_eq!(large_order_info(0.0, 27_450_000.0, 0.0).text, "-2745.0万");
        assert_eq!(large_order_info(500.0, 0.0, 0.0).text, "+500");
        assert_eq!(large_order_info(0.0, 0.0, 9.0).text, "");
    }

    #[test]
    fn names() {
        assert_eq!(display_name("hk00700", Some("腾讯控股-R")), "腾讯控股");
        assert_eq!(display_name("sh600000", Some("浦发银行")), "浦发银行");
        assert_eq!(display_name("sz000001", None), "sz000001");
        assert_eq!(corrected_name("sh000001", "上证指数"), "上证指数");
        assert_eq!(corrected_name("sh000001", "上证指数??"), "上证指数");
        assert_eq!(corrected_name("sz000001", "X"), "平安银行");
        assert_eq!(corrected_name("sh600000", "浦发银行"), "浦发银行");
    }

    #[test]
    fn code_cleaning() {
        assert_eq!(clean_code("sh600519"), "600519");
        assert_eq!(clean_code("sz000559"), "000559");
        assert_eq!(clean_code("hk00700"), "00700");
        assert_eq!(clean_code("SH600519"), "600519");
        assert_eq!(clean_code("600519"), "600519");
        assert_eq!(clean_code("shh600519"), "shh600519");
        assert_eq!(clean_code(""), "");
    }
}
