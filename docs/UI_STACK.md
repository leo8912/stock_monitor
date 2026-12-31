# UI 栈：现状与迁移史（单一 GPUI）

> 基线：2026-12-22（build158；单一 GPUI 栈自 build143 建立，桌面入口自 build158 为 GUI 子系统）。本文是现行 UI 栈的权威说明；旧 `SLINT_MIGRATION_PLAN.md` 已归档，不再代表现状。
> 视觉规范见 [`UI_STYLE_SPEC.md`](UI_STYLE_SPEC.md)；设置窗 IA 见 [`SETTINGS_IA_PROPOSAL.md`](SETTINGS_IA_PROPOSAL.md) §0；验收见 [`DESKTOP_ACCEPTANCE.md`](DESKTOP_ACCEPTANCE.md)。

## 1. 当前只有一套 UI：GPUI

| 界面 | 实现 | 进程 / 窗口 | 说明 |
|---|---|---|---|
| 主行情窗 | [`gpui_main.rs`](../stock-app/src/gpui_main.rs) | 主进程，自绘无边框窗口 | 拖动、右键菜单、位置记忆；每 50ms 消费 `StockApp::tick()` 的 `UiFrame` |
| 任务栏行情条 | [`gpui_taskbar.rs`](../stock-app/src/gpui_taskbar.rs) | 主进程，独立窗口 | 与主窗共用 GPUI 应用循环；只读 `bar_snapshot()`；Win32 协调在 `taskbar.rs` |
| 设置窗 | [`settings_gpui.rs`](../stock-app/src/settings_gpui.rs) | 独立进程 `--settings-ui` | 六页、自动保存、约 1 秒热重载；由托盘/菜单或 CLI 启动 |
| 右键菜单 | [`gpui_menu.rs`](../stock-app/src/gpui_menu.rs) | 主进程，透明弹出窗 | 主窗、行情条、托盘共用；纯函数 `place_menu` 负责屏内定位 |
| 波浪分析 / 指标对比 | [`gpui_dialogs.rs`](../stock-app/src/gpui_dialogs.rs) | 主进程，普通窗口 | 同进程同事件循环；后台线程取数，按 generation 只接收最新请求结果 |

- **依赖**：GPUI 来自仓库内 [`third_party/gpui`](../third_party/gpui)，上游 main `0905f88` 的本地源码副本，独立 workspace。`stock-app` 已不再依赖 Slint，也不再有 egui/eframe。
- **平台**：桌面 GUI **仅 Windows**；非 Windows 上 `Gui` / `SettingsUi` 返回明确错误，CLI（`--once`、`--stats`、`--push-dry-run`、`--trigger-export`、`--help`）不受影响。
- **弹窗入口**：主窗菜单发 `UiCommand::OpenWave` / `UiCommand::OpenCompare`，`StockApp::dispatch` 返回 roster / selected，由 `gpui_main` 在同一个 `&mut App` 中打开窗口。`STOCK_APP_HELPER_DIALOG` 与 `*_slint.rs` 均已删除。
- **主题令牌**：颜色、统一界面字体 `FONT_UI` 与输入占位色集中在 `stock-app/src/gpui_theme.rs`；窗口生产代码按语义名引用，不在各自文件重复色值。`docs/UI_STYLE_SPEC.md` 仍是人读规范。

## 2. UI 与业务的分界

- **UI → 业务**：只有 `UiCommand`（`SaveWindowPos`、`OpenSettings`、`OpenWave { row_index }`、`OpenCompare`）交给 `StockApp::dispatch`；业务返回 `UiEffect`（`None`、`OpenSettings`、`OpenWave { selected, roster }`、`OpenCompare { roster }`），窗口层只执行窗口动作。
- **业务 → UI**：`StockApp::frame()` 生成只读 `UiFrame`（配置、行、广度、封单标志、页码、版本）；行情条用 `bar_snapshot()`。
- **后台 → 业务**：`app/inbox.rs` 的 `WorkerInbox`：行情、广度、暗盘为「最新值覆盖」，封单提醒为独立 FIFO 事件队列，不因 UI 合并快照而丢失；`StockApp::drain()` 用 `Arc::ptr_eq` 丢弃自选股变更前的旧代行情/提醒。
- **封单提醒**：`SealAlertTracker` 在 quotes worker 每拍取数后评估，UI 只消费事件并弹出提醒。
- **休市闸门**：`app/polling.rs` 的 `should_poll_market()`；开市时段及午休/收盘后 10 分钟宽限外暂停行情、暗盘、广度轮询，每秒重检，开盘自动恢复。
- **指标规则**：`stock-app/src/indicator_lab.rs::active_lab_rule()`（原 `compare_slint.rs`），worker 每 600 秒扫描并写 `indicator_lab.sqlite`；设置窗「历史通知」页读取最近 200 条记录。

## 3. 为什么是 GPUI / 代价

- 原生 DirectWrite + D3D11，行情数字灰阶抗锯齿柔和，支持设置字体族。
- 同一应用可开多窗口，弹窗、主窗、行情条共享一个事件循环；不再需要 Slint 子进程 + 环境变量编解码。
- 代价：GPUI 不是稳定 crates.io API，本仓库固定 fork；release 构建要求 Windows SDK `fxc.exe`（`GPUI_FXC_PATH`）。仅 Windows 后端，无跨平台 GUI。

## 4. 迁移史

| 时间 | 事件 |
|---|---|
| 2026-11 之前 | eframe/egui 主窗与任务栏行情条。 |
| 2026-12-01 ~ 12-14 | 用户选方案 B 迁 Slint；egui/eframe 移除。 |
| 2026-12-18 ~ 12-22 | 主窗、行情条、设置窗逐步迁 GPUI；期间波浪/对比仍为 Slint 子进程。 |
| 2026-12-22 build143 | 清理双 UI 栈：移除 Slint 依赖与五个 `*_slint.rs`；波浪/对比改为 `gpui_dialogs.rs` 同进程窗口；`SlintTick` → `UiFrame`，`STOCK_APP_HELPER_DIALOG` 路径删除；UI 动作/效果显式化；休市 10 分钟后暂停轮询。 |

当前仓库没有 Slint 运行时代码；归档文档中的 Slint 说明只对当时有效。

## 5. 构建与验证要点

- release 构建前把 `GPUI_FXC_PATH` 设为 Windows SDK 的 `fxc.exe` 完整路径（如 `C:\Program Files (x86)\Windows Kits\10\bin\<版本>\x64\fxc.exe`）。
- 修改 `third_party/gpui` 前确认只为本项目所需并记录上游 base；不提交 `third_party/gpui/target`。
- 每次真正重编译 `stock-app` 由 `build.rs` 递增版本号（`0.1.0+buildN.YYYYMMDD-HHMMSS`）；部署后核对 `D:\软件\stock-app\stock-app.exe` 时间戳与 `trace.log` 版本。
- 纯文档、注释、测试基线变更不重编译、不递增构建号。

## 6. 文件速查

| 文件 | 作用 |
|---|---|
| [`gpui_main.rs`](../stock-app/src/gpui_main.rs) | GPUI 主窗循环、命令分发、弹窗打开、单实例 |
| [`gpui_taskbar.rs`](../stock-app/src/gpui_taskbar.rs) | GPUI 行情条窗口 |
| [`gpui_dialogs.rs`](../stock-app/src/gpui_dialogs.rs) | GPUI 波浪 / 指标对比窗口（同进程） |
| [`settings_gpui.rs`](../stock-app/src/settings_gpui.rs) | GPUI 设置窗六页（含历史通知） |
| [`gpui_menu.rs`](../stock-app/src/gpui_menu.rs) / [`gpui_input.rs`](../stock-app/src/gpui_input.rs) | 共享弹出菜单 / 文本输入组件 |
| [`gpui_theme.rs`](../stock-app/src/gpui_theme.rs) | 语义颜色、界面字体与占位色令牌；供各 GPUI 窗口共享 |
| [`app.rs`](../stock-app/src/app.rs) · [`app/inbox.rs`](../stock-app/src/app/inbox.rs) · [`app/workers.rs`](../stock-app/src/app/workers.rs) · [`app/polling.rs`](../stock-app/src/app/polling.rs) | 业务帧、显式命令、worker 收件箱、取数线程、休市闸门 |
| [`indicator_lab.rs`](../stock-app/src/indicator_lab.rs) | 指标观察规则、选择持久化、记录库入口 |
| [`taskbar.rs`](../stock-app/src/taskbar.rs) · [`taskbar_data.rs`](../stock-app/src/taskbar_data.rs) | Win32 协调（托盘 / 热键 / 几何）；行情条纯数据 |
| [`main.rs`](../stock-app/src/main.rs) | CLI 解析；Windows GUI 分派；非 Windows CLI 路径 |
