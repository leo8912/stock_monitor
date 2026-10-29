//! 数据获取与行模型（GUI 与 `--once` 共用）。

use std::collections::HashMap;
use std::time::Instant;

use easyquotation::{HkStockClient, Tencent};
use stock_core::{calc, seal_info, SealInputs, SealKind};

/// 表格里的一行
#[derive(Debug, Clone)]
pub struct Row {
    /// 带市场前缀的完整代码（`sh600000` / `hk00700`）
    pub code: String,
    /// 纯代码（`600000`）
    pub pure_code: String,
    pub name: String,

    /// 涨跌幅（%），用于排序/筛选
    pub change_pct: f64,
    pub price_text: String,
    pub change_text: String,
    /// 涨跌颜色（hex，来自 stock-core，与 Python 版 UI 常量一致）
    pub color: &'static str,

    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    /// 成交量（手）
    pub volume_hand: f64,

    /// 封单显示（`"2k"` / `""`）
    pub seal: String,
    pub seal_kind: Option<SealKind>,

    /// 暗盘主力净流入（万元）
    pub dark_wan: Option<f64>,
}

/// 一次刷新的结果
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    pub elapsed_ms: u64,
    pub errors: Vec<String>,
}

/// 把用户输入规范成带市场前缀的代码
pub fn normalize_code(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("hk") {
        let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 5 {
            return None;
        }
        return Some(format!("hk{:0>5}", digits));
    }
    let digits: String = s
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    if digits.len() != 6 {
        return None;
    }
    Some(easyquotation::helpers::with_market_prefix(&digits))
}

/// 拉取一批行情（A 股/指数走腾讯通道，港股走腾讯 utf8 通道）
///
/// 说明：原型统一用腾讯通道处理个股与指数——腾讯对指数原生支持，
/// 而新浪通道里 `sh000001`/`sz000001` 纯代码相同，容易在展示层混淆。
pub async fn fetch(codes: &[String], dark: &HashMap<String, f64>) -> Snapshot {
    let started = Instant::now();
    let mut snapshot = Snapshot::default();

    let mut a_codes: Vec<String> = Vec::new();
    let mut hk_codes: Vec<String> = Vec::new();
    for c in codes {
        if c.starts_with("hk") {
            hk_codes.push(c.clone());
        } else {
            a_codes.push(c.clone());
        }
    }

    let mut a_quotes: HashMap<String, easyquotation::TencentQuote> = HashMap::new();
    if !a_codes.is_empty() {
        let refs: Vec<&str> = a_codes.iter().map(String::as_str).collect();
        match Tencent::new() {
            Ok(client) => match client.real(&refs, true).await {
                Ok(map) => a_quotes = map,
                Err(e) => snapshot.errors.push(format!("A股/指数: {e}")),
            },
            Err(e) => snapshot.errors.push(format!("A股/指数客户端: {e}")),
        }
    }

    let mut hk_quotes: HashMap<String, easyquotation::HkQuote> = HashMap::new();
    if !hk_codes.is_empty() {
        let bare: Vec<String> = hk_codes
            .iter()
            .map(|c| c.trim_start_matches("hk").to_string())
            .collect();
        let refs: Vec<&str> = bare.iter().map(String::as_str).collect();
        match HkStockClient::new() {
            Ok(client) => match client.real(&refs, false).await {
                Ok(map) => hk_quotes = map,
                Err(e) => snapshot.errors.push(format!("港股: {e}")),
            },
            Err(e) => snapshot.errors.push(format!("港股客户端: {e}")),
        }
    }

    for code in codes {
        let pure = code
            .trim_start_matches("sh")
            .trim_start_matches("sz")
            .trim_start_matches("hk")
            .to_string();
        let dark_wan = dark.get(&pure).copied();

        if code.starts_with("hk") {
            if let Some(q) = hk_quotes.get(&pure) {
                let info = calc::price_info(Some(q.price), Some(q.last_price));
                let (price_text, change_text, color) = match info {
                    Some(p) => (p.price, p.change, p.color),
                    None => ("--".to_string(), "--".to_string(), calc::colors::NEUTRAL),
                };
                snapshot.rows.push(Row {
                    code: code.clone(),
                    pure_code: pure,
                    name: calc::display_name(code, Some(&q.name)),
                    change_pct: calc::change_percent(q.price, q.last_price),
                    price_text,
                    change_text,
                    color,
                    open: q.open_price,
                    close: q.last_price,
                    high: q.high,
                    low: q.low,
                    // 港股成交量单位是「股」
                    volume_hand: q.amount / 100.0,
                    seal: String::new(),
                    seal_kind: None,
                    dark_wan,
                });
            }
        } else if let Some(q) = a_quotes.get(code) {
            let info = calc::price_info(Some(q.now), Some(q.close));
            let (price_text, change_text, color) = match info {
                Some(p) => (p.price, p.change, p.color),
                None => ("--".to_string(), "--".to_string(), calc::colors::NEUTRAL),
            };
            let (seal, seal_kind) = seal_info(&SealInputs {
                now: q.now,
                high: q.high,
                low: q.low,
                bid1: q.bid1,
                ask1: q.ask1,
                bid1_volume: q.bid1_volume as f64,
                ask1_volume: q.ask1_volume as f64,
            });
            snapshot.rows.push(Row {
                code: code.clone(),
                pure_code: pure,
                name: calc::corrected_name(code, &calc::display_name(code, Some(&q.name))),
                change_pct: q.change_pct,
                price_text,
                change_text,
                color,
                open: q.open,
                close: q.close,
                high: q.high,
                low: q.low,
                // 腾讯 deal_volume 单位是「股」（= 手 × 100）
                volume_hand: q.deal_volume / 100.0,
                seal,
                seal_kind,
                dark_wan,
            });
        }
    }

    snapshot.elapsed_ms = started.elapsed().as_millis() as u64;
    snapshot
}

/// 取最近一个**有数据**的交易日暗盘索引（当天盘中可能还没生成）
pub async fn fetch_dark_index() -> (HashMap<String, f64>, Option<String>) {
    let Ok(em) = easyquotation::Eastmoney::new() else {
        return (HashMap::new(), None);
    };
    for date in stock_core::recent_trade_dates_now(5) {
        match em.dark_trade_index(Some(&date)).await {
            Ok(map) if !map.is_empty() => return (map, Some(date)),
            _ => continue,
        }
    }
    (HashMap::new(), None)
}
