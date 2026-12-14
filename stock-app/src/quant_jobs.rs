//! 量化扫描作业链（P0-2 第二步）：真实 K 线 → MACD 柱 → `run_quant_pipeline`。
//!
//! ## 这一步解决什么
//!
//! 第一步只做了调度骨架（`QuantScanDriver`），`is_due` 为真时只记录刻度；
//! `macd.rs` / `boll.rs` 两个纯计算模块都没有生产消费者。
//! 本模块把三者接起来：
//!
//! ```text
//! 自选股代码 → model::fetch_daily_bars（腾讯日线，qfq，350 根）
//!            → macd::macd_histogram（12/26/9，逐值对齐 pandas_ta）
//!            → boll::boll_position_desc（逐字对齐真源 get_bbands_position_desc）
//!            → quant::run_quant_pipeline（L5 编排：扫描 → 评分 → 防抖 → 复盘 → 合并文案）
//! ```
//!
//! ## 关键语义：MACD 柱的 NaN 用 `f64::NAN` 表达
//!
//! 真源 `describe_macd_divergence` 直接读 `df["MACDh_12_26_9"]`，前 33 根是 NaN，
//! 与价格比较时 `NaN < x` / `NaN > x` 恒 `False`，因此这些位置**不会**触发背离。
//! `macd_histogram` 返回 `Vec<Option<f64>>`，本模块转成 `Vec<f64>` 时把 `None` 映射为
//! `f64::NAN`（而不是 `0.0`）。若用 0.0 填充，前 33 根会凭空产生「柱值 0」的假
//! 极值点，背离判定会被静默改写——这是本轮刻意保留的语义点，有单测锁定。
//!
//! ## 有意偏差（如实登记）
//!
//! - `merge_items` 的 `p_info` 用**最后一根日线收盘价**、涨跌幅填 `0.0`；
//!   真源用实时行情（`market_quotes`）。本模块不额外联网，行情由调用方在
//!   需要时自行合并，故此处不伪报实时价。
//! - `prior_states` / `cache_data` / `history_list` / `last_report_marker` 本轮恒为
//!   空 / 默认值：信号防抖缓存与复盘 marker 的持久化不在本步范围内。
//! - 推送仍**只构造不发送**：本模块不触碰任何凭据，不发起任何外发请求。
//!
//! 本模块零网络（取数由调用方注入）、零凭据、零后台线程，可离线单测。

// 方案B迁移过渡：部分访问器未接线，dead_code 先放行。
#![allow(dead_code)]
use std::collections::HashMap;

use easyquotation::KlineBar;

/// 单只标的的扫描结果（供 UI 摘要与日志用）。
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolScan {
    pub symbol: String,
    pub stock_name: String,
    /// 参与计算的日线根数。
    pub bars_len: usize,
    /// 实际产出的信号名（已排序）。
    pub signal_names: Vec<String>,
    /// `intensity_score_for_signals` 的结果。
    pub score: i32,
    /// `min_push_score` 过滤后、且防抖放行的条数。
    pub push_allowed: usize,
    /// 注入的布林位置描述（真源口径）。
    pub pos_desc: String,
}

/// 一次调度刻度的汇总。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScanSummary {
    pub symbols: Vec<SymbolScan>,
    /// 日线不足 `MIN_BARS_FOR_SCAN`（50）而跳过的标的数。
    pub skipped_short: usize,
    /// 取数失败 / 无数据的标的数。
    pub failed: usize,
}

impl ScanSummary {
    /// 总信号条数。
    pub fn signal_count(&self) -> usize {
        self.symbols.iter().map(|s| s.signal_names.len()).sum()
    }

    /// 放行推送条数（仅统计，不外发）。
    pub fn push_allowed(&self) -> usize {
        self.symbols.iter().map(|s| s.push_allowed).sum()
    }

    /// 有信号的标的数。
    pub fn hit_symbols(&self) -> usize {
        self.symbols
            .iter()
            .filter(|s| !s.signal_names.is_empty())
            .count()
    }
}

/// `macd_histogram` 的 `Vec<Option<f64>>` → `Vec<f64>`，
/// `None` 映射为 `f64::NAN`（对齐 pandas 的 NaN 比较语义，见模块文档）。
pub fn macd_hist_aligned(closes: &[f64]) -> Vec<f64> {
    stock_core::macd::macd_histogram(closes)
        .into_iter()
        .map(|v| v.unwrap_or(f64::NAN))
        .collect()
}

/// 由真实日线构造 `PipelineInput`。
///
/// `now_epoch` / `now_cn` 由调用方注入（保持纯函数、可离线单测）。
pub fn build_input(
    symbol: &str,
    stock_name: &str,
    bars: &[KlineBar],
    now_epoch: f64,
    now_cn: &str,
) -> stock_core::PipelineInput {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let macd_hist = macd_hist_aligned(&closes);
    let pos_desc = stock_core::boll::boll_position_desc(&closes);

    // 信号 → 合并文案条目。价格用最后一根收盘价，涨跌幅不伪报（见模块文档）。
    let last_close = closes.last().copied().unwrap_or(0.0);
    let scan = stock_core::scan_daily_snapshot(symbol, bars, &macd_hist, &pos_desc);
    let score = stock_core::intensity_score_for_signals(&scan.signals, scan.bars_len);
    let merge_items: Vec<stock_core::MergeSignalItem> = scan
        .signals
        .iter()
        .map(|sig| stock_core::MergeSignalItem {
            sig_name: sig.name.clone(),
            score,
            is_confluence: false,
            is_priority: false,
            // 注意：quant::PriceInfo 在重导出层叫 QuantPriceInfo
            // （calc::PriceInfo 已占用 PriceInfo 这个名字）。
            p_info: stock_core::QuantPriceInfo {
                price: last_close,
                pct: 0.0,
            },
            audit: stock_core::AuditInfo::default(),
        })
        .collect();

    stock_core::PipelineInput {
        symbol: symbol.to_string(),
        stock_name: stock_name.to_string(),
        closes,
        volumes,
        macd_hist,
        pos_desc,
        now_epoch,
        now_cn: now_cn.to_string(),
        prior_states: Vec::new(),
        cache_data: serde_json::json!({}),
        merge_items,
        history_list: None,
        last_report_marker: None,
    }
}

/// 默认防抖参数（对齐真源 `quant_worker.py` 默认值）。
pub fn default_debounce() -> stock_core::DebounceConfig {
    stock_core::DebounceConfig {
        cooldown_seconds: stock_core::DEFAULT_COOLDOWN_SECONDS,
        score_threshold: stock_core::DEFAULT_SCORE_THRESHOLD,
        min_push_score: stock_core::DEFAULT_MIN_PUSH_SCORE,
    }
}

/// 默认复盘参数（`["11:35","15:05"]` / 30 分钟窗口）。
pub fn default_report_config() -> stock_core::ReportConfig {
    stock_core::ReportConfig {
        report_times: stock_core::DEFAULT_DAILY_REPORT_TIMES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        window_minutes: stock_core::DEFAULT_REPORT_WINDOW_MINUTES,
    }
}

/// 对一批标的跑完整作业链。
///
/// `bars_by_code` 由调用方注入（生产环境是 `model::fetch_daily_bars` 的产物），
/// 因此本函数可离线单测。返回顺序按代码字典序，保证确定性。
pub fn scan_all(
    bars_by_code: &HashMap<String, Vec<KlineBar>>,
    names: &HashMap<String, String>,
    now_epoch: f64,
    now_cn: &str,
) -> ScanSummary {
    let mut summary = ScanSummary::default();
    let mut codes: Vec<&String> = bars_by_code.keys().collect();
    codes.sort();

    for code in codes {
        let bars = &bars_by_code[code];
        if bars.len() < stock_core::MIN_BARS_FOR_SCAN {
            summary.skipped_short += 1;
            continue;
        }
        let name = names
            .get(code)
            .or_else(|| names.get(&stock_core::clean_code(code)))
            .cloned()
            .unwrap_or_else(|| code.clone());
        let input = build_input(code, &name, bars, now_epoch, now_cn);
        let pos_desc = input.pos_desc.clone();
        let output = stock_core::run_quant_pipeline(
            &input,
            &default_debounce(),
            &default_report_config(),
            stock_core::SIGNAL_CACHE_EXPIRY_SECONDS,
        );
        let push_allowed = output.push_outcomes.iter().filter(|(_, o)| o.allow).count();
        summary.symbols.push(SymbolScan {
            symbol: code.clone(),
            stock_name: name,
            bars_len: bars.len(),
            signal_names: output.scan.signals.iter().map(|s| s.name.clone()).collect(),
            score: output.score,
            push_allowed,
            pos_desc,
        });
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: usize, close: f64) -> KlineBar {
        KlineBar {
            date: format!("bar-{i:04}"),
            open: close,
            close,
            high: close + 0.1,
            low: close - 0.1,
            volume: 1000.0,
            extra: Vec::new(),
        }
    }

    fn linear_bars(n: usize, start: f64, step: f64) -> Vec<KlineBar> {
        (0..n).map(|i| bar(i, start + i as f64 * step)).collect()
    }

    #[test]
    fn macd_hist_aligned_uses_nan_not_zero_for_short_series() {
        // n < 34 时 pandas_ta 不产生 MACD 列 → 真源读到 NaN。
        // 用 0.0 填充会凭空造出「柱值 0」的假极值，这里锁定必须是 NaN。
        let closes: Vec<f64> = (0..20).map(|i| 10.0 + i as f64).collect();
        let hist = macd_hist_aligned(&closes);
        assert_eq!(hist.len(), closes.len());
        assert!(hist.iter().all(|v| v.is_nan()), "短序列必须全 NaN");
    }

    #[test]
    fn macd_hist_aligned_keeps_nan_prefix_for_long_series() {
        let closes: Vec<f64> = (0..60).map(|i| 10.0 + i as f64 * 0.1).collect();
        let hist = macd_hist_aligned(&closes);
        assert_eq!(hist.len(), 60);
        // 前 33 根是 NaN（slow+signal-1 = 34 → 首个有效下标 33）。
        assert!(hist[..33].iter().all(|v| v.is_nan()));
        assert!(hist[33..].iter().all(|v| v.is_finite()));
    }

    #[test]
    fn build_input_wires_boll_and_macd_from_bars() {
        let bars = linear_bars(60, 10.0, 0.05);
        let input = build_input("sh600519", "贵州茅台", &bars, 1000.0, "2026-11-24 14:00:00");
        assert_eq!(input.symbol, "sh600519");
        assert_eq!(input.stock_name, "贵州茅台");
        assert_eq!(input.closes.len(), 60);
        assert_eq!(input.volumes.len(), 60);
        assert_eq!(input.macd_hist.len(), 60);
        assert_eq!(input.now_epoch, 1000.0);
        assert_eq!(input.now_cn, "2026-11-24 14:00:00");
        // pos_desc 必须来自真源口径的 BOLL 计算，不是占位串。
        assert!(
            input.pos_desc.contains("上轨阻力")
                || input.pos_desc.contains("下轨支撑")
                || input.pos_desc.contains("中位震荡"),
            "pos_desc 应为真源口径: {:?}",
            input.pos_desc
        );
        assert!(input.prior_states.is_empty());
        assert!(input.history_list.is_none());
    }

    #[test]
    fn scan_all_skips_short_series_and_reports_counts() {
        let mut bars: HashMap<String, Vec<KlineBar>> = HashMap::new();
        bars.insert("sh600519".to_string(), linear_bars(60, 10.0, 0.05));
        bars.insert("sz000001".to_string(), linear_bars(30, 5.0, 0.01));
        let names = HashMap::new();
        let summary = scan_all(&bars, &names, 1000.0, "2026-11-24 14:00:00");
        assert_eq!(summary.skipped_short, 1, "30 根应被跳过");
        assert_eq!(summary.symbols.len(), 1);
        assert_eq!(summary.symbols[0].symbol, "sh600519");
        // 名称缺失时回退为代码本身，不 panic。
        assert_eq!(summary.symbols[0].stock_name, "sh600519");
    }

    #[test]
    fn scan_all_is_deterministic_and_sorted() {
        let mut bars: HashMap<String, Vec<KlineBar>> = HashMap::new();
        for code in ["sz000001", "sh600519", "sh601398"] {
            bars.insert(code.to_string(), linear_bars(60, 10.0, 0.05));
        }
        let names = HashMap::new();
        let a = scan_all(&bars, &names, 1000.0, "2026-11-24 14:00:00");
        let b = scan_all(&bars, &names, 1000.0, "2026-11-24 14:00:00");
        assert_eq!(a, b, "同输入必须同输出");
        let codes: Vec<&str> = a.symbols.iter().map(|s| s.symbol.as_str()).collect();
        let mut sorted = codes.clone();
        sorted.sort();
        assert_eq!(codes, sorted, "输出应按代码字典序");
    }

    #[test]
    fn scan_all_never_panics_on_empty_input() {
        let summary = scan_all(&HashMap::new(), &HashMap::new(), 0.0, "2026-11-24 14:00:00");
        assert_eq!(summary.symbols.len(), 0);
        assert_eq!(summary.skipped_short, 0);
        assert_eq!(summary.signal_count(), 0);
        assert_eq!(summary.push_allowed(), 0);
        assert_eq!(summary.hit_symbols(), 0);
    }
}
