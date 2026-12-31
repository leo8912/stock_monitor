//! 股票监控桌面应用（GPUI 主窗 / 任务栏行情条 / 设置窗 / 波浪与指标弹窗）
//! + 命令行动作。GUI 仅支持 Windows；CLI 取数、统计与导出动作不依赖窗口。
//!
//! ```sh
//! cargo run -p stock-app                          # 打开窗口
//! cargo run -p stock-app -- --once                # 只取一次数据，命令行打印后退出
//! cargo run -p stock-app -- --stats               # 打印暗盘 3/5 日统计（无界面）
//! cargo run -p stock-app -- --codes 600519,hk00700
//! cargo run -p stock-app -- --push-dry-run        # 只打印消息 / 通道 / payload（本轮不实发）
//! cargo run -p stock-app -- --trigger-export      # 手动触发全部任务（不置位、不启线程）
//! ```
//!
//! 设计要点（原型阶段）：
//! - 取数与渲染分离：后台线程用 tokio 拉数据，界面线程只消费通道消息
//! - 数据/计算全部来自 `easyquotation` + `stock-core`，不依赖 Python
//! - 中文字体从系统加载，GPUI 文本布局使用系统 DirectWrite 字体；STOCK_APP_FONT 覆盖入口保留
//! - 阶段 3：所有组表 / 状态机 / 消息 / payload 纯逻辑下沉 `stock-core`，
//!   `stock-app` 只做参数解析、IO 与网络薄壳（H6：不命名 chrono/rusqlite 类型）

// Windows 发布程序必须是 GUI 子系统：否则 Explorer / 开机启动会在进入 main 前
// 先分配一个控制台窗口，事后再 FreeConsole 仍会闪一下。CLI 输出在 main 开头
// 由 win_console 按需接回父终端或保留管道（见下）。测试执行器保持控制台子系统。
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// 桌面 GUI 仅 Windows 构建；非 Windows 仅编译 CLI，允许共享 GUI 辅助符号未被调用。
#![cfg_attr(not(windows), allow(dead_code))]

mod ai;
mod app;
#[cfg(windows)]
mod autostart;
/// 构建号 / 时间戳：由 build.rs 每次重编译生成（避免拿旧测试程序误判）。
mod build_version {
    include!(concat!(env!("OUT_DIR"), "/build_version.rs"));
}
mod config;
mod export_jobs;
#[cfg(windows)]
mod gpui_dialogs;
mod gpui_input;
#[cfg(windows)]
mod gpui_main;
#[cfg(windows)]
mod gpui_menu;
#[cfg(windows)]
mod gpui_taskbar;
mod gpui_theme;
mod indicator_lab;
mod model;
mod quant_jobs;
#[cfg(windows)]
mod settings_gpui;
mod settings_logic;
#[cfg(windows)]
mod taskbar;
mod taskbar_data;
mod updater;
#[cfg(windows)]
mod win32;
mod window;

use std::path::PathBuf;
#[cfg(windows)]
use std::sync::{Arc, Mutex};

#[cfg(windows)]
use app::StockApp;

/// Q-F：`--help` 明写「本轮不实发」。
const HELP_TEXT: &str = "\
用法: stock-app [动作] [选项]

动作（默认 Gui，最后一个动作生效）：
  (无)                 打开 GUI 主窗口
  --once               取一次行情并打印后退出
  --stats              打印暗盘 3/5 日统计
  --push-dry-run       只打印推送消息 / 通道 / payload 预览
  --push               保留参数名，等价 --push-dry-run
  --trigger-export     手动触发全部导出任务（不置位、不启动后台线程）
  --settings-ui        打开 GPUI 设置窗（独立进程；修改自动保存、立即生效）
  --check-update       检查 GitHub Release 是否有新版本（打印结果，不下载）
  --ai-test [代码]     用一条合成的封单骤降事件跑一次 AI 解读并打印结果（不弹窗）
  --autostart          开机启动专用：启动后直接收起到托盘，不弹出主窗
  --help / -h          显示本帮助

选项：
  --codes 600519,hk00700   自选股代码（逗号分隔）
  --days N                 导出历史交易日数（默认 5）
  --output DIR             覆盖导出目录（默认 AppConfig.export_dir / analysis_reports）

重要：本轮推送为 dry-run，**本轮不实发**；不发起任何 HTTP 请求、不读取或落盘任何凭据。
";

/// CLI 动作（阶段 3 / S3-06）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliAction {
    Gui,
    Once,
    Stats,
    PushDryRun,
    TriggerExport,
    Help,
    /// 独立设置窗口进程（避免设置窗与主窗争抢单实例锁）。
    SettingsUi,
    /// `--ai-test [代码]`：跑一次 AI 解读并打印结果（不弹窗、不写提醒状态）。
    AiTest,
    /// `--check-update`：检查在线更新并打印（退出码 0=最新 / 1=有新版 / 2=失败）。
    CheckUpdate,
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
    /// `--autostart`：由注册表 Run 项传入，GUI 启动后隐藏主窗（收起到托盘）。
    pub autostart: bool,
    /// `--ai-test [代码]` 的股票代码（可选；缺省取自选股第一只）。
    pub ai_test_code: Option<String>,
}

impl Default for CliArgs {
    fn default() -> Self {
        Self {
            action: CliAction::Gui,
            codes: None,
            days: 5,
            output: None,
            push: false,
            autostart: false,
            ai_test_code: None,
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
            "--push-dry-run" => out.action = CliAction::PushDryRun,
            "--push" => {
                out.action = CliAction::PushDryRun;
                out.push = true;
            }
            "--trigger-export" => out.action = CliAction::TriggerExport,
            "--check-update" => out.action = CliAction::CheckUpdate,
            "--settings-ui" => out.action = CliAction::SettingsUi,
            "--ai-test" => {
                out.action = CliAction::AiTest;
                // 可选代码参数：下一个参数不以 -- 开头才视为代码。
                if let Some(raw) = args.get(i + 1) {
                    if !raw.starts_with("--") {
                        out.ai_test_code = model::normalize_code(raw);
                        i += 1;
                    }
                }
            }
            "--autostart" => out.autostart = true,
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
    fn acquire() -> Self {
        Self
    }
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
/// GPUI 没有「跳过任务栏」开关，等窗口创建后用 Win32 补 WS_EX_TOOLWINDOW；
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

// ── Windows 控制台（GUI 子系统不自动分配控制台；CLI 需要时接回终端）────────
#[cfg(windows)]
mod win_console {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
        fn GetStdHandle(id: u32) -> isize;
        fn SetStdHandle(id: u32, handle: isize) -> i32;
    }

    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11i32 as u32
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12i32 as u32
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

    /// NULL 与 INVALID_HANDLE_VALUE 都表示这个标准流没有可写目标。
    pub(crate) fn handle_is_usable(handle: isize) -> bool {
        handle != 0 && handle != -1
    }

    fn bind(id: u32, device: &str) {
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(device) {
            let handle = file.as_raw_handle() as isize;
            unsafe {
                SetStdHandle(id, handle);
            }
            // SetStdHandle 不接管句柄所有权；必须保持到进程退出，不能在这里 close。
            std::mem::forget(file);
        }
    }

    /// 在第一次 stdout/stderr 输出之前整理标准流。
    ///
    /// GUI 进程被资源管理器/开机启动拉起时没有控制台。把 stdout/stderr 指向
    /// `NUL`，使既有 `println!`/`eprintln!` 日志不因空句柄写失败而 panic。
    ///
    /// CLI 若继承到管道/文件（`--help` 被脚本捕获），原样保留；只有缺失的
    /// 标准流才尝试附加到父终端并打开 `CONOUT$`。附加失败时退回 `NUL`，
    /// 不让命令因控制台不可用而崩溃。
    pub fn prepare(gui: bool) {
        unsafe {
            if gui {
                // 旧实现 FreeConsole 后再接 NUL；现在系统一开始就不创建控制台。
                bind(STD_OUTPUT_HANDLE, "NUL");
                bind(STD_ERROR_HANDLE, "NUL");
                return;
            }
            let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
            let stderr = GetStdHandle(STD_ERROR_HANDLE);
            let stdout_ok = handle_is_usable(stdout);
            let stderr_ok = handle_is_usable(stderr);
            if stdout_ok && stderr_ok {
                return;
            }
            let attached = AttachConsole(ATTACH_PARENT_PROCESS) != 0;
            let device = if attached { "CONOUT$" } else { "NUL" };
            if !stdout_ok {
                bind(STD_OUTPUT_HANDLE, device);
            }
            if !stderr_ok {
                bind(STD_ERROR_HANDLE, device);
            }
        }
    }
}

/// 纯函数：桌面动作静默使用 NUL；所有 CLI 动作保留或接回 stdout/stderr。
fn is_desktop_action(action: CliAction) -> bool {
    matches!(action, CliAction::Gui | CliAction::SettingsUi)
}

/// Windows 单实例：命名互斥锁（Local 命名空间，仅当前用户会话）。
/// CreateMutexW 成功但 GetLastError == ERROR_ALREADY_EXISTS 表示已有 GUI 实例。
/// Guard 生命周期覆盖整次 GUI 运行；CLI 分支完全不进入这段代码。
#[cfg(windows)]
mod single_instance {
    use std::os::windows::ffi::OsStrExt;

    use crate::win32::{CloseHandle, CreateMutexW, GetLastError};

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const MUTEX_NAME: &str = r"Local\stock-app-single-instance-v1";

    pub(crate) fn wide_name() -> Vec<u16> {
        std::ffi::OsStr::new(MUTEX_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub struct Guard(isize);

    impl Guard {
        pub fn acquire() -> Option<Self> {
            let name = wide_name();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
                if handle == 0 {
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
    use std::os::windows::ffi::OsStrExt;

    use crate::win32::{CloseHandle, CreateMutexW, ReleaseMutex, WaitForSingleObject};

    const MUTEX_NAME: &str = r"Local\stock-app-settings-ui-v1";
    const WAIT_OBJECT_0: u32 = 0;

    pub struct Guard {
        handle: isize,
        acquired: bool,
    }

    impl Guard {
        pub fn acquire() -> Self {
            let name: Vec<u16> = std::ffi::OsStr::new(MUTEX_NAME)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
                if handle == 0 {
                    return Self {
                        handle: 0,
                        acquired: true,
                    };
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
                if self.handle != 0 {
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
        pub fn acquire() -> Self {
            Self
        }
        pub fn acquired(&self) -> bool {
            true
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = parse_cli(&args);
    trace_log(&format!(
        "stock-app version {} ({})",
        build_version::BUILD_VERSION,
        build_version::BUILD_STAMP
    ));

    // GUI 子系统不再由系统分配控制台；这里仅整理 stdout/stderr：
    // 桌面动作接 NUL，CLI 保留已重定向的管道或按需接回父终端。
    #[cfg(windows)]
    win_console::prepare(is_desktop_action(cli.action));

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
            println!("版本: {}（本地构建，未发布）", build_version::BUILD_VERSION);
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
        CliAction::PushDryRun => run_push_dry_run(&cli),
        CliAction::TriggerExport => run_trigger_export(&cli),
        CliAction::AiTest => run_ai_test(&cli),
        // 在线更新检查：退出码即结果（0=已是最新 / 1=有新版本 / 2=检查失败）。
        // 「有新版本」不是错误，无法用 Result 表达，非零码直接定退出码。
        CliAction::CheckUpdate => {
            let code = updater::cli_check_update();
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
        // 独立 GPUI 设置窗进程，阻塞到窗口关闭；不进主窗单实例 Guard。
        CliAction::SettingsUi => {
            // 设置窗防重复：命名互斥已被占用时只激活原窗口，不再开第二个。
            #[cfg(windows)]
            {
                let guard = settings_instance::Guard::acquire();
                if !guard.acquired() {
                    let _ = taskbar::activate_existing_settings_window();
                    return Ok(());
                }
                // 设置窗也是 GUI 子系统、stdout/stderr 指向 NUL；panic 必须落盘，否则静默退出无从排查。
                install_panic_logger();
                settings_gpui::run()
            }
            #[cfg(not(windows))]
            {
                Err("stock-app 桌面窗口目前仅支持 Windows；CLI 动作不受影响".into())
            }
        }
        CliAction::Gui => {
            #[cfg(windows)]
            {
                // GUI 的 stdout/stderr 指向 NUL，panic 信息无人可见；
                // 这里把 panic 落盘到 exe 同目录 crash.log，供实机排查（点设置即退这类）。
                install_panic_logger();
                // 单实例锁：仅 GUI 模式；CLI（--help / --once / --stats / 导出）不受影响。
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
                spawn_hide_taskbar_button();
                // StockApp 实例先绑定到 Arc：主窗渲染线程与行情条渲染线程共享
                // （快照消费权归主窗 tick()，行情条只读快照，见 BarSnapshot）。
                let mut app = StockApp::new(codes, app_cfg, cli.codes.is_some());
                // 开机启动（注册表 Run 带 --autostart）：主窗先隐藏到托盘，不弹到桌面前台。
                if cli.autostart {
                    app.start_hidden();
                }
                let app = Arc::new(Mutex::new(app));
                // GPUI 主窗与任务栏行情条共用同一个应用循环（行情条由
                // gpui_main::run 内部的 gpui_taskbar::open 创建；失败时托盘提示轮播兜底）。
                // 业务逻辑仍在 StockApp::tick()；行情条只读 bar_snapshot。
                let result = gpui_main::run(Arc::clone(&app));
                match &result {
                    Ok(()) => trace_log("gpui main exited: ok=true"),
                    Err(e) => trace_log(&format!("gpui main exited with error: {e}")),
                }
                result?;
                Ok(())
            }
            #[cfg(not(windows))]
            {
                Err("stock-app 桌面窗口目前仅支持 Windows；CLI 动作不受影响".into())
            }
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
/// `--ai-test [代码]`：用一条合成的「封单骤减」事件跑通 AI 解读链路并打印结果。
/// 只打印，不弹窗、不写入任何提醒状态；现价/涨跌幅取得到就带上（取不到照常跑）。
fn run_ai_test(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let code = cli
        .ai_test_code
        .clone()
        .or_else(|| cli.codes.as_ref().and_then(|c| c.first().cloned()))
        .or_else(|| app::load_watchlist().into_iter().next())
        .ok_or("缺少股票代码：请用 --ai-test 600519 指定")?;
    let app_cfg = config::load();
    let ai_cfg = ai::ai_config_from(&app_cfg);

    // 现价 / 涨跌幅：取得到就带上，取不到不影响链路测试。
    let (name_text, price, change_pct, change_text) = {
        let rt = runtime()?;
        let (dark, _) = rt.block_on(model::fetch_dark_index());
        let snapshot = rt.block_on(model::fetch(std::slice::from_ref(&code), &dark));
        match snapshot.rows.iter().find(|r| r.code == code) {
            Some(row) => (
                row.name_text.trim().to_string(),
                Some(row.now).filter(|v| v.is_finite() && *v > 0.0),
                ai::parse_change_pct(&row.change_text),
                row.change_text.trim().to_string(),
            ),
            None => (String::new(), None, None, "--".to_string()),
        }
    };

    // 合成事件：封单从 100 万股缩到 40 万股（缩水比 0.6），净撤离额 ≈ 缩水量 × 现价。
    let seal_peak = 1_000_000.0_f64;
    let seal_now = 400_000.0_f64;
    let unit_price = price.unwrap_or(10.0);
    let event = stock_core::SealAlertEvent {
        code: code.clone(),
        name: name_text.clone(),
        kind: stock_core::SealAlertKind::SealDecay,
        side: stock_core::SealKind::Up,
        ts: stock_core::now_naive(),
        seal_peak,
        seal_now,
        decay_ratio: (seal_peak - seal_now) / seal_peak,
        net_outflow_amt: (seal_peak - seal_now) * unit_price,
        open_times: 0,
    };

    println!("AI 解读测试（合成「封单骤减」事件，仅验证链路，不弹窗）");
    println!(
        "股票: {code} {name_text}  现价: {}  涨跌幅: {change_text}",
        price
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "--".to_string())
    );
    println!("端点: {}  模型: {}", ai_cfg.endpoint, ai_cfg.model);
    println!("等待模型输出（超时 {} 秒）...", ai_cfg.timeout_secs);
    let started = std::time::Instant::now();
    match ai::interpret_event(&app_cfg, &event, price, change_pct) {
        Ok(result) => {
            println!("耗时 {:.1} 秒", started.elapsed().as_secs_f64());
            println!("—— 通知标题 ——");
            println!("{}", stock_core::ai_toast_title(&event.code, &event.name));
            println!("—— 通知正文 ——");
            println!("{}", stock_core::format_ai_body(&result));
            Ok(())
        }
        Err(e) => {
            eprintln!(
                "AI 解读失败（耗时 {:.1} 秒）：{e}",
                started.elapsed().as_secs_f64()
            );
            Err(format!("AI 解读失败：{e}").into())
        }
    }
}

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

/// Q-F：只打印消息 / 通道 / payload 预览，**绝不发起任何 HTTP 请求**。
fn run_push_dry_run(cli: &CliArgs) -> Result<(), Box<dyn std::error::Error>> {
    let message = match fetch_stats(cli) {
        Some(ref stats) => stock_core::format_dark_stats_message(stats),
        None => "（暗盘数据暂不可用，仅演示 dry-run 通道与 payload 构造）".to_string(),
    };
    // 推送配置已整体移除；这里只用无配置构造做 payload 预览，has_* 恒 false。
    let push_cfg = stock_core::PushConfig {
        push_enabled: false,
        push_mode: None,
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
    let push_cfg = stock_core::PushConfig {
        push_enabled: false,
        push_mode: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &str) -> String {
        s.to_string()
    }

    #[test]
    fn gui_initial_size_caps_height() {
        // GPUI 主窗按同样的封顶语义设置初始尺寸（列表很长时高度封顶 720）；
        // 这里保留对纯函数的回归测试。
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
    fn hidden_console_only_for_desktop_actions() {
        // GUI 子系统：所有 CLI 动作必须保留或接回 stdout/stderr。
        assert!(is_desktop_action(CliAction::Gui));
        // GPUI 设置窗同样是桌面动作（静默输出）。
        assert!(is_desktop_action(CliAction::SettingsUi));
        for a in [
            CliAction::Once,
            CliAction::Stats,
            CliAction::PushDryRun,
            CliAction::TriggerExport,
            CliAction::Help,
            CliAction::AiTest,
        ] {
            assert!(!is_desktop_action(a), "{a:?} 必须保留控制台输出");
        }
        #[cfg(windows)]
        {
            assert!(!win_console::handle_is_usable(0));
            assert!(!win_console::handle_is_usable(-1));
            assert!(win_console::handle_is_usable(1));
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
        assert!(HELP_TEXT.contains("--autostart"));
        // 既有动作映射零回退
        assert_eq!(parse_cli(&[a("--once")]).action, CliAction::Once);
    }

    #[test]
    fn parse_cli_ai_test_takes_optional_code() {
        let cli = parse_cli(&[a("--ai-test")]);
        assert_eq!(cli.action, CliAction::AiTest);
        assert_eq!(cli.ai_test_code, None);
        let cli = parse_cli(&[a("--ai-test"), a("600519")]);
        assert_eq!(cli.action, CliAction::AiTest);
        assert_eq!(cli.ai_test_code.as_deref(), Some("sh600519"));
        // 带代码后其它选项照常解析；--ai-test 缺省代码时不吞掉后续选项。
        let cli = parse_cli(&[a("--ai-test"), a("600519"), a("--days"), a("3")]);
        assert_eq!(cli.days, 3);
        let cli = parse_cli(&[a("--ai-test"), a("--days"), a("3")]);
        assert_eq!(cli.ai_test_code, None);
        assert_eq!(cli.days, 3);
        assert!(HELP_TEXT.contains("--ai-test"));
    }

    #[test]
    fn parse_cli_autostart_is_a_flag_not_an_action() {
        let cli = parse_cli(&[a("--autostart")]);
        assert_eq!(cli.action, CliAction::Gui);
        assert!(cli.autostart);
        // 默认不开机隐藏；与其他动作同现时不改变动作。
        assert!(!parse_cli(&[]).autostart);
        let once = parse_cli(&[a("--autostart"), a("--once")]);
        assert_eq!(once.action, CliAction::Once);
        assert!(once.autostart);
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
            a("--trigger-export"),
            a("--codes"),
            a("600519,hk700,sh000001"),
            a("--days"),
            a("9"),
            a("--output"),
            a(" out/reports "),
        ]);
        assert_eq!(cli.action, CliAction::TriggerExport);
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
}
