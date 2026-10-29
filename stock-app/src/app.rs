//! egui 界面：自选股表格 + 涨跌着色 + 后台定时刷新。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Color32, RichText};

use crate::model::{fetch, fetch_dark_index, normalize_code, Row, Snapshot};

/// 后台线程与 UI 共享的配置
pub struct SharedCfg {
    pub codes: Mutex<Vec<String>>,
    pub interval_secs: AtomicU64,
    pub auto: AtomicBool,
    /// 手动刷新请求（消费型标志）
    pub force: AtomicBool,
}

pub enum WorkerMsg {
    Snapshot(Snapshot),
    Dark(HashMap<String, f64>, Option<String>),
    Fatal(String),
}

/// 启动后台取数线程（消费完后调用 `ctx.request_repaint()` 唤醒界面）
pub fn spawn_worker(cfg: Arc<SharedCfg>, ctx: egui::Context, tx: Sender<WorkerMsg>) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = tx.send(WorkerMsg::Fatal(format!("创建运行时失败: {e}")));
                return;
            }
        };

        let mut dark: HashMap<String, f64> = HashMap::new();
        let mut last_dark = Instant::now() - Duration::from_secs(3600);
        let mut last_fetch: Option<Instant> = None;

        loop {
            let auto = cfg.auto.load(Ordering::Relaxed);
            let forced = cfg.force.swap(false, Ordering::Relaxed);
            let interval = Duration::from_secs(cfg.interval_secs.load(Ordering::Relaxed).max(1));
            let due = match last_fetch {
                None => true,
                Some(t) => auto && t.elapsed() >= interval,
            };

            if forced || due {
                if dark.is_empty() || last_dark.elapsed() > Duration::from_secs(300) {
                    let (index, date) = rt.block_on(fetch_dark_index());
                    dark = index;
                    last_dark = Instant::now();
                    let _ = tx.send(WorkerMsg::Dark(dark.clone(), date));
                }
                let codes = cfg.codes.lock().map(|c| c.clone()).unwrap_or_default();
                let snapshot = rt.block_on(fetch(&codes, &dark));
                let _ = tx.send(WorkerMsg::Snapshot(snapshot));
                last_fetch = Some(Instant::now());
                ctx.request_repaint();
            }

            std::thread::sleep(Duration::from_millis(150));
        }
    });
}

/// 主界面状态
pub struct StockApp {
    cfg: Arc<SharedCfg>,
    rx: Receiver<WorkerMsg>,

    /// 自选股顺序（带市场前缀），决定表格行序
    rows_order: Vec<String>,
    rows: Vec<Row>,
    last_update: Option<String>,
    elapsed_ms: u64,
    errors: Vec<String>,
    dark_date: Option<String>,
    dark_count: usize,

    new_code: String,
    input_error: Option<String>,
    auto: bool,
    interval: u64,
    /// 按涨跌幅降序展示（不改变自选顺序）
    sort_by_change: bool,
}

impl StockApp {
    pub fn new(cc: &eframe::CreationContext<'_>, codes: Vec<String>) -> Self {
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(10.0, 8.0);
            style.spacing.button_padding = egui::vec2(8.0, 4.0);
        });
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let cfg = Arc::new(SharedCfg {
            codes: Mutex::new(codes.clone()),
            interval_secs: AtomicU64::new(3),
            auto: AtomicBool::new(true),
            force: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        spawn_worker(cfg.clone(), cc.egui_ctx.clone(), tx);

        Self {
            cfg,
            rx,
            rows_order: codes,
            rows: Vec::new(),
            last_update: None,
            elapsed_ms: 0,
            errors: Vec::new(),
            dark_date: None,
            dark_count: 0,
            new_code: String::new(),
            input_error: None,
            auto: true,
            interval: 3,
            sort_by_change: false,
        }
    }

    fn drain_events(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Snapshot(snap) => {
                    self.elapsed_ms = snap.elapsed_ms;
                    self.errors = snap.errors;
                    self.rows = snap.rows;
                    self.last_update = Some(now_hms());
                }
                WorkerMsg::Dark(index, date) => {
                    self.dark_count = index.len();
                    self.dark_date = date;
                }
                WorkerMsg::Fatal(e) => self.errors.push(e),
            }
        }
    }

    fn commit_codes(&mut self) {
        if let Ok(mut guard) = self.cfg.codes.lock() {
            *guard = self.watchlist();
        }
        let _ = save_watchlist(&self.watchlist());
    }

    fn watchlist(&self) -> Vec<String> {
        self.rows_order.clone()
    }

    fn add_code(&mut self) {
        match normalize_code(&self.new_code) {
            Some(code) => {
                if self.rows_order.contains(&code) {
                    self.input_error = Some("已在自选列表中".into());
                } else {
                    self.rows_order.push(code);
                    self.input_error = None;
                    self.new_code.clear();
                    self.commit_codes();
                    self.cfg.force.store(true, Ordering::Relaxed);
                }
            }
            None => {
                self.input_error = Some("代码格式不对（如 600519 / sz000559 / hk00700）".into())
            }
        }
    }
}

impl eframe::App for StockApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_events();

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(RichText::new("股票监控").strong());
                ui.label(RichText::new("Rust · egui 原型").weak());
                ui.separator();
                ui.label("添加：");
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.new_code)
                        .hint_text("600519 / sz000559 / hk00700")
                        .desired_width(180.0),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.add_code();
                }
                if ui.button("＋").clicked() {
                    self.add_code();
                }
                ui.separator();
                let mut auto = self.auto;
                if ui.checkbox(&mut auto, "自动刷新").changed() {
                    self.auto = auto;
                    self.cfg.auto.store(auto, Ordering::Relaxed);
                }
                let mut interval = self.interval;
                if ui
                    .add(
                        egui::Slider::new(&mut interval, 1..=30)
                            .suffix(" 秒")
                            .clamping(egui::SliderClamping::Always),
                    )
                    .changed()
                {
                    self.interval = interval;
                    self.cfg.interval_secs.store(interval, Ordering::Relaxed);
                }
                if ui.button("立即刷新").clicked() {
                    self.cfg.force.store(true, Ordering::Relaxed);
                }
                ui.checkbox(&mut self.sort_by_change, "按涨跌幅排序");
            });
            if let Some(err) = &self.input_error {
                ui.label(
                    RichText::new(err)
                        .color(Color32::from_rgb(255, 120, 120))
                        .small(),
                );
            }
            ui.add_space(4.0);
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "最后刷新 {} · 耗时 {} ms · {} 只",
                        self.last_update.as_deref().unwrap_or("--"),
                        self.elapsed_ms,
                        self.rows.len()
                    ))
                    .small()
                    .weak(),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "暗盘 {}{}",
                        self.dark_date.as_deref().unwrap_or("未取到"),
                        if self.dark_count > 0 {
                            format!(" · {} 条", self.dark_count)
                        } else {
                            String::new()
                        }
                    ))
                    .small()
                    .weak(),
                );
                if !self.errors.is_empty() {
                    ui.separator();
                    ui.label(
                        RichText::new(self.errors.join(" | "))
                            .small()
                            .color(Color32::from_rgb(255, 120, 120)),
                    );
                }
            });
            ui.add_space(3.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            if self.rows.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.spinner();
                    ui.label(RichText::new("正在获取行情…").weak());
                });
                return;
            }

            let mut remove: Option<String> = None;
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("quotes")
                    .striped(true)
                    .num_columns(12)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        let header = |ui: &mut egui::Ui, t: &str| {
                            ui.label(RichText::new(t).strong().weak().small());
                        };
                        header(ui, "代码");
                        header(ui, "名称");
                        header(ui, "现价");
                        header(ui, "涨跌幅");
                        header(ui, "昨收");
                        header(ui, "今开");
                        header(ui, "最高");
                        header(ui, "最低");
                        header(ui, "成交量(万手)");
                        header(ui, "封单");
                        header(ui, "暗盘(万)");
                        header(ui, "");
                        ui.end_row();

                        let mut view: Vec<&Row> = self.rows.iter().collect();
                        if self.sort_by_change {
                            view.sort_by(|a, b| {
                                b.change_pct
                                    .partial_cmp(&a.change_pct)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                            });
                        }
                        for row in view {
                            ui.label(RichText::new(&row.code).monospace().small().weak())
                                .on_hover_text(format!("纯代码 {}", row.pure_code));
                            ui.label(&row.name);

                            let color = hex_to_color(row.color);
                            num(ui, &row.price_text, color, true);
                            num(ui, &row.change_text, color, true);
                            num(ui, &fmt(row.close), Color32::GRAY, false);
                            num(ui, &fmt(row.open), Color32::GRAY, false);
                            num(ui, &fmt(row.high), Color32::GRAY, false);
                            num(ui, &fmt(row.low), Color32::GRAY, false);
                            num(
                                ui,
                                &format!("{:.1}", row.volume_hand / 10_000.0),
                                Color32::GRAY,
                                false,
                            );

                            let seal_color = match row.seal_kind {
                                Some(stock_core::SealKind::Up) => Color32::from_rgb(255, 70, 70),
                                Some(stock_core::SealKind::Down) => Color32::from_rgb(60, 200, 120),
                                None => Color32::GRAY,
                            };
                            let seal_text = if row.seal.is_empty() {
                                "—".to_string()
                            } else {
                                format!("封 {}", row.seal)
                            };
                            num(ui, &seal_text, seal_color, false);

                            match row.dark_wan {
                                Some(v) => {
                                    let c = if v > 0.0 {
                                        Color32::from_rgb(255, 100, 100)
                                    } else if v < 0.0 {
                                        Color32::from_rgb(80, 200, 130)
                                    } else {
                                        Color32::GRAY
                                    };
                                    num(ui, &format!("{v:+.0}"), c, false);
                                }
                                None => num(ui, "—", Color32::GRAY, false),
                            }

                            if ui.small_button("✕").on_hover_text("从自选移除").clicked() {
                                remove = Some(row.code.clone());
                            }
                            ui.end_row();
                        }
                    });
            });

            if let Some(code) = remove {
                self.rows_order.retain(|c| c != &code);
                self.commit_codes();
                self.cfg.force.store(true, Ordering::Relaxed);
            }
        });
    }
}

fn num(ui: &mut egui::Ui, text: &str, color: Color32, strong: bool) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let mut rt = RichText::new(text).color(color).monospace();
        if strong {
            rt = rt.strong();
        }
        ui.label(rt);
    });
}

fn fmt(v: f64) -> String {
    format!("{v:.2}")
}

fn hex_to_color(hex: &str) -> Color32 {
    let h = hex.trim_start_matches('#');
    if h.len() < 6 {
        return Color32::GRAY;
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(200);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(200);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(200);
    Color32::from_rgb(r, g, b)
}

fn now_hms() -> String {
    // 只用于状态栏展示，用 UTC+8 时间
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() + 8 * 3600)
        .unwrap_or(0);
    let secs = now % 86400;
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// 加载中文字体（egui 自带字体不含 CJK，必须显式加载系统字体）
fn install_fonts(ctx: &egui::Context) {
    let candidates = [
        std::env::var("STOCK_APP_FONT").unwrap_or_default(),
        r"C:\Windows\Fonts\simhei.ttf".to_string(),
        r"C:\Windows\Fonts\Deng.ttf".to_string(),
        r"C:\Windows\Fonts\msyh.ttc".to_string(),
    ];
    for path in candidates {
        if path.is_empty() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "cjk".to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .insert(0, "cjk".to_owned());
        }
        ctx.set_fonts(fonts);
        return;
    }
}

// ── 自选股持久化 ────────────────────────────────────────────────

fn watchlist_path() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(base)
        .join("stock-app")
        .join("watchlist.json")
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

pub fn default_watchlist() -> Vec<String> {
    [
        "sh600000", "sz000559", "sh600879", "sh000001", "sz000001", "hk01810", "hk00700",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
