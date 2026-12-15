//! 行情条共享数据层（方案B M3：从 `taskbar.rs` 抽出的纯逻辑部分）。
//!
//! 背景：egui 二级视口渲染随 eframe 整体退役（docs/SLINT_MIGRATION_PLAN.md §4 M3），
//! 行情条改由 Slint 渲染（`taskbar_slint.rs`）。本模块只保留与渲染栈无关的
//! 「配置下发 / 行数据 / 列布局」纯逻辑，供 Slint 渲染线程与 Win32 协调线程
//! （`taskbar.rs`）共用——两边读同一份数据，语义与旧 egui 版逐条对齐。
//!
//! 设计取舍：
//! - 颜色在数据层以 **hex 字符串** 保存（#RRGGBB），由 Slint 侧统一转 `slint::Color`。
//!   数据层因此不依赖 slint / egui，可离线单测。
//! - 列宽从「按文本实测」改为「固定列宽常量」：egui 时代用 `Painter::layout_no_wrap`
//!   逐列量测，Slint 侧拿不到字体度量；固定列宽覆盖 A 股名称 / 价格 / 涨跌幅 /
//!   封单 / 暗盘的常规文本宽度，实测数据不会折行，长文本最坏是右缘略挤（M4 观感项）。

// 方案B迁移过渡：egui 渲染路径删除后部分纯函数暂无用，dead_code 先放行。
#![allow(dead_code)]
use crate::config::AppConfig;
use crate::model::Row;
use crate::settings_logic;

/// 行情条窗口标题（协调线程按「标题 + PID」找 HWND，与旧 egui 视口同名）。
pub const VIEWPORT_TITLE: &str = "stock-app-taskbar";

/// 列布局常量（2026-12-15 实机收紧：原 Python 版 _COL_GAP=10 配 72/96px
/// 固定列宽，右对齐后视觉间距达 50px+，用户反馈「列间距太大」。
/// 现改为 4px 间隙 + 紧凑列宽，行文本仍不折行）。
pub const COL_GAP: f32 = 4.0;
pub const EDGE_PAD: f32 = 4.0;
/// 顶部涨跌家数条高度（2px，同旧版 STRIP_H）。
pub const STRIP_H: f32 = 2.0;
/// 行文本字号（Python: Microsoft YaHei 9pt bold）。
pub const FONT_SIZE: f32 = 12.0;

/// 固定列宽（逻辑像素）。名称列左对齐，其余右对齐；按 10px 粗体实测，
/// 84/52/52/56/64 覆盖 A 股常规名称、价格、涨跌幅、封单、暗盘文本且不折行。
pub const NAME_W: f32 = 84.0;
pub const PRICE_W: f32 = 52.0;
pub const CHANGE_W: f32 = 52.0;
pub const SEAL_W: f32 = 56.0;
pub const DARK_W: f32 = 64.0;

// ── 配置（进程级下发 + 环境变量覆盖） ────────────────────────

/// 任务栏行情条的 7 个可下发配置位。默认值与 `AppConfig::default()` 逐项对齐，
/// 保证「未调用 configure」时与既有 env-only 行为零回退。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarConfig {
    pub per_page: usize,
    pub carousel_secs: u64,
    pub quote_enabled: bool,
    pub show_price: bool,
    pub show_change: bool,
    pub show_dark: bool,
    /// 封单列；默认 true（用户明确要求任务栏显示封单）。
    pub show_seal: bool,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            per_page: 3,
            carousel_secs: 5,
            // 第九轮实机修订：开箱即显示价格 / 涨跌幅（原 false 只剩名称，
            // 用户实机反馈「行情条坏了」）。与 Python 真源默认值的一项有意差异。
            quote_enabled: true,
            show_price: true,
            show_change: true,
            // 第十二轮：与 AppConfig::default() 同步，默认显示暗盘列。
            show_dark: true,
            // 封单列默认开启（用户明确要求显示），与 AppConfig::default() 一致。
            show_seal: true,
        }
    }
}

impl BarConfig {
    /// 从 AppConfig 映射 7 个 `taskbar_*` 字段（唯一映射点，避免散落）。
    pub fn from_app_config(cfg: &AppConfig) -> Self {
        Self {
            per_page: cfg.taskbar_per_page as usize,
            carousel_secs: cfg.taskbar_carousel_interval,
            quote_enabled: cfg.taskbar_quote_enabled,
            show_price: cfg.taskbar_show_price,
            show_change: cfg.taskbar_show_change,
            show_dark: cfg.taskbar_show_dark_flow,
            show_seal: cfg.taskbar_show_seal,
        }
    }
}

/// 用 `OnceLock<Mutex<BarConfig>>` 而非裸 `OnceLock<BarConfig>`：OnceLock 只能
/// set 一次，而设置窗口点「确定」时需要在运行时**热更新**这 7 项。
pub fn configure(cfg: &AppConfig) {
    let next = BarConfig::from_app_config(cfg);
    let lock = BAR_CONFIG.get_or_init(|| std::sync::Mutex::new(BarConfig::default()));
    if let Ok(mut guard) = lock.lock() {
        *guard = next;
    }
    BAR_CONFIG_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// 配置代次：供 UI 线程缓存生效配置，热更新后重建缓存。
pub fn config_version() -> u64 {
    BAR_CONFIG_VERSION.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn bar_config() -> BarConfig {
    BAR_CONFIG
        .get_or_init(|| std::sync::Mutex::new(BarConfig::default()))
        .lock()
        .map(|g| *g)
        .unwrap_or_default()
}

/// 是否启用（`STOCK_APP_TASKBAR=0` 关闭）。
/// 【零回退】此函数只管行情条窗口创建，与 `taskbar_quote_enabled` 完全无关。
pub fn enabled() -> bool {
    !std::env::var("STOCK_APP_TASKBAR")
        .map(|v| v == "0")
        .unwrap_or(false)
}

/// env 显式设置时 env 优先（既有 CLI 行为零回退），否则读 configure 的值。
pub fn per_page() -> usize {
    let env = std::env::var("STOCK_APP_BAR_PER_PAGE").ok();
    settings_logic::resolve_env_usize(env.as_deref(), bar_config().per_page, 3)
}

/// env 显式设置时 env 优先，否则读 configure 的值。
pub fn carousel_secs() -> u64 {
    let env = std::env::var("STOCK_APP_BAR_CAROUSEL_SECS").ok();
    settings_logic::resolve_env_u64(env.as_deref(), bar_config().carousel_secs, 5)
}

/// `STOCK_APP_BAR_DARK=1/0` 显式设置时优先，否则读 configure 的值。
pub fn show_dark() -> bool {
    let env = std::env::var("STOCK_APP_BAR_DARK").ok();
    settings_logic::resolve_env_bool(env.as_deref(), bar_config().show_dark, false)
}

// ── 行数据 / 列集合 ─────────────────────────────────────────

/// 单只股票在行情条中的一行（纯数据；颜色为 hex 字符串，由渲染侧转换）。
#[derive(Debug, Clone)]
pub struct BarRow {
    pub name: String,
    pub price: String,
    pub change: String,
    /// 封单文本（trim 后）；非封板为空串，显示时回落 "--"。
    pub seal: String,
    pub dark: Option<String>,
    /// 名称 / 价格 / 涨跌幅共用色（涨跌色，只给数字）。
    pub color_hex: String,
    /// 封单色：涨封用现价色、跌封用绿、无封板用灰（对齐主窗口口径）。
    pub seal_color_hex: String,
    pub dark_color_hex: String,
}

impl From<&Row> for BarRow {
    fn from(r: &Row) -> Self {
        Self {
            // model::Row 带 UI 装饰空格，这里去掉（Python 行情条也不用带空格文本）
            name: r.name_text.trim().to_string(),
            price: r.price_text.trim().to_string(),
            change: r.change_text.trim().to_string(),
            // 封单文本 trim 后保留原样；空串由 column_texts() 回落 "--"。
            seal: r.seal_text.trim().to_string(),
            // 是否显示暗盘列由 visible_columns() 统一决定；这里只保留原始文本。
            dark: (r.dark_text.trim() != "--").then(|| r.dark_text.trim().to_string()),
            color_hex: r.color_hex.to_string(),
            // 与主窗口同口径：涨封现价色 / 跌封绿 / 无封板灰。
            seal_color_hex: match r.seal_kind {
                Some(stock_core::SealKind::Up) => r.color_hex.to_string(),
                Some(stock_core::SealKind::Down) => "#27ae60".to_string(),
                None => "#888888".to_string(),
            },
            dark_color_hex: r.dark_color.to_string(),
        }
    }
}

/// 行情条列。`quote_enabled=false` 时只保留 Name；
/// 为 true 时再按 4 个 show_* 开关（含 show_seal）决定附加列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarColumn {
    Name,
    Price,
    Change,
    Seal,
    Dark,
}

/// `has_seal`：当前快照是否有涨停/跌停股（对齐主窗口 `Snapshot.has_seal`）。
/// 封单列只在「配置开启 且 确有封板」时出现——无涨跌停时整列收起。
pub fn visible_columns(cfg: &BarConfig, has_seal: bool) -> Vec<BarColumn> {
    let mut cols = vec![BarColumn::Name];
    if cfg.quote_enabled {
        if cfg.show_price {
            cols.push(BarColumn::Price);
        }
        if cfg.show_change {
            cols.push(BarColumn::Change);
        }
        if cfg.show_seal && has_seal {
            cols.push(BarColumn::Seal);
        }
        if cfg.show_dark {
            cols.push(BarColumn::Dark);
        }
    }
    cols
}

/// 按列集合取一行文本；暗盘 / 封单无数据时该列显示 "--"（渲染与宽度共用）。
pub fn column_texts(row: &BarRow, cols: &[BarColumn]) -> Vec<String> {
    cols.iter()
        .map(|c| match c {
            BarColumn::Name => row.name.clone(),
            BarColumn::Price => row.price.clone(),
            BarColumn::Change => row.change.clone(),
            // 非封板时 seal 为空串，与暗盘列一致回落到 "--"。
            BarColumn::Seal => {
                if row.seal.is_empty() {
                    "--".to_string()
                } else {
                    row.seal.clone()
                }
            }
            BarColumn::Dark => row.dark.clone().unwrap_or_else(|| "--".to_string()),
        })
        .collect()
}

/// 配置 / 行情条数变化后 `pages` 可能变小，越界的 `page` 会让
/// `skip(page * per_page)` 落到末尾之外、显示空页（"行情加载中…"）。
/// 纯函数：返回收敛后的页码与是否需要重置轮播计时，便于离线断言。
pub fn converge_page(page: usize, pages: usize) -> (usize, bool) {
    if page >= pages {
        (0, true)
    } else {
        (page, false)
    }
}

// ── 列布局（固定列宽；渲染侧与协调线程共用同一口径） ─────────

/// 按列集合返回各列**右边界**（名称列左对齐用左边界；数字列右对齐用右边界）。
/// 与旧 egui 版 `col_right_edges` 同语义：起点 = rect.left()+EDGE_PAD，
/// 列间 COL_GAP。
pub fn column_right_edges(left: f32, cols: &[BarColumn]) -> Vec<f32> {
    let width = |c: &BarColumn| match c {
        BarColumn::Name => NAME_W,
        BarColumn::Price => PRICE_W,
        BarColumn::Change => CHANGE_W,
        BarColumn::Seal => SEAL_W,
        BarColumn::Dark => DARK_W,
    };
    let mut x = left + EDGE_PAD;
    let mut out = Vec::with_capacity(cols.len());
    for c in cols {
        x += width(c);
        out.push(x);
        x += COL_GAP;
    }
    out
}

/// 行情条内容实际需要的逻辑宽度：各列固定宽 + 列间隙 + 左右边距 + 余量。
/// 【第十轮】旧实现每帧把 rect.width() 原样回写给协调线程，初始 320 逻辑宽
/// 被永久锁死，右侧空出近一半（用户反馈「任务栏很宽，有一半空白」）。
/// 下限 120 与协调线程 `w_l.max(120.0)` 一致，无数据时也不会塌成一条线。
pub fn content_width(cols: &[BarColumn]) -> f32 {
    let text: f32 = cols
        .iter()
        .map(|c| match c {
            BarColumn::Name => NAME_W,
            BarColumn::Price => PRICE_W,
            BarColumn::Change => CHANGE_W,
            BarColumn::Seal => SEAL_W,
            BarColumn::Dark => DARK_W,
        })
        .sum();
    let gaps = COL_GAP * cols.len().saturating_sub(1) as f32;
    (EDGE_PAD * 2.0 + text + gaps + 8.0).ceil().max(120.0)
}

/// HH:MM 时间戳（旧 render.rs 的 now_hhmm 随 egui 退役后搬到这里：
/// app.rs 仍用它标注最后更新时间）。
pub fn now_hhmm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    easyquotation::hhmm_from_epoch_secs(secs as i64)
}

/// 进程级配置下发（供 taskbar.rs 的 configure 转发调用，见下）。
use std::sync::{Mutex, OnceLock};
static BAR_CONFIG: OnceLock<Mutex<BarConfig>> = OnceLock::new();
static BAR_CONFIG_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

// ── 纯逻辑单测（旧 taskbar.rs tests 中与渲染无关的部分原样搬来） ──

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converge_page_clamps_out_of_range_page() {
        // 页数未变：保持当前页，不重置轮播
        assert_eq!(converge_page(0, 3), (0, false));
        assert_eq!(converge_page(2, 3), (2, false));
        // pages 变小（per_page 增大 / 自选股减少）：越界页收敛回 0
        assert_eq!(converge_page(3, 3), (0, true));
        assert_eq!(converge_page(3, 2), (0, true));
        assert_eq!(converge_page(9, 1), (0, true));
        // 防御：pages=0 也收敛
        assert_eq!(converge_page(5, 0), (0, true));
    }

    #[test]
    fn content_width_tracks_columns_and_has_floor() {
        // 8(边距) + 84+52+52(三列) + 8(两个间隙) + 8(余量) = 212
        let cols = vec![BarColumn::Name, BarColumn::Price, BarColumn::Change];
        assert!((content_width(&cols) - 212.0).abs() < 1e-6);
        // 五列全开时更宽
        let five = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        assert!(content_width(&five) > content_width(&cols));
        // 无数据时也不塌成一条线，且与协调线程下限一致
        assert_eq!(content_width(&[]), 120.0);
    }

    #[test]
    fn column_right_edges_are_increasing_and_padded() {
        let cols = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        let edges = column_right_edges(0.0, &cols);
        assert_eq!(edges.len(), cols.len());
        // 右边界严格递增（paint 索引不越界的前提）
        for pair in edges.windows(2) {
            assert!(pair[1] > pair[0]);
        }
        // 名称列左对齐起点 = edges[0] - NAME_W = EDGE_PAD
        assert!((edges[0] - NAME_W - EDGE_PAD).abs() < 1e-6);
        // 只有名称列时：左边界仍是 EDGE_PAD，右边界 = EDGE_PAD + NAME_W
        let one = column_right_edges(0.0, &[BarColumn::Name]);
        assert_eq!(one.len(), 1);
        assert!((one[0] - (EDGE_PAD + NAME_W)).abs() < 1e-6);
    }

    #[test]
    fn column_texts_falls_back_for_missing_dark_and_seal() {
        let r = BarRow {
            name: "贵州茅台".to_string(),
            price: "1800.50".to_string(),
            change: "+1.20%".to_string(),
            seal: String::new(),
            dark: None,
            color_hex: "#f43146".into(),
            seal_color_hex: "#888888".into(),
            dark_color_hex: "#27ae60".into(),
        };
        let cols = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        assert_eq!(
            column_texts(&r, &cols),
            vec![
                "贵州茅台".to_string(),
                "1800.50".to_string(),
                "+1.20%".to_string(),
                "--".to_string(), // 非封板：seal 空串回落 "--"
                "--".to_string(),
            ]
        );
        assert_eq!(
            column_texts(&r, &[BarColumn::Name]),
            vec!["贵州茅台".to_string()]
        );
    }

    #[test]
    fn bar_row_from_model_row_trims_decoration() {
        let r = Row {
            code: "sz000559".into(),
            name_text: " 万向钱潮".into(),
            price_text: "13.12".into(),
            change_text: "-0.46% ".into(),
            color_hex: "#27ae60",
            seal_text: " 385k ".into(),
            seal_kind: None,
            seal_volume: 0.0,
            now: 13.12,
            cum_vol: 0.0,
            dark_text: " -6014万 ".into(),
            dark_color: "#27ae60",
        };
        let b = BarRow::from(&r);
        assert_eq!(b.name, "万向钱潮");
        assert_eq!(b.change, "-0.46%");
        assert_eq!(b.price, "13.12");
        assert_eq!(b.seal, "385k");
        assert_eq!(b.seal_color_hex, "#888888"); // 无封板 → 灰
        assert_eq!(b.dark.as_deref(), Some("-6014万"));
    }

    #[test]
    fn bar_row_seal_color_follows_seal_kind() {
        let mut r = Row {
            code: "sh600519".into(),
            name_text: "测试".into(),
            price_text: "10.00".into(),
            change_text: "+10.00%".into(),
            color_hex: "#f43146",
            seal_text: "385k".into(),
            seal_kind: Some(stock_core::SealKind::Up),
            seal_volume: 0.0,
            now: 10.0,
            cum_vol: 0.0,
            dark_text: " -- ".into(),
            dark_color: "#888888",
        };
        assert_eq!(BarRow::from(&r).seal_color_hex, "#f43146"); // 涨封现价色
        r.seal_kind = Some(stock_core::SealKind::Down);
        assert_eq!(BarRow::from(&r).seal_color_hex, "#27ae60"); // 跌封绿
    }

    // ── BarConfig 7 项接线 / env 优先 / 列开关（旧测试保留） ──

    #[test]
    fn bar_config_defaults_match_app_config_defaults() {
        let b = BarConfig::default();
        let c = AppConfig::default();
        assert_eq!(b.per_page, c.taskbar_per_page as usize);
        assert_eq!(b.carousel_secs, c.taskbar_carousel_interval);
        assert_eq!(b.quote_enabled, c.taskbar_quote_enabled);
        assert_eq!(b.show_price, c.taskbar_show_price);
        assert_eq!(b.show_change, c.taskbar_show_change);
        assert_eq!(b.show_dark, c.taskbar_show_dark_flow);
        assert_eq!(b.show_seal, c.taskbar_show_seal);
    }

    #[test]
    fn bar_config_from_app_config_maps_seven_fields() {
        let c = AppConfig {
            taskbar_quote_enabled: true,
            taskbar_per_page: 7,
            taskbar_carousel_interval: 13,
            taskbar_show_price: false,
            taskbar_show_change: true,
            taskbar_show_dark_flow: true,
            taskbar_show_seal: false,
            ..AppConfig::default()
        };
        let b = BarConfig::from_app_config(&c);
        assert_eq!(b.per_page, 7);
        assert_eq!(b.carousel_secs, 13);
        assert!(b.quote_enabled);
        assert!(!b.show_price);
        assert!(b.show_change);
        assert!(b.show_dark);
        assert!(!b.show_seal);
    }

    #[test]
    fn configure_updates_bar_config_repeatedly() {
        let a = AppConfig {
            taskbar_per_page: 9,
            ..AppConfig::default()
        };
        configure(&a);
        assert_eq!(bar_config().per_page, 9);
        let b = AppConfig {
            taskbar_per_page: 2,
            ..AppConfig::default()
        };
        configure(&b);
        assert_eq!(bar_config().per_page, 2);
        // 复位为默认，避免影响同进程内其它测试。
        configure(&AppConfig::default());
        assert_eq!(bar_config().per_page, 3);
        assert_eq!(bar_config().carousel_secs, 5);
    }

    #[test]
    fn visible_columns_hides_numbers_when_quote_disabled() {
        let c = BarConfig {
            quote_enabled: false,
            show_price: true,
            show_change: true,
            show_dark: true,
            show_seal: true,
            ..BarConfig::default()
        };
        assert_eq!(visible_columns(&c, false), vec![BarColumn::Name]);
    }

    #[test]
    fn visible_columns_respects_four_toggles() {
        let c1 = BarConfig {
            quote_enabled: true,
            show_price: true,
            show_change: false,
            show_dark: true,
            show_seal: true,
            ..BarConfig::default()
        };
        assert_eq!(
            visible_columns(&c1, true),
            vec![
                BarColumn::Name,
                BarColumn::Price,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
        let c2 = BarConfig {
            quote_enabled: true,
            show_price: false,
            show_change: true,
            show_dark: false,
            show_seal: false,
            ..BarConfig::default()
        };
        assert_eq!(
            visible_columns(&c2, false),
            vec![BarColumn::Name, BarColumn::Change]
        );
    }

    #[test]
    fn price_and_change_toggles_are_independent() {
        let base = BarConfig {
            quote_enabled: true,
            show_dark: false,
            show_seal: false,
            ..BarConfig::default()
        };
        let full = visible_columns(&base, true);
        assert_eq!(
            full,
            vec![BarColumn::Name, BarColumn::Price, BarColumn::Change]
        );

        let no_price = BarConfig {
            show_price: false,
            ..base
        };
        assert_eq!(
            visible_columns(&no_price, true),
            vec![BarColumn::Name, BarColumn::Change]
        );

        let no_change = BarConfig {
            show_change: false,
            ..base
        };
        assert_eq!(
            visible_columns(&no_change, true),
            vec![BarColumn::Name, BarColumn::Price]
        );

        let neither = BarConfig {
            show_price: false,
            show_change: false,
            ..base
        };
        assert_eq!(visible_columns(&neither, true), vec![BarColumn::Name]);
    }

    #[test]
    fn all_seven_config_bits_have_render_effect() {
        let c = AppConfig {
            taskbar_per_page: 6,
            taskbar_carousel_interval: 9,
            taskbar_quote_enabled: true,
            taskbar_show_price: false,
            taskbar_show_change: true,
            taskbar_show_dark_flow: true,
            taskbar_show_seal: true,
            ..AppConfig::default()
        };
        let b = BarConfig::from_app_config(&c);
        // ① per_page / ② carousel：config 回落生效；env 显式值优先（零回退）
        assert_eq!(settings_logic::resolve_env_usize(None, b.per_page, 3), 6);
        assert_eq!(settings_logic::resolve_env_u64(None, b.carousel_secs, 5), 9);
        assert_eq!(
            settings_logic::resolve_env_usize(Some("2"), b.per_page, 3),
            2
        );
        assert_eq!(
            settings_logic::resolve_env_u64(Some("7"), b.carousel_secs, 5),
            7
        );
        // ③ quote_enabled + ④⑤⑥⑦ 四个 show_*：列集合真实变化
        assert_eq!(
            visible_columns(&b, true),
            vec![
                BarColumn::Name,
                BarColumn::Change,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
        assert!(settings_logic::resolve_env_bool(None, b.show_dark, false));
        assert!(!settings_logic::resolve_env_bool(
            Some("0"),
            b.show_dark,
            false
        ));
        let off = BarConfig {
            quote_enabled: false,
            ..b
        };
        assert_eq!(visible_columns(&off, true), vec![BarColumn::Name]);
        // 7 项默认值锁定 3 / 5 / true / true / true / true / true
        let d = BarConfig::default();
        assert_eq!(
            (
                d.per_page,
                d.carousel_secs,
                d.quote_enabled,
                d.show_price,
                d.show_change,
                d.show_dark,
                d.show_seal
            ),
            (3, 5, true, true, true, true, true)
        );
    }

    #[test]
    fn column_layout_is_safe_for_one_and_five_columns() {
        let five = vec![
            BarColumn::Name,
            BarColumn::Price,
            BarColumn::Change,
            BarColumn::Seal,
            BarColumn::Dark,
        ];
        let one = vec![BarColumn::Name];
        for cols in [&five, &one] {
            // column_texts() 长度 == cols.len() → 渲染索引不越界
            let r = BarRow {
                name: "x".into(),
                price: "y".into(),
                change: "z".into(),
                seal: String::new(),
                dark: None,
                color_hex: "#888888".into(),
                seal_color_hex: "#888888".into(),
                dark_color_hex: "#888888".into(),
            };
            assert_eq!(column_texts(&r, cols).len(), cols.len());
            // 右边界长度与列数联动；右边界递增
            let edges = column_right_edges(0.0, cols);
            assert_eq!(edges.len(), cols.len());
            for pair in edges.windows(2) {
                assert!(pair[1] > pair[0]);
            }
            assert!((edges[0] - NAME_W - EDGE_PAD).abs() < 1e-6);
        }
        assert_eq!(five.len(), 5);
        assert_eq!(one.len(), 1);
        // 关闭总开关时确实只剩 1 列
        let off = BarConfig {
            quote_enabled: false,
            ..BarConfig::default()
        };
        assert_eq!(visible_columns(&off, true), one);
        // 默认开启 + 确有封板时是 5 列：名称 / 价格 / 涨跌幅 / 封单 / 暗盘
        assert_eq!(
            visible_columns(&BarConfig::default(), true),
            vec![
                BarColumn::Name,
                BarColumn::Price,
                BarColumn::Change,
                BarColumn::Seal,
                BarColumn::Dark
            ]
        );
    }

    #[test]
    fn seal_column_toggle_and_nonempty_text() {
        let r = BarRow {
            name: "万向钱潮".to_string(),
            price: "13.12".to_string(),
            change: "-0.46%".to_string(),
            seal: "385k".to_string(),
            dark: None,
            color_hex: "#27ae60".into(),
            seal_color_hex: "#888888".into(),
            dark_color_hex: "#888888".into(),
        };
        let on = BarConfig::default();
        assert!(on.show_seal);
        let cols = visible_columns(&on, true);
        assert_eq!(cols[3], BarColumn::Seal);
        assert_eq!(column_texts(&r, &cols)[3], "385k");
        let off = BarConfig {
            show_seal: false,
            ..BarConfig::default()
        };
        assert!(!visible_columns(&off, true).contains(&BarColumn::Seal));
        let quote_off = BarConfig {
            quote_enabled: false,
            ..BarConfig::default()
        };
        assert!(!visible_columns(&quote_off, true).contains(&BarColumn::Seal));
    }

    #[test]
    fn seal_column_only_when_sealed_stocks_present() {
        let cfg = BarConfig::default();
        assert!(cfg.show_seal);
        assert!(!visible_columns(&cfg, false).contains(&BarColumn::Seal));
        assert!(visible_columns(&cfg, true).contains(&BarColumn::Seal));
    }
}
