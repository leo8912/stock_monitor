//! 渲染工具层（从 `app.rs` 抽出，零行为改动）。
//!
//! 颜色令牌 / 字体 / 渐变绘制 / 时间格式 / 涨跌家数条绘制，全部为纯函数，
//! 不含任何状态。主窗口 `app.rs` 与任务栏 `taskbar.rs` 共用这里的工具，
//! 避免两处各自维护 hex 解析与渐变实现。
//! 函数体 / 常量 / 文档注释逐字保留，唯一变化是可见性与显式导入路径。

use egui::{Color32, FontFamily, FontId, Pos2, Rect, Vec2};

use crate::config::AppConfig;
use crate::model::{Breadth, STATUS_BAR_HEIGHT};
use crate::settings_logic;

/// 背景色（对应 #1e1e1e + transparency）
const BG_RGB: (u8, u8, u8) = (30, 30, 30);

/// 行文本字体（C-06）：本轮**只改字号**，字体族恒为 `cjk_bold`。
/// `font_family` 仅记录偏好，实际字体文件由 `STOCK_APP_FONT` 指定、重启后生效；
/// 这里刻意不读 `cfg.font_family`，避免出现「UI 声称已生效但渲染未变」的虚报。
pub(crate) fn row_font(cfg: &AppConfig) -> FontId {
    let size = if cfg.font_size == 0 {
        settings_logic::DEFAULT_FONT_SIZE as f32
    } else {
        cfg.font_size as f32
    };
    FontId::new(size, FontFamily::Name("cjk_bold".into()))
}

pub(crate) fn bg_color(transparency: u8) -> Color32 {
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

pub(crate) fn now_hhmm() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    easyquotation::hhmm_from_epoch_secs(secs as i64)
}

/// 顶部 3px 涨跌家数条（红-灰-绿按比例分段，带渐变）
pub(crate) fn paint_breadth(painter: &egui::Painter, rect: Rect, breadth: Breadth) {
    let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), STATUS_BAR_HEIGHT));
    let b = breadth;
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
