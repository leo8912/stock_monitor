//! 渲染工具层（方案B M3：egui 绘制函数随 eframe 整体退役）。
//!
//! 旧文件的 `h_gradient` / `paint_breadth` / `hex` / `row_font` / `bg_color`
//! 全部只被 egui 二级视口（taskbar.rs 旧 `bar_ui`）使用；行情条迁 Slint 后
//! 全文件 grep 零引用，整体退役。仅 `now_hhmm`（最后更新时间戳）仍被
//! app.rs 使用，转发到 taskbar_data（纯逻辑，无渲染依赖）。

pub use crate::taskbar_data::now_hhmm;
