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

    // 与 stock_monitor 主窗口一致：无边框 + 置顶 + 半透明
    let (w, h) = model::window_size(codes.len().max(1), false);
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([w, h])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            // 必须允许 resize：DPI 变化后需要用 InnerSize 校正窗口物理尺寸
            // （设成 false 时 winit 会忽略程序的尺寸请求，窗口会停留在初始大小）
            .with_resizable(true)
            .with_title("A股行情监控"),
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

    // 与主窗口一致的列：名称 / 价格 / 涨跌幅 / (封单) / 暗盘流
    let header = if snapshot.has_seal {
        format!(
            "{:<12}{:>10}{:>10}{:>10}{:>12}",
            "名称", "价格", "涨跌幅", "封单", "暗盘流"
        )
    } else {
        format!(
            "{:<12}{:>10}{:>10}{:>12}",
            "名称", "价格", "涨跌幅", "暗盘流"
        )
    };
    println!("{header}");
    for row in &snapshot.rows {
        let name = row.name_text.trim();
        if snapshot.has_seal {
            println!(
                "{:<12}{:>10}{:>10}{:>10}{:>12}",
                name,
                row.price_text,
                row.change_text,
                row.seal_text.trim(),
                row.dark_text.trim()
            );
        } else {
            println!(
                "{:<12}{:>10}{:>10}{:>12}",
                name,
                row.price_text,
                row.change_text,
                row.dark_text.trim()
            );
        }
    }
    let b = snapshot.breadth;
    println!(
        "\n{} 只 · 耗时 {} ms · 暗盘日期 {} · 暗盘 {} 条",
        snapshot.rows.len(),
        snapshot.elapsed_ms,
        dark_date.as_deref().unwrap_or("未取到"),
        dark.len()
    );
    if b.total > 0 {
        println!(
            "涨跌家数：上涨 {} / 平盘 {} / 下跌 {} / 总计 {}",
            b.up, b.flat, b.down, b.total
        );
    }
    for e in &snapshot.errors {
        eprintln!("[错误] {e}");
    }
    if snapshot.rows.is_empty() {
        return Err("没有取到任何行情".into());
    }
    Ok(())
}
