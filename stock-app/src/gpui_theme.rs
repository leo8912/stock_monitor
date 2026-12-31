//! GPUI 窗口的视觉令牌（颜色、字体与圆角口径的唯一来源）。
//!
//! 颜色为 0xRRGGBB 或 0xRRGGBBAA。页面只引用语义令牌，不在窗口代码里散落色值；
//! 中性叠层 OVERLAY_* 是白色叠加在深色底上的浓度，历史 alpha 值保持逐位一致。
//! 本模块也可在非 Windows 上编译（gpui_input 为跨平台组件）。

#![allow(dead_code)]

/// Windows 桌面窗口统一的无衬线界面字体。
pub(crate) const FONT_UI: &str = "Microsoft YaHei UI";

// ── 中性色底与表面 ──────────────────────────────────────────
pub(crate) const BG_WINDOW: u32 = 0x1E1E1E;
pub(crate) const BG_PLOT: u32 = 0x121212;
pub(crate) const BG_CHART: u32 = 0x161616;
pub(crate) const BG_CODE_DARK: u32 = 0x1A1A1A;
pub(crate) const SURFACE_CONTROL_OFF: u32 = 0x222222;
pub(crate) const SURFACE_MENU: u32 = 0x26262A;
pub(crate) const SURFACE_CARD: u32 = 0x26262AE8;
pub(crate) const SURFACE_SIDEBAR: u32 = 0x232326D9;
pub(crate) const SURFACE_BACKDROP: u32 = 0x202025E8;
pub(crate) const SURFACE_POPOVER: u32 = 0x2A2A2EEB;
pub(crate) const SURFACE_TOAST: u32 = 0x1B1B1DEB;
pub(crate) const SURFACE_NOTICE: u32 = 0x21262A;
pub(crate) const SURFACE_INFO: u32 = 0x2F3A43F2;
pub(crate) const SURFACE_BUTTON_HOVER: u32 = 0x34343A;
pub(crate) const KNOB_CHECKED: u32 = 0x1B1B1D;
pub(crate) const SHADOW_MENU: u32 = 0x00000066;

// ── 文字 ────────────────────────────────────────────────────
pub(crate) const TEXT_BRIGHT: u32 = 0xFFFFFF;
pub(crate) const TEXT_STRONG: u32 = 0xF4F4F6;
pub(crate) const TEXT_MAIN: u32 = 0xF0F0F2;
pub(crate) const TEXT_PRIMARY: u32 = 0xF0F0F3;
pub(crate) const TEXT_TITLE: u32 = 0xF6F6F8;
pub(crate) const TEXT_SUBTITLE: u32 = 0xF2F2F5;
pub(crate) const TEXT_INPUT: u32 = 0xF2F2F4;
pub(crate) const TEXT_BODY: u32 = 0xE0E0E6;
pub(crate) const TEXT_CONTROL: u32 = 0xDADAE2;
pub(crate) const TEXT_SECTION: u32 = 0xD8D8DF;
pub(crate) const TEXT_AXIS_BRIGHT: u32 = 0xD0D0D0;
pub(crate) const TEXT_ON_DARK: u32 = 0xCCCCCC;
pub(crate) const TEXT_TAB: u32 = 0xC8C8D0;
pub(crate) const TEXT_TAB_IDLE: u32 = 0xC4C4CE;
pub(crate) const TEXT_SECONDARY: u32 = 0xB8B8C1;
pub(crate) const TEXT_TERTIARY: u32 = 0xAAAAB4;
pub(crate) const TEXT_MUTED: u32 = 0xA4A4AE;
pub(crate) const TEXT_STATUS: u32 = 0x9F9FAB;
pub(crate) const TEXT_DIM: u32 = 0x9C9CA8;
pub(crate) const TEXT_CAPTION: u32 = 0x90909B;
pub(crate) const TEXT_HINT: u32 = 0x8E8E99;
pub(crate) const TEXT_FOOTNOTE: u32 = 0x8C8C99;
pub(crate) const TEXT_QUIET: u32 = 0x888888;
pub(crate) const TEXT_VERSION: u32 = 0x80808B;
pub(crate) const TEXT_HANDLE: u32 = 0x7E7E8A;
pub(crate) const TEXT_DISABLED: u32 = 0x666666;

/// 输入框占位文字：GPUI 的 HSL（0, 0, 0.76, 46%）。
pub(crate) const INPUT_PLACEHOLDER_HSL: (f32, f32, f32, f32) = (0., 0., 0.76, 0.46);

// ── 描边与叠层 ──────────────────────────────────────────────
pub(crate) const BORDER_FAINT: u32 = 0x444444;
pub(crate) const BORDER_BUTTON: u32 = 0x3A3A40;
pub(crate) const BORDER_PANEL: u32 = 0x333333;
pub(crate) const BORDER_CARD: u32 = 0x33343A;
pub(crate) const OVERLAY_00: u32 = 0xFFFFFF00;
pub(crate) const OVERLAY_02: u32 = 0xFFFFFF05;
pub(crate) const OVERLAY_04: u32 = 0xFFFFFF0A;
pub(crate) const OVERLAY_05: u32 = 0xFFFFFF0D;
pub(crate) const OVERLAY_06: u32 = 0xFFFFFF10;
pub(crate) const OVERLAY_07: u32 = 0xFFFFFF12;
pub(crate) const OVERLAY_08: u32 = 0xFFFFFF14;
pub(crate) const OVERLAY_10: u32 = 0xFFFFFF1A;
pub(crate) const OVERLAY_12: u32 = 0xFFFFFF1F;
pub(crate) const OVERLAY_14: u32 = 0xFFFFFF24;

// ── 品牌与语义色 ────────────────────────────────────────────
pub(crate) const ACCENT: u32 = 0x4CC2FF;
pub(crate) const ACCENT_SOFT: u32 = 0x9AD7FF;
pub(crate) const ACCENT_CLEAR: u32 = 0x4CC2FF00;
pub(crate) const ACCENT_12: u32 = 0x4CC2FF1F;
pub(crate) const ACCENT_20: u32 = 0x4CC2FF33;
pub(crate) const ACCENT_24: u32 = 0x4CC2FF3D;
pub(crate) const ACCENT_30: u32 = 0x4CC2FF4D;
pub(crate) const ACCENT_45: u32 = 0x4CC2FF73;
pub(crate) const ACCENT_70: u32 = 0x4CC2FFB3;
pub(crate) const DANGER: u32 = 0xEF8D86;
pub(crate) const DANGER_TEXT: u32 = 0xF1A39C;
pub(crate) const DANGER_14: u32 = 0xEF8D8624;
pub(crate) const DANGER_15: u32 = 0xEF8D8626;
pub(crate) const SIGNAL_GOOD: u32 = 0x50BE78;
pub(crate) const SIGNAL_BAD: u32 = 0xFF6E6E;
pub(crate) const SIGNAL_WARN: u32 = 0xFF7F0E;

/// 行情数字：红涨、绿跌，平盘灰；只用于数字/涨跌家数条。
pub(crate) const QUOTE_UP: u32 = 0xFF4500;
pub(crate) const QUOTE_FLAT: u32 = 0x808080;
pub(crate) const QUOTE_DOWN: u32 = 0x27AE60;
// 设置窗「关于」页的品牌示例数字（不是实时行情）。
pub(crate) const SAMPLE_UP: u32 = 0xEF7B73;
pub(crate) const SAMPLE_DOWN: u32 = 0x62C998;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_colors_keep_rgb_channels() {
        assert_eq!(ACCENT, 0x4CC2FF);
        assert_eq!(DANGER, 0xEF8D86);
        // 叠层拼装仍沿用 0xRRGGBBAA，主窗透明底以 BG_WINDOW 为基色。
        let base = (BG_WINDOW << 8) | 0xCC;
        assert_eq!(base, 0x1E1E1ECC);
    }
}
