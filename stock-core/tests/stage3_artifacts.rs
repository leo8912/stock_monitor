//! 阶段 3 离线对拍产物发射器（设计 §8.2 / §9 门禁 ⑥）。
//!
//! 读取 `scripts/gen_stage3_golden.py` 生成的 `out/stage3_golden/fixture.json`，
//! 用 `stock-core` 的**纯函数**组表并写出 Rust 侧产物到 `analysis_reports/`，
//! 供 `scripts/parity_stage3_exports.py` 用 `openpyxl` 读回逐项比对。
//!
//! 纪律：
//! - 固定输入文件、不联网、不读系统时钟；`fixture.json` 缺失时安静跳过，
//!   保证 `cargo test --workspace` 独立可跑。
//! - 只有显式设置 `STAGE3_EMIT=1` 才落盘；否则只做内存自检（无副作用）。
//! - 产物 A 真源无可逐值对拍基准（§0.4），此处只发射结构供脚本校验。

#![allow(clippy::type_complexity)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use easyquotation::{DarkTradeRecord, KlineBar, MarketQuote};
use serde_json::Value;
use stock_core::{
    build_csv_rows, build_history_rows, build_history_sheets, build_stats_sheets,
    build_webhook_payload, csv_bytes, csv_headers, csv_output_path, ensure_export_dir,
    format_dark_stats_message, history_output_path, stats_output_path, write_csv,
    write_history_xlsx, write_stats_xlsx, DarkTradeStats, IndicatorRow, MarketSummary,
    WatchlistDetail, PUSH_TITLE,
};

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn f(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn u(v: &Value, key: &str) -> usize {
    v.get(key).and_then(Value::as_u64).unwrap_or(0) as usize
}

fn string_vec(v: &Value) -> Vec<String> {
    match v.as_array() {
        Some(arr) => arr
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        None => Vec::new(),
    }
}

fn to_records(v: &Value) -> Vec<DarkTradeRecord> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .map(|r| DarkTradeRecord {
            code: s(r, "4"),
            main_net_inflow_raw: f(r, "6"),
            extra: r.as_object().cloned().unwrap_or_default(),
        })
        .collect()
}

fn to_history(v: &Value) -> Vec<(String, Vec<DarkTradeRecord>)> {
    let mut out: Vec<(String, Vec<DarkTradeRecord>)> = Vec::new();
    if let Some(obj) = v.as_object() {
        for (date, recs) in obj {
            out.push((date.clone(), to_records(recs)));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn to_quotes(v: &Value) -> HashMap<String, MarketQuote> {
    let mut out: HashMap<String, MarketQuote> = HashMap::new();
    if let Some(obj) = v.as_object() {
        for (code, q) in obj {
            out.insert(
                code.clone(),
                MarketQuote {
                    code: code.clone(),
                    name: s(q, "name"),
                    price: f(q, "close"),
                    change_pct: f(q, "pct_chg"),
                    volume: f(q, "volume"),
                    amount: f(q, "amount"),
                },
            );
        }
    }
    out
}

fn to_bars(v: &Value) -> Vec<KlineBar> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .map(|b| KlineBar {
            date: s(b, "date"),
            open: f(b, "open"),
            close: f(b, "close"),
            high: f(b, "high"),
            low: f(b, "low"),
            volume: f(b, "volume"),
            extra: Vec::new(),
        })
        .collect()
}

fn to_stats(v: &Value) -> DarkTradeStats {
    let m = &v["market_summary"];
    let mut watchlist_details: Vec<WatchlistDetail> = Vec::new();
    if let Some(arr) = v["watchlist_details"].as_array() {
        for d in arr {
            watchlist_details.push(WatchlistDetail {
                code: s(d, "code"),
                name: s(d, "name"),
                inflow_3day_wan: f(d, "inflow_3day_wan"),
                inflow_5day_count: u(d, "inflow_5day_count"),
                total_inflow_wan: f(d, "total_inflow_wan"),
            });
        }
    }
    DarkTradeStats {
        market_summary: MarketSummary {
            inflow_3day_count: u(m, "inflow_3day_count"),
            inflow_5day_gt3_count: u(m, "inflow_5day_gt3_count"),
            total_inflow_wan: f(m, "total_inflow_wan"),
        },
        watchlist_details,
        date: s(v, "date"),
    }
}

fn to_rows_by_code(fx: &Value) -> Vec<(String, String, Vec<IndicatorRow>)> {
    let mut codes: Vec<String> = fx["bars"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    codes.sort();
    codes
        .iter()
        .map(|code| {
            let name = fx["names"]
                .get(code.as_str())
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let bars = to_bars(&fx["bars"][code.as_str()]);
            let rows = build_history_rows(&bars, code, &name);
            (code.clone(), name, rows)
        })
        .collect()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

#[test]
fn emit_stage3_artifacts_from_fixture() {
    let root = workspace_root();
    let fixture_path = root.join("out/stage3_golden/fixture.json");
    if !fixture_path.exists() {
        eprintln!("[SKIP] 未找到 {fixture_path:?}，跳过产物发射（离线单测独立可跑）");
        return;
    }
    let text = std::fs::read_to_string(&fixture_path).expect("fixture.json 可读");
    let fx: Value = serde_json::from_str(&text).expect("fixture.json 为合法 JSON");
    let date = s(&fx, "date");

    let stats = to_stats(&fx["stats"]);
    let sheets_b = build_stats_sheets(&stats).expect("产物 B 组表非空");

    let records = to_records(&fx["records"]);
    let quotes = to_quotes(&fx["quote_map"]);
    let dates = string_vec(&fx["recent_dates"]);
    let history = to_history(&fx["history_records"]);
    let csv_rows = build_csv_rows(&records, &quotes, &dates, &history);
    let headers = csv_headers(&dates);
    let csv = csv_bytes(&headers, &csv_rows);

    let rows_by_code = to_rows_by_code(&fx);
    let sheets_a = build_history_sheets(&rows_by_code);

    let message = format_dark_stats_message(&stats);
    let payload = build_webhook_payload(PUSH_TITLE, &s(&fx, "dispatch_content"));

    // ── 内存自检（无论是否落盘都执行，构成真实离线断言）──
    assert_eq!(sheets_b.len(), 3, "产物 B 恒 3 Sheet");
    assert!(!sheets_b[0].rows.is_empty(), "B 筛选 Sheet 非空");
    assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF], "CSV 含 utf-8-sig BOM");
    assert_eq!(csv_rows.len(), records.len(), "CSV 行数 == 记录数");
    assert_eq!(headers.len(), 15 + dates.len(), "CSV 15 基列 + N 追加列");
    assert_eq!(
        sheets_a.len(),
        rows_by_code.len() + 2,
        "A = N 个股 + 概览 + 合并明细"
    );
    assert!(message.starts_with("📊 暗盘资金统计"), "消息标题正确");
    assert_eq!(payload["msgtype"], "text", "payload msgtype 正确");

    if std::env::var_os("STAGE3_EMIT").is_none() {
        eprintln!("[SKIP] 未设置 STAGE3_EMIT，仅完成内存自检、不落盘");
        return;
    }

    let out_dir = root.join("analysis_reports");
    ensure_export_dir(&out_dir).expect("导出目录可创建");
    write_stats_xlsx(&stats_output_path(&out_dir, &date), &sheets_b).expect("产物 B xlsx 写入成功");
    write_csv(&csv_output_path(&out_dir, &date), &csv).expect("产物 C csv 写入成功");
    write_history_xlsx(&history_output_path(&out_dir, &date), &sheets_a)
        .expect("产物 A xlsx 写入成功");
    std::fs::write(out_dir.join("message_stage3.txt"), message.as_bytes())
        .expect("消息文件写入成功");
    std::fs::write(
        out_dir.join("payload_stage3.json"),
        serde_json::to_string_pretty(&payload).expect("payload 可序列化"),
    )
    .expect("payload 文件写入成功");

    println!("[EMIT] 已发射 5 个 Rust 产物到 {out_dir:?}（date={date}）");
}
