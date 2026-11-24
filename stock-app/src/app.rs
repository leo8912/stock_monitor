//! 主窗口复刻（egui 自绘），布局/配色/字号逐项对齐 stock_monitor 的 PyQt 主界面。
//!
//! # 对齐依据
//!
//! `scripts/dev/measure_main_window.py` 实测（DPR=1.5）：
//!
//! - 窗口 309×218（7 行），无边框 + 置顶 + 半透明
//! - 顶部 3px 涨跌家数条：红(上涨) - 灰(平盘) - 绿(下跌) 按家数比例分段
//! - 行高 30px，无表头/网格/滚动条
//! - 列宽：名称 90 / 价格 66 / 涨跌幅 70 / (封单 70) / 暗盘 78，另留 5px
//! - 字体 13px 粗体，名称左对齐，其余右对齐
//!
//! # 设置界面
//!
//! 独立 OS 视口 860×620，schema 3 的 3 个页签（行情条 / 自选股 / 外观），
//! 苹果玻璃拟态深蓝灰三层 + 系统蓝强调色，红绿只给行情数值。
//! 第十九轮起设置窗为**普通层级**：不再置顶，打开期间把主行情窗从
//! `AlwaysOnTop` 临时降为 `Normal`（否则置顶浮窗会盖住设置窗），关闭后恢复。
//!
//! draft（草稿）语义：取消 / ✕ 一律回滚，保存才校验 → 落盘 → 下发。
//! 字段真源见 `ui/settings.spec.js`，令牌见 `ui/tokens.css`，
//! 架构与迁移步骤见 `docs/UI_ARCHITECTURE.md`。
//!
//! # 主界面收起
//!
//! 双击主行情窗（或右键「收起主界面」）→ `ViewportCommand::Minimized(true)`：
//! 窗口从屏幕消失、数据照常在后台刷新，系统任务栏按钮是 100% 可靠的恢复
//! 入口；任务栏行情条右键「显示主界面」是辅助入口，恢复动作顺序见
//! [`restore_steps`]。**不用 `Visible(false)` 真隐藏**：实机验证发现 ROOT
//! 隐藏后 egui 子视口的右键菜单不再可靠弹出，把唯一恢复入口挂在一个
//! 会消失的菜单上，等于把界面藏死。
//!
//! 第十七轮：自选股页合并为「一个查询入口 + 一个有名称的列表」，见
//! [`WatchlistView`] 与 `settings_watchlist_page`；候选名称由只读 `StockStore`
//! 解析，目录未就绪时仍允许按代码直接添加。
//!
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
use crate::export_jobs;
use crate::model::{
    columns, fetch, fetch_breadth, fetch_dark_index_for_display, normalize_code, window_size,
    Breadth, DarkIndex, Row, Snapshot, FONT_SIZE, ROW_HEIGHT, STATUS_BAR_HEIGHT,
};
use crate::quant_jobs;
#[cfg(windows)]
use crate::taskbar;

/// 背景色（对应 #1e1e1e + transparency）
const BG_RGB: (u8, u8, u8) = (30, 30, 30);

// ── 设置界面视觉令牌（第十四轮：交易终端 · 单色仪表）────────────────────
// 设计审核结论：旧版 17 个令牌里蓝 / 绿 / 黄 / 红四种彩色徽章同时出现，
// 且每张卡片都带描边，实机糊成一团。现收敛为「中性灰阶 + 唯一琥珀强调色」：
// 琥珀只用于选中态、开关、滑块与主按钮；红 / 绿只用于行情数值（A 股涨红跌绿）。
// 只在设置视口的 Ui 上生效（style_mut 是 Ui 本地副本），主行情窗 / 行情条零改动。
// 玻璃拟态（第十八轮）：冷蓝灰三层递进 —— 底 / 面板 / 半透明卡片，
// 1px 冷光描边模拟玻璃边缘高光，唯一强调色为系统蓝 #0A84FF。
// 这组常量只在设置窗口的绘制函数里引用（主行情窗 / 行情条有自己的色板），
// 因此可以安全地整体换肤而不影响红涨绿跌的数值语义。
const UI_BG: Color32 = Color32::from_rgb(16, 20, 28);
const UI_PANEL: Color32 = Color32::from_rgb(22, 27, 38);
const UI_SURFACE: Color32 = Color32::from_rgb(28, 34, 47);
const UI_LINE: Color32 = Color32::from_rgb(58, 70, 92);
const UI_INPUT: Color32 = Color32::from_rgb(33, 40, 55);
const UI_TEXT: Color32 = Color32::from_rgb(242, 246, 252);
const UI_SUB: Color32 = Color32::from_rgb(198, 208, 224);
const UI_MUTED: Color32 = Color32::from_rgb(142, 155, 176);
const UI_FAINT: Color32 = Color32::from_rgb(100, 112, 132);
const UI_ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
const UI_ACCENT_DIM: Color32 = Color32::from_rgb(18, 42, 72);
const UI_ERR: Color32 = Color32::from_rgb(255, 105, 97);
const UI_ERR_DIM: Color32 = Color32::from_rgb(58, 30, 34);
// 行情数值仍按 A 股习惯：涨红跌绿，不跟随主题强调色。
const UI_UP: Color32 = Color32::from_rgb(240, 84, 76);
const UI_DOWN: Color32 = Color32::from_rgb(53, 178, 122);

// ── 主界面收起 / 恢复（第十九轮）──────────────────────────────────────

/// 恢复主界面的动作顺序。egui 文档明确 `Focus` 对最小化窗口无效，
/// 必须先 `Minimized(false)` 再 `Focus`，反过来会静默失效。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestoreStep {
    Unminimize,
    Focus,
}

const RESTORE_STEPS: [RestoreStep; 2] = [RestoreStep::Unminimize, RestoreStep::Focus];

fn restore_steps() -> &'static [RestoreStep] {
    &RESTORE_STEPS
}

/// 双击间隔上限（秒）。自己按时间戳判定，不用 `Response::double_clicked()`：
/// 后者依赖 egui `InputState` 里的 `last_click_time`，而窗口最小化 / 恢复时
/// winit 的 Focused 事件会清空 InputState，导致恢复后第一次双击被吞掉。
const DOUBLE_CLICK_SECS: f64 = 0.35;

fn is_double_click(now: f64, last: Option<f64>, window_secs: f64) -> bool {
    last.is_some_and(|t| now >= t && now - t <= window_secs)
}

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
    /// P0-2 第二步：一次量化扫描的汇总（只含统计与信号名，不含推送动作）。
    Quant(quant_jobs::ScanSummary),
    Fatal(String),
}

/// P0-1：收盘导出后台状态机封装（对齐 `main.rs::run_trigger_export` 的判定/防重语义）。
///
/// 只包装 `stock_core::CloseExportState` 的纯状态机，加上一层 60s 轮询节流；
/// 具体作业链在 `export_jobs::run_close_export_job`，本结构不命名 chrono 类型。
struct CloseExportDriver {
    state: stock_core::CloseExportState,
}

impl CloseExportDriver {
    fn new() -> Self {
        Self {
            state: stock_core::CloseExportState::new(),
        }
    }

    /// 每个轮询刻度调用一次；`holidays` 用进程级日历（未注入则空表，只跳周末）。
    /// 返回是否真正执行了一次作业链（供调用方决定节流计时）。
    fn tick(&mut self, cfg: &AppConfig, codes: &[String]) -> bool {
        use stock_core::ExportDecision;

        let holidays = stock_core::default_holiday_calendar();
        let decision = stock_core::should_export_now(
            &self.state,
            holidays.as_set(),
            cfg.close_export_enabled,
            false,
        );
        let mark_exported = match decision {
            ExportDecision::Run { mark_exported } => mark_exported,
            ExportDecision::Skip(_) => return false,
        };
        if !self.state.try_begin() {
            return false;
        }
        let produced = export_jobs::run_close_export_job(cfg, codes);
        self.state
            .mark_exported(stock_core::today_cn(), produced, mark_exported);
        self.state.end();
        true
    }
}

/// P0 第二项第一步：量化扫描调度骨架（只做调度判定，不产生任何副作用）。
///
/// `quant_enabled` 默认 false → [`QuantScanDriver::is_due`] 恒 false，不取数、不算、
/// 不写库、不推送。真正作业链（真实自选股 K 线 → MACD 柱 → `run_quant_pipeline`）
/// 待第二步解决 MACD 柱对拍后接入；届时在 `is_due` 为真处调用并 `mark_scanned`。
/// 本结构刻意不命名 chrono / tokio 类型，保持纯调度、可离线单测。
struct QuantScanDriver {
    last_scan_at: Option<Instant>,
}

impl QuantScanDriver {
    fn new() -> Self {
        Self { last_scan_at: None }
    }

    /// 纯调度判定：关闭时恒 false；开启时按 `quant_scan_interval` 节流。
    /// 不触碰 IO / 网络 / 数据，`now` 注入便于离线单测（含时区无关的确定性）。
    fn is_due(&self, cfg: &AppConfig, now: Instant) -> bool {
        if !cfg.quant_enabled {
            return false;
        }
        let interval = Duration::from_secs(cfg.quant_scan_interval.max(1));
        match self.last_scan_at {
            None => true,
            Some(t) => now.checked_duration_since(t).is_some_and(|e| e >= interval),
        }
    }

    /// 记录一次扫描调度刻度（第二步接入真实作业链后由调用方触发）。
    /// `now` 注入保持与 [`Self::is_due`] 同一时基，离线可测。
    fn mark_scanned(&mut self, now: Instant) {
        self.last_scan_at = Some(now);
    }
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
        // P0-1：收盘导出状态机（进程内单例，随 worker 生命周期存活）。
        // 默认 close_export_enabled=false → 每轮判定恒 Skip(Disabled)，零副作用。
        let mut close_export = CloseExportDriver::new();
        let mut close_export_at: Option<Instant> = None;
        // P0 第二项第一步：量化扫描调度骨架。默认 quant_enabled=false → is_due 恒 false，
        // 不取数/不算/不写库/不推送。第二步接入真实作业链（K 线→MACD→pipeline）后
        // 在 is_due 分支内执行；此处仅记录调度刻度，零副作用。
        let mut quant_scan = QuantScanDriver::new();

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

            // 收盘窗口自动导出（P0-1）：60s 轮询，默认关闭时零开销/零副作用。
            let close_due = close_export_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(60));
            if close_due {
                let codes = cfg.codes.lock().map(|c| c.clone()).unwrap_or_default();
                close_export.tick(&app_cfg, &codes);
                close_export_at = Some(Instant::now());
            }

            // 量化扫描（P0 第二项第二步）：默认 quant_enabled=false → is_due 恒 false，
            // 不取数/不算/不写库/不推送。开启后按 quant_scan_interval 节流跑完整作业链：
            // 自选股 → 腾讯日线（qfq, 350 根）→ MACD 柱 → BOLL 位置 → run_quant_pipeline。
            // 全程零外发：推送只构造不发送，凭据位恒 false。
            let now = Instant::now();
            if quant_scan.is_due(&app_cfg, now) {
                let codes = cfg.codes.lock().map(|c| c.clone()).unwrap_or_default();
                let summary = run_quant_tick(&rt, &codes);
                quant_scan.mark_scanned(now);
                let _ = tx.send(WorkerMsg::Quant(summary));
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

/// P0-2 第二步：跑一个量化扫描刻度（取数 → 计算 → 编排）。
///
/// 取数走与产物 A 相同的 `model::fetch_daily_bars`（腾讯日线 qfq，350 根，
/// 对齐真源 `category=9 / offset=350`）；名称走本地 `stocks.db` 只读映射。
/// 取数失败时返回空汇总（不 panic、不阻塞后续刷新）。
///
/// 本函数只在 `quant_enabled=true` 时被调用；默认关闭态零开销。
fn run_quant_tick(rt: &tokio::runtime::Runtime, codes: &[String]) -> quant_jobs::ScanSummary {
    if codes.is_empty() {
        return quant_jobs::ScanSummary::default();
    }
    let bars = rt.block_on(crate::model::fetch_daily_bars(codes, 350));
    if bars.is_empty() {
        return quant_jobs::ScanSummary {
            failed: codes.len(),
            ..Default::default()
        };
    }
    let names = crate::model::load_name_map(&crate::config::data_dir().join("stocks.db"));
    let now_epoch = stock_core::now_epoch_seconds();
    let now_cn = stock_core::now_cn_datetime_string();
    let mut summary = quant_jobs::scan_all(&bars, &names, now_epoch, &now_cn);
    // 取数整体成功的代码数少于请求数时，把差额计入 failed（便于 UI 如实显示）。
    summary.failed += codes.len().saturating_sub(bars.len());
    summary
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
}

use self::settings_logic::{SettingsDraft, SettingsTab};

/// 一次可撤销的移除记录（保留原索引，撤销时插回原位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UndoRemove {
    pub index: usize,
    pub code: String,
    pub display: String,
}

/// 自选股页每帧的只读视图。在 `update()` 的 UI 闭包外算好，避免同时
/// 借用只读 `StockStore` 与 `&mut self`；页面函数只消费它，不做 IO。
#[derive(Debug, Default)]
pub(crate) struct WatchlistView {
    /// 草稿列表 `code → 名称`；目录里没有记录时不入表，UI 回落显示代码。
    pub names: HashMap<String, String>,
    /// 输入可被规范化成代码时的「直接添加」候选。
    pub direct: Option<WatchlistDirect>,
    /// 目录搜索命中（已过滤已在列表 / 与 direct 重复的代码）。
    pub results: Vec<WatchlistHit>,
    /// 目录是否已有数据：区分「没匹配」与「目录还没准备好」。
    /// 取自启动期缓存而非每帧查库。
    pub catalog_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchlistDirect {
    pub code: String,
    pub name: Option<String>,
    pub added: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchlistHit {
    pub code: String,
    pub name: String,
    pub market: &'static str,
}

/// 市场徽标：纯前缀判断，目录缺失时也能显示，零依赖且可离线断言。
fn market_badge(code: &str) -> &'static str {
    if code.starts_with("hk") {
        "港"
    } else if code.starts_with("sh000") || code.starts_with("sz399") {
        "指数"
    } else if code.starts_with("sh") {
        "沪"
    } else if code.starts_with("sz") {
        "深"
    } else if code.starts_with("bj") {
        "京"
    } else {
        "A"
    }
}

/// 构造自选股页的只读视图。`store` 为 None 或目录为空时仍支持按代码直接添加。
fn build_watchlist_view(
    store: Option<&StockStore>,
    draft: Option<&SettingsDraft>,
    catalog_names: &HashMap<String, String>,
) -> WatchlistView {
    let Some(d) = draft else {
        return WatchlistView::default();
    };
    let mut view = WatchlistView {
        catalog_ready: !catalog_names.is_empty(),
        ..Default::default()
    };

    // 名称一律取自启动期缓存，零逐帧 SQLite 查询；缓存没有就回落显示代码。
    for code in &d.watchlist {
        if let Some(name) = catalog_names.get(code) {
            view.names.insert(code.clone(), name.clone());
        }
    }

    let query = d.query.trim();
    if query.is_empty() {
        return view;
    }

    if let Some((code, added)) = settings_logic::direct_add_candidate(query, &d.watchlist) {
        let name = catalog_names.get(&code).cloned();
        view.direct = Some(WatchlistDirect { code, name, added });
    }

    if let Some(rows) = store.and_then(|s| s.search(query, 5).ok()) {
        for r in rows {
            if d.watchlist.contains(&r.code) {
                continue;
            }
            if view.direct.as_ref().map(|x| x.code.as_str()) == Some(r.code.as_str()) {
                continue;
            }
            if view.results.iter().any(|h| h.code == r.code) {
                continue;
            }
            view.results.push(WatchlistHit {
                market: market_badge(&r.code),
                code: r.code,
                name: r.name,
            });
        }
    }
    view
}

/// 添加动作的唯一收口：成功给轻提示并清空输入，失败只写行内错误。
/// 三个入口（按钮 / 回车 / 候选行）都走这里，行为不会分叉。
fn watchlist_try_add(d: &mut SettingsDraft, code: &str, display: &str) {
    match settings_logic::add_watchlist_code(&mut d.watchlist, code) {
        Ok(_) => {
            d.notice = Some(format!("已添加 {display}"));
            d.inline_error = None;
            d.query.clear();
            d.undo_remove = None;
        }
        Err(e) => {
            d.notice = None;
            d.inline_error = Some(e);
        }
    }
}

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
    /// 股票目录 `code → 名称` 缓存：启动时从库里一次性装入，Catalog 消息
    /// 增量更新。设置页每帧要显示自选股名称，避免逐只做 SQLite 查询。
    catalog_names: HashMap<String, String>,

    rows: Vec<Row>,
    has_seal: bool,
    breadth: Breadth,
    dark_date: Option<String>,
    dark_count: usize,
    dark_note: Option<String>,
    errors: Vec<String>,
    last_update: Option<String>,
    /// P0-2 第二步：最近一次量化扫描的汇总（仅统计，供设置页如实展示）。
    quant_summary: Option<quant_jobs::ScanSummary>,

    watchlist: Vec<String>,
    show_settings: bool,
    /// 当前选中的设置页签（UI 状态，不属于草稿）
    settings_tab: SettingsTab,
    /// 设置草稿：`Some` 仅当设置窗口打开；取消 / ✕ / 确定成功后一律丢弃
    settings_draft: Option<SettingsDraft>,
    /// 上一次在主行情窗上的左键点击时间（秒，取 egui `input.time`）。
    /// 只用于自己判定双击，见 [`is_double_click`]。
    last_main_click: Option<f64>,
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

        // 启动期一次性装入 code → 名称；Catalog 到达时再增量更新。
        // 设置页每帧都要给自选股标名字，不能逐只查库。
        let catalog_names: HashMap<String, String> = store
            .as_ref()
            .and_then(|s| s.all().ok())
            .map(|rows| rows.into_iter().map(|r| (r.code, r.name)).collect())
            .unwrap_or_default();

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
            catalog_names,
            rows: Vec::new(),
            has_seal: false,
            breadth: Breadth::default(),
            dark_date: None,
            dark_count: 0,
            dark_note: None,
            errors: Vec::new(),
            last_update: None,
            quant_summary: None,
            watchlist: codes,
            // STOCK_APP_OPEN_SETTINGS=1：启动直接进设置页（也用于自动化截图验收）。
            show_settings: settings_logic::open_settings_on_start(
                std::env::var("STOCK_APP_OPEN_SETTINGS").ok().as_deref(),
            ),
            settings_tab: SettingsTab::default(),
            settings_draft: None,
            last_main_click: None,
            settings_z_lowered: false,
            last_size: Vec2::ZERO,
            last_resize: None,
            #[cfg(windows)]
            bar: taskbar::BarState::new(),
        }
    }

    /// 双击主界面 / 右键「收起主界面」：最小化到任务栏。
    /// 幂等且无状态：用户从任务栏按钮恢复后再次双击照样生效。
    fn minimize_main(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }

    /// 行情条右键「显示主界面」→ 取消最小化并聚焦（顺序见 [`restore_steps`]）。
    fn restore_main(&self, ctx: &egui::Context) {
        for step in restore_steps() {
            let cmd = match step {
                RestoreStep::Unminimize => egui::ViewportCommand::Minimized(false),
                RestoreStep::Focus => egui::ViewportCommand::Focus,
            };
            ctx.send_viewport_cmd(cmd);
        }
        // 最小化期间 eframe 会把 ROOT 降到 100ms 节流循环；恢复时主动请求
        // 一次完整重绘，让输入事件与画面立刻回到正常节奏。
        ctx.request_repaint();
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
                    for r in &records {
                        self.catalog_names.insert(r.code.clone(), r.name.clone());
                    }
                    // SQLite 连接只在 UI 线程持有，避免跨线程同步开销
                    let result = self.store.as_ref().map(|s| s.upsert_stocks(&records));
                    if let Some(Err(e)) = result {
                        if self.errors.len() < 10 {
                            self.errors.push(format!("股票库写入失败: {e}"));
                        }
                    }
                }
                WorkerMsg::Quant(s) => {
                    self.quant_summary = Some(s);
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
        watchlist_view: &WatchlistView,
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
        let quant_summary = self.quant_summary.clone();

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
                        ui.label(RichText::new("未保存").size(11.0).color(UI_ACCENT));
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
                    ui.horizontal(|ui| {
                        // 与导航文字左边缘（rect.left()+18）对齐，别贴着窗口边。
                        ui.add_space(18.0);
                        ui.label(RichText::new("v0.1.0").size(11.0).color(UI_FAINT));
                    });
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
                            RichText::new("保存后生效，关闭窗口即放弃修改")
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
                                settings_watchlist_page(ui, &mut draft, watchlist_view)
                            }
                            SettingsTab::Display => settings_display_page(ui, &mut draft),
                            SettingsTab::Appearance => {
                                settings_appearance_page(ui, &mut draft, quant_summary.as_ref())
                            }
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
/// 可缩放、**普通层级**、激活。
/// **必须显式 `with_transparent(false)`**：eframe 会让子视口继承 ROOT 的
/// `transparent=true`（主行情窗是半透明浮窗），不覆盖的话设置窗口也会变成
/// 半透明，后面窗口内容直接透上来。`window_level` 则不会被继承，因此这里
/// 不给 `with_always_on_top()` 就是普通窗口；打开期间主行情窗会在 `ui()` 里
/// 临时降为 `Normal`，否则置顶浮窗会盖住设置窗。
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
        // 第十九轮：用户要求设置窗不再置顶。切到别的程序时它会被正常遮住，
        // 这是普通窗口该有的行为；不要再补任何 z 序抢救逻辑。
        .with_active(true)
}

// ── 设置界面视觉组件（纯 UI，零状态、零副作用）─────────────────────────

/// 只作用于设置视口的 Ui：间距、圆角、输入底色、选中色。
/// `style_mut()` 修改的是该 Ui 自己的 Style 副本，主窗口 / 行情条不受影响。
fn settings_apply_theme(ui: &mut egui::Ui) {
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    ui.style_mut().spacing.item_spacing = Vec2::new(10.0, 7.0);
    // 第十八轮：10px 的左/右 padding 会把 38px 的行内按钮挤到只剩 18px，
    // 两个中文字（上移 / 下移 / 移除）会折成竖排 —— 实机截图发现的真 bug。
    // 收紧到 7px，并给控件加 1px 冷光描边，兼作玻璃边缘高光。
    ui.style_mut().spacing.button_padding = Vec2::new(7.0, 4.0);
    // 默认 floating 滚动样式用 fg_stroke.color（近白）画 handle，在深色玻璃面上
    // 会变成一条刺眼的白色粗条。solid 样式改用 bg_fill，并独占宽度不浮在内容上。
    ui.style_mut().spacing.scroll = egui::style::ScrollStyle::solid();
    let v = &mut ui.style_mut().visuals;
    // TextEdit / 行内代码 / 滚动条轨道都取 extreme_bg_color；默认是近黑
    // from_gray(10)，会与蓝灰卡片割裂成一块纯黑。统一到窗口底色即"凹陷"感。
    v.extreme_bg_color = UI_BG;
    v.code_bg_color = UI_BG;
    v.widgets.inactive.weak_bg_fill = UI_INPUT;
    v.widgets.inactive.bg_fill = UI_INPUT;
    v.widgets.inactive.corner_radius = CornerRadius::same(7);
    v.widgets.hovered.corner_radius = CornerRadius::same(7);
    v.widgets.active.corner_radius = CornerRadius::same(7);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(7);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, UI_LINE);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, UI_ACCENT);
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

/// 可勾选的显示列：选中 = 实心蓝底白字，未选中 = 灰边灰字。
/// 第十八轮：旧版选中态只用描边，三个都开启时与未选态几乎看不出差别。
fn settings_chip(ui: &mut egui::Ui, label: &str, on: &mut bool) {
    let (fg, bg, stroke) = if *on {
        (Color32::WHITE, UI_ACCENT, Stroke::NONE)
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
                // 玻璃方案 B：Win11 系统亚克力（真模糊，STOCK_APP_GLASS=0 可关闭）。
                crate::taskbar::apply_settings_backdrop();
            }
        }
        self.drain();
        let ctx = ui.ctx().clone();
        // 行情条右键「显示主界面」：取消最小化并聚焦。
        #[cfg(windows)]
        if taskbar::enabled() && taskbar::take_show_main_request() {
            self.restore_main(&ctx);
        }
        self.sync_window_size(&ctx);

        // 设置窗口（第十九轮起为普通层级）打开期间，把 always_on_top 的主行情窗
        // 临时降为 Normal，否则 309×218 的置顶浮窗会盖在设置窗上；
        // 关闭设置后恢复置顶。只在状态变化时下发命令，避免每帧刷 z 序。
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

        // 交互：拖拽移动窗口 + 双击收起 + 右键菜单
        let resp = ui.interact(
            rect,
            ui.scope_id().with("main_root"),
            Sense::click_and_drag(),
        );
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let mut hide_requested = false;
        if resp.clicked() {
            let now = ctx.input(|i| i.time);
            if is_double_click(now, self.last_main_click, DOUBLE_CLICK_SECS) {
                hide_requested = true;
                self.last_main_click = None; // 三击不重复收起
            } else {
                self.last_main_click = Some(now);
            }
        }
        resp.context_menu(|ui| {
            if ui.button("设置…").clicked() {
                self.show_settings = true;
                ui.close();
            }
            if ui.button("收起主界面（双击同效）").clicked() {
                hide_requested = true;
                ui.close();
            }
            ui.separator();
            if ui.button("退出").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        if hide_requested {
            self.minimize_main(&ctx);
        }

        // 草稿生命周期：窗口关闭时清理残留；打开且无草稿时从生效状态初始化。
        if !self.show_settings && self.settings_draft.is_some() {
            settings_logic::discard_draft(&mut self.settings_draft);
        }
        if self.show_settings && self.settings_draft.is_none() {
            self.settings_draft = Some(settings_logic::new_draft(&self.app_cfg, &self.watchlist));
            self.settings_tab = SettingsTab::default();
        }

        // 自选股页的只读视图在 UI 闭包外算好：避免在闭包里同时借用只读
        // store 与 &mut self；代码 → 名称解析每帧只在这里做一轮。
        let watchlist_view = if self.show_settings {
            build_watchlist_view(
                self.store.as_ref(),
                self.settings_draft.as_ref(),
                &self.catalog_names,
            )
        } else {
            WatchlistView::default()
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
                            action = self.draw_settings(panel_ui, &watchlist_view);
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

/// 自选股页：一个查询入口 + 一个有名称的列表。
///
/// 第十七轮重做。旧版把「添加代码」「搜索并添加」拆成两个输入框、两条提交
/// 路径，列表只显示裸代码且不能滚动，点了已存在的候选还会在页面顶部飘一条
/// 离控件很远的红字。现在：
/// - 输入只绑 `d.query`，代码 / 名称 / 拼音走同一条路径；
/// - 候选来自只读 [`WatchlistView`]，已存在的代码不渲染成可点按钮；
/// - 行内错误 / 轻提示 / 撤销 / 上下移只作用于草稿，不串页、不写盘。
fn settings_watchlist_page(ui: &mut egui::Ui, d: &mut SettingsDraft, view: &WatchlistView) {
    settings_section(ui, "添加股票");
    wl_frame().show(ui, |ui| {
        let mut submit = false;
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut d.query)
                    .hint_text("代码 / 名称 / 拼音，如 600519 或 茅台")
                    .desired_width(300.0),
            );
            if resp.changed() {
                d.inline_error = None;
                d.notice = None;
            }
            // egui 单行输入框按 Enter 会释放焦点，与既有实现保持同一判定。
            submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let add = egui::Button::new(RichText::new("添加").size(12.0).strong().color(UI_BG))
                .fill(UI_ACCENT)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(6));
            if ui.add_sized(Vec2::new(72.0, 26.0), add).clicked() {
                submit = true;
            }
        });
        if submit {
            watchlist_submit(d, view);
        }
        settings_hint(ui, "回车添加精确代码，或点选下方结果");
        if let Some(msg) = d.inline_error.as_deref() {
            ui.label(RichText::new(msg).size(11.5).color(UI_ERR));
        } else if let Some(msg) = d.notice.as_deref() {
            ui.label(RichText::new(msg).size(11.5).color(UI_ACCENT));
        }
    });

    if !d.query.trim().is_empty() {
        ui.add_space(8.0);
        let mut picked: Option<(String, String)> = None;
        if let Some(x) = view.direct.as_ref() {
            let hit = wl_hit_row(
                ui,
                x.name.as_deref().unwrap_or(x.code.as_str()),
                &x.code,
                market_badge(&x.code),
                x.added,
            );
            if hit.is_some() {
                picked = hit;
            }
            ui.add_space(4.0);
        }
        for row in &view.results {
            let hit = wl_hit_row(ui, &row.name, &row.code, row.market, false);
            if hit.is_some() {
                picked = hit;
            }
            ui.add_space(4.0);
        }
        if let Some((code, name)) = picked {
            watchlist_try_add(d, &code, &name);
        }
        if view.direct.is_none() && view.results.is_empty() {
            let msg = if view.catalog_ready {
                "没找到，试试完整代码或名称"
            } else {
                "目录准备中，可输入 6 位代码直接添加"
            };
            settings_hint(ui, msg);
        }
    }

    settings_section(ui, &format!("我的自选 · {} 只", d.watchlist.len()));
    let mut remove: Option<usize> = None;
    let mut shift: Option<(usize, isize)> = None;
    egui::ScrollArea::vertical()
        // 第十八轮：176 只能容纳 2.7 行，第三行被容器边缘横切一半。
        // 行高收紧后 236 可完整显示 5 行，超出时滚动条才出现。
        .max_height(236.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if d.watchlist.is_empty() {
                settings_hint(ui, "还没有自选股，用上方搜索添加");
                return;
            }
            for (i, code) in d.watchlist.iter().enumerate() {
                let name = view
                    .names
                    .get(code)
                    .map(String::as_str)
                    .unwrap_or(code.as_str());
                let (removed, delta) = wl_list_row(ui, i, name, code, market_badge(code));
                if removed {
                    remove = Some(i);
                }
                if delta != 0 {
                    shift = Some((i, delta));
                }
                ui.add_space(4.0);
            }
        });

    let removed = remove.and_then(|i| d.watchlist.get(i).cloned().map(|code| (i, code)));
    if let Some((i, code)) = removed {
        let display = view
            .names
            .get(&code)
            .cloned()
            .unwrap_or_else(|| code.clone());
        if settings_logic::remove_watchlist_code(&mut d.watchlist, i) {
            d.undo_remove = Some(UndoRemove {
                index: i,
                code,
                display,
            });
            d.inline_error = None;
            d.notice = None;
        }
    }
    if let Some((i, delta)) = shift {
        let _ = settings_logic::move_watchlist_code(&mut d.watchlist, i, delta);
        d.undo_remove = None;
    }

    if let Some(undo) = d.undo_remove.clone() {
        ui.add_space(6.0);
        wl_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("已移除 {}", undo.display))
                        .size(11.0)
                        .color(UI_SUB),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new("撤销").size(11.0).color(UI_ACCENT))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, UI_ACCENT))
                        .corner_radius(CornerRadius::same(4));
                    if ui.add_sized(Vec2::new(52.0, 20.0), b).clicked() {
                        let _ = settings_logic::undo_watchlist_remove(&mut d.watchlist, &undo);
                        d.undo_remove = None;
                    }
                });
            });
        });
    }
}

/// 自选股页的半透明圆角面：玻璃拟态的最小落地，只在本页生效，
/// 主行情窗 / 行情条 / 其它两个页签零改动。
fn wl_frame() -> Frame {
    Frame::new()
        .fill(UI_SURFACE)
        .stroke(Stroke::new(1.0, UI_LINE))
        .corner_radius(CornerRadius::same(14))
        // 纵向 margin 从 10 收到 8：行高变紧凑后，滚动区能完整显示更多行，
        // 不再出现「第三行被容器边缘横切一半」的视觉断层。
        .inner_margin(Margin::symmetric(12, 8))
}

/// 市场徽标：自绘小圆角底 + 居中文字，不依赖 CJK 字体里的特殊符号。
fn wl_badge(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(30.0, 20.0), Sense::hover());
    ui.painter().add(egui::Shape::rect_filled(
        rect,
        CornerRadius::same(5),
        UI_INPUT,
    ));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(10.0, FontFamily::Proportional),
        UI_MUTED,
    );
}

fn wl_text_button(ui: &mut egui::Ui, label: &str, color: Color32, width: f32) -> bool {
    let b = egui::Button::new(RichText::new(label).size(11.0).color(color))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        // 宁可轻微溢出也绝不折行：中文双字按钮一旦竖排，整行立刻显得廉价。
        .wrap_mode(egui::TextWrapMode::Extend);
    ui.add_sized(Vec2::new(width, 22.0), b).clicked()
}

/// 候选行：名称 + 代码 + 市场 + 「添加」；已存在的只显示状态，不给可点按钮。
/// 返回被点选的 `(代码, 名称)`，由调用方统一收口到 `watchlist_try_add`。
fn wl_hit_row(
    ui: &mut egui::Ui,
    name: &str,
    code: &str,
    market: &str,
    added: bool,
) -> Option<(String, String)> {
    let mut picked = None;
    wl_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            wl_badge(ui, market);
            ui.add_space(4.0);
            ui.label(RichText::new(name).size(12.5).color(UI_TEXT));
            ui.label(RichText::new(code).size(10.5).color(UI_MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if added {
                    ui.label(RichText::new("已在自选").size(11.0).color(UI_FAINT));
                } else {
                    let b = egui::Button::new(RichText::new("添加").size(11.0).color(UI_ACCENT))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, UI_ACCENT_DIM))
                        .corner_radius(CornerRadius::same(5));
                    if ui.add_sized(Vec2::new(52.0, 22.0), b).clicked() {
                        picked = Some((code.to_string(), name.to_string()));
                    }
                }
            });
        });
    });
    picked
}

/// 列表行：序号 + 名称 + 代码 + 市场 + 上移 / 下移 / 移除。
/// 返回 `(是否移除, 位移)`，避免在 egui 闭包里同时借用草稿。
fn wl_list_row(
    ui: &mut egui::Ui,
    index: usize,
    name: &str,
    code: &str,
    market: &str,
) -> (bool, isize) {
    let mut removed = false;
    let mut delta = 0isize;
    wl_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new(22.0, 22.0),
                egui::Label::new(
                    RichText::new(format!("{:02}", index + 1))
                        .size(10.5)
                        .color(UI_FAINT),
                ),
            );
            wl_badge(ui, market);
            ui.add_space(4.0);
            // 名称 / 代码固定占位，避免 Label 在 horizontal 布局里争夺剩余宽度，
            // 把右侧三个操作按钮压到折行宽度。
            ui.add_sized(
                Vec2::new(96.0, 22.0),
                egui::Label::new(RichText::new(name).size(12.5).color(UI_TEXT)),
            );
            ui.add_sized(
                Vec2::new(86.0, 22.0),
                egui::Label::new(RichText::new(code).size(10.5).color(UI_MUTED)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // right_to_left：先放的靠右，视觉顺序为 上移 / 下移 / 移除。
                if wl_text_button(ui, "移除", UI_ERR, 46.0) {
                    removed = true;
                }
                if wl_text_button(ui, "下移", UI_MUTED, 46.0) {
                    delta = 1;
                }
                if wl_text_button(ui, "上移", UI_MUTED, 46.0) {
                    delta = -1;
                }
            });
        });
    });
    (removed, delta)
}

/// 提交当前输入：只有精确代码可直接添加；名称 / 拼音必须从候选中点选，
/// 避免「回车把匹配到的第一只加进去」这种意料外的结果。
fn watchlist_submit(d: &mut SettingsDraft, view: &WatchlistView) {
    let query = d.query.trim().to_string();
    if query.is_empty() {
        d.inline_error = Some("先输入代码或名称".to_string());
        d.notice = None;
        return;
    }
    if let Some((code, added)) = settings_logic::direct_add_candidate(&query, &d.watchlist) {
        if added {
            d.inline_error = Some("已在自选中".to_string());
            d.notice = None;
        } else {
            let display = view
                .names
                .get(&code)
                .cloned()
                .or_else(|| view.direct.as_ref().and_then(|x| x.name.clone()))
                .unwrap_or_else(|| code.clone());
            watchlist_try_add(d, &code, &display);
        }
        return;
    }
    d.inline_error = Some("从下方选一只，或输入完整代码".to_string());
    d.notice = None;
}

/// P2 显示设置：只把**真正生效**的控件放在主区，假控件收进默认折叠区。
fn settings_display_page(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    // 第十八轮：本页只回答「任务栏显示什么、多久换一页」。
    // 主窗口字号 / 不透明度 / 刷新间隔按 schema 3 移到「外观」页。
    settings_section(ui, "显示内容");
    ui.horizontal(|ui| {
        ui.label(RichText::new("显示行情").size(12.0).color(UI_SUB));
        settings_switch(ui, &mut d.cfg.taskbar_quote_enabled);
        settings_hint(ui, "关闭后只显示名称");
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        settings_chip(ui, "价格", &mut d.cfg.taskbar_show_price);
        settings_chip(ui, "涨跌幅", &mut d.cfg.taskbar_show_change);
        settings_chip(ui, "暗盘资金", &mut d.cfg.taskbar_show_dark_flow);
    });
    settings_section(ui, "排列与切换");
    settings_field(ui, "每页显示", |ui| {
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
    settings_field(ui, "切换间隔", |ui| {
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
    settings_hint(ui, "勾选上方开关，预览立即更新");
}

/// 外观页（第十八轮，对齐 `ui/settings.spec.js` schema 3 的 appearance）。
/// 旧版第三页是「量化预警」：8 个滑块 + 4 个无效按钮铺满整页，还写着
/// 「后台扫描 / 定时复盘尚未启用」这类开发黑话。现在：
/// - 主窗口三个即时生效项从原「显示设置」页搬来；
/// - 量化 / 导出 / 推送参数只保留在 config.json，本界面不提供开关；
/// - 主题与偏好默认折叠；版本与能力状态用一行短状态呈现，不写免责长句。
fn settings_appearance_page(
    ui: &mut egui::Ui,
    d: &mut SettingsDraft,
    quant_summary: Option<&quant_jobs::ScanSummary>,
) {
    settings_section(ui, "主窗口");
    settings_field(ui, "字号", |ui| {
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
    settings_field(ui, "不透明度", |ui| {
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
    settings_field(ui, "刷新间隔", |ui| {
        ui.add(egui::TextEdit::singleline(&mut d.refresh_text).desired_width(52.0));
        settings_hint(ui, "1-60 秒");
    });

    egui::CollapsingHeader::new(RichText::new("外观风格").size(11.5).color(UI_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            settings_field(ui, "当前主题", |ui| {
                ui.label(RichText::new("苹果玻璃").size(12.0).color(UI_ACCENT));
            });
        });

    egui::CollapsingHeader::new(RichText::new("高级").size(11.5).color(UI_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            settings_hint(ui, "字体族与开机启动偏好保存在配置文件中");
            settings_field(ui, "字体族", |ui| {
                ui.add(egui::TextEdit::singleline(&mut d.cfg.font_family).desired_width(180.0));
            });
            ui.checkbox(&mut d.cfg.auto_start, "开机启动");
        });

    settings_section(ui, "关于");
    wl_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("版本 0.1.0  ·  拼音库 可选资源")
                .size(11.5)
                .color(UI_SUB),
        );
        // 说明文字用 UI_MUTED 而非 UI_FAINT：卡片底色比页面亮，暗灰会读不清。
        ui.label(
            RichText::new("量化扫描、收盘导出与消息推送暂未开放")
                .size(11.0)
                .color(UI_MUTED),
        );
        // P0-2 第二步：量化扫描只在 config.json 里 quant_enabled=true 时运行，
        // 界面不提供开关。这里如实显示最近一次刻度的统计（未运行时不显示）。
        if let Some(q) = quant_summary {
            let text = format!(
                "量化扫描：{} 只 / 命中 {} 只 / 信号 {} 条 / 放行 {} 条（跳过 {} · 失败 {}）",
                q.symbols.len(),
                q.hit_symbols(),
                q.signal_count(),
                q.push_allowed(),
                q.skipped_short,
                q.failed
            );
            ui.label(RichText::new(text).size(11.0).color(UI_MUTED));
        }
        ui.label(
            RichText::new("版本、构建号与校验值见 version.json")
                .size(11.0)
                .color(UI_MUTED),
        );
    });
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
            Err("已在自选中".to_string())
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

    // ── 第十七轮：自选股单入口 / 撤销 / 排序 / 只读视图 ──────────────

    #[test]
    fn w01_direct_add_candidate_normalizes_and_marks_existing() {
        let wl = sample_watchlist();
        assert_eq!(
            direct_add_candidate("600519", &wl),
            Some(("sh600519".to_string(), false))
        );
        assert_eq!(
            direct_add_candidate("SZ000559", &wl),
            Some(("sz000559".to_string(), true))
        );
        // 名称 / 拼音 / 空串 / 非法代码都交给目录搜索，不做「回车直接添加」。
        assert_eq!(direct_add_candidate("茅台", &wl), None);
        assert_eq!(direct_add_candidate("  ", &wl), None);
        assert_eq!(direct_add_candidate("123", &wl), None);
    }

    #[test]
    fn w02_move_watchlist_code_is_bounded() {
        let mut wl = sample_watchlist();
        assert!(move_watchlist_code(&mut wl, 1, -1));
        assert_eq!(wl, vec!["sh600879", "sz000559"]);
        assert!(!move_watchlist_code(&mut wl, 0, -1));
        assert!(!move_watchlist_code(&mut wl, 1, 1));
        assert!(!move_watchlist_code(&mut wl, 99, -1));
        assert!(!move_watchlist_code(&mut wl, 0, 2));
        assert_eq!(wl, vec!["sh600879", "sz000559"]);
    }

    #[test]
    fn w03_undo_remove_restores_original_slot() {
        let mut wl = sample_watchlist();
        let undo = UndoRemove {
            index: 0,
            code: "sz000559".to_string(),
            display: "万向钱潮".to_string(),
        };
        assert!(remove_watchlist_code(&mut wl, 0));
        assert_eq!(wl, vec!["sh600879"]);
        assert!(undo_watchlist_remove(&mut wl, &undo));
        assert_eq!(wl, sample_watchlist());
        // 重复撤销不产生重复代码
        assert!(!undo_watchlist_remove(&mut wl, &undo));
        assert_eq!(wl.len(), 2);
    }

    #[test]
    fn w04_view_without_store_still_allows_code_add() {
        let mut names = std::collections::HashMap::new();
        names.insert("sh600519".to_string(), "贵州茅台".to_string());
        let mut d = new_draft(&AppConfig::default(), &sample_watchlist());
        d.query = "600519".to_string();

        let view = build_watchlist_view(None, Some(&d), &names);
        assert!(view.catalog_ready);
        let direct = view.direct.as_ref().expect("精确代码候选应存在");
        assert_eq!(direct.code, "sh600519");
        assert_eq!(direct.name.as_deref(), Some("贵州茅台"));
        assert!(!direct.added);
        assert!(view.results.is_empty());

        // 已在列表里的代码：候选标记 added，UI 不渲染可点按钮。
        d.query = "000559".to_string();
        let view2 = build_watchlist_view(None, Some(&d), &names);
        assert!(view2.direct.as_ref().is_some_and(|x| x.added));
        assert_eq!(view2.names.get("sz000559"), None);
    }

    #[test]
    fn w05_market_badge_covers_all_prefixes() {
        assert_eq!(market_badge("sh600519"), "沪");
        assert_eq!(market_badge("sz000559"), "深");
        assert_eq!(market_badge("hk00700"), "港");
        assert_eq!(market_badge("bj430047"), "京");
        assert_eq!(market_badge("sh000001"), "指数");
        assert_eq!(market_badge("sz399001"), "指数");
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
        assert_eq!(SettingsTab::default(), SettingsTab::Display);
        assert_eq!(SettingsTab::ALL.len(), 3);
        assert_eq!(SettingsTab::ALL[0].label(), "行情条");
        assert_eq!(SettingsTab::ALL[1].label(), "自选股");
        assert_eq!(SettingsTab::ALL[2].label(), "外观");
        let mut tab = SettingsTab::default();
        select_tab(&mut tab, SettingsTab::Appearance);
        assert_eq!(tab, SettingsTab::Appearance);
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
        // 第十九轮：设置窗改为普通层级。主行情窗仍是 always_on_top，
        // 因此 ui() 在设置打开期间临时把 ROOT 降为 Normal，关闭后恢复。
        assert_eq!(b.window_level, None);
        let size = b
            .inner_size
            .expect("必须显式给出初始尺寸，否则 eframe 用 800×600 缺省");
        assert!(size.x >= 700.0 && size.y >= 560.0);
        let min = b.min_inner_size.expect("必须给出最小可用尺寸");
        assert!(min.x >= 560.0 && min.y >= 420.0);
        assert_ne!(settings_viewport_id(), egui::ViewportId::ROOT);
    }

    // ── 第十九轮：主界面收起 / 恢复 ──

    #[test]
    fn t24_restore_steps_unminimize_before_focus() {
        // egui 文档：Focus 对 minimized / invisible 窗口无效，必须先取消
        // 最小化；顺序反了「显示主界面」会静默失败。
        assert_eq!(
            restore_steps(),
            &[RestoreStep::Unminimize, RestoreStep::Focus]
        );
    }

    #[test]
    fn t25_double_click_uses_our_own_timestamp() {
        // 不依赖会被 Focused 事件清空的 egui InputState.last_click_time。
        assert!(!is_double_click(1.0, None, 0.35));
        assert!(is_double_click(1.10, Some(1.0), 0.35));
        assert!(is_double_click(1.34, Some(1.0), 0.35));
        assert!(!is_double_click(1.36, Some(1.0), 0.35));
        // 时间回拨（系统休眠 / 时钟调整）不能误判为双击。
        assert!(!is_double_click(0.90, Some(1.0), 0.35));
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

    #[test]
    fn t24_close_export_default_disabled_has_zero_side_effects() {
        // P0-1：默认配置下收盘导出状态机恒跳过，不触发任何作业链 / 落盘。
        let cfg = AppConfig::default();
        assert!(!cfg.close_export_enabled, "默认必须关闭收盘导出");
        let mut driver = CloseExportDriver::new();
        let codes = sample_watchlist();
        // 连续多次 tick 均应返回 false（Skip(Disabled)），不会执行写文件。
        for _ in 0..3 {
            assert!(!driver.tick(&cfg, &codes));
        }
        assert!(!driver.state.is_in_flight());
        assert!(driver.state.last_export_date().is_none());
    }

    #[test]
    fn t25_quant_scan_default_disabled_has_zero_side_effects() {
        // P0 第二项第一步：默认 quant_enabled=false → 任何时点 is_due 恒 false。
        let cfg = AppConfig::default();
        assert!(!cfg.quant_enabled, "默认必须关闭量化扫描");
        let driver = QuantScanDriver::new();
        let base = Instant::now();
        // 即便时间远超间隔，关闭态也不调度；且不产生 last_scan_at。
        assert!(!driver.is_due(&cfg, base + Duration::from_secs(10_000)));
        assert!(driver.last_scan_at.is_none());
    }

    #[test]
    fn t27_quant_jobs_never_run_when_disabled() {
        // P0-2 第二步：作业链已接线，但默认 quant_enabled=false 时 is_due 恒 false，
        // worker 分支不进入 → 不取数、不算、不发 Quant 消息。
        let cfg = AppConfig::default();
        assert!(!cfg.quant_enabled);
        let driver = QuantScanDriver::new();
        assert!(!driver.is_due(&cfg, Instant::now() + Duration::from_secs(86_400)));
        assert!(driver.last_scan_at.is_none());
    }

    #[test]
    fn t28_quant_scan_summary_is_pure_and_deterministic() {
        // 作业链核心是纯函数：同输入同输出，不读时钟、不联网。
        use std::collections::HashMap;
        let mut bars: HashMap<String, Vec<easyquotation::KlineBar>> = HashMap::new();
        let series: Vec<easyquotation::KlineBar> = (0..60)
            .map(|i| easyquotation::KlineBar {
                date: format!("bar-{i:04}"),
                open: 10.0 + i as f64 * 0.05,
                close: 10.0 + i as f64 * 0.05,
                high: 10.1 + i as f64 * 0.05,
                low: 9.9 + i as f64 * 0.05,
                volume: 1000.0,
                extra: Vec::new(),
            })
            .collect();
        bars.insert("sh600519".to_string(), series);
        let names = HashMap::new();
        let a = quant_jobs::scan_all(&bars, &names, 1000.0, "2026-11-24 14:00:00");
        let b = quant_jobs::scan_all(&bars, &names, 1000.0, "2026-11-24 14:00:00");
        assert_eq!(a, b);
        assert_eq!(a.symbols.len(), 1);
        assert_eq!(a.symbols[0].bars_len, 60);
    }
    #[test]
    fn t26_quant_scan_interval_throttling() {
        // 开启态按 quant_scan_interval 节流：首次到期、间隔内不到期、到期后重到期。
        let cfg = AppConfig {
            quant_enabled: true,
            quant_scan_interval: 300,
            ..Default::default()
        };
        let mut driver = QuantScanDriver::new();
        let t0 = Instant::now();
        assert!(driver.is_due(&cfg, t0), "首次应到期");
        driver.mark_scanned(t0);
        assert!(
            !driver.is_due(&cfg, t0 + Duration::from_secs(299)),
            "间隔内不应到期"
        );
        assert!(
            driver.is_due(&cfg, t0 + Duration::from_secs(300)),
            "满间隔应重新到期"
        );
    }
}
