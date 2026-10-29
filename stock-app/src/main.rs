//! 股票监控 GUI 原型（egui/eframe）。
//!
//! ```sh
//! cargo run -p stock-app                       # 打开窗口
//! cargo run -p stock-app -- --once             # 只取一次数据，命令行打印后退出
//! cargo run -p stock-app -- --codes 600519,hk00700
//! ```
//!
//! 设计要点（原型阶段）：
//! - 取数与渲染分离：后台线程用 tokio 拉数据，界面线程只消费通道消息
//! - 数据/计算全部来自 `easyquotation` + `stock-core`，不依赖 Python
//! - 中文字体从系统加载（egui 自带字体没有 CJK）

mod app;
mod model;

use app::StockApp;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut once = false;
    let mut codes: Option<Vec<String>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--once" => once = true,
            "--codes" => {
                let raw = args.next().unwrap_or_default();
                codes = Some(
                    raw.split(',')
                        .filter_map(model::normalize_code)
                        .collect::<Vec<_>>(),
                );
            }
            "--help" | "-h" => {
                println!("用法: stock-app [--once] [--codes 600519,hk00700]");
                return Ok(());
            }
            _ => {}
        }
    }

    let codes = codes.unwrap_or_else(app::load_watchlist);
    if codes.is_empty() {
        eprintln!("自选股为空");
        return Ok(());
    }

    if once {
        return run_once(&codes);
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 560.0])
            .with_min_inner_size([780.0, 320.0])
            .with_title("股票监控 · Rust 原型"),
        ..Default::default()
    };
    eframe::run_native(
        "stock-app",
        native_options,
        Box::new(move |cc| Ok(Box::new(StockApp::new(cc, codes)))),
    )?;
    Ok(())
}

/// 无界面取数（验证数据链路 / CI 冒烟）
fn run_once(codes: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    let (dark, dark_date) = rt.block_on(model::fetch_dark_index());
    let snapshot = rt.block_on(model::fetch(codes, &dark));

    println!(
        "{:<10} {:<12} {:>10} {:>9} {:>10} {:>10} {:>9}",
        "代码", "名称", "现价", "涨跌幅", "昨收", "成交量(万手)", "封单"
    );
    for row in &snapshot.rows {
        println!(
            "{:<10} {:<12} {:>10} {:>9} {:>10} {:>10} {:>9}",
            row.code,
            row.name,
            row.price_text,
            row.change_text,
            format!("{:.2}", row.close),
            format!("{:.1}", row.volume_hand / 10_000.0),
            if row.seal.is_empty() {
                "—".into()
            } else {
                row.seal.clone()
            },
        );
    }
    println!(
        "\n{} 只 · 耗时 {} ms · 暗盘日期 {} · 暗盘 {} 条",
        snapshot.rows.len(),
        snapshot.elapsed_ms,
        dark_date.as_deref().unwrap_or("未取到"),
        dark.len()
    );
    for e in &snapshot.errors {
        eprintln!("[错误] {e}");
    }
    if snapshot.rows.is_empty() {
        return Err("没有取到任何行情".into());
    }
    Ok(())
}
