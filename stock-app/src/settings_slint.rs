//! 方案B M1：独立 Slint 设置窗进程（`stock-app --settings-ui`）。
//!
//! 背景：eframe（主窗）与 Slint 各自拥有 winit event loop，同进程不能共存，
//! 因此设置窗是**独立进程**，由托盘「设置」拉起（docs/SLINT_MIGRATION_PLAN.md §3b）。
//!
//! - IA：docs/SETTINGS_IA_PROPOSAL.md §0（用户最终拍板）：
//!   自选股（默认首页，左输入框+候选浮层 / 右列表拖拽排序+删除）→ 常规 → 外观 → 提醒 → 关于
//! - 风格：docs/UI_STYLE_SPEC.md（Win11 Fluent v3 暗色，accent #4CC2FF 仅浅语义）
//! - 生效模型：自动保存、立即生效（每个控件回调直接 config::save）
//! - 自选股删除：不弹确认，删除后 5 秒内可撤销（toast）
//!
//! UI 用 `slint::slint!` 宏内联编译，不引入 build.rs / slint-build 改动。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{ModelRc, SharedString, VecModel};

slint::slint! {
    #[edition = "1.19"]
    export global Bridge {
        callback page-changed(int);
        callback set-toggle(string, bool);
        callback step-value(string, int);
        callback set-font-family(string);
        callback candidates-changed(string);
        callback watch-accepted(string);
        callback watch-add(string);
        callback watch-remove(int);
        callback watch-undo();
        callback watch-undo-timeout();
        callback reorder(int, int);
        callback drag-move(int, int);
        callback drag-end();
        callback check-update();
    }

    export struct Candidate {
        code: string,
        name: string,
    }

    export struct WatchRow {
        code: string,
        name: string,
    }

    // ── 基础控件（v3 Fluent 暗色令牌）─────────────────────────────────

    component ToggleSwitch inherits Rectangle {
        in property <bool> checked;
        in property <string> key;
        width: 40px;
        height: 20px;
        border-radius: 10px;
        background: root.checked ? #4CC2FF : transparent;
        border-width: 1px;
        border-color: root.checked ? #4CC2FF : #6a6a6a;
        Rectangle {
            width: 14px;
            height: 14px;
            border-radius: 7px;
            y: 2px;
            x: root.checked ? parent.width - self.width - 3px : 3px;
            background: root.checked ? #1f1f1f : #9a9a9a;
        }
        TouchArea {
            clicked => {
                Bridge.set-toggle(root.key, !root.checked);
            }
        }
    }

    component Stepper inherits HorizontalLayout {
        in property <string> key;
        in property <int> value;
        width: 124px;
        height: 28px;
        spacing: 6px;
        Rectangle {
            width: 28px;
            border-radius: 6px;
            background: #333333;
            border-width: 1px;
            border-color: #555555;
            Text {
                width: parent.width;
                height: parent.height;
                text: "−";
                color: #c8c8c8;
                font-size: 14px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }
            TouchArea {
                clicked => {
                    Bridge.step-value(root.key, -1);
                }
            }
        }
        Rectangle {
            width: 56px;
            border-radius: 6px;
            background: transparent;
            border-width: 1px;
            border-color: #555555;
            Text {
                width: parent.width;
                height: parent.height;
                text: root.value;
                color: #ffffff;
                font-size: 13px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }
        }
        Rectangle {
            width: 28px;
            border-radius: 6px;
            background: #333333;
            border-width: 1px;
            border-color: #555555;
            Text {
                width: parent.width;
                height: parent.height;
                text: "+";
                color: #c8c8c8;
                font-size: 14px;
                horizontal-alignment: center;
                vertical-alignment: center;
            }
            TouchArea {
                clicked => {
                    Bridge.step-value(root.key, 1);
                }
            }
        }
    }

    component SettingRowBase inherits Rectangle {
        in property <string> label;
        in property <string> sub;
        height: 60px;
        border-radius: 8px;
        background: #2d2d2d;
        border-width: 1px;
        border-color: #3d3d3d;
        Text {
            x: 16px;
            y: root.sub == "" ? (parent.height - self.height) / 2 : 14px;
            text: root.label;
            color: #ffffff;
            font-size: 13px;
        }
        Text {
            x: 16px;
            y: 34px;
            visible: root.sub != "";
            text: root.sub;
            color: #9a9a9a;
            font-size: 11px;
        }
    }

    component ToggleRow inherits SettingRowBase {
        in property <string> key;
        in property <bool> checked;
        ToggleSwitch {
            key: root.key;
            checked: root.checked;
            x: parent.width - self.width - 16px;
            y: (parent.height - self.height) / 2;
        }
    }

    component StepperRow inherits SettingRowBase {
        in property <string> key;
        in property <int> value;
        Stepper {
            key: root.key;
            value: root.value;
            x: parent.width - self.width - 16px;
            y: (parent.height - self.height) / 2;
        }
    }

    component SectionTitle inherits Rectangle {
        in property <string> title;
        height: 32px;
        Text {
            x: 2px;
            y: (parent.height - self.height) / 2;
            text: root.title;
            color: #c8c8c8;
            font-size: 14px;
            font-weight: 600;
        }
    }

    component NavItem inherits Rectangle {
        in property <string> label;
        in property <int> index;
        in property <bool> active;
        height: 36px;
        border-radius: 6px;
        background: root.active ? #383838 : transparent;
        Rectangle {
            x: 0;
            width: 3px;
            height: 16px;
            y: (parent.height - self.height) / 2;
            border-radius: 2px;
            background: root.active ? #4CC2FF : transparent;
        }
        Text {
            x: 14px;
            y: (parent.height - self.height) / 2;
            text: root.label;
            color: root.active ? #ffffff : #c8c8c8;
            font-size: 12px;
        }
        TouchArea {
            clicked => {
                Bridge.page-changed(root.index);
            }
        }
    }

    component FontChip inherits Rectangle {
        in property <string> label;
        in property <bool> selected;
        height: 30px;
        border-radius: 15px;
        background: transparent;
        border-width: 1px;
        border-color: root.selected ? #4CC2FF : #5a5a5a;
        Text {
            x: (parent.width - self.width) / 2;
            y: (parent.height - self.height) / 2;
            text: root.label;
            color: root.selected ? #4CC2FF : #9a9a9a;
            font-size: 12px;
        }
        TouchArea {
            clicked => {
                Bridge.set-font-family(root.label);
            }
        }
    }

    // ── 主窗口 ────────────────────────────────────────────────────────
    export component SettingsUi inherits Window {
        width: 960px;
        height: 640px;
        title: "设置 · A股行情监控";
        background: #202020;
        default-font-family: "Microsoft YaHei UI";

        in property <int> page-index: 0;
        in property <bool> auto-start;
        in property <bool> taskbar-enabled;
        in property <bool> show-price;
        in property <bool> show-change;
        in property <bool> show-dark-flow;
        in property <bool> show-seal;
        in property <int> per-page;
        in property <int> carousel-interval;
        in property <int> main-per-page;
        in property <int> main-carousel-interval;
        in property <bool> seal-alert-enabled;
        in property <bool> seal-open-board;
        in-out property <bool> seal-advanced-open: false;
        in property <int> seal-window;
        in property <int> seal-cooldown;
        in property <int> seal-duration;
        in property <string> font-family;
        in property <int> font-size;
        in property <int> transparency;
        in property <[Candidate]> candidates;
        in property <[WatchRow]> watch-rows;
        in-out property <string> search-text;
        in-out property <int> drag-index: -1;
        in-out property <int> drop-index: -1;
        in-out property <bool> undo-visible: false;
        in-out property <string> undo-code;
        in property <string> version-text;
        in property <string> update-status;
        property <[string]> nav-labels: ["自选股", "常规", "外观", "提醒", "关于"];

        // ── 侧栏 280px：搜索框 + 图标导航 + 底部状态 ──
        Rectangle {
            x: 0;
            y: 0;
            width: 280px;
            height: parent.height;
            background: #2b2b2b;
            VerticalLayout {
                x: 0;
                y: 0;
                width: parent.width;
                height: parent.height;
                alignment: start;
                padding: 12px;
                spacing: 10px;
                Rectangle {
                    height: 32px;
                    border-radius: 8px;
                    background: #333333;
                    TextInput {
                        x: 10px;
                        y: (parent.height - self.height) / 2;
                        width: parent.width - 20px;
                        color: #c8c8c8;
                        font-size: 12px;
                    }
                }
                for label[i] in nav-labels: NavItem {
                    label: label;
                    index: i;
                    active: root.page-index == i;
                }
            }
            Text {
                x: 16px;
                y: parent.height - 56px;
                text: "修改会自动保存，立即生效";
                color: #7a7a7a;
                font-size: 11px;
            }
            Text {
                x: 16px;
                y: parent.height - 32px;
                text: root.version-text;
                color: #7a7a7a;
                font-size: 11px;
            }
        }

        // ── 内容区（滚动）──
        Flickable {
            x: 292px;
            y: 12px;
            width: parent.width - 292px - 16px;
            height: parent.height - 24px - 40px;
            VerticalLayout {
                alignment: start;
                spacing: 8px;

                // ── 页 0：自选股（默认首页，两列并排）──
                if root.page-index == 0: Text {
                    text: "自选股";
                    color: #ffffff;
                    font-size: 20px;
                    font-weight: 600;
                    height: 34px;
                }
                if root.page-index == 0: Rectangle {
                    height: 500px;
                    // 左列：输入框 + 候选
                    VerticalLayout {
                        x: 0;
                        y: 0;
                        width: 300px;
                        height: parent.height;
                        alignment: start;
                        spacing: 8px;
                        Text {
                            text: "添加自选股";
                            color: #c8c8c8;
                            font-size: 13px;
                            font-weight: 600;
                        }
                        Rectangle {
                            height: 34px;
                            border-radius: 8px;
                            background: #2d2d2d;
                            border-width: 1px;
                            border-color: #3d3d3d;
                            TextInput {
                                x: 12px;
                                y: (parent.height - self.height) / 2;
                                width: parent.width - 24px;
                                color: #ffffff;
                                font-size: 13px;
                                text <=> root.search-text;
                                edited() => {
                                    Bridge.candidates-changed(self.text);
                                }
                                accepted() => {
                                    Bridge.watch-accepted(self.text);
                                }
                            }
                        }
                        Text {
                            visible: root.search-text == "";
                            text: "输入代码 / 名称 / 拼音首字母，回车添加第一条候选";
                            color: #7a7a7a;
                            font-size: 11px;
                            wrap: word-wrap;
                        }
                        Text {
                            visible: root.search-text != "" && root.candidates.length == 0;
                            text: "没有匹配的候选";
                            color: #7a7a7a;
                            font-size: 11px;
                        }
                    }
                    // 候选浮层（浮在输入框下方，可覆盖右列）
                    Rectangle {
                        visible: root.search-text != "" && root.candidates.length > 0;
                        x: 0;
                        y: 84px;
                        width: 300px;
                        height: root.candidates.length >= 6 ? 214px : root.candidates.length * 34px + 6px;
                        background: #2b2b2b;
                        border-radius: 8px;
                        border-width: 1px;
                        border-color: #4CC2FF;
                        clip: true;
                        Flickable {
                            x: 0;
                            y: 0;
                            width: parent.width;
                            height: parent.height;
                            content-height: root.candidates.length * 34px;
                            for c in root.candidates: Rectangle {
                                height: 34px;
                                width: parent.width;
                                ta := TouchArea {
                                    clicked => {
                                        Bridge.watch-add(c.code);
                                    }
                                }
                                background: ta.has-hover ? #383838 : transparent;
                                HorizontalLayout {
                                    padding-left: 12px;
                                    padding-right: 12px;
                                    spacing: 8px;
                                    Text {
                                        text: c.code;
                                        color: #4CC2FF;
                                        font-size: 12px;
                                        width: 84px;
                                        vertical-alignment: center;
                                    }
                                    Text {
                                        text: c.name;
                                        color: #c8c8c8;
                                        font-size: 12px;
                                        horizontal-stretch: 1;
                                        vertical-alignment: center;
                                    }
                                }
                            }
                        }
                    }
                    // 右列：自选股列表（拖拽排序 + 行尾删除）
                    VerticalLayout {
                        x: 316px;
                        width: parent.width - 316px;
                        height: parent.height;
                        alignment: start;
                        spacing: 8px;
                        Text {
                            text: "自选股列表（拖拽排序；行尾删除，删除后 5 秒内可撤销）";
                            color: #c8c8c8;
                            font-size: 13px;
                            font-weight: 600;
                        }
                        Text {
                            visible: root.watch-rows.length == 0;
                            text: "暂无自选股，在左侧搜索添加";
                            color: #7a7a7a;
                            font-size: 12px;
                        }
                        Flickable {
                            width: parent.width;
                            height: 440px;
                            content-height: root.watch-rows.length * 36px;
                            for w[i] in root.watch-rows: Rectangle {
                                y: i * 36px;
                                height: 32px;
                                width: parent.width;
                                border-radius: 6px;
                                background: root.drag-index == i ? #313131 : (root.drop-index == i ? #383838 : #2d2d2d);
                                border-width: 1px;
                                border-color: root.drag-index == i ? #4CC2FF : #3d3d3d;
                                drag := TouchArea {
                                    moved => {
                                        if (root.drag-index < 0) {
                                            root.drag-index = i;
                                        }
                                        Bridge.drag-move(i, i * 36 + (self.mouse-y / 1px));
                                    }
                                    pointer-event(e) => {
                                        if (e.kind == PointerEventKind.up && root.drag-index >= 0) {
                                            Bridge.drag-end();
                                        }
                                    }
                                }
                                HorizontalLayout {
                                    padding-left: 12px;
                                    padding-right: 8px;
                                    spacing: 8px;
                                    Text {
                                        text: "≡";
                                        color: #7a7a7a;
                                        font-size: 12px;
                                        width: 16px;
                                        vertical-alignment: center;
                                    }
                                    Text {
                                        text: w.code;
                                        color: #ffffff;
                                        font-size: 13px;
                                        width: 88px;
                                        vertical-alignment: center;
                                    }
                                    Text {
                                        text: w.name;
                                        color: #9a9a9a;
                                        font-size: 12px;
                                        horizontal-stretch: 1;
                                        vertical-alignment: center;
                                    }
                                    Rectangle {
                                        width: 24px;
                                        height: 24px;
                                        border-radius: 6px;
                                        background: dt.has-hover ? #402020 : transparent;
                                        Text {
                                            width: parent.width;
                                            height: parent.height;
                                            text: "×";
                                            color: #e06060;
                                            font-size: 12px;
                                            horizontal-alignment: center;
                                            vertical-alignment: center;
                                        }
                                        dt := TouchArea {
                                            clicked => {
                                                Bridge.watch-remove(i);
                                            }
                                            pointer-event(e) => {
                                                if (e.kind == PointerEventKind.up && root.drag-index >= 0) {
                                                    Bridge.drag-end();
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // ── 页 1：常规 ──
                if root.page-index == 1: Text {
                    text: "常规";
                    color: #ffffff;
                    font-size: 20px;
                    font-weight: 600;
                    height: 34px;
                }
                if root.page-index == 1: ToggleRow {
                    label: "开机自动启动";
                    sub: "登录 Windows 后自动运行主程序";
                    key: "auto_start";
                    checked: root.auto-start;
                }
                if root.page-index == 1: SectionTitle {
                    title: "主界面";
                }
                if root.page-index == 1: StepperRow {
                    label: "每页个数";
                    sub: "主界面每页显示的股票只数，1–20";
                    key: "main_per_page";
                    value: root.main-per-page;
                }
                if root.page-index == 1: StepperRow {
                    label: "切换间隔";
                    sub: "主界面翻页 / 轮播间隔，秒，1–60";
                    key: "main_carousel_interval";
                    value: root.main-carousel-interval;
                }
                if root.page-index == 1: SectionTitle {
                    title: "任务栏行情";
                }
                if root.page-index == 1: ToggleRow {
                    label: "启用任务栏行情";
                    sub: "在系统任务栏显示滚动行情";
                    key: "taskbar_quote_enabled";
                    checked: root.taskbar-enabled;
                }
                if root.page-index == 1: StepperRow {
                    label: "每页个数";
                    sub: "任务栏每页显示的股票只数，1–20";
                    key: "taskbar_per_page";
                    value: root.per-page;
                }
                if root.page-index == 1: StepperRow {
                    label: "切换间隔";
                    sub: "任务栏轮播间隔，秒，1–60";
                    key: "taskbar_carousel_interval";
                    value: root.carousel-interval;
                }

                // ── 页 2：外观 ──
                if root.page-index == 2: Text {
                    text: "外观";
                    color: #ffffff;
                    font-size: 20px;
                    font-weight: 600;
                    height: 34px;
                }
                if root.page-index == 2: StepperRow {
                    label: "界面字号";
                    sub: "8–32";
                    key: "font_size";
                    value: root.font-size;
                }
                if root.page-index == 2: StepperRow {
                    label: "不透明度";
                    sub: "0–100";
                    key: "transparency";
                    value: root.transparency;
                }
                if root.page-index == 2: SectionTitle {
                    title: "字体";
                }
                if root.page-index == 2: Rectangle {
                    height: 60px;
                    border-radius: 8px;
                    background: #2d2d2d;
                    border-width: 1px;
                    border-color: #3d3d3d;
                    Text {
                        x: 16px;
                        y: (parent.height - self.height) / 2;
                        text: "字体族";
                        color: #ffffff;
                        font-size: 13px;
                    }
                    HorizontalLayout {
                        x: 100px;
                        y: 15px;
                        width: parent.width - 116px;
                        height: 30px;
                        spacing: 8px;
                        FontChip {
                            label: "微软雅黑";
                            width: 88px;
                            selected: root.font-family == "微软雅黑";
                        }
                        FontChip {
                            label: "Segoe UI";
                            width: 88px;
                            selected: root.font-family == "Segoe UI";
                        }
                        FontChip {
                            label: "宋体";
                            width: 64px;
                            selected: root.font-family == "宋体";
                        }
                        FontChip {
                            label: "黑体";
                            width: 64px;
                            selected: root.font-family == "黑体";
                        }
                    }
                }

                // ── 页 3：提醒 ──
                if root.page-index == 3: Text {
                    text: "提醒";
                    color: #ffffff;
                    font-size: 20px;
                    font-weight: 600;
                    height: 34px;
                }
                if root.page-index == 3: ToggleRow {
                    label: "封单骤降提醒";
                    sub: "封单快速缩水时弹窗提醒";
                    key: "seal_alert_enabled";
                    checked: root.seal-alert-enabled;
                }
                if root.page-index == 3: ToggleRow {
                    label: "开板立即提醒";
                    sub: "封板 → 开板时立即提醒，不受冷却限制";
                    key: "seal_alert_open_board";
                    checked: root.seal-open-board;
                }
                if root.page-index == 3: Rectangle {
                    height: 44px;
                    border-radius: 8px;
                    background: #2d2d2d;
                    border-width: 1px;
                    border-color: #3d3d3d;
                    Text {
                        x: 16px;
                        y: (parent.height - self.height) / 2;
                        text: root.seal-advanced-open ? "高级参数 ▲" : "高级参数 ▼";
                        color: #9a9a9a;
                        font-size: 12px;
                    }
                    TouchArea {
                        clicked => {
                            root.seal-advanced-open = !root.seal-advanced-open;
                        }
                    }
                }
                if root.page-index == 3 && root.seal-advanced-open: StepperRow {
                    label: "评估窗口";
                    sub: "秒，30–900";
                    key: "seal_alert_window";
                    value: root.seal-window;
                }
                if root.page-index == 3 && root.seal-advanced-open: StepperRow {
                    label: "提醒冷却";
                    sub: "秒，0–3600";
                    key: "seal_alert_cooldown";
                    value: root.seal-cooldown;
                }
                if root.page-index == 3 && root.seal-advanced-open: StepperRow {
                    label: "封板时长门槛";
                    sub: "秒，0–900";
                    key: "seal_alert_min_seal_duration";
                    value: root.seal-duration;
                }

                // ── 页 4：关于 ──
                if root.page-index == 4: Text {
                    text: "关于";
                    color: #ffffff;
                    font-size: 20px;
                    font-weight: 600;
                    height: 34px;
                }
                if root.page-index == 4: Rectangle {
                    height: 64px;
                    border-radius: 8px;
                    background: #2d2d2d;
                    border-width: 1px;
                    border-color: #3d3d3d;
                    Text {
                        x: 16px;
                        y: 12px;
                        text: "A股行情监控 stock-app";
                        color: #ffffff;
                        font-size: 13px;
                    }
                    Text {
                        x: 16px;
                        y: 36px;
                        text: root.version-text;
                        color: #9a9a9a;
                        font-size: 11px;
                    }
                }
                if root.page-index == 4: Rectangle {
                    height: 60px;
                    border-radius: 8px;
                    background: #2d2d2d;
                    border-width: 1px;
                    border-color: #3d3d3d;
                    Text {
                        x: 16px;
                        y: (parent.height - self.height) / 2;
                        width: parent.width - 140px;
                        height: parent.height;
                        vertical-alignment: center;
                        wrap: word-wrap;
                        text: root.update-status == "" ? "点击「检查更新」查看当前版本与检查状态" : root.update-status;
                        color: #9a9a9a;
                        font-size: 11px;
                    }
                    Rectangle {
                        width: 96px;
                        height: 30px;
                        border-radius: 8px;
                        x: parent.width - self.width - 16px;
                        y: 15px;
                        background: cu.has-hover ? #6FD4FF : #4CC2FF;
                        Text {
                            width: parent.width;
                            height: parent.height;
                            text: "检查更新";
                            color: #1f1f1f;
                            font-size: 12px;
                            horizontal-alignment: center;
                            vertical-alignment: center;
                        }
                        cu := TouchArea {
                            clicked => {
                                Bridge.check-update();
                            }
                        }
                    }
                }
            }
        }

        // ── 页脚 40px ──
        Rectangle {
            x: 280px;
            y: parent.height - 40px;
            width: parent.width - 280px;
            height: 40px;
            Text {
                x: 16px;
                y: (parent.height - self.height) / 2;
                text: "修改会自动保存，立即生效";
                color: #7a7a7a;
                font-size: 11px;
            }
        }

        // ── 撤销提示（删除后 5 秒内可撤销，不弹确认框）──
        Rectangle {
            visible: root.undo-visible;
            width: 300px;
            height: 36px;
            x: (parent.width - self.width) / 2;
            y: parent.height - 64px;
            border-radius: 8px;
            background: #333333;
            border-width: 1px;
            border-color: #4CC2FF;
            HorizontalLayout {
                x: 0;
                y: 0;
                width: parent.width;
                height: parent.height;
                padding-left: 12px;
                padding-right: 8px;
                spacing: 8px;
                Text {
                    text: "已删除 " + root.undo-code;
                    color: #c8c8c8;
                    font-size: 12px;
                    horizontal-stretch: 1;
                    vertical-alignment: center;
                }
                Rectangle {
                    width: 52px;
                    height: 24px;
                    border-radius: 6px;
                    border-width: 1px;
                    border-color: #4CC2FF;
                    Text {
                        width: parent.width;
                        height: parent.height;
                        text: "撤销";
                        color: #4CC2FF;
                        font-size: 12px;
                        horizontal-alignment: center;
                        vertical-alignment: center;
                    }
                    TouchArea {
                        clicked => {
                            Bridge.watch-undo();
                            root.undo-visible = false;
                        }
                    }
                }
            }
            Timer {
                interval: 5s;
                running: root.undo-visible;
                triggered => {
                    root.undo-visible = false;
                    Bridge.watch-undo-timeout();
                }
            }
        }
    }
}

/// 每行高度（视口内绝对定位），与 .slint 里 `i * 36px` 保持一致。
const WATCH_ROW_H: i32 = 36;

/// 设置窗运行期状态：配置 + 股票库 + 自选股 + 候选 + 待撤销项。
struct State {
    cfg: crate::config::AppConfig,
    store: Option<stock_core::StockStore>,
    /// code → 名称（启动期一次性装入，避免逐只查库）
    names: HashMap<String, String>,
    watch: Vec<String>,
    /// 最近一次候选查询命中的 code 列表（回车取第一条）
    candidates: Vec<String>,
    /// T7：最近一次候选查询串；同串重复触发（焦点变化等）不再扫 SQLite
    last_candidate_query: String,
    /// 最近一次删除（code, 原下标），toast 过期或撤销后清空
    undo: Option<(String, usize)>,
}

/// 入口：阻塞到设置窗关闭。由 `main` 的 `CliAction::SettingsUi` 分支调用。
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    crate::trace_log("settings_slint: start");
    let ui = SettingsUi::new()?;
    let cfg = crate::config::load();
    let codes = crate::app::load_watchlist();

    // 股票库只读打开：候选 / 名称解析。失败静默降级（候选不可用，代码直输仍可添加）。
    let store =
        stock_core::StockStore::open_read_only(crate::config::data_dir().join("stocks.db")).ok();
    let names: HashMap<String, String> = store
        .as_ref()
        .and_then(|s| s.all().ok())
        .map(|rows| rows.into_iter().map(|r| (r.code, r.name)).collect())
        .unwrap_or_default();

    sync_all(&ui, &cfg);
    ui.set_version_text(SharedString::from(format!(
        "版本 {} · Slint 设置窗（方案B M1）",
        env!("CARGO_PKG_VERSION")
    )));

    let state = Arc::new(Mutex::new(State {
        cfg,
        store,
        names,
        watch: codes,
        candidates: Vec::new(),
        last_candidate_query: String::new(),
        undo: None,
    }));

    // ── 页签切换 ──
    let weak = ui.as_weak();
    ui.global::<Bridge>().on_page_changed(move |page: i32| {
        if let Some(ui) = weak.upgrade() {
            ui.set_page_index(page.clamp(0, 4));
        }
    });

    // ── 开关（自动保存）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_set_toggle(move |key: SharedString, value: bool| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            let key_str = key.as_str();
            // T7：同值重复下发不触发磁盘写入（步进器连点时仍逐次生效）。
            let unchanged = match key_str {
                "auto_start" => st.cfg.auto_start == value,
                "taskbar_quote_enabled" => st.cfg.taskbar_quote_enabled == value,
                "taskbar_show_price" => st.cfg.taskbar_show_price == value,
                "taskbar_show_change" => st.cfg.taskbar_show_change == value,
                "taskbar_show_dark_flow" => st.cfg.taskbar_show_dark_flow == value,
                "taskbar_show_seal" => st.cfg.taskbar_show_seal == value,
                "seal_alert_enabled" => st.cfg.seal_alert_enabled == value,
                "seal_alert_open_board" => st.cfg.seal_alert_open_board == value,
                _ => false,
            };
            if unchanged {
                return;
            }
            let applied = match key_str {
                "auto_start" => {
                    st.cfg.auto_start = value;
                    true
                }
                "taskbar_quote_enabled" => {
                    st.cfg.taskbar_quote_enabled = value;
                    true
                }
                "taskbar_show_price" => {
                    st.cfg.taskbar_show_price = value;
                    true
                }
                "taskbar_show_change" => {
                    st.cfg.taskbar_show_change = value;
                    true
                }
                "taskbar_show_dark_flow" => {
                    st.cfg.taskbar_show_dark_flow = value;
                    true
                }
                "taskbar_show_seal" => {
                    st.cfg.taskbar_show_seal = value;
                    true
                }
                "seal_alert_enabled" => {
                    st.cfg.seal_alert_enabled = value;
                    true
                }
                "seal_alert_open_board" => {
                    st.cfg.seal_alert_open_board = value;
                    true
                }
                _ => false,
            };
            if applied {
                commit(&ui, &mut st.cfg, &key);
            }
        });

    // ── 步进器（自动保存）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_step_value(move |key: SharedString, delta: i32| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            let Some(cur) = current_value(&st.cfg, &key) else {
                return;
            };
            let Some(v) = stepped_value(&key, cur, delta) else {
                return;
            };
            apply_value(&mut st.cfg, &key, v);
            commit(&ui, &mut st.cfg, &key);
        });

    // ── 字体族（落盘偏好；TODO(M2)：主窗迁移 Slint 后接线渲染，egui 侧由
    // STOCK_APP_FONT 决定，本轮不动渲染层）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_set_font_family(move |fam: SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            if st.cfg.font_family != fam.as_str() {
                st.cfg.font_family = fam.to_string();
                commit(&ui, &mut st.cfg, "font_family");
            }
        });

    // ── 候选查询（代码 / 名称 / 拼音）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_candidates_changed(move |q: SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            let query = q.trim();
            if st.last_candidate_query == query {
                return;
            }
            st.last_candidate_query = query.to_string();
            let mut rows: Vec<Candidate> = Vec::new();
            if !query.is_empty() {
                if let Some(s) = st.store.as_ref() {
                    if let Ok(found) = s.search(query, 8) {
                        st.candidates = found.iter().map(|r| r.code.clone()).collect();
                        rows = found
                            .into_iter()
                            .map(|r| Candidate {
                                code: r.code.into(),
                                name: r.name.into(),
                            })
                            .collect();
                    }
                }
            }
            if query.is_empty() {
                st.candidates.clear();
            }
            ui.set_candidates(ModelRc::from(Rc::new(VecModel::from(rows))));
        });

    // ── 自选股：回车添加第一条候选（或直接输入合法代码）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_watch_accepted(move |text: SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            let code = st
                .candidates
                .first()
                .cloned()
                .unwrap_or_else(|| text.trim().to_string());
            add_code(&ui, &mut st, &code);
        });

    // ── 自选股：点击候选添加 ──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_watch_add(move |code: SharedString| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
            add_code(&ui, &mut st, code.trim());
        });

    // ── 自选股：删除（不弹确认，5 秒内可撤销）──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>().on_watch_remove(move |index: i32| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
        if index < 0 || index as usize >= st.watch.len() {
            return;
        }
        let code = st.watch.remove(index as usize);
        st.undo = Some((code.clone(), index as usize));
        save_watchlist_safely(&st);
        refresh_watch(&ui, &st);
        ui.set_undo_code(SharedString::from(code));
        ui.set_undo_visible(true);
        crate::trace_log("watchlist removed (undo armed)");
    });

    // ── 自选股：撤销删除 ──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>().on_watch_undo(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((code, idx)) = st.undo.take() {
            let pos = idx.min(st.watch.len());
            st.watch.insert(pos, code);
            save_watchlist_safely(&st);
            refresh_watch(&ui, &st);
            crate::trace_log("watchlist undo applied");
        }
        ui.set_undo_visible(false);
    });

    // ── 自选股：撤销过期（toast 5 秒自动关闭）──
    let st = state.clone();
    ui.global::<Bridge>().on_watch_undo_timeout(move || {
        st.lock().unwrap_or_else(|p| p.into_inner()).undo = None;
    });

    // ── 拖拽排序：移动中只更新落点高亮 ──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>()
        .on_drag_move(move |_row: i32, y: i32| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let st = st.lock().unwrap_or_else(|p| p.into_inner());
            if st.watch.is_empty() {
                return;
            }
            let n = st.watch.len() as i32;
            let drop = ((y + WATCH_ROW_H / 2) / WATCH_ROW_H).clamp(0, n - 1);
            ui.set_drop_index(drop);
        });

    // ── 拖拽排序：松手提交 ──
    let weak = ui.as_weak();
    let st = state.clone();
    ui.global::<Bridge>().on_drag_end(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
        let from = ui.get_drag_index();
        let to = ui.get_drop_index();
        ui.set_drag_index(-1);
        ui.set_drop_index(-1);
        if from < 0 || from as usize >= st.watch.len() {
            return;
        }
        if to < 0 || to == from || to as usize >= st.watch.len() {
            return;
        }
        let code = st.watch.remove(from as usize);
        let pos = (to as usize).min(st.watch.len());
        st.watch.insert(pos, code);
        save_watchlist_safely(&st);
        refresh_watch(&ui, &st);
        crate::trace_log(&format!("watchlist reordered: {from} -> {to}"));
    });

    // ── 关于：检查更新（占位；不发起网络请求，不伪造结论）──
    let weak = ui.as_weak();
    ui.global::<Bridge>().on_check_update(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        ui.set_update_status(SharedString::from(format!(
            "检查更新（占位）：更新接口尚未接入，本轮未发起任何网络请求。当前版本 {}",
            env!("CARGO_PKG_VERSION")
        )));
    });

    ui.run()?;
    crate::trace_log("settings_slint: exit");
    Ok(())
}

/// 每次变更后：sanitize → 落盘（失败只记 trace_log）→ 回写全部属性（收敛后的值）。
fn commit(ui: &SettingsUi, cfg: &mut crate::config::AppConfig, what: &str) {
    cfg.sanitize();
    // 与窗口位置保存共用命名互斥：读磁盘最新版 → 只覆盖设置窗管理的字段 → 写回。
    // 这样主进程刚写的 window_pos 等键不会被设置窗的旧内存快照回滚。
    let _lock = crate::config::ConfigLock::acquire();
    let mut merged = match std::fs::read_to_string(crate::config::config_path()) {
        Ok(text) => match serde_json::from_str::<crate::config::AppConfig>(&text) {
            Ok(mut disk) => {
                disk.sanitize();
                disk
            }
            Err(_) => cfg.clone(),
        },
        Err(_) => cfg.clone(),
    };
    merged.auto_start = cfg.auto_start;
    merged.taskbar_quote_enabled = cfg.taskbar_quote_enabled;
    merged.taskbar_show_price = cfg.taskbar_show_price;
    merged.taskbar_show_change = cfg.taskbar_show_change;
    merged.taskbar_show_dark_flow = cfg.taskbar_show_dark_flow;
    merged.taskbar_show_seal = cfg.taskbar_show_seal;
    merged.seal_alert_enabled = cfg.seal_alert_enabled;
    merged.seal_alert_open_board = cfg.seal_alert_open_board;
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
    *cfg = merged;
    match crate::config::save(cfg) {
        Ok(()) => crate::trace_log(&format!("settings auto-saved: {what}")),
        Err(e) => crate::trace_log(&format!("settings save FAILED: {what}: {e}")),
    }
    sync_all(ui, cfg);
}

fn sync_all(ui: &SettingsUi, cfg: &crate::config::AppConfig) {
    ui.set_auto_start(cfg.auto_start);
    ui.set_taskbar_enabled(cfg.taskbar_quote_enabled);
    ui.set_show_price(cfg.taskbar_show_price);
    ui.set_show_change(cfg.taskbar_show_change);
    ui.set_show_dark_flow(cfg.taskbar_show_dark_flow);
    ui.set_show_seal(cfg.taskbar_show_seal);
    ui.set_per_page(cfg.taskbar_per_page as i32);
    ui.set_carousel_interval(cfg.taskbar_carousel_interval as i32);
    ui.set_main_per_page(cfg.main_per_page as i32);
    ui.set_main_carousel_interval(cfg.main_carousel_interval as i32);
    ui.set_seal_alert_enabled(cfg.seal_alert_enabled);
    ui.set_seal_open_board(cfg.seal_alert_open_board);
    ui.set_seal_window(cfg.seal_alert_window as i32);
    ui.set_seal_cooldown(cfg.seal_alert_cooldown as i32);
    ui.set_seal_duration(cfg.seal_alert_min_seal_duration as i32);
    ui.set_font_family(SharedString::from(cfg.font_family.clone()));
    ui.set_font_size(cfg.font_size as i32);
    ui.set_transparency(cfg.transparency as i32);
}

/// 纯函数：步进收敛（新值 = 当前值 + delta，收敛到各键合法区间）。
/// 返回 None 表示键未接 UI（保持现状）。
fn stepped_value(key: &str, cur: i64, delta: i32) -> Option<i64> {
    let d = delta as i64;
    let v = match key {
        "font_size" => (cur + d).clamp(8, 32),
        "transparency" => (cur + d).clamp(0, 100),
        "main_per_page" | "taskbar_per_page" => (cur + d).clamp(1, 20),
        "main_carousel_interval" | "taskbar_carousel_interval" => (cur + d).clamp(1, 60),
        "seal_alert_window" => (cur + d).clamp(30, 900),
        "seal_alert_cooldown" => (cur + d).clamp(0, 3600),
        "seal_alert_min_seal_duration" => (cur + d).clamp(0, 900),
        _ => return None,
    };
    Some(v)
}

/// 纯函数：读取步进器键的当前值（None = 未接 UI）。
fn current_value(cfg: &crate::config::AppConfig, key: &str) -> Option<i64> {
    Some(match key {
        "font_size" => cfg.font_size as i64,
        "transparency" => cfg.transparency as i64,
        "main_per_page" => cfg.main_per_page as i64,
        "main_carousel_interval" => cfg.main_carousel_interval as i64,
        "taskbar_per_page" => cfg.taskbar_per_page as i64,
        "taskbar_carousel_interval" => cfg.taskbar_carousel_interval as i64,
        "seal_alert_window" => cfg.seal_alert_window as i64,
        "seal_alert_cooldown" => cfg.seal_alert_cooldown as i64,
        "seal_alert_min_seal_duration" => cfg.seal_alert_min_seal_duration as i64,
        _ => return None,
    })
}

/// 纯函数（current_value 的逆）：把收敛后的值写回配置。
fn apply_value(cfg: &mut crate::config::AppConfig, key: &str, v: i64) {
    match key {
        "font_size" => cfg.font_size = v as u8,
        "transparency" => cfg.transparency = v as u8,
        "main_per_page" => cfg.main_per_page = v as u32,
        "main_carousel_interval" => cfg.main_carousel_interval = v as u64,
        "taskbar_per_page" => cfg.taskbar_per_page = v as u32,
        "taskbar_carousel_interval" => cfg.taskbar_carousel_interval = v as u64,
        "seal_alert_window" => cfg.seal_alert_window = v as u64,
        "seal_alert_cooldown" => cfg.seal_alert_cooldown = v as u64,
        "seal_alert_min_seal_duration" => cfg.seal_alert_min_seal_duration = v as u64,
        _ => {}
    }
}

/// 添加自选股：规范化 → 去重 → 落盘 → 刷新列表 → 清空候选与输入框。
fn add_code(ui: &SettingsUi, st: &mut State, code_raw: &str) {
    let Some(code) = crate::model::normalize_code(code_raw) else {
        return;
    };
    if !st.watch.contains(&code) {
        st.watch.push(code);
        save_watchlist_safely(st);
        crate::trace_log("watchlist added");
    }
    refresh_watch(ui, st);
    st.candidates.clear();
    ui.set_search_text(SharedString::from(""));
    ui.set_candidates(ModelRc::from(Rc::new(VecModel::from(
        Vec::<Candidate>::new(),
    ))));
}

/// 自选股落盘（失败只记 trace_log，UI 保持当前内存态）。
fn save_watchlist_safely(st: &State) {
    if let Err(e) = crate::app::save_watchlist(&st.watch) {
        crate::trace_log(&format!("watchlist save failed: {e}"));
    }
}

/// 用 names 表刷新右侧列表模型（code + 名称）。
fn refresh_watch(ui: &SettingsUi, st: &State) {
    let rows: Vec<WatchRow> = st
        .watch
        .iter()
        .map(|c| WatchRow {
            code: SharedString::from(c.clone()),
            name: SharedString::from(st.names.get(c).cloned().unwrap_or_default()),
        })
        .collect();
    ui.set_watch_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
}

#[cfg(test)]
mod tests {
    use super::stepped_value;

    #[test]
    fn stepped_value_clamps_each_key() {
        assert_eq!(stepped_value("font_size", 8, -1), Some(8));
        assert_eq!(stepped_value("font_size", 13, 1), Some(14));
        assert_eq!(stepped_value("transparency", 100, 5), Some(100));
        assert_eq!(stepped_value("transparency", 0, -5), Some(0));
        assert_eq!(stepped_value("main_per_page", 1, -1), Some(1));
        assert_eq!(stepped_value("main_per_page", 20, 1), Some(20));
        assert_eq!(stepped_value("taskbar_carousel_interval", 60, 1), Some(60));
        assert_eq!(stepped_value("seal_alert_window", 30, -1), Some(30));
        assert_eq!(stepped_value("seal_alert_cooldown", 0, -1), Some(0));
        assert_eq!(
            stepped_value("seal_alert_min_seal_duration", 900, 1),
            Some(900)
        );
        assert_eq!(stepped_value("unknown_key", 1, 1), None);
    }
}
