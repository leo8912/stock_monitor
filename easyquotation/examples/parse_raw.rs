//! 解析已落盘的原始响应文件（确定性对拍用，不访问网络）。
//!
//! 配合 scripts/capture_raw.py + scripts/parity_offline.py 使用：
//! 同一份原始字节分别交给 Python 版与 Rust 版解析器，逐字段比对，
//! 可完全排除「两次抓取之间的行情跳动」干扰。
//!
//! 用法：
//! ```sh
//! cargo run --release --example parse_raw -- --source sina --file out/raw_sina.txt
//! cargo run --release --example parse_raw -- --source hkquote --file out/raw_hk.txt
//! ```

use easyquotation::{
    hkquote::parse_hk_response, sina::parse_sina_response, tencent::parse_tencent_response, Quote,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut source = "sina".to_string();
    let mut file = "out/raw_sina.txt".to_string();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--source" => source = args.next().unwrap_or_else(|| "sina".into()),
            "--file" => file = args.next().unwrap_or_default(),
            _ => {}
        }
    }

    let text = std::fs::read_to_string(&file)?;
    let quotes: Vec<Quote> = match source.to_lowercase().as_str() {
        "sina" => parse_sina_response(&text, false)
            .into_values()
            .map(|q| Quote::from(&q))
            .collect(),
        "hkquote" | "hk" => parse_hk_response(&text, false)
            .into_values()
            .map(|q| Quote::from(&q))
            .collect(),
        "tencent" | "qq" => parse_tencent_response(&text, false)
            .into_values()
            .map(|q| Quote::from(&q))
            .collect(),
        other => {
            eprintln!("未知 source: {other}（支持 sina / hkquote / tencent）");
            std::process::exit(2);
        }
    };

    let mut sorted = quotes;
    sorted.sort_by(|a, b| a.code.cmp(&b.code));
    for q in &sorted {
        println!("{}", serde_json::to_string(&q.to_record())?);
    }
    Ok(())
}
