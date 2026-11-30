//! 港股免费实时行情（对应 Python 版 `easyquotation/hkquote.py`）。
//!
//! 端点契约：`http://sqt.gtimg.cn/utf8/q=r_hk{code}`，UTF-8 编码，`~` 分隔。
//! 与 Python 版一致沿用基类默认 `max_num = 800`。
//!
//! 注意：Python 版的 `market_snapshot()` 用的是内置 A 股代码表（conf 只有
//! `stock` 键），对港股属于无效调用；这里不提供该方法，主路径是
//! `HkStockClient::real`（对应 stock 监控里的实际用法）。

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::error::Result;
use crate::helpers::{bounded_collect_ok, MAX_CONCURRENCY};
use crate::http::{CharsetHint, Http};
use crate::model::HkQuote;

pub const MAX_NUM: usize = 800;

/// 单只请求的重试次数
const FETCH_ATTEMPTS: u32 = 3;

const STOCK_API: &str = "http://sqt.gtimg.cn/utf8/q=";

#[derive(Debug, Clone)]
pub struct HkStockClient {
    http: Http,
}

impl HkStockClient {
    pub fn new() -> Result<Self> {
        Ok(Self { http: Http::new()? })
    }

    /// 指定港股代码实时行情。
    ///
    /// 注意：Python 版 `HKQuote.format_response_data(self, rep_data, **kwargs)`
    /// **完全忽略 `prefix`**，键恒为 `quotation[2]`（纯代码，如 `00700`）。
    /// 这里保留参数只为对齐 `stocks(codes, prefix=...)` 的调用签名。
    pub async fn real(&self, codes: &[&str], prefix: bool) -> Result<HashMap<String, HkQuote>> {
        let batches: Vec<String> = codes.iter().map(|c| format!("r_hk{c}")).collect();
        let lines =
            bounded_collect_ok(MAX_CONCURRENCY, batches.iter().map(|b| self.fetch_one(b))).await?;
        let joined: String = lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("");
        Ok(parse_hk_response(&joined, prefix))
    }

    /// 单只港股请求（带重试）
    async fn fetch_one(&self, param: &str) -> Result<String> {
        self.http
            .get_text_retry(
                &format!("{STOCK_API}{param}"),
                &[],
                CharsetHint::Utf8,
                FETCH_ATTEMPTS,
            )
            .await
    }
}

fn hk_line_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // 对应 Python 版 `v_r_hk\d+=".*?"`（非贪婪闭合引号）
    RE.get_or_init(|| Regex::new(r#"v_r_hk\d+=".*?""#).expect("内置正则异常"))
}

fn quoted_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""(.*?)""#).expect("内置正则异常"))
}

/// 解析港股行情文本（对应 Python 版 `format_response_data`）。
///
/// 键**恒为** `quotation[2]`（如 `00700`），与 `prefix` 无关。Python 真源
/// `hkquote.py` 的 `format_response_data(self, rep_data, **kwargs)` 无条件
/// `stock_dict[quotation[2]] = dict(...)`，从不读取 `prefix`。
///
/// 2026-11-05 修正：早期实现误按 `docs/endpoint-contract.md` 的错误描述，
/// 在 `prefix=True` 时返回 `r_hk{code}`，导致键集合与 Python 版不一致。
/// `_prefix` 仅为兼容既有调用签名而保留。
pub fn parse_hk_response(text: &str, _prefix: bool) -> HashMap<String, HkQuote> {
    let mut result = HashMap::new();
    for matched in hk_line_regex().find_iter(text) {
        let Some(inner) = quoted_regex().find(matched.as_str()) else {
            continue;
        };
        let payload = inner.as_str().trim_start_matches('"').trim_end_matches('"');
        let fields: Vec<&str> = payload.split('~').collect();
        if fields.len() < 74 {
            // MA 字段在索引 73（Python 版对不足字段数的记录直接 panic；
            // 这里跳过该记录，见 README 兼容性说明）
            continue;
        }
        let Ok(q) = hk_from_fields(&fields) else {
            continue;
        };
        // 与 Python 真源一致：`prefix` 不改变键
        let code = fields[2].to_string();
        result.insert(code.clone(), HkQuote { code, ..q });
    }
    result
}

fn hk_from_fields(fields: &[&str]) -> std::result::Result<HkQuote, ()> {
    let f = |i: usize| fields[i].parse::<f64>().map_err(|_| ());
    let s = |i: usize| fields[i].to_string();

    let ts = fields[30];
    let date = {
        let chars: String = ts.chars().take(10).collect();
        chars.replace('/', "-")
    };
    let time = ts
        .chars()
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();

    Ok(HkQuote {
        lot_size: f(0)?,
        name: s(1),
        code: s(2),
        price: f(3)?,
        last_price: f(4)?,
        open_price: f(5)?,
        amount: f(6)?,
        now_1: f(9)?,
        now_2: f(19)?,
        volume_2: f(29)?,
        date,
        time,
        p_change: f(31)?,
        dtd: f(32)?,
        high: f(33)?,
        low: f(34)?,
        now_3: f(35)?,
        volume_3: f(36)?,
        amount_yuan: f(37)?,
        amp: f(43)?,
        ffm_cap: f(44)?,
        market_cap: f(45)?,
        year_high: f(48)?,
        year_low: f(49)?,
        odr: f(51)?,
        turnover: f(59)?,
        lot_size_2: f(60)?,
        ff: f(69)?,
        te: f(70)?,
        ma: f(73)?,
    })
}

#[cfg(test)]
mod tests {
    use super::parse_hk_response;

    /// 构造一条合法的港股行情行：74 个 `~` 分隔字段（MA 在索引 73）。
    fn line() -> String {
        let mut fields: Vec<String> = (0..74).map(|_| "1.0".to_string()).collect();
        fields[1] = "腾讯控股".to_string();
        fields[2] = "00700".to_string();
        fields[30] = "2026/11/05 15:40:05".to_string();
        format!("v_r_hk00700=\"{}\"", fields.join("~"))
    }

    #[test]
    fn prefix_does_not_change_keys() {
        // Python 真源 hkquote.py 忽略 prefix，键恒为 quotation[2]。
        // 早期实现在 prefix=True 时返回 r_hk{code}，键集合与真源不一致。
        let text = line();
        for prefix in [false, true] {
            let rows = parse_hk_response(&text, prefix);
            assert!(
                rows.contains_key("00700"),
                "prefix={} 实际键：{:?}",
                prefix,
                rows.keys().collect::<Vec<_>>()
            );
            assert!(!rows.contains_key("r_hk00700"));
        }
    }

    #[test]
    fn date_and_time_slices_match_python() {
        let rows = parse_hk_response(&line(), false);
        let q = rows.get("00700").expect("应解析出一条记录");
        assert_eq!(q.date, "2026-11-05");
        assert_eq!(q.time, "15:40:05");
    }
}
