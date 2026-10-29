//! 港股免费实时行情（对应 Python 版 `easyquotation/hkquote.py`）。
//!
//! 端点契约：`http://sqt.gtimg.cn/utf8/q=r_hk{code}`，UTF-8 编码，`~` 分隔。
//! 与 Python 版一致沿用基类默认 `max_num = 800`。
//!
//! 注意：Python 版的 `market_snapshot()` 用的是内置 A 股代码表（conf 只有
//! `stock` 键），对港股属于无效调用；这里不提供该方法，主路径是
//! [`HkQuote::real`]（对应 stock 监控里的实际用法）。

use std::collections::HashMap;
use std::sync::OnceLock;

use futures::future::try_join_all;
use regex::Regex;

use crate::error::Result;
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

    /// 指定港股代码实时行情；`prefix=True` 时键为 `r_hk{code}`（对应 Python 版语义）。
    pub async fn real(&self, codes: &[&str], prefix: bool) -> Result<HashMap<String, HkQuote>> {
        let batches: Vec<String> = codes.iter().map(|c| format!("r_hk{c}")).collect();
        let lines = try_join_all(batches.iter().map(|b| self.fetch_one(b))).await?;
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
/// 键为 `quotation[2]`（如 `00700`）；`prefix=True` 时键为 `r_hk{code}`。
pub fn parse_hk_response(text: &str, prefix: bool) -> HashMap<String, HkQuote> {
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
        let code = if prefix {
            format!("r_hk{}", fields[2])
        } else {
            fields[2].to_string()
        };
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
