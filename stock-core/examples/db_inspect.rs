//! 只读检查一个股票数据库（用于和 Python 版对比、或排查现有库）。
//!
//! ```sh
//! cargo run -p stock-core --example db_inspect -- --db "C:\...\stocks.db" --codes sh600000,sz000001
//! ```
//!
//! 输出 JSON：`{count, market_counts, records}`

use serde_json::{json, Value};
use stock_core::StockStore;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut db = String::new();
    let mut codes: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--db" => db = args.next().unwrap_or_default(),
            "--codes" => {
                codes = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            }
            _ => {}
        }
    }

    let store = StockStore::open_read_only(&db)?;
    let count = store.count()?;

    let mut market_counts = serde_json::Map::new();
    for mt in ["A", "INDEX", "HK"] {
        market_counts.insert(mt.to_string(), json!(store.by_market_type(mt)?.len()));
    }

    let mut records = Vec::new();
    for code in &codes {
        let rec = match store.get_by_code(code)? {
            Some(r) => json!({
                "code": r.code, "name": r.name,
                "pinyin": r.pinyin, "abbr": r.abbr, "market_type": r.market_type
            }),
            None => Value::Null,
        };
        records.push(json!({ "code": code, "record": rec }));
    }

    println!(
        "{}",
        serde_json::to_string(&json!({
            "count": count,
            "market_counts": market_counts,
            "records": records,
        }))?
    );
    Ok(())
}
