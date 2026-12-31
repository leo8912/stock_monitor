# easyquotation-rs 架构现状与演进路线

> 基线：2026-12-22（build158：单一 GPUI、休市闸门、主题令牌、自动打包、五项边界修复与 GUI 子系统启动均已落地；最新部署号与验证见 CHANGELOG）。取代 2026-11-12 的 egui 时期评审（已归档到 `_archive/2026-12-22-pre-gpui-docs/ARCHITECTURE_REVIEW.md`）。
> 相关：`docs/UI_STACK.md`（UI 栈现状与迁移史）、`docs/DESKTOP_ACCEPTANCE.md`（验收清单）、`docs/endpoint-contract.md`（数据语义契约）、`docs/DECISIONS_2026-11-11.md`（历史裁决）。

## 1. 定位

Windows 桌面 A 股行情监控工具：主行情窗 + 任务栏行情条 + 设置窗，另带取数、统计、推送预览、导出触发等 CLI。
`D:\code\stock`（Python 版）是只读的语义真源：数据口径、导出格式以它和 `docs/endpoint-contract.md` 为准；新功能只写本仓库。

## 2. Crate 分层

```text
stock-app（唯一 [[bin]]：GPUI 界面 + CLI）
   ├─ stock-core（业务纯函数 + SQLite + 量化/导出/提醒）
   │      └─ easyquotation（行情抓取与模型）
   ├─ easyquotation
   └─ gpui / gpui_platform（third_party/gpui 本地 fork，独立 workspace，不随本仓库发布）

pyeasyquotation（PyO3 扩展模块，Python drop-in 桥）── easyquotation
```

| crate | 职责 | 入口 / 关键模块 | 依赖方向 |
|---|---|---|---|
| `easyquotation` | 数据层：抓取、解析、模型 | `src/http.rs` 等 | 不依赖内部 crate |
| `stock-core` | 业务层：涨跌统计、封单、日历、提醒、导出、量化、波浪、SQLite 存储、维护任务 | `quant.rs`、`export.rs`、`updater.rs`、`wave.rs`、`store.rs`、`session.rs` 等 | → `easyquotation` |
| `stock-app` | 唯一可执行文件：GPUI 主窗 / 行情条 / 设置窗，托盘与 Win32 协调，CLI 动作 | `main.rs`、`app.rs` + `app/`、`gpui_*.rs`、`taskbar.rs` | → `stock-core`、`easyquotation`、GPUI fork |
| `pyeasyquotation` | PyO3 桥，模块名 `pyeasyquotation` | `src/lib.rs` | → `easyquotation` |

分层纪律：
- `stock-core` 不依赖 GPUI / Win32 / 窗口类型；新增业务规则先落纯函数 + stage 测试。
- `stock-app` 只做参数解析、IO、窗口与线程编排；数据/计算来自 `easyquotation` + `stock-core`，不依赖 Python 运行时（桥除外）。
- `third_party/gpui` 是 @0905f88 的上游 fork，仅 `stock-app` 使用；`spikes/` 是试验目录，不参与 workspace 构建。

## 3. 运行态拓扑（Windows GUI）

### 3.1 进程

| 进程 | 启动方式 | 内容 |
|---|---|---|
| 主进程 | `stock-app`（无动作参数） | 单实例互斥 → `StockApp` → GPUI 应用循环，同时承载主窗与行情条窗口 |
| 设置窗进程 | `stock-app --settings-ui`（主窗/托盘菜单 spawn） | 独立单实例互斥；GPUI `settings_gpui.rs`（六页）。写 `data\config.json`，主进程约 1 秒内热重载 |
| 波浪 / 对比弹窗 | 主进程内 `cx.open_window`（`gpui_dialogs.rs`），由主窗菜单触发 | 与主窗同一 GPUI 应用循环的普通窗口；后台线程取数并按 generation 只接收最新结果。没有辅助子进程 |

桌面 GUI 仅 Windows；非 Windows 上 `Gui` / `SettingsUi` 返回明确错误，CLI 不受影响。设置窗独立进程主要为了故障隔离（设置窗口崩溃不拖垮行情主进程）；跨进程只通过 `config.json` 原子写入同步。`config::save` 用同目录临时文件 + rename，并由命名互斥保护，UI 线程不直接做整份覆盖。

### 3.2 线程与所有权（主进程）

```text
GPUI 应用循环（主线程，唯一 UI 栈）
  ├─ 主窗 gpui_main.rs ── 每 50ms 调 StockApp::tick() 取 UiFrame；分发 UiCommand / 执行 UiEffect
  ├─ 行情条窗口 gpui_taskbar.rs ── 只读 StockApp::bar_snapshot()
  ├─ 波浪 / 对比窗口 gpui_dialogs.rs ── 主进程内普通窗口，按 generation 取后台结果
  └─ gpui_menu.rs 弹出菜单（独立透明 PopUp 窗口）

Arc<Mutex<StockApp>>：业务状态 + WorkerInbox 消费（唯一消费方是 tick）
  ├─ workers::spawn：tokio 多线程 runtime（3 worker）跑 quotes / dark / breadth；受休市闸门控制
  ├─ 收盘导出驱动线程（每 60s tick）
  ├─ 指标观察线程（日线确认 → indicator_lab.sqlite → 桌面提醒）
  ├─ pinyin 导入 + stocks.db 写入线程（breadth 内部）
  └─ trace.log 写线程（有界队列 2048，满则丢日志，不阻塞 UI）

Win32 协调线程（taskbar.rs::spawn_coordinator，与渲染栈无关）
  └─ 托盘、Ctrl+Shift+S 热键、窗口查找 / 去边框 / 置顶与几何、右键菜单请求队列
```

要点：
- **单一数据真源在 `StockApp`**：后台 worker 写入 `app/inbox.rs::WorkerInbox`；`tick()` 独占消费，合并后产出只读 `UiFrame`。行情 / 广度 / 暗盘是「最新值覆盖」，封单提醒是独立 FIFO 队列，不因快照合并而丢失；自选股变更后按 `Arc::ptr_eq` 丢弃旧代行情与提醒。
- **行情条不消费收件箱**：只读 `bar_snapshot()`，避免同一批数据被两个渲染方处理两次。
- **UI → 业务显式命令**：窗口只发 `UiCommand`（保存窗口位置 / 打开设置 / 波浪 / 对比）给 `StockApp::dispatch`，业务返回 `UiEffect`（含波浪选中项与 roster，或打开设置）由窗口层执行。
- **渲染与业务分离**：`gpui_*.rs` 不抓数、不算指标；`gpui_dialogs.rs` 只持有视图会话，后台线程按 generation 回传结果。`gpui_menu.rs` 的弹窗定位是纯函数，有单测。
- **窗口状态**：`AppConfig` 只在主进程内存中持有；热重载靠 `FileState` 轮询文件变化，读取失败保留上一版。

### 3.3 磁盘布局（绿色版）

全部在 exe 同目录：`data\config.json`、`data\watchlist.json`、`data\holidays.json`、`data\stocks.db`、`data\indicator_lab.sqlite` 等；诊断日志 `trace.log` / `crash.log` 在 exe 旁。启动时把旧版 `%LOCALAPPDATA%\stock-app` 的缺失文件一次性复制到 `data\`，运行期不再写系统目录。

## 4. 关键数据流

1. **行情**：`workers::quotes` 每 `refresh_secs`（默认 5s）调 `model::fetch` → `inbox.publish_quotes` → `tick()` 取最新批次 → `quotes::Quotes` 合并 → `rows` → `UiFrame` → 主窗与行情条。暗盘指数、涨跌家数各自独立循环，互不阻塞。三个循环每轮先过 `app/polling.rs::should_poll_market_now()`：开市时段和午休/收盘后 10 分钟宽限内轮询；盘前、周末、节假日及宽限过后暂停（每秒重检），开盘自动恢复。暂停的是行情轮询，未暂停托盘、配置热重载与导出调度。
2. **设置**：设置窗直接读写 `data\config.json`（原子写）→ 主进程 1s 内热重载 → `taskbar::configure` 下发行情条配置、`Shared` 更新配置给 worker。自选股改动同步到 `watchlist.json`。`app/inbox.rs` 的收件箱字段与 `Shared` 同在一个 `Arc`；主进程 `FileState` 检测到变化后让 worker 下一拍采用新配置。
3. **导出 / 量化**：CLI 动作直接构造纯函数任务（`export_jobs.rs` / `quant_jobs.rs`）；收盘自动导出由主进程驱动线程按日历触发，产物落 `analysis_reports/` 等配置目录。
4. **提醒**：封单预警状态机 `SealAlertTracker` 由 quotes worker 在每拍有效行情后喂入，产生的 `SealAlertEvent` 通过 `WorkerInbox` 的提醒队列逐条送 UI；UI 不再评估状态机，合并行情快照不会跳过提醒。指标观察线程每 600 秒完成日线扫描与去重，写 `indicator_lab.sqlite` 并桌面提醒；设置窗「历史通知」页可浏览最近 200 条记录。

## 5. 状态与真源地图

| 内容 | 唯一真源 | 说明 |
|---|---|---|
| 数据口径 / 导出格式 | Python 版 + `docs/endpoint-contract.md` + frozen golden | 改业务必须对拍 |
| 运行配置 | `data\config.json`（`stock-app/src/config.rs` 的 `AppConfig`） | 设置窗写、主进程热读；Python 键名映射也在 config.rs |
| 自选股 | `data\watchlist.json`（经 `StockApp` 内存副本） | 启动参数 `--codes` 可临时覆盖 |
| 行情条配置 | 进程级 `taskbar_data::BAR_CONFIG` | 由 `taskbar::configure(&AppConfig)` 下发，环境变量显式值优先 |
| 指标观察规则与记录 | `data\indicator_lab.sqlite` + `stock-app/src/indicator_lab.rs::active_lab_rule` | 每个规则版本带创建时间；设置窗历史通知页读取该库 |
| UI 命令 / 效果 / 帧 | `StockApp::dispatch` 的 `UiCommand` / `UiEffect` + `UiFrame` | 窗口层只执行窗口动作，不直接读写业务状态；后台经 `WorkerInbox` 交付 |
| 构建版本 | `stock-app/build.rs` → `1.1.0+buildN.YYYYMMDD-HHMMSS` | `--help`、trace.log、cargo 输出可见；计数器 `target/stock-app-build-counter.txt` |
| UI 视觉规范 | `docs/UI_STYLE_SPEC.md`（人读规范）+ `stock-app/src/gpui_theme.rs`（颜色、界面字体与占位色令牌） | 各 GPUI 窗口只从主题模块取色；字号、圆角、布局尺寸仍按组件局部 |

## 6. 质量门禁（2026-12-22 现状）

| 门禁 | 命令 | 现状 |
|---|---|---|
| 格式 | `cargo fmt --all -- --check` | 通过 |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` | 通过（本地曾排除 pyeasyquotation） |
| 单测 | `cargo test --workspace --exclude pyeasyquotation` | 2026-12-22 build158：484 通过 / 0 失败 / 8 忽略（联网 live smoke）；stock-app 137 通过（含休市闸门 5 个、主题令牌 1 个、边界修复 4 个）；`stage5_longtail` 依赖哈希基线已按移除 Slint 后的 `Cargo.lock` 更新 |
| 桌面设置静态检查 | `python scripts/check_desktop_settings.py` | 通过：扫描 `settings_gpui.rs`，六页 / 13 个开关或步进键及接线 |
| UI 设计真源 | `python out/sync_ui_spec.py --check` | 通过 |
| 桥契约 | `python scripts/check_contract.py` | 通过（3 源 / 114 键） |
| 发布就绪 | `python scripts/check_publish_ready.py` | 通过：39 断言 / 0 FAIL / 6 `BLOCKED-BY-USER`（4 处 crate 间 path 依赖 + GPUI 本地 fork 2 处） |
| parity | `scripts/parity_stage3/4/5_*.py`、`verify_bridge.py` | 依赖 `D:\code\stock\.venv`；CI 独立跑 |

CI（`.github/workflows/ci.yml`）按职责拆成 contract / ui-contract / publish-ready / parity-stage3 / parity-stage4 / parity-stage5 / test-linux / test（windows，Python 3.11/3.13）。本地 release 构建需把 `GPUI_FXC_PATH` 指向 Windows SDK 的 `fxc.exe`。

## 7. 对旧评审的回应：已经收敛的部分

| 2026-11 旧问题 | 现状 |
|---|---|
| 验证闭环断裂、cargo 不可用 | cargo 已装，fmt / clippy / 单测 / 静态门禁本地全绿，CI 存在 |
| `app.rs` 1700+ 行 God Object | 拆为 `app.rs`（约 640 行，状态与 tick）+ `app/workers.rs` + `app/quotes.rs`；渲染移到 `gpui_*.rs`，业务不再写在窗口里 |
| 平台层未隔离 | Win32 FFI 声明集中在 `win32.rs`；但托盘 / 热键 / 几何协调仍在 `taskbar.rs`（1377 行），只算部分收敛 |
| 渲染栈停在 egui | egui/eframe 已删除；本轮再移除 Slint，主窗、行情条、设置窗、波浪/对比均为 GPUI，GUI 仅 Windows |
| 双 UI 栈 / SlintTick 命名遗留 | 已删五个 `*_slint.rs` 与 Slint 依赖；帧类型 `UiFrame`、指标规则迁到 `indicator_lab.rs`、弹窗改 `gpui_dialogs.rs` 同进程窗口 |
| UI 契约隐式、mpsc 可能堆积 | `UiCommand` / `UiEffect` / `UiFrame` 显式化；`WorkerInbox` 最新值合并 + 提醒 FIFO，封单评估移到 worker |
| 非交易时段空转轮询 | `app/polling.rs` 休市闸门：开盘外、周末、节假日及午休/收盘 10 分钟后暂停，开盘自动恢复 |
| 文档口径漂移 | 活文档以 GPUI 现状与 build158 为准；历史文档归档并留索引 |
| 启动闪控制台 | 已在 build158 修复：桌面入口为 GUI 子系统，双击/开机启动不再分配 conhost |

## 8. 现存架构问题与演进建议（按优先级）

### P0：先恢复可交付状态

1. **GPUI 迁移尚未提交 git**。`third_party/gpui`（约 16.6 MB 源码）、`gpui_*.rs`、`settings_gpui.rs`、`stock-core` 三个新模块都还在工作区。新克隆和 CI 拿不到它们，等于当前工作区不可复现。建议按「锁定依赖与基线 → stock-core 新模块 → app 拆分 → GPUI 窗口 → 文档」分批提交，并在提交信息写清上游 GPUI base commit。
2. **发布就绪门禁（2026-12-22 已修复）**。原 `check_publish_ready.py` 用行号精确豁免，GPUI 迁移一改 `Cargo.toml` 行号就误报 4 项；现已改为按 `(文件, 依赖名)` 匹配、行号只作展示，并把 GPUI fork 单列为「本地打包专用、不发布」的已知阻塞项。剩 `GPUI_FXC_PATH` 依赖本机 Windows SDK，尚未做 CI 打包。

### P1：近期项（颜色与字体令牌已集中）

3. **视觉令牌（2026-12-22 部分完成）**。原先设置窗、菜单、行情条、主窗、弹窗各自硬编码颜色与字体；现统一由 `stock-app/src/gpui_theme.rs` 提供语义颜色、`FONT_UI` 与输入占位色，六个 GPUI 文件的生产代码改为引用令牌，并保留原色值断言。字号、圆角、间距仍留在各组件，后续若出现跨窗口复用再提升为尺度令牌；`docs/UI_STYLE_SPEC.md` 继续作为人读规范。

> 原先 P1 的双 UI 栈、UI/业务契约隐式、休市仍轮询、设置守卫偏差四项已于 2026-12-22 build143 完成；主题令牌、旧脚本归档与自动打包在 build149 完成。build155 又修复五项边界隐患：主窗菜单按打开时快照的代码定位波浪目标（翻页/改序不串股）；封单提醒逐条按当前自选过滤；历史通知改后台读取并按代次缓存（渲染不再开 SQLite，刷新保留旧行）；暗盘/广度冷却每秒重听休市闸门；菜单被系统关窗时释放当前菜单句柄与置顶标志。详见 §4、§7 与 CHANGELOG。设置窗保留历史通知页，IA 与守卫脚本均已对齐六页 GPUI 实现。

### P2：中期整理

4. **AppConfig 仍是一个大结构**。可考虑按 UI 偏好 / 行情条 / 刷新 / 提醒 用 `serde(flatten)` 拆分，加 `schema_version` 便于以后迁移；Python 键名兼容映射留在唯一一处。收益是可读性和可测性，不急于动。
5. **stock-core 大文件**。`quant.rs`（约 2500 行）、`export.rs`（约 1100 行）、`updater.rs`（约 1050 行）可拆成子模块目录，`lib.rs` 只做再导出；行为不变，靠现有 stage 测试兜底。
6. **taskbar.rs 再切一刀**。把「托盘 + 热键 + 消息循环」和「窗口几何 / 置顶协调」分开；暂时不需要新 crate，模块化即可（目前没有第二个消费方）。
7. **旧交付脚本（2026-12-22 已归档）**。`out/preview_ui.bat`、旧发布/回滚脚本、`out/dist`、`out/releases` 与 `scripts/verify_window_behavior.py` 均已移到 `_archive/2026-12-22-legacy-out/`；保留 `out/sync_ui_spec.py` 与 golden。旧截图和根目录 `stock-app-免安装版.zip` 不作为当前交付物。
8. **发布打包自动化（2026-12-22 已完成）**。新增 `scripts/package_desktop.ps1`：默认跑门禁 → release 构建 → 生成独立 `dist/stock-app-<运行版本>/` 与 zip（exe、README、version.json、SHA256SUMS、zip.sha256）→ 解包重算校验。它不包含用户数据或 trace，也不自动部署；当前只有本机 Windows 脚本，CI 异机打包仍需 Windows SDK。
9. **文档治理续项**。`docs/README.md` 索引与现行/归档标记已建立；后续新增文档沿用「头部写事实基线日期」的约定。
10. **可观测性**。`trace.log` 只有追加没有轮转，长期运行会变大；可加按大小轮转或在设置里提供「打开日志目录 / 清空」。优先级低。
11. **指标扫描尚未接休市闸门（build155 后剩余项）**。行情、暗盘、广度已按开市时段轮询，但 `app/workers.rs` 的指标扫描线程仍每约 600 秒醒来并按交易日判断；非交易时段会继续做周期检查并写 trace。可评估是否复用 `should_poll_market_now()`，或证明其日历确认需要固定周期后再定。优先级低，不影响行情显示。

## 9. 边界与不做

- 不反向修改 `D:\code\stock`；数据口径变更先在 Python 真源裁决再对拍。
- 不把 `stock-core` 的业务算进窗口层；也不让 `stock-core` 依赖 UI。
- 未经明确决定不替换 GPUI、不重新引入 egui；UI 规范以 `docs/UI_STYLE_SPEC.md` 为准。
- 本仓库的 crate 目前不是发布状态：path 依赖未补 version、GPUI 是本地 fork，`cargo publish` 未就绪。

## 10. 建议的下一步顺序

1. 分批提交当前 GPUI 迁移与四项架构改造（先让仓库可复现、CI 可跑）。
2. 补做真实桌面交互验收（菜单翻页后仍打开原股票、系统关窗释放菜单、历史通知刷新与失败态、设置六页、休市暂停与恢复），当前只有单测、截图与 trace 证据。再评估是否收口指标扫描的休市周期（§8 P2 第 11 条）。
3. 有真实需要时再做 P2 的配置拆分、大文件整理与截图更新；需要发布时先按 `docs/VERSIONING.md` 决定语义版本并完成真实交互验收。
