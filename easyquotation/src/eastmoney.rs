//! 东方财富数据通道（**扩展源**，非 easyquotation 原生能力）。
//!
//! 本模块收录 stock_monitor 迁移所需的东方财富 HTTPS 接口；
//! 首个成员是「暗盘资金」（darktrade）。
//!
//! ## 暗盘资金端点契约（来自 stock_monitor/services/dark_trade/service.py）
//!
//! - URL：`https://quotederivates.eastmoney.com/datacenter/darktrade`
//! - 请求头：`Referer: https://emrnweb.eastmoney.com/`，
//!   UA 用 Windows Chrome 形态
//! - 查询参数：`version=100, cver=100, date=YYYYMMDD, StartPage=1&NumPerPage=100,
//!   sortflag=6(按主力流入), desc=1, market=&datetype=`
//! - 分页：每页 100 条；返回 `data` 数组为空或不足 100 条时停止；上限 60 页
//! - 记录字段（字符串键的 JSON）：键 `"4"` = 股票代码、
//!   键 `"6"` = 主力净流入原始值（除以 10000 = 万元，同 Python 版语义）；
//!   其余字段原样保留在 `extra`

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::error::Result;
use crate::http::{CharsetHint, Http};

const DARKTRADE_URL: &str = "https://quotederivates.eastmoney.com/datacenter/darktrade";
const REFERER: &str = "https://emrnweb.eastmoney.com/";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36";

const PAGE_SIZE: usize = 100;
const MAX_PAGES: u32 = 60;
const FIELD_CODE: &str = "4";
const FIELD_MAIN_NET_INFLOW: &str = "6";

// ── 明盘行情（push2 / clist）─────────────────────────────────────────────
const CLIST_URL: &str = "https://push2.eastmoney.com/api/qt/clist/get";
const QUOTE_REFERER: &str = "https://quote.eastmoney.com/";
/// 东财大盘接口的固定 ut 令牌（公开常量，Python 版同样硬编码）
const CLIST_UT: &str = "bd1d9ddb04089700cf9c27f6f7426281";
/// 每页条数：东财当前对 `pz` 参数强制上限为 100（实测 pz=1000 仍只返回 100），
/// 故按 100 翻页。注意：stock_monitor 依赖 `pz=1000` 判断翻页终止条件，
/// 在当前接口行为下每市场只能取到 100 只，属于既有缺陷。
const CLIST_PAGE_SIZE: usize = 100;
/// 分页请求的重试次数（东财偶尔会截断连接）
const CLIST_ATTEMPTS: u32 = 3;
/// 市场分组：沪市主板+科创板；深市主板+创业板+北交所
const CLIST_MARKETS: [&str; 2] = ["m:1+t:2,m:1+t:23", "m:0+t:6,m:0+t:80,m:0+t:81"];

/// 暗盘资金记录（typed：仅提炼两端用到的字段；其余整体保留）
#[derive(Debug, Clone, PartialEq)]
pub struct DarkTradeRecord {
    /// 股票代码（键 `"4"`）
    pub code: String,
    /// 主力净流入原始值（键 `"6"`；`/10000` = 万元，与 Python 版
    /// `build_net_flow_index` 语义一致）
    pub main_net_inflow_raw: f64,
    /// 原始整条记录（含 `"4"`/`"6"` 原样）
    pub extra: Map<String, Value>,
}

impl DarkTradeRecord {
    /// 主力净流入（万元），对应 Python 版 net_flow_wan
    pub fn net_flow_wan(&self) -> f64 {
        self.main_net_inflow_raw / 10000.0
    }
}

/// 东方财富通道
#[derive(Debug, Clone)]
pub struct Eastmoney {
    http: Http,
}

/// 全市场明盘行情单条（东财 `clist` 通道，对应 stock_monitor
/// `fetch_market_quotes_all`）。
#[derive(Debug, Clone, PartialEq)]
pub struct MarketQuote {
    /// 6 位代码（`f12`）
    pub code: String,
    /// 名称（`f14`）
    pub name: String,
    /// 最新价（`f2`），停牌时为 0
    pub price: f64,
    /// 涨跌幅 %（`f3`）
    pub change_pct: f64,
    /// 成交量（`f5`，单位：手）
    pub volume: f64,
    /// 成交额（`f6`，单位：元）
    pub amount: f64,
}

impl Eastmoney {
    pub fn new() -> Result<Self> {
        Ok(Self { http: Http::new()? })
    }

    /// 抓取全市场暗盘数据（对应 Python 版 `fetch_all_dark_trade`）。
    ///
    /// `date` 格式 `YYYYMMDD`；不传则用本地当天（按北京时间，注释见
    /// `today_ymd_cn`）。返回顺序与分页顺序一致。
    pub async fn dark_trades(&self, date: Option<&str>) -> Result<Vec<DarkTradeRecord>> {
        let date = date.map(String::from).unwrap_or_else(today_ymd_cn);
        let mut all = Vec::new();
        let mut page: u32 = 1;
        loop {
            let url = format!(
                "{DARKTRADE_URL}?version=100&cver=100&date={date}&StartPage={page}\
                 &NumPerPage={PAGE_SIZE}&sortflag=6&desc=1&market=&datetype="
            );
            let text = self
                .http
                .get_text_retry(
                    &url,
                    &[("Referer", REFERER), ("User-Agent", USER_AGENT)],
                    CharsetHint::Utf8,
                    CLIST_ATTEMPTS,
                )
                .await?;
            let v: Value = serde_json::from_str(&text)?;
            let Some(records) = v.get("data").and_then(Value::as_array) else {
                break;
            };
            if records.is_empty() {
                break;
            }
            all.extend(records.iter().filter_map(dark_trade_from_record));
            if records.len() < PAGE_SIZE || page >= MAX_PAGES {
                break;
            }
            page += 1;
        }
        Ok(all)
    }

    /// 便捷接口：一次调用得到 `{代码: 主力净流入(万元)}` 索引
    /// （对应 Python 版 `build_net_flow_index`）。
    pub async fn dark_trade_index(&self, date: Option<&str>) -> Result<HashMap<String, f64>> {
        Ok(self
            .dark_trades(date)
            .await?
            .into_iter()
            .map(|r| (r.code.clone(), r.net_flow_wan()))
            .collect())
    }

    /// 全市场明盘行情（对应 stock_monitor `fetch_market_quotes_all`）。
    ///
    /// 分沪深两个市场分组，每页 100 条翻页（东财强制上限），
    /// 直到该市场拿满 `data.total` 或返回空页。
    /// 返回 `{6位代码: MarketQuote}`。停牌股可能 `price = 0`。
    pub async fn market_quotes(&self) -> Result<HashMap<String, MarketQuote>> {
        let mut result = HashMap::with_capacity(6000);
        for fs in CLIST_MARKETS {
            let mut page: usize = 1;
            let mut fetched_for_market: usize = 0;
            loop {
                let url = format!(
                    "{CLIST_URL}?pn={page}&pz={CLIST_PAGE_SIZE}&po=1&np=1&ut={CLIST_UT}\
                     &fltt=2&invt=2&fid=f3&fs={fs}&fields=f12,f14,f2,f3,f5,f6"
                );
                let text = self
                    .http
                    .get_text_retry(
                        &url,
                        &[("Referer", QUOTE_REFERER), ("User-Agent", USER_AGENT)],
                        CharsetHint::Utf8,
                        CLIST_ATTEMPTS,
                    )
                    .await?;
                let v: Value = serde_json::from_str(&text)?;
                let data = &v["data"];
                let total = data["total"].as_u64().unwrap_or(0) as usize;
                let Some(diff) = data["diff"].as_array() else {
                    break;
                };
                if diff.is_empty() {
                    break;
                }
                for item in diff {
                    if let Some(q) = market_quote_from_item(item) {
                        result.insert(q.code.clone(), q);
                    }
                }
                fetched_for_market += diff.len();
                if fetched_for_market >= total || diff.len() < CLIST_PAGE_SIZE {
                    break;
                }
                page += 1;
                if page > 200 {
                    // 保险丝：单市场理论不超过 2 万条
                    break;
                }
            }
        }
        Ok(result)
    }
}

fn market_quote_from_item(item: &Value) -> Option<MarketQuote> {
    let code = item["f12"].as_str()?.trim().to_string();
    if code.is_empty() {
        return None;
    }
    Some(MarketQuote {
        code,
        name: item["f14"].as_str().unwrap_or("").to_string(),
        price: em_num(&item["f2"]),
        change_pct: em_num(&item["f3"]),
        volume: em_num(&item["f5"]),
        amount: em_num(&item["f6"]),
    })
}

/// 东财数值字段可能是数字，也可能是 `"-"`（停牌/无数据）或数字字符串
fn em_num(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `{代码: 记录}` 的轻量去重封装（同代码多条时**保留末条**，
/// 与 Python 版 `dict[code] = record` 的后写覆盖语义一致）
pub fn dark_trade_records_index(records: Vec<DarkTradeRecord>) -> HashMap<String, DarkTradeRecord> {
    records.into_iter().map(|r| (r.code.clone(), r)).collect()
}

fn dark_trade_from_record(v: &Value) -> Option<DarkTradeRecord> {
    let obj = v.as_object()?;
    let code = obj.get(FIELD_CODE)?.as_str()?.trim().to_string();
    if code.is_empty() {
        return None;
    }
    let inflow = match obj.get(FIELD_MAIN_NET_INFLOW) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    };
    Some(DarkTradeRecord {
        code,
        main_net_inflow_raw: inflow,
        extra: obj.clone(),
    })
}

/// 按 UTC+8（A股墙内时钟）计算当天 `YYYYMMDD`。
///
/// 无时区库时用固定 +8 偏移：桌面端行情工具的用户都在国内，此近似足够；
/// 若需要严格本地时区，可在调用方直接传 `date`。
pub fn today_ymd_cn() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 16:00 UTC = 次日 00:00（北京时间）
    let bump: i64 = if secs % 86_400 >= 57_600 { 1 } else { 0 };
    let days = (secs / 86_400) as i64 + bump;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    // Howard Hinnant civil_from_days
    let far = z + 719_468;
    let era = far / 146_097;
    let doe = far - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_epoch() {
        // 2026-10-28（UTC+8 附近）→ 20676 天?
        // 已知：1970-01-01 → days=0；2024-01-01 → 19723 天
        let (y, m, d) = civil_from_days(19_723);
        assert_eq!((y, m, d), (2024, 1, 1));
    }

    #[test]
    fn record_parse() {
        let raw: Value = serde_json::json!({
            "1": " Joy", "4": "01810", "6": 123456.0, "9": "12:00"
        });
        let rec = dark_trade_from_record(&raw).expect("可解析");
        assert_eq!(rec.code, "01810");
        assert_eq!(rec.net_flow_wan(), 12.3456);
        assert_eq!(rec.extra.len(), 4);
    }

    #[test]
    fn record_skips_empty_code() {
        let raw: Value = serde_json::json!({"4": "", "6": 1.0});
        assert!(dark_trade_from_record(&raw).is_none());
    }

    #[test]
    fn record_index_keeps_last_duplicate() {
        let first =
            dark_trade_from_record(&serde_json::json!({"4": "600519", "6": 10000.0})).unwrap();
        let last =
            dark_trade_from_record(&serde_json::json!({"4": "600519", "6": 20000.0})).unwrap();
        let idx = dark_trade_records_index(vec![first, last.clone()]);
        assert_eq!(idx.len(), 1);
        assert_eq!(idx.get("600519"), Some(&last));
    }
}
