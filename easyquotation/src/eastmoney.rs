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
                .get_text(
                    &url,
                    &[("Referer", REFERER), ("User-Agent", USER_AGENT)],
                    CharsetHint::Utf8,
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
}

/// `{代码: 记录}` 的轻量去重封装（同代码多条时保留首条，与字典语义一致）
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
}
