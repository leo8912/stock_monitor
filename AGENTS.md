# AGENTS.md — easyquotation-rs 协作约定

## 仓库定位
- 本仓库（D:\code\stock）现为 **Rust 架构实现**的单一真源：Cargo workspace（resolver="2"）easyquotation（数据层）· pyeasyquotation（PyO3 桥，drop-in 替换 Python 版）· stock-core（业务层）· stock-app（GUI + CLI，唯一 [[bin]]）。
- 旧 Python 版实现（原 stock_monitor）已于 2026-12-31 整体归档至 `_archive/2026-12-31-python-legacy/`，只读、不再维护；新功能一律写在 Rust 侧。
- `/.venv/` 是从旧仓库保留的 Python 对拍环境（供 scripts/parity*.py 与 scripts/verify_bridge.py 使用），不入库。
- Cargo workspace（resolver="2"）：easyquotation（数据层）· pyeasyquotation（PyO3 桥，drop-in 替换 Python 版）· stock-core（业务层）· stock-app（GUI + CLI，唯一 [[bin]]）。

## 工具链与命令（Windows；cargo 在 `%USERPROFILE%\.cargo\bin\cargo.exe`，不在 PATH，需写全路径或先加入 PATH；2026-12-22 实测可用。GPUI release 构建需将 `GPUI_FXC_PATH` 指向 Windows SDK 的 `fxc.exe`）
- cargo fmt --all -- --check
- cargo test -p <crate>（stock-core 支持 --test stage4_signals 等；stock-app 全量单测零回退）
- cargo build --workspace / cargo build -p stock-app --release
- 本机自动打包：powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1（默认门禁 → release → dist 包与 SHA-256 校验；不自动部署、不含用户数据；不要手改包内 version.json）
- cargo run -p stock-app -- --once | --stats | --push-dry-run | --trigger-export | --settings-ui（CLI 全集以 `stock-app --help` 为准）
- pyeasyquotation 桥：powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1；静态门禁 python scripts/check_contract.py；联网对拍 D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py
- Known commands: see docs/DESKTOP_ACCEPTANCE.md（验收、构建与部署）与 docs/pyo3-bridge.md（桥说明）

## 进入 crate 时
- 先读该 crate 的嵌套 AGENTS.md（若已生成）；没有则以本文件 + crate 源码注释 + docs/ 为准，不凭旧印象猜命令。

## 文档导航（索引见 docs/README.md；权威在前）
- 桌面验收、构建/部署/版本号、已知限制：docs/DESKTOP_ACCEPTANCE.md
- 架构现状与演进路线：docs/ARCHITECTURE.md
- UI 栈现状（单一 GPUI 与迁移史）：docs/UI_STACK.md
- 端点契约（Rust 移植与对拍的数据语义依据）：docs/endpoint-contract.md
- UI 暂行统一标准 v3（Win11 Fluent）：docs/UI_STYLE_SPEC.md
- 设置窗最终 IA（用户指定）：docs/SETTINGS_IA_PROPOSAL.md §0
- 阶段5后代裁决：docs/DECISIONS_2026-11-11.md
- 版本策略：docs/VERSIONING.md · PyO3 桥：docs/pyo3-bridge.md · 构建指南：docs/BUILD_AND_TEST_GUIDE.md
- 历史归档（只读）：`_archive/2026-12-22-pre-gpui-docs/`（旧架构评审、SLINT_MIGRATION_PLAN、M1/M4 验收）、`_archive/2026-12-16-historical-ui-docs/`（旧 UI 设计稿）、`_archive/2026-12-22-legacy-out/`（引用旧入口的 out 脚本、旧发布/回滚脚本、旧 dist 与免安装包；不作现行交付/验收依据）

## stock-app 本地规则（已验证，勿违反）
- UI 一律按 docs/UI_STYLE_SPEC.md（Win11 Fluent v3：侧栏图标导航、分区+行条、每行副文、8px 圆角、Segoe UI Variable/微软雅黑；accent #4CC2FF 仅浅语义、禁大面积蓝底块；行情红绿只用于数字）。
- 颜色、统一界面字体与输入占位色的代码真源是 `stock-app/src/gpui_theme.rs`；新窗口/控件引用语义令牌，不再散落重复色值。字号与局部圆角/布局参数仍按窗口就近定义，修改视觉规范时同步令牌与人读文档。
- 渲染栈：**只有 GPUI**（`third_party/gpui`）。主窗 `gpui_main.rs`、任务栏行情条 `gpui_taskbar.rs`、设置窗 `settings_gpui.rs`（独立进程 `--settings-ui`）；波浪/指标对比为 `gpui_dialogs.rs` 在主进程内打开的同事件循环普通窗口。Slint 依赖与 `*_slint.rs`、egui/eframe 均已删除，`STOCK_APP_HELPER_DIALOG` 已移除；不要再按 egui/Slint 改 UI。桌面 GUI **仅 Windows**；非 Windows 的 `Gui`/`SettingsUi` 返回错误，CLI 正常。桌面入口为 GUI 子系统（build158 起）：双击/开机启动不闪 conhost，GUI stdout/stderr 指 NUL，`win_console::prepare` 为 CLI 接回父控制台或绑定 NUL。
- 设置窗按 docs/SETTINGS_IA_PROPOSAL.md §0 **六页**固定顺序（自选股→常规→外观→提醒→历史通知→关于；2026-12-22 用户确认保留历史通知页），除历史通知只读浏览外自动保存立即生效；未接线配置位不上 UI。`scripts/check_desktop_settings.py` 已改为扫描 `settings_gpui.rs`（六页 / 13 个开关或步进键）。
- 部署（用户要求每次修改都自动执行）：cargo build -p stock-app --release → 结束 D:\软件\stock-app\stock-app.exe 进程 → 复制 target/release/stock-app.exe 到 D:\软件\stock-app\ 并启动。
- 改 .rs 后（尤其经 ops_edit_file）LastWriteTime 可能不变，cargo 会误判「无改动」跳过重编译：改完先 touch 源文件或核对 exe 时间戳再 build。
- 版本号规则（2026-12-22 规范）：四份 `Cargo.toml` 的 `[package].version` 同为 SemVer 真源（当前 1.1.2，2026-12-31 正式发布）；`stock-app/build.rs` 读取该语义版本，每次真正重编译自动在本地运行标签追加 `+buildN.YYYYMMDD-HHMMSS`（N 仅本机计数，递增；标签不是 SemVer 优先级，不手改生成物）。cargo 输出、`--help`、`trace.log` 三处可见；每次编译后必须报告版本并核对部署 exe 时间/哈希/版本。何时升 patch/minor/major 与打包流程见 `docs/VERSIONING.md`。
- 数据层/业务层改动需与 Python 真源对拍（scripts/parity*.py，用 D:\code\stock\.venv 的 python），契约以 docs/endpoint-contract.md 为准。
- `stock-app` 的窗口层只发 `UiCommand` / 执行 `UiEffect`；业务经 `StockApp::dispatch`、`UiFrame`、`bar_snapshot()` 交互。后台行情/广度/暗盘走 `app/inbox.rs::WorkerInbox` 最新值合并，封单提醒独立 FIFO，不要在 UI 合并快照时丢掉提醒。
- 行情、暗盘、广度轮询受 `app/polling.rs::should_poll_market_now()` 闸门控制：开市时段外、周末、节假日及午休/收盘 10 分钟后暂停，开盘自动恢复；改取数循环时保留门控。
