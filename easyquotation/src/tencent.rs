//! 腾讯免费实时行情（对应 Python 版 `easyquotation/tencent.py`）。
//!
//! 端点契约：`http://qt.gtimg.cn/q={sh600000,sz000001,...}`，GBK 编码，
//! `~` 分隔字段，每请求最多 60 只（`；`分段）。腾讯通道对上证指数（sh000001）
//! 等指数原生支持——这是 stock 项目用腾讯源做指数备用的原因。

use std::collections::HashMap;

use futures::future::try_join_all;

use crate::base::gen_request_batches;
use crate::error::Result;
use crate::helpers::{load_stock_codes, with_market_prefix};
use crate::http::{CharsetHint, Http};
use crate::model::TencentQuote;

pub const MAX_NUM: usize = 60;

/// 单批请求的重试次数
const FETCH_ATTEMPTS: u32 = 3;

const STOCK_API: &str = "http://qt.gtimg.cn/q=";

/// 腾讯免费行情获取
#[derive(Debug, Clone)]
pub struct Tencent {
    http: Http,
    batches: Vec<String>,
}

impl Tencent {
    pub fn new() -> Result<Self> {
        Self::build(
            &load_stock_codes()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        )
    }

    pub fn build(codes: &[&str]) -> Result<Self> {
        let prefixed: Vec<String> = codes.iter().map(|c| with_market_prefix(c)).collect();
        Ok(Self {
            http: Http::new()?,
            batches: gen_request_batches(&prefixed, MAX_NUM),
        })
    }

    pub async fn market_snapshot(&self, prefix: bool) -> Result<HashMap<String, TencentQuote>> {
        self.fetch_all(&self.batches, prefix).await
    }

    pub async fn real(
        &self,
        codes: &[&str],
        prefix: bool,
    ) -> Result<HashMap<String, TencentQuote>> {
        let prefixed: Vec<String> = codes.iter().map(|c| with_market_prefix(c)).collect();
        let batches = gen_request_batches(&prefixed, MAX_NUM);
        self.fetch_all(&batches, prefix).await
    }

    async fn fetch_all(
        &self,
        batches: &[String],
        prefix: bool,
    ) -> Result<HashMap<String, TencentQuote>> {
        let texts = try_join_all(batches.iter().map(|b| fetch_batch(&self.http, b))).await?;
        let joined: String = texts
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(";");
        Ok(parse_tencent_response(&joined, prefix))
    }
}

/// 单批请求（带重试，见 sina::FETCH_ATTEMPTS 的说明）
async fn fetch_batch(http: &Http, batch: &str) -> Result<String> {
    http.get_text_retry(
        &format!("{STOCK_API}{batch}"),
        &[],
        CharsetHint::Gbk,
        FETCH_ATTEMPTS,
    )
    .await
}

/// 解析腾讯行情文本（对应 Python 版 `format_response_data`）。
///
/// 已知偏差（有意为之，README 有说明）：
/// - 字段数 ≥ 50 的行才解析（与 Python 版一致）
/// - Python 版对若干字段直接 `float()`，失败会中断全部；Rust 版改为
///   `Option` 跳过该字段（`None`），核心字段失败仍然跳过该股票
pub fn parse_tencent_response(text: &str, prefix: bool) -> HashMap<String, TencentQuote> {
    let mut result = HashMap::with_capacity(text.len() / 512);
    for segment in text.split(';') {
        let segment = segment.trim_matches(['\n', '\r', ' ', ';']);
        if segment.is_empty() {
            continue;
        }
        // segment 形如 `v_sh600000="1~浦发银行~600000~..."`（或带 `v_r_hk...`）
        let Some((key_part, quoted)) = segment.split_once('=') else {
            continue;
        };
        let Some(key_part) = key_part.rsplit_once('_').map(|(_, code)| code) else {
            continue;
        };
        if key_part.is_empty() {
            continue;
        }
        let payload = quoted.trim_matches(|c: char| c == '"' || c == ' ');
        if payload.is_empty() {
            continue;
        }
        let fields: Vec<&str> = payload.split('~').collect();
        if fields.len() <= 49 {
            continue;
        }
        let Ok(mut q) = tencent_from_fields(&fields) else {
            continue;
        };
        q.code = if prefix {
            // 对应 Python 版 grep_stock_code `(?<=_)\w+`：`v_sh600000` → `sh600000`
            key_part.to_string()
        } else {
            fields[2].to_string()
        };
        result.insert(q.code.clone(), q);
    }
    result
}

fn tencent_from_fields(fields: &[&str]) -> std::result::Result<TencentQuote, ()> {
    let f = |i: usize| fields[i].parse::<f64>().map_err(|_| ());
    let fi = |i: usize| fields[i].parse::<i64>().map_err(|_| ());
    // 可选字段：越界（部分证券只有 ~50 个字段）或非数字一律 None
    let fs = |i: usize| fields.get(i).and_then(|v| v.parse::<f64>().ok());

    Ok(TencentQuote {
        code: fields[2].to_string(),
        name: fields[1].to_string(),
        now: f(3)?,
        close: f(4)?,
        open: f(5)?,
        volume: f(6)? * 100.0,
        bid_volume: fi(7)? * 100,
        ask_volume: f(8)? * 100.0,
        bid1: f(9)?,
        bid1_volume: fi(10)? * 100,
        bid2: f(11)?,
        bid2_volume: fi(12)? * 100,
        bid3: f(13)?,
        bid3_volume: fi(14)? * 100,
        bid4: f(15)?,
        bid4_volume: fi(16)? * 100,
        bid5: f(17)?,
        bid5_volume: fi(18)? * 100,
        ask1: f(19)?,
        ask1_volume: fi(20)? * 100,
        ask2: f(21)?,
        ask2_volume: fi(22)? * 100,
        ask3: f(23)?,
        ask3_volume: fi(24)? * 100,
        ask4: f(25)?,
        ask4_volume: fi(26)? * 100,
        ask5: f(27)?,
        ask5_volume: fi(28)? * 100,
        recent_ticks: fields[29].to_string(),
        datetime: fields[30].to_string(),
        change: f(31)?,
        change_pct: f(32)?,
        high: f(33)?,
        low: f(34)?,
        price_volume_amount: fields[35].to_string(),
        deal_volume: f(36)? * 100.0,
        turnover_amount: f(37)? * 10000.0,
        turnover: fs(38),
        pe: fs(39),
        unknown: fields[40].to_string(),
        high_2: fs(41),
        low_2: fs(42),
        amplitude: fs(43),
        float_market_cap: fs(44),
        total_market_cap: fs(45),
        pb: fs(46),
        limit_up: f(47)?,
        limit_down: f(48)?,
        volume_ratio: fs(49),
        order_diff: fs(50),
        avg_price: fs(51),
        pe_dynamic: fs(52),
        pe_static: fs(53),
    })
}
