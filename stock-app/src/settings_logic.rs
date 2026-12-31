//! 设置窗口的纯逻辑层（第二十三轮从 `app.rs` 抽出，零行为改动）。
//!
//! 当前仅保留主界面与任务栏仍在使用的纯函数：行高跟随字号、
//! 任务栏配置 env 优先级解析。

use crate::model::ROW_HEIGHT;

/// 行高跟随字号：默认 13px 时 13+8=21 < ROW_HEIGHT(30)，取 30 →
/// 既有布局与 `window_size()` 逐值不变；字号 >22 时才抬高，避免文字重叠。
/// 不改 `model.rs` 的 ROW_HEIGHT 常量区。
pub fn effective_row_height(font_size: u8) -> f32 {
    ROW_HEIGHT.max(font_size as f32 + 8.0)
}

// ── 任务栏配置优先级：env 显式设置优先（既有 CLI 行为零回退），
//    否则读 `taskbar::configure()` 下发的值，二者都不可用时回落旧默认值。
//    纯函数注入 env 值，单测无需设置真实环境变量。
//    非 Windows 平台 taskbar.rs 不编译，这些函数仅保留 API 与离线单测。

#[allow(dead_code)]
pub fn resolve_env_usize(env: Option<&str>, config_value: usize, fallback: usize) -> usize {
    match env {
        Some(s) => s
            .parse::<usize>()
            .ok()
            .filter(|n| *n >= 1)
            .unwrap_or(fallback),
        None => config_value,
    }
}

#[allow(dead_code)]
pub fn resolve_env_u64(env: Option<&str>, config_value: u64, fallback: u64) -> u64 {
    match env {
        Some(s) => s
            .parse::<u64>()
            .ok()
            .filter(|n| *n >= 1)
            .unwrap_or(fallback),
        None => config_value,
    }
}

#[allow(dead_code)]
pub fn resolve_env_bool(env: Option<&str>, config_value: bool, fallback: bool) -> bool {
    match env {
        Some("1") => true,
        Some("0") => false,
        Some(_) => fallback,
        None => config_value,
    }
}
