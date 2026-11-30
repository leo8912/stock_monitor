# stock-app

`easyquotation-rs` 4-crate workspace 的**可执行程序 crate**（egui / eframe 桌面 GUI 原型
+ 无界面 CLI），把 `easyquotation`（取数）与 `stock-core`（业务计算 / 持久化）接成
可运行的股票监控程序。

> 本 crate **尚未发布到 crates.io，也未上线**；本仓库当前没有 `git remote`。
> 本文只描述本地源码与本地测试方式，**不表示可通过 crates.io 安装**。

## 职责

- GUI：真实行情表格、涨跌着色、定时刷新；设置窗口采用草稿语义（取消回滚、
  保存才落盘）。第十八轮起为 **「苹果玻璃」拟态**：深蓝灰分层 + 系统蓝
  `#0A84FF`、圆角半透明卡片与 1px 冷光边，DWM 深色标题栏；3 个页签按用户
  任务组织为**行情条（默认）/ 自选股 / 外观**，与 `../ui/settings.spec.js`
  schema 3 一致。「行情条」页按当前勾选即时预览两行列组合（涨红跌绿），
  列芯片用实心蓝底表示开启；「自选股」页为**一个查询入口**（代码 / 名称 /
  拼音通用），列表显示名称与市场徽标，支持撤销移除、调整顺序、独立滚动，
  交互契约见 `watchlist_ux`；「外观」页放主窗口字号 / 不透明度 / 刷新间隔。
  量化 / 导出 / 推送参数只留在 `config.json`，界面不摆无效开关。
  **设置窗口是独立 OS 视口**（默认 860×620、最小 700×460、带系统标题栏
  与 ✕），不再画在 309×218 的主行情窗内；双击 GUI 启动不残留后台控制台窗口，
  而所有 CLI 动作仍保留 stdout。
- 配置：`AppConfig`（31 字段，含 `#[serde(default)]` 向后兼容）落盘到
  `%LOCALAPPDATA%\stock-app\config.json`。字号 / 透明度 / 刷新频率 /
  任务栏 6 项在「保存设置」后即时生效；字体族（实际字体由 `STOCK_APP_FONT` 指定）、
  开机启动、量化扫描 / 复盘 / 推送、收盘导出 **仍是仅配置位**，界面显式标注，
  详见 `../docs/DECISIONS_2026-11-11.md` §7 / §10。
- 无界面 CLI：一次性取数、暗盘统计、三套导出产物、推送 dry-run、量化预警扫描 / 对拍。
- 组装层：SQLite `StockStore` 接入、`WorkerMsg::Catalog` → UI 线程 upsert、
  拼音导入、交易日历注入。系统托盘（托盘菜单 + Ctrl+Shift+S 全局热键）已实装（第二十四轮）；开机自启 / 窗口位置恢复仍是配置位或未交付；
  任务栏行情条默认显示名称 / 价格 / 涨跌幅 / 暗盘资金（第九轮起
  `taskbar_quote_enabled` 默认 `true`；第十三轮起 `taskbar_show_dark_flow`
  默认 `true`，此前整列从未绘出）。暗盘数据来自东财，默认 600s 刷新、
  失败 60s 重试，取最近可用交易日；指数行无暗盘数据、当日数据未生成时
  显示 `--`。可在「设置 → 行情条」调整各列开关。若同时运行 Python 版
  `stock_monitor`，两条行情条会贴在任务栏同一位置而重叠，可用
  `STOCK_APP_TASKBAR=0` 关闭 Rust 这一条。

## 公开 API 概览

`stock-app` 的 `Cargo.toml` 只声明 `[[bin]]`（`src/main.rs`），**没有 `[lib]`**，
因此没有可供其他 crate `use` 的库 API；对外接口就是下面这组命令行动作
（`CliAction`，见 `src/main.rs`）：

| CLI 动作 | 说明 |
|---|---|
| （无参数） | 启动 egui/eframe 窗口 |
| `--once` | 取一次行情并打印后退出（关键回归应输出「上证指数」） |
| `--stats` | 打印暗盘 3 / 5 日统计 |
| `--export-stats` / `--export-csv` / `--export-history` | 产物 B / C / A（xlsx / CSV） |
| `--push-dry-run` / `--push` | 只打印消息 / 通道 / payload 预览，**不实发** |
| `--trigger-export` | 手动触发收盘导出（可注入时钟状态机，不启后台线程） |
| `--quant-scan` / `--quant-dry-run` / `--quant-parity-emit` / `--quant-log` | 阶段 4 量化闭环（确定性 JSON，零联网；`--quant-log` 默认关闭） |
| `--output DIR` | 覆盖导出目录，优先级 `--output > AppConfig.export_dir > analysis_reports/` |

内部模块（`src/`）：`app.rs`（UI）、`config.rs`、`model.rs`、`window.rs`、
`taskbar.rs`、`main.rs`（CLI 解析与动作分发）。这些是二进制内部模块，不是公开库 API。

## 与 Python 真源 stock_monitor（本地项目，未开源）的关系

- **单一真源**：Python 版 `stock_monitor` 的主界面、计算规则、数据库 schema 是本程序
  的验收基准；阶段 0 的接线与缺陷修复、阶段 2 的配置层对齐、阶段 3 / 4 的产物与信号
  序列都以本地 Python 版 stock_monitor 侧逐值对拍为准。
- 有意偏差与「新增能力、无可对拍基准」项登记在 `docs/endpoint-contract.md`；
  Python 侧完整 `pytest` 基线为 752 passed / 3 skipped / 13 deselected，未回退。
- 导出产物、量化 dry-run 的终点是确定性文本 / JSON：零 HTTP、零凭据、不写 Python 侧
  生产库、不启动后台常驻线程。
- 本 crate **只读引用**本地 Python 版 stock_monitor 仓库作为验收基准，不修改该目录下任何文件。

## 如何跑本 crate 的测试

在仓库根目录执行：

```powershell
cargo test -p stock-app                         # 纯逻辑离线单测（配置 / 窗口 / 模型 / CLI 解析）
cargo check -p stock-app                       # 编译门禁（无需显示器）
cargo run -p stock-app -- --once               # 无界面取数冒烟
cargo run -p stock-app -- --quant-scan         # 确定性信号序列，零联网
cargo run -p stock-app                        # GUI 实机（需要桌面会话）
py -3.11 scripts/parity_stage4_signals.py
```

> `cargo test -p stock-app` 只跑纯逻辑单测，不启动窗口；GUI 渲染、托盘菜单 / 热键的
> 运行时行为（仅 ABI 单测锁定结构体布局）、拼音库端到端命中、收盘实盘触发等仍需实机观察，不计入本地离线门禁。

## 主界面收起与窗口层级（第十九轮）

双击 ROOT 视口（或右键「收起主界面」）→ `ViewportCommand::Minimized(true)`。
**不用 `Visible(false)` 真隐藏**：实机验证发现 ROOT 隐藏后 egui 子视口的
右键菜单不再可靠弹出，把唯一恢复入口挂上去会把界面藏死。最小化后系统
任务栏按钮是 100% 可靠的恢复入口，后台取数 / 行情条轮播照常运行。

行情条右键「显示主界面」是辅助入口：`taskbar.rs` 的 `SHOW_MAIN` 原子位把
请求回传 ROOT，`restore_steps()` 按顺序下发 `Minimized(false)` → `Focus`
（egui 的 `Focus` 对最小化窗口无效，顺序反了会静默失败，见 `t24` 单测）。
双击下发是幂等的、无状态位的，所以从任务栏按钮恢复后再次双击照样生效。

设置视口 `settings_viewport_builder()` 去掉 `with_always_on_top()`；`ui()` 里
`settings_z_lowered` 状态锁在设置打开期间把 ROOT 降为 `Normal`，避免置顶浮窗
盖住普通层级的设置窗，关闭后恢复 `AlwaysOnTop`。eframe 子视口只继承
`transparent`、不继承 `window_level`，所以不给 `with_always_on_top()` 就是
普通窗口，无需额外 Win32 抢救。

## 交付与设计资产

`--help` 末尾附加一行编译期 crate 版本；精确构建号 / SHA-256 / commit 由
`out/dist/version.json` 提供，**不新增 `CliAction` 变体**（13 个动作的语义与顺序
被阶段 5 对拍基准锁定）。

| 双击入口 | 作用 |
|---|---|
| `out/rebuild_and_commit.bat` | 全部门禁（含 parity）→ 覆盖 `out/dist/stock-app.exe` → 不自动提交（显式文件列表，不 push / 不 publish） |
| `out/release.bat` | 生成 `version.json`（版本 / build / commit / size / SHA-256）+ 归档到 `out/releases/build-NNNN/` + 暂存拼音库 |
| `out/update.bat <new.exe> [--sha256 HEX]` | 哈希校验 → 备份 → 替换 → `--help` 冒烟 → 失败自动回滚 → 成功后归档 |
| `out/rollback.bat` | 从 `out/dist/stock-app.exe.bak` 恢复上一版 |
| `out/verify_release.bat` | 重算哈希，核对 exe / version.json / 拼音库 |
| `out/preview_ui.bat` | `STOCK_APP_OPEN_SETTINGS=1` 启动 → 自动截设置窗与行情条到 `out/ui/` |
| `out/sync_ui_spec.bat` | 导出 `ui/settings.spec.json` 并跑 4 条 UI 架构守卫 |

UI 单一真源是 `ui/settings.spec.js`，交互式设计稿是 `ui/preview.html`，
视觉令牌是 `ui/tokens.css`；架构、设计提案与 Rust 渲染器迁移步骤见
`../docs/UI_ARCHITECTURE.md`。以上脚本都在被 `.gitignore` 忽略的 `out/`，
或只作为设计资产存在，**不随 exe 分发**。
