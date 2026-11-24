//! 布林带位置描述——逐字对齐真源 `get_bbands_position_desc`。
//!
//! ## 口径来源
//!
//! 真源 `stock_monitor/core/engine/quant_indicators.py:288-316`：
//!
//! ```python
//! tmp.ta.bbands(length=20, std=2, append=True)   # 列名 BBL_20_2.0_2.0 等
//! bbl / bbu / bbb = [c for c in tmp.columns if c.startswith(...)]
//! if not bbl or not bbu:
//!     return " 🟡 中位震荡"
//! c = tmp["close"].iloc[-1]
//! is_sq = len(tmp) >= 100 and bbb and tmp[bbb[0]].iloc[-1] <= tmp[bbb[0]].iloc[-100:].min() * 1.05
//! sq = "-变盘" if is_sq else ""
//! if c <= lower_band * 1.008:      return f" 🟢 下轨支撑{sq}"
//! elif c >= upper_band * 0.992:    return f" 🔴 上轨阻力{sq}"
//! else:                            return f" 🟡 中位震荡{sq}"
//! ```
//!
//! ## 关键：真源实际生效的是 `pandas_ta_classic`（不是 `pandas_ta`）
//!
//! 真源 `QuantEngine._ensure_ta_active`（`quant_engine.py:603-611`）先
//! `import pandas_ta_classic`、失败才退回 `import pandas_ta`。本机两个包都装了
//! （classic 0.4.47 / pandas_ta 0.4.71b0），**实际注册 `df.ta` 访问器的是 classic**，
//! 已实测 `pd.DataFrame.ta.__module__ == 'pandas_ta_classic.core'`。
//! 两者的 `bbands` 默认 `ddof` 不同：
//!
//! | 包 | 版本 | `ddof` 默认 | 列名 |
//! |---|---|---|---|
//! | `pandas_ta_classic`（**真源生效**） | 0.4.47 | **0** | `BBL_20_2.0` |
//! | `pandas_ta`（未被真源使用） | 0.4.71b0 | 1 | `BBL_20_2.0_2.0` |
//!
//! 本模块对齐的是 **classic 0.4.47** 口径（`pandas_ta_classic/volatility/bbands.py:15`：
//! `ddof: int = 0`）。若误按 `pandas_ta` 的 ddof=1 实现，中位/上轨判定会整体偏移
//! （实测 `n60_mid` 用例：ddof=0 → 🔴 上轨阻力；ddof=1 → 🟡 中位震荡，方向相反）。
//!
//! ## 计算口径（classic，talib 未安装，走纯 pandas 路径）
//!
//! - `ddof = 0`（`variance` 用 `rolling(20, min_periods=20).var(0)`，总体方差）。
//! - `mamode = "sma"`，`mid = rolling(20).mean()`（`nb_sma` = 卷积等权均值）。
//! - `std = sqrt(var)`，`lower = mid - 2*std`，`upper = mid + 2*std`。
//! - `bandwidth = 100 * non_zero_range(upper, lower) / mid`；
//!   `non_zero_range` 在 `upper - lower == 0` 时加 `sys.float_info.epsilon`
//!   （即 `f64::EPSILON`），因此**全平序列的 BBB 是 2.22e-15 而非 0**。
//! - `v_series(close, 20)`：样本数 < 20 时 pandas_ta 直接返回 `None`、
//!   不产生任何 BB 列 → 真源走 `not bbl` 分支返回中位震荡。
//!
//! ## 边界（已由 `out/qa_boll_edge.py` 在真源上实测确认）
//!
//! - 空序列 / 1 根 / 19 根 → `" 🟡 中位震荡"`（无 BB 列）。
//! - 缺 `close` 列 → pandas_ta 打印 `[X] Column 'close' not found`、
//!   `bbands` 收到 `None` 后返回 `self._df`，同样无 BB 列 → 中位震荡。
//!   Rust 侧以「空 `closes`」等价表达该分支（见 [`boll_position_desc`]）。
//! - 真源 `except` 分支返回空串 `""`；纯计算下不可达，Rust 侧不复刻。
//!
//! 本模块只做纯计算，零网络 / 零凭据 / 零副作用。

/// 布林带三轨 + 带宽（`None` 表示 pandas_ta 的 NaN 位置）。
#[derive(Debug, Clone, PartialEq)]
pub struct BollBands {
    pub lower: Vec<Option<f64>>,
    pub mid: Vec<Option<f64>>,
    pub upper: Vec<Option<f64>>,
    /// `100 * (upper - lower) / mid`，含 `non_zero_range` 的 epsilon 补偿。
    pub bandwidth: Vec<Option<f64>>,
}

/// 真源固定的布林带参数：`length=20`、`std=2`（见 `quant_indicators.py:293`）。
pub const BOLL_LENGTH: usize = 20;
/// 上下轨的标准差倍数。
pub const BOLL_STD: f64 = 2.0;

/// pandas `rolling(window, min_periods=window).var(ddof=0)` 的**总体**方差
/// （前 `window-1` 项为 `None`）。
///
/// `ddof=0` 对齐 `pandas_ta_classic 0.4.47`（真源实际生效的包），
/// 除数是 `N` 而非 `N-1`。
fn rolling_var_ddof0(values: &[f64], window: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if window == 0 || n < window {
        return out;
    }
    for i in (window - 1)..n {
        let win = &values[i + 1 - window..=i];
        let mean = win.iter().sum::<f64>() / window as f64;
        let ss: f64 = win.iter().map(|v| (v - mean) * (v - mean)).sum();
        out[i] = Some(ss / window as f64);
    }
    out
}

/// `pandas_ta_classic.bbands(length=20, std=2, ddof=0, mamode="sma")`。
///
/// 样本数 < 20 时全部返回空 `Vec`（对齐 pandas_ta 不产生 BB 列）。
pub fn bbands(closes: &[f64]) -> BollBands {
    let n = closes.len();
    if n < BOLL_LENGTH {
        return BollBands {
            lower: Vec::new(),
            mid: Vec::new(),
            upper: Vec::new(),
            bandwidth: Vec::new(),
        };
    }
    let mid = crate::indicators::rolling_mean(closes, BOLL_LENGTH);
    let var = rolling_var_ddof0(closes, BOLL_LENGTH);

    let mut lower = vec![None; n];
    let mut upper = vec![None; n];
    let mut bandwidth = vec![None; n];
    for i in 0..n {
        let (Some(m), Some(v)) = (mid[i], var[i]) else {
            continue;
        };
        let std = v.sqrt();
        let lo = m - BOLL_STD * std;
        let hi = m + BOLL_STD * std;
        lower[i] = Some(lo);
        upper[i] = Some(hi);
        // non_zero_range(upper, lower)：diff 为 0 时加 sys.float_info.epsilon。
        let mut diff = hi - lo;
        if diff == 0.0 {
            diff += f64::EPSILON;
        }
        bandwidth[i] = Some(100.0 * diff / m);
    }
    BollBands {
        lower,
        mid,
        upper,
        bandwidth,
    }
}

/// 真源 `get_bbands_position_desc` 的逐字移植。
///
/// 返回值含**前导空格**，与真源 f-string 一致（`" 🟢 下轨支撑-变盘"`）。
/// 空 `closes` / 不足 20 根 → `" 🟡 中位震荡"`（真源无 BB 列分支）。
pub fn boll_position_desc(closes: &[f64]) -> String {
    let bands = bbands(closes);
    if bands.lower.is_empty() || bands.upper.is_empty() {
        return " 🟡 中位震荡".to_string();
    }
    let n = closes.len();
    let last = n - 1;
    let (Some(lower), Some(upper)) = (bands.lower[last], bands.upper[last]) else {
        return " 🟡 中位震荡".to_string();
    };

    // is_sq：len >= 100 且 BBB 末值 <= 近 100 根 BBB 最小值 * 1.05。
    let is_sq = if n >= 100 {
        match bands.bandwidth[last] {
            Some(bw_last) => {
                let start = n.saturating_sub(100);
                let min_bw = bands.bandwidth[start..]
                    .iter()
                    .filter_map(|v| *v)
                    .fold(f64::INFINITY, f64::min);
                min_bw.is_finite() && bw_last <= min_bw * 1.05
            }
            None => false,
        }
    } else {
        false
    };
    let sq = if is_sq { "-变盘" } else { "" };

    let c = closes[last];
    if c <= lower * 1.008 {
        format!(" 🟢 下轨支撑{sq}")
    } else if c >= upper * 0.992 {
        format!(" 🔴 上轨阻力{sq}")
    } else {
        format!(" 🟡 中位震荡{sq}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 编译期嵌入 golden 基准（由 scripts/gen_boll_golden.py 从真源直接产出）。
    const GOLDEN: &str = include_str!("../../out/boll_golden/boll_pos_desc_golden.json");

    #[test]
    fn boll_position_desc_matches_golden_all_cases() {
        let doc: serde_json::Value = serde_json::from_str(GOLDEN).expect("golden JSON 可解析");
        let cases = doc["cases"].as_array().expect("cases 是数组");
        assert!(!cases.is_empty(), "golden 不应为空");

        for case in cases {
            let name = case["name"].as_str().unwrap();
            let closes: Vec<f64> = case["closes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let expected = case["desc"].as_str().unwrap();
            assert_eq!(
                boll_position_desc(&closes),
                expected,
                "{name}: n={} 位置描述不符",
                closes.len()
            );
        }
    }

    #[test]
    fn boll_bands_short_series_is_empty_like_pandas_ta() {
        // v_series(close, 20)：< 20 根时 pandas_ta 不产生 BB 列。
        for n in [0usize, 1, 19] {
            let closes: Vec<f64> = (0..n).map(|i| 10.0 + i as f64 * 0.1).collect();
            let b = bbands(&closes);
            assert!(b.lower.is_empty(), "n={n} 不应有 BBL");
            assert!(b.mid.is_empty(), "n={n} 不应有 BBM");
            assert!(b.upper.is_empty(), "n={n} 不应有 BBU");
            assert!(b.bandwidth.is_empty(), "n={n} 不应有 BBB");
            assert_eq!(boll_position_desc(&closes), " 🟡 中位震荡");
        }
    }

    #[test]
    fn boll_bands_first_valid_index_is_length_minus_one() {
        let closes: Vec<f64> = (0..30).map(|i| 1.0 + i as f64).collect();
        let b = bbands(&closes);
        assert_eq!(b.mid.len(), 30);
        for i in 0..(BOLL_LENGTH - 1) {
            assert!(b.lower[i].is_none(), "idx{i} 应为 None");
            assert!(b.mid[i].is_none(), "idx{i} 应为 None");
            assert!(b.upper[i].is_none(), "idx{i} 应为 None");
            assert!(b.bandwidth[i].is_none(), "idx{i} 应为 None");
        }
        assert!(b.mid[BOLL_LENGTH - 1].is_some());
        assert!(b.lower[29].is_some());
    }

    #[test]
    fn boll_bands_flat_series_uses_epsilon_like_non_zero_range() {
        // 全平序列 upper == lower → non_zero_range 加 f64::EPSILON，
        // BBB = 100 * EPSILON / mid = 2.22e-15（不是 0）。
        let closes = vec![10.0f64; 100];
        let b = bbands(&closes);
        let bw = b.bandwidth[99].expect("末位有值");
        let expected = 100.0 * f64::EPSILON / 10.0;
        assert!(
            (bw - expected).abs() <= 1e-30,
            "BBB 应含 epsilon 补偿: got={bw:?} expected={expected:?}"
        );
        assert_eq!(b.lower[99], Some(10.0));
        assert_eq!(b.upper[99], Some(10.0));
    }
}
