//! 腾讯港股日 K 线（对应 Python 版 `easyquotation/daykline.py`）。
//!
//! 端点契约：
//! `http://web.ifzq.gtimg.cn/appstock/app/hkfqkline/get?_var=kline_dayqfq&param=hk{code},day,,,{days},qfq`
//! 每次仅能请求一只（max_num = 1），`days` 为天数（Python 版默认 1500）。

use std::collections::HashMap;

use futures::future::try_join_all;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::http::{CharsetHint, Http};
use crate::model::KlineBar;

pub const MAX_NUM: usize = 1;

const STOCK_API: &str =
    "http://web.ifzq.gtimg.cn/appstock/app/hkfqkline/get?_var=kline_dayqfq&param=";

/// 默认拉取天数（Python 版 `_gen_stock_prefix` 默认值）
pub const DEFAULT_DAYS: usize = 1500;

#[derive(Debug, Clone)]
pub struct DayKline {
    http: Http,
}

impl DayKline {
    pub fn new() -> Result<Self> {
        Ok(Self { http: Http::new()? })
    }

    /// 批量拉取日 K 线；键为纯代码（如 `00700`）。
    ///
    /// 由于每请求仅支持一只，请传入较少量的代码。
    pub async fn real(
        &self,
        codes: &[&str],
        days: usize,
    ) -> Result<HashMap<String, Vec<KlineBar>>> {
        let fetches = codes.iter().map(|c| self.fetch_one(c, days));
        let results: Vec<(String, Vec<KlineBar>)> = try_join_all(fetches).await?;
        Ok(results.into_iter().collect())
    }

    async fn fetch_one(&self, code: &str, days: usize) -> Result<(String, Vec<KlineBar>)> {
        let url = format!("{STOCK_API}hk{code},day,,,{days},qfq");
        let text = self.http.get_text(&url, &[], CharsetHint::Utf8).await?;
        let bars = parse_daykline_response(&text)
            .ok_or_else(|| Error::Parse(format!("daykline 响应中未找到 {code} 的K线数据")))?;
        Ok((code.to_string(), bars))
    }
}

/// 解析腾讯 kline 响应（对应 Python 版 `format_response_data`）。
///
/// 响应形如 `_var=kline_dayqfq={json}`；这里定位首个 `{`、最后一个 `}`，
/// 比逐字符正则切片更健壮（容忍尾部多余符号）。
pub fn parse_daykline_response(text: &str) -> Option<Vec<KlineBar>> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let v: Value = serde_json::from_str(text.get(start..=end)?).ok()?;

    let data = &v["data"];
    let data_obj = data.as_object()?;
    // Python 版只取 data 里第一只股票（break）
    let stock_obj = data_obj.values().next()?;
    let rows = stock_obj
        .get("qfqday")
        .or_else(|| stock_obj.get("day"))
        .and_then(Value::as_array)?;
    let mut bars = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(fields) = row.as_array() else {
            continue;
        };
        let Ok(bar) = kline_from_row(fields) else {
            continue;
        };
        bars.push(bar);
    }
    Some(bars)
}

fn kline_from_row(row: &[Value]) -> std::result::Result<KlineBar, ()> {
    // 注意：`?` 不能放在此层闭包内部（闭包返回类型不是 Result），
    // 这里用显式返回 Result 的局部函数式闭包处理
    let need = |i: usize| -> std::result::Result<&str, ()> {
        row.get(i).and_then(Value::as_str).ok_or(())
    };
    let num =
        |i: usize| -> std::result::Result<f64, ()> { need(i)?.parse::<f64>().map_err(|_| ()) };
    Ok(KlineBar {
        date: need(0)?.to_string(),
        open: num(1)?,
        close: num(2)?,
        high: num(3)?,
        low: num(4)?,
        volume: num(5)?,
        extra: row
            .iter()
            .skip(6)
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect(),
    })
}
