# stock-app

`easyquotation-rs` 4-crate workspace 的可执行程序 crate：**单一 GPUI 桌面 GUI（仅 Windows）+ 无界面 CLI**，把 `easyquotation`（取数）与 `stock-core`（业务 / 持久化）接成可运行的 A 股监控程序。

> 尚未发布 crates.io。桌面基线：2026-12-22 build158；桌面入口为 GUI 子系统，启动不闪控制台。权威现状见 [`docs/UI_STACK.md`](../docs/UI_STACK.md)、[`docs/DESKTOP_ACCEPTANCE.md`](../docs/DESKTOP_ACCEPTANCE.md) 与 [`docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md)。

## 有什么

- **主窗**（`gpui_main.rs`）：行情列表、涨跌红绿、轮播、拖动、位置记忆、右键菜单（波浪分析 / 指标观察对比 / 设置 / 收起 / 退出）。
- **任务栏行情条**（`gpui_taskbar.rs`）：贴任务栏、透明、按配置轮播；`STOCK_APP_TASKBAR=0` 可关闭（与 Python 版并存时避免重叠）。
- **设置窗**（`settings_gpui.rs`，独立进程 `--settings-ui`）：六页（自选股 → 常规 → 外观 → 提醒 → 历史通知 → 关于），除历史通知外自动保存、主进程约 1 秒内热重载。
- **历史通知**：保留的第六页。经后台读取 `indicator_lab.sqlite`，按代次缓存最新在前显示指标规则确认后的最近 200 条记录及条数 / 确认日 / 记录时间 / 规则版本，可刷新，刷新期间保留旧列表；只读，是规则观察记录，不构成买卖建议。
- **波浪分析 / 指标观察对比**（`gpui_dialogs.rs`）：主进程序内 GPUI 普通窗口，共用唯一事件循环；后台取数、按 generation 只接收最新结果，关闭弹窗不影响主窗。没有 Slint/egui 回退，也没有 `STOCK_APP_HELPER_DIALOG` 子进程。
- **后台**（`app/`）：`WorkerInbox` 交付数据（行情 / 广度 / 暗盘只留最新值，封单提醒逐条排队并按当前自选逐条过滤）；`WorkerInbox`、`UiCommand` / `UiEffect` / `UiFrame` 让 UI 与业务接口显式化；`SealAlertTracker` 在行情 worker 评估，合并快照不会跳过提醒。
- **休市闸门**（`app/polling.rs`）：开市时段正常轮询；午休 11:30 后、收盘 15:00 后 10 分钟内仍轮询，之后暂停；盘前、周末、节假日暂停；开盘 / 13:00 自动恢复。闸门关闭期间启动或改自选后，行情/暗盘/广度各补取一次最新数据（不持续轮询）；托盘 / 配置热重载 / 导出调度照常。
- **行情状态**：首次取数前「等待」，失败「未获取」，缺失保留旧价并标「未更新」；开市取数超时只把数字置灰、不显示「过期」字样；休市启动或改自选后各补取一次最新数据，按收盘价正常着色；「休」按内地交易日历，不用于港股；暗盘失败保留旧值标「旧」，60 秒后重试。
- **主题令牌**（`gpui_theme.rs`）：颜色、统一界面字体与输入占位色的唯一代码来源；各 GPUI 窗口引用语义令牌，不在生产代码散落重复色值。

## CLI

`stock-app` 没有 `[lib]`，对外接口是 `CliAction`（`src/main.rs`，以 `--help` 为准）：

| 动作 | 说明 |
|---|---|
| 无参数 | 启动 GPUI 主窗 + 任务栏行情条（仅 Windows） |
| `--once` | 取一次行情并打印后退出 |
| `--stats` | 打印暗盘 3 / 5 日统计 |
| `--push-dry-run` / `--push` | 只打印消息 / 通道 / payload 预览，**不实发** |
| `--trigger-export` | 手动触发收盘导出任务（不置位、不启后台线程） |
| `--settings-ui` | 打开独立 GPUI 设置窗（仅 Windows） |
| `--autostart` | 开机启动用：启动后收起，不弹主窗 |
| `--help` / `-h` | 帮助与编译版本 |

选项：`--codes 600519,hk00700`、`--days N`（默认 5）、`--output DIR`。旧 `--export-*` / `--quant-*` 动作已不存在。桌面 GUI 仅 Windows；非 Windows 上 `Gui` / `SettingsUi` 返回明确错误，取数 / 统计 / 导出触发等 CLI 可用。

## 测试与构建

cargo 在 `%USERPROFILE%\.cargo\bin\cargo.exe`（可能不在 PATH）。在仓库根目录：

```powershell
cargo test -p stock-app                         # 纯逻辑离线单测（当前 137 通过，含休市闸门 5 个、主题令牌 1 个与边界修复 4 个）
python scripts/check_desktop_settings.py        # 扫 settings_gpui.rs：六页 / 13 个开关或步进键
cargo run -p stock-app -- --once               # 无界面取数冒烟（联网）
cargo run -p stock-app -- --push-dry-run       # 只打印推送预览，不发送
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\<版本>\x64\fxc.exe'
cargo build -p stock-app --release             # 构建后按验收清单部署
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1  # 门禁 + release + dist 包 + 校验
```

单测不启动窗口；渲染、托盘 / 热键、真实鼠标交互须在桌面实测。构建、部署、版本号（`0.1.0+buildN.YYYYMMDD-HHMMSS`，由 `build.rs` 读取 `Cargo.toml` 语义版本后递增）、验收清单与已知限制见 [`docs/DESKTOP_ACCEPTANCE.md`](../docs/DESKTOP_ACCEPTANCE.md)；何时升语义版本见 [`docs/VERSIONING.md`](../docs/VERSIONING.md)。打包脚本不自动部署，`-SkipChecks` / `-SkipBuild` 只供复用已验证构建。交付时必须报告实际构建号并核对 `D:\软件\stock-app\stock-app.exe` 的哈希 / 时间戳与 `trace.log`。

## 内部模块速查

`main.rs`（CLI / 入口）· `app.rs` + `app/{workers,quotes,polling,inbox}.rs`（业务与后台）· `gpui_{main,taskbar,dialogs,menu,input,theme}.rs` / `settings_gpui.rs` / `taskbar.rs`（GPUI、主题与 Win32 协调）· `indicator_lab.rs`（指标规则与日记）· `config.rs` / `model.rs` / `export_jobs.rs` / `quant_jobs.rs`。均为二进制内部模块，不是公开库 API。

旧 `out/` 交付脚本、旧发布包与 `scripts/verify_window_behavior.py` 已移到 `_archive/2026-12-22-legacy-out/`；其余 `out/` 截图是历史资产，不代表当前验收流程。现行交付只认 `scripts/package_desktop.ps1` 生成的 `dist/` 包与按验收清单部署的 `D:\软件\stock-app\`。
