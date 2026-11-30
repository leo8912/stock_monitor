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

## [Unreleased]

### 第二十五轮 · 数据层健壮性 + GUI 收口 + 封单骤降提醒（2026-11-30）

> 本轮把前序未提交改动收口入库：数据层与 stock-core 修正、GUI 窗口/配置
> 事务化、任务栏封单列，并补齐「封单骤降提醒」的完整实现（此前只有
> 配置位，clippy -D warnings 不可编译）。三门禁 fmt / clippy / test 全绿。

#### Added
- `stock-core/src/seal_alert.rs`（644 行）：封单骤减预警状态机，与 Python 版
  `core/workers/seal_alert.py` 逐条对齐（R=1−S_now/S_peak、净撤离=max(0,
  S_peak−S_now−ΔV)×价、冷却、集合竞价 9:15–9:30 / 14:57–15:00 排除、开板
  立即报、断流清窗、封板持续门槛），13 个离线单测。
- stock-app 接线：`app.rs` drain() 在 UI 线程喂 (code, seal_kind, seal_volume,
  now, cum_vol, ts)，事件经 `show_seal_alert` 走 Win32 NIF_INFO 托盘气泡；
  `config.rs` 新增 9 个 `seal_alert_*` 字段（默认值与 Python 版一致），
  settings_ui 暴露「弹窗预警」「开板提醒」开关。
- 任务栏封单列（第 7 个配置位，涨停红/跌停绿）与任务栏交互修复（去
  NOACTIVATE、WH_GETMESSAGE 钩子兜底翻页、页码越界收敛）。
- CI：Linux 全量门禁 job（fmt/clippy/test/doc）+ Windows Python 3.11/3.13
  矩阵 + PyO3 离线导入冒烟。
- `assets/`（app_icon）、`gen_icon.py`、`rust-toolchain.toml` 入库。

#### Fixed
- easyquotation：`try_join_all` 无界并发改 `bounded_collect_ok`（上限 8、
  部分成功保留）；HTTP 响应体 32MiB 上限；sina 分钟线多字节 panic；新浪
  volume 单位手→股 ×100。
- stock-core：`rolling_mean` 浮点消减误差；概览成交量误 ÷100；UPSERT
  `IS NOT` null-safe；`normalize_tag_name` 全局去 v；日历诊断；RefreshState
  重试标记。
- stock-app：主窗高度封顶 80% + ScrollArea、窗口位置记忆、单实例互斥锁、
  设置保存事务化（原子写+回滚）、暗盘取数独立线程 + 25s 超时。
- 交付脚本去硬编码路径（`%~dp0` + `where`），`check_publish_ready.py` 改
  tomllib 全量扫描，`verify_bridge.py` 加 `--gate` 模式。

#### Tests
- fmt / clippy(-D warnings) / test（easyquotation 43、stock-app 140、
  stock-core 195）全绿；联网用例照旧 ignored。
### 第二十四轮 · 系统托盘 + 全局热键 + render 抽取（2026-11-25）

> 用户授权「除 git push 外全做」。本轮完成两件事：① 抽出渲染工具到
> `render.rs`（零行为改动）；② 新增系统托盘图标 + 全局热键 Ctrl+Shift+S，
> 给「恢复主窗口」多两条独立于 explorer 任务栏按钮的 Win32 路径。

#### Added
- `stock-app/src/render.rs`（103 行）：BG_RGB / row_font / bg_color /
  h_gradient / hex / now_hhmm / paint_breadth，从 `app.rs` 抽出为独立函数，
  app.rs / taskbar.rs 共用；app.rs 减 108 行。纯搬迁，437 passed 逐项对齐。
- `win32.rs` 新增手写 FFI（**零新依赖**，Cargo.toml/lock 有 SHA-256 基线断言）：
  NotifyIconDataW / WndClassExW / Guid / Point / WndProc，extern user32
  （RegisterHotKey / RegisterClassExW / GetCursorPos / TrackPopupMenu /
  CreatePopupMenu / AppendMenuW 等）与 shell32（Shell_NotifyIconW）。
- `taskbar.rs` 协调线程接入：`install_tray_and_hotkey()` 注册隐藏窗口 +
  Ctrl+Shift+S 热键 + 托盘图标（系统 IDI_APPLICATION）；`tray_wndproc`
  处理热键 / 托盘左键显示 / 右键菜单（显示主界面·设置·退出）。复用现有
  SHOW_MAIN / SETTINGS 原子信号与 send_to_main 退出路径，失败静默降级。
- 4 个 ABI 静态单测（win32.rs）：NotifyIconDataW=976B / WndClassExW=80B /
  Point=8B / 常量与 wide NUL 结尾。headless 门禁测不到托盘运行时行为，
  用单测锁死结构体布局（尺寸错会让 Shell_NotifyIconW 静默失败）。

#### 为何做
`verify_window_behavior.py:15-17` 自认 PostMessage(SC_RESTORE) 复现不了
explorer 任务栏按钮的真实激活序列（脚本局限，非产品缺陷）。托盘 / 热键
提供不依赖 egui 视口焦点的恢复路径，作为该 WARN 的兜底。

#### 门禁（本机 + 干净克隆双跑）
- fmt 0 / clippy -D warnings 0。
- `cargo test --workspace --exclude pyeasyquotation`：
  **441 passed / 0 failed / 9 ignored**（= 437 + 4 ABI）。
- 契约 3 源 114 键 6 约束 / publish-ready 39 断言 /
  stage3 73 / stage4 673 / stage5 1864 / verify_macd / verify_boll：全 EXIT=0。
- 干净 worktree `eq-rs-r24`（HEAD `521da6b`）实跑上面全部门禁，全绿。

#### 交付产物
- `build-0004` / commit `521da6b` / `15,636,992 B` / SHA-256 `79EDD404…`；
  `out/dist/` 与 `out/releases/build-0004/` 就绪，`--help` / `--quant-dry-run`
  冒烟 EXIT=0。这是含托盘 + 热键的最终交付包。

> 真实状态核对（2026-11-30）：托盘菜单与 Ctrl+Shift+S 全局热键已实装并由 ABI 单测
> 锁定结构体布局；开机自启仍仅写 config.json 配置位（不写启动项 / 注册表），窗口
> 位置恢复、开闭市策略尚未交付，不得据本节推断这些能力已上线。

---

### 第二十三轮 · app.rs 结构性拆分（纯搬迁，零行为改动）（2026-11-25）

> `app.rs` 曾长到 2762 行，纯逻辑、egui 渲染、主循环混在一个文件里。本轮把它
> 拆成四块，**函数体 / 常量 / 文档注释逐字保留**，唯一变化是 `use super::*` 换成
> 显式导入。三次拆分各自用 437 passed 与拆分前逐项对齐，证明零行为改动。

#### 拆分结果

| 文件 | 行数 | 职责 |
|---|---|---|
| `stock-app/src/app.rs` | 2762 → 1887 | 主循环 / 数据模型 / worker / 视口 / 主题 |
| `stock-app/src/settings_logic.rs` | 274（新） | 草稿 / 校验 / 收敛 / env 解析 / 自选 CRUD，零 IO |
| `stock-app/src/settings_ui.rs` | 626（新） | 设置窗口各页的 egui 渲染与 widget helper |
| `stock-app/src/taskbar.rs` | 1326 → 1206 | 行情条渲染 / 协调线程 / 窗口几何 |
| `stock-app/src/win32.rs` | 138（新） | Win32 FFI 声明层（类型 / 常量 / extern / 宽字符工具，零业务逻辑） |

- 第一次抽出 `settings_logic`：原 `mod settings_logic`（366-682 行）+ `UndoRemove`。
- 第二次抽出 `settings_ui`：7 个 widget helper（1097-1254）+ 三个页面与 `wl_*`
  辅助（1494-1964）+ `watchlist_try_add`。
- `UI_*` 颜色令牌保留在 app.rs（主循环绘制也用），settings_ui.rs 反向引用；
  crate 内模块互引合法，taskbar.rs 早已同做法。
- 第三次抽出 `win32`：taskbar.rs 的 642-771 行 FFI 声明块（完全自包含，不含任何
  业务逻辑）整块搬到 `win32.rs`，所有符号加 `pub(crate)`，taskbar.rs 用
  `use crate::win32::*;` 承接。**零新依赖**：Cargo.toml/lock 有 SHA-256 基线断言。

#### 门禁（本机实跑，两次拆分各自验证）

- `cargo fmt --all -- --check` / `cargo clippy --all-targets -- -D warnings`：0 错误 / 0 警告。
- `cargo test --workspace --exclude pyeasyquotation`：**437 passed / 0 failed / 9 ignored**
  （与第二十二轮完全一致）。
- 契约 / publish-ready 39 断言 / stage3 / stage4 / stage5 / verify_macd / verify_boll：全部 EXIT=0。

---

### 第二十二轮 · 量化链路第二步接线（K 线 → MACD → BOLL → pipeline）（2026-11-24）

> 本节把前两轮的纯计算模块接进真实作业链：`macd.rs` / `boll.rs` 此前除自身单测外
> 无任何消费者，`QuantScanDriver::is_due` 为真时只记录刻度。现在开启
> `quant_enabled=true` 后，worker 会真的跑完「取数 → 计算 → 编排」。

#### Added

- `stock-app/src/quant_jobs.rs`（新）：`macd_hist_aligned` / `build_input` / `scan_all`，
  把 `model::fetch_daily_bars` 的日线串到 `macd::macd_histogram`、
  `boll::boll_position_desc`、`quant::run_quant_pipeline`。6 个离线单测。
- `stock-core/src/calendar.rs`：`now_cn_datetime_string` / `now_epoch_seconds`，
  供**无 chrono 依赖**的 `stock-app` 注入 `PipelineInput.now_cn` / `now_epoch`。
- `app.rs::WorkerMsg::Quant(ScanSummary)`：worker → UI 的扫描汇总通道；
  设置页「外观 → 关于」新增一行如实统计（未运行时整行不显示）。
- `t27` / `t28`：锁死「关闭态不调度」与「作业链纯函数确定性」。

#### 关键语义：MACD 柱的 NaN 用 `f64::NAN` 表达，不是 `0.0`

真源 `describe_macd_divergence` 直接读 `df["MACDh_12_26_9"]`，前 33 根是 NaN，
与价格比较时 `NaN < x` / `NaN > x` 恒 `False`，因此这些位置**不会**触发背离。
`macd_histogram` 返回 `Vec<Option<f64>>`，转 `Vec<f64>` 时把 `None` 映射为
`f64::NAN`。若用 `0.0` 填充，前 33 根会凭空产生「柱值 0」的假极值点，
背离判定会被静默改写——`macd_hist_aligned_uses_nan_not_zero_for_short_series`
锁死这一点。

#### 有意偏差（如实登记）

- `merge_items` 的 `p_info` 用**最后一根日线收盘价**、涨跌幅填 `0.0`；真源用实时
  行情。本模块不额外联网，故不伪报实时价。
- `prior_states` / `cache_data` / `history_list` / `last_report_marker` 本轮恒为
  空 / 默认值：防抖缓存与复盘 marker 的持久化不在本步范围。
- 推送仍**只构造不发送**，凭据位恒 `false`，零外发。

#### 门禁（本机实跑）

- `cargo fmt --all -- --check` / `cargo clippy --all-targets -- -D warnings`：0 错误。
- `cargo test --workspace --exclude pyeasyquotation`：**437 passed / 0 failed / 9 ignored**
  （第二十一轮 429，本轮 +8：`quant_jobs` 6 个 + `t27`/`t28`）。
- 契约 / publish-ready 39 断言 / stage3 / stage4 / stage5 / verify_macd / verify_boll：
  全部保持 EXIT=0。
- `--quant-dry-run` CLI 回归：`emitted=false`，零 HTTP、零凭据、零后台线程。

#### 已知边界

- `quant_enabled` 默认仍为 `false`，GUI 无开关（只保留在 `config.json`）；
  这是刻意设计：真实联网扫描需要用户显式开启。

#### 交付产物

- `build-0003` / commit `5defb55` / `15,632,384 B` /
  SHA-256 `E8221C3CFE0E33708FB91E2909A918D7FBEB1B1511F0E73EA0B52F698EA25D88`，
  归档于 `out/releases/build-0003/`；`version_tool.py verify` 全项 PASS
  （含 `--help` 冒烟与拼音库校验）。第二十轮的 `build-0002`（`f33d13c`）已被替换。
- 信号防抖缓存、复盘 marker、推送发送三者仍未持久化 / 未外发。

---

### 第二十一轮 · BOLL 位置描述逐字对齐（P0-2 第二步前置）（2026-11-24）

> 本节补上量化链路的**输入依赖**：`PipelineInput.pos_desc` 此前只能由 fixture 注入
> 固定串（`stock-app/src/main.rs:596` 的 `quant_pos_desc()`），Rust 侧没有真实计算。
> 补完 BOLL 后，第二步接线才有意义（先有真 `pos_desc`，再谈 K 线 → MACD → pipeline）。

#### Added

- `stock-core/src/boll.rs`（新）：`bbands` / `boll_position_desc`，逐字移植真源
  `stock_monitor/core/engine/quant_indicators.py:288-316` 的 `get_bbands_position_desc`。
  4 个离线单测，其中 golden 用 `include_str!` 编译期嵌入。
- `out/boll_golden/boll_pos_desc_golden.json`：11 个 case 的位置描述基准，由真源函数
  **直接调用**产出（`scripts/gen_boll_golden.py`），非 Rust 自证。
- `scripts/gen_boll_golden.py` / `scripts/verify_boll_golden.py`：生成与独立复核。

#### 关键发现：真源实际生效的是 `pandas_ta_classic`，不是 `pandas_ta`

真源 `QuantEngine._ensure_ta_active`（`quant_engine.py:603-611`）先
`import pandas_ta_classic`、失败才退回 `import pandas_ta`。本机两个包都装了
（classic 0.4.47 / pandas_ta 0.4.71b0），**实际注册 `df.ta` 访问器的是 classic**，
已实测 `pd.DataFrame.ta.__module__ == 'pandas_ta_classic.core'`。

两者的 `bbands` 默认 `ddof` 不同：classic 是 **0**（总体方差），pandas_ta 是 **1**
（样本方差），列名也不同（`BBL_20_2.0` vs `BBL_20_2.0_2.0`）。若按 pandas_ta 的
`ddof=1` 实现，`n60_mid` 用例会从「🔴 上轨阻力」翻成「🟡 中位震荡」，**方向相反**。
本轮先按 pandas_ta 写错、被 golden 抓出，再按 classic 改正——这正是 golden 的作用。

#### 其他对齐细节

- `non_zero_range(upper, lower)` 在 `upper == lower` 时加 `sys.float_info.epsilon`，
  因此全平序列的带宽是 `2.22e-15` 而非 0；Rust 侧用 `f64::EPSILON` 逐字对齐。
- `v_series(close, 20)`：样本 < 20 根时 pandas_ta 不产生 BB 列，真源走 `not bbl`
  分支返回「🟡 中位震荡」；空序列 / 1 根 / 19 根 / 缺 `close` 列均已实测确认。
- 返回值含**前导空格**（`" 🟢 下轨支撑-变盘"`），与真源 f-string 逐字一致。

#### 门禁（本机实跑）

- `cargo fmt --all -- --check` / `cargo clippy --all-targets -- -D warnings`：0 错误。
- `cargo test --workspace --exclude pyeasyquotation`：**429 passed / 0 failed / 9 ignored**
  （第二十轮 425，本轮 +4：`boll.rs` 4 个）。
- `scripts/verify_boll_golden.py`：11 case 全部 MATCH，EXIT=0。
- 契约 / publish-ready / stage3 / stage4 / stage5 / verify_macd_golden：全部保持 EXIT=0。

#### 已知边界

- 量化链路仍只到「调度骨架 + 两个纯计算模块」：`boll.rs` 与 `macd.rs` 都还没有
  生产消费者，`QuantScanDriver::is_due` 为真时仍只记录刻度。
- 真源 `except` 分支返回空串 `""`，纯计算下不可达，Rust 侧不复刻（已记入模块文档）。

---

### 第二十轮 · P0-1 收盘导出接线 / P0-2 MACD 柱对齐 / 交付闭环修补（2026-11-24）

> 本节记录阶段 5 之后第一条真正的「能力接线」增量：把已存在但从未被消费的
> 收盘导出与量化扫描接进 GUI worker，并把 MACD 柱逐值对齐真源 pandas_ta。
> 同时修掉三处会让**新克隆直接失败**的交付缺陷（golden 未入库 / CRLF 破坏
> SHA-256 基线 / `.pyc` 误跟踪）。

#### Added

- `stock-app/src/export_jobs.rs`（新）：把 `main.rs` 的 B→C→A→推送构造链搬迁为
  可复用模块，入参从 `&CliArgs` 解耦为 `dir` / `days` / `codes`，使 GUI worker 可调用。
  CLI 行为逐字不变，`main.rs` 净减 95 行。
- `stock-app/src/app.rs::CloseExportDriver`：挂现有 worker loop，每 60s 节流
  `tick()`（`should_export_now` + `CloseExportState`），**不新起后台线程**；
  默认 `close_export_enabled=false` → `Skip(Disabled)` 零副作用。
- `stock-core/src/macd.rs`（新）：`ema_presma` / `macd` / `macd_histogram`，逐值对齐
  pandas_ta `MACDh_12_26_9`（`presma=True` / `adjust=False`，`n<34` 三列全 `None`）；
  3 个离线单测，其中 golden 用 `include_str!` 编译期嵌入。
- `stock-app/src/app.rs::QuantScanDriver`：量化扫描调度骨架，默认 `quant_enabled=false`
  恒不触发；`t25`/`t26` 锁死关闭态与 `quant_scan_interval` 节流。
- `scripts/verify_macd_golden.py`：由一次性 `out/qa_macd_golden_verify.py` 转正，
  改用仓库相对路径，用真源 venv 的 pandas_ta 独立重算 golden 并逐值比对。
- `out/macd_golden/macd_hist_golden.json`：5 case 的 MACD 柱基准（4 个真序列 + 1 个
  `n=20` 短序列），由 Python 真源独立生成，非 Rust 自证。

#### Changed

- `easyquotation/src/http.rs`：`reqwest::Client` 改为进程级 `OnceLock` 共享，
  每个 `Http` 只克隆句柄；轮询刷新不再反复重建连接池。
- `stock-app/src/taskbar.rs::apply_settings_backdrop`：Win11 系统亚克力
  （`DWMWA_USE_HOSTBACKDROPBRUSH` + `DWMWA_SYSTEMBACKDROP_TYPE`），`STOCK_APP_GLASS=0`
  可关闭；不支持的系统 `DwmSetWindowAttribute` 返回非 0，无害降级为纯色玻璃。
- `stock-app/src/config.rs`：删除三个零调用方的预留 API（`window_position` /
  `set_window_position` / `holidays_for`）；`parse_window_pos` 的真实生产调用点在
  `sanitize()` 内，保留。
- `docs/endpoint-contract.md` 条款 17-21：登记「用 worker loop 轮询替代
  `schedule.rs` 常驻线程」这一有意偏差及其四条理由。

#### Fixed

- **`out/macd_golden/` 未入库会导致编译失败**：`macd.rs` 用 `include_str!` 编译期嵌入
  该 golden，而 `.gitignore` 的 `/out/*` 白名单只补了 stage3/4/5。已在干净 worktree
  实证 `error: couldn't read .../out/macd_golden/macd_hist_golden.json (os error 3)`。
  本次补 `!/out/macd_golden/` 并把 golden 入库。
- **CRLF 破坏 `Cargo.toml` / `Cargo.lock` 的 SHA-256 基线**：
  `stock-core/tests/stage5_longtail.rs:1646-1670` 与 `parity_stage4_signals.py` 的
  `CARGO_BASELINE` 做整文件哈希断言，但 Windows 默认 `core.autocrlf=true` 会在检出时
  把 `Cargo.toml` 从 101 B 转成 104 B，哈希变成 `ff8f5d00…`（基线 `5fd2ac62…`），
  任何新克隆的 `stage5_longtail` 必红（已在 `f33d13c` 干净 worktree 实证）。
  本次在 `.gitattributes` 为 `Cargo.toml` / `Cargo.lock` / `*/Cargo.toml` 固化 `eol=lf`。
- `scripts/__pycache__/verify_window_behavior.cpython-313.pyc` 曾被 git 跟踪；
  本次出库并新增 `__pycache__/` 与 `*.pyc` 忽略规则。
- **CRLF 破坏 stage5 golden 的 `bat_gbk.bin` 哈希**：`parity_stage5_longtail.py` 用
  `out/stage5_golden/manifest.json` 对该文件做 SHA-256 断言，而该文件含 0x0D 字节
  （GBK 编码的 CRLF 文本快照），检出时被再转一次：1645 B → 1695 B，哈希
  `4aaff5a8…` → `d509ba49…`，干净克隆的 stage5 parity 必红（已在 `37dc0d4` 后的
  干净 worktree 实证）。本次在 `.gitattributes` 增 `out/stage5_golden/*.bin binary`。

#### 门禁（本机实跑）

- `cargo fmt --all -- --check` / `cargo clippy --all-targets -- -D warnings`：0 错误。
- `cargo test --workspace --exclude pyeasyquotation`：**425 passed / 0 failed / 9 ignored**
  （第十九轮 419+9，本轮 +6：`t24`/`t25`/`t26` + `macd.rs` 3 个）。
- Python：契约 3 源 114 键 6 约束 / publish-ready 39 断言 0 FAIL（本轮因 `.gitattributes` 增 3 条 eol=lf 规则而 +1） / stage3 73-0-0 /
  stage4 673-0-0 / stage5 1864-0-0（246 case 0 mismatch）。
- `scripts/verify_macd_golden.py`：5 case 逐值 0 mismatch。
- **干净克隆复核**：`git worktree add --detach` 后在 `b39e272` 实跑全部 8 项门禁：
  `fmt` / `clippy` / `cargo test` 425-0-9 / 契约 / publish-ready 39 断言 /
  stage3 73-0-0 / stage4 673-0-0 / stage5 1864-0-0，**全绿**。
  本轮共修掉 3 个「只在干净克隆暴露」的缺陷（golden 未入库、Cargo CRLF、bin CRLF）。

#### 已知边界

- 量化链路只完成**第一步（调度骨架）**：`macd.rs` 目前除自身单测外无消费者，
  `QuantScanDriver::is_due` 为真时只记录刻度，未接「K 线 → MACD → pipeline」。
- `close_export_enabled` 与 `quant_enabled` 默认均为 `false`，GUI 无开关，
  需手工改 `config.json` 才会触发；本轮不提供界面入口。
- 收盘导出链路的推送仍是「只构造不发送」（凭据位恒 `false`）。

---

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
