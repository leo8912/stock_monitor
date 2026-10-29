//! 供对拍脚本使用的实盘导出工具。
//!
//! 用法：
//! ```sh
//! cargo run --release --example dump -- --source sina --codes 600000,000001,600519
//! cargo run --release --example dump -- --source tencent --codes sh000001,sz399001
//! cargo run --release --example dump -- --source hkquote --codes 00700,00388
//! ```
//!
//! 输出为 JSON Lines（每行一个 UnifiedQuote），供 scripts/parity.py
//! 与 Python 版 easyquotation 结果比对。

use std::collections::BTreeMap;

use easyquotation::{Quote, Sina, SourceKind};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut source = "sina".to_string();
    let mut codes = vec!["600000".to_string()];
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--source" => source = args.next().unwrap_or_else(|| "sina".into()),
            "--codes" => {
                codes = args
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(String::from)
                    .filter(|s| !s.is_empty())
                    .collect()
            }
            _ => {}
        }
    }
    let code_refs: Vec<&str> = codes.iter().map(String::as_str).collect();

    let quotes: BTreeMap<String, Quote> = match source.to_lowercase().as_str() {
        "sina" => {
            let inner = Sina::build(&code_refs)?;
            inner
                .real(&code_refs, false)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()
        }
        "tencent" | "qq" => {
            let qt = easyquotation::use_source("tencent")?;
            let tencent = match qt {
                easyquotation::Quotation::Tencent(t) => t,
                _ => unreachable!(),
            };
            tencent
                .real(&code_refs, false)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()
        }
        "hkquote" | "hk" => {
            let hk = easyquotation::HkStockClient::new()?;
            hk.real(&code_refs, false)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()
        }
        other => {
            let kinds = [SourceKind::Sina, SourceKind::Tencent, SourceKind::HkQuote];
            eprintln!("未知 source: {other}；支持 sina / tencent / hkquote（详细源见 {kinds:?}）");
            std::process::exit(2);
        }
    };

    for q in quotes.values() {
        let record = q.to_record();
        println!("{}", serde_json::to_string(&record)?);
    }
    Ok(())
}
