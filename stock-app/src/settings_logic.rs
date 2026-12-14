//! 设置窗口的纯逻辑层（第二十三轮从 `app.rs` 抽出，零行为改动）。
//!
//! 抽出动机：`app.rs` 已长到 2762 行，纯逻辑（草稿 / 校验 / 收敛 / env 解析）
//! 与 egui 渲染混在一个文件里，改一处渲染要翻过数百行无关逻辑。本模块
//! **只做搬迁**：函数体、常量、文档注释逐字保留，唯一变化是 `use super::*`
//! 换成显式导入，`UndoRemove` 随 `SettingsDraft` 一起搬进来。
//!
//! 全部函数零 IO / 零网络 / 零环境变量读取；env 值一律以参数注入，便于离线单测。
//! UI 只负责把控件绑到 [`SettingsDraft`]，把「确定」的结果交给 [`validate_draft`] +
//! [`apply_draft`]，把「取消」交给 [`discard_draft`]。这样「编辑只作用于草稿」是
//! 结构性的：草稿之外没有任何写 `app_cfg` / `watchlist` 的路径。

// 方案B迁移过渡：设置窗 Slint 版接线前本模块函数仅测试引用，dead_code 先放行。
#![allow(dead_code)]
use crate::config::AppConfig;
use crate::model::{normalize_code, FONT_SIZE, ROW_HEIGHT};

/// 一次可撤销的移除记录（保留原索引，撤销时插回原位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UndoRemove {
    pub index: usize,
    pub code: String,
    pub display: String,
}

// 区间常量：Slider 与「确定」时的兜底都以 sanitize() 的既有规则为准。
pub const MIN_FONT_SIZE: u8 = 8;
pub const MAX_FONT_SIZE: u8 = 32;
/// 与 model.rs 的 `FONT_SIZE`(13.0) 及 `AppConfig::default().font_size` 一致。
pub const DEFAULT_FONT_SIZE: u8 = FONT_SIZE as u8;
pub const MIN_TRANSPARENCY: u8 = 0;
pub const MAX_TRANSPARENCY: u8 = 100;
pub const MIN_PER_PAGE: u32 = 1;
pub const MAX_PER_PAGE: u32 = 20;
pub const MIN_CAROUSEL: u64 = 1;
pub const MAX_CAROUSEL: u64 = 60;

// 【C-06 / 决策文档 §6 S1 最终裁决】`font_family` 本轮为「仅配置位」：
// 不注册多字体族，`row_font()` 恒用 `cjk_bold`；实际字体文件由
// `STOCK_APP_FONT` 环境变量优先指定、重启后生效。UI 只做文本记录并醒目标注。
// 【§6 S2】该方案下 `STOCK_APP_FONT` 优先级回归自动消解：`install_fonts()`
// 的候选链首即 `STOCK_APP_FONT`，`cjk_bold` 的字体文件由它决定，主窗口行文本
// 恒用 `cjk_bold`，与 `b0d7f03` 逐字一致，零回退。下方 `font_candidates()`
// 把这条优先级抽成可离线断言的纯函数；渲染热路径 `row_font()` 从不读 env。

/// 3 个页签，顺序对齐真源 QTabWidget 的 P1 / P2 / P3。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    Watchlist,
    /// 第十八轮：与 `ui/settings.spec.js` schema 3 对齐，默认落在最常用的行情条页。
    #[default]
    Display,
    Appearance,
}

impl SettingsTab {
    /// 顺序按用户任务，不按配置结构体：`ui/settings.spec.js` 的 tabs 顺序。
    pub const ALL: [SettingsTab; 3] = [
        SettingsTab::Display,
        SettingsTab::Watchlist,
        SettingsTab::Appearance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Display => "行情条",
            SettingsTab::Watchlist => "自选股",
            SettingsTab::Appearance => "外观",
        }
    }
}

/// 独立的设置草稿。打开窗口时从当前生效的 cfg / watchlist 克隆，
/// 取消 / ✕ 直接丢弃，不写盘、不 commit。
#[derive(Debug, Clone)]
pub struct SettingsDraft {
    pub cfg: AppConfig,
    pub watchlist: Vec<String>,
    /// 第十七轮：代码 / 名称 / 拼音共用这一个查询入口。
    /// 旧版 `new_code` + `search_kw` 两个输入框语义重叠，已合并。
    pub query: String,
    /// 添加区的行内错误，与 `error`（配置校验）分开：改输入即清，
    /// 不会串到其它页签，也不会在页面顶部飘一条离控件很远的红字。
    pub inline_error: Option<String>,
    /// 添加成功的一行轻提示（含股票名称），不进全局错误区。
    pub notice: Option<String>,
    /// 最近一次移除，供「撤销」按原索引插回。
    pub undo_remove: Option<UndoRemove>,
    /// 底部 P0「刷新频率」文本输入缓冲（确定时校验 1..=60）
    pub refresh_text: String,
    /// 量化页「复盘时刻」逗号分隔文本缓冲
    pub report_times_text: String,
    /// 窗口内红色错误文本
    pub error: Option<String>,
}

/// 复盘时刻解析结果：合法保留、非法剔除、全非法回落默认两项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportTimesParse {
    pub times: Vec<String>,
    pub rejected: Vec<String>,
    pub used_fallback: bool,
}

/// 校验通过后的规范化输入，供 apply_draft 写入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftValues {
    pub refresh_secs: u64,
    pub report_times: Vec<String>,
}

/// 打开窗口：从当前生效配置 + 自选股初始化草稿。
pub fn new_draft(cfg: &AppConfig, watchlist: &[String]) -> SettingsDraft {
    SettingsDraft {
        cfg: cfg.clone(),
        watchlist: watchlist.to_vec(),
        query: String::new(),
        inline_error: None,
        notice: None,
        undo_remove: None,
        refresh_text: cfg.refresh_secs.to_string(),
        report_times_text: cfg.daily_report_times.join(","),
        error: None,
    }
}

/// 页签切换（纯函数，便于离线单测）。
pub fn select_tab(current: &mut SettingsTab, target: SettingsTab) {
    *current = target;
}

/// 丢弃草稿；返回之前是否存在草稿。调用方无需（也不应）回滚其它字段，
/// 因为编辑期从未写过它们。
pub fn discard_draft(slot: &mut Option<SettingsDraft>) -> bool {
    let had = slot.is_some();
    *slot = None;
    had
}

/// 草稿自选股添加：格式校验 + 去重。成功返回规范化代码。
pub fn add_watchlist_code(list: &mut Vec<String>, raw: &str) -> Result<String, String> {
    let code = normalize_code(raw).ok_or_else(|| "代码不对，检查后重试".to_string())?;
    if list.contains(&code) {
        return Err("已在自选中".to_string());
    }
    list.push(code.clone());
    Ok(code)
}

/// 草稿自选股删除（越界安全）。
pub fn remove_watchlist_code(list: &mut Vec<String>, index: usize) -> bool {
    if index < list.len() {
        list.remove(index);
        true
    } else {
        false
    }
}

/// 精确代码候选：输入能被规范化时返回 `(规范化代码, 是否已在列表)`。
/// 「600519」→ `("sh600519", false)`；名称 / 拼音返回 None，交给目录搜索。
/// 抽成纯函数是为让「回车能否直接添加」这条规则可离线断言。
pub fn direct_add_candidate(raw: &str, list: &[String]) -> Option<(String, bool)> {
    let code = normalize_code(raw)?;
    let added = list.contains(&code);
    Some((code, added))
}

/// 撤销一次移除：按原索引插回（索引越界时钳到末尾）。
/// 已存在同代码时返回 false，避免撤销重复插入。
pub fn undo_watchlist_remove(list: &mut Vec<String>, undo: &UndoRemove) -> bool {
    if list.contains(&undo.code) {
        return false;
    }
    let at = undo.index.min(list.len());
    list.insert(at, undo.code.clone());
    true
}

/// 上移 / 下移一位（行情条按列表顺序轮播，顺序对用户有意义）。
/// `delta` 只接受 ±1；越界返回 false 且不改动列表。
pub fn move_watchlist_code(list: &mut [String], index: usize, delta: isize) -> bool {
    if delta.abs() != 1 || index >= list.len() {
        return false;
    }
    let target = index as isize + delta;
    if target < 0 || target as usize >= list.len() {
        return false;
    }
    list.swap(index, target as usize);
    true
}

/// 逗号分隔 HH:MM 解析，复用 `stock_core::parse_report_time`。
/// 与 `AppConfig::sanitize()` 的收敛语义一致：合法保留、非法剔除、
/// 全非法（含留空）回落 `["11:35","15:05"]`。
pub fn parse_report_times(text: &str) -> ReportTimesParse {
    let mut times: Vec<String> = Vec::new();
    let mut rejected: Vec<String> = Vec::new();
    for part in text.split(',') {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        if stock_core::parse_report_time(t).is_some() {
            times.push(t.to_string());
        } else {
            rejected.push(t.to_string());
        }
    }
    let used_fallback = times.is_empty();
    if used_fallback {
        times = vec!["11:35".to_string(), "15:05".to_string()];
    }
    ReportTimesParse {
        times,
        rejected,
        used_fallback,
    }
}

/// 确定前的硬校验：刷新频率数值区间 + 复盘时刻 HH:MM。
/// 其余数值位由 `apply_draft` 里的 `sanitize()` 统一收敛（对齐既有规则），
/// 不在此重复实现 clamp，避免与 config.rs 出现两份不一致的区间定义。
/// 校验失败返回 Err，UI 显示红字并保持窗口打开、不落盘。
pub fn validate_draft(d: &SettingsDraft) -> Result<DraftValues, String> {
    let refresh_secs = d
        .refresh_text
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=60).contains(n))
        .ok_or_else(|| "刷新频率需为 1-60 的整数".to_string())?;
    let parsed = parse_report_times(&d.report_times_text);
    if !parsed.rejected.is_empty() {
        return Err(format!(
            "复盘时刻含非法 HH:MM：{}（请用英文逗号分隔，如 11:35,15:05）",
            parsed.rejected.join("、")
        ));
    }
    Ok(DraftValues {
        refresh_secs,
        report_times: parsed.times,
    })
}

/// 「确定」的纯逻辑部分：写入规范化值 → `sanitize()` 收敛全部 31 字段
/// （含 H4 的 4 个 wecom_* 恒 None）→ 返回待下发的 cfg 与 watchlist。
/// 副作用（save / interval.store / taskbar::configure / commit_watchlist）
/// 由 UI 层在此函数返回后执行，刻意不进纯函数，便于离线单测。
pub fn apply_draft(d: &SettingsDraft, values: DraftValues) -> (AppConfig, Vec<String>) {
    let mut cfg = d.cfg.clone();
    cfg.refresh_secs = values.refresh_secs;
    cfg.daily_report_times = values.report_times;
    cfg.sanitize();
    (cfg, d.watchlist.clone())
}

/// 「确定」的完整纯逻辑入口：校验 + 收敛一次完成（C-03）。
/// 返回 Err 时**不产生任何新 cfg / watchlist**，UI 据此显示红字、保持窗口
/// 打开，既不写 config.json 也不更新后台刷新间隔；绝不依赖 `sanitize()`
/// 静默夹取非法刷新频率，避免「UI 显示 5、实际存 60」的语义错位。
pub fn try_apply_draft(d: &SettingsDraft) -> Result<(AppConfig, Vec<String>), String> {
    let values = validate_draft(d)?;
    Ok(apply_draft(d, values))
}

/// 行高跟随字号：默认 13px 时 13+8=21 < ROW_HEIGHT(30)，取 30 →
/// 既有布局与 `window_size()` 逐值不变；字号 >22 时才抬高，避免文字重叠。
/// 不改 `model.rs` 的 ROW_HEIGHT 常量区，其它渲染保持原样。
pub fn effective_row_height(font_size: u8) -> f32 {
    ROW_HEIGHT.max(font_size as f32 + 8.0)
}

/// 字体文件候选链：`STOCK_APP_FONT` 显式指定时**恒排首位**，否则回落系统字体。
///
/// 纯函数：env 值由调用方（`install_fonts`）注入，本体零 IO / 零环境变量读取，
/// 便于离线单测断言「`STOCK_APP_FONT` 既有能力零回退」。返回顺序即尝试顺序；
/// 路径读取失败时 `install_fonts()` 继续尝试下一项，静默回落 `cjk_bold` 默认链。
pub fn font_candidates(stock_app_font: Option<&str>) -> Vec<String> {
    let mut out = Vec::with_capacity(4);
    if let Some(v) = stock_app_font.filter(|s| !s.trim().is_empty()) {
        out.push(v.to_string());
    }
    out.push(r"C:\Windows\Fonts\msyhbd.ttc".to_string());
    out.push(r"C:\Windows\Fonts\simhei.ttf".to_string());
    out.push(r"C:\Windows\Fonts\Deng.ttf".to_string());
    out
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

/// 启动即打开设置窗口（`STOCK_APP_OPEN_SETTINGS=1`）。
/// 用途：① 用户可直接进设置页，不必先在行情小窗上点右键；
/// ② 自动化验收 / 截图可直接复现设置界面。纯函数，env 值注入、零 IO。
pub fn open_settings_on_start(env: Option<&str>) -> bool {
    matches!(
        env,
        Some("1") | Some("true") | Some("TRUE") | Some("yes") | Some("YES")
    )
}
