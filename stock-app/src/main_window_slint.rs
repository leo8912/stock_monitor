//! 方案B M2：主行情窗 Slint 化（替换 eframe/egui 主窗渲染，docs/SLINT_MIGRATION_PLAN.md §4）。
//!
//! - 渲染：`slint::slint!` 内联宏（与 settings_slint.rs 同模式，不引入 build.rs/slint-build）
//! - 风格：docs/UI_STYLE_SPEC.md v3（Fluent 暗色令牌；行情红绿只给数字）
//! - 保留业务逻辑：config/watchlist 热重载、轮播翻页、托盘隐藏/恢复联动、
//!   窗口尺寸/位置同步、win32 无框/边框剥离，全部留在 `app.rs`（tick 驱动）
//! - 涨跌色语义照抄 model.rs：A股红涨绿跌（color_hex / dark_color / seal 色）
//!
//! 窗口控制（显隐/置顶/拖拽/尺寸）走 Slint API + win32 FFI 兜底：
//! - 拖拽：WindowMoveArea（no-frame 窗口按下并拖过阈值才移动，纯点击不移动）
//! - 显隐：window().set_visible + taskbar::force_hide_main_window（win32 按标题兜底）
//! - 启动恢复隐藏：app.tick() 返回 hide_pending，窗口层持续隐藏直到 OS 确认

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::{Model as _, ModelRc, SharedString, VecModel};

use crate::app::{SlintTick, StockApp};
use crate::model::{columns_for_font, window_size_capped, ROW_HEIGHT};
use crate::settings_logic;

slint::slint! {
    #[edition = "1.19"]
    export global Bridge {
        callback open-settings();
        callback hide-main();
        callback quit();
        callback menu-closed();
        // 波浪图：按右键位置换算行下标（当前页内），Rust 侧映射回 code
        callback open-wave(int);
        // 技术指标对比：对当前全部自选股做 7 列指标对比
        callback open-compare();
        // 手动拖拽：全窗 TouchArea 会吞掉 WindowMoveArea 的按下事件，
        // 由 TouchArea 自己上报按下/移动/松开，Rust 侧调 window().set_position。
        callback drag-begin(float, float);
        callback drag-move(float, float);
        callback drag-end();
    }

    export struct QuoteRow {
        name: string,
        price: string,
        change: string,
        seal: string,
        dark: string,
        color: color,
        seal-color: color,
        dark-color: color,
    }

    export component MainWindowUi inherits Window {
        // P0 实机修复：原窗口带系统标题栏（用户看到"只有一个窗口名"），
        // 且行情行靠 WindowMoveArea 拖拽 → 必须无边框。
        no-frame: true;
        in property <int> main-per-page: 10;
        in property <float> row-height: 30px / 1px;
        in property <bool> has-seal: false;
        in property <color> bg-color: #1e1e1e99;
        // 列右缘（逻辑像素，与 model::columns_for_font 同口径）
        in property <float> col-name-right: 90px / 1px;
        in property <float> col-price-right: 156px / 1px;
        in property <float> col-change-right: 226px / 1px;
        in property <float> col-seal-right: 296px / 1px;
        in property <float> col-dark-right: 374px / 1px;
        // 字体族（M4 接线：配置位 app_cfg.font_family + STOCK_APP_FONT env 覆盖；
        // 未装族名时 Slint 自动回落系统字体）
        in property <string> font-family: "Microsoft YaHei UI";
        // 顶部 3px 涨跌家数条分段宽度
        in property <float> breadth-up-w: 0px / 1px;
        in property <float> breadth-flat-w: 0px / 1px;
        in property <float> breadth-down-w: 0px / 1px;
        in property <[QuoteRow]> quote-rows;
        // 右键菜单（行内反馈，不进全局错误区）
        in-out property <bool> menu-open: false;
        in-out property <float> menu-x: 0px / 1px;
        in-out property <float> menu-y: 0px / 1px;
        in-out property <bool> dragging: false;
        in-out property <bool> drag-moved: false;

        title: "A股行情监控";
        // 玻璃观感：窗口本身透明，底色由 bg-color 的 alpha（transparency 配置）决定
        background: transparent;
        default-font-family: root.font-family;

        Rectangle {
            x: 0;
            y: 0;
            width: parent.width;
            height: parent.height;
            background: root.bg-color;

            // ── 顶部 3px 涨跌家数条：红(涨) - 灰(平) - 绿(跌) 按家数比例分段 ──
            Rectangle {
                x: 0;
                y: 0;
                width: root.breadth-up-w * 1px;
                height: 3px;
                background: #ff4500;
            }
            Rectangle {
                x: root.breadth-up-w * 1px;
                y: 0;
                width: root.breadth-flat-w * 1px;
                height: 3px;
                background: #808080;
            }
            Rectangle {
                x: (root.breadth-up-w + root.breadth-flat-w) * 1px;
                y: 0;
                width: root.breadth-down-w * 1px;
                height: 3px;
                background: #27ae60;
            }

            // ── 拖拽移动窗口（WindowMoveArea：no-frame 窗口，按下并拖过阈值才移动，
            // 纯点击不移动，子元素照常交互；行情条/设置窗不在此列）──
            WindowMoveArea {
                x: 0;
                y: 0;
                width: parent.width;
                height: parent.height;

                // ── 行情行（一屏一页：main_per_page 行）──
                // P0 实机修复：移除 Flickable。Slint 1.19 中 Flickable 内嵌 VerticalLayout
                // 的可用高度收敛为 0，for 循环构造出的行全部不可见（实测主窗零行）。
                // 主窗每页固定行数、窗口高度随行数同步，本就不需要滚动容器。
                VerticalLayout {
                    alignment: start;
                    spacing: 0;
                    // 顶部 3px 让出涨跌家数条（条在外层背景 Rectangle 上绘制）
                    Rectangle {
                        width: parent.width;
                        height: 3px;
                    }
                    for row in root.quote-rows: Rectangle {
                        width: parent.width;
                        height: root.row-height * 1px;
                        // 名称：左对齐（x=4，与旧版一致）
                        Text {
                            x: 4px;
                            y: (parent.height - self.height) / 2;
                            text: row.name;
                            color: row.color;
                            font-size: 13px;
                            font-weight: 600;
                        }
                        // 价格：右缘 col-price-right
                        Text {
                            x: root.col-name-right * 1px;
                            y: (parent.height - self.height) / 2;
                            width: (root.col-price-right - root.col-name-right) * 1px;
                            text: row.price;
                            color: row.color;
                            font-size: 13px;
                            font-weight: 600;
                            horizontal-alignment: right;
                        }
                        // 涨跌幅：右缘 col-change-right
                        Text {
                            x: root.col-price-right * 1px;
                            y: (parent.height - self.height) / 2;
                            width: (root.col-change-right - root.col-price-right) * 1px;
                            text: row.change;
                            color: row.color;
                            font-size: 13px;
                            font-weight: 600;
                            horizontal-alignment: right;
                        }
                        if root.has-seal: Text {
                            x: root.col-change-right * 1px;
                            y: (parent.height - self.height) / 2;
                            width: (root.col-seal-right - root.col-change-right) * 1px;
                            text: row.seal;
                            color: row.seal-color;
                            font-size: 13px;
                            font-weight: 600;
                            horizontal-alignment: right;
                        }
                        // 暗盘流：右缘 col-dark-right
                        Text {
                            x: (root.has-seal ? root.col-seal-right : root.col-change-right) * 1px;
                            y: (parent.height - self.height) / 2;
                            width: (root.col-dark-right - (root.has-seal ? root.col-seal-right : root.col-change-right)) * 1px;
                            text: row.dark;
                            color: row.dark-color;
                            font-size: 13px;
                            font-weight: 600;
                            horizontal-alignment: right;
                        }
                    }
                }
            }

            // ── 交互层：双击收起 + 右键菜单（嵌在 WindowMoveArea 内，纯点击照常互动）──
            TouchArea {
                x: 0;
                y: 0;
                width: parent.width;
                height: parent.height;
                clicked => {
                    // 左键点任意处：关闭右键菜单（行内反馈，不弹确认）
                    Bridge.menu-closed();
                }
                double-clicked => {
                    // 双击收起主界面（拖动后不误触）
                    if !root.drag-moved { Bridge.hide-main(); }
                }
                pointer-event(event) => {
                    // 全窗 TouchArea 盖在 WindowMoveArea 之上，会吞掉 its 按下事件：
                    // 这里自己做手动拖拽（Rust 侧 set_position），保留点击/右键语义。
                    if event.kind == PointerEventKind.down && event.button == PointerEventButton.left {
                        root.dragging = true;
                        root.drag-moved = false;
                        Bridge.drag-begin(self.mouse-x / 1px, self.mouse-y / 1px);
                    } else if event.kind == PointerEventKind.move && root.dragging {
                        Bridge.drag-move(self.mouse-x / 1px, self.mouse-y / 1px);
                    } else if event.kind == PointerEventKind.up && event.button == PointerEventButton.left && root.dragging {
                        root.dragging = false;
                        Bridge.drag-end();
                    } else if event.kind == PointerEventKind.cancel && root.dragging {
                        root.dragging = false;
                        Bridge.drag-end();
                    }
                    if event.kind == PointerEventKind.down && event.button == PointerEventButton.right {
                        // PointerEvent 无坐标字段，用 TouchArea 的 mouse-x/mouse-y（逻辑像素）
                        root.menu-x = self.mouse-x / 1px;
                        root.menu-y = self.mouse-y / 1px;
                        root.menu-open = true;
                    }
                }
            }

            // ── 右键菜单（波浪图… / 设置… / 收起主界面 / 退出）──
            if root.menu-open: Rectangle {
                x: root.menu-x * 1px;
                y: root.menu-y * 1px;
                width: 160px;
                height: 164px;
                background: #2d2d2d;
                border-radius: 8px;
                border-width: 1px;
                border-color: #3d3d3d;
                VerticalLayout {
                    // 顶层兄弟（WindowMoveArea 之外）：菜单按钮点击不被拖拽区吞掉
                    padding: 4px;
                    spacing: 2px;
                    Rectangle {
                        height: 30px;
                        Text {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            text: "📈 波浪图…";
                            color: #ffffff;
                            font-size: 13px;
                        }
                        TouchArea {
                            clicked => {
                                // 右键 y 坐标 → 页内行下标（顶部 3px 家数条让位）
                                Bridge.open-wave(Math.floor((root.menu-y - 3.0) / root.row-height));
                                root.menu-open = false;
                            }
                        }
                    }
                    Rectangle {
                        height: 30px;
                        Text {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            text: "设置…";
                            color: #ffffff;
                            font-size: 13px;
                        }
                        TouchArea {
                            clicked => {
                                Bridge.open-settings();
                                root.menu-open = false;
                            }
                        }
                    }
                    Rectangle {
                        height: 30px;
                        Text {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            text: "📊 技术指标对比…";
                            color: #ffffff;
                            font-size: 13px;
                        }
                        TouchArea {
                            clicked => {
                                Bridge.open-compare();
                                root.menu-open = false;
                            }
                        }
                    }
                    Rectangle {
                        height: 30px;
                        Text {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            text: "收起主界面（双击同效）";
                            color: #c8c8c8;
                            font-size: 13px;
                        }
                        TouchArea {
                            clicked => {
                                Bridge.hide-main();
                                root.menu-open = false;
                            }
                        }
                    }
                    Rectangle {
                        height: 30px;
                        Text {
                            x: 12px;
                            y: (parent.height - self.height) / 2;
                            text: "退出";
                            color: #c8c8c8;
                            font-size: 13px;
                        }
                        TouchArea {
                            clicked => {
                                Bridge.quit();
                                root.menu-open = false;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// M4：主窗字体族 = `STOCK_APP_FONT` env 覆盖 > `app_cfg.font_family` 配置位。
/// env 沿用既有约定（docs/DECISIONS_2026-11-11.md §6 S2：值为字体文件路径）：
/// 按文件名映射到系统族名（msyhbd / simhei / Deng），未知文件回落配置位；
/// Slint 未装族名时自动回落系统默认字体。
fn resolve_font_family(cfg: &crate::config::AppConfig) -> String {
    let cfg_family = cfg.font_family.trim();
    let Some(path) = std::env::var_os("STOCK_APP_FONT").filter(|s| !s.is_empty()) else {
        return cfg_family.to_string();
    };
    let lower = path.to_string_lossy().to_lowercase();
    let family = if lower.contains("msyh") {
        "Microsoft YaHei UI"
    } else if lower.contains("simhei") {
        "SimHei"
    } else if lower.contains("deng") {
        "DengXian"
    } else {
        return cfg_family.to_string();
    };
    family.to_string()
}

/// 渲染线程状态（窗口尺寸同步 / 位置保存限流，与旧 sync_window_size 同语义）
struct WinState {
    /// T4：持久行情模型，避免每次数据变化都替换整页 ModelRc。
    quote_rows: Rc<VecModel<QuoteRow>>,
    last_size: (f32, f32),
    last_resize: Option<Instant>,
    last_pos_save: Option<Instant>,
    /// 上一次已写盘的窗口位置（防重复写盘；None = 尚未保存过）
    last_saved_pos: Option<(i32, i32)>,
    /// 上一次已渲染的快照版本（u64::MAX 初始确保首帧必渲染）
    last_render_version: u64,
}

/// 主行情窗入口：阻塞到窗口关闭。由 main 的 CliAction::Gui 分支调用。
pub fn run(app: Arc<Mutex<StockApp>>) -> Result<(), Box<dyn std::error::Error>> {
    crate::trace_log("main_window_slint: start");
    let ui = MainWindowUi::new()?;
    let quote_rows = Rc::new(VecModel::from(Vec::<QuoteRow>::new()));
    ui.set_quote_rows(ModelRc::new(quote_rows.clone()));

    // 初始尺寸：按每页行数给一个合理起点（首帧 tick 会收敛到精确值）
    {
        // 锁内只读配置出初始尺寸；锁随块结束释放，不跨 ui 调用持有
        let (per_page, main_per_page, win_pos, physical) = {
            let Ok(app) = app.lock() else { return Ok(()) };
            (
                app.app_cfg.main_per_page.max(1) as usize,
                app.app_cfg.main_per_page,
                crate::window::parse_window_pos(&app.app_cfg.window_pos),
                app.app_cfg.window_pos_physical,
            )
        };
        let (w, h) = window_size_capped(per_page, false, 720.0);
        ui.window().set_size(slint::LogicalSize::new(w, h));
        ui.set_main_per_page(main_per_page as i32);
        // 上次退出位置恢复（负坐标合法，副屏；非法长度不注入走系统默认）
        if let Some((x, y)) = win_pos {
            // 2026-12-15 混合 DPI：坐标一律以物理像素保存/恢复，彻底绕开
            // 「保存时窗口 DPI、恢复时系统 DPI」不一致导致的跨屏错位。
            // 旧配置缺 window_pos_physical，按逻辑像素乘当前缩放迁移一次。
            let scale = ui.window().scale_factor().max(0.001);
            let (x, y) = if physical {
                (x, y)
            } else {
                (
                    (x as f32 * scale).round() as i32,
                    (y as f32 * scale).round() as i32,
                )
            };
            let (x, y) = clamp_pos_to_virtual_screen(
                x,
                y,
                (w * scale).round() as i32,
                (h * scale).round() as i32,
            );
            ui.window()
                .set_position(slint::WindowPosition::Physical(slint::PhysicalPosition::new(x, y)));
        }
    }

    // 主窗置顶：Slint 1.19 无 set_always_on_top API，置顶由任务栏协调线程
    // 250ms 重抢 TOPMOST 兜底（同旧版降级路径消失后的行为）。

    // 启动总是显示主窗（2026-12-14 用户实机反馈：记住隐藏态会导致
    // 「闪一下就没了」找不到窗口）。隐藏只在本次运行内有效，托盘菜单随时可隐藏，
    // 重启后一律先见主窗。

    // ── 渲染驱动：Slint Timer 在 UI 线程 30ms 一拍 ──
    // P0 根因（trace.log 2026-12-15 实测）：原后台线程跨线程调 Weak::upgrade()
    // 首次即返回 None → render() 从未执行 → 主窗零行。Slint 规定 upgrade 必须在
    // UI 线程调用；Timer 回调跑在 UI 线程，Weak 可正常升级。
    // timer 随 run() 作用域存活，窗口关闭后自动停止，无悬挂线程。
    let win = Arc::new(Mutex::new(WinState {
        quote_rows,
        last_size: (0.0, 0.0),
        last_resize: None,
        last_pos_save: None,
        last_saved_pos: None,
        last_render_version: u64::MAX,
    }));
    let render_timer = slint::Timer::default();
    render_timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), {
        let ui_weak = ui.as_weak();
        let app_tick = Arc::clone(&app);
        let win_tick = Arc::clone(&win);
        move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let tick = match app_tick.lock() {
                Ok(mut a) => a.tick(),
                Err(_) => return,
            };
            let mut w = match win_tick.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            // 性能整改 2026-12-15：行情/配置未变时跳过全量 VecModel 重建与
            // Slint 属性下发（30ms × 数十行 clone 是稳态 CPU 大头）。
            if tick.version != w.last_render_version {
                render(&ui, &tick, &mut w);
                w.last_render_version = tick.version;
            }
            apply_tick(&ui, &tick);
            sync_window_size(&ui, &tick, &mut w);
            maybe_save_window_pos(&ui, &mut w, &app_tick);
        }
    });

    register_callbacks(&ui, &app);

    // 仅 debug 构建：用 Slint 自己的事件派发验证 TouchArea 拖拽回调链路。
    #[cfg(debug_assertions)]
    let _drag_test_timer = {
        if std::env::var_os("STOCK_APP_DRAG_TEST").is_some() {
            let weak = ui.as_weak();
            let timer = slint::Timer::default();
            timer.start(
                slint::TimerMode::SingleShot,
                std::time::Duration::from_millis(800),
                move || {
                    let Some(ui) = weak.upgrade() else { return };
                    use slint::platform::{PointerEventButton, WindowEvent};
                    let win = ui.window();
                    win.dispatch_event(WindowEvent::PointerPressed {
                        position: slint::LogicalPosition::new(50.0, 50.0),
                        button: PointerEventButton::Left,
                    });
                    win.dispatch_event(WindowEvent::PointerMoved {
                        position: slint::LogicalPosition::new(120.0, 90.0),
                    });
                    win.dispatch_event(WindowEvent::PointerReleased {
                        position: slint::LogicalPosition::new(120.0, 90.0),
                        button: PointerEventButton::Left,
                    });
                },
            );
            Some(timer)
        } else {
            None
        }
    };

    let result = ui.run();
    match &result {
        Ok(()) => crate::trace_log("main_window_slint: exit ok=true"),
        Err(e) => crate::trace_log(&format!("main_window_slint: exit error: {e}")),
    }
    result?;
    Ok(())
}

/// 注册 Bridge 回调（全部跑在 Slint 主线程，与渲染线程通过 Mutex 串行）。
/// 闭包只持有 Weak<MainWindowUi>（参照 settings_slint.rs 的 upgrade 模式），
/// 避免同时借用 ui 与捕获 ui 的自引用借用错误。
fn register_callbacks(ui: &MainWindowUi, app: &Arc<Mutex<StockApp>>) {
    let weak = ui.as_weak();
    // 全窗 TouchArea 吞掉 WindowMoveArea 的按下事件，手动实现拖拽。
    // 起点窗口坐标存逻辑像素（与 set_position(LogicalPosition) 同口径）。
    #[derive(Default)]
    struct DragState {
        active: bool,
        mouse: (f32, f32),
        window: (f32, f32),
    }
    let drag = Arc::new(Mutex::new(DragState::default()));
    ui.global::<Bridge>().on_open_settings({
        let weak = weak.clone();
        let app = app.clone();
        move || {
            if weak.upgrade().is_some() {
                if let Ok(mut a) = app.lock() {
                    a.open_settings_process();
                }
            }
        }
    });
    ui.global::<Bridge>().on_hide_main({
        let weak = weak.clone();
        let app = app.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.window().hide();
                #[cfg(windows)]
                crate::taskbar::force_hide_main_window();
                if let Ok(mut a) = app.lock() {
                    a.set_main_hidden(true);
                }
            }
        }
    });
    ui.global::<Bridge>().on_quit({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::CloseRequested);
            }
        }
    });
    ui.global::<Bridge>().on_menu_closed({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_menu_open(false);
            }
        }
    });
    // 波浪图：页内行下标 → 全局行 → code/name（与 render 的分页同口径）
    ui.global::<Bridge>().on_open_wave({
        let weak = weak.clone();
        let app = app.clone();
        move |page_idx: i32| {
            let Some(_ui) = weak.upgrade() else { return };
            let Ok(a) = app.lock() else { return };
            let tick_rows = a.rows_snapshot();
            let per_page = a.app_cfg.main_per_page.max(1) as usize;
            let page = a.main_page_index();
            let global_idx = page * per_page + page_idx.max(0) as usize;
            let Some(row) = tick_rows.get(global_idx) else { return };
            let code = row.code.clone();
            let name = row.name_text.trim().to_string();
            drop(a);
            if let Err(e) = crate::wave_slint::open_wave_dialog(&code, &name) {
                crate::trace_log(&format!("wave dialog open failed: {e}"));
            }
        }
    });
    // 技术指标对比：汇总当前自选股（去重）后打开 7 列指标对比弹窗
    ui.global::<Bridge>().on_open_compare({
        let app = app.clone();
        move || {
            let Ok(a) = app.lock() else { return };
            let mut codes: Vec<(String, String)> = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for row in a.rows_snapshot() {
                if seen.insert(row.code.clone()) {
                    codes.push((row.code.clone(), row.name_text.trim().to_string()));
                }
            }
            drop(a);
            if let Err(e) = crate::compare_slint::open_compare_dialog(&codes) {
                crate::trace_log(&format!("compare dialog open failed: {e}"));
            }
        }
    });
    // TouchArea 的 mouse-x/y 是元素相对坐标：窗口一移动该值就反向变化，
    // 用它算 delta 会来回震荡。拖窗必须用屏幕坐标（GetCursorPos）。
    #[cfg(windows)]
    fn cursor_physical(scale: f32, mx: f32, my: f32) -> Option<(f32, f32)> {
        // 仅 debug 构建可用 Slint 合成事件验证拖拽路径；release 永远用真实屏幕坐标。
        #[cfg(debug_assertions)]
        if std::env::var_os("STOCK_APP_DRAG_TEST").is_some() {
            return Some((mx * scale, my * scale));
        }
        let mut p = crate::win32::Point { x: 0, y: 0 };
        if unsafe { crate::win32::GetCursorPos(&mut p) } == 0 {
            return None;
        }
        let _ = scale;
        Some((p.x as f32, p.y as f32))
    }
    #[cfg(not(windows))]
    fn cursor_physical(_scale: f32, _mx: f32, _my: f32) -> Option<(f32, f32)> {
        None
    }
    ui.global::<Bridge>().on_drag_begin({
        let weak = weak.clone();
        let drag = Arc::clone(&drag);
        move |mx: f32, my: f32| {
            let Some(ui) = weak.upgrade() else { return };
            let scale = ui.window().scale_factor().max(0.001);
            let Some(cursor) = cursor_physical(scale, mx, my) else { return };
            let pos = ui.window().position();
            *drag.lock().unwrap() = DragState {
                active: true,
                mouse: cursor,
                window: (pos.x as f32, pos.y as f32),
            };
            ui.set_drag_moved(false);
        }
    });
    ui.global::<Bridge>().on_drag_move({
        let weak = weak.clone();
        let drag = Arc::clone(&drag);
        move |mx: f32, my: f32| {
            let origin = {
                let st = drag.lock().unwrap();
                if !st.active {
                    return;
                }
                st.window
            };
            let Some(ui) = weak.upgrade() else { return };
            let scale = ui.window().scale_factor().max(0.001);
            let Some(cursor) = cursor_physical(scale, mx, my) else { return };
            let (dx, dy) = {
                let st = drag.lock().unwrap();
                (cursor.0 - st.mouse.0, cursor.1 - st.mouse.1)
            };
            // 3px 内的抖动视为点击，不移动窗口也不屏蔽双击
            if dx.abs() < 3.0 && dy.abs() < 3.0 {
                return;
            }
            ui.set_drag_moved(true);
            ui.window()
                .set_position(slint::WindowPosition::Physical(slint::PhysicalPosition::new(
                    (origin.0 + dx).round() as i32,
                    (origin.1 + dy).round() as i32,
                )));
        }
    });
    ui.global::<Bridge>().on_drag_end({
        let drag = Arc::clone(&drag);
        move || {
            if let Ok(mut st) = drag.lock() {
                st.active = false;
            }
        }
    });
}

/// 把 tick 结果渲染到 Slint 属性/模型（纯数据搬运，颜色语义照抄 model.rs）
fn render(ui: &MainWindowUi, tick: &SlintTick, win: &mut WinState) {
    let per_page = tick.app_cfg.main_per_page.max(1) as usize;
    let rows = &tick.rows;
    let (page, _pages) = main_page_bounds_local(rows.len(), per_page, tick.main_page);
    let page_rows = &rows[page * per_page..(page * per_page + per_page).min(rows.len())];

    let mut model: Vec<QuoteRow> = Vec::with_capacity(page_rows.len());
    for row in page_rows {
        model.push(QuoteRow {
            name: SharedString::from(row.name_text.clone()),
            price: SharedString::from(row.price_text.clone()),
            change: SharedString::from(row.change_text.clone()),
            seal: SharedString::from(row.seal_text.clone()),
            dark: SharedString::from(row.dark_text.clone()),
            color: hex_color(row.color_hex),
            seal_color: seal_color(row),
            dark_color: hex_color(row.dark_color),
        });
    }
    // T4：同页长只更新单元格，长度变化才整体 set_vec，避免 Slint 重建整页 Text 节点。
    if win.quote_rows.row_count() == model.len() {
        for (i, row) in model.into_iter().enumerate() {
            win.quote_rows.set_row_data(i, row);
        }
    } else {
        win.quote_rows.set_vec(model);
    }

    // 列宽 / 行高按生效配置（与旧 ui() 同口径）
    let cols = columns_for_font(tick.has_seal, tick.app_cfg.font_size);
    let mut right = 0.0;
    let mut col_rights = Vec::with_capacity(cols.len());
    for w in &cols {
        right += *w;
        col_rights.push(right);
    }
    ui.set_col_name_right(col_rights[0]);
    ui.set_col_price_right(col_rights[1]);
    ui.set_col_change_right(col_rights[2]);
    if col_rights.len() > 3 {
        ui.set_col_seal_right(col_rights[3]);
    }
    ui.set_col_dark_right(col_rights[col_rights.len() - 1]);
    ui.set_row_height(settings_logic::effective_row_height(tick.app_cfg.font_size));
    ui.set_has_seal(tick.has_seal);

    // M4：字体族接线（配置位 + STOCK_APP_FONT env 覆盖；每拍设置，热重载立即生效）
    ui.set_font_family(SharedString::from(resolve_font_family(&tick.app_cfg)));

    // 玻璃底色：alpha = 128 + 127 * transparency/100（compute_background_alpha 同式）
    let alpha = (128.0 + 127.0 * tick.app_cfg.transparency as f32 / 100.0).clamp(128.0, 255.0);
    ui.set_bg_color(slint::Color::from_argb_u8(alpha as u8, 30, 30, 30));

    // 涨跌家数条分段宽度（无数据时整条红，与 render::paint_breadth 同语义）
    let b = tick.breadth;
    if b.total == 0 {
        ui.set_breadth_up_w(ui.window().size().width as f32 / ui.window().scale_factor());
        ui.set_breadth_flat_w(0.0);
        ui.set_breadth_down_w(0.0);
    } else {
        let total = b.total as f32;
        let w = ui.window().size().width as f32 / ui.window().scale_factor();
        ui.set_breadth_up_w(w * b.up as f32 / total);
        ui.set_breadth_flat_w(w * b.flat as f32 / total);
        ui.set_breadth_down_w(w * b.down as f32 / total);
    }
}

/// tick 驱动的窗口状态变更：行情条右键「显示主界面」→ 取消隐藏并聚焦
fn apply_tick(ui: &MainWindowUi, tick: &SlintTick) {
    if tick.show_main {
        let _ = ui.window().show();
        // Slint 1.19 无 focus API：显示后由 OS 激活窗口（顺序同 restore_steps 先 Show）
        ui.window().request_redraw();
    }
    if tick.hide_pending {
        let _ = ui.window().hide();
    }
}

/// 窗口尺寸跟随当前页内容（分页后窗口不再随自选股总数长高；限流 150ms）
fn sync_window_size(ui: &MainWindowUi, tick: &SlintTick, win: &mut WinState) {
    let per_page = tick.app_cfg.main_per_page.max(1) as usize;
    let n = tick.rows.len().min(per_page).max(1);
    let (w, h) = window_size_capped(n, tick.has_seal, 720.0);
    let extra =
        (settings_logic::effective_row_height(tick.app_cfg.font_size) - ROW_HEIGHT) * n as f32;
    let want = (w, (h + extra.max(0.0)).min(720.0));

    let needs = (want.0 - win.last_size.0).abs() > 0.5 || (want.1 - win.last_size.1).abs() > 0.5;
    if !needs {
        return;
    }
    if let Some(t) = win.last_resize {
        if t.elapsed() < Duration::from_millis(150) {
            return;
        }
    }
    win.last_resize = Some(Instant::now());
    win.last_size = want;
    ui.window()
        .set_size(slint::LogicalSize::new(want.0, want.1));
}

/// 主窗移动后防抖保存位置（1s；负坐标保留，副屏合法）
fn maybe_save_window_pos(ui: &MainWindowUi, win: &mut WinState, app: &Arc<Mutex<StockApp>>) {
    // 2026-12-15 实机修复：隐藏期间 Slint position() 返回 -21333 哨兵，
    // 原实现照单落盘 → 重启后主窗恢复到完全离屏坐标。只在窗口可见时保存，
    // 且拒绝哨兵/极端值（is_plausible_window_pos）。
    if !ui.window().is_visible() {
        return;
    }
    // 直接保存物理像素：跨屏不同 DPI 时不再发生逻辑/物理换算错位。
    let pos = ui.window().position();
    let encoded = (pos.x, pos.y);
    if !crate::window::is_plausible_window_pos(encoded) {
        return;
    }
    if win.last_saved_pos == Some(encoded) {
        return;
    }
    if win
        .last_pos_save
        .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
    {
        return;
    }
    win.last_pos_save = Some(Instant::now());
    win.last_saved_pos = Some(encoded);
    if let Ok(mut a) = app.lock() {
        a.set_window_pos(encoded.0, encoded.1);
    }
}

/// 主界面轮播分页（与 app::main_page_bounds 同语义，窗口层切片用）
/// 把逻辑坐标收敛到虚拟桌面（物理像素 → 逻辑像素换算）。
/// 非 Windows / 取不到屏幕矩形时原样返回（纯函数 clamp 的调用方注入模式）。
fn clamp_pos_to_virtual_screen(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    #[cfg(windows)]
    {
        use crate::win32::GetSystemMetrics;
        // SM_XVIRTUALSCREEN=76 / Y=77 / CX=78 / CY=79（物理像素）
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(76),
                GetSystemMetrics(77),
                GetSystemMetrics(78),
                GetSystemMetrics(79),
            )
        };
        if vw > 0 && vh > 0 {
            // GetSystemMetrics 返回的就是物理像素，与 window_pos 存储口径一致。
            return crate::window::clamp_window_pos((x, y), (w, h), (vx, vy, vx + vw, vy + vh));
        }
    }
    let _ = (w, h);
    (x, y)
}

fn main_page_bounds_local(total: usize, per_page: usize, page: usize) -> (usize, usize) {
    let per_page = per_page.max(1);
    let pages = total.div_ceil(per_page).max(1);
    let page = page.min(pages - 1);
    (page, pages)
}

/// 封单色：涨封现价色 / 跌封绿 / 无封板灰（照抄 app.rs 旧口径与 taskbar BarRow）
fn seal_color(row: &crate::model::Row) -> slint::Color {
    use stock_core::SealKind;
    match row.seal_kind {
        Some(SealKind::Up) => hex_color(row.color_hex),
        Some(SealKind::Down) => hex_color("#27ae60"),
        None => hex_color("#888888"),
    }
}

/// hex 字符串 → slint::Color（解析失败回落中性灰，与 render::hex 同容错）
fn hex_color(h: &str) -> slint::Color {
    let s = h.trim_start_matches('#');
    if s.len() < 6 {
        return slint::Color::from_rgb_u8(136, 136, 136);
    }
    let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(136);
    let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(136);
    let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(136);
    slint::Color::from_rgb_u8(r, g, b)
}
