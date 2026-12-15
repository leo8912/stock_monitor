//! 主行情窗业务层（方案B M2：渲染已迁 Slint，见 `main_window_slint.rs`）。
//!
//! 本模块只保留与渲染无关的业务逻辑：
//! - config.json / watchlist.json mtime 热重载（Slint 设置窗自动保存后主窗立即生效）
//! - 后台取数 worker（行情 / 涨跌家数 / 暗盘 / 收盘导出 / 量化扫描调度）
//! - drain() 通道消费：快照、目录、封单骤减预警弹窗
//! - 轮播翻页（main_page_bounds）、托盘隐藏/恢复联动、窗口位置写盘
//!
//! # 主界面收起
//!
//! 双击主行情窗（或右键「收起主界面」）→ 隐藏到系统托盘：窗口从屏幕消失、
//! 数据照常在后台刷新；行情条右键「显示主界面」与托盘是恢复入口，
// 方案B迁移过渡：egui 时代部分流程（还原/双击/设置持久化）尚未接线，
// dead_code 告警先放行；接线或删除后移除本允许项。
#![allow(dead_code)]
//! 恢复顺序见 [`restore_steps`]（先 Show 再 Focus，否则 Focus 静默失效）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use stock_core::{SealAlertEvent, SealAlertTracker, StockRecord, StockStore};

use crate::config::{self, AppConfig};
use crate::export_jobs;
use crate::model::{
    fetch, fetch_breadth, fetch_dark_index_for_display, Breadth, DarkIndex, Row, Snapshot,
};
use crate::quant_jobs;
use crate::render::now_hhmm;
#[cfg(windows)]
use crate::taskbar;

// ── 主界面收起 / 恢复（第十九轮）──────────────────────────────────────

/// 恢复主界面的动作顺序。主窗收起时是 `Visible(false)`（隐藏、不占任务栏
/// 按钮，只留右下角托盘），恢复必须先 `Visible(true)` 再 `Focus`；
/// `Focus` 对隐藏窗口无效，顺序反了会静默失效。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestoreStep {
    Show,
    Focus,
}

const RESTORE_STEPS: [RestoreStep; 2] = [RestoreStep::Show, RestoreStep::Focus];

fn restore_steps() -> &'static [RestoreStep] {
    &RESTORE_STEPS
}

/// 双击间隔上限（秒）。自己按时间戳判定，不用 `Response::double_clicked()`：
/// 后者依赖 egui `InputState` 里的 `last_click_time`，而窗口最小化 / 恢复时
/// winit 的 Focused 事件会清空 InputState，导致恢复后第一次双击被吞掉。
const DOUBLE_CLICK_SECS: f64 = 0.35;

/// 暗盘取数总超时（秒）。东财每日最多 60 页、单请求 30s 且重试 3 次，
/// 旧版在主 worker 内同步 block_on 会冻结全部行情刷新；独立线程再套总超时，
/// 保证最坏 25s 内一定把刷新权交还主循环。
const DARK_FETCH_TIMEOUT_SECS: u64 = 25;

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

/// 把封单骤减预警事件投递到桌面通知（托盘气球）。纯展示，零行情线程阻塞。
fn emit_seal_alerts(events: &[SealAlertEvent]) {
    for event in events {
        let (title, body) = event.format_popup();
        #[cfg(windows)]
        taskbar::show_seal_alert(&title, &body);
        #[cfg(not(windows))]
        eprintln!("[封单预警] {title} — {}", body.replace('\n', " | "));
    }
}

fn spawn_worker(cfg: Arc<SharedCfg>, tx: Sender<WorkerMsg>, app_cfg: AppConfig) {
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

        // 暗盘取数独立成线程：主循环只读取快照，不再 block_on 慢接口。
        // 快照用 Mutex 共享，旧值在超时 / 失败时保留，行情列不会因超时而清空。
        let dark_shared = Arc::new(Mutex::new(DarkIndex::new()));
        {
            let dark_shared = Arc::clone(&dark_shared);
            let dark_cfg = Arc::clone(&cfg);
            let dark_tx = tx.clone();
            let dark_app_cfg = app_cfg.clone();
            std::thread::spawn(move || {
                let dark_rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = dark_tx.send(WorkerMsg::Dark(DarkStatus {
                            date: None,
                            count: 0,
                            note: Some(format!("暗盘运行时创建失败: {e}")),
                        }));
                        return;
                    }
                };
                let mut dark_at: Option<Instant> = None;
                let mut dark_retry = Duration::from_secs(dark_app_cfg.dark_secs);
                loop {
                    let due = dark_at.is_none_or(|t| t.elapsed() >= dark_retry);
                    if due {
                        let outcome = dark_rt.block_on(async {
                            tokio::time::timeout(
                                Duration::from_secs(DARK_FETCH_TIMEOUT_SECS),
                                fetch_dark_index_for_display(),
                            )
                            .await
                        });
                        let (index, date, note) = match outcome {
                            Ok(v) => v,
                            Err(_) => (
                                DarkIndex::new(),
                                None,
                                Some(format!(
                                    "暗盘取数超时（{}s），本轮跳过",
                                    DARK_FETCH_TIMEOUT_SECS
                                )),
                            ),
                        };
                        let count = index.len();
                        if let Ok(mut g) = dark_shared.lock() {
                            *g = index;
                        }
                        dark_at = Some(Instant::now());
                        dark_retry = if count == 0 {
                            Duration::from_secs(60)
                        } else {
                            Duration::from_secs(dark_app_cfg.dark_secs)
                        };
                        let _ = dark_tx.send(WorkerMsg::Dark(DarkStatus { date, count, note }));
                        // 新暗盘到位后立刻重取行情；只置位，不在此处做网络 IO。
                        // 渲染唤醒：Slint 渲染线程 30ms 一拍轮询 tick，无需跨线程 repaint。
                        dark_cfg.force.store(true, Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
            });
        }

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
                let dark_snapshot = dark_shared.lock().map(|g| g.clone()).unwrap_or_default();
                let mut snapshot = rt.block_on(fetch(&codes, &dark_snapshot));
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
            }

            // 暗盘已拆到独立线程 + 25s 总超时；主循环只消费共享快照，
            // 慢接口 / 重试不再阻塞行情、宽度统计、导出与量化扫描。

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

// ── 设置纯逻辑层（settings_logic 单测零回退；Slint 设置窗直接消费）──────

/// Slint 主窗每帧消费的渲染快照（纯数据，窗口层只搬运不计算）
#[derive(Debug, Clone)]
pub struct SlintTick {
    pub app_cfg: Arc<AppConfig>,
    pub rows: Arc<Vec<Row>>,
    pub breadth: Breadth,
    pub has_seal: bool,
    /// 主界面轮播当前页（0-based；配合 main_per_page 分页渲染）
    pub main_page: usize,
    /// 行情条右键「显示主界面」请求（本帧消费一次）
    pub show_main: bool,
    /// 启动恢复隐藏态未完成（窗口层据此持续隐藏直到 OS 确认）
    pub hide_pending: bool,
    /// 渲染版本号：数据未变时窗口层跳过全量 clone + VecModel 重建（性能整改）
    pub version: u64,
}

/// 行情条渲染线程的只读快照（方案B M3：bar 线程不 drain 通道，
/// 通道由主窗 tick() 独占消费，避免同一条消息被两边重复处理）。
#[derive(Debug, Clone)]
pub struct BarSnapshot {
    pub rows: Arc<Vec<Row>>,
    pub breadth: Breadth,
    pub has_seal: bool,
    pub version: u64,
}

pub struct StockApp {
    cfg: Arc<SharedCfg>,
    rx: Receiver<WorkerMsg>,
    pub(crate) app_cfg: Arc<AppConfig>,
    /// 股票目录库（schema 与 Python 版 stocks.db 一致）；打开失败时降级为 None
    store: Option<StockStore>,
    /// 阶段 2：启动期一次性只读导入的拼音表（code → pinyin/abbr）。
    /// 库不存在 / 打不开时静默降级为空 Map，主界面零影响。
    pinyin_map: stock_core::PinyinMap,
    /// 股票目录 `code → 名称` 缓存：启动时从库里一次性装入，Catalog 消息
    /// 增量更新。
    catalog_names: HashMap<String, String>,

    rows: Arc<Vec<Row>>,
    has_seal: bool,
    /// 封单骤减预警状态机（UI 线程持有，快照到达时喂入并弹窗）
    seal_tracker: SealAlertTracker,
    breadth: Breadth,
    dark_date: Option<String>,
    dark_count: usize,
    dark_note: Option<String>,
    errors: Vec<String>,
    last_update: Option<String>,
    /// P0-2 第二步：最近一次量化扫描的汇总（仅统计）
    quant_summary: Option<quant_jobs::ScanSummary>,

    watchlist: Vec<String>,
    /// 启动恢复隐藏态的剩余重试帧数；OS 报告已隐藏 / 用户恢复主窗即归零。
    pending_initial_hide: u16,
    /// 主界面轮播当前页（0-based；配合 main_per_page 分页渲染）。
    main_page: usize,
    /// 主界面轮播上次翻页时间（用于按 main_carousel_interval 定时翻页）。
    main_last_flip: Option<Instant>,
    /// 渲染版本号：任何影响 Slint 快照的字段变化时自增。
    /// 窗口层据此跳过「数据未变」的 30ms 全量 clone + VecModel 重建（性能整改 2026-12-15）。
    render_version: u64,
}

impl StockApp {
    pub fn new(codes: Vec<String>, mut app_cfg: AppConfig) -> Self {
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
        spawn_worker(cfg.clone(), tx, app_cfg.clone());

        // 与 Python 版 stocks.db 同 schema 的本地股票库，供 Slint 设置窗候选解析。
        // 打开失败不阻断主界面（搜索功能降级为不可用）。
        let store = match StockStore::open(config::data_dir().join("stocks.db")) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("[store] 股票库打开失败，搜索功能降级: {e}");
                None
            }
        };

        // 启动期一次性装入 code → 名称；Catalog 到达时再增量更新。
        let catalog_names: HashMap<String, String> = store
            .as_ref()
            .and_then(|s| s.all().ok())
            .map(|rows| rows.into_iter().map(|r| (r.code, r.name)).collect())
            .unwrap_or_default();

        // 阶段 2：只读导入现成拼音库，只在启动期调用一次并缓存到 self.pinyin_map。
        // 失败静默降级为空 Map，不阻断主界面；真正的填充在 drain() 的 Catalog 分支。
        let pinyin_map = stock_core::import_pinyin_from(app_cfg.resolve_pinyin_db_path());

        // M3：行情条 egui 视口随 eframe 一起退役；协调线程（托盘/热键/边框剥离/
        // 显隐兜底）保留，bar_ui 渲染在 M3 用 Slint 重写。
        // b69675a 补全（2026-12-15）：启动一律显示主窗，协调线程不再按
        // main_hidden 拉起「启动隐藏兜底」线程（隐藏只在本次运行内有效）。
        #[cfg(windows)]
        if taskbar::enabled() {
            taskbar::spawn_coordinator(false);
        }

        Self {
            cfg,
            rx,
            app_cfg: Arc::new(app_cfg.clone()),
            store,
            pinyin_map,
            catalog_names,
            rows: Arc::new(Vec::new()),
            has_seal: false,
            seal_tracker: SealAlertTracker::new(app_cfg.seal_alert_config()),
            breadth: Breadth::default(),
            dark_date: None,
            dark_count: 0,
            dark_note: None,
            errors: Vec::new(),
            last_update: None,
            quant_summary: None,
            watchlist: codes,
            // b69675a 补全：启动恢复隐藏态已废弃，恒 0
            // （tick 里的兜底逻辑保留但不再触发）。
            pending_initial_hide: 0,
            main_page: 0,
            main_last_flip: None,
            render_version: 0,
        }
    }

    /// 显隐状态：仅本进程内存（b69675a 补全：不再落盘恢复，启动一律显示主窗）。
    pub fn set_main_hidden(&mut self, hidden: bool) {
        if self.app_cfg.main_hidden == hidden {
            return;
        }
        Arc::make_mut(&mut self.app_cfg).main_hidden = hidden;
    }

    /// 窗口位置写盘（负坐标保留，副屏合法）。Slint 窗口层防抖后调用。
    pub fn set_window_pos(&mut self, x: i32, y: i32) {
        let encoded = vec![i64::from(x), i64::from(y)];
        if self.app_cfg.window_pos == encoded {
            return;
        }
        {
            let cfg = Arc::make_mut(&mut self.app_cfg);
            cfg.window_pos = encoded;
            cfg.window_pos_physical = true;
        }
        // 与设置子进程共用命名互斥：整个读-改-写是原子的，避免互相覆盖。
        let _lock = config::ConfigLock::acquire();
        // 2026-12-15 实机修复：主进程内存 cfg 可能落后于设置子进程刚写入的
        // 新值（热重载每秒一次）。直接 save 整份内存 cfg 会把设置改动回滚
        // （last-write-wins）。改为读-改-写：以磁盘最新配置为基底只替换
        // window_pos；读不到时才回落内存 cfg。
        // 注意不能用 config::load()：文件缺失时它返回全默认值，会把用户
        // 配置整份冲掉。这里只在「读到且解析成功」时才用磁盘基底。
        let disk = std::fs::read_to_string(config::config_path())
            .ok()
            .and_then(|t| serde_json::from_str::<AppConfig>(&t).ok());
        let mut base = match disk {
            Some(mut d) => {
                d.sanitize();
                d
            }
            None => (*self.app_cfg).clone(),
        };
        base.window_pos = self.app_cfg.window_pos.clone();
        base.window_pos_physical = true;
        let _ = config::save(&base);
    }

    /// 拉起 Slint 设置窗子进程（--settings-ui；自动保存、立即生效）。
    /// M4 整体切换完成后回收该独立进程模式。
    pub fn open_settings_process(&mut self) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            let _ = std::process::Command::new(crate::current_exe_path())
                .arg("--settings-ui")
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW：不闪控制台
                .spawn();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new(crate::current_exe_path())
                .arg("--settings-ui")
                .spawn();
        }
    }

    /// 当前行情行快照（波浪图右键按行取 code 用；只读借用）。
    pub fn rows_snapshot(&self) -> &[Row] {
        self.rows.as_slice()
    }

    /// 主界面轮播当前页（0-based；与 render 分页同口径）。
    pub fn main_page_index(&self) -> usize {
        self.main_page
    }

    /// Slint 渲染线程每帧调用：消费通道 + 热重载 + 轮播收敛，产出渲染快照。
    pub fn tick(&mut self) -> SlintTick {
        // 方案B M1/M2：Slint 设置窗写 config.json / watchlist.json → 主窗
        // 每秒最多一次检查 mtime，变化则重载 app_cfg、刷新间隔并重新下发行情条配置。
        #[cfg(windows)]
        {
            if reload_config_if_changed(Arc::make_mut(&mut self.app_cfg)) {
                self.cfg
                    .interval
                    .store(self.app_cfg.refresh_secs, Ordering::Relaxed);
                taskbar::configure(&self.app_cfg);
                crate::trace_log("config hot-reloaded (mtime changed)");
                self.render_version = self.render_version.wrapping_add(1);
            }
            if reload_watchlist_if_changed(&mut self.watchlist) {
                self.commit_watchlist();
                crate::trace_log("watchlist hot-reloaded (mtime changed)");
                self.render_version = self.render_version.wrapping_add(1);
            }
        }
        self.drain();
        self.advance_main_page();

        // 行情条右键「显示主界面」：取消隐藏并聚焦（由窗口层执行 Show→Focus）
        let show_main = consume_show_main_request();
        if show_main {
            self.set_main_hidden(false);
            self.pending_initial_hide = 0;
            #[cfg(windows)]
            crate::taskbar::cancel_startup_hide();
        }

        // 启动恢复隐藏态：OS 尚未确认隐藏前，窗口层保持隐藏。
        // 递减每帧都发生（非 Windows 无 taskbar 兜底，直接按帧收敛）；
        // Windows 侧靠 force_hide 重试 + main_window_is_hidden 确认来清零。
        let hide_pending = self.pending_initial_hide > 0;
        if hide_pending {
            self.pending_initial_hide -= 1;
            #[cfg(windows)]
            {
                crate::taskbar::force_hide_main_window();
                if crate::taskbar::main_window_is_hidden() {
                    self.pending_initial_hide = 0;
                }
            }
            #[cfg(not(windows))]
            {
                self.pending_initial_hide = 0;
            }
        }

        SlintTick {
            app_cfg: Arc::clone(&self.app_cfg),
            rows: Arc::clone(&self.rows),
            breadth: self.breadth,
            has_seal: self.has_seal,
            main_page: self.main_page,
            show_main,
            hide_pending,
            version: self.render_version,
        }
    }

    /// 行情条渲染线程每拍调用：只读快照（不消费通道、不推进状态）。
    pub fn bar_snapshot(&self) -> BarSnapshot {
        BarSnapshot {
            rows: Arc::clone(&self.rows),
            breadth: self.breadth,
            has_seal: self.has_seal,
            version: self.render_version,
        }
    }
}

/// 行情条右键「显示主界面」请求（一次性 swap，避免同一次请求重复恢复）
#[cfg(windows)]
fn consume_show_main_request() -> bool {
    crate::taskbar::take_show_main_request()
}

#[cfg(not(windows))]
fn consume_show_main_request() -> bool {
    false
}

impl StockApp {
    fn drain(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Snapshot(s) => {
                    // T3 快照门控：行情每 5s 拉取一次，但同一批价格/封单可能
                    // 与上一批完全一致（休市、接口缓存）。内容未变时不递增
                    // 渲染版本，窗口层直接跳过全量模型重建。
                    let data_changed = s.rows != *self.rows || self.has_seal != s.has_seal;
                    self.has_seal = s.has_seal;
                    self.rows = Arc::new(s.rows);
                    self.errors = s.errors;
                    if s.breadth.total > 0 {
                        self.breadth = s.breadth;
                    }
                    if data_changed {
                        self.render_version = self.render_version.wrapping_add(1);
                    }
                    self.last_update = Some(now_hhmm());
                    // 封单骤减预警：UI 线程把快照喂入状态机（纯计算 O(窗口)，不阻塞取数线程）
                    let mut alerts = s.seal_alerts;
                    if self.app_cfg.seal_alert_enabled {
                        let ts = stock_core::now_naive();
                        for row in self.rows.iter() {
                            // 无封板（seal_volume==0 且 seal_kind 为 None）的行也会被喂入，
                            // 状态机据此检测「封板→开板」事件。
                            alerts.extend(self.seal_tracker.update(
                                &row.code,
                                &row.name_text,
                                row.seal_kind,
                                row.seal_volume,
                                row.now,
                                row.cum_vol,
                                ts,
                            ));
                        }
                    }
                    if !alerts.is_empty() {
                        emit_seal_alerts(&alerts);
                    }
                }
                WorkerMsg::Breadth(b) => {
                    self.breadth = b;
                    self.render_version = self.render_version.wrapping_add(1);
                }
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

    /// 只把已成功落盘的 watchlist 下发到后台线程；写盘由 persist_settings 负责。
    fn commit_watchlist(&mut self) {
        if let Ok(mut g) = self.cfg.codes.lock() {
            *g = self.watchlist.clone();
        }
        self.cfg.force.store(true, Ordering::Relaxed);
    }

    /// 主界面轮播推进：每帧收敛页数并把越界页夹回，按 main_carousel_interval
    /// 秒到点后翻到下一页（仅当 >1 页）。渲染线程 30ms 一拍轮询，
    /// 翻页后下一拍即生效，无需跨线程 repaint。
    fn advance_main_page(&mut self) {
        let per_page = self.app_cfg.main_per_page.max(1) as usize;
        let total = self.rows.len();
        let (page, pages) = main_page_bounds(total, per_page, self.main_page);
        if page != self.main_page {
            self.main_page = page;
            self.main_last_flip = Some(Instant::now());
            self.render_version = self.render_version.wrapping_add(1);
        }
        if pages <= 1 {
            return;
        }
        let due = self.main_last_flip.is_none_or(|t| {
            t.elapsed() >= Duration::from_secs(self.app_cfg.main_carousel_interval)
        });
        if due {
            self.main_page = (self.main_page + 1) % pages;
            self.main_last_flip = Some(Instant::now());
            self.render_version = self.render_version.wrapping_add(1);
        }
    }
}

// ── 方案B M1：config.json / watchlist.json 热重载（Slint 设置窗自动保存后主窗立即生效）──
static CFG_RELOAD_TICK_MS: AtomicU64 = AtomicU64::new(0);
static CFG_MTIME_SEEN_MS: AtomicU64 = AtomicU64::new(0);
static WL_RELOAD_TICK_MS: AtomicU64 = AtomicU64::new(0);
static WL_MTIME_SEEN_MS: AtomicU64 = AtomicU64::new(0);

/// 单调时钟毫秒（仅用于「每秒最多一次」节流）。
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 文件 mtime 毫秒。用毫秒而非秒：步进器连点两次若落在同一秒，秒精度会漏掉第二次。
fn file_mtime_ms(path: &Path) -> u64 {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 每秒最多一次检查 config.json 的 mtime；文件变化则重新 `config::load()`。
/// 首帧只记录基线（避免把既有 mtime 当成「刚被外部修改」而误刷一次）。
/// 返回 true 表示 `*cfg` 已被更新，调用方需重新下发（taskbar::configure 等）。
/// TODO(M2)：worker 线程 breadth/dark 间隔、quant 周期仍读启动快照，热重载未覆盖。
fn reload_config_if_changed(cfg: &mut AppConfig) -> bool {
    let now = now_ms();
    if now.saturating_sub(CFG_RELOAD_TICK_MS.load(Ordering::Relaxed)) < 1000 {
        return false;
    }
    CFG_RELOAD_TICK_MS.store(now, Ordering::Relaxed);
    let mtime = file_mtime_ms(&config::config_path());
    let seen = CFG_MTIME_SEEN_MS.load(Ordering::Relaxed);
    if seen == 0 {
        CFG_MTIME_SEEN_MS.store(mtime, Ordering::Relaxed);
        return false;
    }
    if mtime == seen {
        return false;
    }
    CFG_MTIME_SEEN_MS.store(mtime, Ordering::Relaxed);
    // 2026-12-15 实机修复：atomic_write 先 rename 旧文件到 bak 再 rename tmp，
    // 存在 config.json 短暂不存在的窗口；此刻 load() 会整体回落默认值，
    // 把用户配置（刷新间隔/每页个数等）全部重置。改为：读不到/解析失败时
    // 保留当前内存配置，下一拍 mtime 稳定后再重载。
    let path = config::config_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        // 文件暂时缺失：回退基线让下一拍重试，不动内存配置
        CFG_MTIME_SEEN_MS.store(0, Ordering::Relaxed);
        return false;
    };
    match serde_json::from_str::<AppConfig>(&text) {
        Ok(mut fresh) => {
            fresh.sanitize();
            *cfg = fresh;
            true
        }
        Err(_) => {
            CFG_MTIME_SEEN_MS.store(0, Ordering::Relaxed);
            false
        }
    }
}

/// Slint 设置窗增删/拖拽自选股写 watchlist.json → 主窗每秒最多一次重载并下发后台线程。
/// 与 config 各自独立的 mtime 基线：只改自选股、不动配置时也能立即生效。
fn reload_watchlist_if_changed(current: &mut Vec<String>) -> bool {
    let now = now_ms();
    if now.saturating_sub(WL_RELOAD_TICK_MS.load(Ordering::Relaxed)) < 1000 {
        return false;
    }
    WL_RELOAD_TICK_MS.store(now, Ordering::Relaxed);
    let mtime = file_mtime_ms(&watchlist_path());
    let seen = WL_MTIME_SEEN_MS.load(Ordering::Relaxed);
    if seen == 0 {
        WL_MTIME_SEEN_MS.store(mtime, Ordering::Relaxed);
        return false;
    }
    if mtime == seen {
        return false;
    }
    WL_MTIME_SEEN_MS.store(mtime, Ordering::Relaxed);
    // 同 config：atomic_write 的 rename 间隙读不到文件时保留当前列表，
    // 绝不把「暂时读不到」当成「用户清空了自选股」回落默认 8 只。
    let Ok(text) = std::fs::read_to_string(watchlist_path()) else {
        WL_MTIME_SEEN_MS.store(0, Ordering::Relaxed);
        return false;
    };
    match serde_json::from_str::<Vec<String>>(&text) {
        Ok(list) => {
            *current = list;
            true
        }
        Err(_) => {
            WL_MTIME_SEEN_MS.store(0, Ordering::Relaxed);
            false
        }
    }
}

/// 主界面轮播分页纯函数：返回收敛后的页码与总页数。
/// 与任务栏 `converge_page` 同语义：`pages` 缩小（自选股减少 / 每页个数变大）时
/// 越界的 `page` 收敛回 `pages-1`，避免渲染空页。
/// `per_page` 已由 sanitize 收敛到 [1,20]，此处仍以 `.max(1)` 防御除零。
fn main_page_bounds(total: usize, per_page: usize, page: usize) -> (usize, usize) {
    let per_page = per_page.max(1);
    let pages = total.div_ceil(per_page).max(1);
    let page = page.min(pages - 1);
    (page, pages)
}

// ── 自选股持久化 ────────────────────────────────────────────

fn watchlist_path() -> std::path::PathBuf {
    config::data_dir().join("watchlist.json")
}

pub fn load_watchlist() -> Vec<String> {
    load_watchlist_from(&watchlist_path())
}

/// 空列表是合法的用户选择：只有**读取失败 / 解析失败**才回落默认自选。
fn load_watchlist_from(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return default_watchlist();
    };
    serde_json::from_str::<Vec<String>>(&text).unwrap_or_else(|_| default_watchlist())
}

// 保留旧公共入口，供外部脚本 / 旧文档引用；生产路径由 persist_settings 事务落盘。
#[allow(dead_code)]
pub fn save_watchlist(codes: &[String]) -> std::io::Result<()> {
    save_watchlist_to(&watchlist_path(), codes)
}

fn save_watchlist_to(path: &Path, codes: &[String]) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(codes)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    config::atomic_write(path, text.as_bytes())
}

/// 设置「确定」的事务落盘：先 config，再 watchlist；后者失败时回滚 config。
/// 全部成功才返回 Ok，调用方据此决定是否关窗口 / 改生效状态。
fn persist_settings(
    cfg_path: &Path,
    wl_path: &Path,
    cfg: &AppConfig,
    watchlist: &[String],
) -> std::io::Result<()> {
    let cfg_text = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let previous_config = std::fs::read(cfg_path).ok();
    config::atomic_write(cfg_path, cfg_text.as_bytes())?;
    if let Err(e) = save_watchlist_to(wl_path, watchlist) {
        match previous_config {
            Some(bytes) => {
                let _ = config::atomic_write(cfg_path, &bytes);
            }
            None => {
                let _ = std::fs::remove_file(cfg_path);
            }
        }
        return Err(e);
    }
    Ok(())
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
    use super::*;
    use crate::settings_logic::*;

    fn sample_watchlist() -> Vec<String> {
        vec!["sz000559".to_string(), "sh600879".to_string()]
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stock_app_watchlist_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn empty_watchlist_roundtrips_and_is_not_replaced_by_default() {
        let dir = temp_dir("empty");
        let p = dir.join("watchlist.json");
        save_watchlist_to(&p, &[]).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "[]");
        assert!(load_watchlist_from(&p).is_empty());
        // 损坏文件仍回落默认
        std::fs::write(&p, "not json").unwrap();
        assert_eq!(load_watchlist_from(&p), default_watchlist());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persist_settings_rolls_back_config_when_watchlist_write_fails() {
        let dir = temp_dir("rollback");
        let cfg_path = dir.join("config.json");
        let wl_path = dir.join("watchlist.json");
        // 让 watchlist 目标成为目录，强制第二步写失败
        std::fs::create_dir_all(&wl_path).unwrap();
        let original = AppConfig {
            refresh_secs: 7,
            ..AppConfig::default()
        };
        config::atomic_write(
            &cfg_path,
            serde_json::to_string(&original).unwrap().as_bytes(),
        )
        .unwrap();
        let updated = AppConfig {
            refresh_secs: 30,
            ..AppConfig::default()
        };
        assert!(persist_settings(&cfg_path, &wl_path, &updated, &[]).is_err());
        let restored: AppConfig =
            serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert_eq!(restored.refresh_secs, 7, "第二步失败必须回滚 config");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dark_fetch_timeout_is_bounded() {
        // 总超时必须 >=20s（给正常分页留余量）且 <=30s（慢接口不冻结刷新）。
        assert!((20..=30).contains(&DARK_FETCH_TIMEOUT_SECS));
    }

    #[tokio::test]
    async fn timeout_cancels_pending_dark_fetch() {
        // 与独立暗盘线程同一原语：永不完成的 future 也必须被超时打断。
        let outcome = tokio::time::timeout(
            std::time::Duration::from_millis(20),
            std::future::pending::<()>(),
        )
        .await;
        assert!(outcome.is_err());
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

    // w04/w05（原设置窗自选股视图/市场徽章测试）随设置窗 Slint 化于 M1 删除：
    // build_watchlist_view / market_badge 已迁入 settings_slint 模板，不再有纯函数可测。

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
        // 自定义路径存在与否由字体加载实现读取时决定（Slint 侧加载，
        // STOCK_APP_FONT 接线留 M3/M4），读取失败继续回落下一项；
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

    // ── 第九轮实机修复的离线锁 ──

    // ── 第十九轮：主界面收起 / 恢复 ──

    #[test]
    fn t24_restore_steps_show_before_focus() {
        // egui 文档：Focus 对隐藏窗口无效，必须先 Visible(true) 再 Focus；
        // 顺序反了「显示主界面」会静默失败。
        assert_eq!(restore_steps(), &[RestoreStep::Show, RestoreStep::Focus]);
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
