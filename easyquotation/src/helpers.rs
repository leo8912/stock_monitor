//! 与 Python 版 helpers.py 对应的工具函数。

use std::future::Future;
use std::sync::OnceLock;

use futures::stream::{self, StreamExt};
use serde_json::Value;

use crate::error::Result;
use crate::http::{CharsetHint, Http};

/// 并发请求上限：避免无界并发打爆连接池与目标服务
pub const MAX_CONCURRENCY: usize = 8;

/// 有界并发执行异步任务：最多 `limit` 个同时运行。
///
/// 与 `try_join_all` 不同，单个失败不会丢弃全部结果：成功项全部保留，
/// 失败项逐条记录到 stderr；仅当全部失败时才返回第一个错误。
pub async fn bounded_collect_ok<T, E, F>(
    limit: usize,
    tasks: impl IntoIterator<Item = F>,
) -> Result<Vec<T>, E>
where
    F: Future<Output = std::result::Result<T, E>>,
    E: std::fmt::Display,
{
    let mut stream = stream::iter(tasks).buffer_unordered(limit);
    let mut ok = Vec::new();
    let mut first_err: Option<E> = None;
    while let Some(res) = stream.next().await {
        match res {
            Ok(v) => ok.push(v),
            Err(e) => {
                eprintln!("[easyquotation] 单项请求失败：{e}");
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if ok.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    Ok(ok)
}

/// 内置股票代码表（副本自 easyquotation/stock_codes.conf）
const STOCK_CODES_JSON: &str = include_str!("assets/stock_codes.conf");

const STOCK_CODES_URL: &str = "https://shidenggui.com/easy/stock_codes.json";

/// 内置 A 股代码表（对应的 Python 版 `helpers.get_stock_codes()`，非实时分支）
pub fn load_stock_codes() -> &'static [String] {
    static CODES: OnceLock<Vec<String>> = OnceLock::new();
    CODES.get_or_init(|| {
        let v: Value = serde_json::from_str(STOCK_CODES_JSON).expect("内置 stock_codes.conf 损坏");
        v["stock"]
            .as_array()
            .expect("stock_codes.conf 缺少 stock 键")
            .iter()
            .filter_map(|c| c.as_str().map(String::from))
            .collect()
    })
}

/// 从远端拉取最新股票代码表（对应的 Python 版 `helpers.update_stock_codes()`）。
///
/// 返回 JSON 全文（含未经校验的任意键）；远端不可达时返回错误，
/// 由调用方决定是否继续使用内置表。
pub async fn fetch_stock_codes_remote(http: &Http) -> Result<Value> {
    let text = http
        .get_text(
            STOCK_CODES_URL,
            &[("Accept-Encoding", "gzip")],
            CharsetHint::Utf8,
        )
        .await?;
    Ok(serde_json::from_str(&text)?)
}

/// 判断股票代码所属的市场板块（对应 Python 版 `helpers.get_stock_type()`）。
///
/// - 显式前缀：`sh` / `sz` / `zz` / `bj` 直接采用
/// - 以 `43`、`83`、`87`、`92` 开头 → 北京（bj）
/// - 以 `5`、`6`、`7`、`9`、`110`、`113`、`118`、`132`、`204` 开头 → 上海（sh）
/// - 其余 → 深圳（sz）
pub fn get_stock_type(stock_code: &str) -> &'static str {
    for prefix in ["sh", "sz", "zz", "bj"] {
        if stock_code.starts_with(prefix) {
            return prefix;
        }
    }
    let bj_heads = ["43", "83", "87", "92"];
    let sh_heads = ["5", "6", "7", "9", "110", "113", "118", "132", "204"];
    if bj_heads.iter().any(|h| stock_code.starts_with(*h)) {
        return "bj";
    }
    if sh_heads.iter().any(|h| stock_code.starts_with(*h)) {
        return "sh";
    }
    "sz"
}

/// 统一补全市场前缀：`get_stock_type(code) + code[-6:]`（API 请求用）。
pub fn with_market_prefix(stock_code: &str) -> String {
    let code = stock_code.strip_suffix('\n').unwrap_or(stock_code);
    let tail: String = code
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{}{}", get_stock_type(stock_code), tail)
}

/// 把 "12.3%" / "12.3" 或 "-1.2%" / 零散空格 统一为浮点比例（供集思录折扣率使用）
pub fn percentage_to_float(per: &str) -> f64 {
    per.trim().trim_matches('%').parse::<f64>().unwrap_or(0.0) / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_type_prefixes() {
        assert_eq!(get_stock_type("sh600000"), "sh");
        assert_eq!(get_stock_type("000001"), "sz");
        assert_eq!(get_stock_type("600000"), "sh");
        assert_eq!(get_stock_type("430047"), "bj");
        assert_eq!(get_stock_type("830799"), "bj");
        assert_eq!(get_stock_type("110038"), "sh");
        assert_eq!(get_stock_type("123456"), "sz");
    }

    #[test]
    fn with_prefix_last_six() {
        assert_eq!(with_market_prefix("sh600000"), "sh600000");
        assert_eq!(with_market_prefix("000001"), "sz000001");
    }

    #[test]
    fn embedded_codes_loaded() {
        let codes = load_stock_codes();
        assert!(
            codes.len() > 5000,
            "内置代码表应包含 5500+ 只股票，实际 {}",
            codes.len()
        );
        // 6 位 = A 股个股；8 位 = 预带市场前缀的指数（如 sh000001 上证指数），
        // 与 Python 版 code[-6:] 的处理一致
        assert!(
            codes.iter().all(|c| c.len() == 6 || (c.len() == 8)),
            "代码长度异常"
        );
    }

    #[test]
    fn percent() {
        assert!((percentage_to_float("-1.2%") - -0.012).abs() < 1e-9);
        assert!((percentage_to_float("12.3") - 0.123).abs() < 1e-9);
    }

    #[tokio::test]
    async fn bounded_collect_keeps_partial_success() {
        let tasks = vec![
            std::future::ready(Ok::<_, String>("a")),
            std::future::ready(Err::<&str, String>("boom".to_string())),
            std::future::ready(Ok::<_, String>("b")),
        ];
        let got = bounded_collect_ok(2, tasks)
            .await
            .expect("部分成功应返回 Ok");
        assert_eq!(got, vec!["a", "b"]);
    }

    #[tokio::test]
    async fn bounded_collect_all_failed_returns_err() {
        let tasks = vec![std::future::ready(Err::<&str, String>("x".to_string()))];
        assert!(bounded_collect_ok(2, tasks).await.is_err());
    }
}
