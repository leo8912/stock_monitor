//! 业务计算的批量导出工具（供 `scripts/parity_calc.py` 与 stock_monitor 的
//! Python 实现做同输入对拍）。
//!
//! 从 stdin 读 JSON 数组，向 stdout 写 JSON 数组。
//!
//! 用例类型（`kind`）：
//! - `row`：完整行计算（价格/涨跌幅/颜色/封单/大单/名称）
//! - `clean`：代码清理
//! - `dates`：最近 N 个交易日
//!
//! ```sh
//! echo '[{"kind":"clean","code":"sh600519"}]' | cargo run -p stock-core --example calc_dump
//! ```

use std::io::Read;

use serde_json::{json, Value};
use stock_core::{
    calc, clean_code, dark::recent_trade_dates, format_change, format_price, price_info,
};

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let cases: Vec<Value> = serde_json::from_str(&input)?;

    let mut out = Vec::with_capacity(cases.len());
    for case in cases {
        let kind = case["kind"].as_str().unwrap_or("row");
        out.push(match kind {
            "row" => compute_row(&case),
            "clean" => json!({
                "clean": clean_code(case["code"].as_str().unwrap_or("")),
            }),
            "name" => json!({
                "name": calc::display_name(
                    case["code"].as_str().unwrap_or(""),
                    case["name"].as_str(),
                ),
            }),
            "dates" => {
                let n = case["days"].as_u64().unwrap_or(5) as usize;
                let today = chrono::NaiveDate::parse_from_str(
                    case["today"].as_str().unwrap_or("2026-10-29"),
                    "%Y-%m-%d",
                )?;
                let holidays: std::collections::HashSet<String> = case["holidays"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                json!({ "dates": recent_trade_dates(n, today, &holidays) })
            }
            other => json!({ "error": format!("unknown kind: {other}") }),
        });
    }

    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}

fn compute_row(case: &Value) -> Value {
    let code = case["code"].as_str().unwrap_or("");
    let name = calc::display_name(code, case["name"].as_str());
    let sealed = calc::seal_info(&calc::SealInputs {
        now: num(case, "now").unwrap_or(0.0),
        high: num(case, "high").unwrap_or(0.0),
        low: num(case, "low").unwrap_or(0.0),
        bid1: num(case, "bid1").unwrap_or(0.0),
        ask1: num(case, "ask1").unwrap_or(0.0),
        bid1_volume: num(case, "bid1_volume").unwrap_or(0.0),
        ask1_volume: num(case, "ask1_volume").unwrap_or(0.0),
    });
    let (seal_vol, seal_kind) = sealed;
    let lg = calc::large_order_info(
        num(case, "buy").unwrap_or(0.0),
        num(case, "sell").unwrap_or(0.0),
        num(case, "recent").unwrap_or(0.0),
    );

    match price_info(num(case, "now"), num(case, "close")) {
        Some(p) => json!({
            "name": name,
            "price": p.price,
            "change": p.change,
            "color": p.color,
            "seal_vol": seal_vol,
            "seal_type": seal_kind.map(|k| k.as_str()).unwrap_or(""),
            "large_order": lg.text,
            "recent_net": lg.recent_net,
        }),
        None => json!({
            "name": name,
            "price": "--",
            "change": "--",
            "color": calc::colors::NEUTRAL,
            "seal_vol": "",
            "seal_type": "",
            "large_order": "",
            "recent_net": 0.0,
            // 便于人工核对，附带格式化样例
            "_fmt": [format_price(0.0), format_change(0.0)],
        }),
    }
}
