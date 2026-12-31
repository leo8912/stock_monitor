//! MACD 柱计算——逐值对齐真源 pandas_ta（`df.ta.macd()` 的 `MACDh_12_26_9`）。
//!
//! ## 口径来源（P0-2 第二步，golden 已由测试独立重算放行）
//!
//! 真源 `stock_monitor/.../quant_indicators.py:54-62` 走 `df.ta.macd(append=True)`
//! 取 `MACDh_12_26_9` 列。pandas_ta 实现（`pandas_ta/momentum/macd.py:44-71`
//! 与 `pandas_ta/overlap/ema.py:44-66`）在本机 py3.13 / pandas 3.0.2 /
//! pandas_ta（talib 未安装，走纯 pandas 路径）下口径为：
//!
//! - `ema(close, length)`，`presma=True` / `adjust=False`（TA-Lib 风格）：
//!   前 `length` 根取 SMA 放在第 `length-1` 位，前 `length-1` 位为 NaN，
//!   再自该位起 `ewm(span=length, adjust=False)` 递推
//!   `y[i] = alpha*x[i] + (1-alpha)*y[i-1]`，`alpha = 2/(length+1)`。
//! - `macd = ema(close, fast) - ema(close, slow)`（fast=12, slow=26）。
//! - `signal = ema(macd[first_valid_index():], signal)`（signal=9；
//!   对从 macd 首个有效值起的子序列重新做 presma ema）。
//! - `histogram = macd - signal`（按原下标对齐）。
//! - `v_series(close, slow+signal-1=34)`：序列长度 < 34 时 pandas_ta
//!   直接返回 None、不产生任何列 → 三列全 None（真源拒绝短序列）。
//!
//! 本模块只实现纯计算，不做任何网络 / 凭据 / 副作用；
//! golden 基准见 `out/macd_golden/macd_hist_golden.json`（5 case）。

/// MACD 三线的逐点结果；`None` 表示 pandas_ta 的 NaN 位置。
#[derive(Debug, Clone, PartialEq)]
pub struct MacdResult {
    pub macd_line: Vec<Option<f64>>,
    pub signal_line: Vec<Option<f64>>,
    pub histogram: Vec<Option<f64>>,
}

/// pandas_ta `ema(close, length, presma=True, adjust=False)` 的 Rust 对齐实现。
///
/// 长度不足 `length` 时返回全 `None`（对齐 `v_series` 拒绝）。
fn ema_presma(values: &[f64], length: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if length == 0 || n < length {
        return out;
    }
    // presma：前 length 根 SMA 放第 length-1 位。
    let sma: f64 = values[..length].iter().sum::<f64>() / length as f64;
    let alpha = 2.0 / (length as f64 + 1.0);
    let mut prev = sma;
    out[length - 1] = Some(prev);
    for i in length..n {
        // ewm(span=length, adjust=False) 递推；顺序与 pandas 一致。
        let v = alpha * values[i] + (1.0 - alpha) * prev;
        prev = v;
        out[i] = Some(v);
    }
    out
}

/// 计算 MACD 三线（fast/slow/signal 任意，默认组合见 [`macd_histogram`]）。
///
/// 当 `closes.len() < slow + signal - 1` 时对齐真源返回三列全 `None`。
pub fn macd(closes: &[f64], fast: usize, slow: usize, signal: usize) -> MacdResult {
    let n = closes.len();
    let min_len = slow + signal - 1;
    if fast == 0 || slow == 0 || signal == 0 || n < min_len {
        return MacdResult {
            macd_line: vec![None; n],
            signal_line: vec![None; n],
            histogram: vec![None; n],
        };
    }

    let fastma = ema_presma(closes, fast);
    let slowma = ema_presma(closes, slow);
    // macd = fastma - slowma（两者皆有值才有输出）。
    let macd_line: Vec<Option<f64>> = (0..n)
        .map(|i| match (fastma[i], slowma[i]) {
            (Some(f), Some(s)) => Some(f - s),
            _ => None,
        })
        .collect();

    // signal：macd 从首个有效值起做 presma ema9，再对齐回原下标。
    let fvi = macd_line.iter().position(|v| v.is_some()).unwrap_or(n);
    let macd_fvi: Vec<f64> = macd_line[fvi..].iter().map(|v| v.unwrap_or(0.0)).collect();
    let signal_ema = ema_presma(&macd_fvi, signal);
    let mut signal_line = vec![None; n];
    for (j, v) in signal_ema.into_iter().enumerate() {
        if let Some(x) = v {
            if fvi + j < n {
                signal_line[fvi + j] = Some(x);
            }
        }
    }

    // histogram = macd - signal（按原下标对齐）。
    let histogram: Vec<Option<f64>> = (0..n)
        .map(|i| match (macd_line[i], signal_line[i]) {
            (Some(m), Some(s)) => Some(m - s),
            _ => None,
        })
        .collect();

    MacdResult {
        macd_line,
        signal_line,
        histogram,
    }
}

/// 默认 12/26/9 组合的 MACD 柱（供量化扫描接入用）。
pub fn macd_histogram(closes: &[f64]) -> Vec<Option<f64>> {
    macd(closes, 12, 26, 9).histogram
}

#[cfg(test)]
mod tests {
    use super::*;

    // 编译期嵌入 golden 基准，避免依赖运行时工作目录。
    const GOLDEN: &str = include_str!("../../out/macd_golden/macd_hist_golden.json");

    /// 逐值比较：None 对 None；Some 用「绝对+相对」混合容差
    /// （接近 0 的柱值用绝对容差 1e-9，其余用相对容差 1e-9）。
    fn value_close(a: Option<f64>, b: Option<f64>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * y.abs().max(1.0),
            _ => false,
        }
    }

    #[test]
    fn macd_golden_all_cases_match() {
        let doc: serde_json::Value = serde_json::from_str(GOLDEN).expect("golden JSON 可解析");
        let params = &doc["params"];
        let fast = params["fast"].as_u64().unwrap() as usize;
        let slow = params["slow"].as_u64().unwrap() as usize;
        let signal = params["signal"].as_u64().unwrap() as usize;
        let cases = doc["cases"].as_array().expect("cases 是数组");
        assert_eq!(cases.len(), 5, "golden 应有 5 个 case");

        for case in cases {
            let name = case["name"].as_str().unwrap();
            let closes: Vec<f64> = case["closes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let got = macd(&closes, fast, slow, signal);
            for (field, actual) in [
                ("macd_line", &got.macd_line),
                ("signal_line", &got.signal_line),
                ("histogram", &got.histogram),
            ] {
                let expected: Vec<Option<f64>> = case[field]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64())
                    .collect();
                assert_eq!(actual.len(), expected.len(), "{name} {field} 长度不符");
                for (i, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
                    assert!(
                        value_close(*a, *e),
                        "{name} {field} idx{i}: got={a:?} expected={e:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn macd_short_sequence_is_all_none_like_pandas_ta() {
        // pandas_ta v_series(close, slow+signal-1=34)：n<34 拒绝 → 三列全 None。
        let closes: Vec<f64> = (0..20).map(|i| 50.0 + i as f64 * 0.5).collect();
        let got = macd(&closes, 12, 26, 9);
        assert!(got.macd_line.iter().all(|v| v.is_none()));
        assert!(got.signal_line.iter().all(|v| v.is_none()));
        assert!(got.histogram.iter().all(|v| v.is_none()));
    }

    #[test]
    fn macd_default_histogram_matches_full_macd() {
        let closes: Vec<f64> = (0..40).map(|i| 100.0 + (i as f64).sin()).collect();
        assert_eq!(macd_histogram(&closes), macd(&closes, 12, 26, 9).histogram);
    }
}
