//! 可解释的日线背离研究与事件复盘（Rust 独立规则，不对齐 Python 旧滚动窗口）。
//! 只在摆动点获得右侧窗口确认后才发出信号；不预测价格，不代替策略回测。
//! 计算只读取截至确认日的数据，回测从下一交易日开盘开始。
use easyquotation::KlineBar;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LabRules {
    pub pivot_span: usize,
    pub max_pivot_gap: usize,
    pub atr_period: usize,
    pub price_atr_floor: f64,
    pub hist_atr_floor: f64,
    pub cost_bps: f64,
}
impl Default for LabRules {
    fn default() -> Self {
        Self {
            pivot_span: 3,
            max_pivot_gap: 60,
            atr_period: 14,
            price_atr_floor: 0.5,
            hist_atr_floor: 0.05,
            cost_bps: 15.0,
        }
    }
}
impl LabRules {
    /// 参数只接受有限个档位，防止通过反复扫参把偶然样本包装成规律。
    pub fn sanitize(self) -> Self {
        let nearest = |v: f64, choices: &[f64], fallback: f64| {
            if v.is_finite() {
                *choices
                    .iter()
                    .min_by(|a, b| (v - *a).abs().total_cmp(&(v - *b).abs()))
                    .unwrap_or(&fallback)
            } else {
                fallback
            }
        };
        Self {
            pivot_span: self.pivot_span.clamp(2, 4),
            max_pivot_gap: self.max_pivot_gap.clamp(20, 90),
            atr_period: self.atr_period.clamp(14, 20),
            price_atr_floor: nearest(self.price_atr_floor, &[0.25, 0.5, 1.0], 0.5),
            hist_atr_floor: nearest(self.hist_atr_floor, &[0.05, 0.10, 0.15, 0.25], 0.05),
            cost_bps: if self.cost_bps.is_finite() {
                self.cost_bps.clamp(0.0, 100.0)
            } else {
                15.0
            },
        }
    }
    pub fn version(&self) -> String {
        format!(
            "pivot-divergence-v1/p{}/g{}/a{}/pf{:.2}/hf{:.2}/cost{:.0}bp-per-side",
            self.pivot_span,
            self.max_pivot_gap,
            self.atr_period,
            self.price_atr_floor,
            self.hist_atr_floor,
            self.cost_bps
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivergenceKind {
    Bottom,
    Top,
}
impl DivergenceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bottom => "底背离",
            Self::Top => "顶背离",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Divergence {
    pub kind: DivergenceKind,
    /// 第二个摆点获得确认的日线下标（信号只在此时成立）。
    pub confirmed_index: usize,
    pub signal_date: String,
    pub first_date: String,
    pub second_date: String,
    pub first_index: usize,
    pub second_index: usize,
    pub price1: f64,
    pub price2: f64,
    pub hist1: f64,
    pub hist2: f64,
    pub atr: f64,
}

/// Wilder RSI：返回最后一根的数值；样本不足/数据非有限时不伪造 50。
pub fn rsi_wilder(closes: &[f64], period: usize) -> Option<f64> {
    rsi_series(closes, period).last().copied().flatten()
}
pub fn rsi_series(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; closes.len()];
    if period == 0 || closes.len() <= period || closes.iter().any(|v| !v.is_finite()) {
        return out;
    }
    let (mut gain, mut loss) = (0.0, 0.0);
    for i in 1..=period {
        let d = closes[i] - closes[i - 1];
        if d > 0.0 {
            gain += d;
        } else {
            loss -= d;
        }
    }
    gain /= period as f64;
    loss /= period as f64;
    let value = |g: f64, l: f64| {
        if l == 0.0 {
            if g == 0.0 {
                None
            } else {
                Some(100.0)
            }
        } else {
            Some(100.0 - 100.0 / (1.0 + g / l))
        }
    };
    out[period] = value(gain, loss);
    for i in period + 1..closes.len() {
        let d = closes[i] - closes[i - 1];
        gain = (gain * (period - 1) as f64 + d.max(0.0)) / period as f64;
        loss = (loss * (period - 1) as f64 + (-d).max(0.0)) / period as f64;
        out[i] = value(gain, loss);
    }
    out
}

/// Wilder ATR，True Range 含前收盘跳空。首个有效值在索引 period。
pub fn atr_wilder(bars: &[KlineBar], period: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; bars.len()];
    if period == 0 || bars.len() <= period {
        return out;
    }
    let mut tr = vec![0.0; bars.len()];
    for i in 1..bars.len() {
        let b = &bars[i];
        let p = bars[i - 1].close;
        if !(b.high.is_finite() && b.low.is_finite() && p.is_finite()) || b.high < b.low {
            return out;
        }
        tr[i] = (b.high - b.low)
            .max((b.high - p).abs())
            .max((b.low - p).abs());
    }
    let mut atr = tr[1..=period].iter().sum::<f64>() / period as f64;
    out[period] = Some(atr);
    for i in period + 1..bars.len() {
        atr = (atr * (period - 1) as f64 + tr[i]) / period as f64;
        out[i] = Some(atr);
    }
    out
}

fn is_low(bars: &[KlineBar], i: usize, span: usize) -> bool {
    let v = bars[i].low;
    v.is_finite()
        && (1..=span)
            .all(|k| i >= k && i + k < bars.len() && v < bars[i - k].low && v < bars[i + k].low)
}
fn is_high(bars: &[KlineBar], i: usize, span: usize) -> bool {
    let v = bars[i].high;
    v.is_finite()
        && (1..=span)
            .all(|k| i >= k && i + k < bars.len() && v > bars[i - k].high && v > bars[i + k].high)
}

/// 扫描历史确认事件。事件的时间是第二摆点的确认日，而不是事后挑出的低点当日。
pub fn scan_divergences(bars: &[KlineBar], rules: &LabRules) -> Vec<Divergence> {
    let rules = rules.sanitize();
    let n = bars.len();
    let span = rules.pivot_span;
    if n <= span * 2 + 1 {
        return Vec::new();
    }
    let hist = crate::macd::macd_histogram(&bars.iter().map(|b| b.close).collect::<Vec<_>>());
    let atr = atr_wilder(bars, rules.atr_period);
    let mut out = Vec::new();
    for p2 in span..n - span {
        if let Some(prev) = (p2.saturating_sub(rules.max_pivot_gap)..p2.saturating_sub(span))
            .rev()
            .find(|&i| is_low(bars, i, span))
        {
            let Some(a) = atr[p2] else { continue };
            let (Some(h1), Some(h2)) = (hist[prev], hist[p2]) else {
                continue;
            };
            if h1.is_finite()
                && h2.is_finite()
                && a.is_finite()
                && a > 0.0
                && h1 < 0.0
                && h2 < 0.0
                && bars[prev].low - bars[p2].low >= rules.price_atr_floor * a
                && h2 - h1 >= rules.hist_atr_floor * a
            {
                let t = p2 + span;
                out.push(Divergence {
                    kind: DivergenceKind::Bottom,
                    confirmed_index: t,
                    signal_date: bars[t].date.clone(),
                    first_date: bars[prev].date.clone(),
                    second_date: bars[p2].date.clone(),
                    first_index: prev,
                    second_index: p2,
                    price1: bars[prev].low,
                    price2: bars[p2].low,
                    hist1: h1,
                    hist2: h2,
                    atr: a,
                });
            }
        }
        if let Some(prev) = (p2.saturating_sub(rules.max_pivot_gap)..p2.saturating_sub(span))
            .rev()
            .find(|&i| is_high(bars, i, span))
        {
            let Some(a) = atr[p2] else { continue };
            let (Some(h1), Some(h2)) = (hist[prev], hist[p2]) else {
                continue;
            };
            if h1.is_finite()
                && h2.is_finite()
                && a.is_finite()
                && a > 0.0
                && h1 > 0.0
                && h2 > 0.0
                && bars[p2].high - bars[prev].high >= rules.price_atr_floor * a
                && h1 - h2 >= rules.hist_atr_floor * a
            {
                let t = p2 + span;
                out.push(Divergence {
                    kind: DivergenceKind::Top,
                    confirmed_index: t,
                    signal_date: bars[t].date.clone(),
                    first_date: bars[prev].date.clone(),
                    second_date: bars[p2].date.clone(),
                    first_index: prev,
                    second_index: p2,
                    price1: bars[prev].high,
                    price2: bars[p2].high,
                    hist1: h1,
                    hist2: h2,
                    atr: a,
                });
            }
        }
    }
    out
}

/// 尚未形成第二个确认摆点的雏形，仅用于观察，不得当成已确认事件或触发提醒。
pub fn pending_candidate(bars: &[KlineBar], rules: &LabRules) -> Option<DivergenceKind> {
    let rules = rules.sanitize();
    let n = bars.len();
    let span = rules.pivot_span;
    if n < span * 2 + rules.atr_period + 2 {
        return None;
    }
    let last = n - 1;
    let hist = crate::macd::macd_histogram(&bars.iter().map(|b| b.close).collect::<Vec<_>>());
    let atr = atr_wilder(bars, rules.atr_period);
    let h2 = hist[last]?;
    let a = atr[last]?;
    let c = bars[last].close;
    if !a.is_finite() || a <= 0.0 || !h2.is_finite() {
        return None;
    }
    let first = last.saturating_sub(rules.max_pivot_gap.max(span + 1));
    if let Some(p) = (first..=last - span).rev().find(|&i| is_low(bars, i, span)) {
        if let Some(h1) = hist[p] {
            if h1 < 0.0
                && h2 < 0.0
                && bars[p].low - c >= rules.price_atr_floor * a
                && h2 - h1 >= rules.hist_atr_floor * a
            {
                return Some(DivergenceKind::Bottom);
            }
        }
    }
    if let Some(p) = (first..=last - span)
        .rev()
        .find(|&i| is_high(bars, i, span))
    {
        if let Some(h1) = hist[p] {
            if h1 > 0.0
                && h2 > 0.0
                && c - bars[p].high >= rules.price_atr_floor * a
                && h1 - h2 >= rules.hist_atr_floor * a
            {
                return Some(DivergenceKind::Top);
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct EventOutcome {
    pub signal: Divergence,
    pub entry_date: Option<String>,
    pub entry_price: Option<f64>,
    pub exit_date: Option<String>,
    pub exit_price: Option<f64>,
    pub gross_return_pct: Option<f64>,
    pub net_return_pct: Option<f64>,
    pub benchmark_return_pct: Option<f64>,
    pub excess_pct: Option<f64>,
    pub max_adverse_pct: Option<f64>,
    pub max_favourable_pct: Option<f64>,
}
impl EventOutcome {
    pub fn evaluated(&self) -> bool {
        self.net_return_pct.is_some()
    }
}

#[derive(Clone, Debug, Default)]
pub struct BacktestReport {
    pub events: Vec<EventOutcome>,
    pub evaluated: usize,
    pub pending: usize,
    pub wins: usize,
    pub win_rate_pct: Option<f64>,
    pub mean_net_pct: Option<f64>,
    pub median_net_pct: Option<f64>,
    pub mean_benchmark_pct: Option<f64>,
    pub mean_excess_pct: Option<f64>,
    pub worst_adverse_pct: Option<f64>,
    pub best_favourable_pct: Option<f64>,
}

/// 单信号事件复盘，不是完整策略回测。下一日开盘成交，持有 horizon 根日线后收盘退出；
/// 两端按同一固定成本扣除；指数仅按日期对齐计算同期开盘到收盘的基准。
pub fn review_events(
    bars: &[KlineBar],
    benchmark: &[KlineBar],
    horizon: usize,
    rules: &LabRules,
) -> BacktestReport {
    let rules = rules.sanitize();
    let horizon = horizon.clamp(1, 30);
    let signals = scan_divergences(bars, &rules);
    let mut events = Vec::with_capacity(signals.len());
    for signal in signals {
        let mut e = EventOutcome {
            signal: signal.clone(),
            entry_date: None,
            entry_price: None,
            exit_date: None,
            exit_price: None,
            gross_return_pct: None,
            net_return_pct: None,
            benchmark_return_pct: None,
            excess_pct: None,
            max_adverse_pct: None,
            max_favourable_pct: None,
        };
        let entry_idx = signal.confirmed_index + 1;
        if let (Some(entry_bar), Some(exit_bar)) =
            (bars.get(entry_idx), bars.get(entry_idx + horizon - 1))
        {
            let entry = entry_bar.open;
            let exit = exit_bar.close;
            if entry.is_finite() && entry > 0.0 && exit.is_finite() {
                e.entry_date = Some(entry_bar.date.clone());
                e.entry_price = Some(entry);
                e.exit_date = Some(exit_bar.date.clone());
                e.exit_price = Some(exit);
                let one_way = rules.cost_bps / 10000.0;
                let gross = (exit / entry - 1.0) * 100.0;
                let net = (exit * (1.0 - one_way) / (entry * (1.0 + one_way)) - 1.0) * 100.0;
                if !gross.is_finite() || !net.is_finite() || exit <= 0.0 {
                    events.push(e);
                    continue;
                }
                e.gross_return_pct = Some(gross);
                e.net_return_pct = Some(net);
                let mut mae = 0.0_f64;
                let mut mfe = 0.0_f64;
                for b in &bars[entry_idx..=entry_idx + horizon - 1] {
                    mae = mae.min((b.low / entry - 1.0) * 100.0);
                    mfe = mfe.max((b.high / entry - 1.0) * 100.0);
                }
                e.max_adverse_pct = Some(mae);
                e.max_favourable_pct = Some(mfe);
                if let (Some(bi), Some(bo)) = (
                    benchmark.iter().find(|b| b.date == entry_bar.date),
                    benchmark.iter().find(|b| b.date == exit_bar.date),
                ) {
                    if bi.open.is_finite() && bi.open > 0.0 && bo.close.is_finite() {
                        let br = (bo.close / bi.open - 1.0) * 100.0;
                        e.benchmark_return_pct = Some(br);
                        e.excess_pct = Some(net - br);
                    }
                }
            }
        }
        events.push(e);
    }
    let nets: Vec<f64> = events.iter().filter_map(|e| e.net_return_pct).collect();
    let evaluated = nets.len();
    let wins = nets.iter().filter(|v| **v > 0.0).count();
    let mean = |xs: &[f64]| {
        xs.len()
            .checked_sub(1)
            .map(|_| xs.iter().sum::<f64>() / xs.len() as f64)
    };
    let median = |xs: &[f64]| {
        if xs.is_empty() {
            None
        } else {
            let mut s = xs.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            if s.len().is_multiple_of(2) {
                Some((s[s.len() / 2 - 1] + s[s.len() / 2]) / 2.0)
            } else {
                Some(s[s.len() / 2])
            }
        }
    };
    let benchmarks: Vec<f64> = events
        .iter()
        .filter_map(|e| e.benchmark_return_pct)
        .collect();
    let excess: Vec<f64> = events.iter().filter_map(|e| e.excess_pct).collect();
    BacktestReport {
        evaluated,
        pending: events.len() - evaluated,
        wins,
        win_rate_pct: mean(&nets).map(|_| wins as f64 / evaluated as f64 * 100.0),
        mean_net_pct: mean(&nets),
        median_net_pct: median(&nets),
        mean_benchmark_pct: mean(&benchmarks),
        mean_excess_pct: mean(&excess),
        worst_adverse_pct: events
            .iter()
            .filter_map(|e| e.max_adverse_pct)
            .reduce(f64::min),
        best_favourable_pct: events
            .iter()
            .filter_map(|e| e.max_favourable_pct)
            .reduce(f64::max),
        events,
    }
}
