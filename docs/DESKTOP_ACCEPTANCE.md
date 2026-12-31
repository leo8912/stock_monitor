# 桌面端验收清单（GPUI 版）

> 基线：2026-12-22，build158（五项边界修复后的构建，并修复启动闪控制台）。取代 2026-12-01 M1 与 2026-12-15 M4 验收单，两篇已归档到 `_archive/2026-12-22-pre-gpui-docs/`。
> 相关：[`ARCHITECTURE.md`](ARCHITECTURE.md)（运行态拓扑）、[`UI_STACK.md`](UI_STACK.md)（唯一 GPUI 栈）、[`SETTINGS_IA_PROPOSAL.md`](SETTINGS_IA_PROPOSAL.md) §0（六页 IA）、[`UI_STYLE_SPEC.md`](UI_STYLE_SPEC.md)（视觉规范）、[`endpoint-contract.md`](endpoint-contract.md)（数据契约）。

## 1. 什么时候要做验收

- 改了 `stock-core` / `easyquotation`：跑对应 `cargo test -p …` 与 `scripts/parity*.py`（需要 `D:\code\stock\.venv` 的 python）。
- 改了 `stock-app` 的窗口、交互、文案或资源：必须 release 构建 → 部署到 `D:\软件\stock-app\` → 启动并实际点一遍本次改动涉及的交互。只有单测/截图通过时，交付中必须写明「未做真实鼠标交互」。
- 只改文档、注释、CHANGELOG、测试基线：不编译、不部署、不开界面，跑相关静态/单测门禁并读回核对即可。

## 2. 构建前门禁（仓库根目录，PowerShell）

cargo 在 `%USERPROFILE%\.cargo\bin\cargo.exe`，不在 PATH。

| 门禁 | 命令 | 说明 |
|---|---|---|
| 格式 | `cargo fmt --all -- --check` | 不过先 `cargo fmt --all` |
| Lint | `cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` | 排除桥的 Python 链接依赖 |
| 单测 | `cargo test --workspace --exclude pyeasyquotation` | 2026-12-22 build158 代码：stock-app 137 通过；workspace 484 通过 / 0 失败 / 8 忽略（联网冒烟）；`stage5_longtail` 的依赖哈希基线已按移除 Slint 后的 `Cargo.lock` 更新 |
| 桌面设置静态检查 | `python scripts/check_desktop_settings.py` | **扫描 `settings_gpui.rs`**：六页、13 个开关/步进键及接线 |
| 网页预览契约 | `python out/sync_ui_spec.py --check` | 仅历史设计稿 |
| 桥契约 | `python scripts/check_contract.py` | 静态，零网络 |
| 发布就绪 | `python scripts/check_publish_ready.py` | 豁免按 `(文件, 依赖名)` 匹配；6 项 `[BLOCKED-BY-USER]` 为本地 GPUI fork 等已登记阻断 |
| pyeasyquotation | `powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1`；联网对拍用 `D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py` | 不在上面 workspace 测试里，需单独跑 |

CI 见 `.github/workflows/ci.yml`：contract、ui-contract、publish-ready、parity-stage3/4/5、fmt/clippy/test、Windows 测试。

## 3. 构建、版本号与部署

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\<版本>\x64\fxc.exe'  # 以本机实际路径为准
cargo build -p stock-app --release
# 或者一次完成门禁、构建、分包与校验（自动定位 fxc）：
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1
```

- 每次真正重编译 `build.rs` 都会递增 `target\stock-app-build-counter.txt`，读取 `Cargo.toml` 的语义版本并生成 `0.1.0+buildN.YYYYMMDD-HHMMSS`；cargo 输出、`--help`、exe 同目录 `trace.log` 三处一致。交付时必须写出这个版本号；何时升语义版本见 [`VERSIONING.md`](VERSIONING.md)。
- 部署：结束 `D:\软件\stock-app\stock-app.exe`，把旧 exe 另存为 `.bak`，复制 `target\release\stock-app.exe` 过去再启动。核对目标 exe 的大小/修改时间/SHA-256，并从 `trace.log` 确认新进程写的是新 build 号。
- 不要只替换 `target\release` 下的文件就当作已交付；用户运行的是 `D:\软件\stock-app\` 那一份。
- **当前已部署 build164（2026-12-23）**：`0.1.0+build164.20261223-094213`，目标 exe 15,979,008 字节，2026-12-23 09:42:40，SHA-256 `ABF1A85E79496A2C131C86C965CD0528981221B3F03B2C4969EEE7BFE724252D`，与 release 产物一致；PID 18496 于 09:45:28 启动，Responding，`trace.log` 报 build164。上一版 build158 备份为 `stock-app.before-build164-20261223-0943.bak`（15,830,528 字节，SHA-256 `5c13334612d53961352e072a1d142deeda7ea7b0ad649828ef7cfaf801f9e85f`）。经 fastsh 的 `Start-Process` 启动的实例会在启动外壳退出时被一并结束（本次 PID 22724），改用 `Win32_Process.Create` 启动的 PID 18496 可持续运行。
- **自动发版包**：`powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1` 默认跑完门禁、release、校验与 zip 解包复核。2026-12-22 build158 在 fmt/clippy/stock-app 单测通过后，用 `-SkipChecks -SkipBuild` 复用刚部署的已验证 release 产物，输出 `dist/stock-app-0.1.0+build158.20261222-150507/` 与同名 `.zip`（SHA-256 `05303a1f888a2c6f8d3d6fb50fcdce30fd0db25e4089864b5d15d6a791b96e45`），脚本解包复核通过；build155 与 build149 的包保留作回退。脚本不读取用户数据，不自动部署。

## 4. 启动路径

| 入口 | 预期 |
|---|---|
| 无参数 `stock-app.exe` | 单实例互斥；显示 GPUI 主窗，同时挂任务栏行情条；不闪控制台（GUI 子系统） |
| `--autostart` | 开机启动用：启动后收起，不弹出主窗 |
| `--settings-ui` | 独立 GPUI 设置窗进程；有自己的单实例互斥；可与主进程同时运行；不闪控制台 |
| `--ai-test [代码]` | 用一条合成的封单骤减事件跑一次 AI 解读，打印耗时与通知文本，不弹窗、不写冷却；详见 [`AI_ASSIST.md`](AI_ASSIST.md) |
| 托盘 / 行情条 / 主窗菜单的「设置」 | 由命令返回 `UiEffect::OpenSettings`，拉起独立设置窗进程；主进程继续运行 |
| 主窗菜单的「波浪」「指标对比」 | 主进程内用 GPUI 打开普通窗口（`gpui_dialogs.rs`）；关闭弹窗不影响主窗 |
| `STOCK_APP_TASKBAR=0` | 关闭行情条窗口（与 Python 版并存时避免重叠） |
| `STOCK_APP_FONT` | 覆盖字体族（以当前源码为准） |

`STOCK_APP_HELPER_DIALOG` 及 Slint 弹窗子进程路径已删除；`STOCK_APP_OPEN_SETTINGS` 也不再被源码读取。仍引用它们的旧脚本、`out/dist` 与 `out/releases` 已移到 `_archive/2026-12-22-legacy-out/`，不能再用于验收。桌面 GUI 仅 Windows；非 Windows 的 `Gui` / `SettingsUi` 返回「仅支持 Windows」错误，CLI 正常。

## 5. 设置窗清单（六页）

权威 IA 是 `docs/SETTINGS_IA_PROPOSAL.md` §0：自选股 → 常规 → 外观 → 提醒 → **历史通知** → 关于（2026-12-22 用户确认保留历史通知页）。除历史通知为只读浏览外，修改自动保存、立即生效，页脚有「修改会自动保存，立即生效」。

- [ ] **自选股**：输入框下方候选、回车选第一条、右侧列表排序、行尾删除不弹确认且 5 秒内可撤销。候选支持代码 / 中文名称 / 全拼 / 首字母模糊搜索（大小写不敏感），例如输入 `ZGPA` 命中「中国平安」；首字母与全拼依赖 exe 旁 `resources\stocks_base.db`，打包时随 `scripts/package_desktop.ps1` 自动带上，缺失时只退化为代码 / 名称搜索。搜索框 Esc 分两段：有内容先清空搜索词（候选同步消失，窗口保留），已空时再按 Esc 关闭设置窗；焦点不在输入框时 Esc 直接关闭（Ctrl+W 同效）。
- [ ] **常规**：开机启动、主界面每页个数 / 切换间隔、任务栏行情开关 / 每页个数 / 切换间隔。
- [ ] **外观**：字号、透明度、字体族。
- [ ] **提醒**：封单骤减 / 开板提醒及阈值参数；AI 解读开关（默认开，关掉后只留规则提醒）。
- [ ] **历史通知**：进入页面或点「刷新」时在后台读取 `indicator_lab.sqlite`，按代次缓存最新在前的最近 200 条（条数、确认日、记录时间、规则版本、消息）；刷新期间保留旧列表，空库有说明，读取失败有错误提示且不再同时显示「暂无」；旧代次结果不能覆盖新请求。这里保存的是规则观察记录，不是收益证明或买卖建议。
- [ ] **关于**：版本号与检查更新（不得伪造「已是最新」）。
- [ ] 改任一项 → 主进程约 1 秒内热重载：主窗行数/高度、透明度、行情条配置随之变化；保存失败保留上一版，不把配置写坏。
- [ ] 连续快速修改不卡死、配置不回退；窗口位置在屏内，不写入隐藏哨兵坐标。

`scripts/check_desktop_settings.py` 锁定 GPUI 实现：六个侧栏标签与页头、渲染分支，以及 14 个开关/步进键的出现与写回：`seal_alert_enabled`、`seal_alert_open_board`、`ai_interpret_enabled`、`seal_alert_window`、`seal_alert_min_seal_duration`、`seal_alert_cooldown`、`font_size`、`transparency`、`main_per_page`、`main_carousel_interval`、`taskbar_quote_enabled`、`taskbar_per_page`、`taskbar_carousel_interval`、`autostart`（单独特判）。`ai_interpret_enabled` 是阶段 6 的「AI 解读」开关，默认开。

## 6. 主窗、行情条、弹窗与后台

- [ ] 主窗：启动可见，无系统标题栏；行情行涨红跌绿只用于数字；轮播翻页按每页个数与间隔；右键菜单可弹出并定位在屏内。菜单打开后即使翻页或改序，「波浪」仍应打开右键时那一只股票；菜单被系统直接关闭时，下一次菜单与置顶标志仍正常。
- [ ] 主窗可拖动；收起后后台取数与行情条轮播继续，托盘或行情条菜单可恢复。
- [ ] 行情条：贴在任务栏上、可透明、不抢焦点；股票名 / 价格 / 涨幅分列不重叠；右键菜单可用。
- [ ] 暗盘 / 涨跌统计各自刷新；失败时保留旧值并标「未获取 / 未更新」，不触发提醒；行情取数超时只把数字置灰、不再显示「过期」字样。
- [ ] 波浪弹窗：标题「波浪分析」，1120×780；上一只/下一只、显示子浪、日线/60分钟线可切换，旧请求结果不覆盖新选择。
- [ ] 指标对比弹窗：标题「指标观察 · 单股历史复盘」，1120×780（最小 880×620）；指数自动定位到第一只可观察 A 股，关闭后主进程仍在。
- [ ] 波浪弹窗：标题「波浪分析」，1120×780；上一只/下一只、显示子浪、日线/60分钟线可切换，旧请求结果不覆盖新选择。工具栏有「AI 解读」按钮（数据未就绪显示「等待数据…」）；点击后下方卡片显示结论/依据/风险/失效，切标的后旧解读清空。
- [ ] 指标对比弹窗：标题「指标观察 · 单股历史复盘」，1120×780（最小 880×620）；指数自动定位到第一只可观察 A 股，关闭后主进程仍在。「重新计算」与「关闭」之间有「AI 解读」按钮；切换股票/规则/持有期/重新计算时旧解读清空；结果卡片限高可滚动，底部历史事件列表仍可滚动。
- [ ] 封单提醒：worker 每拍评估，骤减/开板事件逐条送达；UI 合并行情快照时不丢提醒；自选股增删或排序后用每条事件的股票代码判断，仍关注股票的排队提醒保留，已移除股票的提醒不弹。
- [ ] 休市闸门：开市时段正常轮询；午休 11:30 后约 10 分钟、收盘 15:00 后约 10 分钟暂停；开盘/13:00 自动恢复；盘前、周末、节假日不轮询（节假日不继承收盘宽限）；恢复后首拍立即取数。闸门关闭期间启动或修改自选后，行情/暗盘/广度各补取一次最新数据（失败重试，不持续轮询），休市展示最近收盘价且正常着色、不标「等待」。暗盘与广度的冷却等待每秒重看闸门，午休关闭时不会跨过 13:00 继续等待。
- [ ] 单实例：再启动一次不会开第二套窗；`--settings-ui` 可与主进程同时运行。
- [ ] 关闭程序后没有残留窗口或后台进程。

## 7. 已知限制与验证边界

1. `cargo test` 覆盖纯函数、状态与配置逻辑，不启动任何窗口；渲染、托盘、热键、拖拽、真实鼠标交互仍须照 §6 在本机桌面实测。
2. 桌面 GUI 仅支持 Windows。Cargo 依赖、本地 `third_party/gpui` fork 与 GPUI 迁移改动需提交 git 后，新克隆 / CI 才可复现。
3. 2026-12-22 build155（五项边界修复）的交付验证：fmt / clippy / 全量离线单测（484 通过 / 0 失败 / 8 忽略，其中 stock-app 137）/ 静态守卫通过；release 已部署并核对 exe 哈希、`--help` 与 `trace.log` 的 build155，主窗截图（`.dsh-tmp/build155-main.png`，499×430）可见 9 行行情、涨跌色与暗色背景正常；包用已验证的 release 产物生成并核对校验。五项修复各由新增回归测试覆盖：菜单目标按代码解析、提醒逐条按当前自选过滤、历史缓存代次/错误态、冷却遇暂停或停止退出；相对 build149 新增 4 个回归测试，合计 137。**验证边界**：未用真实鼠标完成菜单翻页错位、系统关闭菜单、历史页刷新与失败态交互回放；休市冷却只有注入参数单测，未等到真实午休/收盘；pyeasyquotation 桥未重跑。2026-12-22 build158 追加修复启动闪控制台：PE subsystem=2，主窗/设置窗不再分配 conhost，GUI stdout/stderr 指向 NUL，panic 仍写 crash.log；部署后主窗截图 `.dsh-tmp/build158-main.png` 正常。
4. **旧交付脚本已归档（2026-12-22）**：`out/preview_ui.bat`、旧发布/回滚脚本、`out/dist`、`out/releases`、`scripts/verify_window_behavior.py` 与根目录旧免安装包均移到 `_archive/2026-12-22-legacy-out/`；`out/` 的其余截图是历史留档，不是现行验收依据。以本清单与 AGENTS 的部署流程为准。
5. 联网冒烟与 `verify_bridge.py` 依赖外部行情源与本地 Python 环境，CI 里 live smoke 为 `continue-on-error`。
6. 「历史通知」页展示的是指标观察日记（最近 200 条），不是所有历史封单弹窗；封单提醒目前是即时桌面提醒。
7. 首字母 / 全拼搜索的数据源是 Python 真源仓库的 `stocks_base.db`（`pinyin` / `abbr` 字段），运行时只读导入并回填到 `data\stocks.db`，在开市时段广度 worker 首次拉取目录后生效；`package_desktop.ps1` 默认从 `D:\code\stock\stock_monitor\resources\stocks_base.db` 取库，可用 `-PinyinDb` 指定其他路径。

## 8. 证据与记录

- 每次改动在 `CHANGELOG.md` 顶部补一条：为什么改、改了什么、涉及文件、验证命令与结果、影响范围、回滚方式。
- 界面相关改动留下截图或 `trace.log` 关键行；旧截图 / 旧文档归档到 `_archive/` 并写明原因。
- 被替换、被否决的文档与截图不再被 AGENTS / README 当作现行依据引用。
