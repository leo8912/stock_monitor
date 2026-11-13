# Changelog

本文件记录 `easyquotation-rs`（4-crate workspace）在本地仓库中的交付事实。

格式遵循 [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)；版本策略见
[docs/VERSIONING.md](docs/VERSIONING.md)，语义化版本参见
[Semantic Versioning](https://semver.org/spec/v2.0.0.html)。

> **重要说明**：4 份 `Cargo.toml` 的 `version` 目前全部是 `0.1.0`，本仓库
> **未打 tag、未发布到 crates.io、也没有 `git remote`**。因此本文件不写发布日期，
> 也不记录任何未实际发生的版本号。下面 `[0.1.0]` 段汇总阶段 0~4 已实跑验收的交付，
> `[Unreleased]` 段记录阶段 5 已落地但尚未发布的增量。两段都不代表「已上线」。

## [Unreleased]

### 第十九轮 · 双击收起主界面 / 设置窗取消置顶（2026-11-13）

> 本节是阶段 5 之后的**实际代码增量**；下方「阶段 5 发布就绪子集」保留为
> 当时时点快照，其中的「本轮不改任何 `.rs` 文件」不适用于本节。

#### Added

- 双击主行情窗（或右键「收起主界面」）→ `ViewportCommand::Minimized(true)`，
  窗口从屏幕消失、后台照常刷新；系统任务栏按钮恢复，任务栏行情条右键
  「显示主界面」为辅助入口（请求经 `taskbar.rs` 的 `SHOW_MAIN` 原子位回传
  ROOT）。双击下发幂等、无状态位，恢复后再次双击照样生效。
- `restore_steps()` 与 `t24` 离线单测：锁定「先 `Minimized(false)`、再
  `Focus`」——egui 的 `Focus` 对最小化窗口无效，顺序反了恢复会静默失败。
- `scripts/verify_window_behavior.py`：实机验收脚本，用 Win32 直接检查
  `IsIconic` 最小化状态与 `WS_EX_TOPMOST` 层级，不依赖截图或人工点菜单。

#### Changed

- 设置窗口由 `AlwaysOnTop` 改为**普通层级**；保留并改写 `settings_z_lowered`
  状态锁（打开设置期间把 ROOT 临时降为 `Normal`，关闭后恢复），防止置顶
  主窗盖住设置窗。`t21` 断言同步为 `window_level == None`。
- `README.md`、`stock-app/README.md`、`app.rs` 模块头同步收起与层级语义。
- **设计修订**：曾实现 `Visible(false)` 真隐藏 + 行情条菜单恢复，实机验证
  发现 ROOT 隐藏后 egui 子视口右键菜单不再可靠弹出，唯一恢复入口会消失，
  因此改为最小化收起，把恢复交给系统任务栏按钮。

#### Known

- `scripts/verify_window_behavior.py` 用 `WM_SYSCOMMAND/SC_RESTORE` 模拟
  「从任务栏恢复」；该脚本路径下「恢复后立即再次双击」稳定不触发。脚本无法
  复现 explorer 点击任务栏按钮的完整激活流程，因此如实输出 WARN 而非伪报
  PASS。真实点击任务栏按钮后的二次双击需人工确认。若要彻底消除这个边界，
  下一步应加系统托盘图标或全局热键，把恢复动作完全放到 Win32 层。

---

阶段 5（长尾）中的**发布就绪子集**：纯文档、发布元数据与离线静态检查。
**本轮不改任何 `.rs` 文件、`Cargo.lock`、`docs/endpoint-contract.md`**，
`cargo metadata` 仍为 4 个 workspace member，零新增第三方 crate。

### Added

- 4 份 per-crate README：`easyquotation/README.md`、`stock-core/README.md`、
  `stock-app/README.md`、`pyeasyquotation/README.md`（职责 / 公开 API 概览 /
  与 Python 真源 `D:\code\stock` 的关系 / 各自测试方式）。
- 根 `CHANGELOG.md`（本文件）与 `docs/VERSIONING.md`（语义化版本策略：
  4 crate 版本一致性、`0.1.x` 递增规则、`env!("CARGO_PKG_VERSION")` 的影响、
  发布前待用户补齐清单）。
- `scripts/check_publish_ready.py`：纯静态、零网络、零凭据、仅标准库的发布就绪
  检查脚本，支持 `--json`；`check()` 失败 `exit 1`，不降级为 `[WARN]`。
- `.gitattributes` 单行 `docs/endpoint-contract.md text eol=lf`：在
  `core.autocrlf=true` 的仓库中永久固化契约文件为 LF，且不使用 `*` 通配 /
  `text=auto`，不触发全仓 renormalize。
- 4 份 `Cargo.toml` 的 `[package].readme` 指向各自的 per-crate README。

### Fixed

- `easyquotation/Cargo.toml:7` 的 `documentation` 由错指上游 Python 项目
  `https://github.com/shidenggui/easyquotation` 订正为标准值
  `https://docs.rs/easyquotation`。

### Changed

- 4 份 `Cargo.toml` 只增补 `[package]` 元数据字段（且以替换空行的方式保持
  path 依赖行号不变）；`name` / `version` / `edition` / `license`、
  `[dependencies]` / `[[bin]]` / `[lib]` / `[dev-dependencies]` 均未改动。

### 已知阻塞点（`[BLOCKED-BY-USER]`，本轮不修）

- 4 处 `path` 依赖未声明 `version`：`stock-core/Cargo.toml:10`、
  `stock-app/Cargo.toml:13-14`、`pyeasyquotation/Cargo.toml:13`。
  `cargo package` / `cargo publish` 要求 path 依赖同时声明 `version`，这是发布
  其余 3 个 crate 的前置条件；`easyquotation` 自身无 path 依赖，可独立 dry-run。
  按主理人裁决，本轮只如实列出、不修改。
- 仓库无 `git remote`，因此未填 `repository` / `homepage`（不编造 URL）；
  无 crates.io token；未执行 `git tag` / `git push` / `cargo publish`。

## [0.1.0]

阶段 0~4 已实跑验收的交付事实（无发布日期，因为从未发布）。

### Added

- **阶段 0 · 业务层接线与缺陷修复**：`StockStore` 接入 `stock-app` 并经
  `WorkerMsg::Catalog` upsert；`consecutive_flow_index` 下沉 `stock-core`；
  `compute_dark_trade_stats` 接入 CLI `--stats`；4 个硬编码参数外置到
  `%LOCALAPPDATA%\stock-app\config.json`；修复 3 个确定性缺陷并补 4 组单测；
  CI 门禁与 README 纠偏。`cargo fmt/clippy/test/build/check` 实跑全绿。
- **阶段 1 · 数据底座切换与实盘对拍**：`quotation_backend.py::activate()` 单点
  底座开关（默认纯 Python、删环境变量即回退）；契约静态化 `py_keys.txt` +
  `scripts/check_contract.py`（3 源 / 114 键 / 6 条类型约束）；`verify_bridge.py`
  补 `stock_list` 与港股 `prefix=True` 回归。离线对拍 sina / tencent / calc / db
  逐字段一致，Python 侧 `pytest` 为 752 passed / 3 skipped / 13 deselected。
- **阶段 2 · 桌面最小可用集（纯逻辑部分）**：`AppConfig` 4 → 15 字段、
  拼音 / 首字母只读导入、可插拔交易日历 `HolidayCalendar`、开市 / 闭市
  `MarketSession` 与 `RefreshState` 纯状态机、窗口位置记忆纯逻辑。
  `cargo test --workspace --exclude pyeasyquotation` 为
  111 passed / 0 failed / 9 ignored。托盘 / 开机自启 / 实机 GUI 顺延。
- **阶段 3 · 暗盘资金闭环**：新增 `schedule` / `notify` / `export` / `indicators`
  4 个模块；产物 B（3 Sheet xlsx）、产物 C（全市场 CSV，`utf-8-sig`）、
  产物 A（日线 + MA 最小集）；`should_export` / `CloseExportState` 纯状态机与
  5 个 CLI 动作；`AppConfig` 15 → 23 字段。唯一新增依赖
  `rust_xlsxwriter = "=0.102.0"`。实跑 `cargo test` 为
  193 passed / 0 failed / 9 ignored，产物对拍 73 PASS / 0 SKIP / 0 FAIL。
- **阶段 4 · 量化预警最小闭环**：新增 `stock-core/src/quant.rs`
  （29 `pub fn` / 22 `pub struct` / 5 `pub enum`）、`stage4_signals.rs` 与
  两套 parity 脚本；MACD 底 / 顶背离判定层、放量脉冲指标快照、9 条权重最小评分、
  防抖 / 合并 / 24h 滑动过期去重 / 复盘纯状态机、dry-run Webhook payload
  （零 HTTP、零凭据、`emitted=false`）；配置 23 → 31 字段、4 个 CLI 动作、
  契约第十六节 18 条 + 16.A/16.B/16.C。实跑 `cargo test` 为
  266 passed / 0 failed / 9 ignored，parity 673 PASS / 0 SKIP / 0 FAIL
  （58 条 golden / 59 emit cases / 133 逐字段项），QA 两轮 Round 2 判定 `NoOne`。
  零新增第三方 crate，`Cargo.toml` / `Cargo.lock` 零改动。

### Fixed

- 阶段 1 订正 `dump_py_keys.py` 行尾正则缺陷导致的误报，并修复港股 `prefix`、
  腾讯恒 float 字段 Option 化、腾讯多下划线键等 3 处真偏差及 `stock_list` 接入阻塞。
- 阶段 4 QA Round 1 的 Q-23（行为不等价 + history 非空覆盖缺口）：拆成两个函数、
  补 6 条真源 golden、加语义反向守卫，Round 2 验证三方逐字符等价。

### Changed

- 4 个 crate 的 `version` 自阶段 0 起始终为 `0.1.0`，从未 bump。
- `docs/endpoint-contract.md` 逐阶段登记有意偏差与「新增能力、无可对拍基准」项，
  始终保持纯 LF。

### 顺延（不计为通过）

- 阶段 2 实机 GUI / 托盘 / 拼音库端到端 / `RefreshState` 接刷新循环。
- 阶段 3 的 15:05 实盘触发、真实企微外发、完整条件着色与 60m Sheet。
- 阶段 4 的全量指标（RSI / KDJ / 布林 / OBV / EMA 共振）、多周期、回测引擎、
  真实企微外发与定时复盘报告全文。
