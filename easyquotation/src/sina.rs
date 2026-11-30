//! 新浪免费实时行情（对应 Python 版 `easyquotation/sina.py`）。
//!
//! 端点契约（详见 docs/endpoint-contract.md）：
//! - `http://hq.sinajs.cn/rn={epoch_ms}&list={sh600000,sz000001,...}`
//! - 每请求最多 800 只（max_num）并行批次
//! - 请求须带 `Referer: http://finance.sina.com.cn/`（2021 新增反爬）
//! - 响应为 GBK 编码，行格式 `var hq_str_sh600000="浦发银行,..."`；
//!   停牌/无效记录为空值（`hq_str_sz000003=""`），直接跳过（Python 版正则剔除）

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::base::gen_request_batches;
use crate::error::Result;
use crate::helpers::{bounded_collect_ok, load_stock_codes, with_market_prefix, MAX_CONCURRENCY};
use crate::http::{CharsetHint, Http};
use crate::model::SinaQuote;

pub const MAX_NUM: usize = 800;

/// 单批请求的重试次数（新浪高频请求会偶发断连）
const FETCH_ATTEMPTS: u32 = 3;

const STOCK_API: &str = "http://hq.sinajs.cn/rn={ts}&list=";
const REFERER: &str = "http://finance.sina.com.cn/";

fn epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// 新浪免费行情获取
#[derive(Debug, Clone)]
pub struct Sina {
    http: Http,
    /// 预切分的请求串（与 Python 版 `stock_list` 一致）
    batches: Vec<String>,
}

impl Sina {
    /// 用内置股票代码表构建（自动分批）
    pub fn new() -> Result<Self> {
        Self::build(
            &load_stock_codes()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        )
    }

    /// 用指定股票代码表构建
    pub fn build(codes: &[&str]) -> Result<Self> {
        let prefixed: Vec<String> = codes.iter().map(|c| with_market_prefix(c)).collect();
        Ok(Self {
            http: Http::new()?,
            batches: gen_request_batches(&prefixed, MAX_NUM),
        })
    }

    pub async fn update_code_list(&mut self, codes: &[&str]) {
        let prefixed: Vec<String> = codes.iter().map(|c| with_market_prefix(c)).collect();
        self.batches = gen_request_batches(&prefixed, MAX_NUM);
    }

    /// 全市场快照（对应 Python 版 `market_snapshot`）。
    /// `prefix=True` 时键带市场前缀（`sh600000`）。
    pub async fn market_snapshot(&self, prefix: bool) -> Result<HashMap<String, SinaQuote>> {
        self.fetch_all(&self.batches, prefix).await
    }

    /// 指定股票实时行情（对应 Python 版 `real`）。
    /// 代码可以是 `'000001'` 或 `'sh000001'`。
    pub async fn real(&self, codes: &[&str], prefix: bool) -> Result<HashMap<String, SinaQuote>> {
        let prefixed: Vec<String> = codes.iter().map(|c| with_market_prefix(c)).collect();
        let batches = gen_request_batches(&prefixed, MAX_NUM);
        self.fetch_all(&batches, prefix).await
    }

    async fn fetch_all(
        &self,
        batches: &[String],
        prefix: bool,
    ) -> Result<HashMap<String, SinaQuote>> {
        let texts = bounded_collect_ok(
            MAX_CONCURRENCY,
            batches.iter().map(|b| fetch_batch(&self.http, b)),
        )
        .await?;
        let joined: String = texts
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        Ok(parse_sina_response(&joined, prefix))
    }
}

/// 单批次行情请求（每批一个 URL）。
///
/// 带 3 次重试：新浪在高频请求下会偶发 `RemoteDisconnected`，
/// Python 版此时会直接抛异常导致整批数据丢失。
async fn fetch_batch(http: &Http, batch: &str) -> Result<String> {
    let url = STOCK_API.replace("{ts}", &epoch_ms().to_string()) + batch;
    let extra_headers: &[(&str, &str)] = &[("Referer", REFERER)];
    http.get_text_retry(&url, extra_headers, CharsetHint::Gbk, FETCH_ATTEMPTS)
        .await
}

/// 解析新浪行情文本（对应 Python 版 `format_response_data`）。
///
/// 已知偏差（有意为之，README 有说明）：
/// - 停牌/空值记录跳过（与 Python 版一致）
/// - 任何必要字段无法解析成数字时整条记录跳过（Python 版正则要求全部可匹配，
///   行为等价）
/// - Python 版对新浪结果整体去掉空格；Rust 版仅在名称字段去空格，
///   其余字段语义不变——名称含空格的场景两边一致
pub fn parse_sina_response(text: &str, prefix: bool) -> HashMap<String, SinaQuote> {
    let mut result = HashMap::with_capacity(text.len() / 128);
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("var ") else {
            continue;
        };
        let Some((raw_key, quoted)) = rest.split_once('=') else {
            continue;
        };
        let Some(code_with_prefix) = raw_key.strip_prefix("hq_str_") else {
            continue;
        };
        if quoted.is_empty() {
            continue;
        }
        let payload = quoted.trim().trim_matches(['"', ';']);
        if payload.is_empty() {
            continue;
        }
        let fields: Vec<&str> = payload.split(',').collect();
        if fields.len() < 32 {
            continue;
        }
        // 名称去空格：Python 版整体去空格后正则强制名称无空白
        let name = fields[0].replace(' ', "");
        let Ok(parsed) = parse_fields(&name, &fields) else {
            continue;
        };
        let code = if prefix {
            code_with_prefix.to_string()
        } else {
            code_with_prefix.chars().skip(2).collect::<String>()
        };
        result.insert(code.clone(), SinaQuote { code, ..parsed });
    }
    result
}

fn parse_fields(name: &str, fields: &[&str]) -> std::result::Result<SinaQuote, ()> {
    let f = |i: usize| fields[i].parse::<f64>().map_err(|_| ());
    let fi = |i: usize| fields[i].parse::<i64>().map_err(|_| ());
    Ok(SinaQuote {
        code: String::new(),
        name: name.to_string(),
        open: f(1)?,
        close: f(2)?,
        now: f(3)?,
        high: f(4)?,
        low: f(5)?,
        buy: f(6)?,
        sell: f(7)?,
        turnover: fi(8)?,
        volume: f(9)?,
        bid1_volume: fi(10)?,
        bid1: f(11)?,
        bid2_volume: fi(12)?,
        bid2: f(13)?,
        bid3_volume: fi(14)?,
        bid3: f(15)?,
        bid4_volume: fi(16)?,
        bid4: f(17)?,
        bid5_volume: fi(18)?,
        bid5: f(19)?,
        ask1_volume: fi(20)?,
        ask1: f(21)?,
        ask2_volume: fi(22)?,
        ask2: f(23)?,
        ask3_volume: fi(24)?,
        ask3: f(25)?,
        ask4_volume: fi(26)?,
        ask4: f(27)?,
        ask5_volume: fi(28)?,
        ask5: f(29)?,
        date: fields[30].to_string(),
        time: fields[31].to_string(),
    })
}

impl std::fmt::Display for SinaQuote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {}", self.code, self.name, self.now)
    }
}
