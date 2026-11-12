//! 主窗口复刻（egui 自绘），布局/配色/字号逐项对齐 stock_monitor 的 PyQt 主界面。
//!
//! 对齐依据（`scripts/dev/measure_main_window.py` 实测，DPR=1.5）：
//! - 窗口 309×218（7 行），无边框 + 置顶 + 半透明
//! - 顶部 3px 涨跌家数条：红(上涨) - 灰(平盘) - 绿(下跌) 按家数比例分段
//! - 行高 30px，无表头/网格/滚动条
//! - 列宽：名称 90 / 价格 66 / 涨跌幅 70 / (封单 70) / 暗盘 78，另留 5px
//! - 字体 13px 粗体，名称左对齐，其余右对齐
//!
//! 本轮（阶段 5 后增量）补全设置界面，对齐 Python 真源
//! `stock_monitor/ui/dialogs/settings_dialog.py` 的编排结构：3 个页签 + 底部 P0
//! 系统设置行 + 确定/取消栏；引入真正的 draft（草稿）语义，取消 / ✕ 一律回滚。
//! 可测逻辑集中在 [`settings_logic`] 纯函数模块，离线单测见文件末 `settings_tests`。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, Vec2,
};
use stock_core::{StockRecord, StockStore};

use crate::config::{self, AppConfig};
use crate::model::{
    columns, fetch, fetch_breadth, fetch_dark_index_for_display, normalize_code, window_size,
    Breadth, DarkIndex, Row, Snapshot, FONT_SIZE, ROW_HEIGHT, STATUS_BAR_HEIGHT,
};
#[cfg(windows)]
use crate::taskbar;

/// 背景色（对应 #1e1e1e + transparency）
const BG_RGB: (u8, u8, u8) = (30, 30, 30);

// ── 设置界面视觉令牌（第十四轮：交易终端 · 单色仪表）────────────────────
// 设计审核结论：旧版 17 个令牌里蓝 / 绿 / 黄 / 红四种彩色徽章同时出现，
// 且每张卡片都带描边，实机糊成一团。现收敛为「中性灰阶 + 唯一琥珀强调色」：
// 琥珀只用于选中态、开关、滑块与主按钮；红 / 绿只用于行情数值（A 股涨红跌绿）。
// 只在设置视口的 Ui 上生效（style_mut 是 Ui 本地副本），主行情窗 / 行情条零改动。
const UI_BG: Color32 = Color32::from_rgb(18, 21, 26);
const UI_PANEL: Color32 = Color32::from_rgb(23, 27, 33);
const UI_SURFACE: Color32 = Color32::from_rgb(12, 14, 18);
const UI_LINE: Color32 = Color32::from_rgb(42, 48, 56);
const UI_INPUT: Color32 = Color32::from_rgb(28, 32, 39);
const UI_TEXT: Color32 = Color32::from_rgb(238, 241, 245);
const UI_SUB: Color32 = Color32::from_rgb(201, 207, 216);
const UI_MUTED: Color32 = Color32::from_rgb(138, 147, 160);
const UI_FAINT: Color32 = Color32::from_rgb(92, 101, 114);
const UI_ACCENT: Color32 = Color32::from_rgb(232, 169, 74);
const UI_ACCENT_DIM: Color32 = Color32::from_rgb(34, 30, 23);
const UI_ERR: Color32 = Color32::from_rgb(240, 84, 76);
const UI_ERR_DIM: Color32 = Color32::from_rgb(52, 26, 26);
const UI_UP: Color32 = Color32::from_rgb(240, 84, 76);
const UI_DOWN: Color32 = Color32::from_rgb(53, 178, 122);

pub struct SharedCfg {
    pub codes: Mutex<Vec<String>>,
    pub force: AtomicBool,
    pub interval: AtomicU64,
}

/// 暗盘取数结果（日期 / 条数 / 备注），供设置界面如实标注数据完整度。
#[derive(Debug, Clone, Default)]
pub struct DarkStatus {
    pub date: Option<String>,
    pub count: usize,
    pub note: Option<String>,
}

pub enum WorkerMsg {
    Snapshot(Snapshot),
    Breadth(Breadth),
    /// 全市场股票目录（代码 + 名称），由 UI 线程写入 `StockStore`
    Catalog(Vec<StockRecord>),
    Dark(DarkStatus),
    Fatal(String),
}

fn spawn_worker(
    cfg: Arc<SharedCfg>,
    ctx: egui::Context,
    tx: Sender<WorkerMsg>,
    app_cfg: AppConfig,
) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send(WorkerMsg::Fatal(format!("创建运行时失败: {e}")));
                return;
            }
        };

        let mut dark: DarkIndex = HashMap::new();
        let mut dark_at: Option<Instant> = None;
        // 取数失败时把重试间隔压到 60s；成功则回到配置的 dark_secs。
        let mut dark_retry = Duration::from_secs(app_cfg.dark_secs);
        let mut breadth_at: Option<Instant> = None;
        let mut quotes_at: Option<Instant> = None;

        loop {
            let forced = cfg.force.swap(false, Ordering::Relaxed);
            let interval = Duration::from_secs(cfg.interval.load(Ordering::Relaxed).max(1));

            // 行情
            let quotes_due = forced || quotes_at.is_none_or(|t| t.elapsed() >= interval);
            if quotes_due {
                let codes = cfg.codes.lock().map(|c| c.clone()).unwrap_or_default();
                let mut snapshot = rt.block_on(fetch(&codes, &dark));
                let breadth_due =
                    rt.block_on(fetch_breadth_if_due(&mut breadth_at, app_cfg.breadth_secs));
                if let Some((b, records)) = breadth_due {
                    snapshot.breadth = b;
                    let _ = tx.send(WorkerMsg::Breadth(b));
                    if !records.is_empty() {
                        let _ = tx.send(WorkerMsg::Catalog(records));
                    }
                }
                let _ = tx.send(WorkerMsg::Snapshot(snapshot));
                quotes_at = Some(Instant::now());
                ctx.request_repaint();
            }

            // 暗盘（较慢，单独节流）。第十二轮改用容错版：3 天不必全齐，
            // 取最新可用交易日；失败 60s 后重试，不再等满 dark_secs。
            let dark_due = dark_at.is_none_or(|t| t.elapsed() >= dark_retry);
            if dark_due {
                let (index, date, note) = rt.block_on(fetch_dark_index_for_display());
                let count = index.len();
                dark = index;
                dark_at = Some(Instant::now());
                dark_retry = if count == 0 {
                    Duration::from_secs(60)
                } else {
                    Duration::from_secs(app_cfg.dark_secs)
                };
                let _ = tx.send(WorkerMsg::Dark(DarkStatus { date, count, note }));
                // 下一轮立刻重取行情，让新暗盘数据不必等满一个刷新间隔。
                cfg.force.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }

            std::thread::sleep(Duration::from_millis(120));
        }
    });
}

/// 全市场统计按配置间隔节流（对应 MarketStatsWorker.interval）
async fn fetch_breadth_if_due(
    at: &mut Option<Instant>,
    secs: u64,
) -> Option<(Breadth, Vec<StockRecord>)> {
    let due = at.is_none_or(|t| t.elapsed() >= Duration::from_secs(secs));
    if !due {
        return None;
    }
    *at = Some(Instant::now());
    fetch_breadth().await
}

// ── 设置窗口的纯逻辑层 ────────────────────────────────────────────────
//
// 全部函数零 IO / 零网络 / 零环境变量读取；env 值一律以参数注入，便于离线单测。
// UI 只负责把控件绑到 `SettingsDraft`，把「确定」的结果交给 `validate_draft` +
// `apply_draft`，把「取消」交给 `discard_draft`。这样「编辑只作用于草稿」是
// 结构性的：草稿之外没有任何写 `app_cfg` / `watchlist` 的路径。

pub(crate) mod settings_logic {
    use super::*;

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
        #[default]
        Watchlist,
        Display,
        Quant,
    }

    impl SettingsTab {
        pub const ALL: [SettingsTab; 3] = [
            SettingsTab::Watchlist,
            SettingsTab::Display,
            SettingsTab::Quant,
        ];

        pub fn label(self) -> &'static str {
            match self {
                SettingsTab::Watchlist => "自选股管理",
                SettingsTab::Display => "显示设置",
                SettingsTab::Quant => "量化预警",
            }
        }
    }

    /// 独立的设置草稿。打开窗口时从当前生效的 cfg / watchlist 克隆，
    /// 取消 / ✕ 直接丢弃，不写盘、不 commit。
    #[derive(Debug, Clone)]
    pub struct SettingsDraft {
        pub cfg: AppConfig,
        pub watchlist: Vec<String>,
        pub new_code: String,
        pub search_kw: String,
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
            new_code: String::new(),
            search_kw: String::new(),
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
        let code = normalize_code(raw).ok_or_else(|| "代码格式不对".to_string())?;
        if list.contains(&code) {
            return Err("已在列表中".to_string());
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
}

use self::settings_logic::{SettingsDraft, SettingsTab};

/// 设置窗口底部按钮栏的动作（在 UI 闭包里收集，闭包外执行副作用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsAction {
    None,
    Confirm,
    Cancel,
}

pub struct StockApp {
    cfg: Arc<SharedCfg>,
    rx: Receiver<WorkerMsg>,
    app_cfg: AppConfig,
    /// 股票目录库（schema 与 Python 版 stocks.db 一致）；打开失败时降级为 None
    store: Option<StockStore>,
    /// 阶段 2：启动期一次性只读导入的拼音表（code → pinyin/abbr）。
    /// 库不存在 / 打不开时静默降级为空 Map，主界面零影响。
    pinyin_map: stock_core::PinyinMap,

    rows: Vec<Row>,
    has_seal: bool,
    breadth: Breadth,
    dark_date: Option<String>,
    dark_count: usize,
    dark_note: Option<String>,
    errors: Vec<String>,
    last_update: Option<String>,

    watchlist: Vec<String>,
    show_settings: bool,
    /// 当前选中的设置页签（UI 状态，不属于草稿）
    settings_tab: SettingsTab,
    /// 设置草稿：`Some` 仅当设置窗口打开；取消 / ✕ / 确定成功后一律丢弃
    settings_draft: Option<SettingsDraft>,
    /// 设置窗口打开期间主行情窗是否已降为普通层级（z 序切换状态锁）
    settings_z_lowered: bool,
    /// 上一次实际下发的窗口尺寸
    last_size: Vec2,
    /// 上一次下发尺寸的时间（限流）
    last_resize: Option<Instant>,
    /// 任务栏行情条状态（仅 Windows）
    #[cfg(windows)]
    bar: taskbar::BarState,
}

impl StockApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        codes: Vec<String>,
        mut app_cfg: AppConfig,
    ) -> Self {
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        cc.egui_ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        });
        app_cfg.sanitize();

        // 6 个 taskbar_* 配置位进程级下发。注意：这不改变 taskbar::enabled()
        // 的视口开关语义（STOCK_APP_TASKBAR=0 关闭、未设置时默认开启视口）。
        #[cfg(windows)]
        taskbar::configure(&app_cfg);

        let cfg = Arc::new(SharedCfg {
            codes: Mutex::new(codes.clone()),
            force: AtomicBool::new(false),
            interval: AtomicU64::new(app_cfg.refresh_secs),
        });
        let (tx, rx) = channel();
        spawn_worker(cfg.clone(), cc.egui_ctx.clone(), tx, app_cfg.clone());

        // 与 Python 版 stocks.db 同 schema 的本地股票库，用于设置窗口搜索。
        // 打开失败不阻断主界面（搜索功能降级为不可用）。
        let store = match StockStore::open(config::data_dir().join("stocks.db")) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("[store] 股票库打开失败，搜索功能降级: {e}");
                None
            }
        };

        // 阶段 2：只读导入现成拼音库，只在启动期调用一次并缓存到 self.pinyin_map。
        // 失败静默降级为空 Map，不阻断主界面；真正的填充在 drain() 的 Catalog 分支。
        let pinyin_map = stock_core::import_pinyin_from(app_cfg.resolve_pinyin_db_path());

        #[cfg(windows)]
        if taskbar::enabled() {
            taskbar::spawn_coordinator(cc.egui_ctx.clone());
        }

        Self {
            cfg,
            rx,
            app_cfg: app_cfg.clone(),
            store,
            pinyin_map,
            rows: Vec::new(),
            has_seal: false,
            breadth: Breadth::default(),
            dark_date: None,
            dark_count: 0,
            dark_note: None,
            errors: Vec::new(),
            last_update: None,
            watchlist: codes,
            // STOCK_APP_OPEN_SETTINGS=1：启动直接进设置页（也用于自动化截图验收）。
            show_settings: settings_logic::open_settings_on_start(
                std::env::var("STOCK_APP_OPEN_SETTINGS").ok().as_deref(),
            ),
            settings_tab: SettingsTab::default(),
            settings_draft: None,
            settings_z_lowered: false,
            last_size: Vec2::ZERO,
            last_resize: None,
            #[cfg(windows)]
            bar: taskbar::BarState::new(),
        }
    }

    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Snapshot(s) => {
                    self.has_seal = s.has_seal;
                    self.rows = s.rows;
                    self.errors = s.errors;
                    if s.breadth.total > 0 {
                        self.breadth = s.breadth;
                    }
                    self.last_update = Some(now_hhmm());
                }
                WorkerMsg::Breadth(b) => self.breadth = b,
                WorkerMsg::Catalog(mut records) => {
                    // 阶段 2：在 upsert_stocks 之前按 code 填充 pinyin/abbr
                    // （未命中的新股走轻量降级规则）；返回值仅为填充计数，有意忽略。
                    let _ = stock_core::apply_pinyin(&mut records, &self.pinyin_map);
                    // SQLite 连接只在 UI 线程持有，避免跨线程同步开销
                    let result = self.store.as_ref().map(|s| s.upsert_stocks(&records));
                    if let Some(Err(e)) = result {
                        if self.errors.len() < 10 {
                            self.errors.push(format!("股票库写入失败: {e}"));
                        }
                    }
                }
                WorkerMsg::Dark(s) => {
                    self.dark_date = s.date;
                    self.dark_count = s.count;
                    self.dark_note = s.note;
                }
                WorkerMsg::Fatal(e) => self.errors.push(e),
            }
        }
    }

    fn commit_watchlist(&mut self) {
        if let Ok(mut g) = self.cfg.codes.lock() {
            *g = self.watchlist.clone();
        }
        let _ = save_watchlist(&self.watchlist);
        self.cfg.force.store(true, Ordering::Relaxed);
    }

    /// 让 OS 窗口尺寸跟随内容（对应 Python 的 `adjust_window_height`）。
    ///
    /// 注意：窗口创建时 DPI 可能还是 1.0，进入事件循环后才变成 1.5，
    /// 所以不能只在“期望尺寸变化”时下发，必须比对**实际** inner_rect 才稳。
    /// 字号大于 22px 时行高会抬高，此处按行数补上高度差；默认 13px 时
    /// `effective_row_height == ROW_HEIGHT`，补值为 0，既有 309×218 布局零变化。
    fn sync_window_size(&mut self, ctx: &egui::Context) {
        let n = self.rows.len().max(1);
        let (w, h) = window_size(n, self.has_seal);
        let extra =
            (settings_logic::effective_row_height(self.app_cfg.font_size) - ROW_HEIGHT) * n as f32;
        let want = Vec2::new(w, h + extra.max(0.0));

        let current = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
        let needs = match current {
            Some(c) => (c - want).length() > 0.5,
            None => true,
        };
        if std::env::var("STOCK_APP_DEBUG").is_ok() {
            let ppp = ctx.pixels_per_point();
            eprintln!(
                "[size] ppp={ppp:.2} inner_rect={:?} want={:?} needs={needs}",
                current, want
            );
        }
        if !needs {
            return;
        }
        // 限流：避免尺寸收敛期间每帧都下发
        if let Some(t) = self.last_resize {
            if t.elapsed() < Duration::from_millis(150) {
                return;
            }
        }
        self.last_resize = Some(Instant::now());
        self.last_size = want;
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
    }

    /// 顶部 3px 涨跌家数条（红-灰-绿按比例分段，带渐变）
    fn paint_breadth(&self, painter: &egui::Painter, rect: Rect) {
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), STATUS_BAR_HEIGHT));
        let b = self.breadth;
        if b.total == 0 {
            // 无数据时整条红色渐变（与 Python 版一致）
            h_gradient(
                painter,
                bar,
                Color32::from_rgba_unmultiplied(231, 76, 60, 220),
                Color32::from_rgba_unmultiplied(231, 76, 60, 180),
            );
            return;
        }
        let total = b.total as f32;
        let up_w = rect.width() * b.up as f32 / total;
        let down_w = rect.width() * b.down as f32 / total;
        let flat_w = rect.width() - up_w - down_w;

        let mut x = rect.left();
        if up_w > 0.0 {
            h_gradient(
                painter,
                Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(up_w, bar.height())),
                Color32::from_rgba_unmultiplied(255, 69, 0, 220),
                Color32::from_rgba_unmultiplied(231, 76, 60, 200),
            );
            x += up_w;
        }
        if flat_w > 0.0 {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(flat_w, bar.height())),
                0.0,
                Color32::from_rgba_unmultiplied(128, 128, 128, 100),
            );
            x += flat_w;
        }
        if down_w > 0.0 {
            h_gradient(
                painter,
                Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(down_w, bar.height())),
                Color32::from_rgba_unmultiplied(39, 174, 96, 200),
                Color32::from_rgba_unmultiplied(30, 132, 73, 220),
            );
        }
    }

    /// 关闭设置窗口并丢弃草稿（取消 / 右上角 ✕）。零写盘、零 commit、零回滚需求：
    /// 编辑期从未写过 `app_cfg` / `watchlist`。
    fn close_settings(&mut self) {
        settings_logic::discard_draft(&mut self.settings_draft);
        self.show_settings = false;
        self.settings_tab = SettingsTab::default();
    }

    /// 「确定」：校验 → `sanitize()` → 落盘 → 下发真生效项 → commit 自选股 → 关闭。
    /// 校验或写盘失败：窗口内红字、保持打开、不改任何生效状态。
    fn confirm_settings(&mut self) {
        let Some(d) = self.settings_draft.as_ref() else {
            self.show_settings = false;
            return;
        };
        // C-03：非法刷新频率 / 非法 HH:MM 在此被拒绝，`try_apply_draft` 返回 Err，
        // 不会产生任何待落盘的 cfg；下面的写盘与 interval.store 都只在 Ok 分支。
        let outcome: Result<(AppConfig, Vec<String>), String> = settings_logic::try_apply_draft(d);

        match outcome {
            Err(msg) => {
                if let Some(d) = self.settings_draft.as_mut() {
                    d.error = Some(msg);
                }
                // 校验失败：保持窗口打开，不写盘、不改 app_cfg / watchlist
            }
            Ok((cfg, watchlist)) => {
                // 先落盘，失败则不改任何生效状态（对齐「确定前不产生副作用」）。
                if let Err(e) = config::save(&cfg) {
                    if let Some(d) = self.settings_draft.as_mut() {
                        d.error = Some(format!("配置保存失败: {e}"));
                    }
                    return;
                }
                self.app_cfg = cfg;
                // 真生效项 ①：行情刷新间隔下发到后台线程
                self.cfg
                    .interval
                    .store(self.app_cfg.refresh_secs, Ordering::Relaxed);
                // 真生效项 ②：任务栏 6 项下发（仅 Windows）
                #[cfg(windows)]
                taskbar::configure(&self.app_cfg);
                // 真生效项 ③：字号 / 透明度由渲染直接读 self.app_cfg，无需额外
                // 下发；下一次 ui() 立即生效。字体族按 C-06 仅记录偏好、不参与渲染。
                self.watchlist = watchlist;
                self.commit_watchlist();
                self.cfg.force.store(true, Ordering::Relaxed);
                self.close_settings();
            }
        }
    }

    /// 设置窗口整体（第十四轮重构：交易终端 · 单色仪表）。
    ///
    /// 设计审核结论：第十二轮四区卡片版实机仍「满屏文字 + 满屏描边」——
    /// 17 个令牌里蓝 / 绿 / 黄 / 红彩色徽章同时出现，每张卡片都有标题 +
    /// 副标题 + 大段灰字说明，底栏 104px 挤了 8 个控件（含 disabled 假按钮），
    /// 左栏还占 178px 放两整段图例。现收敛为：中性灰阶 + 唯一琥珀强调色、
    /// 行式表单、细线分区、未启用能力默认折叠，并新增行情条实时预览。
    /// `Panel` 精确占位、草稿语义、31 个配置位、既有校验与单测全部不变。
    fn draw_settings(
        &mut self,
        ui: &mut egui::Ui,
        search_results: &[(String, String)],
    ) -> SettingsAction {
        settings_apply_theme(ui);
        ui.set_min_width(420.0);

        // 把草稿临时取出为独占值：4 个 Panel 的闭包都要可变借用草稿，
        // 直接借 self 会与 settings_tab / errors 等字段冲突。返回前放回。
        let Some(mut draft) = self.settings_draft.take() else {
            return SettingsAction::Cancel;
        };

        let tab = self.settings_tab;
        let mut clicked_tab: Option<SettingsTab> = None;
        let mut action = SettingsAction::None;

        // 渲染期只读快照（闭包外取，避免借用冲突）。
        let last_update = self.last_update.clone().unwrap_or_else(|| "--".to_string());
        let runtime_errors = self.errors.clone();
        let dark_date = self
            .dark_date
            .clone()
            .unwrap_or_else(|| "未取到".to_string());
        let dark_note = self
            .dark_note
            .as_ref()
            .map(|n| format!("（{n}）"))
            .unwrap_or_default();
        let status_line = format!(
            "刷新 {}s · 上次 {} · 暗盘 {} · {} 条{}",
            draft.cfg.refresh_secs, last_update, dark_date, self.dark_count, dark_note
        );
        let error_text = draft.error.clone();

        // ① 顶栏 56px：只放身份信息，不放长句说明（说明归内容区页标题下）。
        egui::Panel::top("settings_header")
            .exact_size(56.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(UI_PANEL)
                    .inner_margin(Margin::symmetric(20, 17)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("设置").size(18.0).strong().color(UI_TEXT));
                    ui.label(RichText::new("/").size(13.0).color(UI_LINE));
                    ui.label(RichText::new("A 股行情监控").size(11.0).color(UI_FAINT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("草稿 · 未保存").size(11.0).color(UI_ACCENT));
                    });
                });
            });

        // ② 底栏 60px：状态一行 + 取消 / 保存设置。
        // 旧版把「开机启动 / 刷新频率 / 版本号 / 检查更新(disabled)」全塞在这里，
        // 8 个控件挤 104px；刷新频率移入显示设置页，假按钮删除，版本移到左栏底。
        egui::Panel::bottom("settings_footer")
            .exact_size(60.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(UI_PANEL)
                    .inner_margin(Margin::symmetric(20, 14)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(status_line.as_str())
                            .size(11.0)
                            .color(UI_FAINT),
                    );
                    if !runtime_errors.is_empty() {
                        ui.label(
                            RichText::new(runtime_errors.join(" / "))
                                .size(11.0)
                                .color(UI_ERR),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // right_to_left：先放的靠右 → 视觉顺序「取消 | 保存设置」。
                        let save = egui::Button::new(
                            RichText::new("保存设置").size(12.5).strong().color(UI_BG),
                        )
                        .fill(UI_ACCENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6));
                        if ui.add_sized(Vec2::new(104.0, 32.0), save).clicked() {
                            action = SettingsAction::Confirm;
                        }
                        let cancel =
                            egui::Button::new(RichText::new("取消").size(12.5).color(UI_SUB))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0, UI_LINE))
                                .corner_radius(CornerRadius::same(6));
                        if ui.add_sized(Vec2::new(76.0, 32.0), cancel).clicked() {
                            action = SettingsAction::Cancel;
                        }
                    });
                });
            });

        // ③ 左栏 148px：只放 3 个页签 + 版本号。
        // 旧版在这里放「标记说明」两整段图例（生效 / 仅配置位），占掉 178px
        // 却没有任何交互价值；现改为「未启用能力」在对应页内用一处折叠说明。
        egui::Panel::left("settings_nav")
            .exact_size(148.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(UI_PANEL)
                    .inner_margin(Margin::symmetric(0, 14)),
            )
            .show(ui, |ui| {
                for t in SettingsTab::ALL {
                    if settings_nav_button(ui, t.label(), t == tab) {
                        clicked_tab = Some(t);
                    }
                    ui.add_space(2.0);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("v0.1.0").size(11.0).color(UI_FAINT));
                });
            });

        // ④ 内容区：页标题 + 细线分区 + 行式表单（无卡片描边）。
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(UI_BG)
                    .inner_margin(Margin::symmetric(24, 18)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(tab.label())
                                .size(20.0)
                                .strong()
                                .color(UI_TEXT),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new("改动先留在草稿，点「保存设置」后写入")
                                .size(11.0)
                                .color(UI_FAINT),
                        );
                        ui.add_space(12.0);
                        if let Some(e) = error_text.as_deref() {
                            Frame::new()
                                .fill(UI_ERR_DIM)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("输入有误：{e}"))
                                            .size(12.0)
                                            .color(UI_ERR),
                                    );
                                });
                            ui.add_space(10.0);
                        }
                        match tab {
                            SettingsTab::Watchlist => {
                                settings_watchlist_page(ui, &mut draft, search_results)
                            }
                            SettingsTab::Display => settings_display_page(ui, &mut draft),
                            SettingsTab::Quant => settings_quant_page(ui, &mut draft),
                        }
                        ui.add_space(10.0);
                    });
            });

        if let Some(t) = clicked_tab {
            settings_logic::select_tab(&mut self.settings_tab, t);
        }
        self.settings_draft = Some(draft);
        action
    }
}

/// 设置窗口的独立视口 id（与主窗口 ROOT、任务栏视口互不相同）。
fn settings_viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("stock-app-settings")
}

/// 设置窗口的独立 OS 视口：默认 860×620、最小 700×460、带系统标题栏与 ✕、
/// 可缩放、置顶、激活。**必须显式 `with_transparent(false)`**：eframe 会
/// 让子视口继承 ROOT 的 `transparent=true`（主行情窗是半透明浮窗），
/// 不覆盖的话设置窗口也会变成半透明，后面窗口内容直接透上来。
/// `ViewportBuilder::patch()` 只在值变化时下发命令，每帧重复传同一 builder
/// 不会把用户手动调整过的窗口尺寸拉回默认值。
fn settings_viewport_builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("A 股行情监控设置")
        .with_decorations(true)
        // 第十四轮：更宽更矮，行式表单的标签 / 控件 / 数值三栏不再互相挤压。
        .with_inner_size([860.0, 620.0])
        .with_min_inner_size([700.0, 460.0])
        .with_resizable(true)
        .with_transparent(false)
        .with_always_on_top()
        .with_active(true)
}

// ── 设置界面视觉组件（纯 UI，零状态、零副作用）─────────────────────────

/// 只作用于设置视口的 Ui：间距、圆角、输入底色、选中色。
/// `style_mut()` 修改的是该 Ui 自己的 Style 副本，主窗口 / 行情条不受影响。
fn settings_apply_theme(ui: &mut egui::Ui) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    ui.style_mut().spacing.item_spacing = Vec2::new(10.0, 7.0);
    ui.style_mut().spacing.button_padding = Vec2::new(10.0, 5.0);
    let v = &mut ui.style_mut().visuals;
    v.widgets.inactive.weak_bg_fill = UI_INPUT;
    v.widgets.inactive.bg_fill = UI_INPUT;
    v.widgets.inactive.corner_radius = CornerRadius::same(5);
    v.widgets.hovered.corner_radius = CornerRadius::same(5);
    v.widgets.active.corner_radius = CornerRadius::same(5);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(5);
    v.widgets.inactive.fg_stroke.color = UI_TEXT;
    v.widgets.noninteractive.fg_stroke.color = UI_TEXT;
    v.widgets.active.bg_fill = UI_ACCENT;
    v.widgets.active.fg_stroke.color = UI_BG;
    // egui 0.37 的 Slider 已填充段取 `selection.bg_fill`（slider_core.rs:419），
    // 设成琥珀才能让滑块与开关 / 主按钮形成同一强调色，而不是一条暗灰线。
    v.selection.bg_fill = UI_ACCENT;
    v.selection.stroke = Stroke::new(1.0, UI_ACCENT);
    v.override_text_color = Some(UI_TEXT);
}

/// 分区标题：琥珀小字 + 一条细线。取代旧版「卡片 + 描边 + 副标题」三层噪声。
fn settings_section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(11.0).strong().color(UI_ACCENT));
        ui.add_space(8.0);
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().add(egui::Shape::rect_filled(
            rect,
            CornerRadius::same(0),
            UI_LINE,
        ));
    });
    ui.add_space(5.0);
}

/// 一行短说明。长篇免责文字改为挂在控件上的 hover，或直接删掉。
fn settings_hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(UI_FAINT));
}

/// 侧栏导航：选中态 = 左侧 3px 琥珀竖条 + 淡底，不使用整块彩色描边。
fn settings_nav_button(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let bg = if active {
        UI_ACCENT_DIM
    } else if resp.hovered() {
        UI_INPUT
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .add(egui::Shape::rect_filled(rect, CornerRadius::same(0), bg));
    }
    if active {
        let bar = Rect::from_min_size(rect.left_top(), Vec2::new(3.0, rect.height()));
        ui.painter().add(egui::Shape::rect_filled(
            bar,
            CornerRadius::same(0),
            UI_ACCENT,
        ));
    }
    let fg = if active { UI_ACCENT } else { UI_MUTED };
    ui.painter().text(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(12.5, FontFamily::Proportional),
        fg,
    );
    resp.clicked()
}

/// 设置项一行：左标签 96px，右侧控件吃掉剩余宽度。
fn settings_field(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(96.0, 24.0),
            egui::Label::new(RichText::new(label).size(12.0).color(UI_SUB)),
        );
        add(ui);
    });
}

/// 琥珀开关（替代默认 checkbox 方块，视觉更轻、状态更醒目）。
fn settings_switch(ui: &mut egui::Ui, on: &mut bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let bg = if *on { UI_ACCENT } else { UI_LINE };
    ui.painter()
        .add(egui::Shape::rect_filled(rect, CornerRadius::same(9), bg));
    let cx = if *on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    let dot = if *on { UI_BG } else { UI_SUB };
    ui.painter().add(egui::Shape::circle_filled(
        Pos2::new(cx, rect.center().y),
        6.0,
        dot,
    ));
}

/// 可勾选的显示列：选中 = 琥珀描边 + 琥珀字，未选中 = 灰。
fn settings_chip(ui: &mut egui::Ui, label: &str, on: &mut bool) {
    let (fg, bg, stroke) = if *on {
        (UI_ACCENT, UI_ACCENT_DIM, Stroke::new(1.0, UI_ACCENT))
    } else {
        (UI_MUTED, Color32::TRANSPARENT, Stroke::new(1.0, UI_LINE))
    };
    let btn = egui::Button::new(RichText::new(label).size(11.5).color(fg))
        .fill(bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(5));
    if ui.add_sized(Vec2::new(88.0, 24.0), btn).clicked() {
        *on = !*on;
    }
}

/// 行情条实时预览：按草稿 6 个 `taskbar_*` 字段即时拼出两行样例。
/// 列集合与 `taskbar::visible_columns` 逐项一致（读同一批 AppConfig 字段），
/// 但不依赖 windows-only 模块，保证非 Windows 目标也能编译。
/// 这是本轮「功能实际」的核心：用户勾选前就能看到任务栏会长什么样。
fn settings_bar_preview(ui: &mut egui::Ui, cfg: &AppConfig) {
    let (show_price, show_change, show_dark) = if cfg.taskbar_quote_enabled {
        (
            cfg.taskbar_show_price,
            cfg.taskbar_show_change,
            cfg.taskbar_show_dark_flow,
        )
    } else {
        (false, false, false)
    };
    Frame::new()
        .fill(UI_SURFACE)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (name, price, change, dark, up) in [
                ("贵州茅台", "1688.00", "+1.25%", "+2.0 亿", true),
                ("平安银行", "11.42", "-0.61%", "-6014 万", false),
            ] {
                ui.horizontal(|ui| {
                    let num = if up { UI_UP } else { UI_DOWN };
                    ui.add_sized(
                        Vec2::new(92.0, 18.0),
                        egui::Label::new(RichText::new(name).size(12.0).color(UI_TEXT)),
                    );
                    if show_price {
                        ui.add_sized(
                            Vec2::new(78.0, 18.0),
                            egui::Label::new(RichText::new(price).size(12.0).color(UI_TEXT)),
                        );
                    }
                    if show_change {
                        ui.add_sized(
                            Vec2::new(76.0, 18.0),
                            egui::Label::new(RichText::new(change).size(12.0).color(num)),
                        );
                    }
                    if show_dark {
                        ui.add_sized(
                            Vec2::new(88.0, 18.0),
                            egui::Label::new(RichText::new(dark).size(12.0).color(num)),
                        );
                    }
                });
            }
        });
}

impl eframe::App for StockApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 【第十一轮】winit 0.30 的「无边框」窗口仍带 WS_BORDER / WS_EX_WINDOWEDGE，
        // DWM 按样式画 1px 边框；改 resizable 只动 WS_SIZEBOX，去不掉它。
        // HWND 要等窗口创建完才有，失败时下帧重试。
        #[cfg(windows)]
        {
            use std::sync::atomic::{AtomicBool, Ordering};
            static ROOT_FRAME_FIXED: AtomicBool = AtomicBool::new(false);
            if !ROOT_FRAME_FIXED.load(Ordering::Relaxed)
                && crate::taskbar::strip_main_window_frame()
            {
                ROOT_FRAME_FIXED.store(true, Ordering::Relaxed);
            }
            if self.show_settings {
                crate::taskbar::tint_settings_border();
            }
        }
        self.drain();
        let ctx = ui.ctx().clone();
        self.sync_window_size(&ctx);

        // 设置窗口打开期间把主行情窗降为普通层级：两者同为 always_on_top 时，
        // 309×218 的半透明浮窗会盖在设置窗口上。关闭设置后恢复置顶。
        // 只在状态变化时下发命令，避免每帧刷 z 序。
        if self.show_settings != self.settings_z_lowered {
            let level = if self.show_settings {
                egui::WindowLevel::Normal
            } else {
                egui::WindowLevel::AlwaysOnTop
            };
            ctx.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::WindowLevel(level),
            );
            self.settings_z_lowered = self.show_settings;
        }

        // 行情条右键菜单点过「设置」
        #[cfg(windows)]
        if taskbar::enabled() && taskbar::take_settings_request() {
            self.show_settings = true;
        }

        let rect = ui.max_rect();
        let painter = ui.painter().clone();

        // 背景（半透明，对应 #1e1e1e + alpha）
        painter.rect_filled(rect, 0.0, bg_color(self.app_cfg.transparency));

        self.paint_breadth(&painter, rect);

        // 行：字号 / 行高按当前生效配置构造（默认 13px 与旧版逐值一致）；
        // 字体族恒为 cjk_bold（C-06：font_family 仅配置位、不参与渲染）
        let cols = columns(self.has_seal);
        let font = row_font(&self.app_cfg);
        let row_h = settings_logic::effective_row_height(self.app_cfg.font_size);
        let top = rect.top() + STATUS_BAR_HEIGHT;
        let mut right_edge = rect.left();
        let mut col_rights = Vec::with_capacity(cols.len());
        for w in &cols {
            right_edge += *w;
            col_rights.push(right_edge);
        }

        for (i, row) in self.rows.iter().enumerate() {
            let y = top + i as f32 * row_h;
            let row_rect =
                Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), row_h));
            if let Some(bg) = row.bg_hex() {
                painter.rect_filled(row_rect, 0.0, hex(bg));
            }
            let cy = y + row_h / 2.0;

            painter.text(
                Pos2::new(rect.left() + 4.0, cy),
                Align2::LEFT_CENTER,
                &row.name_text,
                font.clone(),
                hex(row.color_hex),
            );
            let price_color = hex(row.color_hex);
            painter.text(
                Pos2::new(col_rights[1] - 4.0, cy),
                Align2::RIGHT_CENTER,
                &row.price_text,
                font.clone(),
                price_color,
            );
            painter.text(
                Pos2::new(col_rights[2] - 4.0, cy),
                Align2::RIGHT_CENTER,
                &row.change_text,
                font.clone(),
                price_color,
            );

            let dark_right = col_rights[col_rights.len() - 1] - 4.0;
            if self.has_seal {
                let seal_color = match row.seal_kind {
                    Some(stock_core::SealKind::Up) => hex(row.color_hex),
                    Some(stock_core::SealKind::Down) => hex("#27ae60"),
                    None => hex("#888888"),
                };
                painter.text(
                    Pos2::new(col_rights[3] - 4.0, cy),
                    Align2::RIGHT_CENTER,
                    &row.seal_text,
                    font.clone(),
                    seal_color,
                );
            }
            painter.text(
                Pos2::new(dark_right, cy),
                Align2::RIGHT_CENTER,
                &row.dark_text,
                font.clone(),
                hex(row.dark_color),
            );
        }

        // 交互：拖拽移动窗口 + 右键菜单
        let resp = ui.interact(
            rect,
            ui.scope_id().with("main_root"),
            Sense::click_and_drag(),
        );
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        resp.context_menu(|ui| {
            if ui.button("设置…").clicked() {
                self.show_settings = true;
                ui.close();
            }
            ui.separator();
            if ui.button("退出").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });

        // 草稿生命周期：窗口关闭时清理残留；打开且无草稿时从生效状态初始化。
        if !self.show_settings && self.settings_draft.is_some() {
            settings_logic::discard_draft(&mut self.settings_draft);
        }
        if self.show_settings && self.settings_draft.is_none() {
            self.settings_draft = Some(settings_logic::new_draft(&self.app_cfg, &self.watchlist));
            self.settings_tab = SettingsTab::default();
        }

        // 搜索结果在 UI 闭包外算好：避免在闭包里同时借用只读 store 与 &mut self。
        let search_kw: String = if self.show_settings {
            self.settings_draft
                .as_ref()
                .map(|d| d.search_kw.trim().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let search_results: Vec<(String, String)> = if search_kw.is_empty() {
            Vec::new()
        } else {
            self.store
                .as_ref()
                .and_then(|s| s.search(&search_kw, 8).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.code, r.name))
                .collect()
        };

        if self.show_settings {
            let mut action = SettingsAction::None;
            let mut close_requested = false;
            // 【实机修复】不能用 egui::Window：主窗口 ROOT 视口被
            // sync_window_size() 每帧强制压到 309×218 逻辑像素，画在 ROOT 内的
            // 浮动窗口会被裁剪/挤压，560px 的设置面板全部堆在 300×200 里。
            // 改为独立二级视口（与任务栏行情条同一机制），拥有自己的 OS 窗口、
            // 标题栏、可调尺寸与完整可用区域。
            ctx.show_viewport_immediate(
                settings_viewport_id(),
                settings_viewport_builder(),
                |settings_ui, _| {
                    // OS 标题栏 ✕ 与「取消」同语义。
                    if settings_ui.input(|i| i.viewport().close_requested()) {
                        close_requested = true;
                    }
                    // CentralPanel 铺满整个视口并绘制不透明 panel_fill；裸 root Ui
                    // 只画控件，窗口边缘会透出桌面（eframe 继承 ROOT 透明 GL 底色）。
                    egui::CentralPanel::default()
                        .frame(Frame::new().fill(UI_BG))
                        .show(settings_ui, |panel_ui| {
                            action = self.draw_settings(panel_ui, &search_results);
                        });
                },
            );

            if close_requested {
                self.close_settings();
            } else {
                match action {
                    SettingsAction::Confirm => self.confirm_settings(),
                    SettingsAction::Cancel => self.close_settings(),
                    SettingsAction::None => {}
                }
            }
        }

        // 任务栏行情条：egui 二级视口（几何与 z 序由 taskbar 协调线程独占管理）
        #[cfg(windows)]
        if taskbar::enabled() {
            if std::env::var("STOCK_APP_DEBUG").is_ok() {
                eprintln!("[bar] show_viewport_immediate 行={}", self.rows.len());
            }
            ctx.show_viewport_immediate(taskbar::viewport_id(), taskbar::builder(), |bar_ui, _| {
                taskbar::bar_ui(&mut self.bar, bar_ui, &self.rows, self.breadth);
            });
        }
    }
}

// ── 设置窗口各页（只绑草稿，不触碰 self.app_cfg / self.watchlist）────────

/// P1 自选股管理：列表 / 添加 / 搜索，三段细线分区，无卡片壳。
fn settings_watchlist_page(
    ui: &mut egui::Ui,
    d: &mut SettingsDraft,
    search_results: &[(String, String)],
) {
    settings_section(ui, "自选股列表");
    settings_hint(
        ui,
        &format!("共 {} 只 · 取消或关闭窗口自动回滚", d.watchlist.len()),
    );
    if d.watchlist.is_empty() {
        settings_hint(ui, "暂无自选股，可在下方添加");
    }
    let mut remove: Option<usize> = None;
    for (i, code) in d.watchlist.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new(28.0, 22.0),
                egui::Label::new(
                    RichText::new(format!("{:02}", i + 1))
                        .size(11.0)
                        .color(UI_FAINT),
                ),
            );
            ui.add_sized(
                Vec2::new(160.0, 22.0),
                egui::Label::new(RichText::new(code.as_str()).size(12.0).color(UI_TEXT)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // CJK 字体不含 U+2715「✕」，保持纯中文避免空心方块。
                let del = egui::Button::new(RichText::new("删除").size(11.0).color(UI_ERR))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(4));
                if ui.add_sized(Vec2::new(44.0, 22.0), del).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        settings_logic::remove_watchlist_code(&mut d.watchlist, i);
        d.error = None;
    }

    settings_section(ui, "添加自选股");
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut d.new_code)
                .hint_text("600519 / sz000559 / hk00700")
                .desired_width(220.0),
        );
        let submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let add = egui::Button::new(RichText::new("添加").size(12.0).strong().color(UI_BG))
            .fill(UI_ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(5));
        let clicked = ui.add_sized(Vec2::new(72.0, 24.0), add).clicked();
        if submit || clicked {
            match settings_logic::add_watchlist_code(&mut d.watchlist, &d.new_code) {
                Ok(_) => {
                    d.new_code.clear();
                    d.error = None;
                }
                Err(e) => d.error = Some(e),
            }
        }
        settings_hint(ui, "回车或点「添加」，自动规范化并去重");
    });

    settings_section(ui, "搜索并添加");
    let _ = ui.add(
        egui::TextEdit::singleline(&mut d.search_kw)
            .hint_text("代码 / 名称 / 拼音 / 首字母，最多 8 条")
            .desired_width(300.0),
    );
    if !d.search_kw.trim().is_empty() && search_results.is_empty() {
        settings_hint(ui, "无匹配（首次启动需等一次全市场刷新建库）");
    }
    let mut add_from_search: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        for (code, name) in search_results {
            let btn = egui::Button::new(
                RichText::new(format!("{code}  {name}"))
                    .size(11.5)
                    .color(UI_SUB),
            )
            .fill(UI_INPUT)
            .stroke(Stroke::new(1.0, UI_LINE))
            .corner_radius(CornerRadius::same(5));
            if ui.add(btn).clicked() {
                add_from_search = Some(code.clone());
            }
        }
    });
    if let Some(code) = add_from_search {
        match settings_logic::add_watchlist_code(&mut d.watchlist, &code) {
            Ok(_) => d.error = None,
            Err(e) => d.error = Some(e),
        }
    }
}

/// P2 显示设置：只把**真正生效**的控件放在主区，假控件收进默认折叠区。
fn settings_display_page(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    settings_section(ui, "窗口");
    settings_field(ui, "字体大小", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 62.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.font_size,
                    settings_logic::MIN_FONT_SIZE..=settings_logic::MAX_FONT_SIZE,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} px", d.cfg.font_size))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "透明度", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 62.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.transparency,
                    settings_logic::MIN_TRANSPARENCY..=settings_logic::MAX_TRANSPARENCY,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} %", d.cfg.transparency))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "刷新频率", |ui| {
        ui.add(egui::TextEdit::singleline(&mut d.refresh_text).desired_width(52.0));
        settings_hint(ui, "秒 · 1-60，保存后即时生效");
    });

    settings_section(ui, "任务栏行情条");
    ui.horizontal(|ui| {
        ui.label(RichText::new("显示行情数字").size(12.0).color(UI_SUB));
        settings_switch(ui, &mut d.cfg.taskbar_quote_enabled);
        settings_hint(ui, "关闭后只显示名称");
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        settings_chip(ui, "价格", &mut d.cfg.taskbar_show_price);
        settings_chip(ui, "涨跌幅", &mut d.cfg.taskbar_show_change);
        settings_chip(ui, "暗盘资金", &mut d.cfg.taskbar_show_dark_flow);
    });
    ui.add_space(6.0);
    settings_field(ui, "每页只数", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 48.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.taskbar_per_page,
                    settings_logic::MIN_PER_PAGE..=settings_logic::MAX_PER_PAGE,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} 只", d.cfg.taskbar_per_page))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "轮播间隔", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 48.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.taskbar_carousel_interval,
                    settings_logic::MIN_CAROUSEL..=settings_logic::MAX_CAROUSEL,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} s", d.cfg.taskbar_carousel_interval))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });

    settings_section(ui, "实时预览");
    settings_bar_preview(ui, &d.cfg);
    settings_hint(
        ui,
        "按当前勾选即时预览任务栏；暗盘取数完成前该列显示 --，指数行无暗盘数据。",
    );

    // 未启用能力不再占主视觉：默认折叠，展开仍可编辑并保存，31 个配置位零删减。
    ui.add_space(12.0);
    egui::CollapsingHeader::new(
        RichText::new("未启用能力 · 字体族 / 开机启动")
            .size(11.5)
            .color(UI_MUTED),
    )
    .default_open(false)
    .show(ui, |ui| {
        settings_hint(ui, "以下两项只写入配置，不接入渲染、不写启动项。");
        settings_field(ui, "字体族", |ui| {
            ui.add(egui::TextEdit::singleline(&mut d.cfg.font_family).desired_width(180.0));
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut d.cfg.auto_start, "开机启动");
            settings_hint(ui, "仅记录偏好，不写注册表");
        });
    });
}

/// P3 量化预警：默认只显示一句诚实状态，未启用参数收进折叠区。
/// 旧版 8 个滑块 + 4 个点了没反应的 disabled 按钮铺满整页，是「功能不实际」
/// 的主要来源；现全部保留可编辑性但不占主视觉。
fn settings_quant_page(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    Frame::new()
        .fill(UI_ACCENT_DIM)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("以下参数只写入配置文件，后台扫描 / 定时复盘 / 真实推送尚未启用")
                    .size(12.0)
                    .color(UI_ACCENT),
            );
            settings_hint(ui, "本界面不发起任何网络请求、导出或外发动作。");
        });

    ui.add_space(12.0);
    egui::CollapsingHeader::new(RichText::new("展开参数").size(12.0).color(UI_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            settings_section(ui, "扫描参数");
            ui.checkbox(&mut d.cfg.quant_enabled, "开启智能扫描（仅保存配置）");
            settings_field(ui, "扫描间隔", |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 22.0),
                    egui::Slider::new(&mut d.cfg.quant_scan_interval, 30u64..=3600u64),
                );
            });
            settings_field(ui, "复盘时刻", |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut d.report_times_text)
                        .hint_text("11:35,15:05")
                        .desired_width(180.0),
                );
            });
            let parsed = settings_logic::parse_report_times(&d.report_times_text);
            if parsed.used_fallback {
                settings_hint(ui, "留空回落 11:35,15:05；含非法时间将红字提示且不保存");
            }
            settings_field(ui, "最低推送评分", |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 22.0),
                    egui::Slider::new(&mut d.cfg.quant_min_push_score, -5i32..=5i32),
                );
            });
            settings_field(ui, "同信号冷却", |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 22.0),
                    egui::Slider::new(&mut d.cfg.quant_alert_cooldown, 1u64..=86400u64),
                );
            });
            settings_field(ui, "评分变化阈值", |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 22.0),
                    egui::Slider::new(&mut d.cfg.quant_alert_score_threshold, 0i32..=10i32),
                );
            });
            settings_field(ui, "复盘窗口", |ui| {
                ui.add_sized(
                    Vec2::new(ui.available_width(), 22.0),
                    egui::Slider::new(&mut d.cfg.report_trigger_window_minutes, 1i64..=240i64),
                );
            });
            ui.checkbox(&mut d.cfg.quant_alert_merge_enabled, "同一股票多信号合并");

            settings_section(ui, "顺延能力（只读）");
            ui.label(
                RichText::new(format!(
                    "收盘导出={} / 导出目录={} / 推送开关={} / 推送模式={}",
                    on_off(d.cfg.close_export_enabled),
                    d.cfg.export_dir.as_deref().unwrap_or("未设置"),
                    on_off(d.cfg.push_enabled),
                    d.cfg.push_mode.as_deref().unwrap_or("未设置"),
                ))
                .size(11.5)
                .color(UI_MUTED),
            );
            settings_hint(
                ui,
                "测试推送 / 导出 Excel / 抓取全网数据 / 手动刷新暗盘：能力顺延，界面不提供无效按钮。",
            );
            settings_hint(
                ui,
                "企微凭据不在本界面配置、不落盘；31 个配置字段已冻结，不新增字段与控件。",
            );
        });
}

fn on_off(v: bool) -> &'static str {
    if v {
        "开"
    } else {
        "关"
    }
}

/// 行文本字体（C-06）：本轮**只改字号**，字体族恒为 `cjk_bold`。
/// `font_family` 仅记录偏好，实际字体文件由 `STOCK_APP_FONT` 指定、重启后生效；
/// 这里刻意不读 `cfg.font_family`，避免出现「UI 声称已生效但渲染未变」的虚报。
fn row_font(cfg: &AppConfig) -> FontId {
    let size = if cfg.font_size == 0 {
        settings_logic::DEFAULT_FONT_SIZE as f32
    } else {
        cfg.font_size as f32
    };
    FontId::new(size, FontFamily::Name("cjk_bold".into()))
}

fn bg_color(transparency: u8) -> Color32 {
    // compute_background_alpha: 128 + 127 * transparency/100
    let alpha = (128.0 + 127.0 * transparency as f32 / 100.0).clamp(128.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(BG_RGB.0, BG_RGB.1, BG_RGB.2, alpha)
}

/// 水平渐变矩形（egui 用顶点着色实现）
pub(crate) fn h_gradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    painter.add(egui::Shape::mesh(mesh));
}

pub(crate) fn hex(h: &str) -> Color32 {
    let s = h.trim_start_matches('#');
    if s.len() < 6 {
        return Color32::GRAY;
    }
    let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(200);
    let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(200);
    let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(200);
    Color32::from_rgb(r, g, b)
}

fn now_hhmm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    easyquotation::hhmm_from_epoch_secs(secs as i64)
}

/// 加载中文粗体字体（C-06 / §6 S1：本轮**不注册多字体族**）。
///
/// 优先级：`STOCK_APP_FONT` 指定文件 > 微软雅黑 Bold > 黑体 > 等线
/// （TTF/TTC，egui 可直接解析）。链首由 [`settings_logic::font_candidates`]
/// 保证，env 只在启动期此处读一次，**不**在每帧 `row_font()` 里读（渲染热路径）。
/// `font_family` 只是配置位：真正决定主窗口行文本字形的是 `cjk_bold` 的字体文件，
/// 而该文件优先由 `STOCK_APP_FONT` 指定、重启后生效；`row_font()` 恒用 `cjk_bold`，
/// 因此与 `b0d7f03` 的既有用法逐字一致、零回退（§6 S2）。
///
/// 注：`msyhbd.ttc` 是字体集合（TTC），epaint 取 index 0，阶段 5 已验证可解析；
/// 重设 `FontDefinitions` 注册多族的风险高且无像素级离线基准，按 §6 S1 一律不做。
fn install_fonts(ctx: &egui::Context) {
    let env_font = std::env::var("STOCK_APP_FONT").ok();
    let bold_candidates = settings_logic::font_candidates(env_font.as_deref());
    let mut fonts = egui::FontDefinitions::default();

    let mut bold_bytes: Option<Vec<u8>> = None;
    for path in bold_candidates {
        if path.is_empty() {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            bold_bytes = Some(bytes);
            break;
        }
    }

    if let Some(bytes) = bold_bytes {
        fonts.font_data.insert(
            "cjk_bold".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        // 粗体族：只用于表格行
        fonts.families.insert(
            FontFamily::Name("cjk_bold".into()),
            vec!["cjk_bold".to_owned()],
        );
        // 常规族也挂上，保证设置窗口里的中文可显示
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("cjk_bold".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

// ── 自选股持久化 ────────────────────────────────────────────

fn watchlist_path() -> std::path::PathBuf {
    config::data_dir().join("watchlist.json")
}

pub fn load_watchlist() -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(watchlist_path()) else {
        return default_watchlist();
    };
    match serde_json::from_str::<Vec<String>>(&text) {
        Ok(v) if !v.is_empty() => v,
        _ => default_watchlist(),
    }
}

pub fn save_watchlist(codes: &[String]) -> std::io::Result<()> {
    let path = watchlist_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(codes)?)
}

/// 默认自选（取自 stock_monitor 现有配置，便于与原界面逐行对照）
pub fn default_watchlist() -> Vec<String> {
    [
        "sz000559", "sh600879", "sh605296", "sh000001", "sh688110", "sh600452", "sz300502",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

// ── 设置界面离线单测（零网络 / 零写盘 / 零环境变量污染 / 零文件扫描）──────
#[cfg(test)]
mod settings_tests {
    use super::settings_logic::*;
    use super::*;

    fn sample_watchlist() -> Vec<String> {
        vec!["sz000559".to_string(), "sh600879".to_string()]
    }

    #[test]
    fn t01_draft_initializes_from_active_config_and_watchlist() {
        let cfg = AppConfig::default();
        let wl = sample_watchlist();
        let d = new_draft(&cfg, &wl);
        assert_eq!(d.cfg.refresh_secs, cfg.refresh_secs);
        assert_eq!(d.cfg.font_size, cfg.font_size);
        assert_eq!(d.cfg.transparency, cfg.transparency);
        assert_eq!(d.cfg.font_family, cfg.font_family);
        assert_eq!(d.cfg.taskbar_quote_enabled, cfg.taskbar_quote_enabled);
        assert_eq!(d.watchlist, wl);
        assert_eq!(d.refresh_text, cfg.refresh_secs.to_string());
        assert_eq!(d.report_times_text, "11:35,15:05");
        assert!(d.error.is_none());
        // 草稿是独立副本：改草稿不影响生效配置
        assert_eq!(cfg.daily_report_times, vec!["11:35", "15:05"]);
    }

    #[test]
    fn t02_apply_writes_values_and_watchlist() {
        let mut d = new_draft(&AppConfig::default(), &sample_watchlist());
        d.cfg.font_size = 20;
        d.cfg.transparency = 55;
        d.cfg.taskbar_quote_enabled = false; // 默认已开启，这里验证「可以关闭」
        d.refresh_text = "12".to_string();
        d.report_times_text = "10:00,14:30".to_string();
        d.watchlist.push("sh600519".to_string());

        let values = validate_draft(&d).expect("合法草稿应通过校验");
        let (cfg, wl) = apply_draft(&d, values);
        assert_eq!(cfg.refresh_secs, 12);
        assert_eq!(cfg.font_size, 20);
        assert_eq!(cfg.transparency, 55);
        assert!(!cfg.taskbar_quote_enabled);
        assert_eq!(cfg.daily_report_times, vec!["10:00", "14:30"]);
        assert_eq!(wl.len(), 3);
        assert_eq!(wl[2], "sh600519");
    }

    #[test]
    fn t03_apply_clamps_all_numeric_ranges() {
        let hi = AppConfig {
            font_size: 200,
            transparency: 200,
            taskbar_per_page: 99,
            taskbar_carousel_interval: 999,
            quant_scan_interval: 0,
            quant_min_push_score: -99,
            quant_alert_cooldown: 0,
            quant_alert_score_threshold: 999,
            report_trigger_window_minutes: 999,
            ..AppConfig::default()
        };
        let d = SettingsDraft {
            cfg: hi,
            refresh_text: "5".to_string(),
            report_times_text: "11:35,15:05".to_string(),
            ..new_draft(&AppConfig::default(), &sample_watchlist())
        };
        let (cfg, _) = apply_draft(&d, validate_draft(&d).unwrap());
        assert_eq!(cfg.font_size, 32);
        assert_eq!(cfg.transparency, 100);
        assert_eq!(cfg.taskbar_per_page, 20);
        assert_eq!(cfg.taskbar_carousel_interval, 60);
        assert_eq!(cfg.quant_scan_interval, 30);
        assert_eq!(cfg.quant_min_push_score, -5);
        assert_eq!(cfg.quant_alert_cooldown, 1);
        assert_eq!(cfg.quant_alert_score_threshold, 10);
        assert_eq!(cfg.report_trigger_window_minutes, 240);

        let lo = AppConfig {
            font_size: 0,
            taskbar_per_page: 0,
            taskbar_carousel_interval: 0,
            quant_min_push_score: 99,
            quant_alert_score_threshold: -99,
            report_trigger_window_minutes: 0,
            ..AppConfig::default()
        };
        let d2 = SettingsDraft {
            cfg: lo,
            refresh_text: "1".to_string(),
            report_times_text: "11:35".to_string(),
            ..new_draft(&AppConfig::default(), &sample_watchlist())
        };
        let (cfg2, _) = apply_draft(&d2, validate_draft(&d2).unwrap());
        assert_eq!(cfg2.font_size, 8);
        assert_eq!(cfg2.taskbar_per_page, 1);
        assert_eq!(cfg2.taskbar_carousel_interval, 1);
        assert_eq!(cfg2.quant_min_push_score, 5);
        assert_eq!(cfg2.quant_alert_score_threshold, 0);
        assert_eq!(cfg2.report_trigger_window_minutes, 1);
        assert_eq!(cfg2.refresh_secs, 1);
    }

    #[test]
    fn t04_discard_leaves_active_state_untouched() {
        // 模拟「打开 → 编辑 → 取消」：生效状态从未被任何纯函数写入。
        let active_cfg = AppConfig::default();
        let active_wl = sample_watchlist();
        let mut slot = Some(new_draft(&active_cfg, &active_wl));
        {
            let d = slot.as_mut().unwrap();
            d.cfg.font_size = 32;
            d.cfg.transparency = 12;
            d.cfg.refresh_secs = 30;
            d.watchlist.push("sh600519".to_string());
            d.cfg.taskbar_quote_enabled = false;
        }
        assert!(discard_draft(&mut slot));
        assert!(slot.is_none());
        assert!(!discard_draft(&mut slot));

        assert_eq!(active_cfg.font_size, 13);
        assert_eq!(active_cfg.transparency, 86);
        assert_eq!(active_cfg.refresh_secs, 5);
        assert!(active_cfg.taskbar_quote_enabled);
        assert_eq!(active_wl, sample_watchlist());
    }

    #[test]
    fn t05_add_watchlist_normalizes_and_dedups() {
        let mut wl = sample_watchlist();
        assert_eq!(add_watchlist_code(&mut wl, "600519").unwrap(), "sh600519");
        assert_eq!(add_watchlist_code(&mut wl, "hk700").unwrap(), "hk00700");
        assert_eq!(add_watchlist_code(&mut wl, "SZ000001").unwrap(), "sz000001");
        assert_eq!(
            add_watchlist_code(&mut wl, "600519"),
            Err("已在列表中".to_string())
        );
        assert_eq!(wl.len(), 5);
    }

    #[test]
    fn t06_add_watchlist_rejects_invalid_code() {
        let mut wl = sample_watchlist();
        for bad in ["", "123", "abcdef", "sh12", "   "] {
            assert!(
                add_watchlist_code(&mut wl, bad).is_err(),
                "{bad:?} 应被拒绝"
            );
        }
        assert_eq!(wl, sample_watchlist());
    }

    #[test]
    fn t07_remove_watchlist_and_cancel_keeps_active_watchlist() {
        let mut draft_wl = sample_watchlist();
        assert!(remove_watchlist_code(&mut draft_wl, 0));
        assert!(!remove_watchlist_code(&mut draft_wl, 99));
        assert_eq!(draft_wl, vec!["sh600879".to_string()]);
        // 取消后生效列表仍是打开窗口前的快照
        assert_eq!(sample_watchlist(), vec!["sz000559", "sh600879"]);
    }

    #[test]
    fn t08_parse_report_times_keeps_valid_and_drops_invalid() {
        let p = parse_report_times("11:35,9:05,25:00,abc, 15:05 ,,");
        assert_eq!(p.times, vec!["11:35", "9:05", "15:05"]);
        assert_eq!(p.rejected, vec!["25:00", "abc"]);
        assert!(!p.used_fallback);
    }

    #[test]
    fn t09_parse_report_times_all_invalid_falls_back_to_defaults() {
        for text in ["bad,24:00,11:60", "not-a-time", "", "  ,  ,"] {
            let p = parse_report_times(text);
            assert_eq!(p.times, vec!["11:35", "15:05"], "{text:?} 应回落默认两项");
            assert!(p.used_fallback);
        }
        assert!(parse_report_times("").rejected.is_empty());
        assert_eq!(
            parse_report_times("bad,24:00").rejected,
            vec!["bad", "24:00"]
        );
    }

    #[test]
    fn t10_validate_rejects_bad_refresh_range() {
        let mut d = new_draft(&AppConfig::default(), &sample_watchlist());
        for bad in ["0", "61", "abc", "", "-1", "3.5"] {
            d.refresh_text = bad.to_string();
            let err = validate_draft(&d).unwrap_err();
            assert!(err.contains("1-60"), "{bad:?} 应触发区间校验");
        }
        d.refresh_text = "1".to_string();
        assert_eq!(validate_draft(&d).unwrap().refresh_secs, 1);
        d.refresh_text = "60".to_string();
        assert_eq!(validate_draft(&d).unwrap().refresh_secs, 60);
    }

    #[test]
    fn t11_validate_rejects_bad_hhmm_and_keeps_window_open() {
        let mut d = new_draft(&AppConfig::default(), &sample_watchlist());
        d.report_times_text = "11:35,25:00,abc".to_string();
        let err = validate_draft(&d).unwrap_err();
        assert!(err.contains("HH:MM"));
        assert!(err.contains("25:00"));
        // 校验失败返回 Err，UI 据此显示红字并保持窗口打开、不落盘
        d.report_times_text = "11:35,15:05".to_string();
        assert!(validate_draft(&d).is_ok());
    }

    #[test]
    fn t12_tab_default_and_switch() {
        assert_eq!(SettingsTab::default(), SettingsTab::Watchlist);
        assert_eq!(SettingsTab::ALL.len(), 3);
        assert_eq!(SettingsTab::ALL[0].label(), "自选股管理");
        assert_eq!(SettingsTab::ALL[1].label(), "显示设置");
        assert_eq!(SettingsTab::ALL[2].label(), "量化预警");
        let mut tab = SettingsTab::default();
        select_tab(&mut tab, SettingsTab::Quant);
        assert_eq!(tab, SettingsTab::Quant);
        select_tab(&mut tab, SettingsTab::Display);
        assert_eq!(tab, SettingsTab::Display);
        select_tab(&mut tab, SettingsTab::Watchlist);
        assert_eq!(tab, SettingsTab::Watchlist);
    }

    #[test]
    fn t13_credentials_stay_none_after_apply() {
        // H4：即使有人手改 config.json 注入非空凭据，apply → sanitize 后仍全为 None。
        let cfg = AppConfig {
            wecom_webhook: Some("fake-hook-placeholder".to_string()),
            wecom_corpid: Some("corp-id".to_string()),
            wecom_corpsecret: Some("secret".to_string()),
            wecom_agentid: Some("1000002".to_string()),
            ..AppConfig::default()
        };
        let d = SettingsDraft {
            cfg,
            refresh_text: "5".to_string(),
            report_times_text: "11:35,15:05".to_string(),
            ..new_draft(&AppConfig::default(), &sample_watchlist())
        };
        let (out, _) = apply_draft(&d, validate_draft(&d).unwrap());
        assert_eq!(out.wecom_webhook, None);
        assert_eq!(out.wecom_corpid, None);
        assert_eq!(out.wecom_corpsecret, None);
        assert_eq!(out.wecom_agentid, None);
        assert!(!serde_json::to_string(&out)
            .unwrap()
            .contains("fake-hook-placeholder"));
    }

    #[test]
    fn t14_font_family_is_config_only_and_row_font_only_uses_size() {
        // C-06：字体族仅配置位，row_font() 恒用 cjk_bold，只按字号变化。
        let base = row_font(&AppConfig::default());
        assert_eq!(base.size, FONT_SIZE);
        assert_eq!(base.family, FontFamily::Name("cjk_bold".into()));

        let cfg = AppConfig {
            font_family: "黑体".to_string(),
            font_size: 20,
            ..AppConfig::default()
        };
        let f = row_font(&cfg);
        assert_eq!(f.size, 20.0);
        assert_eq!(f.family, FontFamily::Name("cjk_bold".into()));

        assert_eq!(DEFAULT_FONT_SIZE, AppConfig::default().font_size);
        assert_eq!(DEFAULT_FONT_SIZE as f32, FONT_SIZE);
        // 默认字号下零布局回退；大字号才抬高行高。
        assert_eq!(effective_row_height(13), ROW_HEIGHT);
        assert_eq!(effective_row_height(8), ROW_HEIGHT);
        assert_eq!(effective_row_height(32), 40.0);
    }

    #[test]
    fn t15_bar_config_env_priority_over_config_fallback() {
        // env 显式合法值 → env 优先
        assert_eq!(resolve_env_usize(Some("7"), 3, 3), 7);
        assert_eq!(resolve_env_u64(Some("12"), 5, 5), 12);
        assert!(resolve_env_bool(Some("1"), false, false));
        assert!(!resolve_env_bool(Some("0"), true, false));
        // env 未设置 → 读 configure() 下发的 config 值
        assert_eq!(resolve_env_usize(None, 9, 3), 9);
        assert_eq!(resolve_env_u64(None, 30, 5), 30);
        assert!(resolve_env_bool(None, true, false));
        assert!(!resolve_env_bool(None, false, false));
        // env 非法 → 回落旧默认（既有 CLI 行为零回退）
        assert_eq!(resolve_env_usize(Some("0"), 9, 3), 3);
        assert_eq!(resolve_env_usize(Some("abc"), 9, 3), 3);
        assert_eq!(resolve_env_u64(Some("0"), 30, 5), 5);
        assert!(!resolve_env_bool(Some("x"), true, false));
    }

    #[test]
    fn t16_apply_preserves_quant_toggles_and_report_times_roundtrip() {
        let cfg = AppConfig {
            quant_enabled: true,
            quant_alert_merge_enabled: false,
            taskbar_show_dark_flow: true,
            ..AppConfig::default()
        };
        let d = SettingsDraft {
            cfg,
            refresh_text: "7".to_string(),
            report_times_text: "9:05,14:30".to_string(),
            ..new_draft(&AppConfig::default(), &sample_watchlist())
        };
        let (out, wl) = apply_draft(&d, validate_draft(&d).unwrap());
        assert!(out.quant_enabled);
        assert!(!out.quant_alert_merge_enabled);
        assert!(out.taskbar_show_dark_flow);
        assert_eq!(out.refresh_secs, 7);
        assert_eq!(out.daily_report_times, vec!["9:05", "14:30"]);
        assert_eq!(wl, d.watchlist);
        // 空复盘时刻 → 回落默认两项，且不阻止保存
        let mut d2 = new_draft(&AppConfig::default(), &sample_watchlist());
        d2.report_times_text = String::new();
        let out2 = apply_draft(&d2, validate_draft(&d2).unwrap()).0;
        assert_eq!(out2.daily_report_times, vec!["11:35", "15:05"]);
    }

    #[test]
    fn t17_invalid_refresh_is_rejected_before_any_write() {
        // C-03：非法刷新频率在 UI 校验层被拒绝，try_apply_draft 返回 Err，
        // 不产生任何新 cfg → 不写 config.json、不更新 self.cfg.interval。
        let active_cfg = AppConfig::default();
        let active_wl = sample_watchlist();
        let mut d = new_draft(&active_cfg, &active_wl);
        d.cfg.font_size = 24; // 同时改了别的字段，验证「整体不落盘」
        for bad in ["0", "61", "-1", "abc", "3.5", ""] {
            d.refresh_text = bad.to_string();
            let err = try_apply_draft(&d).unwrap_err();
            assert!(err.contains("1-60"), "{bad:?} 应触发区间校验");
        }
        // 校验失败后生效状态零改动（纯函数从不写 active_cfg / watchlist）
        assert_eq!(active_cfg.font_size, 13);
        assert_eq!(active_cfg.refresh_secs, 5);
        assert_eq!(active_wl, sample_watchlist());
        // 合法值才产生新 cfg，且 sanitize 生效
        d.refresh_text = "12".to_string();
        let (cfg, wl) = try_apply_draft(&d).unwrap();
        assert_eq!(cfg.refresh_secs, 12);
        assert_eq!(cfg.font_size, 24);
        assert_eq!(wl, active_wl);
    }

    /// 主理人独立复核关切：`STOCK_APP_FONT` 指定字体文件必须零回退。
    /// 【§6 S2】(b) 方案下该回归自动消解；这里把候选链优先级固化成可断言事实。
    #[test]
    fn t18_stock_app_font_takes_priority_in_font_candidates() {
        let custom = r"D:\my_fonts\custom_cjk.ttf";
        let c = font_candidates(Some(custom));
        assert_eq!(c.len(), 4);
        assert_eq!(c[0], custom, "STOCK_APP_FONT 必须排候选链首位");
        assert_eq!(c[1], r"C:\Windows\Fonts\msyhbd.ttc");
        assert_eq!(c[2], r"C:\Windows\Fonts\simhei.ttf");
        assert_eq!(c[3], r"C:\Windows\Fonts\Deng.ttf");
        // 自定义路径存在与否由 install_fonts() 读取时决定，读取失败继续回落下一项；
        // 纯函数只保证「优先级顺序」，零 IO、零环境变量污染。
        let with_spaces = font_candidates(Some("  "));
        assert_eq!(with_spaces.len(), 3);
        assert_eq!(with_spaces[0], r"C:\Windows\Fonts\msyhbd.ttc");
    }

    #[test]
    fn t19_blank_or_missing_stock_app_font_falls_back_to_system_fonts() {
        let expected = vec![
            r"C:\Windows\Fonts\msyhbd.ttc".to_string(),
            r"C:\Windows\Fonts\simhei.ttf".to_string(),
            r"C:\Windows\Fonts\Deng.ttf".to_string(),
        ];
        assert_eq!(font_candidates(None), expected);
        assert_eq!(font_candidates(Some("")), expected);
        assert_eq!(font_candidates(Some("   ")), expected);
        // 纯函数不读真实环境变量，因此单测之间零污染、可并行。
        assert_eq!(font_candidates(None), font_candidates(Some("")));
    }

    #[test]
    fn t20_row_font_stays_cjk_bold_for_any_font_family() {
        // 主窗口行文本恒用 cjk_bold：无论页面里 font_family 填什么、字号多少，
        // 都不会改走别的族，因此 STOCK_APP_FONT 决定的 cjk_bold 字体文件始终生效。
        for name in ["微软雅黑", "黑体", "等线", "Consolas", "任意未知族", ""] {
            let cfg = AppConfig {
                font_family: name.to_string(),
                ..AppConfig::default()
            };
            assert_eq!(
                row_font(&cfg).family,
                FontFamily::Name("cjk_bold".into()),
                "{name:?} 不应改变行文本字体族"
            );
        }
        let big = AppConfig {
            font_family: "黑体".to_string(),
            font_size: 32,
            ..AppConfig::default()
        };
        assert_eq!(row_font(&big).size, 32.0);
        assert_eq!(row_font(&big).family, FontFamily::Name("cjk_bold".into()));

        // 字号为 0 时回落默认值，字体族依旧不受 font_family 影响。
        let zero = AppConfig {
            font_size: 0,
            ..AppConfig::default()
        };
        assert_eq!(row_font(&zero).size, DEFAULT_FONT_SIZE as f32);
        assert_eq!(row_font(&zero).family, FontFamily::Name("cjk_bold".into()));
    }

    // ── 第九轮实机修复的离线锁 ──

    #[test]
    fn t21_settings_is_independent_os_viewport_not_embedded_window() {
        // 设置窗口不能画在 ROOT 视口内：ROOT 被 sync_window_size() 压到
        // 309×218，任何 egui::Window 都会被裁剪挤压（用户反馈「完全堆积」）。
        let b = settings_viewport_builder();
        assert_eq!(b.title.as_deref(), Some("A 股行情监控设置"));
        assert_eq!(b.decorations, Some(true));
        // eframe 子视口会继承 ROOT 的 transparent=true，必须显式关掉
        assert_eq!(b.transparent, Some(false));
        assert_eq!(b.active, Some(true));
        assert_eq!(b.window_level, Some(egui::WindowLevel::AlwaysOnTop));
        let size = b
            .inner_size
            .expect("必须显式给出初始尺寸，否则 eframe 用 800×600 缺省");
        assert!(size.x >= 700.0 && size.y >= 560.0);
        let min = b.min_inner_size.expect("必须给出最小可用尺寸");
        assert!(min.x >= 560.0 && min.y >= 420.0);
        assert_ne!(settings_viewport_id(), egui::ViewportId::ROOT);
    }

    #[test]
    fn t22_default_taskbar_quote_shows_price_and_change() {
        // 第九轮实机修订：默认开启行情数字，开箱即显示价格 / 涨跌幅，
        // 避免「任务栏只显示名称、像坏了」的观感回归。
        let cfg = AppConfig::default();
        assert!(cfg.taskbar_quote_enabled);
        assert!(cfg.taskbar_show_price);
        assert!(cfg.taskbar_show_change);
    }

    #[test]
    fn t23_open_settings_on_start_switch() {
        // 纯函数：只有显式真值开关才启动进设置页，默认关闭。
        for v in [
            Some("1"),
            Some("true"),
            Some("TRUE"),
            Some("yes"),
            Some("YES"),
        ] {
            assert!(open_settings_on_start(v), "{v:?} 应打开设置窗口");
        }
        for v in [None, Some("0"), Some(""), Some("false"), Some("random")] {
            assert!(!open_settings_on_start(v), "{v:?} 不应打开设置窗口");
        }
    }
}
