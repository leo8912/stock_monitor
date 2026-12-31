//! GPUI 设置窗（用户 2026-12-18 授权迁移）。
//!
//! 真实业务：配置自动保存、自选股增删/撤销/排序、代码候选、设置搜索。
//! 视觉沿用 stock-app 的石墨暗色与克制蓝；GPUI 原生 DirectWrite + D3D11 渲染，
//! Blurred 窗口背景给轻雾玻璃提供真实透底。主窗、设置窗与行情条统一由 GPUI 绘制。

use crate::gpui_theme as theme;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    actions, div, prelude::*, px, rgb, rgba, size, AnyElement, App, Bounds, Context, Entity,
    FontWeight, KeyBinding, QuitMode, Render, SharedString, Subscription, TaskExt,
    TextRenderingMode, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

use crate::config::AppConfig;
use crate::gpui_input::{bind_keys, InputEvent, TextInput};

actions!(settings, [Close]);

/// 绑定设置窗快捷键：Esc 复用输入框的 Escape 动作（输入框有内容时先清空，
/// 为空或焦点不在输入框时冒泡到根节点关闭窗口）；Ctrl+W 直接关闭。
fn bind_settings_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", crate::gpui_input::Escape, Some("SettingsWindow")),
        KeyBinding::new("ctrl-w", Close, Some("SettingsWindow")),
    ]);
}

const STATUS_DEFAULT: &str = "修改会自动保存，立即生效";
const FONT_UI: &str = theme::FONT_UI;

fn gpui_family(configured: &str) -> SharedString {
    match configured.trim() {
        "微软雅黑" | "" => FONT_UI.into(),
        "宋体" => "SimSun".into(),
        "黑体" => "SimHei".into(),
        other => other.into(),
    }
}

// ── 纯逻辑：设置步进、搜索索引 ──────────────────────────────────────────

fn stepped_value(key: &str, cur: i64, delta: i32) -> Option<i64> {
    let (min, max) = match key {
        "font_size" => (8, 32),
        "transparency" => (0, 100),
        "main_per_page" | "taskbar_per_page" => (1, 20),
        "main_carousel_interval" | "taskbar_carousel_interval" => (1, 60),
        "seal_alert_window" => (30, 900),
        "seal_alert_cooldown" => (0, 3600),
        "seal_alert_min_seal_duration" => (0, 900),
        _ => return None,
    };
    Some((cur + i64::from(delta)).clamp(min, max))
}

fn current_value(cfg: &AppConfig, key: &str) -> Option<i64> {
    Some(match key {
        "font_size" => i64::from(cfg.font_size),
        "transparency" => i64::from(cfg.transparency),
        "main_per_page" => i64::from(cfg.main_per_page),
        "taskbar_per_page" => i64::from(cfg.taskbar_per_page),
        "main_carousel_interval" => cfg.main_carousel_interval as i64,
        "taskbar_carousel_interval" => cfg.taskbar_carousel_interval as i64,
        "seal_alert_window" => cfg.seal_alert_window as i64,
        "seal_alert_cooldown" => cfg.seal_alert_cooldown as i64,
        "seal_alert_min_seal_duration" => cfg.seal_alert_min_seal_duration as i64,
        _ => return None,
    })
}

fn apply_value(cfg: &mut AppConfig, key: &str, value: i64) {
    match key {
        "font_size" => cfg.font_size = value as u8,
        "transparency" => cfg.transparency = value as u8,
        "main_per_page" => cfg.main_per_page = value as u32,
        "taskbar_per_page" => cfg.taskbar_per_page = value as u32,
        "main_carousel_interval" => cfg.main_carousel_interval = value as u64,
        "taskbar_carousel_interval" => cfg.taskbar_carousel_interval = value as u64,
        "seal_alert_window" => cfg.seal_alert_window = value as u64,
        "seal_alert_cooldown" => cfg.seal_alert_cooldown = value as u64,
        "seal_alert_min_seal_duration" => cfg.seal_alert_min_seal_duration = value as u64,
        _ => {}
    }
}

#[derive(Debug, Clone, Copy)]
struct SettingEntry {
    page: usize,
    title: &'static str,
    path: &'static str,
    keywords: &'static str,
}

const SETTINGS_INDEX: &[SettingEntry] = &[
    SettingEntry {
        page: 0,
        title: "自选股列表",
        path: "自选股",
        keywords: "自选股 股票 关注列表 添加 删除 撤销 拖拽 排序 代码 名称 拼音 watchlist",
    },
    SettingEntry {
        page: 0,
        title: "添加自选股",
        path: "自选股",
        keywords: "添加 自选股 代码 名称 拼音 候选 搜索 add watch",
    },
    SettingEntry {
        page: 1,
        title: "主界面 · 每页个数",
        path: "常规 › 主界面",
        keywords: "主界面 每页 个数 行数 只数 分页 main_per_page",
    },
    SettingEntry {
        page: 1,
        title: "主界面 · 切换间隔",
        path: "常规 › 主界面",
        keywords: "主界面 轮播 翻页 切换 间隔 秒 main_carousel_interval",
    },
    SettingEntry {
        page: 1,
        title: "任务栏 · 启用行情",
        path: "常规 › 任务栏行情",
        keywords: "任务栏 行情条 启用 显示 开关 taskbar_quote_enabled",
    },
    SettingEntry {
        page: 1,
        title: "任务栏 · 每页个数",
        path: "常规 › 任务栏行情",
        keywords: "任务栏 行情条 每页 个数 只数 分页 taskbar_per_page",
    },
    SettingEntry {
        page: 1,
        title: "任务栏 · 切换间隔",
        path: "常规 › 任务栏行情",
        keywords: "任务栏 行情条 轮播 切换 间隔 秒 taskbar_carousel_interval",
    },
    SettingEntry {
        page: 1,
        title: "开机自动启动",
        path: "常规 › 启动",
        keywords: "开机自动启动 开机启动 开机 自动 启动 自启 登录 Windows autostart startup",
    },
    SettingEntry {
        page: 2,
        title: "界面字号",
        path: "外观 › 显示",
        keywords: "界面 字号 字体大小 字体 大小 文字 缩放 font_size",
    },
    SettingEntry {
        page: 2,
        title: "不透明度",
        path: "外观 › 显示",
        keywords: "透明度 不透明 背景 透明 玻璃 opacity transparency",
    },
    SettingEntry {
        page: 2,
        title: "字体族",
        path: "外观 › 字体",
        keywords: "字体族 字体 中文 微软雅黑 黑体 宋体 Segoe UI family font_family",
    },
    SettingEntry {
        page: 2,
        title: "行情预览",
        path: "外观 › 行情预览",
        keywords: "预览 行情 名称 数字 涨跌 颜色 对齐 preview",
    },
    SettingEntry {
        page: 3,
        title: "封单骤降提醒",
        path: "提醒 › 封单提醒",
        keywords: "封单 骤降 提醒 预警 弹窗 开关 seal_alert_enabled",
    },
    SettingEntry {
        page: 3,
        title: "开板立即提醒",
        path: "提醒 › 封单提醒",
        keywords: "开板 立即 提醒 预警 冷却 seal_alert_open_board",
    },
    SettingEntry {
        page: 3,
        title: "AI 解读",
        path: "提醒 › 封单提醒",
        keywords: "ai 解读 分析 模型 封单 ai_interpret_enabled",
    },
    SettingEntry {
        page: 3,
        title: "评估窗口",
        path: "提醒 › 高级参数",
        keywords: "高级 参数 评估 窗口 秒 seal_alert_window",
    },
    SettingEntry {
        page: 3,
        title: "提醒冷却",
        path: "提醒 › 高级参数",
        keywords: "高级 参数 提醒 冷却 间隔 秒 seal_alert_cooldown",
    },
    SettingEntry {
        page: 3,
        title: "封板时长门槛",
        path: "提醒 › 高级参数",
        keywords: "高级 参数 封板 时长 门槛 持续 秒 seal_alert_min_seal_duration",
    },
    SettingEntry {
        page: 4,
        title: "历史通知消息",
        path: "历史通知",
        keywords: "历史 通知 消息 提醒 记录 指标 背离 indicator history",
    },
    SettingEntry {
        page: 5,
        title: "检查更新",
        path: "关于 › 更新",
        keywords: "检查 更新 版本 升级 update version",
    },
    SettingEntry {
        page: 5,
        title: "版本信息",
        path: "关于",
        keywords: "版本 关于 信息 version about",
    },
];

fn search_entries(query: &str) -> Vec<&'static SettingEntry> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(|token| token.to_lowercase())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    SETTINGS_INDEX
        .iter()
        .filter(|entry| {
            let haystack =
                format!("{} {} {}", entry.title, entry.path, entry.keywords).to_lowercase();
            tokens.iter().all(|token| haystack.contains(token))
        })
        .take(6)
        .collect()
}

// ── 小型视觉构件 ──────────────────────────────────────────────────────

fn text_base(s: impl Into<SharedString>) -> gpui::Div {
    div().child(s.into()).font_family(FONT_UI)
}

fn page_header(title: &'static str, subtitle: &'static str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pb(px(18.0))
        .child(
            text_base(title)
                .text_size(px(26.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::TEXT_STRONG)),
        )
        .child(
            text_base(subtitle)
                .text_size(px(12.0))
                .text_color(rgb(theme::TEXT_SECONDARY)),
        )
}

fn section_title(title: &'static str) -> impl IntoElement {
    div().pt(px(6.0)).pb(px(8.0)).child(
        text_base(title)
            .text_size(px(12.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(theme::TEXT_SECONDARY)),
    )
}

fn group(rows: Vec<AnyElement>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(12.0))
        .bg(rgba(theme::SURFACE_CARD))
        .border_1()
        .border_color(rgba(theme::OVERLAY_10))
        .overflow_hidden()
        .children(rows)
}

fn setting_row(
    label: &'static str,
    sub: &'static str,
    control: AnyElement,
    divider: bool,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(60.0))
        .px(px(16.0))
        .gap(px(14.0))
        .when(divider, |s| {
            s.border_b_1().border_color(rgba(theme::OVERLAY_07))
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    text_base(label)
                        .text_size(px(13.0))
                        .text_color(rgb(theme::TEXT_PRIMARY)),
                )
                .child(
                    text_base(sub)
                        .text_size(px(11.0))
                        .text_color(rgb(theme::TEXT_MUTED)),
                ),
        )
        .child(control)
}

// ── 应用状态与业务操作 ────────────────────────────────────────────────

/// 历史页的统一行：指标观察（indicator_lab.sqlite 的结构化确认记录）与
/// 桌面推送（notifications.sqlite 的封单预警 / AI 解读弹出记录）合并后的条目。
/// created_at 同为 %Y-%m-%d %H:%M:%S 格式，字典序即时间序。
#[derive(Clone, Debug)]
struct HistoryEntry {
    created_at: String,
    kind_label: &'static str,
    instrument: String,
    message: String,
    meta: String,
}

type HistoryData = Result<Vec<HistoryEntry>, String>;

/// 历史通知的界面缓存：只在进入页面或显式刷新时后台读取一次，渲染只读快照。
/// 用代次拒绝迟到的旧请求，连续点刷新不会让旧结果覆盖新结果。
#[derive(Default)]
struct HistoryState {
    generation: u64,
    loading: bool,
    loaded: Option<HistoryData>,
}

impl HistoryState {
    fn begin_load(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.generation
    }

    fn finish(&mut self, generation: u64, result: HistoryData) -> bool {
        if generation != self.generation {
            return false;
        }
        self.loading = false;
        self.loaded = Some(result);
        true
    }
}

fn display_instrument(name: &str, symbol: &str) -> String {
    if name.trim().is_empty() {
        symbol.to_string()
    } else {
        format!("{name} · {symbol}")
    }
}

/// 合并两个历史来源并按记录时间倒序排列，最多 200 条，与旧版展示上限一致。
fn merge_history_entries(
    notices: &[stock_core::indicator_journal::IndicatorNotice],
    pushes: &[stock_core::notification_journal::NotificationRecord],
) -> Vec<HistoryEntry> {
    let mut entries: Vec<HistoryEntry> = Vec::with_capacity(notices.len() + pushes.len());
    for n in notices {
        entries.push(HistoryEntry {
            created_at: n.created_at.clone(),
            kind_label: "指标观察",
            instrument: display_instrument(&n.name, &n.symbol),
            message: n.message.clone(),
            meta: format!(
                "确认日 {} · 记录于 {} · 规则 {}",
                n.signal_date, n.created_at, n.rule_version
            ),
        });
    }
    for p in pushes {
        entries.push(HistoryEntry {
            created_at: p.created_at.clone(),
            kind_label: p.kind.label(),
            instrument: display_instrument(&p.name, &p.symbol),
            message: if p.title.trim().is_empty() {
                p.message.clone()
            } else {
                format!("{}\n{}", p.title, p.message)
            },
            meta: format!("记录于 {}", p.created_at),
        });
    }
    entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    entries.truncate(200);
    entries
}

fn load_history(indicator_path: &std::path::Path, push_path: &std::path::Path) -> HistoryData {
    let notices = stock_core::indicator_journal::IndicatorJournal::open(indicator_path)
        .and_then(|journal| journal.recent(200))
        .map_err(|error| error.to_string())?;
    let pushes = stock_core::notification_journal::NotificationJournal::open(push_path)
        .and_then(|journal| journal.recent(200))
        .map_err(|error| error.to_string())?;
    Ok(merge_history_entries(&notices, &pushes))
}

struct SettingsApp {
    page: usize,
    cfg: AppConfig,
    store: Option<stock_core::StockStore>,
    names: HashMap<String, String>,
    watch: Vec<String>,
    candidates: Vec<(String, String)>,
    last_candidate_query: String,
    advanced: bool,
    /// 开机启动状态每次从注册表读取，不在配置文件中保存副本。
    autostart: bool,
    status: String,
    update_status: String,
    /// 在线更新：检查 / 下载安装进行中（按钮防重入）。
    update_busy: bool,
    /// 泵活性：Checked / Done 事件处理后置 false，泵循环随之退出。
    update_pumping: bool,
    /// 检查到的新版本；非空时关于页出现「下载并安装」按钮。
    pending_update: Option<crate::updater::PendingUpdate>,
    /// 后台更新线程 → UI 的进度事件队列（泵每 200ms 抽干）。
    update_events: Arc<Mutex<Vec<crate::updater::ProgressEvent>>>,
    undo: Option<(String, usize)>,
    undo_visible: bool,
    undo_gen: u64,
    search_input: Entity<TextInput>,
    watch_input: Entity<TextInput>,
    history: HistoryState,
    _subscriptions: Vec<Subscription>,
}

impl SettingsApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let search_input = cx.new(|cx| TextInput::new(cx, "搜索设置"));
        let watch_input = cx.new(|cx| TextInput::new(cx, "代码 / 名称 / 拼音，如 600519 或 茅台"));
        let cfg = crate::config::load();
        let watch = crate::app::load_watchlist();
        let store =
            stock_core::StockStore::open_read_only(crate::config::data_dir().join("stocks.db"))
                .ok();
        let names: HashMap<String, String> = store
            .as_ref()
            .and_then(|s| s.all().ok())
            .map(|rows| rows.into_iter().map(|r| (r.code, r.name)).collect())
            .unwrap_or_default();

        let (autostart, startup_error) = match crate::autostart::is_enabled() {
            Ok(enabled) => (enabled, None),
            Err(error) => {
                let message = format!("读取开机启动失败：{error}");
                crate::trace_log(&message);
                (false, Some(message))
            }
        };
        let mut this = Self {
            page: 0,
            cfg,
            store,
            names,
            watch,
            candidates: Vec::new(),
            last_candidate_query: String::new(),
            advanced: false,
            autostart,
            status: startup_error.unwrap_or_else(|| STATUS_DEFAULT.to_string()),
            update_status: String::new(),
            update_busy: false,
            update_pumping: false,
            pending_update: None,
            update_events: Arc::new(Mutex::new(Vec::new())),
            undo: None,
            undo_visible: false,
            undo_gen: 0,
            search_input: search_input.clone(),
            watch_input: watch_input.clone(),
            history: HistoryState::default(),
            _subscriptions: Vec::new(),
        };

        let subs = vec![
            cx.subscribe(&search_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.submit_search(cx);
                }
            }),
            cx.subscribe(&watch_input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.submit_watch(cx);
                }
            }),
            cx.subscribe(
                &watch_input,
                |this, _, event: &InputEvent, cx| match event {
                    InputEvent::EscapeCleared => {
                        this.candidates.clear();
                        this.last_candidate_query = String::new();
                        cx.notify();
                    }
                    InputEvent::EscapeEmpty => cx.quit(),
                    InputEvent::Submit => {}
                },
            ),
            cx.observe(&watch_input, |this, _, cx| {
                this.watch_changed(cx);
                cx.notify();
            }),
            cx.subscribe(&search_input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::EscapeEmpty) {
                    cx.quit();
                }
            }),
            cx.observe(&search_input, |_this, _, cx| cx.notify()),
        ];
        this._subscriptions = subs;

        #[cfg(windows)]
        {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(280))
                    .await;
                let _ = this.update(cx, |_this, cx| {
                    crate::taskbar::present_settings_window();
                    cx.notify();
                });
            })
            .detach();
        }
        this
    }

    fn watch_changed(&mut self, cx: &mut Context<Self>) {
        let query = self.watch_input.read(cx).content.trim().to_string();
        if query == self.last_candidate_query {
            return;
        }
        self.last_candidate_query = query.clone();
        self.candidates.clear();
        if query.is_empty() {
            return;
        }
        if let Some(store) = self.store.as_ref() {
            if let Ok(found) = store.search(&query, 8) {
                self.candidates = found.into_iter().map(|r| (r.code, r.name)).collect();
            }
        }
    }

    /// Esc 语义（2026-12-29 用户指定）：输入框有内容时先清空（由 TextInput 处理，
    /// 不冒泡到这里）；输入框已空或焦点不在输入框时，Esc 冒泡到这里关闭设置窗。
    fn on_escape(
        &mut self,
        _: &crate::gpui_input::Escape,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.remove_window();
    }

    fn on_close(&mut self, _: &Close, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn submit_search(&mut self, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).content.to_string();
        if let Some(entry) = search_entries(&query).first().copied() {
            self.search_input
                .update(cx, |input, cx| input.clear_plain(cx));
            self.select_page(entry.page, cx);
        }
    }

    /// 所有页面切换都走这里。历史页在进入时后台读取一次，不在每帧渲染时碰数据库。
    fn select_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page;
        if page == 4 {
            self.refresh_history(cx);
        } else {
            cx.notify();
        }
    }

    fn refresh_history(&mut self, cx: &mut Context<Self>) {
        let generation = self.history.begin_load();
        let indicator_path = crate::config::data_dir().join("indicator_lab.sqlite");
        let push_path = crate::config::data_dir().join("notifications.sqlite");
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { load_history(&indicator_path, &push_path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.history.finish(generation, result) {
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn submit_watch(&mut self, cx: &mut Context<Self>) {
        let raw = self.watch_input.read(cx).content.trim().to_string();
        let code = self
            .candidates
            .first()
            .map(|(code, _)| code.clone())
            .unwrap_or(raw);
        if !code.is_empty() {
            self.add_code(&code, cx);
        }
    }

    fn add_code(&mut self, raw: &str, cx: &mut Context<Self>) {
        let Some(code) = crate::model::normalize_code(raw) else {
            self.status = "请输入有效的股票代码".to_string();
            cx.notify();
            return;
        };
        if self.watch.contains(&code) {
            self.status = format!("{code} 已在自选列表中");
            cx.notify();
            return;
        }
        self.watch.push(code);
        self.save_watchlist(cx);
        self.candidates.clear();
        self.last_candidate_query = String::new();
        self.watch_input
            .update(cx, |input, cx| input.clear_plain(cx));
        cx.notify();
    }

    fn save_watchlist(&mut self, cx: &mut Context<Self>) {
        match crate::app::save_watchlist(&self.watch) {
            Ok(()) => self.status = STATUS_DEFAULT.to_string(),
            Err(e) => {
                let msg = format!("自选股保存失败：{e}；请检查 data 目录权限");
                self.status = msg.clone();
                crate::trace_log(&format!("watchlist save failed: {msg}"));
            }
        }
        cx.notify();
    }

    fn remove_watch(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.watch.len() {
            return;
        }
        let code = self.watch.remove(index);
        self.undo = Some((code.clone(), index));
        self.undo_visible = true;
        self.undo_gen += 1;
        let generation = self.undo_gen;
        self.save_watchlist(cx);
        crate::trace_log("watchlist removed (undo armed)");
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = this.update(cx, |this, cx| {
                if this.undo_gen == generation && this.undo_visible {
                    this.undo = None;
                    this.undo_visible = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn undo_watch(&mut self, cx: &mut Context<Self>) {
        if let Some((code, index)) = self.undo.take() {
            let pos = index.min(self.watch.len());
            self.watch.insert(pos, code);
            self.save_watchlist(cx);
            crate::trace_log("watchlist undo applied");
        }
        self.undo_visible = false;
        self.undo_gen += 1;
        cx.notify();
    }

    fn move_watch(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.watch.len() || to >= self.watch.len() || from == to {
            return;
        }
        let code = self.watch.remove(from);
        self.watch.insert(to, code);
        self.save_watchlist(cx);
        crate::trace_log(&format!("watchlist reordered: {from} -> {to}"));
        cx.notify();
    }

    fn toggle(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if key == "autostart" {
            let target = !self.autostart;
            match crate::autostart::set_enabled(target) {
                Ok(actual) => {
                    self.autostart = actual;
                    self.status = if actual {
                        "已开启开机自动启动".to_string()
                    } else {
                        "已关闭开机自动启动".to_string()
                    };
                    crate::trace_log(&format!("settings_gpui autostart set: {actual}"));
                }
                Err(error) => {
                    let message = format!("开机启动设置失败：{error}");
                    crate::trace_log(&message);
                    self.status = message;
                    self.autostart = crate::autostart::is_enabled().unwrap_or(self.autostart);
                }
            }
            cx.notify();
            return;
        }
        let cfg = &mut self.cfg;
        match key {
            "taskbar_quote_enabled" => cfg.taskbar_quote_enabled = !cfg.taskbar_quote_enabled,
            "taskbar_show_price" => cfg.taskbar_show_price = !cfg.taskbar_show_price,
            "taskbar_show_change" => cfg.taskbar_show_change = !cfg.taskbar_show_change,
            "taskbar_show_dark_flow" => cfg.taskbar_show_dark_flow = !cfg.taskbar_show_dark_flow,
            "taskbar_show_seal" => cfg.taskbar_show_seal = !cfg.taskbar_show_seal,
            "seal_alert_enabled" => cfg.seal_alert_enabled = !cfg.seal_alert_enabled,
            "seal_alert_open_board" => cfg.seal_alert_open_board = !cfg.seal_alert_open_board,
            "ai_interpret_enabled" => cfg.ai_interpret_enabled = !cfg.ai_interpret_enabled,
            _ => return,
        }
        self.commit(key, cx);
    }

    fn toggle_value(cfg: &AppConfig, key: &str) -> bool {
        match key {
            "taskbar_quote_enabled" => cfg.taskbar_quote_enabled,
            "taskbar_show_price" => cfg.taskbar_show_price,
            "taskbar_show_change" => cfg.taskbar_show_change,
            "taskbar_show_dark_flow" => cfg.taskbar_show_dark_flow,
            "taskbar_show_seal" => cfg.taskbar_show_seal,
            "seal_alert_enabled" => cfg.seal_alert_enabled,
            "seal_alert_open_board" => cfg.seal_alert_open_board,
            "ai_interpret_enabled" => cfg.ai_interpret_enabled,
            _ => false,
        }
    }

    fn step(&mut self, key: &'static str, delta: i32, cx: &mut Context<Self>) {
        let Some(cur) = current_value(&self.cfg, key) else {
            return;
        };
        let Some(next) = stepped_value(key, cur, delta) else {
            return;
        };
        if next == cur {
            return;
        }
        apply_value(&mut self.cfg, key, next);
        self.commit(key, cx);
    }

    fn set_font_family(&mut self, family: &'static str, cx: &mut Context<Self>) {
        if self.cfg.font_family == family {
            return;
        }
        self.cfg.font_family = family.to_string();
        self.commit("font_family", cx);
    }

    /// 合并写回：只覆盖设置窗管理的字段，不覆盖主进程写的 window_pos 等。
    fn commit(&mut self, what: &str, cx: &mut Context<Self>) {
        self.cfg.sanitize();
        let _lock = crate::config::ConfigLock::acquire();
        let mut merged = match std::fs::read_to_string(crate::config::config_path()) {
            Ok(text) => match serde_json::from_str::<AppConfig>(&text) {
                Ok(mut disk) => {
                    disk.sanitize();
                    disk
                }
                Err(_) => self.cfg.clone(),
            },
            Err(_) => self.cfg.clone(),
        };
        let cfg = &self.cfg;
        merged.taskbar_quote_enabled = cfg.taskbar_quote_enabled;
        merged.taskbar_show_price = cfg.taskbar_show_price;
        merged.taskbar_show_change = cfg.taskbar_show_change;
        merged.taskbar_show_dark_flow = cfg.taskbar_show_dark_flow;
        merged.taskbar_show_seal = cfg.taskbar_show_seal;
        merged.seal_alert_enabled = cfg.seal_alert_enabled;
        merged.seal_alert_open_board = cfg.seal_alert_open_board;
        merged.ai_interpret_enabled = cfg.ai_interpret_enabled;
        merged.font_family = cfg.font_family.clone();
        merged.font_size = cfg.font_size;
        merged.transparency = cfg.transparency;
        merged.main_per_page = cfg.main_per_page;
        merged.main_carousel_interval = cfg.main_carousel_interval;
        merged.taskbar_per_page = cfg.taskbar_per_page;
        merged.taskbar_carousel_interval = cfg.taskbar_carousel_interval;
        merged.seal_alert_window = cfg.seal_alert_window;
        merged.seal_alert_cooldown = cfg.seal_alert_cooldown;
        merged.seal_alert_min_seal_duration = cfg.seal_alert_min_seal_duration;
        merged.sanitize();
        self.cfg = merged;
        match crate::config::save(&self.cfg) {
            Ok(()) => {
                self.status = STATUS_DEFAULT.to_string();
                crate::trace_log(&format!("settings_gpui auto-saved: {what}"));
            }
            Err(e) => {
                let msg = format!("保存失败（{what}）：{e}；请检查 data 目录权限");
                self.status = msg.clone();
                crate::trace_log(&format!("settings_gpui save FAILED: {msg}"));
            }
        }
        cx.notify();
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_pumping = true;
        self.pending_update = None;
        self.update_status = format!(
            "当前版本 {}；正在检查更新…",
            crate::build_version::BUILD_VERSION
        );
        cx.notify();
        let events = Arc::clone(&self.update_events);
        std::thread::spawn(move || {
            let result = crate::updater::check_latest_release();
            if let Ok(mut q) = events.lock() {
                q.push(crate::updater::ProgressEvent::Checked(result));
            }
        });
        self.start_update_pump(cx);
    }

    /// 下载并安装检查到的新版本：后台线程跑完整流程，泵把进度回填到状态行。
    fn start_download_and_install(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_update.clone() else {
            return;
        };
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_pumping = true;
        self.update_status = format!("准备更新 {}…", pending.version);
        crate::trace_log(&format!(
            "settings_gpui update: start download {}",
            pending.version
        ));
        cx.notify();
        let events = Arc::clone(&self.update_events);
        std::thread::spawn(move || {
            crate::updater::download_and_install(&pending, &events);
        });
        self.start_update_pump(cx);
    }

    /// 200ms 泵：抽干进度队列 → 状态行；Checked / Done 后停泵。
    /// 成功安装后延迟 1.5s 退出设置进程，由安装脚本负责重启主程序。
    fn start_update_pump(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let batch = match this.update(cx, |this, _cx| {
                this.update_events
                    .lock()
                    .map(|mut q| q.drain(..).collect::<Vec<_>>())
                    .unwrap_or_default()
            }) {
                Ok(batch) => batch,
                Err(_) => break,
            };
            let mut quit_success = false;
            let alive = this
                .update(cx, |this, cx| {
                    for event in batch {
                        match event {
                            crate::updater::ProgressEvent::Msg(msg) => {
                                this.update_status = msg;
                            }
                            crate::updater::ProgressEvent::Checked(result) => {
                                this.update_busy = false;
                                this.update_pumping = false;
                                match result {
                                    Ok(Some(pending)) => {
                                        crate::trace_log(&format!(
                                            "settings_gpui update: found {}",
                                            pending.version
                                        ));
                                        this.update_status = format!(
                                            "发现新版本 {}（当前 {}）",
                                            pending.version,
                                            crate::build_version::BUILD_VERSION
                                        );
                                        this.pending_update = Some(pending);
                                    }
                                    Ok(None) => {
                                        this.update_status = format!(
                                            "已是最新版本 {}",
                                            crate::build_version::BUILD_VERSION
                                        );
                                    }
                                    Err(e) => {
                                        this.update_status = format!("检查更新失败：{e}");
                                    }
                                }
                            }
                            crate::updater::ProgressEvent::Done(result) => {
                                this.update_busy = false;
                                this.update_pumping = false;
                                match result {
                                    Ok(msg) => {
                                        this.update_status = msg;
                                        quit_success = true;
                                    }
                                    Err(e) => {
                                        this.update_status = format!("更新失败：{e}");
                                    }
                                }
                            }
                        }
                    }
                    cx.notify();
                })
                .is_ok();
            if !alive {
                break;
            }
            if quit_success {
                // 给用户留出看清提示的时间，随后由安装脚本重启主程序。
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let _ = this.update(cx, |_, cx| cx.quit());
                break;
            }
            if !this
                .update(cx, |this, _cx| this.update_pumping)
                .unwrap_or(false)
            {
                break;
            }
        })
        .detach();
    }

    // ── 控件 ────────────────────────────────────────────────────────

    fn step_button(
        &self,
        cx: &mut Context<Self>,
        key: &'static str,
        delta: i32,
        label: &'static str,
    ) -> AnyElement {
        div()
            .id(SharedString::from(format!("step-{key}-{delta}")))
            .flex()
            .items_center()
            .justify_center()
            .w(px(30.0))
            .h(px(28.0))
            .rounded(px(7.0))
            .cursor_pointer()
            .text_color(rgb(theme::TEXT_CONTROL))
            .text_size(px(14.0))
            .hover(|s| s.bg(rgba(theme::OVERLAY_10)))
            .on_click(cx.listener(move |this, _, _, cx| this.step(key, delta, cx)))
            .child(label)
            .into_any_element()
    }

    fn stepper(&self, cx: &mut Context<Self>, key: &'static str, value: i64) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(30.0))
            .rounded(px(9.0))
            .bg(rgba(theme::OVERLAY_05))
            .border_1()
            .border_color(rgba(theme::OVERLAY_08))
            .child(self.step_button(cx, key, -1, "−"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(48.0))
                    .text_size(px(13.0))
                    .text_color(rgb(theme::TEXT_STRONG))
                    .child(value.to_string()),
            )
            .child(self.step_button(cx, key, 1, "+"))
            .into_any_element()
    }

    fn stepper_row(
        &self,
        cx: &mut Context<Self>,
        key: &'static str,
        label: &'static str,
        sub: &'static str,
        divider: bool,
    ) -> impl IntoElement {
        let value = current_value(&self.cfg, key).unwrap_or(0);
        let control = self.stepper(cx, key, value);
        setting_row(label, sub, control, divider)
    }

    fn toggle_row(
        &self,
        cx: &mut Context<Self>,
        key: &'static str,
        label: &'static str,
        sub: &'static str,
        divider: bool,
    ) -> impl IntoElement {
        let checked = if key == "autostart" {
            self.autostart
        } else {
            Self::toggle_value(&self.cfg, key)
        };
        let control = div()
            .id(SharedString::from(format!("toggle-{key}")))
            .flex()
            .items_center()
            .w(px(42.0))
            .h(px(24.0))
            .p(px(2.0))
            .rounded(px(12.0))
            .cursor_pointer()
            .bg(if checked {
                rgb(theme::ACCENT)
            } else {
                rgba(theme::OVERLAY_12)
            })
            .border_1()
            .border_color(if checked {
                rgba(theme::ACCENT_CLEAR)
            } else {
                rgba(theme::OVERLAY_12)
            })
            .when(checked, |s| s.justify_end())
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(key, cx)))
            .child(
                div()
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded(px(9.0))
                    .bg(if checked {
                        rgb(theme::KNOB_CHECKED)
                    } else {
                        rgb(theme::TEXT_SECONDARY)
                    }),
            )
            .into_any_element();
        setting_row(label, sub, control, divider)
    }

    // ── 侧栏与设置搜索 ──────────────────────────────────────────────

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search_input.read(cx).content.to_string();
        let hits: Vec<SettingEntry> = search_entries(&query).into_iter().copied().collect();
        let icons = ["★", "≡", "◐", "♧", "▤", "ⓘ"];
        let labels = ["自选股", "常规", "外观", "提醒", "历史通知", "关于"];
        let mut nav = div().flex().flex_col().gap(px(4.0));
        for (index, label) in labels.iter().enumerate() {
            let active = self.page == index;
            nav = nav.child(
                div()
                    .id(SharedString::from(format!("nav-{index}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(38.0))
                    .pl(px(10.0))
                    .rounded(px(9.0))
                    .cursor_pointer()
                    .bg(if active {
                        rgba(theme::OVERLAY_08)
                    } else {
                        rgba(theme::OVERLAY_00)
                    })
                    .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search_input.update(cx, |i, cx| i.clear_plain(cx));
                        this.watch_input.update(cx, |i, cx| i.clear_plain(cx));
                        this.select_page(index, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .w(px(3.0))
                            .h(px(16.0))
                            .rounded(px(2.0))
                            .bg(if active {
                                rgb(theme::ACCENT)
                            } else {
                                rgba(theme::ACCENT_CLEAR)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .w(px(18.0))
                            .text_size(px(13.0))
                            .text_color(if active {
                                rgb(theme::ACCENT_SOFT)
                            } else {
                                rgb(theme::TEXT_MUTED)
                            })
                            .child(icons[index]),
                    )
                    .child(
                        text_base(*label)
                            .text_size(px(13.0))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active {
                                rgb(theme::TEXT_STRONG)
                            } else {
                                rgb(theme::TEXT_TAB_IDLE)
                            }),
                    ),
            );
        }

        div()
            .w(px(230.0))
            .h_full()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(14.0))
            .px(px(14.0))
            .pt(px(22.0))
            .pb(px(16.0))
            .bg(rgba(theme::SURFACE_SIDEBAR))
            .border_r_1()
            .border_color(rgba(theme::OVERLAY_06))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .px(px(6.0))
                    .child(
                        text_base("A股行情监控")
                            .text_size(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::TEXT_STRONG)),
                    )
                    .child(
                        text_base("设置")
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_MUTED)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb(theme::TEXT_HINT))
                            .child("⌕"),
                    )
                    .child(div().flex_1().child(self.search_input.clone())),
            )
            .when(!query.trim().is_empty(), |s| {
                s.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .p(px(5.0))
                        .rounded(px(10.0))
                        .bg(rgba(theme::SURFACE_POPOVER))
                        .border_1()
                        .border_color(rgba(theme::OVERLAY_10))
                        .when(hits.is_empty(), |s| {
                            s.px(px(10.0)).py(px(8.0)).child(
                                text_base("没有找到相关设置")
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme::TEXT_MUTED)),
                            )
                        })
                        .children(hits.into_iter().map(|hit| {
                            div()
                                .id(SharedString::from(format!(
                                    "hit-{}-{}",
                                    hit.page, hit.title
                                )))
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .px(px(9.0))
                                .py(px(7.0))
                                .rounded(px(7.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.page = hit.page;
                                    this.search_input.update(cx, |i, cx| i.clear_plain(cx));
                                    cx.notify();
                                }))
                                .child(
                                    text_base(hit.title)
                                        .text_size(px(12.0))
                                        .text_color(rgb(theme::TEXT_PRIMARY)),
                                )
                                .child(
                                    text_base(hit.path)
                                        .text_size(px(10.5))
                                        .text_color(rgb(theme::TEXT_DIM)),
                                )
                        })),
                )
            })
            .child(nav)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .px(px(6.0))
                    .child(
                        text_base(self.status.clone())
                            .text_size(px(10.5))
                            .text_color(
                                if self.status.starts_with("保存失败")
                                    || self.status.starts_with("自选股保存失败")
                                    || self.status.starts_with("读取开机启动失败")
                                    || self.status.starts_with("开机启动设置失败")
                                {
                                    rgb(theme::DANGER)
                                } else {
                                    rgb(theme::TEXT_STATUS)
                                },
                            ),
                    )
                    .child(
                        text_base(format!("版本 {}", crate::build_version::BUILD_VERSION))
                            .text_size(px(10.0))
                            .text_color(rgb(theme::TEXT_VERSION)),
                    ),
            )
    }

    // ── 页面：自选股 ────────────────────────────────────────────────

    fn render_watch(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.watch_input.read(cx).content.to_string();
        let mut left_card = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(12.0))
            .bg(rgba(theme::SURFACE_CARD))
            .border_1()
            .border_color(rgba(theme::OVERLAY_10))
            .child(self.watch_input.clone())
            .child(
                text_base("回车添加精确代码，或点选下方结果")
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_MUTED)),
            );
        if !query.trim().is_empty() {
            if self.candidates.is_empty() {
                left_card = left_card.child(
                    text_base("没找到，试试完整代码或名称")
                        .text_size(px(12.0))
                        .text_color(rgb(theme::TEXT_MUTED))
                        .pt(px(4.0)),
                );
            } else {
                let mut list = div().flex().flex_col().gap(px(4.0)).pt(px(4.0));
                for (code, name) in self.candidates.iter() {
                    let add_code = code.clone();
                    list = list.child(
                        div()
                            .id(SharedString::from(format!("candidate-{code}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .h(px(34.0))
                            .px(px(10.0))
                            .gap(px(12.0))
                            .rounded(px(8.0))
                            .bg(rgba(theme::OVERLAY_04))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(theme::ACCENT_12)))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.add_code(&add_code, cx)),
                            )
                            .child(
                                text_base(code.clone())
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme::TEXT_PRIMARY))
                                    .w(px(78.0)),
                            )
                            .child(
                                text_base(name.clone())
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme::TEXT_SECONDARY))
                                    .flex_1(),
                            ),
                    );
                }
                left_card = left_card.child(list);
            }
        }
        let left = div()
            .flex()
            .flex_col()
            .w(px(310.0))
            .flex_none()
            .gap(px(8.0))
            .child(section_title("添加自选股"))
            .child(left_card);

        let mut list = div()
            .id("watch-list")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_y_scroll();
        if self.watch.is_empty() {
            list = list.child(
                div().p(px(16.0)).child(
                    text_base("还没有自选股，从左侧搜索并添加一只")
                        .text_size(px(12.0))
                        .text_color(rgb(theme::TEXT_MUTED)),
                ),
            );
        }
        for (index, code) in self.watch.iter().enumerate() {
            let name = self.names.get(code).cloned().unwrap_or_default();
            let count = self.watch.len();
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(40.0))
                    .px(px(12.0))
                    .gap(px(8.0))
                    .border_b_1()
                    .border_color(rgba(theme::OVERLAY_05))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_HANDLE))
                            .child("≡"),
                    )
                    .child(
                        text_base(code.clone())
                            .text_size(px(13.0))
                            .text_color(rgb(theme::TEXT_PRIMARY))
                            .w(px(92.0)),
                    )
                    .child(
                        text_base(name)
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_SECONDARY))
                            .flex_1(),
                    )
                    .when(index > 0, |s| {
                        s.child(
                            div()
                                .id(SharedString::from(format!("watch-up-{index}")))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_watch(index, index - 1, cx)
                                }))
                                .child("↑"),
                        )
                    })
                    .when(index + 1 < count, |s| {
                        s.child(
                            div()
                                .id(SharedString::from(format!("watch-down-{index}")))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .text_color(rgb(theme::TEXT_MUTED))
                                .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_watch(index, index + 1, cx)
                                }))
                                .child("↓"),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("watch-remove-{index}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .hover(|s| s.bg(rgba(theme::DANGER_15)))
                            .text_color(rgb(theme::DANGER))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.remove_watch(index, cx)),
                            )
                            .child("×"),
                    ),
            );
        }
        let right = div()
            .flex()
            .flex_col()
            .flex_1()
            .ml(px(18.0))
            .gap(px(8.0))
            .child(section_title("自选股列表"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(120.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme::SURFACE_CARD))
                    .border_1()
                    .border_color(rgba(theme::OVERLAY_10))
                    .overflow_hidden()
                    .child(list),
            )
            .child(
                text_base("用 ↑ ↓ 调整显示顺序，删除后 5 秒内可撤销")
                    .text_size(px(11.0))
                    .text_color(rgb(theme::TEXT_FOOTNOTE)),
            );

        div()
            .flex()
            .flex_col()
            .child(page_header("自选股", "管理关注列表与显示顺序"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .child(left)
                    .child(right),
            )
            .into_any_element()
    }

    // ── 页面：常规 ──────────────────────────────────────────────────

    fn render_regular(&self, cx: &mut Context<Self>) -> AnyElement {
        let main_rows = vec![
            self.stepper_row(
                cx,
                "main_per_page",
                "每页个数",
                "主界面每页显示的股票只数，1–20",
                true,
            )
            .into_any_element(),
            self.stepper_row(
                cx,
                "main_carousel_interval",
                "切换间隔",
                "主界面轮播间隔，秒，1–60",
                false,
            )
            .into_any_element(),
        ];
        let taskbar_rows = vec![
            self.toggle_row(
                cx,
                "taskbar_quote_enabled",
                "启用任务栏行情",
                "在系统任务栏显示滚动行情",
                true,
            )
            .into_any_element(),
            self.stepper_row(
                cx,
                "taskbar_per_page",
                "每页个数",
                "任务栏每页显示的股票只数，1–20",
                true,
            )
            .into_any_element(),
            self.stepper_row(
                cx,
                "taskbar_carousel_interval",
                "切换间隔",
                "任务栏轮播间隔，秒，1–60",
                false,
            )
            .into_any_element(),
        ];
        div()
            .flex()
            .flex_col()
            .child(page_header("常规", "主界面、任务栏与开机启动偏好"))
            .child(section_title("主界面"))
            .child(group(main_rows))
            .child(div().h(px(14.0)))
            .child(section_title("任务栏行情"))
            .child(group(taskbar_rows))
            .child(div().h(px(14.0)))
            .child(section_title("启动"))
            .child(group(vec![self
                .toggle_row(
                    cx,
                    "autostart",
                    "开机自动启动",
                    "登录 Windows 后自动运行 A股行情监控",
                    false,
                )
                .into_any_element()]))
            .into_any_element()
    }

    // ── 页面：外观 ──────────────────────────────────────────────────

    fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let display_rows = vec![
            self.stepper_row(
                cx,
                "font_size",
                "界面字号",
                "8–32，同步影响行情名称与数字",
                true,
            )
            .into_any_element(),
            self.stepper_row(cx, "transparency", "不透明度", "0–100，控制主窗背景", false)
                .into_any_element(),
        ];
        let families = ["微软雅黑", "Segoe UI", "宋体", "黑体"];
        let mut chips = div().flex().flex_row().items_center().gap(px(8.0));
        for family in families {
            let selected = self.cfg.font_family == family;
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("font-chip-{family}")))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(30.0))
                    .px(px(14.0))
                    .rounded(px(15.0))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if selected {
                        rgba(theme::ACCENT_70)
                    } else {
                        rgba(theme::OVERLAY_14)
                    })
                    .bg(if selected {
                        rgba(theme::ACCENT_12)
                    } else {
                        rgba(theme::OVERLAY_02)
                    })
                    .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                    .font_family(gpui_family(family))
                    .text_size(px(12.5))
                    .text_color(if selected {
                        rgb(theme::ACCENT_SOFT)
                    } else {
                        rgb(theme::TEXT_SECONDARY)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_font_family(family, cx)))
                    .child(family),
            );
        }
        let font_row = setting_row(
            "字体族",
            "应用到主行情窗口与当前预览",
            chips.into_any_element(),
            false,
        );

        div()
            .flex()
            .flex_col()
            .child(page_header("外观", "字号、透明度与字体偏好"))
            .child(section_title("显示"))
            .child(group(display_rows))
            .child(div().h(px(14.0)))
            .child(section_title("字体"))
            .child(group(vec![font_row.into_any_element()]))
            .child(div().h(px(14.0)))
            .child(section_title("行情预览"))
            .child(self.preview_card())
            .into_any_element()
    }

    fn preview_card(&self) -> impl IntoElement {
        let size = i64::from(self.cfg.font_size).clamp(11, 18) as f32;
        let family = gpui_family(&self.cfg.font_family);
        let rows = [
            ("贵州茅台", "1,486.20", "+1.28%", theme::SAMPLE_UP),
            ("宁德时代", "246.38", "−0.64%", theme::SAMPLE_DOWN),
            ("中国移动", "107.42", "0.00%", theme::TEXT_DIM),
        ];
        div()
            .flex()
            .flex_col()
            .w_full()
            .px(px(18.0))
            .py(px(12.0))
            .gap(px(3.0))
            .rounded(px(12.0))
            .bg(rgba(theme::SURFACE_BACKDROP))
            .border_1()
            .border_color(rgba(theme::OVERLAY_10))
            .children(rows.into_iter().map(|(name, price, change, color)| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(size + 17.0))
                    .font_family(family.clone())
                    .child(
                        text_base(name)
                            .flex_1()
                            .font_family(family.clone())
                            .text_size(px(size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::TEXT_SUBTITLE)),
                    )
                    .child(
                        text_base(price)
                            .flex_none()
                            .w(px(120.0))
                            .font_family(family.clone())
                            .text_size(px(size))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_TITLE))
                            .text_right(),
                    )
                    .child(
                        text_base(change)
                            .flex_none()
                            .w(px(88.0))
                            .font_family(family.clone())
                            .text_size(px(size))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(color))
                            .text_right(),
                    )
            }))
    }

    // ── 页面：提醒 ──────────────────────────────────────────────────

    fn render_alert(&self, cx: &mut Context<Self>) -> AnyElement {
        let basic = vec![
            self.toggle_row(
                cx,
                "seal_alert_enabled",
                "封单骤降提醒",
                "封单快速缩水时弹窗提醒",
                true,
            )
            .into_any_element(),
            self.toggle_row(
                cx,
                "seal_alert_open_board",
                "开板立即提醒",
                "封板 → 开板时立即提醒，不受冷却限制",
                false,
            )
            .into_any_element(),
            self.toggle_row(
                cx,
                "ai_interpret_enabled",
                "AI 解读",
                "封单预警后追发一条本机 AI 解读，约 10 秒",
                false,
            )
            .into_any_element(),
        ];
        let advanced_toggle = div()
            .id("seal-advanced-toggle")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(46.0))
            .px(px(16.0))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.advanced = !this.advanced;
                cx.notify();
            }))
            .child(
                text_base("高级参数")
                    .text_size(px(13.0))
                    .text_color(rgb(theme::TEXT_BODY)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        text_base("评估窗口、冷却与封板门槛")
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_MUTED)),
                    )
                    .child(
                        text_base(if self.advanced { "▲" } else { "▼" })
                            .text_size(px(11.0))
                            .text_color(rgb(theme::ACCENT_SOFT)),
                    ),
            );
        let advanced_card = div()
            .flex()
            .flex_col()
            .w_full()
            .mt(px(10.0))
            .rounded(px(12.0))
            .bg(rgba(theme::SURFACE_CARD))
            .border_1()
            .border_color(rgba(theme::OVERLAY_10))
            .overflow_hidden()
            .child(
                div()
                    .h(px(46.0))
                    .flex()
                    .items_center()
                    .px(px(16.0))
                    .border_b_1()
                    .border_color(rgba(theme::OVERLAY_07))
                    .child(advanced_toggle),
            )
            .when(self.advanced, |s| {
                s.child(self.stepper_row(cx, "seal_alert_window", "评估窗口", "秒，30–900", true))
                    .child(self.stepper_row(
                        cx,
                        "seal_alert_cooldown",
                        "提醒冷却",
                        "秒，0–3600",
                        true,
                    ))
                    .child(self.stepper_row(
                        cx,
                        "seal_alert_min_seal_duration",
                        "封板时长门槛",
                        "秒，0–900",
                        false,
                    ))
            })
            .when(!self.advanced, |s| {
                s.child(
                    div().h(px(46.0)).flex().items_center().px(px(16.0)).child(
                        text_base("点击展开高级参数")
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_MUTED)),
                    ),
                )
            });

        div()
            .flex()
            .flex_col()
            .child(page_header("提醒", "封单异常变化时及时提醒"))
            .child(section_title("封单提醒"))
            .child(group(basic))
            .child(div().h(px(14.0)))
            .child(advanced_card)
            .into_any_element()
    }

    // ── 页面：历史通知 ──────────────────────────────────────────────

    fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let (summary, rows, placeholder): (String, Vec<AnyElement>, Option<(String, String)>) =
            match &self.history.loaded {
                Some(Ok(entries)) => {
                    let count = entries.len();
                    let rows = entries
                        .iter()
                        .map(|e| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .w_full()
                                .p(px(16.0))
                                .border_b_1()
                                .border_color(rgba(theme::OVERLAY_07))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(12.0))
                                        .child(
                                            text_base(e.instrument.clone())
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(theme::TEXT_PRIMARY)),
                                        )
                                        .child(
                                            text_base(e.kind_label)
                                                .flex_none()
                                                .text_size(px(12.0))
                                                .text_color(rgb(theme::ACCENT_SOFT)),
                                        ),
                                )
                                .child(
                                    text_base(e.message.clone())
                                        .w_full()
                                        .text_size(px(12.0))
                                        .text_color(rgb(theme::TEXT_SECTION)),
                                )
                                .child(
                                    text_base(e.meta.clone())
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme::TEXT_CAPTION)),
                                )
                                .into_any_element()
                        })
                        .collect();
                    let summary = if count == 200 {
                        "已记录 200 条或更多，这里显示最近 200 条".to_string()
                    } else {
                        format!("已记录 {count} 条")
                    };
                    let placeholder = (count == 0).then(|| {
                        (
                            "暂无历史通知".to_string(),
                            "推送与规则确认都会记录在这里，同时弹出一条桌面通知。".to_string(),
                        )
                    });
                    (summary, rows, placeholder)
                }
                Some(Err(error)) => (
                    "读取失败".to_string(),
                    Vec::new(),
                    Some((
                        format!("读取历史通知失败：{error}"),
                        "请点击刷新重试。".to_string(),
                    )),
                ),
                None if self.history.loading => (
                    "正在加载".to_string(),
                    Vec::new(),
                    Some((
                        "正在读取历史通知…".to_string(),
                        "请稍候，读取期间仍可使用其他设置页。".to_string(),
                    )),
                ),
                None => (
                    "尚未加载".to_string(),
                    Vec::new(),
                    Some((
                        "尚未读取历史通知".to_string(),
                        "点击刷新读取本地记录。".to_string(),
                    )),
                ),
            };
        let refresh = div()
            .id("history-refresh")
            .flex()
            .items_center()
            .justify_center()
            .h(px(30.0))
            .px(px(14.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .bg(rgba(theme::OVERLAY_05))
            .border_1()
            .border_color(rgba(theme::OVERLAY_10))
            .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
            .text_size(px(12.0))
            .text_color(rgb(theme::TEXT_TAB))
            .on_click(cx.listener(|this, _, _, cx| this.refresh_history(cx)))
            .child(if self.history.loading {
                "正在读取…"
            } else {
                "刷新"
            });
        let info = div().flex().flex_col().flex_none().w(px(195.0)).gap(px(7.0)).p(px(16.0)).rounded(px(12.0))
            .bg(rgba(theme::SURFACE_CARD)).border_1().border_color(rgba(theme::OVERLAY_10))
            .child(section_title("记录什么")).child(text_base("封单预警、AI 解读两类桌面推送，以及收盘后确认的日线背离。只观察自选股中的沪深京 A 股。").text_size(px(11.5)).text_color(rgb(theme::TEXT_SECONDARY)))
            .child(text_base("推送在弹出的同时写入；背离在主程序取得已收盘日线后确认，同一事件只提醒一次。").text_size(px(11.5)).text_color(rgb(theme::TEXT_SECONDARY)))
            .child(div().h(px(4.0)))
            .child(text_base("这里保存的是提醒记录，不是收益证明，也不构成买卖建议。").text_size(px(11.5)).text_color(rgb(theme::TEXT_MUTED)));
        let list_body = if rows.is_empty() {
            if let Some((title, hint)) = placeholder {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(20.0))
                    .child(
                        text_base(title)
                            .text_size(px(14.0))
                            .text_color(rgb(theme::TEXT_BODY)),
                    )
                    .child(
                        text_base(hint)
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_MUTED)),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            }
        } else {
            div()
                .flex()
                .flex_col()
                .w_full()
                .children(rows)
                .into_any_element()
        };
        let list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .rounded(px(12.0))
            .bg(rgba(theme::SURFACE_CARD))
            .border_1()
            .border_color(rgba(theme::OVERLAY_10))
            .overflow_hidden()
            .child(list_body);
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .justify_between()
                    .gap(px(12.0))
                    .child(page_header(
                        "历史通知",
                        "桌面推送与规则确认的提醒记录，方便回看提醒依据",
                    ))
                    .child(div().pt(px(6.0)).child(refresh)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(16.0))
                    .w_full()
                    .child(info)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap(px(8.0))
                            .child(section_title("通知清单 · 最新在前"))
                            .child(
                                text_base(summary)
                                    .text_size(px(11.5))
                                    .text_color(rgb(theme::TEXT_MUTED)),
                            )
                            .child(div().h(px(4.0)))
                            .child(list),
                    ),
            )
            .into_any_element()
    }

    // ── 页面：关于 ──────────────────────────────────────────────────

    fn render_about(&self, cx: &mut Context<Self>) -> AnyElement {
        let check = div()
            .id("check-update")
            .flex()
            .items_center()
            .justify_center()
            .h(px(32.0))
            .px(px(18.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .bg(rgba(theme::ACCENT_12))
            .border_1()
            .border_color(rgba(theme::ACCENT_45))
            .hover(|s| s.bg(rgba(theme::ACCENT_20)))
            .text_size(px(12.0))
            .text_color(rgb(theme::ACCENT_SOFT))
            .on_click(cx.listener(|this, _, _, cx| this.check_update(cx)))
            .child("检查更新");
        let install = self.pending_update.as_ref().map(|pending| {
            let label = format!("下载并安装 v{}", pending.version);
            div()
                .id("install-update")
                .flex()
                .items_center()
                .justify_center()
                .h(px(32.0))
                .px(px(18.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .bg(rgba(theme::ACCENT_12))
                .border_1()
                .border_color(rgba(theme::ACCENT_45))
                .hover(|s| s.bg(rgba(theme::ACCENT_20)))
                .text_size(px(12.0))
                .text_color(rgb(theme::ACCENT_SOFT))
                .on_click(cx.listener(|this, _, _, cx| this.start_download_and_install(cx)))
                .child(label)
        });
        div()
            .flex()
            .flex_col()
            .child(page_header("关于", "版本信息与更新"))
            .child(section_title("当前版本"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(5.0))
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme::SURFACE_CARD))
                    .border_1()
                    .border_color(rgba(theme::OVERLAY_10))
                    .child(
                        text_base("A股行情监控 stock-app")
                            .text_size(px(16.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme::TEXT_STRONG)),
                    )
                    .child(
                        text_base(format!("版本 {}", crate::build_version::BUILD_VERSION))
                            .text_size(px(12.0))
                            .text_color(rgb(theme::TEXT_MUTED)),
                    )
                    .child(
                        text_base("Rust 桌面行情监控 · GPUI 设置窗")
                            .text_size(px(11.0))
                            .text_color(rgb(theme::TEXT_VERSION)),
                    ),
            )
            .child(div().h(px(16.0)))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(14.0))
                    .child(check)
                    .children(install)
                    .when(!self.update_status.is_empty(), |s| {
                        s.child(
                            text_base(self.update_status.clone())
                                .flex_1()
                                .text_size(px(11.5))
                                .text_color(rgb(theme::TEXT_MUTED)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn undo_banner(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(46.0))
            .px(px(14.0))
            .mt(px(14.0))
            .rounded(px(10.0))
            .bg(rgba(theme::SURFACE_INFO))
            .border_1()
            .border_color(rgba(theme::ACCENT_30))
            .child(
                text_base(format!(
                    "已移除 {}",
                    self.undo
                        .as_ref()
                        .map(|(code, _)| code.as_str())
                        .unwrap_or("")
                ))
                .text_size(px(12.0))
                .text_color(rgb(theme::TEXT_BODY)),
            )
            .child(
                div()
                    .id("undo-remove")
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(theme::OVERLAY_08)))
                    .text_size(px(12.0))
                    .text_color(rgb(theme::ACCENT_SOFT))
                    .on_click(cx.listener(|this, _, _, cx| this.undo_watch(cx)))
                    .child("撤销"),
            )
    }
}

impl Render for SettingsApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let family = gpui_family(&self.cfg.font_family);
        let body = match self.page {
            0 => self.render_watch(cx),
            1 => self.render_regular(cx),
            2 => self.render_appearance(cx),
            3 => self.render_alert(cx),
            4 => self.render_history(cx),
            _ => self.render_about(cx),
        };
        let mut content = div()
            .id("settings-content")
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .px(px(30.0))
            .pt(px(24.0))
            .pb(px(26.0))
            .child(body);
        if self.undo_visible {
            content = content.child(self.undo_banner(cx));
        }
        div()
            .id("settings-root")
            .key_context("SettingsWindow")
            .on_action(cx.listener(Self::on_escape))
            .on_action(cx.listener(Self::on_close))
            .flex()
            .flex_row()
            .size_full()
            .overflow_hidden()
            .rounded(px(14.0))
            .bg(rgba(theme::SURFACE_TOAST))
            .border_1()
            .border_color(rgba(theme::OVERLAY_08))
            .text_color(rgb(theme::TEXT_PRIMARY))
            .font_family(family)
            .child(self.sidebar(cx))
            .child(content)
    }
}

/// 设置窗入口：独立进程（--settings-ui），退出后主进程协调线程自动恢复主窗置顶。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    crate::trace_log("settings_gpui: start");
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            // 先采用 DirectWrite 的灰度抗锯齿；对照结论再决定是否切换 Subpixel。
            cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
            bind_keys(cx);
            bind_settings_keys(cx);
            let bounds = Bounds::centered(None, size(px(1040.0), px(720.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("设置 · A股行情监控".into()),
                        // GPUI 在 Windows 上会把 appears_transparent=true 当作隐藏整个系统标题栏，
                        // 且不会自动绘制按钮；设置窗需要原生最小化/最大化/关闭与系统拖动，
                        // 因此保留系统标题栏。
                        appears_transparent: false,
                        ..Default::default()
                    }),
                    window_background: WindowBackgroundAppearance::Blurred,
                    window_min_size: Some(size(px(880.0), px(600.0))),
                    ..Default::default()
                },
                |_window, cx| cx.new(SettingsApp::new),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    crate::trace_log("settings_gpui: exit");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_merge_sorts_desc_and_truncates() {
        let notices = vec![
            stock_core::indicator_journal::IndicatorNotice {
                id: 2,
                created_at: "2026-12-24 10:00:00".to_string(),
                symbol: "sh600519".to_string(),
                name: "贵州茅台".to_string(),
                kind: stock_core::indicator_lab::DivergenceKind::Bottom,
                signal_date: "2026-12-23".to_string(),
                first_date: "2026-12-19".to_string(),
                second_date: "2026-12-23".to_string(),
                rule_version: "1.2".to_string(),
                message: "RSI 底背离确认".to_string(),
            },
            stock_core::indicator_journal::IndicatorNotice {
                id: 1,
                created_at: "2026-12-24 09:00:00".to_string(),
                symbol: "sz000559".to_string(),
                name: "浪潮海工".to_string(),
                kind: stock_core::indicator_lab::DivergenceKind::Top,
                signal_date: "2026-12-22".to_string(),
                first_date: "2026-12-18".to_string(),
                second_date: "2026-12-22".to_string(),
                rule_version: "1.2".to_string(),
                message: "MACD 顶背离确认".to_string(),
            },
        ];
        let pushes = vec![stock_core::notification_journal::NotificationRecord {
            id: 9,
            created_at: "2026-12-24 11:30:00".to_string(),
            kind: stock_core::notification_journal::PushKind::AiInterpret,
            symbol: "sz000559".to_string(),
            name: "浪潮海工".to_string(),
            title: "🤖 AI解读: 浪潮海工 (sz000559)".to_string(),
            message: "结论：短线分歧加大".to_string(),
        }];
        let entries = merge_history_entries(&notices, &pushes);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].kind_label, "AI解读");
        assert_eq!(entries[0].instrument, "浪潮海工 · sz000559");
        assert_eq!(entries[0].meta, "记录于 2026-12-24 11:30:00");
        assert_eq!(entries[1].kind_label, "指标观察");
        assert!(entries[1].meta.contains("确认日 2026-12-23"));
        assert_eq!(entries[2].kind_label, "指标观察");
        assert!(entries[2].message.contains("顶背离"));
        assert!(merge_history_entries(&[], &[]).is_empty());
    }

    #[test]
    fn stepped_values_are_clamped_per_key() {
        assert_eq!(stepped_value("font_size", 8, -1), Some(8));
        assert_eq!(stepped_value("font_size", 32, 1), Some(32));
        assert_eq!(stepped_value("transparency", 0, -1), Some(0));
        assert_eq!(stepped_value("main_per_page", 20, 1), Some(20));
        assert_eq!(stepped_value("seal_alert_cooldown", 3600, 1), Some(3600));
        assert_eq!(stepped_value("unknown", 1, 1), None);
        let mut cfg = AppConfig::default();
        for key in [
            "font_size",
            "transparency",
            "main_per_page",
            "taskbar_per_page",
            "main_carousel_interval",
            "taskbar_carousel_interval",
            "seal_alert_window",
            "seal_alert_cooldown",
            "seal_alert_min_seal_duration",
        ] {
            let cur = current_value(&cfg, key).expect(key);
            let nxt = stepped_value(key, cur, 1).unwrap();
            apply_value(&mut cfg, key, nxt);
            assert_eq!(current_value(&cfg, key), Some(nxt));
        }
    }

    #[test]
    fn settings_search_matches_title_path_and_keywords() {
        let by_title = search_entries("透明度");
        assert!(by_title
            .iter()
            .any(|hit| hit.page == 2 && hit.title == "不透明度"));
        let by_key = search_entries("taskbar_per_page");
        assert_eq!(by_key.len(), 1);
        assert_eq!(by_key[0].title, "任务栏 · 每页个数");
        let multi = search_entries("字体 大小");
        assert!(multi
            .iter()
            .any(|hit| hit.page == 2 && hit.title == "界面字号"));
        assert!(search_entries("").is_empty());
        assert!(search_entries("   ").is_empty());
        assert!(search_entries("no-such-setting-xyz").is_empty());
        let hits = search_entries("字体族");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].page, 2);
        assert_eq!(hits[0].path, "外观 › 字体");
        let startup = search_entries("开机启动");
        assert_eq!(startup.len(), 1);
        assert_eq!(startup[0].page, 1);
        assert_eq!(startup[0].title, "开机自动启动");
        assert_eq!(startup[0].path, "常规 › 启动");
    }

    #[test]
    fn history_cache_ignores_stale_results_and_keeps_old_rows_while_refreshing() {
        let mut state = HistoryState::default();
        assert!(!state.loading);
        assert!(state.loaded.is_none());

        let first = state.begin_load();
        let second = state.begin_load();
        assert_ne!(first, second);
        assert!(state.loading);
        // 第一次请求迟到：不能结束 loading，也不能写进缓存。
        assert!(!state.finish(first, Ok(Vec::new())));
        assert!(state.loading);
        assert!(state.loaded.is_none());

        assert!(state.finish(second, Err("读取失败".to_string())));
        assert!(!state.loading);
        assert!(matches!(&state.loaded, Some(Err(message)) if message == "读取失败"));

        // 重新读取时旧快照保留到新结果返回，不闪回空白/暂无。
        let third = state.begin_load();
        assert!(state.loading);
        assert!(matches!(&state.loaded, Some(Err(_))));
        assert!(state.finish(third, Ok(Vec::new())));
        assert!(!state.loading);
        assert!(matches!(&state.loaded, Some(Ok(notices)) if notices.is_empty()));
    }
}
