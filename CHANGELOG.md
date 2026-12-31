# Changelog

本文件记录本 workspace（easyquotation / pyeasyquotation / stock-core / stock-app）
的交付事实。仓库位于 `D:\code\stock`。

格式遵循 [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)；版本策略见
[docs/VERSIONING.md](docs/VERSIONING.md)，语义化版本参见
[Semantic Versioning](https://semver.org/spec/v2.0.0.html)。

> **重要说明**：4 份 `Cargo.toml` 的 `version` 统一为 `1.1.2`（2026-12-31 起正式
> 对外发布）。仓库已于 2026-12-31 迁移到 `D:\code\stock`，远端
> <https://github.com/leo8912/stock_monitor>；正式发布以 `v*` tag + GitHub Release
> 为准，桌面版 zip / SHA-256 / version.json 由 CI 自动构建并挂到 Release，Release
> 页面正文自动提取自本文件对应版本段。crates.io 仍未发布。`[1.1.0]` 及更高版本
> 段记录对外正式发布；`[0.1.0]` 段保留阶段 0~4 的历史交付记录。

## [Unreleased]

_暂无未发布增量。_

## [1.1.2] - 2026-12-31

### 修复中文安装路径下在线更新安装脚本编码失败（2026-12-31）
- **原因**：实测在线更新从 `1.1.0` 升级到 `1.1.1` 时，已成功发现新版并完成多镜像下载、SHA-256 校验与解压，但在渲染 `update.bat` / `update_silent.vbs` 时因 `stock_core::update_install::GBK_MAP` 静态映射表仅收录 142 个常用汉字，遇到实际部署目录 `D:\软件\stock-app` 中的「软」字报 `GBK 无法编码字符: 软` 而中止。
- **修改**：① `stock-app/src/updater.rs` 新增 `encode_script_bytes`：优先复用 `stock_core::update_install::encode_gbk`（保持阶段 5 静态映射表对拍契约不变），遇到表外汉字时在 Windows 上回退调用 `WideCharToMultiByte` 先按 CP936 (GBK) 编码、失败再退回 `CP_ACP` 系统本地代码页（确保英文版 Windows 与 GitHub Actions runner 也能稳定通过）。② 补充单元测试 `script_encoding_supports_chinese_install_dir` 覆盖 `D:\软件\stock-app` 安装路径。③ 4 份 `Cargo.toml` 统一升为 `1.1.2` 并同步 `Cargo.lock` 与阶段 4/5 基线哈希。
- **文件**：`stock-app/src/updater.rs`、`easyquotation/Cargo.toml`、`stock-core/Cargo.toml`、`stock-app/Cargo.toml`、`pyeasyquotation/Cargo.toml`、`Cargo.lock`、`scripts/parity_stage4_signals.py`、`scripts/parity_stage5_longtail.py`、`stock-core/tests/stage5_longtail.rs`、`AGENTS.md`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all -- --check`、`cargo clippy`、`cargo test`（含 `script_encoding_supports_chinese_install_dir`）、`parity_stage4_signals.py`、`parity_stage5_longtail.py`、`check_publish_ready.py` 全部通过；部署带修复版在 `D:\软件\stock-app` 实测一键在线升级至 `1.1.2` 并重启生效。
- **影响范围**：仅修复 Windows 在线更新安装脚本对任意中文安装路径的兼容，无新增 crate 依赖，不影响行情与核心业务逻辑。
- **回滚**：回退本提交或手动用 Release zip 覆盖安装目录。

## [1.1.1] - 2026-12-31

### Release 页面自动展示完整更新日志（2026-12-31）
- **原因**：`v1.1.0` 发布时 `release.yml` 仅开启 `generate_release_notes: true`，导致 GitHub Release 页面只显示一行自动生成的 `Full Changelog` 对比链接，看不到真实更新内容。
- **修改**：① 新增 `scripts/extract_release_notes.py`（纯标准库，UTF-8）：按 `--tag`（或 `GITHUB_REF_NAME`）从 `CHANGELOG.md` 提取对应 `## [X.Y.Z]` 完整正文，缺段或为空直接报错退出，并在末尾附加与上一 `v*` tag 的变更对比链接。② `.github/workflows/release.yml`：`actions/checkout@v4` 增加 `fetch-depth: 0`；在发布前提取 `dist/release-notes.md`，`softprops/action-gh-release@v2` 改用 `body_path: dist/release-notes.md` 且关闭 `generate_release_notes: false`。③ 同步补全已发布 `v1.1.0` Release 页面正文。
- **文件**：`scripts/extract_release_notes.py`（新）、`.github/workflows/release.yml`、`CHANGELOG.md`。
- **验证**：本地运行 `extract_release_notes.py` 校验 `v1.1.0` 与 `v1.1.1` 提取结果；推送 `v1.1.1` tag 后核对 GitHub Release 页面正文包含完整更新说明。
- **影响范围**：仅影响 GitHub Release 发布说明生成；不改程序逻辑与运行配置。
- **回滚**：回退 `.github/workflows/release.yml` 并移除 `scripts/extract_release_notes.py`。

### 升版 1.1.1 并验证在线更新全流程（2026-12-31）
- **原因**：需要实测在线更新（从 `1.1.0` 升级到 `1.1.1`）的发现新版本、多加速镜像下载、SHA-256 校验、包内 `version.json` 校验及自动替换重启流程。
- **修改**：4 份 `Cargo.toml` 统一升为 `1.1.1`，更新 `Cargo.lock` 及阶段 4/5 依赖基线哈希，同步 `AGENTS.md` 当前版本号说明。
- **文件**：`easyquotation/Cargo.toml`、`stock-core/Cargo.toml`、`stock-app/Cargo.toml`、`pyeasyquotation/Cargo.toml`、`Cargo.lock`、`scripts/parity_stage4_signals.py`、`scripts/parity_stage5_longtail.py`、`stock-core/tests/stage5_longtail.rs`、`AGENTS.md`、`CHANGELOG.md`。

## [1.1.0] - 2026-12-31

### 在线更新：检查更新 / 多镜像加速下载 / 自动安装（2026-12-31）
- **原因**：程序此前只能手动替换 `D:\软件\stock-app` 下的 exe；仓库迁移后具备 GitHub Release 渠道，需要把设置窗的「检查更新」从占位接入真实更新源，并支持在线更新，下载走多个加速镜像自动择优。
- **修改**：① 新增 `stock-app/src/updater.rs`：`check_latest_release()` 查询 `leo8912/stock_monitor` 的 Release 列表（`/releases?per_page=20`），忽略 draft / prerelease / 旧 Python 版 `stock_monitor_*` tag 及缺 `stock-app-*.zip` 资产的条目，取过滤后最高版本做语义三段比较；`download_and_install()` 下载 zip → 拉 `.zip.sha256` → SHA-256 校验 → 解压（`enclosed_name` 防 zip-slip）→ 包内 version.json `semantic_version` 与发布版本核对 → 复用 `stock-core::update_install` 渲染 GBK 安装脚本（BAT 全实例 taskkill + xcopy + 重启，VBS 静默执行）并启动。② 加速：内置镜像前缀 `gh-proxy.com` / `gh-proxy.org` / `ghfast.top` / `ghproxy.net` / 官方直连（2026-12-31 本机实测前两者与直连均 HTTP 200），按优先级自动切换（发布 API 与资产下载都走镜像循环），下载支持 Range 断点续传（206 续传 / 200 重下 / 416 清半成品换源），每 256KB 推送进度。③ `settings_gpui.rs` 关于页：检查更新真实接入（后台线程 + 200ms 进度泵），发现新版本时出现「下载并安装 vX.Y.Z」按钮，进度实时回填状态行，安装成功后延迟 1.5s 退出设置进程、由安装脚本重启主程序。④ `main.rs` 新增 `--check-update` CLI（退出码 0=最新 / 1=有新版 / 2=失败）与帮助文本。⑤ `stock-app/Cargo.toml` 新增 `reqwest 0.12`（blocking/json/gzip/deflate/native-tls，与 easyquotation 共用同一 TLS 栈）、`zip 2`、`sha2 0.10`。
- **文件**：`stock-app/src/updater.rs`（新）、`stock-app/src/settings_gpui.rs`、`stock-app/src/main.rs`、`stock-app/Cargo.toml`、`Cargo.lock`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all` 通过；`cargo clippy -p stock-app -- -D warnings` 通过；`cargo test -p stock-app` **155 通过 / 0 失败**（新增 4 条：tag 解析含旧 Python tag 拒绝、语义版本比较、sha 文本解析、`pick_latest_update` 过滤与择高）；部署 `1.1.0+build8.20261231-153533` 实测 `--check-update` 输出「已是最新版本 1.1.0。」，`trace.log` 记 `fetched 20 releases via https://gh-proxy.com/`，旧 Python 的 `stock_monitor_v4.11.0` 被正确忽略。
- **影响范围**：仅在用户点击「检查更新 / 下载并安装」或传 `--check-update` 时发起网络请求（GitHub API + Release 资产 + 镜像前缀）；不改行情取数、轮询闸门、提醒、存储与配置；安装脚本沿用 `update_install` 既有模板。
- **回滚**：回退上述源码/清单文件后重编译；镜像列表在 `updater.rs` 的 `MIRROR_PREFIXES` 常量，失效镜像可直接删除。

### 仓库迁移：合并进 D:\code\stock，旧 Python 版归档（2026-12-31）
- **内容**：本 workspace 并入 `D:\code\stock` 仓库（保留双方 git 历史，unrelated histories merge）；旧 Python 实现（`stock_monitor`）整体移入 `_archive/2026-12-31-python-legacy/` 只读保留，`D:\code\stock\.venv` 仍供对拍脚本使用；`scripts/package_desktop.ps1` 拼音库默认路径改指归档库，`AGENTS.md` 仓库定位同步改写为「Rust 实现单一真源」。GitHub Actions 提供 Windows 在线构建与 `v*` tag 发布。

### 休市启动/改自选补取一次最新行情与收盘数据正常着色（2026-12-29）
- **原因**：15:16（收盘宽限 10 分钟后）重启程序时，休市闸门已关闭，行情/暗盘/广度 worker 不再发请求，首次启动没有任何样本，主窗与行情条全部停在「等待」；另外 `Quotes::display` 仅按超时置灰，未区分休市时段，休市展示当日收盘价也会被灰显。
- **修改**：① `stock-app/src/app/workers.rs`：新增纯函数 `should_catchup(caught, empty, cooled)` 及单测 `catchup_only_for_uncaught_nonempty_list_when_cooled`；休市闸门关闭期间，`quotes` 在启动或自选列表变化后补取一次最新行情（失败每 30 秒重试，成功后记 `trace.log`），`dark` / `breadth` 启动后同样各补取一次最新数据（失败每 60 秒重试，顺带回填拼音库）。开市时段仍走原轮询节奏与休市闸门不变。② `stock-app/src/app/quotes.rs`：`let stale = expired && open;`，仅开市时段超时才置灰，休市时保留当日收盘价正常红绿着色；新增单测 `closed_session_keeps_last_price_and_normal_color`。③ 文档同步 `docs/DESKTOP_ACCEPTANCE.md`、`stock-app/README.md`。
- **文件**：`stock-app/src/app/workers.rs`、`stock-app/src/app/quotes.rs`、`docs/DESKTOP_ACCEPTANCE.md`、`stock-app/README.md`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy -p stock-app --all-targets -- -D warnings` 通过；`cargo test -p stock-app` **151 通过 / 0 失败**（新增 2 条单测）。release **0.1.0+build191.20261229-153954**：exe 16,182,784 字节，2026-12-29 15:40:01，SHA-256 `BF1A0708855C7D6FA7316317C1475C93E241136B52AE37D40FD4C6705267B6D8`；已部署到 `D:\软件\stock-app\stock-app.exe`（停止 PID 25844，新 PID 1984，哈希一致）；`trace.log` 报 build191 与 `休市补取行情成功：10 只`；DPI 感知截图 `.dsh-tmp/build191-main.png`（499×475）与 `.dsh-tmp/build191-bar.png`（420×44）均可见 10 只标的当日收盘价、涨跌幅、暗盘额与顶部涨跌统计条，正常红绿着色，无「等待 / 过期」。
- **影响范围**：仅补休市启动/改自选的一次性取数与休市时段展示着色；不改变开市轮询、休市暂停节奏、提醒、存储与配置。
- **回滚**：回退 `stock-app/src/app/workers.rs` 与 `stock-app/src/app/quotes.rs` 的本次改动及对应文档后重编译部署。
### 去掉行情变旧的「过期」字样（2026-12-29）
- **原因**：行情取数超时（持仓/轮询暂停）后，主窗涨跌幅列被改写成「过期」并置灰，用户表示不需要这个提示。
- **修改**：`stock-app/src/app/quotes.rs` 的 `Quotes::display`：超时不再把 `change_text` 改成「过期」，改为保留最后一次涨跌幅、只把数字置灰并清封单；取数缺失仍标「未更新」。`stock-app/src/taskbar_data.rs` 去掉「过期」对应的「旧·」名称前缀分支（只留「未更新」）。`docs/DESKTOP_ACCEPTANCE.md`、`stock-app/README.md` 同步说明；单测 `partial_outage_expiry_and_recovery_only_sample_fresh_rows` 改为断言超时后仍显示 `+1%` 且为灰色。
- **文件**：`stock-app/src/app/quotes.rs`、`stock-app/src/taskbar_data.rs`、`docs/DESKTOP_ACCEPTANCE.md`、`stock-app/README.md`、`CHANGELOG.md`。
- **验证**：`cargo test -p stock-app` 149 通过 / 0 失败；`cargo fmt --all -- --check` 通过；`cargo clippy -p stock-app --all-targets -- -D warnings` 通过。release **0.1.0+build179.20261229-151535**：exe 16,207,360 字节，2026-12-29 15:15:44，SHA-256 `3D7DDC50728003ACE2A11C591E4CF968549795BB6ECF19F5222B52A63BB51C64`；已部署（停止 PID 26700，新 PID 15120），`trace.log` 报 build179。
- **影响范围**：只影响主窗涨跌幅列与行情条名称的旧数据标注；不改取数、轮询闸门、提醒、存储与配置。
- **回滚**：恢复上述两处 `.rs` 改动与文档后重编译部署。
### 自选股搜索支持拼音首字母/全拼，设置窗 Esc 两段关闭（2026-12-29）
- **原因**：① 设置窗自选股候选只命中代码/名称：查询走 `StockStore::search`（code/name/pinyin/abbr），但部署目录 `D:\软件\stock-app\` 缺少拼音源库 `stocks_base.db`，5583 只股票 pinyin/abbr 全为空；打包脚本也不带该库。② 搜索后按 Esc 无反应，用户希望 Esc 先清空搜索词、无词时关闭设置窗。
- **修改**：① 运行目录 `D:\软件\stock-app\resources\stocks_base.db` 补放 Python 真源库的 `stocks_base.db`（只读导入，广度 worker 开市取数后回填 5230/5583 条 abbr），输入 `ZGPA` 命中 `sh601318 中国平安`（大小写不敏感由 SQLite LIKE 保证）。② `scripts/package_desktop.ps1`：新增 `-PinyinDb` 参数（默认取 `D:\code\stock\stock_monitor\resources\stocks_base.db`），打包时把 `resources\stocks_base.db` 一起打入 zip，校验清单和 SHA256SUMS 递归包含子目录；缺库时只告警不失败。③ `stock-app/src/gpui_input.rs`：`TextInput` 新增 `InputEvent::EscapeCleared` / `EscapeEmpty` 与 `escape_should_clear` 纯函数、`Escape` 动作并在 `StockInput` 上下文绑定 `escape`。④ `stock-app/src/settings_gpui.rs`：根节点加 `SettingsWindow` 上下文与 `Escape`/`Close` 动作（Esc 复用输入框动作、Ctrl+W 关闭）；两个输入框订阅：有内容时由输入框清空（候选同步消失、窗口保留），为空时 `EscapeEmpty` 触发 `cx.quit()`，焦点不在输入框时 Esc 冒泡到根节点 `window.remove_window()`。⑤ `docs/DESKTOP_ACCEPTANCE.md` 补验收项与数据源说明。
- **文件**：`stock-app/src/gpui_input.rs`、`stock-app/src/settings_gpui.rs`、`scripts/package_desktop.ps1`、`docs/DESKTOP_ACCEPTANCE.md`、`CHANGELOG.md`。
- **验证**：`cargo test -p stock-app` 149 通过 / 0 失败（新增 `escape_clears_first_then_bubbles_when_empty`）；`cargo fmt --all -- --check` 通过；`check_desktop_settings.py` 六页/14 控件通过。release **0.1.0+build175.20261229-115310**：exe 16,207,360 字节，2026-12-29 11:53:17，SHA-256 `8868d00f87f3888751ca5dbae91a29bb6da6385a1df4d8ba69e531125a25591c`；部署后 `trace.log` 报 build175；实测（真实点击输入框 + 键盘发送）：输入 `ZGPA` 出现 `sh601318 中国平安` 候选，第一次 Esc 清空输入词与候选、窗口保留，第二次 Esc 关闭设置窗；`package_desktop.ps1 -SkipChecks -SkipBuild` 临时输出目录验证带入 `resources\stocks_base.db` 并通过 zip 校验。
- **影响范围**：仅设置窗输入交互与打包内容；不改搜索引擎/存储结构、业务逻辑与配置字段；四份语义版本仍 0.1.0。
- **回滚**：`gpui_input.rs` / `settings_gpui.rs` 回退 Esc 相关改动并重编译；打包脚本去掉 `PinyinDb` 相关改动；删除运行目录 `resources\stocks_base.db` 只会让首字母/全拼搜索失效，代码/名称搜索不受影响。
### 历史通知补全：封单预警与 AI 解读推送落盘，历史页双源合并（2026-12-24）
- **原因**：历史通知页此前只读指标观察表（`indicator_lab.sqlite` 的 `indicator_notifications`），而封单预警与 AI 解读两条桌面推送从不落盘，推送过的消息在历史记录里查不到，无法回看提醒依据。
- **修改**：① `stock-core/src/notification_journal.rs`（新）统一推送历史存储：`PushKind`（SealAlert/AiInterpret，未知 kind 回退）、`NotificationRecord`、`NotificationJournal::open`（`data/notifications.sqlite` 的 `desktop_notifications` 表 + `created_at DESC` 索引 + busy_timeout 1s）、`record` / `recent`（clamp 1~500）/ `count` 与往返/截断单测。② `stock-app/src/app.rs` 新增 `record_push_history`：`emit_seal_alerts` 每条封单预警弹窗前落盘（created_at 本地时间）；写库失败仅记 `trace.log`（`format!` 插值 kind/code/error），不影响推送。③ `stock-app/src/ai.rs` `spawn_interpret` 成功弹出 AI 解读后同样落盘。④ `stock-app/src/settings_gpui.rs` 历史页改为双源合并：`load_history` 分别读指标观察 recent(200) 与推送 recent(200)，`merge_history_entries` 按记录时间倒序合并、截断 200 条；推送行显示 kind 标签（封单预警/AI 解读）、标的、`标题+正文` 与记录时间，指标观察行保持原结构化字段；页面文案同步（记录范围、空态说明），新增合并排序/截断单测。数据写入仍在业务触发点（知道 kind/代码/名称），UI 层不落盘。
- **文件**：`stock-core/src/notification_journal.rs`（新）、`stock-core/src/lib.rs`、`stock-app/src/app.rs`、`stock-app/src/ai.rs`、`stock-app/src/settings_gpui.rs`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy -p stock-app -p stock-core --all-targets` 通过（修复一处 `record_push_history` 的 trace 插值警告）；`cargo test -p stock-core` **329 通过 / 0 失败**（含 notification_journal 新单测）、`cargo test -p stock-app` **148 通过 / 0 失败**（基线 147 + 历史合并 1）；`check_desktop_settings.py` 六页 / 14 控件不变。release 构建 **0.1.0+build171.20261224-113705**：exe 16,193,024 字节，2026-12-24 11:37:32，SHA-256 `3C2B6E924206F1C106F08C3DAA039A4A2686B2C815328608BFC3393B810AFA33`。已部署：停止 build168 进程（PID 15972），复制并启动新 **PID 38756**，安装 exe 哈希与 release 一致，`trace.log` 报 build171（主进程与设置子进程均确认）。**验证边界**：真实封单/AI 推送落盘待下一次盘中推送实测（当前为休市时段，测试以单测与构建门禁为准）；历史页 UI 交互未做真实鼠标回放。
- **影响范围**：仅在封单预警或 AI 解读推送发生时新增一次 SQLite 短连接写入（`data/notifications.sqlite`，独立于指标观察库）；不改指标观察表结构、提醒/解读逻辑、配置字段与依赖；四份语义版本仍为 0.1.0。
- **回滚**：恢复上述 5 个源码文件到修改前并重编译；程序可停止当前进程后把 `D:\软件\stock-app\stock-app.before-build168-20261223-103947.bak`（build168）复制回 `D:\软件\stock-app\stock-app.exe` 并启动；删除 `data\notifications.sqlite` 不影响指标观察等其它数据。
### 指标观察与波浪分析弹窗新增「AI 解读」按钮（阶段 6 · 页面解读）（2026-12-23）
- **原因**：封单提醒已有 AI 解读，但波浪、指标两个弹窗只给出规则结果与历史统计，缺少「这是什么意思、依据和失效条件」的自然语言说明。复用同一本机离线模型（`http://127.0.0.1:47831/v1` / `qwen4-35b-a3b-compact`，无密钥），把程序已经算好的结构化结果交给模型解释，不让模型重算指标或预测价格。
- **修改**：① `stock-core/src/ai.rs` 新增页面解读通用输出：`AI_NOTE_MAX_TOKENS=2000`、strict schema（`AiNote`：conclusion≤60字 / points≤4 / risks≤3 / invalidation≤60字）、`normalize_ai_note` / `parse_ai_note` / `format_ai_note` 四段式排版、`note_request_body` 公共请求构造（temperature 0.2）。② 波浪证据 `WaveAiEvidence` / `wave_ai_evidence`：代码名称、周期（日线/60分钟）、是否子浪、数据日期与 K 线数量、最新收盘与最近涨跌、程序识别的浪型/趋势/置信度/描述/规则检查、斐波那契位、剩余空间、子浪说明、最近 ≤8 个摆动点与 ≤6 段浪；`WAVE_AI_SYSTEM_PROMPT` 要求声明「程序机械识别的一种数法」、不得改写规则结果，优先引用规则检查/斐波位作失效条件；schema name `wave_ai_note`。③ 指标证据 `IndicatorAiEvidence` / `indicator_ai_evidence`：代码名称、截至日期与 K 线数、收盘/涨跌、RSI14/ATR14/MACD 柱、规则名/说明/版本、持有期、背离雏形（none/bottom/top，明确未确认）、复盘汇总（events/evaluated/pending/wins/win_rate_pct/mean_net_pct/median_net_pct/mean_benchmark_pct/mean_excess_pct/benchmark_matched/worst_adverse_pct/best_favourable_pct/small_sample/sample_note）、最近 ≤4 条事件明细（日期、价格、hist、是否结算、收益等）；`INDICATOR_AI_SYSTEM_PROMPT` 要求区分雏形/已确认事件/无事件，evaluated<20 必须说样本不足，不给买卖指令/仓位/目标价；schema `indicator_ai_note`。④ `stock-app/src/ai.rs` 新增 `interpret_wave` / `interpret_indicator`：读配置，`ai_interpret_enabled=false` 时返回「AI 解读已在设置中关闭」，复用 `chat`、解析与排版。⑤ `stock-app/src/gpui_dialogs.rs`：波浪弹窗工具栏「下一只」后、指标弹窗 header「重新计算」后各加「AI 解读」按钮；共用 `AiUiState`（空闲/等待数据…/解读中…/完成/失败），后台线程 + mpsc + `cx.spawn` 100ms 轮询，token 代次丢弃过期结果；切换标的/周期/子浪/规则/持有期或重新计算时清空旧解读；结果卡限高滚动（波浪 170px、指标 160px）；失败只显示在卡片不弹窗、不影响规则内容。⑥ 文档补充两页传参说明、触发方式、输出四段、验证边界、相关代码与测试。
- **文件**：`stock-core/src/ai.rs`、`stock-core/tests/stage6_ai_pages.rs`（新）、`stock-app/src/ai.rs`、`stock-app/src/gpui_dialogs.rs`、`docs/AI_ASSIST.md`、`docs/README.md`、`docs/DESKTOP_ACCEPTANCE.md`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过；`cargo test --workspace --exclude pyeasyquotation` **514 通过 / 0 失败 / 8 忽略**（stock-app 147；`stage6_ai` 12；新增 `stage6_ai_pages` 7）；`check_contract.py`（3 源 / 114 键 / 6 约束）、`check_desktop_settings.py`（六页 / 14 控件）、`out/sync_ui_spec.py --check`、`check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER）通过。release 构建 **0.1.0+build168.20261223-103902**：exe 16,164,352 字节，2026-12-23 10:39:17，SHA-256 `6A8E34BD42BA2D4D9FF2832F850E0B7D46A3800EAC539C2BC52AF203B5176FAE`；已部署：停止 build164 进程（PID 18496），旧 exe 备份 `D:\软件\stock-app\stock-app.before-build168-20261223-103947.bak`，复制并启动 **PID 24036**（10:39:51，Responding=True）；安装 exe 哈希与 release 一致，`trace.log` 报 build168 并记录 `main_gpui: start`。**验证边界**：未用真实鼠标点击两个弹窗的 AI 按钮做端到端 UI 验收（GPUI 窗口不走系统 UI 自动化）；两页的模型请求链路由证据→请求体→解析→排版单测覆盖，真实模型调用链路沿用封单 `--ai-test` 已验证的 `chat`；页面解读没有单独 CLI。
- **影响范围**：只新增两个弹窗内的按需按钮和后台模型调用；不自动触发、不改波浪/指标算法、阈值、历史记录、SQLite 表结构、封单提醒与配置字段；沿用 `ai_interpret_enabled` 总开关与 `ai_endpoint`/`ai_model` 配置；模型返回只展示在卡片中，不写入数据库、不影响规则结果。
- **回滚**：撤销 `stock-core/src/ai.rs` 页面解读新增部分、`stock-app/src/ai.rs` 的 `interpret_wave` / `interpret_indicator`、`stock-app/src/gpui_dialogs.rs` 相关 UI 与状态，并删除 `stock-core/tests/stage6_ai_pages.rs` 后重编译；或停止当前进程，把 `stock-app.before-build168-20261223-103947.bak`（build164）复制回 `D:\软件\stock-app\stock-app.exe` 并启动；只想停用 AI 可在设置提醒页关闭「AI 解读」开关（封单提醒的 AI 解读一并停用，规则提醒不受影响）。

### 盘中封单提醒追加：「AI 解读」第一版（阶段 6 · v1）（2026-12-23）
- **原因**：封单骤降 / 开板提醒只说「变了」，没有解释。接本机离线小模型（`http://127.0.0.1:47831/v1`，`qwen4-35b-a3b-compact`，无密钥）为已经发出的规则提醒补一条结构化解读，不改规则本身、不接触账户资金或持仓。
- **修改**：① `stock-core/src/ai.rs`（新）纯逻辑：`AiEvidence` 与 `evidence_from_event`（封单峰值/当前、衰减比例、净流出额、开板次数、现价、涨跌幅）、`SYSTEM_PROMPT`（禁账户数据与买卖数量，结论≤40字，依据/风险各≤3条，必须给失效条件）、`AI_RESPONSE_SCHEMA`（strict `json_schema`：conclusion / bias / confidence / reasons / risks / invalidation 全 required）、`request_body`、`parse_interpretation`、`normalize`、`format_ai_body`、`ai_toast_title`，12 条单测 `stock-core/tests/stage6_ai.rs`。② `stock-app/src/ai.rs`（新）薄 IO：仅 `http://` 的端点解析、`TcpStream` 手写 HTTP/1.1 客户端（Content-Length 与 chunked 响应）、`extract_content`、`parse_change_pct`、`should_interpret`（同股同 kind 600 秒冷却）、`interpret_event`、`spawn_interpret`（后台线程调用成功后以 `taskbar::show_seal_alert` 发第二条 `🤖 AI解读: 名称 (代码)` 托盘通知，失败只写 `trace.log`，不阻塞 UI、不影响原提醒），8 条单测。③ `stock-app/src/app.rs` drain 告警循环在 `emit_seal_alerts` 之后调 `row_market` 取现价/涨跌幅并 `spawn_interpret`，新增 `row_market` 与其单测。④ 配置 `stock-app/src/config.rs`：新增 `ai_interpret_enabled`（默认 true）、`ai_endpoint`、`ai_model`（默认取 stock-core 常量，空串回退；端点/模型仅 config.json 可改，不上 UI），字段数 29→32；`settings_gpui.rs` 提醒页加「AI 解读」开关（toggle / toggle_value / commit 合并写回 / 索引），`scripts/check_desktop_settings.py` 控件集合加 `ai_interpret_enabled`（13→14）。⑤ `stock-app/src/main.rs`：`--ai-test [代码]` 新 CLI（取该股实时行情，合成一条封单骤减事件，走同一 `ai::interpret_event` 链路打印耗时、通知标题与正文；不弹窗、不写冷却）；帮助文本与 CLI 单测同步。⑥ 新增 `docs/AI_ASSIST.md`（用法、开关、配置、触发与冷却、失败行为、限制），`docs/README.md` 索引、`docs/DESKTOP_ACCEPTANCE.md` CLI 表与设置清单同步。
- **文件**：`stock-core/src/ai.rs`（新）、`stock-core/src/lib.rs`、`stock-core/tests/stage6_ai.rs`（新）、`stock-app/src/ai.rs`（新）、`stock-app/src/main.rs`、`stock-app/src/app.rs`、`stock-app/src/config.rs`、`stock-app/src/settings_gpui.rs`、`scripts/check_desktop_settings.py`、`docs/AI_ASSIST.md`（新）、`docs/README.md`、`docs/DESKTOP_ACCEPTANCE.md`、`CHANGELOG.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过；`cargo test --workspace --exclude pyeasyquotation` **507 通过 / 0 失败 / 8 忽略**（stock-app 147；`stage6_ai` 12）；`check_contract.py`（3 源 / 114 键 / 6 约束）、`check_desktop_settings.py`（六页 / 14 控件）、`out/sync_ui_spec.py --check`、`check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER）通过。release 构建 **0.1.0+build164.20261223-094213**：exe 15,979,008 字节，2026-12-23 09:42:40，SHA-256 `ABF1A85E79496A2C131C86C965CD0528981221B3F03B2C4969EEE7BFE724252D`。已部署：停止 build158 进程（PID 30932），旧 exe 备份为 `D:\软件\stock-app\stock-app.before-build164-20261223-0943.bak`，复制并启动；安装 exe 哈希与 release 一致，`trace.log` 报 build164，新 PID 18496 于 09:45:28 启动、Responding。实测 `stock-app.exe --ai-test 600519`（部署后的安装 exe）：贵州茅台 1533.90 / +0.25%，耗时 **10.9 秒**，输出标题「🤖 AI解读: 贵州茅台 (sh600519)」与完整正文（结论、倾向 看空 置信 55%、3 条依据、3 条风险、失效条件）；release 目录直跑一次为 13.3 秒。**验证边界**：未等到真实盘中封单预警来自动触发第二条通知（`--ai-test` 只验同一 AI 链路）；设置窗「AI 解读」开关未做真机点击（静态守卫与单测覆盖）；`--ai-test` 用实时行情拼合成封单事件，非涨停股可能被模型指出数据不一致（自测样本局限，不代表真实提醒的证据）。
- **影响范围**：只在规则封单预警发出后追加一次后台模型调用和第二条托盘通知；`ai_interpret_enabled` 默认开启（设置窗可关，config.json 也可关）；不改规则阈值、原提醒冷却/队列、行情口径、SQLite、依赖；仅允许 http 端点（默认本机回环）。四份 `Cargo.toml` 语义版本仍为 0.1.0。
- **回滚**：删除 `stock-core/src/ai.rs`、`stock-app/src/ai.rs`、`stock-core/tests/stage6_ai.rs` 并回滚 `lib.rs` / `main.rs` / `app.rs` / `config.rs` / `settings_gpui.rs` / `check_desktop_settings.py` 与相关文档后重编译；或停止当前进程，把 `stock-app.before-build164-20261223-0943.bak`（build158）复制回 `D:\软件\stock-app\stock-app.exe` 并启动；只关闭功能可在 `data/config.json` 把 `ai_interpret_enabled` 设为 `false`（规则提醒不受影响）。

### 启动不闪控制台：桌面入口改 GUI 子系统（2026-12-22）
- **原因**：`stock-app.exe` 一直是 PE 控制台子系统（subsystem=3）。Windows 在进入 `main` 前就为这类进程分配 conhost，原 `win_console::detach()` 只能在 `main` 内事后 `FreeConsole`，所以双击、开机启动或从设置窗拉起时先闪一次黑色控制台。为保留 `--help` 等 CLI 输出而不用 `#![windows_subsystem="windows"]` 的旧方案，无法避免进入 main 前的窗口。
- **修改**：`stock-app/src/main.rs` 新增 `#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]`，桌面可执行文件（含 `--settings-ui` 子进程）变为 GUI 子系统（PE subsystem=2）；`win_console` 重写为 `prepare(is_desktop_action(action))`：`Gui` / `SettingsUi` 的 stdout/stderr 直接绑 `NUL`（panic 仍写入 exe 同目录 crash.log）；CLI 缺少标准句柄时先 `AttachConsole(ATTACH_PARENT_PROCESS)`，成功绑 `CONOUT$`，失败绑 `NUL`，已可用的管道/文件输出不动。测试改为 `hidden_console_only_for_desktop_actions`，覆盖五类 CLI 与两类桌面动作及句柄判定；`taskbar.rs` 中设置子进程注释同步为 GUI 子系统口径，仍保留 `CREATE_NO_WINDOW`。CLI 输出实测：PowerShell 管道 / `Out-String`、`cmd /c exe --help > file`、`Start-Process -RedirectStandardOutput`、Python `subprocess.capture_output` 均能拿到 `--help`（Python 抓取 1127 字节，含版本行）。
- **文件**：`stock-app/src/main.rs`、`stock-app/src/taskbar.rs`（注释）；同步本文件、根/`stock-app` README、根/`stock-app` AGENTS、`docs/{ARCHITECTURE,DESKTOP_ACCEPTANCE,BUILD_AND_TEST_GUIDE,VERSIONING}.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过；`cargo test --workspace --exclude pyeasyquotation` **484 通过 / 0 失败 / 8 忽略**（联网冒烟；stock-app 137），日志 `.dsh-tmp/test-workspace-build158.log`；`check_contract.py`（3 源 / 114 键 / 6 约束）、`check_desktop_settings.py`（六页 / 13 键）、`out/sync_ui_spec.py --check`、`check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER）与 `git diff --check` 通过。release 构建 **0.1.0+build158.20261222-150507**（exe 15,830,528 字节，2026-12-22 15:05:14，SHA-256 `5c13334612d53961352e072a1d142deeda7ea7b0ad649828ef7cfaf801f9e85f`）。已部署：停止旧 PID 14800，旧 build155 备份为 `D:\软件\stock-app\stock-app.before-build158-20261222-1509.bak`，复制并重启，新 **PID 40592** 于 15:09:50 启动、Responding；安装 exe 与 release 哈希一致，`--help` 与 `trace.log` 报 build158，PE subsystem=2；`FreeConsole + AttachConsole(pid)` 探针返回 `GetLastError=6`，证明运行中进程没有控制台；主窗截图 `.dsh-tmp/build158-main.png`（499×430）正常。`package_desktop.ps1 -SkipChecks -SkipBuild` 生成 `dist/stock-app-0.1.0+build158.20261222-150507/` 与同名 zip，zip SHA-256 `05303a1f888a2c6f8d3d6fb50fcdce30fd0db25e4089864b5d15d6a791b96e45`。
- **影响范围**：只改变 Windows 可执行入口的子系统与 stdio 准备逻辑；不改 GPUI 窗口、业务、配置、SQLite、依赖或四份语义版本（仍 0.1.0）。GUI 内部日志/panic 行为保持；CLI 在交互终端、管道、cmd 重定向、`Start-Process` 重定向与 Python 捕获下验证可用。
- **回滚**：恢复 `main.rs` / `taskbar.rs` 到本次修改前并重编译；程序可回退到 build155 备份 `stock-app.before-build158-20261222-1509.bak`（停止当前进程后复制回 `D:\软件\stock-app\stock-app.exe` 并启动），回退会重新出现启动闪控制台。

### 五项边界隐患修复：菜单目标、提醒过滤、历史通知读取、冷却闸门与菜单关闭（2026-12-22）

- **原因**：build149 审计发现五处运行边界问题：主窗菜单只存当前行号，翻页/改序后可能打开另一只股票的波浪；自选股变更按整批共享代码列表过滤，会丢掉其他股票的封单提醒；历史通知在 UI 渲染中同步打开 SQLite，读取失败还会同时显示「暂无」；暗盘/广度冷却内层循环不看休市闸门，可能跨过开盘继续等待；菜单被系统直接关闭时只清了句柄，置顶菜单标志可能残留。
- **修改**：① 菜单打开时快照股票代码：`UiCommand::OpenWave { code: String }`（不再 Copy），`StockApp::dispatch` 用 `wave_selection` 按代码在当前行中解析目标和名单，主窗右键从当前 `QuoteView` 取代码，`MenuKind::Main` / `MenuAction::Wave` 保存代码。② `WorkerInbox` 的封单提醒改为逐条 `SealAlertEvent` FIFO；UI drain 用 `alert_is_for_current_stock` 按每条事件的代码判断，不再比较整批 `Arc`，自选股增删排序不会误丢仍关注股票的提醒。③ `settings_gpui.rs` 新增 `HistoryState` 缓存和代次守卫；进入历史通知页或点刷新时经 `cx.background_executor()` 读取最近 200 条，旧代次结果不覆盖新请求；渲染只读缓存，刷新期间保留旧列表，区分加载中、未加载与失败，错误态不再同时显示空库提示。④ 新增 `should_wait_cooldown(running, polling, elapsed, cooldown)`；暗盘和广度的冷却改为每秒同时检查运行状态与 `should_poll_market_now()`，闸门关闭或停止即退出内层，回到外层等开盘恢复。⑤ `PopupMenu` 订阅 `on_window_closed`，系统关闭的若仍是当前菜单则清 `MenuState.open` 并调用 `set_popup_menu_open(false)`。新增四个回归单测覆盖菜单目标跨翻页/改序、自选编辑保留其他股票提醒、冷却遇暂停/停止/到期、历史缓存丢弃过期代次并保留旧行、错误与重新加载状态（测试内分成对应模块）。
- **文件**：`stock-app/src/app.rs`、`stock-app/src/app/inbox.rs`、`stock-app/src/app/workers.rs`、`stock-app/src/gpui_main.rs`、`stock-app/src/gpui_menu.rs`、`stock-app/src/settings_gpui.rs`；同步更新本文件、README、`stock-app/README.md`、`stock-app/AGENTS.md`、`docs/{ARCHITECTURE,DESKTOP_ACCEPTANCE,BUILD_AND_TEST_GUIDE,UI_STACK,VERSIONING}.md`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过；`cargo test --workspace --exclude pyeasyquotation` **484 通过 / 0 失败 / 8 忽略**（联网 live smoke；其中 stock-app **137 通过**），完整日志 `.dsh-tmp/test-workspace-build155.log`；`check_contract.py`（3 源 / 114 键 / 6 约束）、`check_desktop_settings.py`（六页 / 13 键）、`out/sync_ui_spec.py --check`、`check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER）均通过。release 构建 **0.1.0+build155.20261222-144501**：exe 15,829,504 字节，2026-12-22 14:45:08，SHA-256 `8acb50134257a0272389c1a0a6c1d513950873d0394ab43e3dd2976d149c89a8`；已替换 `D:\软件\stock-app\stock-app.exe` 并启动，目标与 release 产物哈希一致，`--help` 与 `trace.log` 均报 build155，新 **PID 14800**，Responding=True、14:45:59 启动，trace 记录行情条与主窗位置恢复。复用已通过门禁的构建以 `package_desktop.ps1 -SkipChecks -SkipBuild` 生成 `dist/stock-app-0.1.0+build155.20261222-144501/` 与同名 zip，zip SHA-256 `bb9c52310ef3048f4080a7685ebc14031d09487a872db4995c6fe2b3a5793b9e`，脚本校验包内文件通过。部署后主窗截图 `.dsh-tmp/build155-main.png`（499×430）可见 9 行行情、涨跌颜色正常。**验证边界**：没有用真实鼠标完成菜单翻页错位、系统关窗、设置历史页的交互回放；休市冷却仅由注入参数单测覆盖，未等到真实午休/收盘；pyeasyquotation 桥未重跑，GPUI 迁移改动仍未提交 git。
- **影响范围**：仅主窗菜单目标/菜单状态、后台提醒投递与过滤、设置历史页读取方式、暗盘/广度冷却退出条件；不改行情口径、配置字段、SQLite 表结构或依赖，不新增线程模型；四份语义版本仍为 0.1.0。
- **回滚**：恢复上述六个源码文件到本次修改前并重编译即可。程序可回退到保留的 `dist/stock-app-0.1.0+build149.20261222-141307/stock-app.exe`（停止当前进程后复制回 `D:\软件\stock-app\stock-app.exe` 并启动）；回退会重新带回五项边界问题。

### 主题令牌、旧交付归档、自动打包与版本规则（2026-12-22）

- **原因**：窗口各自硬编码色值/字体，换风格要改多处；`out/` 仍留引用已下线入口的旧交付脚本和旧分发包，容易误用；打包靠手工复制、版本号前缀写死在 `build.rs`；`VERSIONING.md` 还停留在仓库发布初期口径。
- **修改**：① 新增 `stock-app/src/gpui_theme.rs`，集中颜色、统一界面字体（`Microsoft YaHei UI`）与输入占位色，主窗/行情条/菜单/输入/弹窗/设置窗生产代码改用语义令牌；字号与局部圆角/布局仍就近定义，各窗口原有颜色容错与渲染断言保留，新增 1 个令牌测试。② 旧 `out/` 交付脚本、旧发布/回滚/更新脚本、旧版 `version_tool.py`/帮助、`scripts/verify_window_behavior.py`、`out/dist`、`out/releases` 与根目录 `stock-app-免安装版/`、`.zip` 移到 `_archive/2026-12-22-legacy-out/`，归档 README 说明原因；保留 `out/sync_ui_spec.py`、`scripts/capture_window.py` 与 golden。③ 新增 `scripts/package_desktop.ps1`：默认依次跑 fmt / clippy / 全量离线单测 / 静态门禁 → release → 解析刚构建 exe 的版本并校验哈希 → 生成 `dist/stock-app-<完整运行版本>/`（exe、README.txt、version.json、SHA256SUMS.txt）→ zip、旁置 `.zip.sha256` 并解包重算校验。脚本自动定位 Windows SDK `fxc.exe`，默认不读取用户数据、不停止或覆盖运行中程序、不自动部署；`-SkipChecks` / `-SkipBuild` 仅复用已验收构建。脚本按 PowerShell 5.1 要求保存 UTF-8 BOM + CRLF。④ `stock-app/build.rs` 不再硬编码语义版本，改为读取 `CARGO_PKG_VERSION`；重写 `docs/VERSIONING.md`：四份 `Cargo.toml` 同为 SemVer 真源，本机自动 `+buildN.YYYYMMDD-HHMMSS` 仅作运行标签（不计入 SemVer 优先级），patch 修缺陷、minor 加能力或改变行为、1.0 后 breaking 才升 major，release 前四 crate 同升，tag 仅在真发布时。⑤ 同步 AGENTS、README、ARCHITECTURE、UI_STACK、DESKTOP_ACCEPTANCE、BUILD_AND_TEST_GUIDE、UI_STYLE_SPEC、版本规则链接与网页设计稿的旧脚本引用。
- **文件**：新增 `stock-app/src/gpui_theme.rs`、`scripts/package_desktop.ps1`；修改 `stock-app/src/{main.rs,gpui_main.rs,gpui_taskbar.rs,gpui_menu.rs,gpui_input.rs,gpui_dialogs.rs,settings_gpui.rs}`、`stock-app/build.rs`、`docs/VERSIONING.md`、`docs/{ARCHITECTURE,UI_STACK,DESKTOP_ACCEPTANCE,BUILD_AND_TEST_GUIDE,UI_STYLE_SPEC}.md`、根 `README.md`、`stock-app/README.md`、根与 `stock-app/AGENTS.md`、`ui/preview.html`；归档旧交付脚本/资产到 `_archive/2026-12-22-legacy-out/`。
- **验证**：默认完整打包脚本实跑 exit 0：fmt / clippy（`--workspace --all-targets --exclude pyeasyquotation -- -D warnings`）通过；`cargo test --workspace --exclude pyeasyquotation` **480 通过 / 0 失败 / 8 忽略**（联网冒烟；stock-app **133 通过**）；`check_contract.py` 3 源/114 键/6 约束、`check_desktop_settings.py` 六页/13 键、`out/sync_ui_spec.py --check` 与 `check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER，均为未变更的本地 fork/path 阻断）通过。release 构建 **0.1.0+build149.20261222-141307**（exe 15,767,040 字节，2026-12-22 14:13:13，SHA-256 `1e1bece61700b9f10e53acd23105dcb06a5c93f8f5fb5f30841e462c96f6d1db`）。生成 `dist/stock-app-0.1.0+build149.20261222-141307/` 与同名 `.zip`，zip SHA-256 `6500e0e9d3e701a765de3ff79c8fcd264c28363fe777139d964855fbcc1af112`；manifest 的版本、构建号、大小、哈希与解包文件一致。已部署 `D:\软件\stock-app\stock-app.exe`（旧 build143 备份为 `stock-app.before-build149-20261222-1416.bak`），新 **PID 10760**，Responding=True，StartTime 14:16:01；`--help`、trace 与安装 exe 哈希均核对为 build149。**验证边界**：本轮未做真实鼠标操作；部署后 build149 主窗截图（`.dsh-tmp/build149-main.png`，499×430）可见 9 行行情，红绿与暗底正常，令牌替换由原断言、截图与启动 trace 支持；休市暂停仍仅单测覆盖；pyeasyquotation 桥未重跑；GPUI 迁移与后续改动尚未提交 git。
- **影响范围**：仅 Windows 桌面外观代码引用、发布交付脚本与文档；不改行情/业务语义、配置字段、SQLite 表结构或依赖版本，本轮不升语义版本（四 crate 仍为 0.1.0，未发布/未打 tag）。旧脚本已不在现行 `out/`；`out/` 其余历史截图仍非验收依据。
- **回滚**：恢复上述六窗口/`main.rs` 至使用原色值的版本并移除主题模块即可回滚视觉令牌；撤销打包脚本、build.rs 与 VERSIONING 可回滚版本/打包改造；归档文件可从 `_archive/2026-12-22-legacy-out/` 移回。程序可备份安装 exe 回滚到 build143，但 build143 不含本轮新增功能。

### 四项架构改造：保留历史通知、单一 GPUI、显式 UI 边界、休市暂停（2026-12-22）

- **原因**：设置窗实际已有「历史通知」页，但 IA 与静态守卫仍按五页 / 只扫 Slint；Windows 已是 GPUI，release 却仍带 Slint 依赖与五个旧界面文件，波浪/对比还靠环境变量拉起辅助进程；窗口直接读写 `StockApp` 字段并轮询共享状态，行情快照还会积压旧数据；午休与收盘后行情、暗盘、广度 worker 仍整夜请求数据。
- **修改**：① 用户确认保留「历史通知」页，顺序为 自选股→常规→外观→提醒→历史通知→关于；`settings_gpui.rs` 继续只读展示 `indicator_lab.sqlite` 最近 200 条并支持刷新；同步 `SETTINGS_IA_PROPOSAL.md` §0，重写 `check_desktop_settings.py` 扫描 `settings_gpui.rs`（六页、13 个开关/步进键、写回与处理器）。② 删除 `slint` 依赖与 `main_window_slint.rs`、`taskbar_slint.rs`、`settings_slint.rs`、`compare_slint.rs`、`wave_slint.rs`；波浪/指标对比改为 `gpui_dialogs.rs` 的 GPUI 同事件循环窗口；删除 `STOCK_APP_HELPER_DIALOG` 与 `run_helper_dialog` 路径；`SlintTick` → `UiFrame`；指标规则迁至 `stock-core/src/indicator_lab.rs::active_lab_rule`；非 Windows 的 `Gui` / `SettingsUi` 明确返回「桌面窗口目前仅支持 Windows」，CLI 不受影响。③ 窗口层只发 `UiCommand`、执行 `UiEffect`，业务经 `StockApp::dispatch` / `UiFrame` / `bar_snapshot()`；后台经 `app/inbox.rs::WorkerInbox`：行情/广度/暗盘最新值覆盖，封单提醒独立 FIFO，评估移到 quotes worker。④ 新增 `app/polling.rs::should_poll_market_now()`（`CLOSE_GRACE_SECS=600`）：开市正常轮询，午休或收盘 10 分钟后暂停，周末、节假日与开盘前不取数，开盘自动恢复；接入行情、暗盘、广度 worker。⑤ 更新 CHANGELOG、AGENTS、README、ARCHITECTURE、UI_STACK、DESKTOP_ACCEPTANCE、BUILD_AND_TEST_GUIDE 与 docs 索引，清理双栈/五页/旧 CLI 的现行文档表述。
- **文件**：新增 `stock-app/src/{gpui_dialogs.rs,app/inbox.rs,app/polling.rs}`；修改 `stock-app/src/{app.rs,app/workers.rs,gpui_main.rs,gpui_menu.rs,gpui_taskbar.rs,settings_gpui.rs,main.rs}`、`stock-app/src/indicator_lab.rs`（新增 `active_lab_rule` 承接原 `compare_slint` 的规则）、`stock-app/Cargo.toml`、`Cargo.lock`、`stock-core/tests/stage5_longtail.rs`、`scripts/check_desktop_settings.py`、`docs/SETTINGS_IA_PROPOSAL.md`、`docs/{ARCHITECTURE,UI_STACK,DESKTOP_ACCEPTANCE,BUILD_AND_TEST_GUIDE,README}.md`、根 `README.md`、`stock-app/README.md`、根与 `stock-app/AGENTS.md`；删除五个 `stock-app/src/*_slint.rs`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过；`cargo test --workspace --exclude pyeasyquotation` **479 通过 / 0 失败 / 8 忽略**（忽略为需联网的 live_smoke；stock-app 132 通过，其中新增休市闸门 5 个注入时间单测）。`python scripts/check_desktop_settings.py` 通过（GPUI 六页 / 13 键）；`check_contract.py`、`out/sync_ui_spec.py --check`、`check_publish_ready.py`（39 断言 / 0 FAIL / 6 BLOCKED-BY-USER）通过。release 构建 **0.1.0+build143.20261222-133823** 成功并已部署 `D:\软件\stock-app\stock-app.exe`（PID 4720，Responding=True，15,767,040 字节，2026-12-22 13:39:23，SHA-256 `41946492788dd25b2f691320b36ba0076f18955f827fc9cacef39c9cc540b0d3`，与 release 产物一致），`--help`、trace 与产物核对版本一致；部署前旧版 build133 备份为 `D:\软件\stock-app\stock-app.exe.bak`（37,952,512 字节，SHA-256 `C65E394009CE860765B4DBE817DBFE79F0F3A83EAF84558EAF8199F1E085A69C`）；部署后 trace 记录 build143、PID 4720、主窗与行情条打开。主窗截图可见 8 行行情。**验证边界**：本次会话禁用系统输入且 CUA 无法枚举 GPUI 窗口，未用真实鼠标逐页操作设置窗或打开/切换/关闭新弹窗；休市暂停仅单测覆盖，未等到真实午休/收盘时段实跑；pyeasyquotation 桥未重跑。build143 之后仅改测试基线与文档，生产代码未变，故不重编、不递增构建号。
- **影响范围**：Windows 桌面三窗与波浪/指标弹窗统一到单一 GPUI；非 Windows 不再提供桌面 GUI；不新增配置字段或 SQLite 表，不改自选股与行情数据语义；历史通知仍只读展示；仅改变 Windows UI 进程内组织、后台投递方式与休市取数字节流。
- **回滚**：程序可恢复 `D:\软件\stock-app\stock-app.exe.bak`（build133）并重启；代码侧本轮及 GPUI 迁移尚未提交 git，需按文件备份/工作区差异回退并重新安装 Slint 依赖与五个旧界面文件；文档/守卫可直接撤回到上一版。回退后将重新出现 Slint 双栈与休市仍轮询的旧行为。

### 文档重写：GPUI 现状的架构 / UI 栈 / 桌面验收（2026-12-22）

- **原因**：`ARCHITECTURE_REVIEW.md`（egui 时期）、`SLINT_MIGRATION_PLAN.md`、`M1_ACCEPTANCE.md` / `M4_ACCEPTANCE.md` 仍被 AGENTS 当作现行依据，但 Windows 早已切到 GPUI；同时 `check_publish_ready.py` 按行号豁免 path 依赖，GPUI 迁移后误报 4 项；README/AGENTS 的 CLI 列表也与当前二进制不符。
- **修改**：① 新写 `docs/ARCHITECTURE.md`（分层、进程/线程拓扑、数据流、真源地图、门禁、按 P0/P1/P2 的演进路线）、`docs/UI_STACK.md`（GPUI/Slint 分工、迁移时间线、命名债与构建要求）、`docs/DESKTOP_ACCEPTANCE.md`（构建/版本/部署、五页设置与主窗/行情条/弹窗验收、已知限制）、`docs/README.md`（现行文档索引）；四篇旧文档移到 `_archive/2026-12-22-pre-gpui-docs/` 并写归档说明。② 重写 `docs/BUILD_AND_TEST_GUIDE.md`（cargo 1.100.1、Windows SDK `fxc.exe` 与 `GPUI_FXC_PATH`、venv Python 3.13.17、当前测试基线、6 处发布豁免）。③ 根/子 AGENTS 文档导航改为新文档；修正 README 与 stock-app/README 的 CLI 列表（旧 `--export-*` / `--quant-*` 已不在 `CliAction`，现存动作只有 Gui/Once/Stats/PushDryRun/TriggerExport/Help/SettingsUi 与 `--autostart`），并注记 2026-10-29 旧截图过时、`out/` 旧脚本仍引用已下线的 `STOCK_APP_OPEN_SETTINGS`。④ `scripts/check_publish_ready.py` 的豁免改为按 `(文件, 依赖名)` 匹配、行号仅展示；把 `gpui` / `gpui_platform` 登记为本地 fork 阻塞项，其余新增无 version 的 path 依赖仍 FAIL。
- **文件**：新增 `docs/ARCHITECTURE.md`、`docs/UI_STACK.md`、`docs/DESKTOP_ACCEPTANCE.md`、`docs/README.md`；归档 `docs/ARCHITECTURE_REVIEW.md`、`docs/SLINT_MIGRATION_PLAN.md`、`docs/M1_ACCEPTANCE.md`、`docs/M4_ACCEPTANCE.md` 到 `_archive/2026-12-22-pre-gpui-docs/`；修改 `docs/BUILD_AND_TEST_GUIDE.md`、`AGENTS.md`、`stock-app/AGENTS.md`、`README.md`、`stock-app/README.md`、`scripts/check_publish_ready.py`。
- **验证**：`python -m py_compile scripts/check_publish_ready.py` 通过；`python scripts/check_publish_ready.py` 通过（**39 断言 / 0 FAIL / 6 BLOCKED-BY-USER**，修复前为 4 FAIL）；`python scripts/check_contract.py` 通过（3 源 / 114 键 / 6 类型约束）；`python scripts/check_desktop_settings.py` 通过（5 页 / 12 控件，仅 Slint 回退）；`python out/sync_ui_spec.py --check` 通过；`git diff --check` 无空白错误。本轮未改 Rust 源码与依赖，未重新编译部署，线上仍是 **0.1.0+build133.20261222-112056**。
- **影响范围**：仅文档、AGENTS 与一个静态检查脚本；不改运行行为、配置与数据。
- **新发现（待裁决，未改代码）**：`check_desktop_settings.py` 只扫 `settings_slint.rs`，而 Windows 实际用的 `settings_gpui.rs` 侧栏有 6 项（多出「历史通知」，位于提醒与关于之间），与 `SETTINGS_IA_PROPOSAL.md` §0 的五页 IA 不一致；已记入 `ARCHITECTURE.md` §8 与 `DESKTOP_ACCEPTANCE.md` §7。
- **回滚**：撤销上述文档/脚本改动，四篇归档文档可恢复回 `docs/`；新文档直接删除。无程序回滚需求。

### 工程门禁清理与依赖基线更新（2026-12-22）

- **原因**：GPUI 迁移后仓库 `cargo fmt` 尚未收敛，`cargo clippy --workspace --all-targets -- -D warnings` 有 7 处告警；两条依赖守护测试（`stage4_signals` 依赖白名单、`stage5_longtail` 的 Cargo.toml / Cargo.lock 哈希）仍锁定迁移前的值，`cargo test --workspace` 因此失败；根/子 AGENTS 与 README 仍把 egui/eframe 或纯 Slint 写成当前 UI，容易误导后续改动。
- **修改**：① `cargo fmt --all` 全仓格式化。② clippy：`indicator_lab.rs` 用 `is_multiple_of(2)`；`compare_slint.rs` 用 `std::slice::from_ref` 并延迟初始化四个字符串；`gpui_menu::place_menu` 的 8 个参数改为三组元组（`anchor` / `size` / `work`，避让算法与单测期望不变）；`wave_slint` 的 `pick_bars` 两处直接返回。③ 依赖守护测试按既有 GPUI 迁移更新：允许集合加入 `gpui`、`gpui_platform`（`third_party/gpui` 路径依赖）与 `unicode-segmentation`，并更新 Cargo.toml / Cargo.lock / stock-app 依赖段的 SHA-256 基线（`exclude = ["third_party/gpui", "spikes"]` 为唯一根 Cargo.toml 改动）。④ 文档：AGENTS.md、stock-app/AGENTS.md、README.md、stock-app/README.md 改为 Windows 主窗/行情条/设置窗为 GPUI、Slint 为非 Windows 回退与波浪/对比弹窗的现状；同时记录 cargo 实际路径与 release 构建的 `GPUI_FXC_PATH`；根 README 的设置窗说明段仍写旧版「苹果玻璃 / 三页 / 保存-取消」，一并按当前五页、自动保存、GPUI 实现重写。
- **文件**：`stock-core/src/indicator_lab.rs`、`stock-app/src/compare_slint.rs`、`stock-app/src/gpui_menu.rs`、`stock-app/src/wave_slint.rs`、`stock-core/tests/stage4_signals.rs`、`stock-core/tests/stage5_longtail.rs`、`AGENTS.md`、`stock-app/AGENTS.md`、`README.md`、`stock-app/README.md`，以及 `cargo fmt --all` 触达的其它源文件。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings` 通过（exit 0）；`python scripts/check_desktop_settings.py` 通过（Slint 设置检查：5 页、12 个开关或步进控件）；`cargo test --workspace --exclude pyeasyquotation` **474 通过、0 失败、8 忽略**（其中 stock-app 127 通过）。release 构建成功：**0.1.0+build133.20261222-112056**（`GPUI_FXC_PATH=C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe`）。部署：结束旧 PID 14532，备份原 exe 到 `D:\软件\stock-app\stock-app.before-build133-20261222-1121.bak`，复制并重启；新 PID 3836，Responding=True，窗口标题「A股行情监控」，安装版 LastWriteTime 2026-12-22 11:21:18、大小 37,952,512 字节、SHA-256 `C65E394009CE860765B4DBE817DBFE79F0F3A83EAF84558EAF8199F1E085A69C`（与 `target/release/stock-app.exe` 一致），`--help` 报该版本，trace.log 记录 `stock-app version 0.1.0+build133.20261222-112056`、`main_gpui: start`、`gpui taskbar: window opened`、`gpui main: restored position 0,994`。
- **影响范围**：仅工程门禁、测试基线与文档；clippy 修复对运行时的行为等价（place_menu 签名重构由既有单测覆盖）。不改行情数据、用户配置与自选股。未跑 PyO3 桥测试（本次未触及桥）。
- **回滚**：恢复上述源码/测试/文档文件即可；程序回退可将 `D:\软件\stock-app\stock-app.before-build133-20261222-1121.bak` 覆盖回 `stock-app.exe` 并重启（build128）。

### GPUI 右键菜单与开机启动（2026-12-21）

- **原因**：主窗、任务栏行情条与托盘右键菜单未与设置窗保持统一；菜单的说明文字冗长，弹窗曾出现不置顶、窗口外扩空白及锚点偏移；同时补齐开机启动。
- **修改**：三处菜单继续共用一套 Fluent 暗色样式；菜单名称统一为四个汉字，删除每项副文；窗口边界收紧到菜单卡片本体，按鼠标事件坐标打开；增加菜单 HWND 可见后的 TOPMOST 重试。开机启动使用当前用户 Run 项并追加 `--autostart`，启动后收起主窗到托盘，托盘仍可恢复。
- **文件**：`stock-app/src/gpui_menu.rs`、`stock-app/src/gpui_main.rs`、`stock-app/src/gpui_taskbar.rs`、`stock-app/src/taskbar.rs`、`stock-app/src/autostart.rs`、`stock-app/src/app.rs`、`stock-app/src/main.rs`。
- **验证**：`cargo fmt --all -- --check` 通过；`cargo test -p stock-app` 130 通过、0 失败；release 构建 **0.1.0+build106.20261221-142443** 成功，已部署并启动。系统禁用合成鼠标输入，未做真实鼠标右键截图验收；运行期窗口位置与置顶需由用户实际使用确认。
- **影响范围**：只影响 Windows GPUI 菜单与开机启动；开机启动默认关闭，未启用时无行为变化；不改行情数据、自选股与其它配置。
- **回滚**：恢复上述源码改动前版本并重新构建；如需立即回滚程序，可将 `D:\软件\stock-app\stock-app.exe` 替换为之前的备份版本并重启。用户自选股和数据文件不受影响。

### 右键弹窗坐标与遮挡修正（2026-12-21）

- **原因**：紧凑菜单已部署后仍有坐标偏移风险；主窗置顶协调也可能压住弹窗。
- **修改**：打开菜单时捕获原生屏幕坐标；弹窗 HWND 创建后按该坐标重新放置，并以窗口实际尺寸在显示器工作区内避让边缘；菜单打开期间暂停主窗置顶同步。主窗菜单保持四项：波浪、指标、设置、退出。
- **文件**：`stock-app/src/gpui_menu.rs`、`stock-app/src/taskbar.rs`。
- **验证**：`cargo fmt --all` 通过；`cargo test -p stock-app` 130 通过、0 失败；release 构建 **0.1.0+build110.20261221-145800**。已部署至 `D:\软件\stock-app\stock-app.exe`，文件时间 2026-12-21 14:58:13、大小 37,505,024 字节，SHA-256 与构建产物一致；进程 PID 21392 Responding，trace 确认 build110。当前会话禁用系统鼠标输入，未做真实鼠标右键定位验收。
- **影响范围**：仅调整 Windows GPUI 右键弹窗定位、置顶协作与主窗菜单内容，不改行情数据或用户设置。
- **回滚**：源码回退上述两文件后重新构建；已留存旧程序备份 `D:\软件\stock-app\stock-app.before-build110-20261221-150129.bak`。

### 行情请求强制直连修复「全表过期」（2026-12-21）

- **现象**：11:14 启动行情程序时 Clash Verge 系统代理（127.0.0.1:7897）开启，reqwest 共享客户端在首次构建时读取系统代理并缓存；11:25 用户退出 Clash Verge，核心停止、7897 无监听，长驻客户端仍持续向死端口发请求（netstat 见 `SYN_SENT 127.0.0.1:7897`），主界面与任务栏全部显示「过期」。
- **修复**：`easyquotation/src/http.rs` 的 `shared_client()` 追加 `.no_proxy()`。行情源（新浪/腾讯/东财/腾讯 K 线/集思录）均为国内接口，无需代理；此后 Clash 开关、系统代理变化均不影响行情抓取。已用 PowerShell 实测验证：修复前 `Invoke-WebRequest` 直连新浪/腾讯接口正常（证明网络本身通畅），修复后 `cargo run -p stock-app -- --once` 全部 7 只 95ms 抓取成功。
- **验证**：见下方 build93 记录。
- **回滚**：删除 `shared_client()` 中的 `.no_proxy()` 一行即可恢复系统代理跟随（会重现本问题）。

### GPUI 窗口显示回归修复（2026-12-18 首次修复；2026-12-21 完成设置窗标题栏）

- **build79（0.1.0+build79.20261218-173618）首次修复（已由 build92 取代）**：① 设置窗：`stock-app/src/settings_gpui.rs` 的 `TitlebarOptions.appears_transparent` 改为 `false`，恢复系统原生标题栏外框和关闭按钮；但实机复核发现最小化、最大化按钮仍缺失，build79 条目当时误称三按钮均已恢复，现予订正。真正根因见下方 build92：`stock-app/src/taskbar.rs` 的旧 `hide_settings_taskbar_button` 给设置窗塞入 `WS_EX_TOOLWINDOW`，并由 350ms 间隔的 `settings-taskbar-guard` 线程反复维持，Windows 因此只画关闭按钮。② 主行情窗：`stock-app/src/gpui_main.rs` 纠正列布局根因——`columns_for_font` 返回各列宽度，GPUI 渲染却把它当累积右缘，字号 14 时价格列为负宽、后续列被挤成几像素而只剩省略号。新增 `main_column_edges` 先累加列宽得到右缘，新增 `main_window_size` 让窗口宽随字号缩放并包含封单列，同时给每个单元格加 `.flex_none()` 防止数值列被 Flex 压缩。build79 两组布局回归单测后在册测试总数为 118。
- **build92（0.1.0+build92.20261221-111332，最终交付）**：完成设置窗标题栏修复并保留「设置窗不占任务栏按钮」。① `stock-app/src/taskbar.rs` 删除 `hide_settings_taskbar_button` 与 `TASKBAR_GUARD` 守卫线程；`settings_window_ex_style` 清除 `WS_EX_TOOLWINDOW`（恢复完整原生标题栏）和 `WS_EX_APPWINDOW`（避免设置窗在任务栏单独留标签），保留 `WS_EX_NOREDIRECTIONBITMAP` 等其它扩展位；`restore_settings_taskbar_button` 幂等恢复样式、设置 owner。② 仅按标题找主窗会误配本机另一个同名的 Qt 应用窗口，`find_main_window_for_settings` 改为「同标题 + 同 stock-app.exe 可执行文件路径（忽略 ASCII 大小写）+ 非本 PID」；`stock-app/src/win32.rs` 新增 `OpenProcess` / `QueryFullProcessImageNameW` 只读查询 exe 路径。`settings_window_owner` 只在主窗句柄有效、非设置窗自身且当前 owner 不同时返回，通过 `SetWindowLongPtrW(GWLP_HWNDPARENT)` 把设置窗挂为行情主窗的 owned window。实测只设 owner 而保留 `WS_EX_APPWINDOW` 时，启动时设在任务栏建标签前仍会残留按钮，故同时清 APPWINDOW。③ 新增 `settings_window_ex_style_keeps_caption_without_taskbar_tab`、`settings_window_owner_is_main_window_once`、`owner_lookup_accepts_only_same_executable` 单测。build82–build91 为排查用中间构建（分别暴露设置窗任务栏多按钮、owner 误配、owner 生效时序），均未作为最终交付；最终测试总数 121。
- **验证**：2026-12-21 `cargo fmt --all -- --check`、`cargo clippy -p stock-app --all-targets -- -D warnings` 通过；`cargo test -p stock-app` **121 通过、0 失败**；`cargo build -p stock-app --release` 成功，版本 **0.1.0+build92.20261221-111332**。安装版 `D:\软件\stock-app\stock-app.exe` 大小 37,468,160 字节，LastWriteTime 2026-12-21 11:13:47，SHA-256 `B34B7486D615811938FD8C78401CA0F8D1E6A4F28E75617505713F76E7D8894E`，与 `target/release/stock-app.exe` 一致；`--help` 与 trace 均报 build92。部署前将 build82 备份为 `D:\软件\stock-app\stock-app.before-settings-owner-fix-20261221-1053.bak`（SHA-256 `552CE6FCB50152E6DFAC1AA2AD3C6E6875F0688454C5F6E84F94413D8581C2D0`）；更早的 build79 备份 `D:\软件\stock-app\stock-app.before-settings-caption-fix-20261221-1033.bak`（SHA-256 `E380339BD3E1ED0220D5C5EB543C83CAAA3F9E77950AB559D94B209F9B8D13CF`）与回归前 build72 备份 `D:\软件\stock-app\stock-app.before-gpui-fixes-20261218-1733.bak`（SHA-256 `F58CE058B1B67EADBCBD4BA08244025FAA474751391B55E8F8F9FCB4E08B5384`）仍保留。
- **实机证据与边界（build92，150% DPI）**：安装版主进程 PID 46008，主窗 HWND 2035138；核对 trace `gpui taskbar: window opened`、`--help` 与安装版哈希。新启动设置窗 PID 5064、HWND 1116018：style `0x14CF0000`、exstyle `0x00200100`（内含 `WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX|WS_MAXIMIZEBOX|WS_THICKFRAME`，无 TOOLWINDOW、无 APPWINDOW），owner=2035138 正是主行情窗。`WM_GETTITLEBARINFOEX`：MINIMIZE/MAXIMIZE/CLOSE 均 `state=0` 可见，矩形 y237–281，物理宽 71/70/71；`WM_NCHITTEST` 返回 `HTMINBUTTON(8)`/`HTMAXBUTTON(9)`/`HTCLOSE(20)`；DPI 感知 `PrintWindow` 1578×1089 截图中标题栏右下三枚 glyph 均检出（最小化横线 x1385–1399，最大化空心方框 x1454–1468，关闭 X x1525–1539）。Windows UI Automation 任务栏按钮列表共 6 项，**无 stock-app / A股行情监控 按钮**（恢复后再次核对仍无）。向设置窗真实发送 `WM_SYSCOMMAND`：`SC_MINIMIZE`→`IsIconic=True`，`SC_RESTORE`→恢复原矩形 (491,236)-(2069,1325)；`SC_MAXIMIZE`→`IsZoomed=True`、矩形 (-11,-11)-(2571,1563)，再 `SC_RESTORE`→恢复原矩形；(还原后命中测试三按钮仍正常)。向设置窗投递 `WM_CLOSE` 后设置窗进程退出，主进程仍 Responding，主窗重新置顶，trace：`settings front: closed; main topmost restored`。主行情窗 499×385 截图中 8 行均显示名称、价格、涨跌幅、暗盘四列；行情条窗口 420×44 截图仍有顶部三色条与两行行情。边界：按钮交互以原生窗口消息/系统命令/命中测试/标题栏像素与 UIA 核验，未用系统真实鼠标逐枚点击；当时快照无封单股票，封单列逻辑未变、由既有单测覆盖；用户配置与自选股未改动。
- **回滚**：完整回到本次回归修复前，可恢复 `stock-app.before-gpui-fixes-20261218-1733.bak` 为 `stock-app.exe` 并重启（build72，会重新出现两处回归）；仅回退本轮设置窗 owner/样式调整可恢复 build82 备份，三按钮将保留但设置窗打开时任务栏会多一个按钮；恢复 build79 备份会复现最小化/最大化缺失。代码侧回退 `stock-app/src/taskbar.rs` 的 `find_main_window_for_settings`、`process_exe_path`、`same_executable_path`、`settings_window_ex_style`/owner 相关改动与 `stock-app/src/win32.rs` 两个查询声明，并删除对应新测；主窗布局修复独立保留，用户配置与自选股数据不受影响。

### GPUI 任务栏行情条迁移（2026-12-18）

- **build72（0.1.0+build72.20261218-165204）**：新增 `stock-app/src/gpui_taskbar.rs`，Windows 任务栏行情条由 Slint 专用线程迁入主进程 GPUI 事件循环（`gpui_main::run` 在 `taskbar::enabled()` 时打开第二个 PopUp + 透明底窗口）。保留顶部 2px 涨跌家数三色条、空态「行情加载中…」、微软雅黑 10px 粗体固定列宽/右对齐与封单、暗盘列着色、50ms 只读 `StockApp::bar_snapshot()`、按配置轮播、左键松手翻页、滚轮上/下一页、4 逻辑像素阈值拖动、右键委托托盘原生菜单（设置/分隔线/退出）。`open_window` 异步创建失败时记录 trace 并启用托盘提示轮播兜底。`taskbar.rs` 新增 `bar_window_visible_rect`、`move_bar_window_physical`；`gpui_main.rs` 接通行情条窗口；`main.rs` 的 Windows GUI 路由不再启动 `taskbar_slint::setup_standalone`，保留 `taskbar_slint` 模块作为非 Windows/回退参考，任务栏协调线程（TrayNotifyWnd 定位、置顶、去边框、TOOLWINDOW/NOACTIVATE、菜单打开冻结）不变。
- **验证**：`cargo fmt --all -- --check`、`cargo clippy -p stock-app --all-targets -- -D warnings` 通过；`cargo test -p stock-app` 116 通过、0 失败（新增 gpui_taskbar 滚轮方向/渲染签名/列宽与颜色容错测试）；`cargo build -p stock-app --release`（`GPUI_FXC_PATH` 指向 Windows SDK `fxc.exe`）成功。部署前将 build66 备份为 `D:\软件\stock-app\stock-app.before-gpui-taskbar-20261218-1654.bak`（SHA-256 `575184CE93CE1D6F06F2167CDDE359A243F5FBDECF7056237614D9B0462F43AE` 与旧安装一致）。安装版 `D:\软件\stock-app\stock-app.exe` SHA-256 `F58CE058B1B67EADBCBD4BA08244025FAA474751391B55E8F8F9FCB4E08B5384`，与 `target/release/stock-app.exe` 一致，`--help` 与 trace 均报 build72。
- **实机证据与边界**：部署后 PID 15392 运行；DPI 144 感知窗口探针：主窗「A股行情监控」与「stock-app-taskbar」均可见且类为 `Zed::Window`，行情条物理矩形 `(1544,1554)-(1964,1598)` = 420×44（逻辑内容宽 280px），样式含 `WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE`、无 `WS_EX_APPWINDOW`；设置窗打开期间主窗按既有机制临时取消置顶。屏幕实拍透出系统任务栏蓝色 Acrylic，证明 GPUI 行情条背景透明，仅顶部条与文字有内容；DPI 感知 `PrintWindow` 逐页逐列像素核对显示 4 列（名称/价格/涨跌/暗盘）均有内容、右缘在各自固定边界内、无列间越界；窗口截屏 26.15 秒记录到 4 个不同页面，切换时刻 4.79/9.98/14.97/19.89/24.87 秒（间隔 4.74/5.19/4.99/4.92/4.98，约 5 秒，与配置 per_page=2、自选 8 只 = 4 页一致）。向行情条窗口发送消息（不移动真实光标）：左键按下/抬起翻到下一页（trace `gpui taskbar: click flip`）；滚轮 +120 翻到上一页（trace `gpui taskbar: wheel dy=3.00 dir=-1`）；右键出现原生菜单并记录三项自绘（设置、分隔线、退出，bar_mode=true），向托盘隐藏窗口发送 `WM_CANCELMODE` 后菜单关闭且 `popup cmd=0 bar_mode=true`。当时快照无封单，封单列按既有规则隐藏，实机像素未覆盖封单列（列宽/颜色有单测）；系统真实鼠标/触控板手感与长时间驻留未做自动化，交互结论基于窗口消息与像素/trace 证据。
- **回滚**：恢复 `main.rs` 的 Windows GUI 路由先 `taskbar_slint::setup_standalone(Arc::clone(&app))` 再运行 GPUI 主窗，移除 `gpui_main.rs` 中 `gpui_taskbar::open` 调用并撤销 `taskbar.rs` 两辅助函数，或直接恢复上述旧版 exe 备份；用户配置与自选股数据不变。

### GPUI 主行情窗迁移与辅助弹窗隔离（2026-12-18）

- **build62（0.1.0+build62.20261218-143753）**：新增 `stock-app/src/gpui_main.rs`，Windows 主行情窗改由 GPUI 原生 D3D11 + DirectWrite 的 Grayscale 渲染，沿用暗色半透明底、字号/字体/透明度、分页、顶部涨跌家数条、右键五项菜单（168×28，含悬停）、拖动移动、物理像素位置恢复与防抖保存；保留 `main_window_slint.rs` 作为非 Windows 回退。`taskbar_slint.rs` 新增 `setup_standalone`，任务栏行情条继续由 Slint 渲染并在本进程独立线程运行其唯一事件循环；`taskbar.rs` 新增物理光标/主窗矩形/移动/去边框辅助；`main.rs` 把 Windows GUI 路由到 GPUI 主窗。
- **build66（0.1.0+build66.20261218-150539）**：修复主窗后台 tick 定时器在窗口正忙时一次 `update_in` 失败就永久退出，导致设置热重载/窗口位置保存停止的问题，改用 `Entity::update` 并让未决尺寸在 `Render::render` 中执行；拖动期间暂停位置写入，松手或移动事件停止后 300ms 保存。`gpui_main.rs` 的波浪图/技术指标对比菜单改为拉起带 `STOCK_APP_HELPER_DIALOG` 的独立 Slint 子进程（`main.rs::run_helper_dialog`，`wave_slint.rs`/`compare_slint.rs` 在辅助模式下关闭即退出事件循环）。
- **验证**：`cargo fmt --all -- --check`、`cargo clippy -p stock-app --all-targets -- -D warnings` 通过；`cargo test -p stock-app` 112 通过、0 失败；`cargo build -p stock-app --release`（`GPUI_FXC_PATH` 指向 Windows SDK `fxc.exe`）成功。部署前备份 build56 为 `D:\软件\stock-app\stock-app.before-gpui-main-20261218-143917.bak`，build62 备份为 `D:\软件\stock-app\stock-app.before-gpui-main-fix-20261218-150639.bak`。最终安装版 SHA-256 `575184CE93CE1D6F06F2167CDDE359A243F5FBDECF7056237614D9B0462F43AE`（与构建产物一致），`--help` 报 build66。
- **实机证据与边界**：build62 期间记录到用户真实右键菜单打开设置（`gpui main menu: settings`、`settings child spawned`、`settings front: own window presented`）、外观字体切换自动保存（`settings_gpui auto-saved: font_family`）和再次选设置激活已有窗口（`existing window activated ok=true`）。build66 启动后只读探针见主窗可见且置顶、行情条置顶，日志出现 `gpui main: restored position` 与 `gpui main: saved position`（随后配置 `window_pos` 与实际物理矩形一致）；直接启动波浪图辅助进程得到标题“波浪分析”、Responding=True 后结束。主行情窗与设置窗已由 GPUI 渲染，**任务栏行情条仍为 Slint**；托盘点击/真实菜单的完整桌面自动化与鼠标点击仍受本会话系统输入权限限制，未脚本模拟。
- **回滚**：恢复 `main.rs` 的 Windows GUI 路由到 `main_window_slint::run` 与 `taskbar_slint::setup`，撤销 `gpui_main.rs`、`taskbar.rs` 的辅助函数及 `wave_slint.rs`/`compare_slint.rs` 的辅助模式分支（或恢复上述备份）；用户配置与自选股数据不变。
### GPUI 设置窗迁移（2026-12-18）

- **build56（0.1.0+build56.20261218-135459）**：实装 GPUI 设置窗并接入 `--settings-ui`（Windows）：新增 `stock-app/src/settings_gpui.rs`（五页导航、设置搜索索引与跳转、自选股代码/名称/拼音候选、添加/删除/5 秒撤销/↑↓ 排序、常规/外观/提醒/关于全部接线控件、自动保存合并写回、外观页实时行情预览、检查更新提示），新增 `stock-app/src/gpui_input.rs`（UTF-8/IME 文本输入与快捷键绑定），并 vendor GPUI 官方 main `0905f88` 到 `third_party/gpui`；`Cargo.toml` 接入 `gpui`/`gpui_platform` path 依赖、`unicode-segmentation`，保留 `slint` 依赖与 `settings_slint.rs` 作为非 Windows 回退。`main.rs` 将 Windows 设置窗路由到 `settings_gpui::run()`，沿用 280ms 后 `present_settings_window`、主窗临时取消置顶并在设置窗关闭后恢复的协调机制。
- **视觉与字体**：GPUI 原生 D3D11 + DirectWrite 渲染，采用 `TextRenderingMode::Grayscale`、`Microsoft YaHei UI`、Blake 风格暗色半透明根层与 `WindowBackgroundAppearance::Blurred`；保留字号/字体/透明度设置。字体探针 `spikes/gpui-font-probe` 实测本机开启 ClearType：`PlatformDefault` 与 `Subpixel` 内容区 0 像素差，`Grayscale` 相对它们有 42374 个像素不同（较柔和）；release 与 debug 默认模式逐像素一致。探针证据与三模式截图见 `spikes/gpui-font-probe/README.md`，用户对探针反馈“还可以吧”。
- **验证**：`cargo fmt --all -- --check`、`cargo clippy -p stock-app --all-targets -- -D warnings` 通过；`cargo test -p stock-app` 110 通过、0 失败（新增 GPUI 搜索与步进夹取测试）。`cargo build -p stock-app --release`（需 Windows SDK `fxc.exe`，本次设置 `GPUI_FXC_PATH`）成功，耗时约 2m25s。部署前备份旧 build47 为 `D:\软件\stock-app\stock-app.before-gpui-20261218-135706.bak`；安装版 SHA-256 `DFE147B0FC4A22397E0D52927C04CA62FC266318FD18AC025D325764BE5B62E3`（与构建产物一致），`--help` 报 build56。部署后只读探针：主进程 PID 49504 运行，主窗/行情条正常启动；`--settings-ui` 子进程 PID 45592 窗口标题“设置 · A股行情监控”、`Responding=True`、可见且非置顶（rect=327,157,1379,883），主窗在设置窗可见期间 topmost=False，行情条保持 topmost=True；trace 记录 `settings_gpui: start`、`settings front: visible; main demoted`、`settings front: own window presented`。未通过系统鼠标实际点击 GPUI 控件（CUA 无系统鼠标权限窗口枚举），交互由编译、单测与只读窗口探针验证；主行情窗、任务栏行情条仍为 Slint 渲染，未整体切换。
- **回滚**：恢复 `stock-app/src/main.rs` 的 SettingsUi 路由到 `settings_slint::run()`，移除 `gpui_input`/`settings_gpui` 接入，删除或忽略 `third_party/gpui`，或直接恢复上述备份并重启。旧版界面与数据不受影响。

### 设置窗重做、层级与玻璃、闪窗修复（2026-12-18）

- **build37（0.1.0+build37.20261218-113006）**：重写 `stock-app/src/settings_slint.rs` 的设置界面，保留五页固定顺序（自选股→常规→外观→提醒→关于）、全部 12 个已接线控件、自动保存与删除撤销；采用 228px 侧栏、分组卡片、克制蓝强调、设置项搜索索引与外观页行情预览。`scripts/check_desktop_settings.py` 通过，`cargo fmt --all -- --check`、严格 clippy 与 108 项 stock-app 测试通过；安装版 SHA-256 `2F948A599D9996BFB4978637B429C802F572F495B7CEADE66D0B2ACAEE425171`。
- **build42（0.1.0+build42.20261218-121807）**：修复设置窗被主窗遮挡——纠正 `SETTINGS_TITLE` 为实际标题「设置 · A股行情监控」，窗口查找支持跨进程；设置窗可见时主窗退出置顶，关闭后恢复置顶；设置窗延迟呈前。设置窗加入 DWM Acrylic/圆角、半透明分层，并在 `stock-app/Cargo.toml` 启用 `slint/renderer-skia`。窗口探针确认设置窗为普通层级、透明与圆角属性生效；截图存 `out/设置窗轻雾-build42.png`（仅证明有绘制内容，未由助手目视评价柔和度）。安装版 SHA-256 `CB726D310A543DB49F2F852F249EA2D0FAB06371C94B2C8FB0DAB664A5ED3B1E`。
- **build47（0.1.0+build47.20261218-123845）**：`taskbar.rs::spawn_settings_ui` 为 `--settings-ui` 子进程加 `CREATE_NO_WINDOW`，去掉设置子进程启动时闪现的控制台黑框；设置窗去除 `WS_EX_APPWINDOW`、加 `WS_EX_TOOLWINDOW`，并在显示后由轻量看门狗周期维持，避免任务栏出现带底色的设置程序按钮。修复 `present_settings_window` 调度闭包的 clippy 告警。最终门禁：`cargo fmt --all -- --check`、`cargo clippy -p stock-app --all-targets -- -D warnings` 均通过，`cargo test -p stock-app` 108 通过、0 失败；安装版 SHA-256 `4172CFE395BE875AB09B7CECD631688ADA50833356C9A8328096B5DA4C96EC0E`，与构建产物一致；旧版备份 `D:\软件\stock-app\stock-app.before-settings-flash-fix-20261218-123927.bak`。
- **验证与边界**：部署后启动日志确认 `0.1.0+build47.20261218-123845` 与主窗/行情条启动。直接启动设置窗后的只读窗口检查：设置窗 `topmost=False`、`ex=0x190`（无 APPWINDOW、有 TOOLWINDOW），主窗临时 `topmost=False`；结束设置窗后主窗 `topmost=True`，行情条维持置顶。用户已反馈 build42 的「置顶可以了」。自动化环境无法通过系统鼠标点击托盘/菜单，控制台闪窗修复未由桌面工具实际点击复验；GPUI 迁移已按用户要求开始评估，尚未替换当前 UI。
- **回滚**：恢复 `stock-app/src/settings_slint.rs`、`stock-app/src/taskbar.rs`、`stock-app/src/win32.rs`、`stock-app/src/app.rs` 与 `stock-app/Cargo.toml` 到相应版本并删除本节；或恢复上述备份并重启。

### 设置界面对照与右键菜单统一（2026-12-17）

- 重做 `ui/行情条轻雾字体对照.html`：按真实 Slint 设置窗结构借用 WinShun 导航分组，保留原有暗色与克制蓝色强调，保留字体、字号、不透明度调节，并展示行情数字与右键菜单层级。
- `stock-app/src/main_window_slint.rs` 将主窗菜单统一为 168px 宽、28px 行高、深色底与悬停态，简化菜单文字并去掉装饰 emoji；`stock-app/src/taskbar.rs` 将托盘/行情条菜单行高同步为 28px。
- 验证：`cargo fmt --all -- --check` 与 `cargo build -p stock-app --release` 通过；部署版本 `0.1.0+build31.20261217-161338`，安装版 SHA-256 `FA5B10A9F98FD1B448CE5411427B9B2729598612CF8076630C2DFA180FCD110E`。未做桌面菜单截图核验。影响主窗、托盘与任务栏右键菜单；回滚上述源码与预览文件并删除本节。

### 主窗口恢复与置顶（2026-12-16）

- 修复主窗口未置顶和托盘单击未可靠激活：定时重申主窗置顶；恢复请求通过 Win32 还原、显示并激活主窗。
- 涉及 stock-app/src/taskbar.rs、stock-app/src/main_window_slint.rs。验证：格式检查、应用测试、发布构建及安装程序启动。回滚方式：恢复这两处代码并删除本节。

### 桌面行情可靠性（2026-12-16）

- 修复首次保存、读取异常恢复和提醒参数热更新。断网按自选股顺序保留旧价并标记，缓存不参加提醒。
- 分开调度报价、统计、暗盘、导出和目录写库，拒绝旧自选列表迟到的请求。
- 增加桌面五页设置自动检查、断网恢复测试和长时间刷新模拟。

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
