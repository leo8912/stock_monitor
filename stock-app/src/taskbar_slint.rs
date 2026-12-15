//! 方案B M3：任务栏行情条 Slint 渲染（替换 egui 二级视口，
//! docs/SLINT_MIGRATION_PLAN.md §4）。
//!
//! 与旧 egui 版的对应关系（语义逐条对齐）：
//! - `bar_ui` 的绘制 → 本文件 `BarWindow` 组件（行情行 + 涨跌色 + 顶部 2px 红绿条）；
//! - 左键翻页 → TouchArea `pointer-event` release(left) → `BarBridge::flip-page`；
//!   不再需要 WH_GETMESSAGE 钩子兜底——Slint 自己收鼠标消息，且按按钮显式过滤
//!   （旧版 clicked() 对右键是否触发不可靠，靠钩子原子位双保险）；
//! - 滚轮翻页 → `wheel`（同旧 smooth_scroll_delta 语义：上页/下页）；
//! - 右键菜单 → `BarBridge::request-menu()` → Rust 侧 PostMessage
//!   `BAR_MENU_REQUEST` 给托盘线程，复用既有原生暗色菜单（唯一一份，
//!   不与 Slint 自绘菜单抢焦点、点击桌面不白闪）；
//! - 拖拽移动 → `WindowMoveArea`（同主窗：按下并拖过阈值才移动，纯点击不移动）；
//! - 视口生命周期 → `run()` 阻塞，由 main.rs 的 Gui 分支按
//!   `taskbar::enabled()` 在独立线程启动。eframe 已整体退役，方案B §2 的
//!   「eframe 与 Slint 各占一个 winit event loop 不能同进程共存」限制不再适用；
//!   主窗与行情条都是 Slint，第二个事件循环在本进程内合法。
//!
//! 数据通道：渲染线程只调 `StockApp::bar_snapshot()` **只读**快照
//! （rows / breadth / has_seal），绝不 drain 通道——通道由主窗 render 线程的
//! `tick()` 独占消费，避免同一条消息被两边重复处理。
//!
//! 几何归属：窗口最终尺寸 / 位置 / z 序仍由 Win32 协调线程独占
//! （`taskbar::reposition_and_pin`，250ms 定时器 + 前台事件重抢）；
//! 本渲染线程每帧把「内容需要的逻辑宽度」经 `taskbar::push_bar_logical_size`
//! 回写，DPR / has_seal 亦每帧回写，供协调线程换算物理尺寸。
//!
//! HWND 获取：Slint 1.x 未公开稳定的 winit 窗口句柄访问面（`runtime_window`
//! 等属内部 API），沿用实机验证过的「标题 + PID 枚举」查找
//! （`taskbar::find_bar_window`），与旧 egui 版同一路径；置顶由 Slint
//! `always-on-top` 属性承担首帧，协调线程 250ms `SetWindowPos HWND_TOPMOST`
//! 兜底重抢（沉浸层压住后必回来）。

use std::rc::Rc;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use slint::{Model as _, ModelRc, SharedString, VecModel};

use crate::app::{BarSnapshot, StockApp};
use crate::taskbar;
use crate::taskbar_data;
use crate::taskbar_data::{BarColumn, BarConfig};

slint::slint! {
    #[edition = "1.19"]
    export global BarBridge {
        callback flip-page(int);
        callback request-menu();
    }

    export struct BarQuoteRow {
        name: string,
        price: string,
        change: string,
        seal: string,
        dark: string,
        color: color,
        seal-color: color,
        dark-color: color,
    }

    export component BarWindow inherits Window {
        // P0 实机修复：协调线程按「标题 + PID」枚举找本窗口
        // （taskbar::find_bar_window → VIEWPORT_TITLE）。原 Slint Window 未设
        // title，枚举永远找不到 → reposition_and_pin 直接 return，行情条
        // 停在初始位置/尺寸且无边框剥离。补上与常量一致的标题。
        title: "stock-app-taskbar";
        in property <[BarQuoteRow]> rows;
        in property <int> row-count: 0;
        in property <bool> empty-state: false;
        in property <bool> quote-enabled: true;
        in property <bool> show-price: true;
        in property <bool> show-change: true;
        in property <bool> show-seal: true;
        in property <bool> show-dark: true;
        // 列右缘（逻辑像素，由 taskbar_data::column_right_edges 下发）。
        // 原实现所有数字列都 width=parent.width 且右对齐，文字全挤在窗口右缘。
        in property <float> col-name-right: 0px / 1px;
        in property <float> col-price-right: 0px / 1px;
        in property <float> col-change-right: 0px / 1px;
        in property <float> col-seal-right: 0px / 1px;
        in property <float> col-dark-right: 0px / 1px;
        in property <float> col-gap: 10px / 1px;
        in property <float> col-edge-pad: 4px / 1px;
        // 顶部 2px 涨跌家数条分段宽度（无数据时整条红，同旧 paint_market_strip）
        in property <float> strip-up-w: 0px / 1px;
        in property <float> strip-flat-w: 0px / 1px;
        in property <float> strip-down-w: 0px / 1px;

        // 透明底（同旧 egui 视口 transparent）：任务栏上只画文字 + 顶部色条。
        // 整窗命中由 WindowMoveArea 承接，不需要旧版 alpha≈1 的底色填充。
        background: transparent;
        no-frame: true; // 无系统装饰（无标题栏 / 边框）
        default-font-family: "Microsoft YaHei UI";
        // 不在任务栏 / Alt-Tab 出现；WS_EX_TOOLWINDOW 由协调线程每轮再补
        // （Slint API 无此开关兜底，见 taskbar::reposition_and_pin）。
        // skip-taskbar：Slint 1.19 Window 无此属性，WS_EX_TOOLWINDOW 由协调线程补
        always-on-top: true;

        // ── 拖拽移动（按下并拖过阈值才移动；纯点击不移动，
        // 子元素照常交互——行情条左键翻页 / 右键菜单不受影响）──
        WindowMoveArea {
            width: parent.width;
            height: parent.height;

            // ── 交互层：左键翻页 / 滚轮翻页 / 右键菜单 ──
            // 按「事件类型 + 按钮」显式过滤：release(left)→翻页，
            // press(right)→原生菜单；避免旧版 clicked() 对右键的歧义。
            TouchArea {
                width: parent.width;
                height: parent.height;
                pointer-event(event) => {
                    if event.kind == PointerEventKind.down {
                        if event.button == PointerEventButton.right {
                            // 右键 → 委托托盘线程弹原生暗色菜单（唯一一份，
                            // 不与 Slint 自绘菜单抢焦点、不白闪）
                            BarBridge.request-menu();
                        }
                    } else if event.kind == PointerEventKind.up {
                        if event.button == PointerEventButton.left {
                            // 左键单击翻页（同旧 Sense::click 路径）
                            BarBridge.flip-page(0);
                        }
                    }
                }
                // 滚轮翻页：Slint TouchArea 无 wheel 回调，暂缺（点击翻页保留；
                // 需要时可在 win32 钩子侧补 WM_MOUSEWHEEL）
            }

            // ── 顶部 2px 全市场红绿盘比例条（红涨 - 灰平 - 绿跌）──
            Rectangle {
                x: 0;
                y: 0;
                width: root.strip-up-w * 1px;
                height: 2px;
                background: #ff4500;
            }
            Rectangle {
                x: root.strip-up-w * 1px;
                y: 0;
                width: root.strip-flat-w * 1px;
                height: 2px;
                background: #808080;
            }
            Rectangle {
                x: (root.strip-up-w + root.strip-flat-w) * 1px;
                y: 0;
                width: root.strip-down-w * 1px;
                height: 2px;
                background: #27ae60;
            }

            // ── 空态：同旧版居中「行情加载中…」──
            if root.empty-state: Text {
                x: 0px;
                y: 2px;
                width: parent.width;
                height: parent.height - 2px;
                text: "行情加载中…";
                color: #888888;
                font-size: 12px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }

            // ── 行情行（一页 per_page 行，均分剩余高度）──
            VerticalLayout {
                x: 0;
                y: 2px;
                width: parent.width;
                height: root.empty-state ? 0px : parent.height - 2px;
                alignment: start;
                spacing: 0;
                for row in root.rows: Rectangle {
                    width: parent.width;
                    height: root.row-count > 0 ? parent.height / root.row-count : parent.height;
                    // 名称列：左对齐，宽度到自己的右缘
                    Text {
                        x: root.col-edge-pad * 1px;
                        y: 0px;
                        width: (root.col-name-right - root.col-edge-pad) * 1px;
                        height: parent.height;
                        text: row.name;
                        color: row.color;
                        font-size: 10px;
                        font-weight: 700;
                        horizontal-alignment: left;
                        vertical-alignment: center;
                    }
                    // 数字列：x = 上一列右缘 + 列间隙，width = 自己的右缘 - x
                    if root.show-price: Text {
                        x: (root.col-name-right + root.col-gap) * 1px;
                        y: 0px;
                        width: (root.col-price-right - root.col-name-right - root.col-gap) * 1px;
                        height: parent.height;
                        text: row.price;
                        color: row.color;
                        font-size: 10px;
                        font-weight: 700;
                        horizontal-alignment: right;
                        vertical-alignment: center;
                    }
                    if root.show-change: Text {
                        x: (root.col-price-right + root.col-gap) * 1px;
                        y: 0px;
                        width: (root.col-change-right - root.col-price-right - root.col-gap) * 1px;
                        height: parent.height;
                        text: row.change;
                        color: row.color;
                        font-size: 10px;
                        font-weight: 700;
                        horizontal-alignment: right;
                        vertical-alignment: center;
                    }
                    if root.show-seal: Text {
                        x: (root.col-change-right + root.col-gap) * 1px;
                        y: 0px;
                        width: (root.col-seal-right - root.col-change-right - root.col-gap) * 1px;
                        height: parent.height;
                        text: row.seal;
                        color: row.seal-color;
                        font-size: 10px;
                        font-weight: 700;
                        horizontal-alignment: right;
                        vertical-alignment: center;
                    }
                    if root.show-dark: Text {
                        x: (root.show-seal ? root.col-seal-right : root.col-change-right) * 1px + root.col-gap * 1px;
                        y: 0px;
                        width: (root.col-dark-right - (root.show-seal ? root.col-seal-right : root.col-change-right) - root.col-gap) * 1px;
                        height: parent.height;
                        text: row.dark;
                        color: row.dark-color;
                        font-size: 10px;
                        font-weight: 700;
                        horizontal-alignment: right;
                        vertical-alignment: center;
                    }
                }
            }
        }
    }
}

/// 行情条分页状态（页码 / 轮播计时；渲染线程与 Bridge 回调共用，
/// 进程级单元格——行情条只有一个写者序列：30ms 渲染线程或点击回调，二者
/// 都经 Mutex 串行）。
static BAR_STATE: StdMutex<BarPageState> = StdMutex::new(BarPageState {
    page: 0,
    last_flip: None,
    last_render_sig: None,
});

// T4：行情条持久 VecModel（UI 线程独享，故用 thread_local 而非 static Mutex），
// 数据未变时只更新单元格，避免每 50ms 重建整页 ModelRc。
thread_local! {
    static BAR_ROWS_MODEL: Rc<VecModel<BarQuoteRow>> = Rc::new(VecModel::from(Vec::new()));
    static BAR_CFG_CACHE: std::cell::RefCell<(u64, BarConfig)> = std::cell::RefCell::new((u64::MAX, BarConfig::default()));
}

struct BarPageState {
    page: usize,
    last_flip: Option<Instant>,
    /// 上次渲染的 (快照版本, 页码)；未变则跳过全量模型重建（性能整改 2026-12-15）
    last_render_sig: Option<(u64, usize)>,
}

/// Slint 1.19 的 TouchArea 没有滚轮回调；用窗口子类化截 WM_MOUSEWHEEL，
/// 再经 slint::invoke_from_event_loop 回到 UI 线程调用 flip-page。
#[cfg(windows)]
mod wheel_hook {
    use slint::ComponentHandle as _;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::Mutex;

    static OLD_PROC: AtomicIsize = AtomicIsize::new(0);
    /// 钩子是否已装上。ui.show() 后窗口标题未必立刻进 EnumWindows，
    /// 需由 30ms Timer 重试直到成功；此标志保证只 subclass 一次。
    static HOOKED: AtomicBool = AtomicBool::new(false);
    static BAR: Mutex<Option<slint::Weak<super::BarWindow>>> = Mutex::new(None);
    const GWLP_WNDPROC: i32 = -4;
    const WM_MOUSEWHEEL: u32 = 0x020A;

    pub fn install(ui: &super::BarWindow) {
        {
            let mut bar = BAR.lock().unwrap();
            if bar.is_none() {
                *bar = Some(ui.as_weak());
            }
        }
        try_install();
    }

    /// 由 30ms 渲染 Timer 每拍重试：ui.show() 后窗口标题不会立刻出现在
    /// EnumWindows，首次 install 常返回 0；延迟到窗口真正可见后再 subclass。
    pub(super) fn try_install() {
        if HOOKED.load(Ordering::SeqCst) {
            return;
        }
        let hwnd = crate::taskbar::find_bar_window();
        if hwnd == 0 {
            return;
        }
        let old = unsafe {
            crate::win32::SetWindowLongPtrW(hwnd, GWLP_WNDPROC, subclass_proc as isize)
        };
        if old != 0 {
            OLD_PROC.store(old, Ordering::SeqCst);
            HOOKED.store(true, Ordering::SeqCst);
            crate::trace_log("wheel hook: installed");
        }
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: crate::win32::Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if msg == WM_MOUSEWHEEL {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            let dir = if delta > 0 { -1 } else { 0 };
            crate::trace_log(&format!(
                "wheel event: hwnd={hwnd} delta={delta} dir={dir} hooked={}",
                HOOKED.load(Ordering::SeqCst)
            ));
            let weak = BAR.lock().unwrap().clone();
            if let Some(weak) = weak {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<super::BarBridge>().invoke_flip_page(dir);
                    }
                });
            }
            return 0;
        }
        let old = OLD_PROC.load(Ordering::SeqCst);
        if old != 0 {
            crate::win32::CallWindowProcW(old, hwnd, msg, wparam, lparam)
        } else {
            0
        }
    }
}

#[cfg(not(windows))]
mod wheel_hook {
    pub fn install(_ui: &super::BarWindow) {}
}

/// 行情条窗口句柄：由调用方持有到主窗退出，保证窗口与 Timer 不被 Drop。
pub struct TaskbarHandle {
    _ui: BarWindow,
    _timer: slint::Timer,
}

/// 行情条入口：只创建 / 显示窗口并挂上 Timer，不启动事件循环。
/// 实机根因（trace.log 2026-12-15）：原来在独立线程调用 `ui.run()`，
/// 第二个 Slint 事件循环报 `EventLoop can't be recreated` 直接失败 →
/// 窗口从未创建。现在与主窗共用 main.rs 里唯一的 Slint 事件循环。
pub fn setup(app: Arc<StdMutex<StockApp>>) -> Result<TaskbarHandle, Box<dyn std::error::Error>> {
    crate::trace_log("taskbar_slint: setup");
    let ui = BarWindow::new()?;
    ui.set_rows(ModelRc::new(BAR_ROWS_MODEL.with(|m| m.clone())));

    // 初始逻辑尺寸（同旧 default_logical_size 320×40；最终几何由协调线程
    // 按内容宽度 / 任务栏可用高度校正，避免旧版 800×600 透明空窗回归）。
    ui.window().set_size(slint::LogicalSize::new(320.0, 40.0));
    if let Some((x, y)) = taskbar::initial_bar_position_logical() {
        ui.window().set_position(slint::LogicalPosition::new(x, y));
    }

    // ── 渲染驱动：Slint Timer 在 UI 线程 30ms 一拍（只读快照，不消费通道）──
    // P0 根因（同主窗）：原后台线程跨线程调 Weak::upgrade() 首次即返回 None
    // → render() 从未执行。Timer 回调跑在 UI 线程，Weak 可正常升级。
    let bar_timer = slint::Timer::default();
    bar_timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), {
        let ui_weak = ui.as_weak();
        let app_tick = app.clone();
        move || {
            #[cfg(windows)]
            wheel_hook::try_install();
            let Some(ui) = ui_weak.upgrade() else { return };
            let Ok(guard) = app_tick.lock() else { return };
            let snap = guard.bar_snapshot();
            render(&ui, &snap);
        }
    });

    // ── Bridge 回调（跑在 Slint 主线程；持 Weak 避免借用冲突）──
    {
        let weak = ui.as_weak();
        let app2 = app.clone();
        ui.global::<BarBridge>().on_flip_page(move |dir: i32| {
            if let Some(ui) = weak.upgrade() {
                if let Ok(app_lock) = app2.lock() {
                    let snap = app_lock.bar_snapshot();
                    if let Ok(mut st) = BAR_STATE.lock() {
                        let changed = advance_page(&snap, &mut st, dir);
                        // 关键：必须释放 BAR_STATE 再 render()——render() 内部会
                        // 再次 lock()，持锁调用会自锁死（用户反馈滚轮一次后界面卡死）。
                        drop(st);
                        if changed {
                            render(&ui, &snap);
                        }
                    }
                }
            }
        });
        ui.global::<BarBridge>().on_request_menu(move || {
            // 右键 → PostMessage 给托盘线程弹原生暗色菜单（唯一一份，
            // 菜单打开期间 MENU_OPEN 冻结协调线程的 SetWindowPos）
            taskbar::request_bar_menu();
        });
    }

    // 首帧渲染（不等 30ms节拍，避免启动瞬间空白）
    if let Ok(snap) = app.lock() {
        render(&ui, &snap.bar_snapshot());
    }

    ui.show()?;
    wheel_hook::install(&ui);
    crate::trace_log("taskbar_slint: shown");
    Ok(TaskbarHandle { _ui: ui, _timer: bar_timer })
}

/// 生效配置（env 覆盖后口径，同旧 bar_ui 每帧合成）。
fn current_bar_config() -> BarConfig {
    let version = taskbar_data::config_version();
    BAR_CFG_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != version {
            let mut cfg = taskbar_data::bar_config();
            cfg.show_dark = taskbar_data::show_dark();
            *cache = (version, cfg);
        }
        cache.1
    })
}

/// 翻页（dir=0 下一页 / dir=-1 上一页）：收敛越界页 → 翻页 → 返回是否变化。
/// 重渲染由调用方在**释放 BAR_STATE 之后**执行（render 内部会再次加锁）。
fn advance_page(snap: &BarSnapshot, state: &mut BarPageState, dir: i32) -> bool {
    let before = state.page;
    let cfg = current_bar_config();
    let cols = taskbar_data::visible_columns(&cfg, snap.has_seal);
    let per_page = taskbar_data::per_page().max(1);
    let pages = snap.rows.len().div_ceil(per_page).max(1);
    let (page, reset) = taskbar_data::converge_page(state.page, pages);
    if reset {
        state.page = page;
        state.last_flip = Some(Instant::now());
    }
    let next = if pages > 1 {
        match dir {
            -1 => (state.page + pages - 1) % pages,
            _ => (state.page + 1) % pages,
        }
    } else {
        state.page
    };
    if next != state.page {
        state.page = next;
        state.last_flip = Some(Instant::now());
    }
    let _ = cols;
    next != before
}

/// 把快照渲染到 Slint 属性 / 模型（纯数据搬运；涨跌色语义照抄 model.rs）。
fn render(ui: &BarWindow, snap: &BarSnapshot) {
    let cfg = current_bar_config();
    let cols = taskbar_data::visible_columns(&cfg, snap.has_seal);
    let per_page = taskbar_data::per_page().max(1);
    let pages = snap.rows.len().div_ceil(per_page).max(1);

    {
        let Ok(mut st) = BAR_STATE.lock() else { return };
        let (page, reset) = taskbar_data::converge_page(st.page, pages);
        if reset {
            st.page = page;
            st.last_flip = Some(Instant::now());
        }
        // 轮播翻页（同旧 bar_ui：到点自动下一页；last_flip 一次性消费）
        let due = st
            .last_flip
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(taskbar_data::carousel_secs()));
        if due && pages > 1 {
            st.page = (st.page + 1) % pages;
            st.last_flip = Some(Instant::now());
        }
        let page = st.page;
        // 性能整改：快照版本与页码都未变 → 跳过 30ms 全量 VecModel 重建与
        // Slint 属性下发；轮播仍由上方 due 判断每拍推进（仅翻页时触发重绘）。
        let sig = (snap.version, page);
        if st.last_render_sig == Some(sig) {
            return;
        }
        st.last_render_sig = Some(sig);
        drop(st);

        let page_rows: Vec<taskbar_data::BarRow> = snap
            .rows
            .iter()
            .skip(page * per_page)
            .take(per_page)
            .map(taskbar_data::BarRow::from)
            .collect();

        if page_rows.is_empty() {
            BAR_ROWS_MODEL.with(|m| m.set_vec(Vec::new()));
            ui.set_row_count(0);
            ui.set_empty_state(true);
        } else {
            ui.set_empty_state(false);
            let mut model: Vec<BarQuoteRow> = Vec::with_capacity(page_rows.len());
            for row in &page_rows {
                model.push(BarQuoteRow {
                    name: SharedString::from(row.name.clone()),
                    price: SharedString::from(row.price.clone()),
                    change: SharedString::from(row.change.clone()),
                    seal: SharedString::from(row.seal.clone()),
                    dark: SharedString::from(row.dark.clone().unwrap_or_else(|| "--".to_string())),
                    color: hex_color(&row.color_hex),
                    seal_color: hex_color(&row.seal_color_hex),
                    dark_color: hex_color(&row.dark_color_hex),
                });
            }
            BAR_ROWS_MODEL.with(|m| {
                if m.row_count() == model.len() {
                    for (i, row) in model.into_iter().enumerate() {
                        m.set_row_data(i, row);
                    }
                } else {
                    m.set_vec(model);
                }
            });
            ui.set_row_count(page_rows.len() as i32);
        }
    }

    // 列开关下发（.slint 按 show-* 条件渲染列；口径同 visible_columns）
    ui.set_quote_enabled(cfg.quote_enabled);
    ui.set_show_price(cols.contains(&BarColumn::Price));
    ui.set_show_change(cols.contains(&BarColumn::Change));
    ui.set_show_seal(cols.contains(&BarColumn::Seal));
    ui.set_show_dark(cols.contains(&BarColumn::Dark));
    // 2026-12-15 实机修复：原 Slint 所有数字列 width=parent.width + 右对齐，
    // 文字全叠在窗口右缘。按数据层固定列宽下发各列右缘，Slint 侧分列渲染。
    let edges = taskbar_data::column_right_edges(0.0, &cols);
    let right_of = |c: BarColumn| {
        cols.iter()
            .position(|x| *x == c)
            .and_then(|i| edges.get(i))
            .copied()
            .unwrap_or(0.0)
    };
    ui.set_col_name_right(right_of(BarColumn::Name));
    ui.set_col_price_right(right_of(BarColumn::Price));
    ui.set_col_change_right(right_of(BarColumn::Change));
    ui.set_col_seal_right(right_of(BarColumn::Seal));
    ui.set_col_dark_right(right_of(BarColumn::Dark));
    ui.set_col_gap(taskbar_data::COL_GAP);
    ui.set_col_edge_pad(taskbar_data::EDGE_PAD);

    // 涨跌家数条分段宽度（同旧 paint_market_strip：无数据整条红）
    let b = snap.breadth;
    let w = ui.window().size().width as f32 / ui.window().scale_factor();
    if b.total == 0 {
        ui.set_strip_up_w(w);
        ui.set_strip_flat_w(0.0);
        ui.set_strip_down_w(0.0);
    } else {
        let total = b.total as f32;
        ui.set_strip_up_w(w * b.up as f32 / total);
        ui.set_strip_flat_w(w * b.flat as f32 / total);
        ui.set_strip_down_w(w * b.down as f32 / total);
    }

    // 协调线程共享量：内容逻辑宽度 / DPR / has_seal（每帧回写）
    taskbar::push_bar_logical_size(
        taskbar_data::content_width(&cols),
        ui.window().size().height as f32 / ui.window().scale_factor(),
    );
    taskbar::set_bar_has_seal(snap.has_seal);
    taskbar::set_bar_dpr(ui.window().scale_factor());
}

/// hex 字符串 → slint::Color（解析失败回落中性灰，与旧 render::hex 同容错）。
fn hex_color(h: &str) -> slint::Color {
    let s = h.trim_start_matches('#');
    if s.len() < 6 {
        return slint::Color::from_rgb_u8(136, 136, 136);
    }
    let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(136);
    let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(136);
    let bl = u8::from_str_radix(&s[4..6], 16).unwrap_or(136);
    slint::Color::from_rgb_u8(r, g, bl)
}
