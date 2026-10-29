//! 中行美元最新汇率（对应 Python 版 `easyquotation/boc.py`）。
//!
//! 端点契约：`http://www.boc.cn/sourcedb/whpj/`，
//! 从页面 `<td>...</td>` 序列取末尾字段：`sell = data[-13]`、`buy = data[-15]`。

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::error::Result;
use crate::http::{CharsetHint, Http};

const URL: &str = "http://www.boc.cn/sourcedb/whpj/";

/// 中行美元最新汇率
#[derive(Debug, Clone)]
pub struct Boc {
    http: Http,
}

impl Boc {
    pub fn new() -> Result<Self> {
        Ok(Self { http: Http::new()? })
    }

    /// `currency = "usa"` 时返回 `{"sell", "buy"}`，其它货币返回空映射
    /// （与 Python 版一致）。
    pub async fn get_exchange_rate(&self, currency: &str) -> Result<HashMap<String, String>> {
        if currency != "usa" {
            return Ok(HashMap::new());
        }
        let text = self.http.get_text(URL, &[], CharsetHint::Utf8).await?;
        Ok(parse_boc(&text))
    }
}

fn td_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<td>(.*?)</td>").expect("内置正则异常"))
}

pub fn parse_boc(text: &str) -> HashMap<String, String> {
    let cells: Vec<String> = td_regex()
        .captures_iter(text)
        .map(|c| c[1].to_string())
        .collect();
    let mut result = HashMap::new();
    if let Some(sell) = cells.iter().rev().nth(12) {
        result.insert("sell".to_string(), sell.clone());
    }
    if let Some(buy) = cells.iter().rev().nth(14) {
        result.insert("buy".to_string(), buy.clone());
    }
    result
}
