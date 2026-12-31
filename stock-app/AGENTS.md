# AGENTS.md — stock-app（GUI + CLI）

## 模块目的
- 唯一 [[bin]] crate（无 [lib]，不发布 crates.io）：主界面 + 任务栏行情条 + 设置窗 + CLI（取数、统计、推送预览、导出触发、设置窗入口）。**单一 GPUI 栈**：主窗 `gpui_main.rs`、行情条 `gpui_taskbar.rs`、设置窗 `settings_gpui.rs`（独立进程），波浪/指标对比为 `gpui_dialogs.rs` 主进程内窗口。Slint/egui 依赖与 `*_slint.rs` 已删除，`STOCK_APP_HELPER_DIALOG` 已移除；桌面 GUI 仅 Windows，非 Windows 的 `Gui`/`SettingsUi` 明确报错，CLI 正常。桌面入口是 GUI 子系统（build158 起），启动不闪控制台；`main.rs::win_console::prepare` 负责桌面 NUL / CLI 接回控制台的 stdio。

## 命令（Windows；cargo 在 %USERPROFILE%\.cargo\bin\cargo.exe）
- cargo test -p stock-app（全量单测零回退；2026-12-22 build158 基线 137 通过；改 UI 字段需补单测）
- powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1（门禁 → release → dist/包与 SHA-256 校验；只生成包，不停止/替换运行中的程序，不读取用户 data）
- cargo build -p stock-app --release → 部署：结束 D:\软件\stock-app\stock-app.exe 进程 → 复制 target/release/stock-app.exe 到 D:\软件\stock-app\ 并启动（用户要求每次修改都自动执行）
- cargo run -p stock-app -- --once / --stats / --push-dry-run / --trigger-export / --settings-ui（全集以 `--help` 为准；旧 `--export-*` / `--quant-*` CLI 已不存在）
- Known commands: see docs/DESKTOP_ACCEPTANCE.md（验收、构建与部署）

## 本地规则（已验证，勿违反）
- UI 一律按 docs/UI_STYLE_SPEC.md（Win11 Fluent v3：侧栏图标导航、分区+行条、每行副文、8px 圆角、Segoe UI Variable/微软雅黑；accent #4CC2FF 仅浅语义、禁大面积蓝底块；行情红绿只用于数字）。
- 渲染栈只有 GPUI（见上）；不要再按 egui/Slint 改 UI；UI 栈现状与迁移史见 `docs/UI_STACK.md`。
- 主题代码真源为 `src/gpui_theme.rs`：颜色、统一界面字体与输入占位色引用语义令牌，生产代码不再写重复色值；字号与局部布局仍就近定义，视觉规范见 `docs/UI_STYLE_SPEC.md`。
- 设置窗按 docs/SETTINGS_IA_PROPOSAL.md §0 **六页**固定顺序（自选股→常规→外观→提醒→历史通知→关于），除历史通知只读浏览外自动保存立即生效；未接线配置位不上 UI。守卫 `scripts/check_desktop_settings.py` 扫描 `settings_gpui.rs`。
- 窗口层只发 `UiCommand` / 执行 `UiEffect`；业务经 `StockApp::dispatch`、`UiFrame`、`bar_snapshot()`。后台数据经 `app/inbox.rs::WorkerInbox` 交付：行情/广度/暗盘最新值覆盖，封单提醒独立 FIFO，评估在 quotes worker。取数循环保留 `app/polling.rs::should_poll_market_now()` 休市闸门（午休/收盘 10 分钟后暂停）。
- 改 .rs 后（尤其经 ops_edit_file）LastWriteTime 可能不变，cargo 会误判「无改动」跳过重编译：改完先 touch 源文件或核对 exe 时间戳再 build。
- 每次编译必须递增并报告构建版本号：`Cargo.toml` 的 `[package].version` 是 SemVer 真源（当前 0.1.0）；build.rs 读取该版本并自动在本地运行标签追加 `+buildN.YYYYMMDD-HHMMSS`（计数器 `target/stock-app-build-counter.txt`）；cargo 输出、`stock-app --help`、exe 同目录 `trace.log` 均可见。发行前才按 `docs/VERSIONING.md` 同步升四份 crate 的版本；不得手改生成物或把本机 build 号当发布版本。编译完成后在回复中写出版本号，部署后核对 exe 时间/哈希/版本，避免用户误用旧测试程序。
- 部署目标 D:\软件\stock-app\ 带空格，命令内路径必须引号；改配置后主窗 1 秒内热重载生效。

## 文档
- 本模块权威：docs/DESKTOP_ACCEPTANCE.md · docs/UI_STYLE_SPEC.md · docs/UI_STACK.md · docs/VERSIONING.md · docs/SETTINGS_IA_PROPOSAL.md §0；其余见 docs/README.md 或根 AGENTS.md「文档导航」。旧 out 交付脚本与根免安装包已归档到 `_archive/2026-12-22-legacy-out/`，现行交付只认 `scripts/package_desktop.ps1` 的 dist 包与部署清单。
