//! 主窗口复刻（egui 自绘），布局/配色/字号逐项对齐 stock_monitor 的 PyQt 主界面。
//!
//! 对齐依据（`scripts/dev/measure_main_window.py` 实测，DPR=1.5）：
//! - 窗口 309×218（7 行），无边框 + 置顶 + 半透明
//! - 顶部 3px 涨跌家数条：红(上涨) - 灰(平盘) - 绿(下跌) 按家数比例分段
//! - 行高 30px，无表头/网格/滚动条
//! - 列宽：名称 90 / 价格 66 / 涨跌幅 70 / (封单 70) / 暗盘 78，另留 5px
//! - 字体 13px 粗体，名称左对齐，其余右对齐

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, RichText, Sense, Vec2};

use crate::model::{
    columns, fetch, fetch_breadth, fetch_dark_index, normalize_code, window_size, Breadth,
    DarkIndex, Row, Snapshot, FONT_SIZE, ROW_HEIGHT, STATUS_BAR_HEIGHT,
};

/// 背景色（对应 #1e1e1e + transparency）
const BG_RGB: (u8, u8, u8) = (30, 30, 30);
/// 透明度配置 0-100（对应 ConfigKeys.TRANSPARENCY 默认值；实测库内为 86）
const TRANSPARENCY: u8 = 86;
/// 刷新间隔（秒），对应 ConfigKeys.REFRESH_INTERVAL 默认 5
const REFRESH_SECS: u64 = 5;
/// 全市场统计间隔（秒），对应 MarketStatsWorker（默认 60）
const BREADTH_SECS: u64 = 60;
/// 暗盘刷新间隔（秒），对应 DarkTradeService.refresh_interval
const DARK_SECS: u64 = 600;

pub struct SharedCfg {
    pub codes: Mutex<Vec<String>>,
    pub force: AtomicBool,
    pub interval: AtomicU64,
}

pub enum WorkerMsg {
    Snapshot(Snapshot),
    Breadth(Breadth),
    Dark(Option<String>),
    Fatal(String),
}

fn spawn_worker(cfg: Arc<SharedCfg>, ctx: egui::Context, tx: Sender<WorkerMsg>) {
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
                if let Some(b) = rt.block_on(fetch_breadth_if_due(&mut breadth_at)) {
                    snapshot.breadth = b;
                    let _ = tx.send(WorkerMsg::Breadth(b));
                }
                let _ = tx.send(WorkerMsg::Snapshot(snapshot));
                quotes_at = Some(Instant::now());
                ctx.request_repaint();
            }

            // 暗盘（较慢，单独节流）
            let dark_due = dark_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(DARK_SECS));
            if dark_due {
                let (index, date) = rt.block_on(fetch_dark_index());
                dark = index.clone();
                dark_at = Some(Instant::now());
                let _ = tx.send(WorkerMsg::Dark(date));
                ctx.request_repaint();
            }

            std::thread::sleep(Duration::from_millis(120));
        }
    });
}

/// 全市场统计按 60 秒节流（对应 MarketStatsWorker.interval）
async fn fetch_breadth_if_due(at: &mut Option<Instant>) -> Option<Breadth> {
    let due = at.is_none_or(|t| t.elapsed() >= Duration::from_secs(BREADTH_SECS));
    if !due {
        return None;
    }
    *at = Some(Instant::now());
    fetch_breadth().await
}

pub struct StockApp {
    cfg: Arc<SharedCfg>,
    rx: Receiver<WorkerMsg>,

    rows: Vec<Row>,
    has_seal: bool,
    breadth: Breadth,
    dark_date: Option<String>,
    errors: Vec<String>,
    last_update: Option<String>,

    watchlist: Vec<String>,
    show_settings: bool,
    new_code: String,
    input_error: Option<String>,
    /// 上一次实际下发的窗口尺寸
    last_size: Vec2,
    /// 上一次下发尺寸的时间（限流）
    last_resize: Option<Instant>,
}

impl StockApp {
    pub fn new(cc: &eframe::CreationContext<'_>, codes: Vec<String>) -> Self {
        install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        cc.egui_ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        });

        let cfg = Arc::new(SharedCfg {
            codes: Mutex::new(codes.clone()),
            force: AtomicBool::new(false),
            interval: AtomicU64::new(REFRESH_SECS),
        });
        let (tx, rx) = channel();
        spawn_worker(cfg.clone(), cc.egui_ctx.clone(), tx);

        Self {
            cfg,
            rx,
            rows: Vec::new(),
            has_seal: false,
            breadth: Breadth::default(),
            dark_date: None,
            errors: Vec::new(),
            last_update: None,
            watchlist: codes,
            show_settings: false,
            new_code: String::new(),
            input_error: None,
            last_size: Vec2::ZERO,
            last_resize: None,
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
                WorkerMsg::Dark(date) => self.dark_date = date,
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
    fn sync_window_size(&mut self, ctx: &egui::Context) {
        let (w, h) = window_size(self.rows.len().max(1), self.has_seal);
        let want = Vec2::new(w, h);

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
}

impl eframe::App for StockApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain();
        let ctx = ui.ctx().clone();
        self.sync_window_size(&ctx);

        let rect = ui.max_rect();
        let painter = ui.painter().clone();

        // 背景（半透明，对应 #1e1e1e + alpha）
        painter.rect_filled(rect, 0.0, bg_color());

        self.paint_breadth(&painter, rect);

        // 行
        let cols = columns(self.has_seal);
        let font = row_font();
        let top = rect.top() + STATUS_BAR_HEIGHT;
        let mut right_edge = rect.left();
        let mut col_rights = Vec::with_capacity(cols.len());
        for w in &cols {
            right_edge += *w;
            col_rights.push(right_edge);
        }

        for (i, row) in self.rows.iter().enumerate() {
            let y = top + i as f32 * ROW_HEIGHT;
            let row_rect = Rect::from_min_size(
                Pos2::new(rect.left(), y),
                Vec2::new(rect.width(), ROW_HEIGHT),
            );
            if let Some(bg) = row.bg_hex() {
                painter.rect_filled(row_rect, 0.0, hex(bg));
            }
            let cy = y + ROW_HEIGHT / 2.0;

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

        // 设置窗口（对应原程序的设置对话框；仅编辑自选股）
        if self.show_settings {
            let mut open = true;
            egui::Window::new("设置")
                .open(&mut open)
                .resizable(false)
                .default_width(320.0)
                .show(&ctx, |ui| {
                    ui.label(RichText::new("自选股").strong());
                    let mut remove: Option<usize> = None;
                    for (i, code) in self.watchlist.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.monospace(code);
                            if ui.small_button("✕").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        self.watchlist.remove(i);
                        self.commit_watchlist();
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.new_code)
                                .hint_text("600519 / sz000559 / hk00700")
                                .desired_width(150.0),
                        );
                        let submit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if submit || ui.button("添加").clicked() {
                            match normalize_code(&self.new_code) {
                                Some(code) if !self.watchlist.contains(&code) => {
                                    self.watchlist.push(code);
                                    self.new_code.clear();
                                    self.input_error = None;
                                    self.commit_watchlist();
                                }
                                Some(_) => self.input_error = Some("已在列表中".into()),
                                None => {
                                    self.input_error = Some("代码格式不对".into());
                                }
                            }
                        }
                    });
                    if let Some(e) = &self.input_error {
                        ui.colored_label(Color32::from_rgb(255, 120, 120), e);
                    }
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "刷新 {}s · 上次 {} · 暗盘 {}",
                            REFRESH_SECS,
                            self.last_update.as_deref().unwrap_or("--"),
                            self.dark_date.as_deref().unwrap_or("未取到")
                        ))
                        .small()
                        .weak(),
                    );
                    if !self.errors.is_empty() {
                        ui.colored_label(Color32::from_rgb(255, 120, 120), self.errors.join("\n"));
                    }
                });
            if !open {
                self.show_settings = false;
            }
        }
    }
}

/// 行文本字体（粗体中文）
fn row_font() -> FontId {
    FontId::new(FONT_SIZE, FontFamily::Name("cjk_bold".into()))
}

fn bg_color() -> Color32 {
    // compute_background_alpha: 128 + 127 * transparency/100
    let alpha = (128.0 + 127.0 * TRANSPARENCY as f32 / 100.0).clamp(128.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(BG_RGB.0, BG_RGB.1, BG_RGB.2, alpha)
}

/// 水平渐变矩形（egui 用顶点着色实现）
fn h_gradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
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

fn hex(h: &str) -> Color32 {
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
        .map(|d| d.as_secs() + 8 * 3600)
        .unwrap_or(0)
        % 86400;
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// 加载中文粗体字体。
///
/// 优先 `STOCK_APP_FONT` 指定文件；否则用系统的等线/黑体（TTF，egui 可直接解析）。
/// 注：`msyh.ttc`/`msyhbd.ttc` 是字体集合（TTC），egui 不一定支持，故不默认使用。
fn install_fonts(ctx: &egui::Context) {
    // 优先微软雅黑 Bold（与 PyQt 版一致；.ttc 为字体集合，epaint 取 index 0）
    let bold_candidates = [
        std::env::var("STOCK_APP_FONT").unwrap_or_default(),
        r"C:\Windows\Fonts\msyhbd.ttc".to_string(),
        r"C:\Windows\Fonts\simhei.ttf".to_string(),
        r"C:\Windows\Fonts\Deng.ttf".to_string(),
    ];
    let mut fonts = egui::FontDefinitions::default();

    let mut bold_bytes = None;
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

/// 默认自选（取自 stock_monitor 现有配置，便于与原界面逐行对照）
pub fn default_watchlist() -> Vec<String> {
    [
        "sz000559", "sh600879", "sh605296", "sh000001", "sh688110", "sh600452", "sz300502",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
