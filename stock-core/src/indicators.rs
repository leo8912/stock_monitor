//! 产物 A 最小可用集的基础指标（阶段 3 / S3-08，纯滚动均值）。
//!
//! 对齐 Python 真源 `services/reporting/export_stocks_to_excel.py` 的
//! `column_order` + `rename` 中文列名与顺序，以及 `market_data_adapter.py:244-245`
//! 的成交额公式 `amount = vol * close * 100`。
//!
//! # 真源既有缺陷 + 有意偏差（§0.4）
//! Python `compute_indicators` 读 `df["volume"]`，而 `MarketDataAdapter` 产出的列名是
//! `vol`，全链路无重命名 → 直连时抛 `KeyError` 被 per-stock except 吞掉，
//! **不存在可逐值对拍的产物 A 基准**。Rust 侧 `KlineBar.volume` 无二义性，
//! MA 一律消费 `bar.volume`，成交额由 [`derived_amount`] 补列；产物 A **只对齐
//! 真源中文列名与列顺序**，不把 `df["volume"]` 行为当验收基准。
//!
//! 另：不复刻真源 `compute_indicators` 的 `if len(df) < 20: return df`（`:32-33`）——
//! 本轮只做 MA 最小集，短样本也产出（前 n-1 项为 `None`），属有意偏差。
//!
//! 本模块**不实现** BOLL / MACD / RSI / 60m Sheet（S3-13 顺延阶段 4）。

use easyquotation::KlineBar;

/// 产物 A 个股 Sheet 15 列（22 列中**可算**的列；去掉 BOLL×3 / MACD×3 / RSI×1）。
pub const HISTORY_HEADERS: [&str; 15] = [
    "日期",
    "股票代码",
    "股票名称",
    "开盘价",
    "收盘价",
    "最高价",
    "最低价",
    "成交量",
    "成交额",
    "MA5",
    "MA10",
    "MA20",
    "MA60",
    "成交量_MA5",
    "成交量_MA20",
];

/// 产物 A 概览 7 列（Q-B：去掉 RSI(14) / MACD信号 / BOLL位置，10→7，**不填假 0**）。
pub const OVERVIEW_HEADERS_A: [&str; 7] = [
    "股票代码",
    "股票名称",
    "最新日期",
    "最新价",
    "今日涨跌幅",
    "成交量(手)",
    "成交额(万)",
];

/// Q-B 缺席列名显式提示（写入概览 Sheet 末行 + CLI 打印）。
pub const MISSING_COLUMNS_NOTE: &str =
    "注：RSI(14) / MACD信号 / BOLL位置 三列顺延阶段 4，本表未包含（未以 0 填充）";

/// `amount = volume * close * 100`（对齐 `market_data_adapter.py:244-245`；
/// `KlineBar` **无 amount 字段**，见 §0.4）。日线 `volume` 单位为手。
pub fn derived_amount(bar: &KlineBar) -> f64 {
    bar.volume * bar.close * 100.0
}

/// 简单滚动均值：`window == 0` 返回全 `None`；前 `window-1` 项为 `None`
/// （对齐 `rolling(n).mean()` 的 NaN）。
pub fn rolling_mean(values: &[f64], window: usize) -> Vec<Option<f64>> {
    if window == 0 {
        return vec![None; values.len()];
    }
    // 逐窗口直接求和：增量 sum += v; sum -= old 在极端量级下会因浮点消减
    // 残留误差（如窗口 2 / [1e16,1,1,1] 得 [5e15,0,0]）。窗口求和复杂度
    // O(n*window)，对本项目的 MA(5/10/20/60) 足够。
    values
        .iter()
        .enumerate()
        .map(|(i, _)| {
            if i + 1 < window {
                None
            } else {
                let start = i + 1 - window;
                let sum: f64 = values[start..=i].iter().sum();
                Some(sum / window as f64)
            }
        })
        .collect()
}

/// `rolling_mean` 的语义别名，供 MA 调用点提升可读性。
pub fn ma(values: &[f64], window: usize) -> Vec<Option<f64>> {
    rolling_mean(values, window)
}

/// 产物 A 个股 Sheet 的一行（15 列）。
#[derive(Debug, Clone, PartialEq)]
pub struct IndicatorRow {
    /// `"%Y-%m-%d"`（对齐 `export_to_excel.py:227-229`）
    pub date: String,
    pub code: String,
    pub name: String,
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    /// 手（`KlineBar.volume`）
    pub volume: f64,
    /// 元（`derived_amount`）
    pub amount: f64,
    pub ma5: Option<f64>,
    pub ma10: Option<f64>,
    pub ma20: Option<f64>,
    pub ma60: Option<f64>,
    pub vol_ma5: Option<f64>,
    pub vol_ma20: Option<f64>,
}

/// 归一化日期到 `"%Y-%m-%d"`：腾讯日线已是 `YYYY-MM-DD`；分钟线带时分秒时
/// 截取前 10 字符（对齐 `pd.to_datetime(...).dt.strftime("%Y-%m-%d")`）。
fn normalize_date(raw: &str) -> String {
    if raw.chars().count() >= 10 {
        raw.chars().take(10).collect()
    } else {
        raw.to_string()
    }
}

/// 由 `KlineBar` 序列（`KlineClient` 返回顺序为**旧→新**）生成行；
/// MA 基于该顺序计算，不先排序（避免改变 rolling 语义）。
pub fn build_history_rows(bars: &[KlineBar], code: &str, name: &str) -> Vec<IndicatorRow> {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let ma5 = ma(&closes, 5);
    let ma10 = ma(&closes, 10);
    let ma20 = ma(&closes, 20);
    let ma60 = ma(&closes, 60);
    let vol_ma5 = ma(&volumes, 5);
    let vol_ma20 = ma(&volumes, 20);

    bars.iter()
        .enumerate()
        .map(|(i, b)| IndicatorRow {
            date: normalize_date(&b.date),
            code: code.to_string(),
            name: name.to_string(),
            open: b.open,
            close: b.close,
            high: b.high,
            low: b.low,
            volume: b.volume,
            amount: derived_amount(b),
            ma5: ma5[i],
            ma10: ma10[i],
            ma20: ma20[i],
            ma60: ma60[i],
            vol_ma5: vol_ma5[i],
            vol_ma20: vol_ma20[i],
        })
        .collect()
}

/// 按日期**降序**排序（产物 A 个股 Sheet / 合并明细，对齐
/// `sort_values("日期", ascending=False)`）。
///
/// 签名由设计 §3.4 定死（`&mut Vec<_>`），显式允许 `clippy::ptr_arg`。
#[allow(clippy::ptr_arg)]
pub fn sort_history_desc(rows: &mut Vec<IndicatorRow>) {
    rows.sort_by(|a, b| b.date.cmp(&a.date));
}

/// `f"{code}_{name}"`，按**字符**截断到 30（禁止字节切；对齐
/// `export_to_excel.py:277-279`）。
pub fn stock_sheet_title(code: &str, name: &str) -> String {
    let full = format!("{code}_{name}");
    if full.chars().count() > 30 {
        full.chars().take(30).collect()
    } else {
        full
    }
}

/// 产物 A 概览行（7 列，Q-B 去 3 列）。
#[derive(Debug, Clone, PartialEq)]
pub struct OverviewRow {
    pub code: String,
    pub name: String,
    pub latest_date: String,
    pub latest_price: f64,
    pub pct_change: f64,
    pub volume_lots: f64,
    pub amount_wan: f64,
}

/// 概览行派生：最新价 = 最新行 `close`；今日涨跌幅 = `(close - prev_close)/prev_close`；
/// 成交量(手) = `volume`（`KlineBar.volume` 单位本就是手）；成交额(万) = `amount/10000`
/// （对齐 `export_to_excel.py:330-379`）。空行序列返回 `None`。
///
/// 内部自行按日期降序挑选最新 / 次新行，不依赖调用方是否已排序。
pub fn build_overview_row(code: &str, name: &str, rows: &[IndicatorRow]) -> Option<OverviewRow> {
    let mut order: Vec<&IndicatorRow> = rows.iter().collect();
    order.sort_by(|a, b| b.date.cmp(&a.date));
    let latest: &IndicatorRow = *order.first()?;
    let prev: &IndicatorRow = if order.len() > 1 { order[1] } else { latest };
    let pct_change = if prev.close != 0.0 {
        (latest.close - prev.close) / prev.close
    } else {
        0.0
    };
    Some(OverviewRow {
        code: code.to_string(),
        name: name.to_string(),
        latest_date: latest.date.clone(),
        latest_price: latest.close,
        pct_change,
        volume_lots: latest.volume,
        amount_wan: latest.amount / 10000.0,
    })
}

/// 概览按「今日涨跌幅」降序（对齐
/// `df_summary.sort_values("今日涨跌幅", ascending=False)`）。
///
/// 签名由设计 §3.4 定死（`&mut Vec<_>`），显式允许 `clippy::ptr_arg`。
#[allow(clippy::ptr_arg)]
pub fn sort_overview_desc(rows: &mut Vec<OverviewRow>) {
    rows.sort_by(|a, b| {
        b.pct_change
            .partial_cmp(&a.pct_change)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn derived_amount_matches_python_formula() {
        let b = bar("2026-10-26", 10.0, 100.0);
        // vol(手) * close * 100 = 元
        assert!((derived_amount(&b) - 100_000.0).abs() < 1e-9);
        let b2 = bar("2026-10-27", 12.5, 3.0);
        assert!((derived_amount(&b2) - 3750.0).abs() < 1e-9);
    }

    #[test]
    fn rolling_mean_short_window_is_none() {
        // window=0 全 None
        assert_eq!(rolling_mean(&[1.0, 2.0], 0), vec![None, None]);
        // 样本不足 window：前 window-1 项 None
        assert_eq!(rolling_mean(&[1.0, 2.0], 5), vec![None, None]);
        // 空输入
        assert!(rolling_mean(&[], 5).is_empty());
        // 不复刻真源 `if len(df) < 20: return df`：短样本仍产出
        let short = rolling_mean(&[1.0, 2.0, 3.0], 2);
        assert_eq!(short, vec![None, Some(1.5), Some(2.5)]);
    }

    #[test]
    fn rolling_mean_avoids_cancellation_error() {
        // 最小复现：窗口 2 / [1e16, 1, 1, 1]，增量滑窗会得到 [5e15, 0, 0]。
        let values = [1e16, 1.0, 1.0, 1.0];
        let m = rolling_mean(&values, 2);
        assert_eq!(m, vec![None, Some(5e15), Some(1.0), Some(1.0)]);
        assert!((m[2].unwrap() - (values[1] + values[2]) / 2.0).abs() < 1e-9);
        assert!((m[3].unwrap() - (values[2] + values[3]) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn rolling_mean_long_stream_matches_window_sum() {
        // 长期滚动：极端值滑出窗口后不得残留消减误差；抽样与直接窗口求和一致。
        let mut values = vec![1e16];
        values.extend(std::iter::repeat_n(1.0, 10_000));
        let m = rolling_mean(&values, 4);
        assert_eq!(m.len(), values.len());
        assert!((m.last().unwrap().unwrap() - 1.0).abs() < 1e-9);
        for i in [4usize, 100, 5000, 10_000] {
            let direct: f64 = values[i - 3..=i].iter().sum::<f64>() / 4.0;
            assert!((m[i].unwrap() - direct).abs() < 1e-9, "i={i}");
        }
    }

    #[test]
    fn ma5_10_20_60_fixed_bars() {
        // 60 根固定 close=1..60，MA(n) 在第 n 根（下标 n-1）应为 (1..n) 平均
        let closes: Vec<f64> = (1..=60).map(|i| i as f64).collect();
        let m5 = ma(&closes, 5);
        let m10 = ma(&closes, 10);
        let m20 = ma(&closes, 20);
        let m60 = ma(&closes, 60);
        assert_eq!(m5[4], Some(3.0));
        assert_eq!(m5[59], Some(58.0));
        assert_eq!(m10[9], Some(5.5));
        assert_eq!(m20[19], Some(10.5));
        assert_eq!(m60[59], Some(30.5));
        for value in m5.iter().take(4) {
            assert_eq!(*value, None);
        }
        assert_eq!(m60.len(), 60);
        assert_eq!(m60[58], None);
    }

    #[test]
    fn vol_ma5_20_fixed_bars() {
        let vols: Vec<f64> = (1..=20).map(|i| (i * 10) as f64).collect();
        let v5 = ma(&vols, 5);
        let v20 = ma(&vols, 20);
        assert_eq!(v5[4], Some(30.0));
        assert_eq!(v5[19], Some(180.0));
        assert_eq!(v20[19], Some(105.0));
        assert_eq!(v20[18], None);
    }

    #[test]
    fn build_history_rows_date_format_and_columns() {
        let bars = vec![
            bar("2026-10-26", 10.0, 100.0),
            bar("2026-10-27 09:30:00", 11.0, 110.0),
            bar("2026-10-28", 12.0, 120.0),
        ];
        let rows = build_history_rows(&bars, "600519", "贵州茅台");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].date, "2026-10-26");
        // 带时分秒的日期被截成 %Y-%m-%d
        assert_eq!(rows[1].date, "2026-10-27");
        assert_eq!(rows[0].code, "600519");
        assert_eq!(rows[0].name, "贵州茅台");
        assert!((rows[0].amount - 100_000.0).abs() < 1e-9);
        // MA 基于原始「旧→新」顺序，不先排序
        assert_eq!(rows[0].ma5, None);
        assert_eq!(rows[2].ma5, None);
        // 15 列顺序与 HISTORY_HEADERS 一一对应
        assert_eq!(HISTORY_HEADERS.len(), 15);
        assert_eq!(HISTORY_HEADERS[0], "日期");
        assert_eq!(HISTORY_HEADERS[8], "成交额");
        assert_eq!(HISTORY_HEADERS[14], "成交量_MA20");
    }

    #[test]
    fn sort_history_desc() {
        let bars = vec![
            bar("2026-10-26", 10.0, 100.0),
            bar("2026-10-28", 12.0, 120.0),
            bar("2026-10-27", 11.0, 110.0),
        ];
        let mut rows = build_history_rows(&bars, "600519", "贵州茅台");
        super::sort_history_desc(&mut rows);
        assert_eq!(rows[0].date, "2026-10-28");
        assert_eq!(rows[1].date, "2026-10-27");
        assert_eq!(rows[2].date, "2026-10-26");
    }

    #[test]
    fn stock_sheet_title_truncates_30_chars() {
        assert_eq!(stock_sheet_title("600519", "贵州茅台"), "600519_贵州茅台");
        // 中文名称按字符截断（不是字节）
        let long_name = "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥";
        let title = stock_sheet_title("600519", long_name);
        assert_eq!(title.chars().count(), 30);
        assert!(title.starts_with("600519_"));
    }

    #[test]
    fn build_overview_row_pct_change_and_units() {
        let bars = vec![
            bar("2026-10-26", 10.0, 100.0),
            bar("2026-10-27", 11.0, 200.0),
        ];
        let rows = build_history_rows(&bars, "600519", "贵州茅台");
        let o = build_overview_row("600519", "贵州茅台", &rows).unwrap();
        assert_eq!(o.code, "600519");
        assert_eq!(o.latest_date, "2026-10-27");
        assert!((o.latest_price - 11.0).abs() < 1e-9);
        assert!((o.pct_change - 0.1).abs() < 1e-9);
        // KlineBar.volume 单位已是“手”，概览成交量直接取原始 K 线值，不再缩小 100 倍。
        assert!((o.volume_lots - 200.0).abs() < 1e-9);
        assert!((o.volume_lots - bars[1].volume).abs() < 1e-9);
        // amount = 200 * 11 * 100 = 220000 元 → /10000 = 22 万
        assert!((o.amount_wan - 22.0).abs() < 1e-9);
        assert!(build_overview_row("600519", "贵州茅台", &[]).is_none());
        // 单行时 prev == latest → 涨跌幅 0
        let one = build_history_rows(&bars[..1], "600519", "贵州茅台");
        let o1 = build_overview_row("600519", "贵州茅台", &one).unwrap();
        assert!((o1.pct_change - 0.0).abs() < 1e-9);
    }

    #[test]
    fn sort_overview_desc() {
        let mut rows = vec![
            OverviewRow {
                code: "a".to_string(),
                name: "甲".to_string(),
                latest_date: "2026-10-27".to_string(),
                latest_price: 1.0,
                pct_change: -0.05,
                volume_lots: 1.0,
                amount_wan: 1.0,
            },
            OverviewRow {
                code: "b".to_string(),
                name: "乙".to_string(),
                latest_date: "2026-10-27".to_string(),
                latest_price: 2.0,
                pct_change: 0.09,
                volume_lots: 2.0,
                amount_wan: 2.0,
            },
            OverviewRow {
                code: "c".to_string(),
                name: "丙".to_string(),
                latest_date: "2026-10-27".to_string(),
                latest_price: 3.0,
                pct_change: 0.0,
                volume_lots: 3.0,
                amount_wan: 3.0,
            },
        ];
        super::sort_overview_desc(&mut rows);
        assert_eq!(rows[0].code, "b");
        assert_eq!(rows[1].code, "c");
        assert_eq!(rows[2].code, "a");
        // Q-B：概览恒 7 列，且不含三个顺延列名
        assert_eq!(OVERVIEW_HEADERS_A.len(), 7);
        for absent in ["RSI(14)", "MACD信号", "BOLL位置"] {
            assert!(!OVERVIEW_HEADERS_A.contains(&absent));
        }
        assert!(MISSING_COLUMNS_NOTE.contains("RSI(14)"));
        assert!(MISSING_COLUMNS_NOTE.contains("MACD信号"));
        assert!(MISSING_COLUMNS_NOTE.contains("BOLL位置"));
    }
}
