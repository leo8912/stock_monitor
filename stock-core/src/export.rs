//! 产物 B / C / A 的组表、渲染与落盘（阶段 3 / S3-02、S3-03、S3-08、S3-10）。
//!
//! 对齐 Python 真源：
//! - 产物 B：`services/dark_trade/exporter.py`（3 Sheet、`pandas.to_excel` **无样式**）
//! - 产物 C：`services/dark_trade_exporter.py`（15 基列 + 历史追加列、`utf-8-sig`）
//! - 产物 A：`services/reporting/export_stocks_to_excel.py`（中文列名与顺序、最小样式集）
//!
//! # 有意偏差 / 新增能力登记
//! - 产物 A 概览恒 7 列（Q-B 去掉 `RSI(14)` / `MACD信号` / `BOLL位置`），缺席列名
//!   用 [`MISSING_COLUMNS_NOTE`] 显式提示，**不填假 0**。
//! - 产物 A 真源 `compute_indicators` 读 `df["volume"]` 而数据适配层产出 `vol`，
//!   直连抛 `KeyError`（§0.4），**无可逐值对拍基准**；Rust 只对齐中文列名与顺序。
//! - CSV 逐字符对拍的浮点边界（ties-to-even / ≥1e16 科学计数法）按 §10 默认建议，
//!   固定样本避开；若出现差异登记为「浮点表示差异，非逻辑偏差」。
//! - `MarketQuote` 已类型化（东财 `"-"` → 0.0），与真源原样 `"-"` 的差异登记为
//!   「数据源类型化差异」（§1.4 第 9 条）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate};
use easyquotation::{DarkTradeRecord, MarketQuote};
use rust_xlsxwriter::{
    Color, Format, FormatAlign, FormatBorder, FormatPattern, Workbook, Worksheet, XlsxError,
};
use serde_json::Value;

use crate::dark::{DarkTradeStats, WatchlistDetail};
use crate::indicators::{
    build_overview_row, sort_history_desc, sort_overview_desc, stock_sheet_title, IndicatorRow,
    OverviewRow, HISTORY_HEADERS, MISSING_COLUMNS_NOTE, OVERVIEW_HEADERS_A,
};

// ── 产物 B：暗盘统计 Excel（3 Sheet，无样式）────────────────────────

/// 筛选后的 Sheet 名（对齐 `exporter.py:83`）
pub const SHEET_FILTERED: &str = "暗盘统计(3日净流入>0且5日>3天)";
/// 全部自选股 Sheet 名（对齐 `exporter.py:97`）
pub const SHEET_ALL: &str = "全部自选股";
/// 全市场概览 Sheet 名（对齐 `exporter.py:115`）
pub const SHEET_OVERVIEW: &str = "全市场概览";
/// 明细 Sheet 表头（5 列，对齐 `exporter.py:58-65` 的 rename）
pub const STATS_HEADERS: [&str; 5] = [
    "代码",
    "名称",
    "3日净流入(万)",
    "5日流入天数",
    "合计流入(万)",
];
/// 概览 Sheet 表头（5 列，对齐 `exporter.py:101-113`）
pub const OVERVIEW_HEADERS_B: [&str; 5] = [
    "日期",
    "近3日净流入股票数",
    "近5日流入天数>3天",
    "合计净流入(万)",
    "合计净流入(亿)",
];

/// 筛选 `inflow_3day_wan > 0 && inflow_5day_count > 3`，按 3 日净流入降序
/// （并列时按 code 升序，与 `compute_dark_trade_stats` 既有确定性排序一致）。
pub fn filter_stats_details(stats: &DarkTradeStats) -> Vec<WatchlistDetail> {
    let mut items: Vec<WatchlistDetail> = stats
        .watchlist_details
        .iter()
        .filter(|d| d.inflow_3day_wan > 0.0 && d.inflow_5day_count > 3)
        .cloned()
        .collect();
    items.sort_by(|a, b| {
        b.inflow_3day_wan
            .partial_cmp(&a.inflow_3day_wan)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.code.cmp(&b.code))
    });
    items
}

fn detail_cells(d: &WatchlistDetail) -> Vec<Cell> {
    vec![
        Cell::Text(d.code.clone()),
        Cell::Text(d.name.clone()),
        Cell::Number(d.inflow_3day_wan),
        Cell::Number(d.inflow_5day_count as f64),
        Cell::Number(d.total_inflow_wan),
    ]
}

fn plain_sheet(name: &str, headers: &[&str], rows: Vec<Vec<Cell>>) -> SheetData {
    SheetData {
        name: name.to_string(),
        headers: headers.iter().map(|h| (*h).to_string()).collect(),
        rows,
        number_formats: vec![None; headers.len()],
        column_widths: Vec::new(),
        styled: false,
        note: None,
    }
}

/// 组表（纯函数）：无符合项 → `None`，不落盘（对齐 `exporter.py:37-53`）。
///
/// Sheet 顺序：① 筛选后明细（降序）② 全部自选股（原顺序）③ 全市场概览（1 行）。
/// 三张 Sheet `styled=false` / `number_formats` 全 `None` / `column_widths` 空，
/// 保证写出后 `openpyxl` 读回 `number_format == "General"`、`fill` 为空。
pub fn build_stats_sheets(stats: &DarkTradeStats) -> Option<Vec<SheetData>> {
    let filtered = filter_stats_details(stats);
    if filtered.is_empty() {
        return None;
    }
    let m = &stats.market_summary;
    let filtered_sheet = plain_sheet(
        SHEET_FILTERED,
        &STATS_HEADERS,
        filtered.iter().map(detail_cells).collect(),
    );
    let all_sheet = plain_sheet(
        SHEET_ALL,
        &STATS_HEADERS,
        stats.watchlist_details.iter().map(detail_cells).collect(),
    );
    let overview_sheet = SheetData {
        name: SHEET_OVERVIEW.to_string(),
        headers: OVERVIEW_HEADERS_B
            .iter()
            .map(|h| (*h).to_string())
            .collect(),
        rows: vec![vec![
            Cell::Text(stats.date.clone()),
            Cell::Number(m.inflow_3day_count as f64),
            Cell::Number(m.inflow_5day_gt3_count as f64),
            Cell::Number(m.total_inflow_wan),
            Cell::Number(m.total_inflow_wan / 10000.0),
        ]],
        number_formats: vec![None; OVERVIEW_HEADERS_B.len()],
        column_widths: Vec::new(),
        styled: false,
        note: None,
    };
    Some(vec![filtered_sheet, all_sheet, overview_sheet])
}

/// `{dir}/dark_trade_stats_{date}.xlsx`，`date` 取 `stats.date`（"YYYYMMDD"）。
pub fn stats_output_path(dir: &Path, date: &str) -> PathBuf {
    dir.join(format!("dark_trade_stats_{date}.xlsx"))
}

/// 写盘：**无样式**（`write_string` / `write_number` 不带 format，对齐 pandas.to_excel 直写）。
pub fn write_stats_xlsx(path: &Path, sheets: &[SheetData]) -> Result<(), XlsxError> {
    write_workbook(path, sheets)
}

// ── 产物 C：暗盘全市场 CSV（utf-8-sig）──────────────────────────────

/// 15 个基列（对齐 `dark_trade_exporter.py:32-48`）
pub const CSV_BASE_HEADERS: [&str; 15] = [
    "代码",
    "市场",
    "名称",
    "收盘价",
    "涨跌幅%",
    "成交量(万股)",
    "成交额(亿)",
    "暗盘净流入(万)",
    "明盘净流入(万)",
    "主力净流入合计(万)",
    "暗盘活跃度",
    "换手率%",
    "板块1",
    "板块2",
    "连续流入天数",
];

/// 追加列 `{M/D}净流入(万)`（M/D 无前导零，对齐 `_build_headers:194-200`）。
/// 非法日期串不 panic：回退为原串 + `净流入(万)`，便于离线调用方容错。
pub fn csv_headers(recent_dates: &[String]) -> Vec<String> {
    let mut headers: Vec<String> = CSV_BASE_HEADERS.iter().map(|h| (*h).to_string()).collect();
    for d in recent_dates {
        let md = NaiveDate::parse_from_str(d, "%Y%m%d")
            .map(|nd| format!("{}/{}", nd.month(), nd.day()))
            .unwrap_or_else(|_| d.clone());
        headers.push(format!("{md}净流入(万)"));
    }
    headers
}

/// `DarkTradeRecord.extra` 数值键读取（对齐真源 `safe_float`）：
/// Number → `as_f64()`、String → `parse::<f64>()`、其他 / 失败 / 缺键 → `0.0`。
pub fn extra_f64(record: &DarkTradeRecord, key: &str) -> f64 {
    match record.extra.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `DarkTradeRecord.extra` 字符串键读取：String 原样、Number → `to_string()`、
/// 其他 / 缺键 → `""`。
pub fn extra_str(record: &DarkTradeRecord, key: &str) -> String {
    match record.extra.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 历史净流入索引 `{date: {code: net_wan}}`，对齐 `_build_history_net:118-128`：
/// `code = record.code`（真源 `r.get("4")`）、`net_wan = net_flow_wan()`（真源 `r.get("6")/10000`）。
#[allow(clippy::type_complexity)]
pub fn build_history_net(
    history: &[(String, Vec<DarkTradeRecord>)],
) -> HashMap<String, HashMap<String, f64>> {
    let mut net: HashMap<String, HashMap<String, f64>> = HashMap::new();
    for (date, records) in history {
        let mut idx: HashMap<String, f64> = HashMap::new();
        for r in records {
            if !r.code.is_empty() {
                idx.insert(r.code.clone(), r.net_flow_wan());
            }
        }
        net.insert(date.clone(), idx);
    }
    net
}

/// 从最近日期起连续同向天数：正为连续流入、负为连续流出、遇 `None` / 0 / 反向即中断
/// （逐分支对齐 `_calc_consecutive:131-148`）。
pub fn calc_consecutive(hist_nets: &[Option<f64>]) -> i64 {
    let Some(first) = hist_nets.first().copied().flatten() else {
        return 0;
    };
    let mut consecutive: i64 = 0;
    if first > 0.0 {
        for v in hist_nets {
            match v {
                Some(x) if *x > 0.0 => consecutive += 1,
                _ => break,
            }
        }
    } else if first < 0.0 {
        for v in hist_nets {
            match v {
                Some(x) if *x < 0.0 => consecutive -= 1,
                _ => break,
            }
        }
    }
    consecutive
}

/// 单行（15 基列 + 历史追加列），对齐 `_build_row` + `_row_values`。
#[derive(Debug, Clone, PartialEq)]
pub struct CsvRow {
    pub base: [String; 15],
    pub hist_nets: Vec<Option<f64>>,
}

/// 构造单行。`base` 中已用 [`py_round_str`] 完成 `str(round(v,n))` 语义的格式化，
/// 与 Python `csv.writer` 对 `round()` 结果调用 `str()` 的行为一致。
pub fn build_csv_row(
    record: &DarkTradeRecord,
    quote: Option<&MarketQuote>,
    recent_dates: &[String],
    history_net: &HashMap<String, HashMap<String, f64>>,
) -> CsvRow {
    let market = if extra_f64(record, "3") == 1.0 {
        "SH"
    } else {
        "SZ"
    };
    let name = quote
        .map(|q| q.name.clone())
        .unwrap_or_else(|| extra_str(record, "16"));
    let close = quote.map(|q| q.price.to_string()).unwrap_or_default();
    let pct_chg = quote.map(|q| q.change_pct.to_string()).unwrap_or_default();
    let volume_wan = match quote {
        Some(q) if q.volume != 0.0 => py_round_str(q.volume / 100.0, 2),
        _ => String::new(),
    };
    let amount_yi = match quote {
        Some(q) if q.amount != 0.0 => py_round_str(q.amount / 1e8, 4),
        _ => String::new(),
    };
    let hist_nets: Vec<Option<f64>> = recent_dates
        .iter()
        .map(|d| {
            history_net
                .get(d)
                .and_then(|m| m.get(&record.code))
                .copied()
        })
        .collect();
    let consecutive = calc_consecutive(&hist_nets).to_string();

    let base: [String; 15] = [
        record.code.clone(),
        market.to_string(),
        name,
        close,
        pct_chg,
        volume_wan,
        amount_yi,
        py_round_str(record.net_flow_wan(), 2),
        py_round_str(extra_f64(record, "7") / 10000.0, 2),
        py_round_str(extra_f64(record, "8") / 10000.0, 2),
        py_round_str(extra_f64(record, "11"), 4),
        py_round_str(extra_f64(record, "14") * 100.0, 2),
        extra_str(record, "17"),
        extra_str(record, "18"),
        consecutive,
    ];
    CsvRow { base, hist_nets }
}

/// 批量构造 CSV 行：先建历史索引，再对每条记录查行情并组行。
pub fn build_csv_rows(
    records: &[DarkTradeRecord],
    quotes: &HashMap<String, MarketQuote>,
    recent_dates: &[String],
    history: &[(String, Vec<DarkTradeRecord>)],
) -> Vec<CsvRow> {
    let net = build_history_net(history);
    records
        .iter()
        .map(|r| build_csv_row(r, quotes.get(&r.code), recent_dates, &net))
        .collect()
}

/// ★ 复刻 Python `str(round(v, n))`：先 `format!("{:.*}")` 再去尾零、
/// 至少保留 1 位小数（`"1.0"` / `"1.2"` / `"-0.0"`）。
///
/// 已知边界（§7.2 / §10）：ties-to-even 与二进制浮点表示差异（如 2.675）、
/// ≥1e16 的科学计数法表示，与 Rust `format!` 可能不同；对拍固定样本避开。
pub fn py_round_str(v: f64, digits: u32) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let formatted = format!("{:.*}", digits as usize, v);
    if let Some(dot) = formatted.find('.') {
        let (int_part, rest) = formatted.split_at(dot);
        let frac = rest[1..].trim_end_matches('0');
        if frac.is_empty() {
            format!("{int_part}.0")
        } else {
            format!("{int_part}.{frac}")
        }
    } else {
        format!("{formatted}.0")
    }
}

/// 对齐 Python `csv.writer`（QUOTE_MINIMAL）：字段含 `,` / `"` / `\r` / `\n`
/// 时用 `"` 包裹，内部 `"` → `""`。
pub fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\r') || field.contains('\n') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// 渲染 CSV 文本：行分隔固定 `\r\n`（**不含 BOM**），追加列由 `hist_nets` 现算。
pub fn render_csv(headers: &[String], rows: &[CsvRow]) -> String {
    let mut out = String::new();
    out.push_str(
        &headers
            .iter()
            .map(|h| csv_escape(h))
            .collect::<Vec<String>>()
            .join(","),
    );
    out.push_str("\r\n");
    for row in rows {
        let mut fields: Vec<String> = row.base.iter().map(|s| csv_escape(s)).collect();
        for v in &row.hist_nets {
            let text = v.map(|x| py_round_str(x, 2)).unwrap_or_default();
            fields.push(csv_escape(&text));
        }
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

/// BOM(`EF BB BF`) + `render_csv().as_bytes()`（对齐 `encoding="utf-8-sig"`）。
pub fn csv_bytes(headers: &[String], rows: &[CsvRow]) -> Vec<u8> {
    let mut bytes: Vec<u8> = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(render_csv(headers, rows).as_bytes());
    bytes
}

/// `{dir}/dark_trade_{date}.csv`
pub fn csv_output_path(dir: &Path, date: &str) -> PathBuf {
    dir.join(format!("dark_trade_{date}.csv"))
}

pub fn write_csv(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

// ── 通用中间表示 / 写入 ────────────────────────────────────────────

/// 单元格中间表示；`Blank` 对应 pandas NaN / 空单元格。
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
    Blank,
}

/// 一张 Sheet 的完整中间表示（纯数据，无 IO）。
#[derive(Debug, Clone, PartialEq)]
pub struct SheetData {
    pub name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// 每列数字格式；`None` = 通用/文本（产物 B 全 None）
    pub number_formats: Vec<Option<String>>,
    pub column_widths: Vec<f64>,
    /// `false` = 产物 B 无样式；`true` = 产物 A 最小样式集
    pub styled: bool,
    /// Q-B：末尾说明行（仅概览 Sheet 使用），无则 `None`
    pub note: Option<String>,
}

/// §1.2(5) 最小样式工厂（consuming 链式，不能用 `&mut` 累加）。
fn header_format() -> Format {
    Format::new()
        .set_bold()
        .set_font_name("Microsoft YaHei")
        .set_font_size(11.0_f64)
        .set_font_color(Color::RGB(0xFFFFFF))
        .set_background_color(Color::RGB(0x366092))
        .set_pattern(FormatPattern::Solid)
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0xE0E0E0))
        .set_align(FormatAlign::Center)
}

/// §1.2(5) 数值/数据格式工厂。
fn data_format(num_format: &str) -> Format {
    Format::new()
        .set_font_name("Microsoft YaHei")
        .set_font_size(10.0_f64)
        .set_font_color(Color::RGB(0x333333))
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0xE0E0E0))
        .set_num_format(num_format)
        .set_align(FormatAlign::Right)
}

fn write_sheet(ws: &mut Worksheet, sheet: &SheetData) -> Result<(), XlsxError> {
    ws.set_name(sheet.name.clone())?;
    let header_fmt = header_format();
    for (col, h) in sheet.headers.iter().enumerate() {
        let c = col as u16;
        if sheet.styled {
            ws.write_string_with_format(0, c, h.clone(), &header_fmt)?;
        } else {
            ws.write_string(0, c, h.clone())?;
        }
    }

    let ncols = sheet.headers.len();
    let data_fmts: Vec<Format> = (0..ncols)
        .map(|c| {
            let nf = sheet
                .number_formats
                .get(c)
                .and_then(|x| x.as_deref())
                .unwrap_or("General");
            data_format(nf)
        })
        .collect();
    let blank_fmt = Format::new();

    for (r, row) in sheet.rows.iter().enumerate() {
        let row_num = (r + 1) as u32;
        for (col, cell) in row.iter().enumerate().take(ncols) {
            let c = col as u16;
            match cell {
                Cell::Text(s) => {
                    if sheet.styled {
                        ws.write_string_with_format(row_num, c, s.clone(), &data_fmts[col])?;
                    } else {
                        ws.write_string(row_num, c, s.clone())?;
                    }
                }
                Cell::Number(n) => {
                    if sheet.styled {
                        ws.write_number_with_format(row_num, c, *n, &data_fmts[col])?;
                    } else {
                        ws.write_number(row_num, c, *n)?;
                    }
                }
                Cell::Blank => {
                    ws.write_blank(row_num, c, &blank_fmt)?;
                }
            }
        }
    }

    // Q-B：概览 Sheet 数据区末 1 行写入缺席列名说明（文本，不带样式也便于对拍跳过）。
    if let Some(note) = &sheet.note {
        let note_row = (sheet.rows.len() + 1) as u32;
        ws.write_string(note_row, 0, note.clone())?;
    }

    if sheet.styled {
        for (col, width) in sheet.column_widths.iter().enumerate() {
            ws.set_column_width(col as u16, *width)?;
        }
    }
    Ok(())
}

/// 通用写入：按 `SheetData.styled` 决定是否套 `header_format` / `data_format`。
/// 逐 Sheet「`add_worksheet()` → 写完整 → 放下借用」（D8：同一时间只能有一个活动借用）。
pub fn write_workbook(path: &Path, sheets: &[SheetData]) -> Result<(), XlsxError> {
    let mut workbook = Workbook::new();
    for sheet in sheets {
        let ws = workbook.add_worksheet();
        write_sheet(ws, sheet)?;
    }
    workbook.save(path)
}

// ── 产物 A：日线 + MA 最小可用集（S3-08 / S3-10，T04）──────────────

pub const SHEET_OVERVIEW_A: &str = "自选股技术面概览";
pub const SHEET_COMBINED: &str = "自选股合并历史明细";

/// 个股 Sheet：`{code}_{name}`，按**字符**截断到 30（`export_to_excel.py:277-279`）。
pub fn stock_sheet_name(code: &str, name: &str) -> String {
    stock_sheet_title(code, name)
}

fn opt_cell(v: Option<f64>) -> Cell {
    match v {
        Some(x) => Cell::Number(x),
        None => Cell::Blank,
    }
}

fn indicator_cells(r: &IndicatorRow) -> Vec<Cell> {
    vec![
        Cell::Text(r.date.clone()),
        Cell::Text(r.code.clone()),
        Cell::Text(r.name.clone()),
        Cell::Number(r.open),
        Cell::Number(r.close),
        Cell::Number(r.high),
        Cell::Number(r.low),
        Cell::Number(r.volume),
        Cell::Number(r.amount),
        opt_cell(r.ma5),
        opt_cell(r.ma10),
        opt_cell(r.ma20),
        opt_cell(r.ma60),
        opt_cell(r.vol_ma5),
        opt_cell(r.vol_ma20),
    ]
}

fn overview_cells(o: &OverviewRow) -> Vec<Cell> {
    vec![
        Cell::Text(o.code.clone()),
        Cell::Text(o.name.clone()),
        Cell::Text(o.latest_date.clone()),
        Cell::Number(o.latest_price),
        Cell::Number(o.pct_change),
        Cell::Number(o.volume_lots),
        Cell::Number(o.amount_wan),
    ]
}

fn history_number_formats() -> Vec<Option<String>> {
    vec![
        None,
        None,
        None,
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("#,##0".to_string()),
        Some("#,##0.00".to_string()),
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("0.00".to_string()),
        Some("#,##0".to_string()),
        Some("#,##0".to_string()),
    ]
}

fn overview_number_formats() -> Vec<Option<String>> {
    vec![
        None,
        None,
        None,
        Some("0.00".to_string()),
        Some("0.00%".to_string()),
        Some("#,##0.00".to_string()),
        Some("#,##0.00".to_string()),
    ]
}

fn styled_sheet(
    name: &str,
    headers: &[&str],
    rows: Vec<Vec<Cell>>,
    number_formats: Vec<Option<String>>,
    column_widths: Vec<f64>,
    note: Option<String>,
) -> SheetData {
    SheetData {
        name: name.to_string(),
        headers: headers.iter().map(|h| (*h).to_string()).collect(),
        rows,
        number_formats,
        column_widths,
        styled: true,
        note,
    }
}

/// 由 `IndicatorRow` 组产物 A 的 3 类 Sheet：每 code 一张个股 Sheet（日期降序）
/// + 概览（恒 7 列、按今日涨跌幅降序、末行 [`MISSING_COLUMNS_NOTE`]）
/// + 合并明细（日期降序 / 股票代码升序，对齐 `export_to_excel.py:393-396`）。
#[allow(clippy::type_complexity)]
pub fn build_history_sheets(
    rows_by_code: &[(String, String, Vec<IndicatorRow>)],
) -> Vec<SheetData> {
    let mut sheets: Vec<SheetData> = Vec::new();
    let mut combined: Vec<IndicatorRow> = Vec::new();
    let mut overview: Vec<OverviewRow> = Vec::new();

    for (code, name, rows) in rows_by_code {
        let mut sorted = rows.clone();
        sort_history_desc(&mut sorted);
        let cells: Vec<Vec<Cell>> = sorted.iter().map(indicator_cells).collect();
        sheets.push(styled_sheet(
            &stock_sheet_name(code, name),
            &HISTORY_HEADERS,
            cells,
            history_number_formats(),
            vec![12.0; HISTORY_HEADERS.len()],
            None,
        ));
        combined.extend(sorted.iter().cloned());
        if let Some(o) = build_overview_row(code, name, rows) {
            overview.push(o);
        }
    }

    // 概览：7 列，Q-B 去 3 列，无假 0；末行显式说明缺席列名。
    sort_overview_desc(&mut overview);
    let overview_cells_rows: Vec<Vec<Cell>> = overview.iter().map(overview_cells).collect();
    sheets.push(styled_sheet(
        SHEET_OVERVIEW_A,
        &OVERVIEW_HEADERS_A,
        overview_cells_rows,
        overview_number_formats(),
        vec![14.0; OVERVIEW_HEADERS_A.len()],
        Some(MISSING_COLUMNS_NOTE.to_string()),
    ));

    // 合并明细：日期降序 / 股票代码升序。
    combined.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.code.cmp(&b.code)));
    let combined_cells: Vec<Vec<Cell>> = combined.iter().map(indicator_cells).collect();
    sheets.push(styled_sheet(
        SHEET_COMBINED,
        &HISTORY_HEADERS,
        combined_cells,
        history_number_formats(),
        vec![12.0; HISTORY_HEADERS.len()],
        None,
    ));

    sheets
}

/// `{dir}/stock_export_{date}.xlsx`（对齐 `StockIndicatorsTask` 命名）。
pub fn history_output_path(dir: &Path, date: &str) -> PathBuf {
    dir.join(format!("stock_export_{date}.xlsx"))
}

pub fn write_history_xlsx(path: &Path, sheets: &[SheetData]) -> Result<(), XlsxError> {
    write_workbook(path, sheets)
}

// ── 输出目录解析（Q-D）─────────────────────────────────────────────

pub const DEFAULT_EXPORT_DIR: &str = "analysis_reports";

/// `None` / 空白 -> `PathBuf::from("analysis_reports")`；否则 `PathBuf::from(trim)`。
/// **纯函数**，相对当前工作目录（与真源 `Path("analysis_reports")` 一致）。
pub fn resolve_export_dir(configured: Option<&str>) -> PathBuf {
    match configured.map(str::trim) {
        Some(s) if !s.is_empty() => PathBuf::from(s),
        _ => PathBuf::from(DEFAULT_EXPORT_DIR),
    }
}

/// 落盘前 `create_dir_all(dir)`；供 CLI 统一调用。
pub fn ensure_export_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dark::MarketSummary;
    use easyquotation::KlineBar;
    use serde_json::json;

    fn fixture_stats() -> DarkTradeStats {
        DarkTradeStats {
            market_summary: MarketSummary {
                inflow_3day_count: 3,
                inflow_5day_gt3_count: 2,
                total_inflow_wan: 12345.678,
            },
            watchlist_details: vec![
                WatchlistDetail {
                    code: "600519".to_string(),
                    name: "贵州茅台酒股份".to_string(),
                    inflow_3day_wan: 123.456,
                    inflow_5day_count: 4,
                    total_inflow_wan: 234.5,
                },
                WatchlistDetail {
                    code: "000001".to_string(),
                    name: "平安银行".to_string(),
                    inflow_3day_wan: -50.0,
                    inflow_5day_count: 2,
                    total_inflow_wan: -80.25,
                },
                WatchlistDetail {
                    code: "600036".to_string(),
                    name: "招商银行".to_string(),
                    inflow_3day_wan: 200.0,
                    inflow_5day_count: 5,
                    total_inflow_wan: 300.0,
                },
                WatchlistDetail {
                    code: "000002".to_string(),
                    name: "万科A".to_string(),
                    inflow_3day_wan: 123.456,
                    inflow_5day_count: 4,
                    total_inflow_wan: 100.0,
                },
            ],
            date: "20261106".to_string(),
        }
    }

    fn rec(code: &str, main_raw: f64, extra: Value) -> DarkTradeRecord {
        DarkTradeRecord {
            code: code.to_string(),
            main_net_inflow_raw: main_raw,
            extra: extra.as_object().cloned().unwrap_or_default(),
        }
    }

    fn quote(code: &str, name: &str, price: f64, pct: f64, vol: f64, amt: f64) -> MarketQuote {
        MarketQuote {
            code: code.to_string(),
            name: name.to_string(),
            price,
            change_pct: pct,
            volume: vol,
            amount: amt,
        }
    }

    fn fixture_record() -> DarkTradeRecord {
        rec(
            "600519",
            1_234_567.0,
            json!({
                "3": 1,
                "4": "600519",
                "6": 1_234_567.0,
                "7": 200000.0,
                "8": 1_434_567.0,
                "11": 0.34567,
                "14": 0.0123,
                "16": "贵州茅台",
                "17": "白酒",
                "18": "消费"
            }),
        )
    }

    fn fixture_dates() -> Vec<String> {
        vec![
            "20261106".to_string(),
            "20261105".to_string(),
            "20261104".to_string(),
        ]
    }

    fn bar(date: &str, close: f64, volume: f64) -> KlineBar {
        KlineBar {
            date: date.to_string(),
            open: close - 1.0,
            close,
            high: close + 1.0,
            low: close - 2.0,
            volume,
            extra: Vec::new(),
        }
    }

    // ── 产物 B（6 个）──

    #[test]
    fn stats_sheets_names_and_order() {
        let sheets = build_stats_sheets(&fixture_stats()).unwrap();
        assert_eq!(sheets.len(), 3);
        assert_eq!(sheets[0].name, SHEET_FILTERED);
        assert_eq!(sheets[1].name, SHEET_ALL);
        assert_eq!(sheets[2].name, SHEET_OVERVIEW);
    }

    #[test]
    fn stats_headers_5_5_5() {
        let sheets = build_stats_sheets(&fixture_stats()).unwrap();
        for (i, expected) in [
            &STATS_HEADERS[..],
            &STATS_HEADERS[..],
            &OVERVIEW_HEADERS_B[..],
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(sheets[i].headers.len(), 5);
            assert_eq!(
                sheets[i].headers,
                expected
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn filter_stats_details_sorted() {
        let filtered = filter_stats_details(&fixture_stats());
        assert_eq!(filtered.len(), 3);
        assert_eq!(filtered[0].code, "600036"); // 200.0 最大
                                                // 并列 123.456 → code 升序
        assert_eq!(filtered[1].code, "000002");
        assert_eq!(filtered[2].code, "600519");
        // 000001(-50) / 5日天数=2 被排除
        assert!(!filtered.iter().any(|d| d.code == "000001"));
    }

    #[test]
    fn stats_sorted_desc() {
        let sheets = build_stats_sheets(&fixture_stats()).unwrap();
        let first = &sheets[0].rows;
        assert_eq!(first.len(), 3);
        assert!(matches!(&first[0][2], Cell::Number(v) if *v == 200.0));
        assert!(matches!(&first[1][2], Cell::Number(v) if *v == 123.456));
        // 全部自选股 Sheet 保留原始顺序（4 行）
        assert_eq!(sheets[1].rows.len(), 4);
    }

    #[test]
    fn stats_overview_yi_equals_wan_div_10000() {
        let sheets = build_stats_sheets(&fixture_stats()).unwrap();
        let row = &sheets[2].rows[0];
        assert_eq!(row.len(), 5);
        assert!(matches!(&row[0], Cell::Text(s) if s == "20261106"));
        assert!(matches!(&row[1], Cell::Number(v) if *v == 3.0));
        assert!(matches!(&row[2], Cell::Number(v) if *v == 2.0));
        assert!(matches!(&row[3], Cell::Number(v) if *v == 12345.678));
        assert!(matches!(&row[4], Cell::Number(v) if (*v - 1.2345678).abs() < 1e-12));
    }

    #[test]
    fn stats_empty_returns_none() {
        let mut stats = fixture_stats();
        stats.watchlist_details.clear();
        assert!(build_stats_sheets(&stats).is_none());
        // 全部不满足筛选也返回 None
        stats.watchlist_details.push(WatchlistDetail {
            code: "000001".to_string(),
            name: "平安银行".to_string(),
            inflow_3day_wan: -1.0,
            inflow_5day_count: 1,
            total_inflow_wan: -1.0,
        });
        assert!(build_stats_sheets(&stats).is_none());
        assert!(filter_stats_details(&stats).is_empty());
    }

    // ── 产物 C（13 个）──

    #[test]
    fn csv_headers_appends_md_columns() {
        let headers = csv_headers(&fixture_dates());
        assert_eq!(headers.len(), 18);
        assert_eq!(headers[0], "代码");
        assert_eq!(headers[14], "连续流入天数");
        assert_eq!(headers[15], "11/6净流入(万)");
        assert_eq!(headers[16], "11/5净流入(万)");
        assert_eq!(headers[17], "11/4净流入(万)");
        // 非法日期不 panic
        let bad = csv_headers(&["not-a-date".to_string()]);
        assert_eq!(bad[15], "not-a-date净流入(万)");
    }

    #[test]
    fn csv_row_all_15_base_columns() {
        let r = fixture_record();
        let q = quote("600519", "贵州茅台", 1688.88, 1.23, 123456.0, 2.08e9);
        let net: HashMap<String, HashMap<String, f64>> = HashMap::new();
        let row = build_csv_row(&r, Some(&q), &fixture_dates(), &net);
        assert_eq!(row.base.len(), 15);
        assert_eq!(row.base[0], "600519");
        assert_eq!(row.base[1], "SH");
        assert_eq!(row.base[2], "贵州茅台");
        assert_eq!(row.base[3], "1688.88");
        assert_eq!(row.base[4], "1.23");
        assert_eq!(row.hist_nets.len(), 3);
        assert!(row.hist_nets.iter().all(Option::is_none));
        assert_eq!(row.base[14], "0");
    }

    #[test]
    fn csv_row_unit_conversions() {
        let r = fixture_record();
        let q = quote("600519", "贵州茅台", 1688.88, 1.23, 123456.0, 2.08e9);
        let net: HashMap<String, HashMap<String, f64>> = HashMap::new();
        let row = build_csv_row(&r, Some(&q), &fixture_dates(), &net);
        // 成交量 123456 手 /100 = 1234.56 万股
        assert_eq!(row.base[5], "1234.56");
        // 成交额 2.08e9 元 /1e8 = 20.8 亿
        assert_eq!(row.base[6], "20.8");
        // 暗盘 1234567/10000 = 123.4567 → round 2 → 123.46
        assert_eq!(row.base[7], "123.46");
        // 明盘 200000/10000 = 20.0
        assert_eq!(row.base[8], "20.0");
        // 合计 1434567/10000 = 143.4567 → 143.46
        assert_eq!(row.base[9], "143.46");
        // 活跃度 round 4
        assert_eq!(row.base[10], "0.3457");
        // 换手率 0.0123*100 = 1.23
        assert_eq!(row.base[11], "1.23");
        assert_eq!(row.base[12], "白酒");
        assert_eq!(row.base[13], "消费");
    }

    #[test]
    fn calc_consecutive_positive_negative_zero_none() {
        assert_eq!(calc_consecutive(&[Some(1.0), Some(2.0), Some(3.0)]), 3);
        assert_eq!(calc_consecutive(&[Some(1.0), Some(-2.0), Some(3.0)]), 1);
        assert_eq!(calc_consecutive(&[Some(-1.0), Some(-2.0)]), -2);
        assert_eq!(calc_consecutive(&[Some(-1.0), None, Some(-3.0)]), -1);
        assert_eq!(calc_consecutive(&[Some(0.0), Some(1.0)]), 0);
        assert_eq!(calc_consecutive(&[]), 0);
        assert_eq!(calc_consecutive(&[None, Some(1.0)]), 0);
    }

    #[test]
    fn build_history_net_uses_net_flow_wan() {
        let history = vec![(
            "20261106".to_string(),
            vec![rec("600519", 10000.0, json!({"4": "600519", "6": 10000.0}))],
        )];
        let net = build_history_net(&history);
        assert_eq!(net["20261106"]["600519"], 1.0);
        // 空 code 被跳过
        let empty = vec![("20261105".to_string(), vec![rec("", 0.0, json!({}))])];
        assert!(build_history_net(&empty)["20261105"].is_empty());
    }

    #[test]
    fn py_round_str_keeps_one_decimal() {
        assert_eq!(py_round_str(1.2, 2), "1.2");
        assert_eq!(py_round_str(1.0, 2), "1.0");
        assert_eq!(py_round_str(0.0, 2), "0.0");
        assert_eq!(py_round_str(-0.001, 2), "-0.0");
        assert_eq!(py_round_str(1.234, 2), "1.23");
        assert_eq!(py_round_str(12345.678, 2), "12345.68");
        assert_eq!(py_round_str(2.5, 4), "2.5");
        assert_eq!(py_round_str(-50.0, 2), "-50.0");
    }

    #[test]
    fn csv_escape_minimal_quoting() {
        assert_eq!(csv_escape("abc"), "abc");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_escape("a\r\nb"), "\"a\r\nb\"");
        assert_eq!(csv_escape(""), "");
    }

    #[test]
    fn render_csv_uses_crlf() {
        let headers = csv_headers(&fixture_dates());
        let net: HashMap<String, HashMap<String, f64>> = HashMap::new();
        let rows = vec![build_csv_row(
            &fixture_record(),
            Some(&quote(
                "600519",
                "贵州茅台",
                1688.88,
                1.23,
                123456.0,
                2.08e9,
            )),
            &fixture_dates(),
            &net,
        )];
        let text = render_csv(&headers, &rows);
        assert!(text.contains("\r\n"));
        assert!(!text.replace("\r\n", "").contains('\n'));
        assert!(text.ends_with("\r\n"));
        // 表头 + 1 行
        assert_eq!(text.split("\r\n").count(), 3);
        // 追加列 None → 空字段
        let data_line = text.split("\r\n").nth(1).unwrap();
        let fields: Vec<&str> = data_line.split(',').collect();
        assert_eq!(fields.len(), 18);
        assert_eq!(fields[15], "");
        assert_eq!(fields[16], "");
        assert_eq!(fields[17], "");
    }

    #[test]
    fn csv_bytes_has_utf8_bom() {
        let headers = csv_headers(&fixture_dates());
        let bytes = csv_bytes(&headers, &[]);
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(bytes.len() > 3);
    }

    #[test]
    fn csv_output_path_format() {
        let p = csv_output_path(Path::new("analysis_reports"), "20261106");
        assert_eq!(p, PathBuf::from("analysis_reports/dark_trade_20261106.csv"));
        let s = stats_output_path(Path::new("out"), "20261106");
        assert_eq!(s, PathBuf::from("out/dark_trade_stats_20261106.xlsx"));
        let h = history_output_path(Path::new("out"), "20261106");
        assert_eq!(h, PathBuf::from("out/stock_export_20261106.xlsx"));
    }

    #[test]
    fn extra_f64_tolerates_number_and_string() {
        let r = rec(
            "000001",
            0.0,
            json!({"3": "1", "7": "12345.5", "14": "-", "11": true, "8": 5}),
        );
        assert_eq!(extra_f64(&r, "3"), 1.0);
        assert_eq!(extra_f64(&r, "7"), 12345.5);
        assert_eq!(extra_f64(&r, "14"), 0.0);
        assert_eq!(extra_f64(&r, "11"), 0.0);
        assert_eq!(extra_f64(&r, "8"), 5.0);
        assert_eq!(extra_f64(&r, "missing"), 0.0);
    }

    #[test]
    fn extra_str_tolerates_missing_and_number() {
        let r = rec("000001", 0.0, json!({"16": "名称", "17": 42, "18": null}));
        assert_eq!(extra_str(&r, "16"), "名称");
        assert_eq!(extra_str(&r, "17"), "42");
        assert_eq!(extra_str(&r, "18"), "");
        assert_eq!(extra_str(&r, "missing"), "");
    }

    #[test]
    fn build_csv_rows_wires_quotes_and_history() {
        let r = fixture_record();
        let mut quotes = HashMap::new();
        quotes.insert(
            "600519".to_string(),
            quote("600519", "贵州茅台", 1688.88, 1.23, 123456.0, 2.08e9),
        );
        let dates = fixture_dates();
        let history = vec![
            (
                "20261106".to_string(),
                vec![rec("600519", 10000.0, json!({"4": "600519", "6": 10000.0}))],
            ),
            (
                "20261105".to_string(),
                vec![rec("600519", 20000.0, json!({"4": "600519", "6": 20000.0}))],
            ),
        ];
        let rows = build_csv_rows(&[r], &quotes, &dates, &history);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hist_nets, vec![Some(1.0), Some(2.0), None]);
        // 连续流入 2 天（第三天 None 中断）
        assert_eq!(rows[0].base[14], "2");
        // 缺行情的记录：名称回退 extra["16"]，数值列留空
        let bare = rec(
            "000002",
            50000.0,
            json!({"3": 0, "16": "回退名称", "17": "板块"}),
        );
        let rows2 = build_csv_rows(&[bare], &HashMap::new(), &dates, &[]);
        assert_eq!(rows2[0].base[1], "SZ");
        assert_eq!(rows2[0].base[2], "回退名称");
        assert_eq!(rows2[0].base[3], "");
        assert_eq!(rows2[0].base[5], "");
        assert_eq!(rows2[0].base[6], "");
    }

    // ── 样式 / 路径（3 个）──

    #[test]
    fn write_workbook_produces_valid_xlsx() {
        let dir = tempfile::tempdir().unwrap();
        let b_path = dir.path().join("b.xlsx");
        let b_sheets = build_stats_sheets(&fixture_stats()).unwrap();
        write_stats_xlsx(&b_path, &b_sheets).unwrap();
        let b_bytes = std::fs::read(&b_path).unwrap();
        assert_eq!(&b_bytes[..2], b"PK");

        let bars = vec![
            bar("2026-11-04", 10.0, 100.0),
            bar("2026-11-05", 11.0, 110.0),
            bar("2026-11-06", 12.0, 120.0),
        ];
        let rows = crate::indicators::build_history_rows(&bars, "600519", "贵州茅台");
        let a_sheets =
            build_history_sheets(&[("600519".to_string(), "贵州茅台".to_string(), rows)]);
        let a_path = dir.path().join("a.xlsx");
        write_history_xlsx(&a_path, &a_sheets).unwrap();
        assert_eq!(&std::fs::read(&a_path).unwrap()[..2], b"PK");
    }

    #[test]
    fn stats_sheets_are_unstyled() {
        let sheets = build_stats_sheets(&fixture_stats()).unwrap();
        for s in &sheets {
            assert!(!s.styled);
            assert!(s.column_widths.is_empty());
            assert!(s.number_formats.iter().all(Option::is_none));
            assert_eq!(s.note, None);
        }
    }

    #[test]
    fn resolve_export_dir_default_and_override() {
        assert_eq!(resolve_export_dir(None), PathBuf::from(DEFAULT_EXPORT_DIR));
        assert_eq!(
            resolve_export_dir(Some("   ")),
            PathBuf::from(DEFAULT_EXPORT_DIR)
        );
        assert_eq!(
            resolve_export_dir(Some("  out/reports  ")),
            PathBuf::from("out/reports")
        );
    }

    // ── 产物 A 区块（7 个）──

    fn a_fixture() -> Vec<(String, String, Vec<IndicatorRow>)> {
        let bars = vec![
            bar("2026-11-04", 10.0, 100.0),
            bar("2026-11-05", 11.0, 110.0),
            bar("2026-11-06", 12.0, 120.0),
        ];
        let bars2 = vec![
            bar("2026-11-04", 20.0, 200.0),
            bar("2026-11-05", 19.0, 190.0),
            bar("2026-11-06", 18.0, 180.0),
        ];
        vec![
            (
                "600519".to_string(),
                "贵州茅台".to_string(),
                crate::indicators::build_history_rows(&bars, "600519", "贵州茅台"),
            ),
            (
                "000001".to_string(),
                "平安银行".to_string(),
                crate::indicators::build_history_rows(&bars2, "000001", "平安银行"),
            ),
        ]
    }

    #[test]
    fn history_sheets_names_and_order() {
        let sheets = build_history_sheets(&a_fixture());
        assert_eq!(sheets.len(), 4); // 2 个股 + 概览 + 合并明细
        assert_eq!(sheets[0].name, "600519_贵州茅台");
        assert_eq!(sheets[1].name, "000001_平安银行");
        assert_eq!(sheets[2].name, SHEET_OVERVIEW_A);
        assert_eq!(sheets[3].name, SHEET_COMBINED);
        for s in &sheets {
            assert!(s.styled);
        }
        // 个股 Sheet 15 列 / 日期降序
        assert_eq!(sheets[0].headers.len(), 15);
        assert_eq!(
            sheets[0].headers,
            HISTORY_HEADERS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn overview_has_exactly_7_columns() {
        let sheets = build_history_sheets(&a_fixture());
        let o = &sheets[2];
        assert_eq!(o.headers.len(), 7);
        assert_eq!(
            o.headers,
            OVERVIEW_HEADERS_A
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        for row in &o.rows {
            assert_eq!(row.len(), 7);
        }
        assert_eq!(o.rows.len(), 2);
        for absent in ["RSI(14)", "MACD信号", "BOLL位置"] {
            assert!(!o.headers.iter().any(|h| h == absent));
        }
    }

    #[test]
    fn overview_note_lists_missing_columns() {
        let sheets = build_history_sheets(&a_fixture());
        let note = sheets[2].note.as_deref().unwrap();
        assert_eq!(note, MISSING_COLUMNS_NOTE);
        assert!(note.contains("RSI(14)"));
        assert!(note.contains("MACD信号"));
        assert!(note.contains("BOLL位置"));
        // 其它 Sheet 无说明行
        assert_eq!(sheets[0].note, None);
        assert_eq!(sheets[3].note, None);
    }

    #[test]
    fn overview_has_no_fake_zeros() {
        // Q-B：概览只含 7 列真实派生值，不存在为缺席的 3 列补 0 的占位单元格。
        let sheets = build_history_sheets(&a_fixture());
        let o = &sheets[2];
        assert_eq!(o.number_formats.len(), 7);
        assert_eq!(o.rows[0].len(), 7);
        // pct_change 为真实派生（600519 12/11-1 = 0.0909...，非恒 0 占位）
        let positive = o
            .rows
            .iter()
            .any(|r| matches!(&r[4], Cell::Number(v) if *v > 0.0));
        assert!(positive);
    }

    #[test]
    fn combined_sorted_by_date_desc_code_asc() {
        let sheets = build_history_sheets(&a_fixture());
        let combined = &sheets[3];
        assert_eq!(combined.rows.len(), 6);
        let read = |r: &Vec<Cell>| -> (String, String) {
            let date = match &r[0] {
                Cell::Text(s) => s.clone(),
                _ => String::new(),
            };
            let code = match &r[1] {
                Cell::Text(s) => s.clone(),
                _ => String::new(),
            };
            (date, code)
        };
        let pairs: Vec<(String, String)> = combined.rows.iter().map(read).collect();
        assert_eq!(pairs[0], ("2026-11-06".to_string(), "000001".to_string()));
        assert_eq!(pairs[1], ("2026-11-06".to_string(), "600519".to_string()));
        assert_eq!(pairs[2], ("2026-11-05".to_string(), "000001".to_string()));
        assert_eq!(pairs[5], ("2026-11-04".to_string(), "600519".to_string()));
    }

    #[test]
    fn history_sheets_number_formats() {
        let sheets = build_history_sheets(&a_fixture());
        assert_eq!(sheets[0].number_formats.len(), 15);
        assert_eq!(sheets[0].number_formats[0], None);
        assert_eq!(sheets[0].number_formats[3].as_deref(), Some("0.00"));
        assert_eq!(sheets[0].number_formats[7].as_deref(), Some("#,##0"));
        assert_eq!(sheets[0].column_widths.len(), 15);
        assert!(sheets[0].column_widths.iter().all(|w| *w > 0.0));
        // 概览涨跌幅列百分比格式
        assert_eq!(sheets[2].number_formats[4].as_deref(), Some("0.00%"));
        // MA 未达窗口 → Blank（不写假 0）
        assert!(matches!(sheets[0].rows[0][9], Cell::Blank));
    }

    #[test]
    fn stock_sheet_name_truncates_30_chars() {
        assert_eq!(stock_sheet_name("600519", "贵州茅台"), "600519_贵州茅台");
        let long_name = "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥";
        let name = stock_sheet_name("600519", long_name);
        assert_eq!(name.chars().count(), 30);
        assert!(name.starts_with("600519_"));
        // 两个 API 名产出一致
        assert_eq!(name, stock_sheet_title("600519", long_name));
    }
}
