//! 集思录免费/登录数据（对应 Python 版 `easyquotation/jsl.py`）。
//!
//! 端点契约（JSON 返回 jqGrid 风格 `{rows: [{id, cell: {...}}, ...]}`）：
//! - ETF 指数：`https://www.jisilu.cn/data/etf/etf_list/?___jsl=LST___t={ctime}&rp=25&page=1`
//! - QDII：`https://www.jisilu.cn/data/qdii/qdii_list/?___t={ctime}`
//! - 可转债：`https://www.jisilu.cn/data/cbnew/cb_list/?___t={ctime}`（部分数据需登录）
//!
//! Python 版的黄金/货币 ETF（`etf.php?qtype=pmetf`、`money_fund/list`）本身
//! 就是留坑未实现的接口，本移植暂不包含。

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::error::Result;
use crate::helpers::percentage_to_float;
use crate::http::{CharsetHint, Http};

const JSL_LOGIN_URL: &str = "https://www.jisilu.cn/account/ajax/login_process/";
const ETF_INDEX_URL: &str =
    "https://www.jisilu.cn/data/etf/etf_list/?___jsl=LST___t={ctime}&rp=25&page=1";
const QDII_URL: &str = "https://www.jisilu.cn/data/qdii/qdii_list/?___t={ctime}";
const CB_URL: &str = "https://www.jisilu.cn/data/cbnew/cb_list/?___t={ctime}";
const JSL_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 6.1; WOW64; Trident/7.0; rv:11.0) like Gecko";

/// 集思录数据抓取
#[derive(Debug, Clone)]
pub struct Jsl {
    http: Http,
    cookie: Option<String>,
}

impl Jsl {
    /// 集思录登录接口地址（Cookie 建议从已登录的浏览器获取）
    pub const LOGIN_URL: &'static str = JSL_LOGIN_URL;

    pub fn new() -> Result<Self> {
        Ok(Self {
            http: Http::new()?,
            cookie: None,
        })
    }

    pub fn with_cookie(cookie: impl Into<String>) -> Result<Self> {
        Ok(Self {
            http: Http::new()?,
            cookie: Some(cookie.into()),
        })
    }

    pub fn set_cookie(&mut self, cookie: impl Into<String>) {
        self.cookie = Some(cookie.into());
    }

    /// 指数 ETF 数据；`min_volume` 单位为万元。
    ///
    /// `min_discount` / `max_discount` 传小数比例（如 `0.5` 表示 0.5%）；
    /// 对应 Python 版三种入参形式（"12.3%" / "12.3" / 0.123）的归一化结果。
    pub async fn etf_index(
        &self,
        index_id: &str,
        min_volume: f64,
        min_discount: Option<f64>,
        max_discount: Option<f64>,
    ) -> Result<HashMap<String, Value>> {
        let url = ETF_INDEX_URL.replace("{ctime}", &epoch_secs().to_string());
        // etf index 以 cell["fund_id"] 为键（对应 formatetfindexjson）
        let data = self.get_grid_cells(GridKey::CellFundId, &url).await?;

        let mut filtered = HashMap::new();
        for (fund_id, cell) in data {
            if !index_id.is_empty() && cell["index_id"].as_str() != Some(index_id) {
                continue;
            }
            if min_volume > 0.0 && cell_f(&cell, "volume") < min_volume {
                continue;
            }
            if let Some(min) = min_discount {
                if cell_f(&cell, "discount_rt") < min {
                    continue;
                }
            }
            if let Some(max) = max_discount {
                if cell_f(&cell, "discount_rt") > max {
                    continue;
                }
            }
            filtered.insert(fund_id, cell);
        }
        Ok(filtered)
    }

    /// QDII 数据（自动剔除 `notes == "估值有问题"` 的行）；`min_volume` 万元。
    pub async fn qdii(&self, min_volume: f64) -> Result<HashMap<String, Value>> {
        let url = QDII_URL.replace("{ctime}", &epoch_secs().to_string());
        let data = self.get_grid_cells(GridKey::RowId, &url).await?;

        let mut filtered = HashMap::new();
        for (id, cell) in data {
            if cell["notes"].as_str() == Some("估值有问题") {
                continue;
            }
            // 对应 Python 版：`float(volume) > min_volume` 才保留
            if min_volume > 0.0 && cell_f(&cell, "volume") <= min_volume {
                continue;
            }
            filtered.insert(id, cell);
        }
        Ok(filtered)
    }

    /// 可转债数据（建议带登录 Cookie）；`min_volume` 单位为万元。
    pub async fn cb(&self, min_volume: f64) -> Result<HashMap<String, Value>> {
        let url = CB_URL.replace("{ctime}", &epoch_secs().to_string());
        let data = self.get_grid_cells(GridKey::RowId, &url).await?;

        let mut filtered = HashMap::new();
        for (id, cell) in data {
            if min_volume > 0.0 && cell_f(&cell, "volume") < min_volume {
                continue;
            }
            filtered.insert(id, cell);
        }
        Ok(filtered)
    }

    async fn get_grid_cells(&self, key: GridKey, url: &str) -> Result<HashMap<String, Value>> {
        let data = self.get_json(url).await?;
        let mut result = HashMap::new();
        if let Some(rows) = data["rows"].as_array() {
            for row in rows {
                let Some(cell) = row.get("cell").cloned() else {
                    continue;
                };
                let key_value = match key {
                    GridKey::CellFundId => cell["fund_id"].as_str().map(String::from),
                    GridKey::RowId => row["id"].as_str().map(String::from),
                };
                let Some(key_value) = key_value else { continue };
                result.insert(key_value, cell);
            }
        }
        Ok(result)
    }

    async fn get_json(&self, url: &str) -> Result<Value> {
        let mut owned_headers: Vec<(String, String)> =
            vec![("User-Agent".to_string(), JSL_USER_AGENT.to_string())];
        if let Some(cookie) = self.cookie.clone() {
            owned_headers.push(("Cookie".to_string(), cookie));
        }
        let slice: Vec<(&str, &str)> = owned_headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let text = self.http.get_text(url, &slice, CharsetHint::Utf8).await?;
        Ok(serde_json::from_str(&text)?)
    }
}

#[derive(Debug, Clone, Copy)]
enum GridKey {
    /// ETF 指数列表：键取 cell["fund_id"]（formatetfindexjson）
    CellFundId,
    /// QDII / 可转债列表：键取 row["id"]（formatjisilujson）
    RowId,
}

fn epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 兼容集思录 cell 字段可能是字符串数字或纯数字两种形态
fn cell_f(cell: &Value, key: &str) -> f64 {
    match cell.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => {
            let t = s.trim();
            if let Ok(v) = t.parse::<f64>() {
                v
            } else {
                percentage_to_float(t)
            }
        }
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_strings() {
        assert!((percentage_to_float("-1.2%") - -0.012).abs() < 1e-9);
    }
}
