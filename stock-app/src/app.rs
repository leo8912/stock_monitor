//! 主行情窗业务层（与 GPUI 窗口层通过 UiCommand / UiEffect / UiFrame 交互）。
//!
//! 本模块只保留与渲染无关的业务逻辑：
//! - config.json / watchlist.json 按内容热重载，读取失败保留上一版
//! - 后台取数 worker（行情 / 涨跌家数 / 暗盘 / 收盘导出调度）
//! - drain() 通道消费、行情缓存和封单提醒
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

mod inbox;
mod polling;
mod quotes;
mod workers;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use workers::Shared;

use stock_core::notification_journal::{NotificationJournal, PushKind};
use stock_core::{SealAlertEvent, SealAlertTracker, StockRecord, StockStore};

use crate::config::{self, AppConfig};
use crate::export_jobs;
use crate::model::{fetch, fetch_breadth, fetch_dark_index_for_display, Breadth, DarkIndex, Row};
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

/// 把封单骤减预警事件投递到桌面通知（托盘气球）。纯展示，零行情线程阻塞。
fn emit_seal_alerts(events: &[SealAlertEvent]) {
    for event in events {
        let (title, body) = event.format_popup();
        record_push_history(PushKind::SealAlert, &event.code, &event.name, &title, &body);
        #[cfg(windows)]
        taskbar::show_seal_alert(&title, &body);
        #[cfg(not(windows))]
        eprintln!("[封单预警] {title} — {}", body.replace('\n', " | "));
    }
}

/// 把一次桌面推送（封单预警 / AI 解读）追加写入统一历史，供历史通知页回看。
/// 写库失败只记 trace，不影响推送本身；路径与指标观察一致：`data/` 下独立文件。
pub fn record_push_history(kind: PushKind, code: &str, name: &str, title: &str, body: &str) {
    let created_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let path = config::data_dir().join("notifications.sqlite");
    let result = NotificationJournal::open(&path)
        .and_then(|journal| journal.record(kind, code, name, title, body, &created_at));
    if let Err(error) = result {
        crate::trace_log(&format!(
            "push history record failed: kind={} code={code} err={error}",
            kind.key()
        ));
    }
}

/// 提醒按股票代码与当前自选列表逐条匹配；列表换代不再使其它股票的提醒失效。
fn alert_is_for_current_stock(event: &SealAlertEvent, codes: &[String]) -> bool {
    codes.contains(&event.code)
}

/// 窗口层右键菜单携带的是所选股票的代码，业务层只按代码解析目标。
/// 从当前行情行取 AI 证据需要的现价与涨跌幅（取不到就 None，证据里如实缺失）。
fn row_market(rows: &[Row], code: &str) -> (Option<f64>, Option<f64>) {
    let Some(row) = rows.iter().find(|r| r.code == code) else {
        return (None, None);
    };
    let price = Some(row.now).filter(|v| v.is_finite() && *v > 0.0);
    (price, crate::ai::parse_change_pct(&row.change_text))
}

fn wave_selection(rows: &[Row], code: &str) -> Option<StockRef> {
    rows.iter()
        .find(|row| row.code == code)
        .map(stock_ref_from_row)
}

fn stock_ref_from_row(row: &Row) -> StockRef {
    StockRef {
        code: row.code.clone(),
        name: row.name_text.trim().to_string(),
    }
}

// ── UI 帧快照与命令契约（GPUI 窗口层唯一交互面）────────────────────

/// 窗口层每帧消费的只读快照（纯数据，窗口层只搬运不计算）。
#[derive(Debug, Clone)]
pub struct UiFrame {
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

/// UI → 业务层的唯一命令入口。窗口层不再直接改 StockApp 字段或调写方法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    /// 拖动结束后保存物理窗口位置；业务层负责读-改-写配置文件。
    SaveWindowPos { x: i32, y: i32 },
    /// 请求打开设置窗。
    OpenSettings,
    /// 打开右键菜单所选股票的波浪图。code 取自打开菜单时显示的行，
    /// 之后轮播翻页或列表重排不会把请求指向另一只股票。
    OpenWave { code: String },
    /// 打开当前自选列表的指标对比。
    OpenCompare,
}

/// 股票引用（窗口/弹窗只消费这份最小信息，不接触业务行结构）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockRef {
    pub code: String,
    pub name: String,
}

/// 业务层返回给窗口层的显式结果/动作。窗口层据此打开窗口，业务层不碰 UI。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEffect {
    None,
    OpenSettings,
    OpenWave {
        selected: StockRef,
        roster: Vec<StockRef>,
    },
    OpenCompare {
        roster: Vec<StockRef>,
    },
}

/// 行情条渲染线程的只读快照（bar 线程只读，不消费业务状态）。
#[derive(Debug, Clone)]
pub struct BarSnapshot {
    pub rows: Arc<Vec<Row>>,
    pub breadth: Breadth,
    pub has_seal: bool,
    pub version: u64,
}

pub struct StockApp {
    cfg: Arc<Shared>,
    app_cfg: Arc<AppConfig>,
    quotes: quotes::Quotes,
    last_render: Option<Instant>,
    rows: Arc<Vec<Row>>,
    has_seal: bool,
    breadth: Breadth,
    watchlist: Vec<String>,
    config_seen: FileState,
    watch_seen: FileState,
    last_poll: Instant,
    /// 启动恢复隐藏态的剩余重试帧数；OS 报告已隐藏 / 用户恢复主窗即归零。
    pending_initial_hide: u16,
    /// 主界面轮播当前页（0-based；配合 main_per_page 分页渲染）。
    main_page: usize,
    /// 主界面轮播上次翻页时间（用于按 main_carousel_interval 定时翻页）。
    main_last_flip: Option<Instant>,
    /// 渲染版本号：任何影响 UiFrame 的字段变化时自增。
    /// 窗口层据此跳过「数据未变」时的全量视图重建。
    render_version: u64,
}

impl Drop for StockApp {
    fn drop(&mut self) {
        self.cfg.stop.store(true, Ordering::Relaxed);
    }
}

impl StockApp {
    pub fn new(codes: Vec<String>, mut app_cfg: AppConfig, explicit_codes: bool) -> Self {
        app_cfg.sanitize();
        let mut watch_seen = FileState::default();
        if explicit_codes {
            let _ = watch_seen.changed::<Vec<String>>(&watchlist_path());
        }

        // 6 个 taskbar_* 配置位进程级下发。注意：这不改变 taskbar::enabled()
        // 的视口开关语义（STOCK_APP_TASKBAR=0 关闭、未设置时默认开启视口）。
        #[cfg(windows)]
        taskbar::configure(&app_cfg);

        let cfg = Arc::new(Shared {
            codes: Mutex::new(Arc::new(codes.clone())),
            settings: Mutex::new(Arc::new(app_cfg.clone())),
            stop: AtomicBool::new(false),
            inbox: inbox::WorkerInbox::new(),
        });
        workers::spawn(cfg.clone());

        // GPUI 绘制主窗与行情条；Win32 协调线程只负责托盘/热键/边框剥离/几何与显隐兜底。
        // 启动一律显示主窗；隐藏态只在本次运行内存里保存，不写 config。
        #[cfg(windows)]
        if taskbar::enabled() {
            taskbar::spawn_coordinator(false);
        }

        Self {
            cfg,
            app_cfg: Arc::new(app_cfg.clone()),
            quotes: quotes::Quotes::default(),
            last_render: None,
            rows: Arc::new(Vec::new()),
            has_seal: false,
            breadth: Breadth::default(),
            watchlist: codes,
            config_seen: FileState::default(),
            watch_seen,
            last_poll: Instant::now(),
            pending_initial_hide: 0,
            main_page: 0,
            main_last_flip: None,
            render_version: 0,
        }
    }

    /// 开机启动（`--autostart`）：主窗先隐藏到托盘，不弹到桌面前台。
    /// 协调线程按 OS 可见性重试隐藏；用户从托盘「显示主界面」后恢复正常显示，不写配置。
    pub fn start_hidden(&mut self) {
        self.pending_initial_hide = u16::MAX;
        #[cfg(windows)]
        {
            // 协调线程已由 new() 启动；这里只追加「启动即隐藏」的重试线程，
            // 避免 spawn 两个消息循环线程争抢托盘 / 定时器。
            taskbar::begin_startup_hide();
        }
        crate::trace_log("stock app: autostart launch, main window starts hidden");
    }

    /// 窗口位置写盘（负坐标保留，副屏合法）。仅由 UiCommand::SaveWindowPos 调用。
    fn set_window_pos(&mut self, x: i32, y: i32) {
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

    /// UI → 业务层的唯一命令入口：写操作与需要业务数据的目标选择都从这里走。
    /// 窗口层不直接读字段、不自己算分页或拼自选列表。
    pub fn dispatch(&mut self, command: UiCommand) -> UiEffect {
        match command {
            UiCommand::SaveWindowPos { x, y } => {
                self.set_window_pos(x, y);
                UiEffect::None
            }
            UiCommand::OpenSettings => UiEffect::OpenSettings,
            UiCommand::OpenCompare => UiEffect::OpenCompare {
                roster: self.stock_roster(),
            },
            UiCommand::OpenWave { code } => {
                let Some(selected) = wave_selection(&self.rows, &code) else {
                    return UiEffect::None;
                };
                UiEffect::OpenWave {
                    selected,
                    roster: self.stock_roster(),
                }
            }
        }
    }

    fn stock_roster(&self) -> Vec<StockRef> {
        let mut roster: Vec<StockRef> = Vec::new();
        for row in self.rows.iter() {
            if !roster.iter().any(|item| item.code == row.code) {
                roster.push(stock_ref_from_row(row));
            }
        }
        roster
    }

    /// 渲染线程每帧调用：消费最新值 + 热重载 + 轮播收敛，产出渲染快照。
    pub fn tick(&mut self) -> UiFrame {
        if self.last_poll.elapsed() >= Duration::from_millis(500) {
            self.last_poll = Instant::now();
            if let Some(mut fresh) = self
                .config_seen
                .changed::<AppConfig>(&config::config_path())
            {
                fresh.sanitize();
                self.app_cfg = Arc::new(fresh);
                *self.cfg.settings.lock().unwrap() = self.app_cfg.clone();
                #[cfg(windows)]
                taskbar::configure(&self.app_cfg);
                self.render_version = self.render_version.wrapping_add(1);
            }
            if let Some(list) = self.watch_seen.changed::<Vec<String>>(&watchlist_path()) {
                if list != self.watchlist {
                    self.watchlist = list;
                    self.commit_watchlist();
                    self.render_version = self.render_version.wrapping_add(1);
                }
            }
        }
        self.drain();
        self.advance_main_page();

        // 行情条右键「显示主界面」：取消隐藏并聚焦（由窗口层执行 Show→Focus）
        let show_main = consume_show_main_request();
        if show_main {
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

        UiFrame {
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

    /// 只读快照：窗口初始化时取当前状态，不推进任何业务。
    pub fn frame(&self) -> UiFrame {
        UiFrame {
            app_cfg: Arc::clone(&self.app_cfg),
            rows: Arc::clone(&self.rows),
            breadth: self.breadth,
            has_seal: self.has_seal,
            main_page: self.main_page,
            show_main: false,
            hide_pending: false,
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
        let mut dirty = self
            .last_render
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        // 一次取走各类最新值：行情/涨跌家数/暗盘各自覆盖未消费的旧值，
        // 封单提醒则逐条取出，不随渲染快照合并而丢失。
        let (alerts, quotes, breadth, dark) = {
            let inbox = &self.cfg.inbox;
            (
                inbox.take_alerts(),
                inbox.take_quotes(),
                inbox.take_breadth(),
                inbox.take_dark(),
            )
        };
        // 同一组股票删后重加也属于新一代，拒绝旧请求迟到的结果。
        let current = self.cfg.codes.lock().unwrap().clone();
        for queued in alerts {
            // 封单事件逐条判断。自选列表的任何改动都会换一代 Arc，
            // 不能因此把其它仍在列表中的股票的提醒整批丢掉。
            if alert_is_for_current_stock(&queued, &current) {
                // 规则提醒照旧先弹；AI 解读只是追加的第二条通知（开关/冷却在 ai 模块内）。
                let (price, change_pct) = row_market(&self.rows, &queued.code);
                emit_seal_alerts(std::slice::from_ref(&queued));
                crate::ai::spawn_interpret(&self.app_cfg, &queued, price, change_pct);
            }
        }
        if let Some(batch) = quotes {
            if Arc::ptr_eq(&batch.codes, &current) {
                // 封单预警已在取数线程逐拍评估；UI 只合并展示缓存。
                self.quotes
                    .receive(&batch.codes, batch.rows, batch.at, |_| {});
                dirty = true;
            }
        }
        if let Some(next) = breadth {
            self.breadth = next;
            self.render_version = self.render_version.wrapping_add(1);
        }
        if let Some((index, old)) = dark {
            self.quotes.update_dark(index, old);
            dirty = true;
        }
        if dirty {
            let now = Instant::now();
            self.last_render = Some(now);
            let rows = self.quotes.display(
                &self.watchlist,
                now,
                self.app_cfg.refresh_secs,
                stock_core::market_session_now_default().is_open(),
            );
            if rows != *self.rows {
                self.has_seal = rows.iter().any(|r| r.seal_kind.is_some());
                self.rows = Arc::new(rows);
                self.render_version = self.render_version.wrapping_add(1);
            }
        }
    }

    fn commit_watchlist(&mut self) {
        self.quotes.retain(&self.watchlist);
        *self.cfg.codes.lock().unwrap() = Arc::new(self.watchlist.clone());
        self.last_render = None;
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

/// 只记录已成功解析的内容。首次创建、同一时刻连续保存、临时缺失都不会吞掉下一次更新。
#[derive(Default)]
struct FileState(Vec<u8>);

impl FileState {
    fn changed<T: serde::de::DeserializeOwned>(&mut self, path: &Path) -> Option<T> {
        let bytes = std::fs::read(path).ok()?;
        if bytes == self.0 {
            return None;
        }
        let value = serde_json::from_slice(&bytes).ok()?;
        self.0 = bytes;
        Some(value)
    }
}

fn sync_tracker(tracker: &mut SealAlertTracker, cfg: &AppConfig) {
    let next = cfg.seal_alert_config();
    if tracker.config().enabled != next.enabled {
        tracker.reset(None);
    }
    tracker.configure(next);
}

/// 主界面轮播分页纯函数：返回收敛后的页码与总页数。
/// 与任务栏 `converge_page` 同语义：`pages` 缩小（自选股减少 / 每页个数变大）时
/// 越界的 `page` 收敛回 `pages-1`，避免渲染空页。
/// `per_page` 已由 sanitize 收敛到 `[1,20]`，此处仍以 `.max(1)` 防御除零。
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

/// 设置窗每次增删、排序或撤销后原子保存。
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
    fn first_write_and_recovery_after_invalid_content() {
        let dir = temp_dir("retry");
        let path = dir.join("watchlist.json");
        let mut seen = FileState::default();
        let mut poll = || seen.changed::<Vec<String>>(&path);
        assert!(poll().is_none());
        save_watchlist_to(&path, &sample_watchlist()).unwrap();
        assert_eq!(poll(), Some(sample_watchlist()));
        assert!(poll().is_none());
        config::atomic_write(&path, b"[").unwrap();
        assert!(poll().is_none());
        save_watchlist_to(&path, &[]).unwrap();
        assert_eq!(poll(), Some(Vec::new()));
        let mut cfg = FileState::default();
        let p = dir.join("config.json");
        config::atomic_write(&p, br#"{"refresh_secs":9}"#).unwrap();
        assert_eq!(cfg.changed::<AppConfig>(&p).unwrap().refresh_secs, 9);
        std::fs::remove_file(&p).unwrap();
        assert!(cfg.changed::<AppConfig>(&p).is_none());
        config::atomic_write(&p, br#"{"refresh_secs":8}"#).unwrap();
        assert_eq!(cfg.changed::<AppConfig>(&p).unwrap().refresh_secs, 8);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn alert_changes_apply_without_restart() {
        let mut cfg = AppConfig {
            seal_alert_enabled: false,
            ..Default::default()
        };
        let mut tracker = SealAlertTracker::new(cfg.seal_alert_config());
        cfg.seal_alert_enabled = true;
        cfg.seal_alert_cooldown = 47;
        cfg.seal_alert_window = 65;
        sync_tracker(&mut tracker, &cfg);
        assert_eq!(tracker.config().cooldown, 47);
        assert_eq!(tracker.config().window, 65);
        let ts = stock_core::now_naive();
        let up = Some(stock_core::SealKind::Up);
        let sample = |t: &mut SealAlertTracker, kind| {
            t.update("sz000001", "测试", kind, 1000.0, 10.0, 0.0, ts)
        };
        sample(&mut tracker, up);
        assert_eq!(sample(&mut tracker, None).len(), 1);
        cfg.seal_alert_open_board = false;
        sync_tracker(&mut tracker, &cfg);
        sample(&mut tracker, up);
        assert!(sample(&mut tracker, None).is_empty());
        sample(&mut tracker, up);
        cfg.seal_alert_enabled = false;
        sync_tracker(&mut tracker, &cfg);
        cfg.seal_alert_enabled = true;
        cfg.seal_alert_open_board = true;
        sync_tracker(&mut tracker, &cfg);
        assert!(sample(&mut tracker, None).is_empty());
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

    fn menu_row(code: &str) -> Row {
        Row {
            code: code.to_string(),
            name_text: format!(" {code} "),
            price_text: String::new(),
            change_text: String::new(),
            color_hex: "",
            seal_text: String::new(),
            seal_kind: None,
            seal_volume: 0.0,
            now: 0.0,
            cum_vol: 0.0,
            dark_text: String::new(),
            dark_color: "",
        }
    }

    fn seal_event(code: &str) -> SealAlertEvent {
        SealAlertEvent {
            code: code.to_string(),
            name: code.to_string(),
            kind: stock_core::SealAlertKind::SealDecay,
            side: stock_core::SealKind::Up,
            ts: stock_core::now_naive(),
            seal_peak: 1000.0,
            seal_now: 500.0,
            decay_ratio: 0.5,
            net_outflow_amt: 5000.0,
            open_times: 0,
        }
    }

    #[test]
    fn row_market_reads_price_and_change_percent() {
        let mut rows = vec![menu_row("sh600001"), menu_row("sh600002")];
        rows[0].now = 12.34;
        rows[0].change_text = "+6.35% ".to_string();
        rows[1].change_text = "-- ".to_string();
        assert_eq!(row_market(&rows, "sh600001"), (Some(12.34), Some(6.35)));
        assert_eq!(row_market(&rows, "sh600002"), (None, None));
        assert_eq!(row_market(&rows, "sh600003"), (None, None));
    }

    #[test]
    fn wave_target_stays_with_stock_after_page_or_order_changes() {
        let before = vec![menu_row("sh600001"), menu_row("sh600002")];
        let selected = wave_selection(&before, "sh600002").unwrap();
        assert_eq!(selected.name, "sh600002");
        // 自动翻页或列表重排后，原来的行号现在可能是另一只股票。
        let after = vec![
            menu_row("sh600003"),
            menu_row("sh600001"),
            menu_row("sh600002"),
        ];
        assert_ne!(after[1].code, selected.code);
        assert_eq!(wave_selection(&after, &selected.code), Some(selected));
        assert_eq!(wave_selection(&after, "sh600999"), None);
    }

    #[test]
    fn watchlist_edit_keeps_alerts_for_other_stocks() {
        let alerts = [seal_event("sh600001"), seal_event("sh600002")];
        let before = Arc::new(vec!["sh600001".to_string(), "sh600002".to_string()]);
        let after = Arc::new(vec!["sh600002".to_string(), "sh600003".to_string()]);
        assert!(!Arc::ptr_eq(&before, &after));
        let kept: Vec<_> = alerts
            .iter()
            .filter(|event| alert_is_for_current_stock(event, &after))
            .map(|event| event.code.as_str())
            .collect();
        assert_eq!(kept, vec!["sh600002"]);
    }
}
