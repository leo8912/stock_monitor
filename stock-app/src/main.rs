//! 股票监控 GUI（方案B M2：主行情窗 Slint 渲染；设置窗独立 Slint 进程）
//! + 阶段 3 收盘导出 CLI。
//!
//! ```sh
//! cargo run -p stock-app                          # 打开窗口
//! cargo run -p stock-app -- --once                # 只取一次数据，命令行打印后退出
//! cargo run -p stock-app -- --stats               # 打印暗盘 3/5 日统计（无界面）
//! cargo run -p stock-app -- --codes 600519,hk00700
//! cargo run -p stock-app -- --export-stats        # 产物 B：暗盘统计 xlsx（3 Sheet 无样式）
//! cargo run -p stock-app -- --export-csv          # 产物 C：暗盘全市场 CSV（utf-8-sig）
//! cargo run -p stock-app -- --export-history      # 产物 A：日线 + MA 最小可用集 xlsx
//! cargo run -p stock-app -- --push-dry-run        # 只打印消息 / 通道 / payload（本轮不实发）
//! cargo run -p stock-app -- --trigger-export      # 手动触发全部任务（不置位、不启线程）
//! ```
//!
//! 设计要点（原型阶段）：
//! - 取数与渲染分离：后台线程用 tokio 拉数据，界面线程只消费通道消息
//! - 数据/计算全部来自 `easyquotation` + `stock-core`，不依赖 Python
//! - 中文字体从系统加载（Slint 默认字体不含 CJK；STOCK_APP_FONT 接线留 M3/M4）
//! - 阶段 3：所有组表 / 状态机 / 消息 / payload 纯逻辑下沉 `stock-core`，
//!   `stock-app` 只做参数解析、IO 与网络薄壳（H6：不命名 chrono/rusqlite 类型）

mod app;
mod config;
mod export_jobs;
mod main_window_slint;
mod model;
mod quant_jobs;
mod render;
mod settings_logic;
mod settings_slint;
mod wave_slint;
mod compare_slint;
#[cfg(windows)]
mod taskbar;
mod taskbar_data;
#[cfg(windows)]
mod taskbar_slint;
#[cfg(windows)]
mod win32;
mod window;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::StockApp;

/// Q-F：`--help` 明写「本轮不实发」。
const HELP_TEXT: &str = "\
用法: stock-app [动作] [选项]

动作（默认 Gui，最后一个动作生效）：
  (无)                 打开 GUI 主窗口
  --once               取一次行情并打印后退出
  --stats              打印暗盘 3/5 日统计
  --export-stats       产物 B：dark_trade_stats_YYYYMMDD.xlsx（3 Sheet，无样式）
  --export-csv         产物 C：dark_trade_YYYYMMDD.csv（utf-8-sig）
  --export-history     产物 A：stock_export_YYYYMMDD.xlsx（15 列 + 概览 7 列 + 合并明细）
  --push-dry-run       只打印推送消息 / 通道 / payload 预览
  --push               保留参数名，等价 --push-dry-run
  --trigger-export     手动触发全部导出任务（不置位、不启动后台线程）
  --quant-scan         阶段 4：固定日线扫描，打印信号序列（确定性 JSON）
  --quant-dry-run      阶段 4：量化闭环 dry-run（防抖 + 合并 + payload 预览）
  --quant-parity-emit  阶段 4：重新发射 parity 的 Rust 产物
  --quant-log          阶段 4：显式触发 quant_alerts_log 内存库回读验证（默认关闭）
  --settings-ui        打开 Slint 设置窗（独立进程；修改自动保存、立即生效）
  --help / -h          显示本帮助

选项：
  --codes 600519,hk00700   自选股代码（逗号分隔）
  --days N                 产物 C 历史交易日数（默认 5）
  --output DIR             覆盖导出目录（默认 AppConfig.export_dir / analysis_reports）

重要：本轮推送为 dry-run，**本轮不实发**；不发起任何 HTTP 请求、不读取或落盘任何凭据。
阶段 4 量化闭环同样**零外发**：零 HTTP、零凭据、不启后台线程、不写 Python 侧生产库；
闭环终点是确定性文本 / JSON，`--quant-log` 默认关闭、仅显式触发且只写 Rust 侧内存库。
";

/// CLI 动作（阶段 3 / S3-06）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliAction {
    Gui,
    Once,
    Stats,
    ExportStats,
    ExportCsv,
    ExportHistory,
    PushDryRun,
    TriggerExport,
    Help,
    // ── 阶段 4 追加 4 变体（既有 9 变体顺序一行不改，S4-07）──
    QuantScan,
    QuantDryRun,
    QuantParityEmit,
    QuantLog,
    // ── 方案B M1：独立 Slint 设置窗进程（docs/SLINT_MIGRATION_PLAN.md §3b）──
    SettingsUi,
}

/// CLI 参数（阶段 3 / S3-06）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliArgs {
    pub action: CliAction,
    pub codes: Option<Vec<String>>,
    pub days: usize,
    pub output: Option<String>,
    /// `--push` 保留参数名，映射为 dry-run
    pub push: bool,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            action: CliAction::Gui,
            codes: None,
            days: 5,
            output: None,
            push: false,
        }
    }
}

/// ★ 纯函数：参数解析与分派，**可离线单测**（不读 env、不联网、不落盘、不读时钟）。
/// 默认 `Gui`；`--help` / `-h` → `Help`；`--push` / `--push-dry-run` 都映射
/// [`CliAction::PushDryRun`]（Q-F）。未知参数忽略，保持与旧版一致。
pub fn parse_cli(args: &[String]) -> CliArgs {
    let mut out = CliArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                out.action = CliAction::Help;
                return out;
            }
            "--once" => out.action = CliAction::Once,
            "--stats" => out.action = CliAction::Stats,
            "--export-stats" => out.action = CliAction::ExportStats,
            "--export-csv" => out.action = CliAction::ExportCsv,
            "--export-history" => out.action = CliAction::ExportHistory,
            "--push-dry-run" => out.action = CliAction::PushDryRun,
            "--push" => {
                out.action = CliAction::PushDryRun;
                out.push = true;
            }
            "--trigger-export" => out.action = CliAction::TriggerExport,
            // ── 阶段 4 追加 4 分支（既有分支一行不改）──
            "--quant-scan" => out.action = CliAction::QuantScan,
            "--quant-dry-run" => out.action = CliAction::QuantDryRun,
            "--quant-parity-emit" => out.action = CliAction::QuantParityEmit,
            "--quant-log" => out.action = CliAction::QuantLog,
            "--settings-ui" => out.action = CliAction::SettingsUi,
            "--codes" => {
                if let Some(raw) = args.get(i + 1) {
                    out.codes = Some(
                        raw.split(',')
                            .filter_map(model::normalize_code)
                            .collect::<Vec<String>>(),
                    );
                    i += 1;
                }
            }
            "--days" => {
                if let Some(raw) = args.get(i + 1) {
                    out.days = raw.parse::<usize>().unwrap_or(5);
                    i += 1;
                }
            }
            "--output" => {
                if let Some(raw) = args.get(i + 1) {
                    out.output = Some(raw.clone());
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// trace.log 跨进程互斥：父子进程各有自己的 LOG_LOCK，进程内锁挡不住
/// 两个进程的行交错；这里再用一个命名互斥把「整行写入」串行化。
#[cfg(windows)]
struct TraceLock {
    handle: isize,
}

#[cfg(windows)]
impl TraceLock {
    fn acquire() -> Self {
        let name: Vec<u16> = "Local\\stock-app-trace-lock-v1\0".encode_utf16().collect();
        let handle = unsafe { win32::CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle == 0 {
            return Self { handle: 0 };
        }
        // 2026-12-15 性能整改：原 INFINITE 等待可让托盘/UI 线程无限阻塞。
        // 超时 100ms 后降级为无锁写入（宁可偶发行交错，绝不卡死 GUI）。
        unsafe { win32::WaitForSingleObject(handle, 100) };
        Self { handle }
    }
}

#[cfg(windows)]
impl Drop for TraceLock {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                win32::ReleaseMutex(self.handle);
                win32::CloseHandle(self.handle);
            }
        }
    }
}

#[cfg(not(windows))]
struct TraceLock;
#[cfg(not(windows))]
impl TraceLock {
    fn acquire() -> Self { Self }
}

/// 诊断日志（追加写 exe 同目录 trace.log）：定位「点设置就退出」的真实退出路径。
/// 每条带毫秒时间戳与线程 id；写失败静默。
pub(crate) fn trace_log(line: &str) {
    // 2026-12-15 性能整改：调用方只做非阻塞 try_send，写盘交给后台常驻线程。
    // 原实现每次 current_exe + open + 进程锁 + 跨进程锁 INFINITE，菜单 burst
    // 期间在 UI 线程同步磁盘 IO；现在 UI 线程零磁盘 IO、零等待。
    static LOG_TX: std::sync::OnceLock<std::sync::mpsc::SyncSender<String>> =
        std::sync::OnceLock::new();
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let record = format!(
        "{ms} pid={} {:?} {line}\n",
        std::process::id(),
        std::thread::current().id()
    );
    let tx = LOG_TX.get_or_init(|| {
        // 有界队列（2048）：满时 try_send 直接丢弃，绝不阻塞 UI 线程。
        let (tx, rx) = std::sync::mpsc::sync_channel::<String>(2048);
        let path = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("trace.log")))
            .unwrap_or_else(|| std::env::temp_dir().join("stock-app-trace.log"));
        std::thread::Builder::new()
            .name("trace-writer".into())
            .spawn(move || {
                use std::io::Write as _;
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok();
                while let Ok(record) = rx.recv() {
                    if let Some(f) = f.as_mut() {
                        let _trace_lock = TraceLock::acquire();
                        let _ = f.write_all(record.as_bytes());
                    }
                }
            })
            .ok();
        tx
    });
    let _ = tx.try_send(record);
}

/// GUI panic 落盘：exe 同目录 crash.log（取不到路径时回落 %TEMP%）。
/// 追加写、带位置与强制回溯；写失败静默（不影响原 panic 流程）。
fn install_panic_logger() {
    std::panic::set_hook(Box::new(|info| {
        let mut msg = format!(
            "[panic] {info}\n  at: {}\n",
            info.location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "unknown".to_string()),
        );
        msg.push_str(&format!(
            "  backtrace:\n{}\n\n",
            std::backtrace::Backtrace::force_capture()
        ));
        let path = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("crash.log")))
            .unwrap_or_else(|| std::env::temp_dir().join("stock-app-crash.log"));
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{msg}");
        }
    }));
}

fn runtime() -> Result<tokio::runtime::Runtime, Box<dyn std::error::Error>> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?)
}

fn resolve_codes(cli: &CliArgs) -> Vec<String> {
    cli.codes.clone().unwrap_or_else(app::load_watchlist)
}

/// 当前 exe 路径（设置窗独立进程 / 子进程调用用；解析失败回落空串）
pub fn current_exe_path() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// lbh 2026-11-30：桌面主窗口不显示任务栏按钮。
/// Slint/winit 同样没有「跳过任务栏」开关，等窗口创建后用 Win32 补 WS_EX_TOOLWINDOW；
/// 用进程 id 校验归属，避免误改其他进程的同名窗口。窗口重建（极少数路径）
/// 后样式可能丢失，此处只保证常规启动路径生效。
#[cfg(windows)]
fn spawn_hide_taskbar_button() {
    const TITLE: &str = "A股行情监控";
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0080;
    // winit 默认给主窗口加 WS_EX_APPWINDOW；不清掉的话 TOOLWINDOW 压不掉任务栏按钮。
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    // NOSIZE|NOMOVE|NOACTIVATE|FRAMECHANGED
    const SWP_FLAGS: u32 = 0x0001 | 0x0002 | 0x0010 | 0x0020;
    // 强制任务栏重算按钮：隐藏再显示（启动期一次，肉眼几乎不可见）。
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    std::thread::spawn(move || {
        use std::os::windows::ffi::OsStrExt;
        let title: Vec<u16> = std::ffi::OsStr::new(TITLE)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let my_pid = std::process::id();
        // winit 会在焦点变化等时机按自己的缓存重写窗口扩展样式，把任务栏按钮加回来；
        // 所以这里常驻轮询：发现 APPWINDOW 回来就再压掉。首次命中后隐藏/显示一次，
        // 强制任务栏立刻撤掉按钮。
        let mut first_apply_done = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(if first_apply_done {
                500
            } else {
                300
            }));
            let hwnd = unsafe { win32::FindWindowW(std::ptr::null(), title.as_ptr()) };
            if hwnd == 0 {
                continue;
            }
            let mut pid: u32 = 0;
            unsafe { win32::GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid != my_pid {
                continue;
            }
            unsafe {
                let style = win32::GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let wanted = (style & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW;
                if style != wanted || !first_apply_done {
                    win32::SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
                    win32::SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_FLAGS);
                    if !first_apply_done {
                        win32::ShowWindow(hwnd, SW_HIDE);
                        win32::ShowWindow(hwnd, SW_SHOW);
                        first_apply_done = true;
                    }
                }
            }
        }
    });
}

/// Q-D 覆盖优先级：CLI `--output` > `AppConfig::export_dir` > 默认 `analysis_reports`。
fn resolve_dir(cli: &CliArgs) -> PathBuf {
    match cli.output.as_deref().map(str::trim) {
        Some(s) if !s.is_empty() => PathBuf::from(s),
        _ => config::load().resolve_export_dir(),
    }
}

fn db_path() -> PathBuf {
    config::data_dir().join("stocks.db")
}

/// 取暗盘统计（名字映射已接 `StockStore`，S3-09）。
fn fetch_stats(cli: &CliArgs) -> Option<stock_core::DarkTradeStats> {
    let rt = runtime().ok()?;
    let codes = resolve_codes(cli);
    let names = model::load_name_map(&db_path());
    rt.block_on(model::fetch_dark_stats(&codes, &names))
}

// ── Windows 控制台分离（实机修复：GUI 模式不再残留后台命令行窗口）──────────
#[cfg(windows)]
mod win_console {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FreeConsole() -> i32;
        fn SetStdHandle(id: u32, handle: isize) -> i32;
    }

    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11i32 as u32
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12i32 as u32

    /// 释放系统分配给本进程的控制台窗口，并把 stdout/stderr 指向 `NUL`。
    ///
    /// 不用 `#![windows_subsystem = "windows"]`：那会让 `--help` / `--quant-*`
    /// 等 CLI 动作的 stdout 从控制台与管道中消失，破坏既有 dry-run / parity
    /// 验收链路。本函数只在 `CliAction::Gui` 分支调用，CLI 行为逐字不变。
    ///
    /// 必须重定向到 NUL：FreeConsole 后 std handles 失效，而 Rust 的
    /// `println!` / `eprintln!` 在写失败时会 panic（GUI 侧有若干日志输出），
    /// 只调 FreeConsole 会让主窗口崩溃。
    pub fn detach() {
        unsafe {
            let nul = std::fs::OpenOptions::new().write(true).open("NUL").ok();
            if let Some(f) = &nul {
                let h = f.as_raw_handle() as isize;
                SetStdHandle(STD_OUTPUT_HANDLE, h);
                SetStdHandle(STD_ERROR_HANDLE, h);
            }
            let _ = FreeConsole();
            // NUL 句柄需在进程生命周期内保持有效，故刻意不 close。
            std::mem::forget(nul);
        }
    }
}

/// 纯函数：只有 GUI 动作需要释放控制台；所有 CLI 动作保留 stdout/stderr。
/// 抽成函数让「CLI 零回退」成为可离线断言的事实。
fn should_detach_console(action: CliAction) -> bool {
    matches!(action, CliAction::Gui | CliAction::SettingsUi)
}

/// Windows 单实例：命名互斥锁（Local 命名空间，仅当前用户会话）。
/// CreateMutexW 成功但 GetLastError == ERROR_ALREADY_EXISTS 表示已有 GUI 实例。
/// Guard 生命周期覆盖整次 GUI 运行；CLI 分支完全不进入这段代码。
#[cfg(windows)]
mod single_instance {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            attributes: *mut c_void,
            initial_owner: i32,
            name: *const u16,
        ) -> *mut c_void;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const MUTEX_NAME: &str = r"Local\stock-app-single-instance-v1";

    pub(crate) fn wide_name() -> Vec<u16> {
        std::ffi::OsStr::new(MUTEX_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub struct Guard(*mut c_void);

    impl Guard {
        pub fn acquire() -> Option<Self> {
            let name = wide_name();
            unsafe {
                let handle = CreateMutexW(std::ptr::null_mut(), 1, name.as_ptr());
                if handle.is_null() {
                    return None;
                }
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    // 我们刚创建的句柄也要释放，不能泄漏；已有实例继续运行。
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self(handle))
            }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// 设置窗单实例：与 GUI 主实例的互斥分开命名，允许设置窗独立存在但禁止重复开。
#[cfg(windows)]
mod settings_instance {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(
            attrs: *const c_void,
            initial_owner: i32,
            name: *const u16,
        ) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn ReleaseMutex(handle: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const MUTEX_NAME: &str = r"Local\stock-app-settings-ui-v1";
    const WAIT_OBJECT_0: u32 = 0;

    pub struct Guard {
        handle: *mut c_void,
        acquired: bool,
    }

    impl Guard {
        pub fn acquire() -> Self {
            let name: Vec<u16> = std::ffi::OsStr::new(MUTEX_NAME)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
                if handle.is_null() {
                    return Self { handle: std::ptr::null_mut(), acquired: true };
                }
                let acquired = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
                Self { handle, acquired }
            }
        }

        pub fn acquired(&self) -> bool {
            self.acquired
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                if self.acquired {
                    let _ = ReleaseMutex(self.handle);
                }
                if !self.handle.is_null() {
                    let _ = CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod settings_instance {
    pub struct Guard;
    impl Guard {
        pub fn acquire() -> Self { Self }
        pub fn acquired(&self) -> bool { true }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = parse_cli(&args);

    // 实机修复：GUI 模式立即释放系统分配的控制台窗口，避免「命令行界面
    // 一直在后台」。CLI 动作（--help / --quant-* / 导出）保留控制台，零回退。
    #[cfg(windows)]
    if should_detach_console(cli.action) {
        win_console::detach();
    }

    // 绿色版：启动时先把旧版 %LOCALAPPDATA%\stock-app 的数据文件迁移到 exe 旁 data\，
    // 再做任何读取（holidays.json / config.json / watchlist.json / *.db 都走 data_dir()）。
    // 只复制缺失文件、保留旧文件不删；之后运行期不再向系统目录写任何文件。
    config::migrate_legacy_data();

    // 阶段 2：所有路径（--stats / --once / GUI / 导出）统一注入进程级默认节假日源。
    // 读的是新文件 holidays.json（不是 config.json）；config::load() 位置不动。
    // 未注入 / 文件缺失 / 损坏 → 默认空表，行为与改动前逐字一致（只跳周末）。
    let holidays_json = config::load_holidays_text();
    let calendar = stock_core::HolidayCalendar::from_json(&holidays_json);
    let _ = stock_core::set_default_holiday_calendar(calendar);

    match cli.action {
        CliAction::Help => {
            print!("{HELP_TEXT}");
            println!("版本: {}（本地构建，未发布）", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        CliAction::Once | CliAction::Stats => {
            let codes = resolve_codes(&cli);
            if codes.is_empty() {
                eprintln!("自选股为空");
                return Ok(());
            }
            if cli.action == CliAction::Stats {
                run_stats(&codes)
            } else {
                run_once(&codes)
            }
        }
        CliAction::ExportStats => run_export_stats(&cli),
        CliAction::ExportCsv => run_export_csv(&cli),
        CliAction::ExportHistory => run_export_history(&cli),
        CliAction::PushDryRun => run_push_dry_run(&cli),
        CliAction::TriggerExport => run_trigger_export(&cli),
        // ── 阶段 4 追加 4 分派（既有分支一行不改）──
        CliAction::QuantScan => run_quant_scan(&cli),
        CliAction::QuantDryRun => run_quant_dry_run(&cli),
        CliAction::QuantParityEmit => run_quant_parity_emit(&cli),
        CliAction::QuantLog => run_quant_log(&cli),
        // 方案B M1：独立 Slint 设置窗进程，阻塞到窗口关闭；不进单实例 Guard。
        CliAction::SettingsUi => {
            // 设置窗防重复：命名互斥已被占用时只激活原窗口，不再开第二个。
            let guard = settings_instance::Guard::acquire();
            if !guard.acquired() {
                let _ = taskbar::activate_existing_settings_window();
                return Ok(());
            }
            // 设置子进程同样释放了控制台，panic 必须落盘，否则 Silent exit 无从排查。
            install_panic_logger();
            settings_slint::run()
        }
        CliAction::Gui => {
            // GUI 控制台已释放，panic 信息会写进 NUL 无人可见；
            // 这里把 panic 落盘到 exe 同目录 crash.log，供实机排查（点设置即退这类）。
            install_panic_logger();
            // 单实例锁：仅 GUI 模式；CLI（--help / --once / --stats / 导出）不受影响。
            #[cfg(windows)]
            let _single_instance = match single_instance::Guard::acquire() {
                Some(guard) => guard,
                None => {
                    eprintln!("已有实例正在运行，本次启动退出");
                    return Ok(());
                }
            };

            // 空自选股是合法状态（GUI 不退出）：可以在设置页里再添加。
            let codes = resolve_codes(&cli);
            let app_cfg = config::load();

            #[cfg(windows)]
            spawn_hide_taskbar_button();
            // StockApp 实例先绑定到 Arc：主窗渲染线程与行情条渲染线程共享
            // （通道消费权归主窗 tick()，行情条只读快照，见 BarSnapshot）。
            let app = Arc::new(Mutex::new(StockApp::new(codes, app_cfg)));
            // 方案B M3：任务栏行情条（STOCK_APP_TASKBAR=0 关闭）。
            // 必须与主窗共用同一个 Slint 事件循环：第二个 ui.run() 会报
            // `EventLoop can't be recreated`，窗口根本不会创建。
            #[cfg(windows)]
            let taskbar_handle = if taskbar::enabled() {
                match taskbar_slint::setup(Arc::clone(&app)) {
                    Ok(h) => Some(h),
                    Err(e) => {
                        trace_log(&format!("taskbar_slint setup failed: {e}"));
                        // 托盘行情轮播降级：任务栏行情条起不来时，用托盘 tip 兜底显示行情，
                        // 对齐 Python 真源 system_tray.TrayQuotePanel 的降级语义。
                        taskbar::enable_tray_quote_fallback();
                        let feed_app = Arc::clone(&app);
                        std::thread::spawn(move || loop {
                            let text = match feed_app.lock() {
                                Ok(g) => {
                                    let snap = g.bar_snapshot();
                                    let per = crate::taskbar_data::per_page().max(1);
                                    snap.rows
                                        .iter()
                                        .take(per)
                                        .map(crate::taskbar_data::BarRow::from)
                                        .map(|r| format!("{} {} {}", r.name.trim(), r.price, r.change))
                                        .collect::<Vec<_>>()
                                        .join("  ")
                                }
                                Err(_) => String::new(),
                            };
                            taskbar::set_tray_quote_text(text);
                            std::thread::sleep(std::time::Duration::from_secs(2));
                        });
                        None
                    }
                }
            } else {
                None
            };
            // 方案B M2：主行情窗由 Slint 渲染（main_window_slint::run），
            // 业务逻辑（热重载/轮播/托盘联动/尺寸同步）仍在 StockApp::tick()。
            let result = main_window_slint::run(Arc::clone(&app));
            #[cfg(windows)]
            drop(taskbar_handle);
            match &result {
                Ok(()) => trace_log("main_window_slint exited: ok=true"),
                Err(e) => trace_log(&format!("main_window_slint exited with error: {e}")),
            }
            result?;
            Ok(())
        }
    }
}

/// 无界面取数（验证数据链路 / CI 冒烟）
fn run_once(codes: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let rt = runtime()?;

    let (dark, dark_date) = rt.block_on(model::fetch_dark_index());
    let snapshot = rt.block_on(model::fetch(codes, &dark));

    // 与主窗口一致的列：名称 / 价格 / 涨跌幅 / (封单) / 暗盘流
    let header = if snapshot.has_seal {
        format!(
            "{:<12}{:>10}{:>10}{:>10}{:>12}",
            "名称", "价格", "涨跌幅", "封单", "暗盘流"
        )
    } else {
        format!(
            "{:<12}{:>10}{:>10}{:>12}",
            "名称", "价格", "涨跌幅", "暗盘流"
        )
    };
    println!("{header}");
    for row in &snapshot.rows {
        let name = row.name_text.trim();
        if snapshot.has_seal {
            println!(
                "{:<12}{:>10}{:>10}{:>10}{:>12}",
                name,
                row.price_text,
                row.change_text,
                row.seal_text.trim(),
                row.dark_text.trim()
            );
        } else {
            println!(
                "{:<12}{:>10}{:>10}{:>12}",
                name,
                row.price_text,
                row.change_text,
                row.dark_text.trim()
            );
        }
    }
    let b = snapshot.breadth;
    println!(
        "\n{} 只 · 耗时 {} ms · 暗盘日期 {} · 暗盘 {} 条",
        snapshot.rows.len(),
        snapshot.elapsed_ms,
        dark_date.as_deref().unwrap_or("未取到"),
        dark.len()
    );
    if b.total > 0 {
        println!(
            "涨跌家数：上涨 {} / 平盘 {} / 下跌 {} / 总计 {}",
            b.up, b.flat, b.down, b.total
        );
    }
    for e in &snapshot.errors {
        eprintln!("[错误] {e}");
    }
    if snapshot.rows.is_empty() {
        return Err("没有取到任何行情".into());
    }
    Ok(())
}

/// 暗盘 3/5 日统计（CLI）：消费 `stock_core::compute_dark_trade_stats`。
/// 阶段 3 / S3-09：空 `names` 换成 `model::load_name_map(...)`。
fn run_stats(codes: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let rt = runtime()?;

    let names = model::load_name_map(&db_path());
    let Some(stats) = rt.block_on(model::fetch_dark_stats(codes, &names)) else {
        println!("暗盘数据暂不可用（非交易日 / 接口限流 / 当天数据尚未生成）");
        return Ok(());
    };

    let m = &stats.market_summary;
    println!("暗盘统计 · 最近交易日 {}", stats.date);
    println!(
        "全市场: 近3日净流入为正 {} 只 · 近5日净流入>3天 {} 只 · 累计净流入 {:.1} 万元",
        m.inflow_3day_count, m.inflow_5day_gt3_count, m.total_inflow_wan
    );
    println!(
        "{:<12}{:<12}{:>14}{:>12}{:>14}",
        "代码", "名称", "近3日(万)", "5日正天数", "累计(万)"
    );
    for d in &stats.watchlist_details {
        println!(
            "{:<12}{:<12}{:>14.1}{:>12}{:>14.1}",
            d.code, d.name, d.inflow_3day_wan, d.inflow_5day_count, d.total_inflow_wan
        );
    }
    Ok(())
}

/// 产物 B：暗盘统计 xlsx（3 Sheet、无样式）。
fn run_export_stats(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let Some(stats) = fetch_stats(cli) else {
        println!("暗盘数据暂不可用，跳过产物 B 导出");
        return Ok(());
    };
    match export_jobs::write_stats_file(&resolve_dir(cli), &stats)? {
        Some(path) => println!("产物 B 已写出：{path}"),
        None => println!("无符合条件的自选股（3日净流入>0且5日流入天数>3），跳过产物 B 导出"),
    }
    Ok(())
}

/// 产物 C：暗盘全市场 CSV（utf-8-sig）。
fn run_export_csv(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    match export_jobs::write_csv_file(&resolve_dir(cli), cli.days)? {
        Some(path) => println!("产物 C 已写出：{path}（utf-8-sig）"),
        None => println!("暗盘数据暂不可用 / 无可用交易日，跳过产物 C 导出"),
    }
    Ok(())
}

/// 产物 A：日线 + MA 最小可用集 xlsx。
fn run_export_history(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    match export_jobs::write_history_file(&resolve_dir(cli), &resolve_codes(cli))? {
        Some(path) => println!("产物 A 已写出：{path}"),
        None => println!("无自选股 / 日线数据暂不可用，跳过产物 A 导出"),
    }
    Ok(())
}

/// Q-F：只打印消息 / 通道 / payload 预览，**绝不发起任何 HTTP 请求**。
fn run_push_dry_run(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let message = match fetch_stats(cli) {
        Some(ref stats) => stock_core::format_dark_stats_message(stats),
        None => "（暗盘数据暂不可用，仅演示 dry-run 通道与 payload 构造）".to_string(),
    };
    let cfg = config::load();
    // H4：本轮不读取任何凭据值，has_* 恒 false
    let push_cfg = stock_core::PushConfig {
        push_enabled: cfg.push_enabled,
        push_mode: cfg.push_mode.clone(),
        has_app_credentials: false,
        has_webhook: false,
    };
    let channel = stock_core::select_channel(&push_cfg);
    let payload = stock_core::build_payload(channel, stock_core::PUSH_TITLE, &message, "");

    println!("=== 推送 dry-run（本轮不实发）===");
    if cli.push {
        println!("（--push 保留参数名，本轮按 dry-run 处理，不实发）");
    }
    println!("通道：{channel:?}");
    println!("消息：\n{message}");
    match payload {
        Some(p) => println!("payload 预览：\n{}", serde_json::to_string_pretty(&p)?),
        None => println!("payload：未构造（push_enabled=false 或无可发通道；零外发）"),
    }
    println!("本轮不实发：未发起任何 HTTP 请求、未读取任何凭据。");
    Ok(())
}

/// S3-07：`--trigger-export` 手动触发全部任务链（不置位、不启动后台常驻线程）。
/// Q-E：用 `TaskOutcome` 区分文件产出与推送构造，`summarize_outcomes` 不复刻真源误报。
fn run_trigger_export(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let mut state = stock_core::CloseExportState::new();
    // Q-C：默认空 holidays，与真源一致（只跳周末），不启用 holidays.json
    let holidays = stock_core::HolidayCalendar::empty();
    let decision = stock_core::should_export_now(&state, holidays.as_set(), false, true);
    let mark_exported = match decision {
        stock_core::ExportDecision::Run { mark_exported } => mark_exported,
        stock_core::ExportDecision::Skip(reason) => {
            println!("跳过手动导出：{reason:?}");
            return Ok(());
        }
    };
    if !state.try_begin() {
        println!("导出任务正在执行中，跳过");
        return Ok(());
    }

    let mut files: Vec<String> = Vec::new();
    let mut outcomes: Vec<stock_core::TaskOutcome> = Vec::new();

    // ① 产物 B（与推送共用同一次统计取数，避免重复联网）
    let stats = fetch_stats(cli);
    match &stats {
        Some(s) => match export_jobs::write_stats_file(&resolve_dir(cli), s) {
            Ok(Some(path)) => {
                files.push(path);
                outcomes.push(stock_core::TaskOutcome::FileProduced);
            }
            Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
            Err(e) => {
                eprintln!("[WARN] 产物 B 导出失败：{e}");
                outcomes.push(stock_core::TaskOutcome::Failed);
            }
        },
        None => outcomes.push(stock_core::TaskOutcome::Failed),
    }
    // ② 产物 C
    match export_jobs::write_csv_file(&resolve_dir(cli), cli.days) {
        Ok(Some(path)) => {
            files.push(path);
            outcomes.push(stock_core::TaskOutcome::FileProduced);
        }
        Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
        Err(e) => {
            eprintln!("[WARN] 产物 C 导出失败：{e}");
            outcomes.push(stock_core::TaskOutcome::Failed);
        }
    }
    // ③ 产物 A
    match export_jobs::write_history_file(&resolve_dir(cli), &resolve_codes(cli)) {
        Ok(Some(path)) => {
            files.push(path);
            outcomes.push(stock_core::TaskOutcome::FileProduced);
        }
        Ok(None) => outcomes.push(stock_core::TaskOutcome::Failed),
        Err(e) => {
            eprintln!("[WARN] 产物 A 导出失败：{e}");
            outcomes.push(stock_core::TaskOutcome::Failed);
        }
    }
    // ④ 推送：只构造消息与 payload，不发送（H4 / Q-F）
    let message = stats
        .as_ref()
        .map(stock_core::format_dark_stats_message)
        .unwrap_or_default();
    let cfg = config::load();
    let push_cfg = stock_core::PushConfig {
        push_enabled: cfg.push_enabled,
        push_mode: cfg.push_mode.clone(),
        has_app_credentials: false,
        has_webhook: false,
    };
    let channel = stock_core::select_channel(&push_cfg);
    let _payload = stock_core::build_payload(channel, stock_core::PUSH_TITLE, &message, "");
    outcomes.push(stock_core::TaskOutcome::ConstructedOnly);

    let summary = stock_core::summarize_outcomes(files, &outcomes);
    // 手动触发 mark_exported=false → 不置位；用既有 `today_cn()` 注入日期，
    // stock-app 不命名任何 chrono 类型（H6）。
    let marked = state.mark_exported(stock_core::today_cn(), summary.files.len(), mark_exported);
    state.end();

    println!("=== 手动触发结果（不置位、不启动后台线程）===");
    println!("产出文件 {} 个：", summary.files.len());
    for f in &summary.files {
        println!("  - {f}");
    }
    println!(
        "推送：{}",
        if summary.push_constructed {
            "已构造，未发送"
        } else {
            "未构造"
        }
    );
    if !summary.failure_message.is_empty() {
        println!("说明：{}", summary.failure_message);
    }
    println!(
        "当日防重标记：{}（手动触发不置位）",
        if marked { "已置位" } else { "未置位" }
    );
    Ok(())
}

// ── 阶段 4：4 个 CLI 动作分派（S4-07 / T04；全零外发、全部输入注入）──────────

/// 真源 fixture 路径（Q-A：`pos_desc` 固定串只在真源侧定义一次，Rust 侧读同一份）。
fn stage4_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("out")
        .join("stage4_golden")
        .join("fixture.json")
}

/// Q-A：`desc` 为**注入输入**，Rust 侧透传不加工；优先读 golden 脚本写出的同一串。
/// fixture 缺失时回退到普通占位串（**非 emoji 基准**，保证 CLI 独立可跑、输出确定）。
fn quant_pos_desc() -> String {
    const FALLBACK: &str = "布林位置(注入占位，非基准)";
    let Ok(text) = std::fs::read_to_string(stage4_fixture_path()) else {
        return FALLBACK.to_string();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return FALLBACK.to_string();
    };
    value
        .get("pos_desc")
        .and_then(|v| v.as_str())
        .unwrap_or(FALLBACK)
        .to_string()
}

/// 固定日线 fixture：60 根平台 11.0 + 两个唯一极值点（与 gen 脚本对称，无 np.random）。
fn fixed_quant_bars() -> (Vec<easyquotation::KlineBar>, Vec<f64>) {
    let n = 60usize;
    let mut closes = vec![11.0f64; n];
    let mut hist = vec![0.0f64; n];
    closes[25] = 10.0;
    hist[25] = -0.5;
    closes[55] = 9.5;
    hist[55] = -0.3;
    let bars = closes
        .iter()
        .enumerate()
        .map(|(i, &c)| easyquotation::KlineBar {
            date: format!("bar-{i:04}"),
            open: c,
            close: c,
            high: c + 0.1,
            low: c - 0.1,
            volume: 1000.0,
            extra: Vec::new(),
        })
        .collect();
    (bars, hist)
}

fn quant_debounce_config() -> stock_core::DebounceConfig {
    stock_core::DebounceConfig {
        cooldown_seconds: stock_core::DEFAULT_COOLDOWN_SECONDS,
        score_threshold: stock_core::DEFAULT_SCORE_THRESHOLD,
        min_push_score: stock_core::DEFAULT_MIN_PUSH_SCORE,
    }
}

fn quant_report_config() -> stock_core::ReportConfig {
    stock_core::ReportConfig {
        report_times: stock_core::DEFAULT_DAILY_REPORT_TIMES
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        window_minutes: stock_core::DEFAULT_REPORT_WINDOW_MINUTES,
    }
}

fn quant_pipeline_input() -> stock_core::PipelineInput {
    let (bars, hist) = fixed_quant_bars();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let audit = stock_core::AuditInfo {
        label: "🟢 优质 ROE稳定".to_string(),
        reasons: Vec::new(),
        score_offset: 0.0,
    };
    let merge_items = vec![
        stock_core::MergeSignalItem {
            sig_name: stock_core::SIGNAL_MACD_BOTTOM.to_string(),
            score: 3,
            is_confluence: false,
            is_priority: false,
            p_info: stock_core::QuantPriceInfo {
                price: 1800.5,
                pct: 1.2,
            },
            audit: audit.clone(),
        },
        stock_core::MergeSignalItem {
            sig_name: stock_core::SIGNAL_OBV_ACCUM.to_string(),
            score: 2,
            is_confluence: false,
            is_priority: false,
            p_info: stock_core::QuantPriceInfo {
                price: 1800.5,
                pct: 1.2,
            },
            audit,
        },
    ];
    stock_core::PipelineInput {
        symbol: "sh600519".to_string(),
        stock_name: "贵州茅台".to_string(),
        closes,
        volumes,
        macd_hist: hist,
        pos_desc: quant_pos_desc(),
        now_epoch: 1000.0,
        now_cn: "2026-11-06 11:35:00".to_string(),
        prior_states: Vec::new(),
        cache_data: serde_json::json!({}),
        merge_items,
        history_list: None,
        last_report_marker: None,
    }
}

/// `--quant-scan`：固定日线扫描，打印信号序列（确定性 JSON，零联网）。
fn run_quant_scan(_cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let (bars, hist) = fixed_quant_bars();
    let scan = stock_core::scan_daily_snapshot("sh600519", &bars, &hist, &quant_pos_desc());
    println!("=== 阶段 4 固定日线扫描（零联网 / 确定性 JSON）===");
    println!("{}", serde_json::to_string_pretty(&scan)?);
    Ok(())
}

/// `--quant-dry-run`：防抖 + 合并 + payload 预览，闭环终点为确定性 JSON。
/// 零 HTTP / 零凭据 / 不启后台线程 / 不写 Python 侧生产库。
fn run_quant_dry_run(_cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let output = stock_core::run_quant_pipeline(
        &quant_pipeline_input(),
        &quant_debounce_config(),
        &quant_report_config(),
        stock_core::SIGNAL_CACHE_EXPIRY_SECONDS,
    );
    println!("=== 阶段 4 量化闭环 dry-run（零外发）===");
    println!("{}", serde_json::to_string_pretty(&output)?);
    println!(
        "emitted={}（未发起任何 HTTP 请求、未读取任何凭据、未启动后台线程）",
        output.dry_run.emitted
    );
    Ok(())
}

/// `--quant-parity-emit`：供 parity 脚本重新发射 Rust 产物（只写 Rust 侧 out/）。
fn run_quant_parity_emit(_cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("out")
        .join("stage4_rust");
    let path = stock_core::emit_parity_artifact(&out_dir)?;
    println!("阶段 4 parity Rust 产物已发射：{}", path.display());
    Ok(())
}

/// `--quant-log`：Q-C **默认关闭**，仅本动作显式触发；只写 Rust 侧内存库，
/// 回读 9 字段 / 2 索引 / 可回读，不写 Python 侧生产库、不与真源对拍数值。
fn run_quant_log(_cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let store = stock_core::StockStore::open_in_memory()?;
    let before = stock_core::quant_alerts_log_integrity(store.connection())?;
    let record = stock_core::QuantAlertRecord {
        symbol: "sh600519".to_string(),
        name: Some("贵州茅台".to_string()),
        signal_type: stock_core::SIGNAL_MACD_BOTTOM.to_string(),
        timeframe: stock_core::DAILY_TF.to_string(),
        status: "dry-run".to_string(),
        price: Some(1800.5),
        win_rate: Some(0.62),
    };
    let id = stock_core::insert_quant_alert(store.connection(), &record)?;
    let after = stock_core::quant_alerts_log_integrity(store.connection())?;
    println!("=== 阶段 4 quant_alerts_log 落库（仅 --quant-log / 内存库）===");
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "table": stock_core::QUANT_ALERTS_LOG_TABLE,
            "inserted_id": id,
            "column_count": after.column_count,
            "column_names": after.column_names,
            "index_names": after.index_names,
            "row_count_before": before.row_count,
            "row_count_after": after.row_count,
            "default_disabled": true,
            "parity_baseline": "新增能力，无可对拍基准（F2 真源空表）"
        }))?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> String {
        s.to_string()
    }

    #[test]
    fn gui_initial_size_caps_height() {
        // 方案B M2：初始尺寸改由 main_window_slint::run 设置，
        // 这里验证其依赖的封顶语义（列表很长时高度封顶 720）。
        let (_w, h) = model::window_size_capped(100, false, 720.0);
        assert!(h <= 720.0, "列表很长时高度必须封顶");
        let (_w2, h2) = model::window_size_capped(2, false, 720.0);
        assert!(h2 < h, "行少时高度应更矮");
    }

    #[cfg(windows)]
    #[test]
    fn single_instance_mutex_name_is_local_and_nul_terminated() {
        let name = single_instance::wide_name();
        assert_eq!(name.last(), Some(&0));
        let text: String = name
            .iter()
            .take(name.len() - 1)
            .map(|c| char::from_u32(*c as u32).unwrap())
            .collect();
        assert!(text.starts_with("Local\\"));
        assert!(text.contains("stock-app"));
    }

    #[test]
    fn console_detach_only_for_gui_action() {
        // 第九轮实机修复：GUI 无控制台，但所有 CLI 动作必须保留 stdout。
        assert!(should_detach_console(CliAction::Gui));
        // 方案B M1：Slint 设置窗同样是 GUI 动作（无控制台）。
        assert!(should_detach_console(CliAction::SettingsUi));
        for a in [
            CliAction::Once,
            CliAction::Stats,
            CliAction::ExportStats,
            CliAction::ExportCsv,
            CliAction::ExportHistory,
            CliAction::PushDryRun,
            CliAction::TriggerExport,
            CliAction::Help,
            CliAction::QuantScan,
            CliAction::QuantDryRun,
            CliAction::QuantParityEmit,
            CliAction::QuantLog,
        ] {
            assert!(!should_detach_console(a), "{a:?} 必须保留控制台输出");
        }
    }

    #[test]
    fn parse_cli_default_is_gui() {
        let cli = parse_cli(&[]);
        assert_eq!(cli.action, CliAction::Gui);
        assert_eq!(cli.days, 5);
        assert_eq!(cli.codes, None);
        assert_eq!(cli.output, None);
        assert!(!cli.push);
    }

    #[test]
    fn parse_cli_all_actions() {
        for (flag, expected) in [
            ("--once", CliAction::Once),
            ("--stats", CliAction::Stats),
            ("--export-stats", CliAction::ExportStats),
            ("--export-csv", CliAction::ExportCsv),
            ("--export-history", CliAction::ExportHistory),
            ("--push-dry-run", CliAction::PushDryRun),
            ("--trigger-export", CliAction::TriggerExport),
            ("--help", CliAction::Help),
            ("-h", CliAction::Help),
        ] {
            let cli = parse_cli(&[a(flag)]);
            assert_eq!(cli.action, expected, "{flag} 应映射到 {expected:?}");
        }
    }

    #[test]
    fn parse_cli_push_maps_to_dry_run() {
        let cli = parse_cli(&[a("--push")]);
        assert_eq!(cli.action, CliAction::PushDryRun);
        assert!(cli.push);
        let cli2 = parse_cli(&[a("--push-dry-run")]);
        assert_eq!(cli2.action, CliAction::PushDryRun);
        assert!(!cli2.push);
    }

    #[test]
    fn parse_cli_settings_ui() {
        let cli = parse_cli(&[a("--settings-ui")]);
        assert_eq!(cli.action, CliAction::SettingsUi);
        assert!(HELP_TEXT.contains("--settings-ui"));
        // 既有动作映射零回退
        assert_eq!(parse_cli(&[a("--once")]).action, CliAction::Once);
    }

    #[test]
    fn parse_cli_help_text_declares_no_real_send() {
        assert!(HELP_TEXT.contains("本轮不实发"));
        assert!(HELP_TEXT.contains("--push-dry-run"));
        assert!(HELP_TEXT.contains("--trigger-export"));
        // --help 优先级最高，后续参数不改变动作
        let cli = parse_cli(&[a("--stats"), a("--help"), a("--once")]);
        assert_eq!(cli.action, CliAction::Help);
    }

    #[test]
    fn parse_cli_codes_days_output() {
        let cli = parse_cli(&[
            a("--export-csv"),
            a("--codes"),
            a("600519,hk700,sh000001"),
            a("--days"),
            a("9"),
            a("--output"),
            a(" out/reports "),
        ]);
        assert_eq!(cli.action, CliAction::ExportCsv);
        assert_eq!(
            cli.codes,
            Some(vec![
                "sh600519".to_string(),
                "hk00700".to_string(),
                "sh000001".to_string(),
            ])
        );
        assert_eq!(cli.days, 9);
        assert_eq!(cli.output.as_deref(), Some(" out/reports "));
    }

    #[test]
    fn parse_cli_unknown_flags_and_bad_days_are_tolerated() {
        let cli = parse_cli(&[
            a("--unknown-flag"),
            a("--days"),
            a("not-a-number"),
            a("--stats"),
        ]);
        assert_eq!(cli.action, CliAction::Stats);
        assert_eq!(cli.days, 5);
        // 缺值选项不 panic、不吞掉后续动作
        let cli2 = parse_cli(&[a("--codes"), a("--output"), a("--once")]);
        assert_eq!(cli2.action, CliAction::Once);
        // 最后一个动作生效
        let cli3 = parse_cli(&[a("--once"), a("--stats")]);
        assert_eq!(cli3.action, CliAction::Stats);
    }

    // ── 阶段 4 新增 parse_cli 单测（S4-07，4 个；既有 6 个不回退）──

    #[test]
    fn parse_cli_quant_scan() {
        let cli = parse_cli(&[a("--quant-scan")]);
        assert_eq!(cli.action, CliAction::QuantScan);
        assert_eq!(cli.days, 5);
        assert!(!cli.push);
    }

    #[test]
    fn parse_cli_quant_dry_run() {
        let cli = parse_cli(&[a("--quant-dry-run")]);
        assert_eq!(cli.action, CliAction::QuantDryRun);
        assert!(HELP_TEXT.contains("零外发"));
        assert!(HELP_TEXT.contains("本轮不实发"));
        assert!(HELP_TEXT.contains("--quant-dry-run"));
    }

    #[test]
    fn parse_cli_quant_parity_emit() {
        let cli = parse_cli(&[a("--quant-parity-emit")]);
        assert_eq!(cli.action, CliAction::QuantParityEmit);
    }

    #[test]
    fn parse_cli_quant_log() {
        let cli = parse_cli(&[a("--quant-log")]);
        assert_eq!(cli.action, CliAction::QuantLog);
        // 既有 9 个 CliAction 变体顺序零改动、逐项 flag 映射不回退
        for (flag, expected) in [
            ("--once", CliAction::Once),
            ("--stats", CliAction::Stats),
            ("--export-stats", CliAction::ExportStats),
            ("--export-csv", CliAction::ExportCsv),
            ("--export-history", CliAction::ExportHistory),
            ("--push-dry-run", CliAction::PushDryRun),
            ("--trigger-export", CliAction::TriggerExport),
            ("--help", CliAction::Help),
            ("-h", CliAction::Help),
        ] {
            assert_eq!(
                parse_cli(&[a(flag)]).action,
                expected,
                "既有动作 {flag} 不应回退"
            );
        }
        // 新动作之间「最后一个生效」
        let last = parse_cli(&[a("--quant-scan"), a("--quant-log")]);
        assert_eq!(last.action, CliAction::QuantLog);
    }
}
