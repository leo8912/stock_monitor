//! A 股 K 线（**扩展源**，非 easyquotation 原生能力）。
//!
//! 本模块收录 stock_monitor 迁移所需的 A 股 K 线通道：
//!
//! - **日 / 周 / 月 K 线**：腾讯 `fqkline`（前复权 `qfq` / 后复权 `hfq`）
//!   与 `kline`（不复权）接口
//! - **分钟 K 线**：新浪 `CN_MarketData.getKLineData`（5/15/30/60 分钟）
//!
//! ## 端点契约（实测 2026-10-29）
//!
//! | 用途 | URL | 关键参数 |
//! |---|---|---|
//! | 复权 K 线 | `https://proxy.finance.qq.com/ifzqgtimg/appstock/app/fqkline/get` | `param={sh600000},day,,,{count},qfq` |
//! | 不复权 K 线 | `https://proxy.finance.qq.com/ifzqgtimg/appstock/app/kline/kline` | `param={sh600000},day,,,{count}` |
//! | 分钟 K 线 | `https://money.finance.sina.com.cn/quotes_service/api/json_v2.php/CN_MarketData.getKLineData` | `symbol=sh600000&scale=5&datalen=250` |
//!
//! ### ⚠️ 腾讯域名迁移（重要）
//!
//! 旧域名 `https://web.ifzq.gtimg.cn/appstock/app/fqkline/get` 目前对 **A 股**
//! 请求返回 `501` + WAF 挑战页（无论带什么 Referer/UA），已不可用；
//! 新域名 `https://proxy.finance.qq.com/ifzqgtimg/...` 返回结构完全一致。
//! 港股 `hkfqkline` 两个域名都还能用（见 [`crate::daykline`]）。
//!
//! ### 返回结构
//!
//! ```text
//! {"code":0,"msg":"","data":{"sh600000":{
//!    "qfqday":[["2026-10-26","9.480","9.620","9.680","9.450","793761.000"], ...],
//!    "qt":{...}, "mx_price":{...}, "prec":"..."
//! }}}
//! ```
//!
//! 复权键名 = `{qfq|hfq}{period}`，不复权键名 = `{period}`。
//! 行格式 `[日期, 开, 收, 高, 低, 成交量(手), ...]`（注意顺序是「开收高低」，
//! 与直觉的「开高低收」不同）。
//!
//! ### 单位约定（与 stock_monitor 保持一致）
//!
//! - 腾讯 `volume` 单位为**手**（1 手 = 100 股）；
//!   `amount ≈ volume * close * 100`
//! - 新浪分钟 `volume` 单位为**股**（实测与日线股数同量级）；`amount ≈ volume * close`

use std::collections::HashMap;

use serde_json::Value;

use crate::error::{Error, Result};
use crate::helpers::{bounded_collect_ok, with_market_prefix, MAX_CONCURRENCY};
use crate::http::{CharsetHint, Http};
use crate::model::KlineBar;

/// 复权 K 线端点（腾讯新域名）
pub const FQKLINE_URL: &str =
    "https://proxy.finance.qq.com/ifzqgtimg/appstock/app/fqkline/get?param=";
/// 不复权 K 线端点（腾讯新域名）
pub const KLINE_URL: &str =
    "https://proxy.finance.qq.com/ifzqgtimg/appstock/app/kline/kline?param=";
/// 新浪分钟 K 线端点
pub const SINA_MINUTE_URL: &str =
    "https://money.finance.sina.com.cn/quotes_service/api/json_v2.php/CN_MarketData.getKLineData";

const SINA_REFERER: &str = "https://finance.sina.com.cn";

/// K 线周期
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

/// 复权方式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adjust {
    /// 不复权
    None,
    /// 前复权
    Qfq,
    /// 后复权
    Hfq,
}

impl Adjust {
    fn key_prefix(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Qfq => "qfq",
            Self::Hfq => "hfq",
        }
    }
}

/// A 股 K 线客户端（腾讯日/周/月 + 新浪分钟）
#[derive(Debug, Clone)]
pub struct KlineClient {
    http: Http,
}

impl KlineClient {
    pub fn new() -> Result<Self> {
        Ok(Self { http: Http::new()? })
    }

    /// 日 / 周 / 月 K 线（腾讯通道，支持三种复权）。
    ///
    /// 每个代码一次请求（该接口本身支持批量，但拆分请求便于并发与错误隔离）。
    /// 返回的 `Vec<KlineBar>` 保持接口原始顺序（旧 → 新）。
    pub async fn a_share(
        &self,
        codes: &[&str],
        period: Period,
        adjust: Adjust,
        count: usize,
    ) -> Result<HashMap<String, Vec<KlineBar>>> {
        let fetches = codes
            .iter()
            .map(|c| self.fetch_a_share_one(c, period, adjust, count));
        let pairs: Vec<(String, Vec<KlineBar>)> =
            bounded_collect_ok(MAX_CONCURRENCY, fetches).await?;
        Ok(pairs.into_iter().collect())
    }

    async fn fetch_a_share_one(
        &self,
        code: &str,
        period: Period,
        adjust: Adjust,
        count: usize,
    ) -> Result<(String, Vec<KlineBar>)> {
        let prefixed = with_market_prefix(code);
        let p = period.as_str();
        let url = match adjust {
            Adjust::None => format!("{KLINE_URL}{prefixed},{p},,,{count}"),
            adj => format!(
                "{FQKLINE_URL}{prefixed},{p},,,{count},{}",
                match adj {
                    Adjust::Qfq => "qfq",
                    _ => "hfq",
                }
            ),
        };
        let text = self.http.get_text(&url, &[], CharsetHint::Utf8).await?;
        let bars = parse_tencent_kline(&text, &prefixed, period, adjust).ok_or_else(|| {
            Error::Parse(format!(
                "A股K线响应中未找到 {prefixed} 的 {p} 数据（复权={adjust:?}）"
            ))
        })?;
        Ok((
            code.chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            bars,
        ))
    }

    /// 分钟 K 线（新浪通道）。`scale` 取值 5 / 15 / 30 / 60。
    ///
    /// 返回的 `date` 形如 `2026-10-29 09:55:00`；`volume` 单位为**股**。
    pub async fn minute(
        &self,
        codes: &[&str],
        scale: u32,
        datalen: usize,
    ) -> Result<HashMap<String, Vec<KlineBar>>> {
        let fetches = codes
            .iter()
            .map(|c| self.fetch_minute_one(c, scale, datalen));
        let pairs: Vec<(String, Vec<KlineBar>)> =
            bounded_collect_ok(MAX_CONCURRENCY, fetches).await?;
        Ok(pairs.into_iter().collect())
    }

    async fn fetch_minute_one(
        &self,
        code: &str,
        scale: u32,
        datalen: usize,
    ) -> Result<(String, Vec<KlineBar>)> {
        let symbol = with_market_prefix(code);
        let url = format!("{SINA_MINUTE_URL}?symbol={symbol}&scale={scale}&datalen={datalen}");
        let text = self
            .http
            .get_text(&url, &[("Referer", SINA_REFERER)], CharsetHint::Utf8)
            .await?;
        let bars = parse_sina_minute(&text).ok_or_else(|| {
            Error::Parse(format!("新浪分钟K线响应解析失败：{symbol} scale={scale}"))
        })?;
        Ok((
            code.chars()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
            bars,
        ))
    }
}

/// 解析腾讯 A 股 K 线响应。
///
/// `prefixed_code` 形如 `sh600000`；`period` / `adjust` 决定取哪个键：
/// `qfqday` / `hfqweek` / `day` …
pub fn parse_tencent_kline(
    text: &str,
    prefixed_code: &str,
    period: Period,
    adjust: Adjust,
) -> Option<Vec<KlineBar>> {
    // 响应可能带 `_var=...` 前缀或尾部多余符号，定位首个 `{` 到最后一个 `}`
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let v: Value = serde_json::from_str(text.get(start..=end)?).ok()?;

    let stock = v.get("data")?.get(prefixed_code)?;
    let key = format!("{}{}", adjust.key_prefix(), period.as_str());
    let rows = stock.get(&key).and_then(Value::as_array)?;

    let mut bars = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(fields) = row.as_array() else {
            continue;
        };
        if let Some(bar) = KlineBar::from_row(fields) {
            bars.push(bar);
        }
    }
    Some(bars)
}

/// 解析新浪分钟 K 线响应（JSON 数组）。
///
/// 单条记录：`{"day":"2026-10-29 09:55:00","open":"9.870","high":"9.900",
/// "low":"9.840","close":"9.890","volume":"1858200","ma_price5":...}`
pub fn parse_sina_minute(text: &str) -> Option<Vec<KlineBar>> {
    let trimmed = text.trim();
    let arr: Value = serde_json::from_str(trimmed).ok()?;
    let rows = arr.as_array()?;

    let mut bars = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(bar) = sina_minute_bar(row) else {
            continue;
        };
        bars.push(bar);
    }
    Some(bars)
}

fn sina_minute_bar(row: &Value) -> Option<KlineBar> {
    let s = |k: &str| row.get(k).and_then(Value::as_str);
    let f = |k: &str| -> Option<f64> {
        match row.get(k) {
            Some(Value::String(v)) => v.parse::<f64>().ok(),
            Some(Value::Number(n)) => n.as_f64(),
            _ => None,
        }
    };
    let date = s("day")?;
    // 新浪返回 "2026-09-10 14:30:00"，stock_monitor 会截到分钟
    let date = if date.len() > 16 {
        // 多字节字符可能使第 16 字节落在字符中间，get() 返回 None 时跳过该条记录
        date.get(..16)?.to_string()
    } else {
        date.to_string()
    };
    Some(KlineBar {
        date,
        open: f("open")?,
        close: f("close")?,
        high: f("high")?,
        low: f("low")?,
        volume: f("volume")?,
        extra: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TENCENT_SAMPLE: &str = r#"{"code":0,"msg":"","data":{"sh600000":{"qfqday":[["2026-10-22","9.660","9.620","9.730","9.550","625299.000"],["2026-10-23","9.610","9.590","9.660","9.520","543557.000"]],"qt":{},"prec":"9.73"}}}"#;

    #[test]
    fn tencent_qfq_day() {
        let bars =
            parse_tencent_kline(TENCENT_SAMPLE, "sh600000", Period::Day, Adjust::Qfq).unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].date, "2026-10-22");
        assert_eq!(bars[0].open, 9.66);
        assert_eq!(bars[0].close, 9.62); // 注意：第 3 列是收盘，不是最高
        assert_eq!(bars[0].high, 9.73);
        assert_eq!(bars[0].low, 9.55);
        assert_eq!(bars[0].volume, 625_299.0);
    }

    #[test]
    fn tencent_wrong_key_returns_none() {
        // 请求 day 但响应里只有 week 键
        assert!(
            parse_tencent_kline(TENCENT_SAMPLE, "sh600000", Period::Week, Adjust::Qfq).is_none()
        );
    }

    #[test]
    fn tencent_hfq_prefix() {
        let sample = r#"{"data":{"sh600000":{"hfqday":[["2026-10-26","132.126","133.327","133.842","131.869","793761.000"]]}}}"#;
        let bars = parse_tencent_kline(sample, "sh600000", Period::Day, Adjust::Hfq).unwrap();
        assert_eq!(bars[0].close, 133.327);
    }

    const SINA_SAMPLE: &str = r#"[{"day":"2026-10-29 09:55:00","open":"9.870","high":"9.900","low":"9.840","close":"9.890","volume":"1858200","ma_price5":9.884},{"day":"2026-10-29 10:00:00","open":"9.890","high":"9.910","low":"9.880","close":"9.900","volume":"1200000","ma_price5":9.89}]"#;

    #[test]
    fn sina_minute_parse() {
        let bars = parse_sina_minute(SINA_SAMPLE).unwrap();
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].date, "2026-10-29 09:55");
        assert_eq!(bars[0].open, 9.87);
        assert_eq!(bars[0].close, 9.89);
        assert_eq!(bars[0].high, 9.90);
        assert_eq!(bars[0].low, 9.84);
        assert_eq!(bars[0].volume, 1_858_200.0);
    }

    #[test]
    fn sina_minute_empty_array() {
        assert_eq!(parse_sina_minute("[]").map(|v| v.len()), Some(0));
    }

    #[test]
    fn sina_minute_multibyte_time_does_not_panic() {
        // 多字节字符使第 16 字节落在字符中间；旧实现 date[..16] 会 panic
        let text = r#"[{"day":"2026-10-29 09:5中:00","open":"9.870","high":"9.900","low":"9.840","close":"9.890","volume":"1858200"}]"#;
        let bars = parse_sina_minute(text).expect("整体解析应成功，不 panic");
        assert!(bars.is_empty(), "畸形多字节时间应被跳过而非 panic");
    }

    #[test]
    fn sina_minute_multibyte_after_ascii_prefix() {
        // 截断边界落在 ASCII 处时仍应正常截到分钟（回归正常路径）
        let text = r#"[{"day":"2026-10-29 09:55:00 中","open":"9.870","high":"9.900","low":"9.840","close":"9.890","volume":"1858200"}]"#;
        let bars = parse_sina_minute(text).expect("整体解析应成功");
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].date, "2026-10-29 09:55");
    }

    #[test]
    fn sina_minute_short_date_kept_whole() {
        let text = r#"[{"day":"09:55","open":"9.870","high":"9.900","low":"9.840","close":"9.890","volume":"1858200"}]"#;
        let bars = parse_sina_minute(text).unwrap();
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].date, "09:55");
    }
}
