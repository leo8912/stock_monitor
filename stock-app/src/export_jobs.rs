//! 收盘导出作业层（P0-1 第①步：从 `main.rs` 纯搬迁 + 参数解耦）。
//!
//! 目的：CLI 与 GUI 后台共用同一份产物产出逻辑，避免两处各写一遍而漂移。
//! 本模块**只做搬迁与参数解耦**：计算、取数、落盘、打印与搬迁前逐字一致，
//! 唯一变化是把 `&CliArgs` 换成显式参数（`dir` / `days` / `codes`），
//! 使不持有 `CliArgs` 的 GUI worker 也能调用。
//!
//! H6：本模块不命名 chrono / rusqlite 类型，日期一律用 `stock_core` 便捷函数。

use std::path::{Path, PathBuf};

use crate::model::{self, fetch_dark_stats, load_name_map};

/// 与搬迁前 `main.rs::runtime()` 完全相同的构造（worker_threads(2)）。
fn runtime() -> Result<tokio::runtime::Runtime, Box<dyn std::error::Error>> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?)
}

/// 与搬迁前 `main.rs::db_path()` 完全相同。
fn db_path() -> PathBuf {
    crate::config::data_dir().join("stocks.db")
}

/// 产物 B 落盘；`None` = 无符合条件项 / 数据不可用（不写文件、不报错）。
pub fn write_stats_file(
    dir: &Path,
    stats: &stock_core::DarkTradeStats,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let Some(sheets) = stock_core::build_stats_sheets(stats) else {
        return Ok(None);
    };
    stock_core::ensure_export_dir(dir)?;
    let path = stock_core::stats_output_path(dir, &stats.date);
    stock_core::write_stats_xlsx(&path, &sheets)?;
    Ok(Some(path.display().to_string()))
}

/// 产物 C 落盘；`None` = 无可用交易日 / 取数失败。
pub fn write_csv_file(
    dir: &Path,
    days: usize,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let rt = runtime()?;
    let dates = stock_core::recent_trade_dates_now(days.max(1));
    if dates.is_empty() {
        return Ok(None);
    }
    let Some((records, quotes, history)) = rt.block_on(model::fetch_dark_export_data(&dates))
    else {
        return Ok(None);
    };
    let rows = stock_core::build_csv_rows(&records, &quotes, &dates, &history);
    let headers = stock_core::csv_headers(&dates);
    let bytes = stock_core::csv_bytes(&headers, &rows);
    stock_core::ensure_export_dir(dir)?;
    let path = stock_core::csv_output_path(dir, &dates[0]);
    stock_core::write_csv(&path, &bytes)?;
    Ok(Some(path.display().to_string()))
}

/// 产物 A 落盘；`None` = 无自选股 / 无日线数据。
pub fn write_history_file(
    dir: &Path,
    codes: &[String],
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let rt = runtime()?;
    if codes.is_empty() {
        return Ok(None);
    }
    let names = model::load_name_map(&db_path());
    let bars = rt.block_on(model::fetch_daily_bars(codes, 350));
    if bars.is_empty() {
        return Ok(None);
    }
    let mut keys: Vec<String> = bars.keys().cloned().collect();
    keys.sort();
    let rows_by_code: Vec<(String, String, Vec<stock_core::IndicatorRow>)> = keys
        .into_iter()
        .map(|code| {
            let name = names
                .get(&code)
                .or_else(|| names.get(&stock_core::clean_code(&code)))
                .cloned()
                .unwrap_or_else(|| code.clone());
            let rows = stock_core::build_history_rows(&bars[&code], &code, &name);
            (code, name, rows)
        })
        .collect();
    let sheets = stock_core::build_history_sheets(&rows_by_code);
    stock_core::ensure_export_dir(dir)?;
    let date = stock_core::default_date_ymd();
    let path = stock_core::history_output_path(dir, &date);
    stock_core::write_history_xlsx(&path, &sheets)?;
    // Q-B：CLI 显式打印缺席列名说明（概览 Sheet 数据区末行另有同一说明）
    println!("{}", stock_core::MISSING_COLUMNS_NOTE);
    Ok(Some(path.display().to_string()))
}

/// 产物 C 的日数：对齐 CLI `--days` 默认值 5（main.rs `CliArgs::default`）。
const CLOSE_EXPORT_DAYS: usize = 5;

/// 收盘导出作业链（P0-1 第②步，供 GUI 后台 worker 调用）。
///
/// 逐项对齐 `main.rs::run_trigger_export` 的作业链（B → C → A → 推送构造），
/// 差异仅在入参：不读 `CliArgs`，全部由 GUI 侧注入（`cfg` / `codes`）；
/// 推送仍**只构造不发送**，凭据位恒 `false`（H4 / 推送冻结红线）。
///
/// 返回产出文件数，供调用方 `CloseExportState::mark_exported` 判定是否置位
/// 当日防重标记（任一产物成功即置位，全失败则窗口内可重试）。
pub fn run_close_export_job(cfg: &crate::config::AppConfig, codes: &[String]) -> usize {
    let dir = cfg.resolve_export_dir();
    let mut files: Vec<String> = Vec::new();
    let mut outcomes: Vec<stock_core::TaskOutcome> = Vec::new();

    // ① 产物 B（与推送共用同一次统计取数，避免重复联网）。
    // 单独建 rt 取数，与 main.rs::fetch_stats 的构造逐字一致（worker_threads(2)）。
    let stats = match runtime() {
        Ok(rt) => {
            let names = load_name_map(&db_path());
            rt.block_on(fetch_dark_stats(codes, &names))
        }
        Err(e) => {
            eprintln!("[WARN] 收盘导出创建运行时失败：{e}");
            None
        }
    };
    match &stats {
        Some(s) => match write_stats_file(&dir, s) {
            Ok(Some(path)) => {
                files.push(path);
                outcomes.push(stock_core::TaskOutcome::FileProduced);
            }
            Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
            Err(e) => {
                eprintln!("[WARN] 收盘导出产物 B 失败：{e}");
                outcomes.push(stock_core::TaskOutcome::Failed);
            }
        },
        None => outcomes.push(stock_core::TaskOutcome::Failed),
    }
    // ② 产物 C
    match write_csv_file(&dir, CLOSE_EXPORT_DAYS) {
        Ok(Some(path)) => {
            files.push(path);
            outcomes.push(stock_core::TaskOutcome::FileProduced);
        }
        Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
        Err(e) => {
            eprintln!("[WARN] 收盘导出产物 C 失败：{e}");
            outcomes.push(stock_core::TaskOutcome::Failed);
        }
    }
    // ③ 产物 A
    match write_history_file(&dir, codes) {
        Ok(Some(path)) => {
            files.push(path);
            outcomes.push(stock_core::TaskOutcome::FileProduced);
        }
        Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
        Err(e) => {
            eprintln!("[WARN] 收盘导出产物 A 失败：{e}");
            outcomes.push(stock_core::TaskOutcome::Failed);
        }
    }
    // ④ 推送：只构造消息与 payload，不发送（H4 / Q-F，凭据冻结）。
    let message = stats
        .as_ref()
        .map(stock_core::format_dark_stats_message)
        .unwrap_or_default();
    let push_cfg = stock_core::PushConfig {
        push_enabled: cfg.push_enabled,
        push_mode: cfg.push_mode.clone(),
        has_app_credentials: false,
        has_webhook: false,
    };
    let channel = stock_core::select_channel(&push_cfg);
    let _payload = stock_core::build_payload(channel, stock_core::PUSH_TITLE, &message, "");
    outcomes.push(stock_core::TaskOutcome::ConstructedOnly);

    let summary = stock_core::summarize_outcomes(files, &outcomes);
    summary.files.len()
}
