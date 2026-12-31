//! 指标观察业务：规则预设、持有期、保存的选择与板块过滤。
//!
//! 指标观察规则独立于 UI 栈，让后台提醒（indicator_scan）与弹窗共用同一份业务定义。

use stock_core::indicator_lab::LabRules;

pub(crate) struct Preset {
    pub name: &'static str,
    pub note: &'static str,
    pub rules: LabRules,
}

pub(crate) const PRESETS: [Preset; 3] = [
    Preset {
        name: "均衡",
        note: "摆点3 · 价差≥0.5 ATR · 柱差≥0.05 ATR · 单边成本0.15%",
        rules: LabRules {
            pivot_span: 3,
            max_pivot_gap: 60,
            atr_period: 14,
            price_atr_floor: 0.5,
            hist_atr_floor: 0.05,
            cost_bps: 15.0,
        },
    },
    Preset {
        name: "谨慎",
        note: "摆点3 · 价差≥1.0 ATR · 柱差≥0.10 ATR · 单边成本0.15%",
        rules: LabRules {
            pivot_span: 3,
            max_pivot_gap: 60,
            atr_period: 14,
            price_atr_floor: 1.0,
            hist_atr_floor: 0.10,
            cost_bps: 15.0,
        },
    },
    Preset {
        name: "灵敏",
        note: "摆点2 · 价差≥0.25 ATR · 柱差≥0.05 ATR · 单边成本0.15%",
        rules: LabRules {
            pivot_span: 2,
            max_pivot_gap: 60,
            atr_period: 14,
            price_atr_floor: 0.25,
            hist_atr_floor: 0.05,
            cost_bps: 15.0,
        },
    },
];
pub(crate) const HORIZONS: [usize; 4] = [3, 5, 10, 20];
pub(crate) const CAVEAT: &str = "口径：第二摆点等右侧K线确认后，才在确认日收盘记录事件；假设下一交易日开盘进入、持有H个日线周期后收盘退出，按单边固定成本在买入和卖出两端分别扣除。使用前复权日线，未模拟滑点、停牌、涨跌停，不含仓位、加减仓和止损；历史样本不等于未来，仅供观察复盘，不构成买卖建议。";

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedChoice {
    pub preset: usize,
    pub horizon: usize,
}
impl Default for SavedChoice {
    fn default() -> Self {
        Self {
            preset: 0,
            horizon: 1,
        }
    }
}

pub(crate) fn is_supported_code(code: &str) -> bool {
    let lower = code.to_ascii_lowercase();
    (lower.starts_with("sh") || lower.starts_with("sz") || lower.starts_with("bj"))
        && !crate::model::is_index_code(&lower)
}

fn rules_path() -> std::path::PathBuf {
    crate::config::data_dir().join("indicator_lab_rules.json")
}

pub(crate) fn load_choice() -> SavedChoice {
    std::fs::read_to_string(rules_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .map(|c: SavedChoice| SavedChoice {
            preset: c.preset % PRESETS.len(),
            horizon: c.horizon % HORIZONS.len(),
        })
        .unwrap_or_default()
}

/// 后台提醒沿用用户最后保存的规则预设；复盘窗和提醒因此使用同一版本。
pub(crate) fn active_lab_rule() -> LabRules {
    PRESETS[load_choice().preset].rules
}

pub(crate) fn save_choice(preset: usize, horizon: usize) {
    let choice = SavedChoice { preset, horizon };
    if let Ok(text) = serde_json::to_vec_pretty(&choice) {
        let _ = crate::config::atomic_write(&rules_path(), &text);
    }
}
