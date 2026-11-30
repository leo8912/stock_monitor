//! 设置窗口的 egui 渲染层（从 `app.rs` 抽出，零行为改动）。
//!
//! 这里只负责把控件绑到 `SettingsDraft`，所有校验 / 落盘 / 撤销都仍在
//! [`crate::settings_logic`]。UI 令牌 `UI_*` 与只读视图 `WatchlistView` 定义在
//! [`crate::app`]，本模块反向引用（crate 内模块互引合法，taskbar.rs 同做法）。

use egui::{
    Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect,
    RichText, Sense, Stroke, Vec2,
};

use crate::app::{
    market_badge, WatchlistView, UI_ACCENT, UI_ACCENT_DIM, UI_BG, UI_DOWN, UI_ERR, UI_FAINT,
    UI_INPUT, UI_LINE, UI_MUTED, UI_SUB, UI_SURFACE, UI_TEXT, UI_UP,
};
use crate::config::AppConfig;
use crate::quant_jobs;
use crate::settings_logic::{self, SettingsDraft, UndoRemove};
/// 分区标题：琥珀小字 + 一条细线。取代旧版「卡片 + 描边 + 副标题」三层噪声。
fn settings_section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(11.0).strong().color(UI_ACCENT));
        ui.add_space(8.0);
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().add(egui::Shape::rect_filled(
            rect,
            CornerRadius::same(0),
            UI_LINE,
        ));
    });
    ui.add_space(5.0);
}

/// 一行短说明。长篇免责文字改为挂在控件上的 hover，或直接删掉。
fn settings_hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).color(UI_FAINT));
}

/// 侧栏导航：选中态 = 左侧 3px 琥珀竖条 + 淡底，不使用整块彩色描边。
pub(crate) fn settings_nav_button(ui: &mut egui::Ui, label: &str, active: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let bg = if active {
        UI_ACCENT_DIM
    } else if resp.hovered() {
        UI_INPUT
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .add(egui::Shape::rect_filled(rect, CornerRadius::same(0), bg));
    }
    if active {
        let bar = Rect::from_min_size(rect.left_top(), Vec2::new(3.0, rect.height()));
        ui.painter().add(egui::Shape::rect_filled(
            bar,
            CornerRadius::same(0),
            UI_ACCENT,
        ));
    }
    let fg = if active { UI_ACCENT } else { UI_MUTED };
    ui.painter().text(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(12.5, FontFamily::Proportional),
        fg,
    );
    resp.clicked()
}

/// 设置项一行：左标签 96px，右侧控件吃掉剩余宽度。
fn settings_field(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(96.0, 24.0),
            egui::Label::new(RichText::new(label).size(12.0).color(UI_SUB)),
        );
        add(ui);
    });
}

/// 琥珀开关（替代默认 checkbox 方块，视觉更轻、状态更醒目）。
fn settings_switch(ui: &mut egui::Ui, on: &mut bool) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let bg = if *on { UI_ACCENT } else { UI_LINE };
    ui.painter()
        .add(egui::Shape::rect_filled(rect, CornerRadius::same(9), bg));
    let cx = if *on {
        rect.right() - 10.0
    } else {
        rect.left() + 10.0
    };
    let dot = if *on { UI_BG } else { UI_SUB };
    ui.painter().add(egui::Shape::circle_filled(
        Pos2::new(cx, rect.center().y),
        6.0,
        dot,
    ));
}

/// 可勾选的显示列：选中 = 实心蓝底白字，未选中 = 灰边灰字。
/// 第十八轮：旧版选中态只用描边，三个都开启时与未选态几乎看不出差别。
fn settings_chip(ui: &mut egui::Ui, label: &str, on: &mut bool) {
    let (fg, bg, stroke) = if *on {
        (Color32::WHITE, UI_ACCENT, Stroke::NONE)
    } else {
        (UI_MUTED, Color32::TRANSPARENT, Stroke::new(1.0, UI_LINE))
    };
    let btn = egui::Button::new(RichText::new(label).size(11.5).color(fg))
        .fill(bg)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(5));
    if ui.add_sized(Vec2::new(88.0, 24.0), btn).clicked() {
        *on = !*on;
    }
}

/// 行情条实时预览：按草稿 6 个 `taskbar_*` 字段即时拼出两行样例。
/// 列集合与 `taskbar::visible_columns` 逐项一致（读同一批 AppConfig 字段），
/// 但不依赖 windows-only 模块，保证非 Windows 目标也能编译。
/// 这是本轮「功能实际」的核心：用户勾选前就能看到任务栏会长什么样。
fn settings_bar_preview(ui: &mut egui::Ui, cfg: &AppConfig) {
    let (show_price, show_change, show_dark) = if cfg.taskbar_quote_enabled {
        (
            cfg.taskbar_show_price,
            cfg.taskbar_show_change,
            cfg.taskbar_show_dark_flow,
        )
    } else {
        (false, false, false)
    };
    Frame::new()
        .fill(UI_SURFACE)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (name, price, change, dark, up) in [
                ("贵州茅台", "1688.00", "+1.25%", "+2.0 亿", true),
                ("平安银行", "11.42", "-0.61%", "-6014 万", false),
            ] {
                ui.horizontal(|ui| {
                    let num = if up { UI_UP } else { UI_DOWN };
                    ui.add_sized(
                        Vec2::new(92.0, 18.0),
                        egui::Label::new(RichText::new(name).size(12.0).color(UI_TEXT)),
                    );
                    if show_price {
                        ui.add_sized(
                            Vec2::new(78.0, 18.0),
                            egui::Label::new(RichText::new(price).size(12.0).color(UI_TEXT)),
                        );
                    }
                    if show_change {
                        ui.add_sized(
                            Vec2::new(76.0, 18.0),
                            egui::Label::new(RichText::new(change).size(12.0).color(num)),
                        );
                    }
                    if show_dark {
                        ui.add_sized(
                            Vec2::new(88.0, 18.0),
                            egui::Label::new(RichText::new(dark).size(12.0).color(num)),
                        );
                    }
                });
            }
        });
}

/// 添加动作的唯一收口：成功给轻提示并清空输入，失败只写行内错误。
/// 三个入口（按钮 / 回车 / 候选行）都走这里，行为不会分叉。
fn watchlist_try_add(d: &mut SettingsDraft, code: &str, display: &str) {
    match settings_logic::add_watchlist_code(&mut d.watchlist, code) {
        Ok(_) => {
            d.notice = Some(format!("已添加 {display}"));
            d.inline_error = None;
            d.query.clear();
            d.undo_remove = None;
        }
        Err(e) => {
            d.notice = None;
            d.inline_error = Some(e);
        }
    }
}

/// 自选股页：一个查询入口 + 一个有名称的列表。
///
/// 第十七轮重做。旧版把「添加代码」「搜索并添加」拆成两个输入框、两条提交
/// 路径，列表只显示裸代码且不能滚动，点了已存在的候选还会在页面顶部飘一条
/// 离控件很远的红字。现在：
/// - 输入只绑 `d.query`，代码 / 名称 / 拼音走同一条路径；
/// - 候选来自只读 [`WatchlistView`]，已存在的代码不渲染成可点按钮；
/// - 行内错误 / 轻提示 / 撤销 / 上下移只作用于草稿，不串页、不写盘。
pub(crate) fn settings_watchlist_page(
    ui: &mut egui::Ui,
    d: &mut SettingsDraft,
    view: &WatchlistView,
) {
    settings_section(ui, "添加股票");
    wl_frame().show(ui, |ui| {
        let mut submit = false;
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut d.query)
                    .hint_text("代码 / 名称 / 拼音，如 600519 或 茅台")
                    .desired_width(300.0),
            );
            if resp.changed() {
                d.inline_error = None;
                d.notice = None;
            }
            // egui 单行输入框按 Enter 会释放焦点，与既有实现保持同一判定。
            submit = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let add = egui::Button::new(RichText::new("添加").size(12.0).strong().color(UI_BG))
                .fill(UI_ACCENT)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(6));
            if ui.add_sized(Vec2::new(72.0, 26.0), add).clicked() {
                submit = true;
            }
        });
        if submit {
            watchlist_submit(d, view);
        }
        settings_hint(ui, "回车添加精确代码，或点选下方结果");
        if let Some(msg) = d.inline_error.as_deref() {
            ui.label(RichText::new(msg).size(11.5).color(UI_ERR));
        } else if let Some(msg) = d.notice.as_deref() {
            ui.label(RichText::new(msg).size(11.5).color(UI_ACCENT));
        }
    });

    if !d.query.trim().is_empty() {
        ui.add_space(8.0);
        let mut picked: Option<(String, String)> = None;
        if let Some(x) = view.direct.as_ref() {
            let hit = wl_hit_row(
                ui,
                x.name.as_deref().unwrap_or(x.code.as_str()),
                &x.code,
                market_badge(&x.code),
                x.added,
            );
            if hit.is_some() {
                picked = hit;
            }
            ui.add_space(4.0);
        }
        for row in &view.results {
            let hit = wl_hit_row(ui, &row.name, &row.code, row.market, row.added);
            if hit.is_some() {
                picked = hit;
            }
            ui.add_space(4.0);
        }
        if let Some((code, name)) = picked {
            watchlist_try_add(d, &code, &name);
        }
        if view.direct.is_none() && view.results.is_empty() {
            let msg = if view.catalog_ready {
                "没找到，试试完整代码或名称"
            } else {
                "目录准备中，可输入 6 位代码直接添加"
            };
            settings_hint(ui, msg);
        }
    }

    settings_section(ui, &format!("我的自选 · {} 只", d.watchlist.len()));
    let mut remove: Option<usize> = None;
    let mut shift: Option<(usize, isize)> = None;
    egui::ScrollArea::vertical()
        // 第十八轮：176 只能容纳 2.7 行，第三行被容器边缘横切一半。
        // 行高收紧后 236 可完整显示 5 行，超出时滚动条才出现。
        .max_height(236.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if d.watchlist.is_empty() {
                settings_hint(ui, "还没有自选股，用上方搜索添加");
                return;
            }
            for (i, code) in d.watchlist.iter().enumerate() {
                let name = view
                    .names
                    .get(code)
                    .map(String::as_str)
                    .unwrap_or(code.as_str());
                let (removed, delta) = wl_list_row(ui, i, name, code, market_badge(code));
                if removed {
                    remove = Some(i);
                }
                if delta != 0 {
                    shift = Some((i, delta));
                }
                ui.add_space(4.0);
            }
        });

    let removed = remove.and_then(|i| d.watchlist.get(i).cloned().map(|code| (i, code)));
    if let Some((i, code)) = removed {
        let display = view
            .names
            .get(&code)
            .cloned()
            .unwrap_or_else(|| code.clone());
        if settings_logic::remove_watchlist_code(&mut d.watchlist, i) {
            d.undo_remove = Some(UndoRemove {
                index: i,
                code,
                display,
            });
            d.inline_error = None;
            d.notice = None;
        }
    }
    if let Some((i, delta)) = shift {
        let _ = settings_logic::move_watchlist_code(&mut d.watchlist, i, delta);
        d.undo_remove = None;
    }

    if let Some(undo) = d.undo_remove.clone() {
        ui.add_space(6.0);
        wl_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("已移除 {}", undo.display))
                        .size(11.0)
                        .color(UI_SUB),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new("撤销").size(11.0).color(UI_ACCENT))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, UI_ACCENT))
                        .corner_radius(CornerRadius::same(4));
                    if ui.add_sized(Vec2::new(52.0, 20.0), b).clicked() {
                        let _ = settings_logic::undo_watchlist_remove(&mut d.watchlist, &undo);
                        d.undo_remove = None;
                    }
                });
            });
        });
    }
}

/// 自选股页的半透明圆角面：玻璃拟态的最小落地，只在本页生效，
/// 主行情窗 / 行情条 / 其它两个页签零改动。
fn wl_frame() -> Frame {
    Frame::new()
        .fill(UI_SURFACE)
        .stroke(Stroke::new(1.0, UI_LINE))
        .corner_radius(CornerRadius::same(14))
        // 纵向 margin 从 10 收到 8：行高变紧凑后，滚动区能完整显示更多行，
        // 不再出现「第三行被容器边缘横切一半」的视觉断层。
        .inner_margin(Margin::symmetric(12, 8))
}

/// 市场徽标：自绘小圆角底 + 居中文字，不依赖 CJK 字体里的特殊符号。
fn wl_badge(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(30.0, 20.0), Sense::hover());
    ui.painter().add(egui::Shape::rect_filled(
        rect,
        CornerRadius::same(5),
        UI_INPUT,
    ));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(10.0, FontFamily::Proportional),
        UI_MUTED,
    );
}

fn wl_text_button(ui: &mut egui::Ui, label: &str, color: Color32, width: f32) -> bool {
    let b = egui::Button::new(RichText::new(label).size(11.0).color(color))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(6))
        // 宁可轻微溢出也绝不折行：中文双字按钮一旦竖排，整行立刻显得廉价。
        .wrap_mode(egui::TextWrapMode::Extend);
    ui.add_sized(Vec2::new(width, 22.0), b).clicked()
}

/// 候选行：名称 + 代码 + 市场 + 「添加」；已存在的只显示状态，不给可点按钮。
/// 返回被点选的 `(代码, 名称)`，由调用方统一收口到 `watchlist_try_add`。
fn wl_hit_row(
    ui: &mut egui::Ui,
    name: &str,
    code: &str,
    market: &str,
    added: bool,
) -> Option<(String, String)> {
    let mut picked = None;
    wl_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            wl_badge(ui, market);
            ui.add_space(4.0);
            ui.label(RichText::new(name).size(12.5).color(UI_TEXT));
            ui.label(RichText::new(code).size(10.5).color(UI_MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if added {
                    ui.label(RichText::new("已在自选").size(11.0).color(UI_FAINT));
                } else {
                    // 禁用键盘焦点：否则输入框回车失焦后，egui 可能把焦点
                    // 转移到这个按钮并用同一次 Enter 误触发「添加第一个」。
                    let b = egui::Button::new(RichText::new("添加").size(11.0).color(UI_ACCENT))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0, UI_ACCENT_DIM))
                        .corner_radius(CornerRadius::same(5))
                        // Sense::CLICK 只响应鼠标、不含 FOCUSABLE：
                        // 输入框回车失焦后焦点不会落到这个按钮上被 Enter 误触发。
                        .sense(Sense::CLICK);
                    if ui.add_sized(Vec2::new(52.0, 22.0), b).clicked() {
                        picked = Some((code.to_string(), name.to_string()));
                    }
                }
            });
        });
    });
    picked
}

/// 列表行：序号 + 名称 + 代码 + 市场 + 上移 / 下移 / 移除。
/// 返回 `(是否移除, 位移)`，避免在 egui 闭包里同时借用草稿。
fn wl_list_row(
    ui: &mut egui::Ui,
    index: usize,
    name: &str,
    code: &str,
    market: &str,
) -> (bool, isize) {
    let mut removed = false;
    let mut delta = 0isize;
    wl_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new(22.0, 22.0),
                egui::Label::new(
                    RichText::new(format!("{:02}", index + 1))
                        .size(10.5)
                        .color(UI_FAINT),
                ),
            );
            wl_badge(ui, market);
            ui.add_space(4.0);
            // 名称 / 代码固定占位，避免 Label 在 horizontal 布局里争夺剩余宽度，
            // 把右侧三个操作按钮压到折行宽度。
            ui.add_sized(
                Vec2::new(96.0, 22.0),
                egui::Label::new(RichText::new(name).size(12.5).color(UI_TEXT)),
            );
            ui.add_sized(
                Vec2::new(86.0, 22.0),
                egui::Label::new(RichText::new(code).size(10.5).color(UI_MUTED)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // right_to_left：先放的靠右，视觉顺序为 上移 / 下移 / 移除。
                if wl_text_button(ui, "移除", UI_ERR, 46.0) {
                    removed = true;
                }
                if wl_text_button(ui, "下移", UI_MUTED, 46.0) {
                    delta = 1;
                }
                if wl_text_button(ui, "上移", UI_MUTED, 46.0) {
                    delta = -1;
                }
            });
        });
    });
    (removed, delta)
}

/// 提交当前输入：只有精确代码可直接添加；名称 / 拼音必须从候选中点选，
/// 避免「回车把匹配到的第一只加进去」这种意料外的结果。
fn watchlist_submit(d: &mut SettingsDraft, view: &WatchlistView) {
    let query = d.query.trim().to_string();
    if query.is_empty() {
        d.inline_error = Some("先输入代码或名称".to_string());
        d.notice = None;
        return;
    }
    if let Some((code, added)) = settings_logic::direct_add_candidate(&query, &d.watchlist) {
        if added {
            d.inline_error = Some("已在自选中".to_string());
            d.notice = None;
        } else {
            let display = view
                .names
                .get(&code)
                .cloned()
                .or_else(|| view.direct.as_ref().and_then(|x| x.name.clone()))
                .unwrap_or_else(|| code.clone());
            watchlist_try_add(d, &code, &display);
        }
        return;
    }
    d.inline_error = Some("从下方选一只，或输入完整代码".to_string());
    d.notice = None;
}

/// P2 显示设置：只把**真正生效**的控件放在主区，假控件收进默认折叠区。
pub(crate) fn settings_display_page(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    // 第十八轮：本页只回答「任务栏显示什么、多久换一页」。
    // 主窗口字号 / 不透明度 / 刷新间隔按 schema 3 移到「外观」页。
    settings_section(ui, "显示内容");
    ui.horizontal(|ui| {
        ui.label(RichText::new("显示行情").size(12.0).color(UI_SUB));
        settings_switch(ui, &mut d.cfg.taskbar_quote_enabled);
        settings_hint(ui, "关闭后只显示名称");
    });
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        settings_chip(ui, "价格", &mut d.cfg.taskbar_show_price);
        settings_chip(ui, "涨跌幅", &mut d.cfg.taskbar_show_change);
        settings_chip(ui, "暗盘资金", &mut d.cfg.taskbar_show_dark_flow);
    });
    settings_section(ui, "封单骤减提醒");
    ui.horizontal(|ui| {
        ui.label(RichText::new("弹窗预警").size(12.0).color(UI_SUB));
        settings_switch(ui, &mut d.cfg.seal_alert_enabled);
        settings_hint(ui, "封单较峰值缩水且净撤离超阈值时提醒");
    });
    ui.horizontal(|ui| {
        ui.label(RichText::new("开板提醒").size(12.0).color(UI_SUB));
        settings_switch(ui, &mut d.cfg.seal_alert_open_board);
        settings_hint(ui, "封板→开板立即提醒，不受冷却限制");
    });
    settings_section(ui, "排列与切换");
    settings_field(ui, "每页显示", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 48.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.taskbar_per_page,
                    settings_logic::MIN_PER_PAGE..=settings_logic::MAX_PER_PAGE,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} 只", d.cfg.taskbar_per_page))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "切换间隔", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 48.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.taskbar_carousel_interval,
                    settings_logic::MIN_CAROUSEL..=settings_logic::MAX_CAROUSEL,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} s", d.cfg.taskbar_carousel_interval))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });

    settings_section(ui, "实时预览");
    settings_bar_preview(ui, &d.cfg);
    settings_hint(ui, "勾选上方开关，预览立即更新");
}

/// 外观页（第十八轮，对齐 `ui/settings.spec.js` schema 3 的 appearance）。
/// 旧版第三页是「量化预警」：8 个滑块 + 4 个无效按钮铺满整页，还写着
/// 「后台扫描 / 定时复盘尚未启用」这类开发黑话。现在：
/// - 主窗口三个即时生效项从原「显示设置」页搬来；
/// - 量化 / 导出 / 推送参数只保留在 config.json，本界面不提供开关；
/// - 主题与偏好默认折叠；版本与能力状态用一行短状态呈现，不写免责长句。
pub(crate) fn settings_appearance_page(
    ui: &mut egui::Ui,
    d: &mut SettingsDraft,
    quant_summary: Option<&quant_jobs::ScanSummary>,
) {
    settings_section(ui, "主窗口");
    settings_field(ui, "字号", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 62.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.font_size,
                    settings_logic::MIN_FONT_SIZE..=settings_logic::MAX_FONT_SIZE,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} px", d.cfg.font_size))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "不透明度", |ui| {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.add_sized(
                Vec2::new((w - 62.0).max(140.0), 22.0),
                egui::Slider::new(
                    &mut d.cfg.transparency,
                    settings_logic::MIN_TRANSPARENCY..=settings_logic::MAX_TRANSPARENCY,
                )
                .show_value(false),
            );
            ui.label(
                RichText::new(format!("{} %", d.cfg.transparency))
                    .size(11.5)
                    .color(UI_TEXT),
            );
        });
    });
    settings_field(ui, "刷新间隔", |ui| {
        ui.add(egui::TextEdit::singleline(&mut d.refresh_text).desired_width(52.0));
        settings_hint(ui, "1-60 秒");
    });

    egui::CollapsingHeader::new(RichText::new("外观风格").size(11.5).color(UI_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            settings_field(ui, "当前主题", |ui| {
                ui.label(RichText::new("苹果玻璃").size(12.0).color(UI_ACCENT));
            });
        });

    egui::CollapsingHeader::new(RichText::new("高级").size(11.5).color(UI_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            settings_hint(ui, "字体族与开机启动偏好保存在配置文件中");
            settings_field(ui, "字体族", |ui| {
                ui.add(egui::TextEdit::singleline(&mut d.cfg.font_family).desired_width(180.0));
            });
            ui.checkbox(&mut d.cfg.auto_start, "开机启动");
        });

    settings_section(ui, "关于");
    wl_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("版本 0.1.0  ·  拼音库 可选资源")
                .size(11.5)
                .color(UI_SUB),
        );
        // 说明文字用 UI_MUTED 而非 UI_FAINT：卡片底色比页面亮，暗灰会读不清。
        ui.label(
            RichText::new("量化扫描、收盘导出与消息推送暂未开放")
                .size(11.0)
                .color(UI_MUTED),
        );
        // P0-2 第二步：量化扫描只在 config.json 里 quant_enabled=true 时运行，
        // 界面不提供开关。这里如实显示最近一次刻度的统计（未运行时不显示）。
        if let Some(q) = quant_summary {
            let text = format!(
                "量化扫描：{} 只 / 命中 {} 只 / 信号 {} 条 / 放行 {} 条（跳过 {} · 失败 {}）",
                q.symbols.len(),
                q.hit_symbols(),
                q.signal_count(),
                q.push_allowed(),
                q.skipped_short,
                q.failed
            );
            ui.label(RichText::new(text).size(11.0).color(UI_MUTED));
        }
        ui.label(
            RichText::new("版本、构建号与校验值见 version.json")
                .size(11.0)
                .color(UI_MUTED),
        );
    });
}
