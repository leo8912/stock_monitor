# A股行情监控（stock-app）

![版本](https://img.shields.io/badge/version-1.1.0-4CC2FF)
![平台](https://img.shields.io/badge/platform-Windows%2011-0078D4)
![技术栈](https://img.shields.io/badge/Rust%20%2B%20GPUI-desktop-orange)

轻量、绿色便携的 **Rust + GPUI** Windows A 股桌面行情监控工具：数据层移植自 [shidenggui/easyquotation](https://github.com/shidenggui/easyquotation)（MIT），业务与桌面应用迁自本仓库旧 Python 实现 `stock_monitor`（已只读归档至 [`_archive/2026-12-31-python-legacy/`](_archive/2026-12-31-python-legacy/)）。

## 效果图

| 主窗口（浮窗） | 任务栏贴靠行情条 |
|:---:|:---:|
| ![主窗口](docs/截图/主窗口.png) | ![任务栏行情条](docs/截图/任务栏行情条.png) |

### 设置窗（Win11 Fluent 深色风）

| 自选股管理（支持代码 / 名称 / 拼音） | 关于与在线更新 |
|:---:|:---:|
| ![设置-自选股](docs/截图/设置-自选股.png) | ![设置-关于与更新](docs/截图/设置-关于与更新.png) |

## 核心功能

- **双窗实时展示**：主窗口浮窗 + 任务栏贴靠行情条 + 系统托盘；顶部红绿宽度条实时显示市场涨跌广度。
- **单一 GPUI 桌面架构**：主窗、行情条、波浪/指标对比弹窗共用一个进程与事件循环；设置窗为独立进程（`--settings-ui`）；桌面入口采用 GUI 子系统，双击/开机启动不闪控制台。
- **六页设置窗**：`自选股 → 常规 → 外观 → 提醒 → 历史通知 → 关于`，除历史通知只读浏览外自动保存、立即生效；自选股支持拼音首字母/全拼搜索，删除 5 秒内可撤销，Esc 先清空搜索词再关闭窗口。
- **资金与分析工具**：暗盘资金与全市场明盘、盘中封单骤降/开板预警、波浪识别与指标对比弹窗、可选本机离线 AI 解读（封单提醒、波浪与指标页按需解读）。
- **休市智能闸门**：盘前、周末、节假日及午休/收盘 10 分钟后自动暂停行情轮询，开盘自动恢复；休市期间启动或修改自选仍会补取一次最新收盘数据并保持正常红绿着色。
- **历史通知双源合并**：封单预警、AI 解读与指标观察统一落盘（SQLite），在设置窗「历史通知」页按时间倒序合并展示最近 200 条。
- **检查更新与在线更新（v1.1.0）**：
  - 读取 `leo8912/stock_monitor` 的 GitHub Releases（`/releases?per_page=20`），自动跳过 draft、prerelease、缺 zip 资产及旧 Python 版 `stock_monitor_*` tag。
  - **多加速镜像自动切换**：按优先级内置 `gh-proxy.com`、`gh-proxy.org`、`ghfast.top`、`ghproxy.net` 与 GitHub 官方直连兜底，API 查询与资产下载失败时自动换源。
  - **断点续传与双重校验**：下载支持 HTTP `Range` 续传（共享半成品文件，256KB 推送进度）；完成后校验 `.zip.sha256` 并解压（防 zip-slip）核对包内 `version.json` 的语义版本。
  - **静默自替换重启**：复用 `stock-core::update_install` 生成 GBK 编码 BAT/VBS 安装脚本，完成等待退出 → 关闭旧实例 → 覆盖更新 → 自动重启。

## 下载与使用

1. 前往 [GitHub Releases](https://github.com/leo8912/stock_monitor/releases/latest) 下载 `stock-app-<版本>.zip`（可选下载 `.zip.sha256` 校验完整性）。
2. 解压到任意目录（例如 `D:\软件\stock-app\`），双击 `stock-app.exe` 即可运行。
3. 后续升级可在「设置 → 关于 → 检查更新」一键完成，或使用 `--check-update` 命令行检查。

> **便携数据目录**：运行数据存放在 exe 同目录 `data\` 下（`config.json`、`watchlist.json`、`holidays.json`、`stocks.db`、`indicator_lab.sqlite`、`notifications.sqlite`），诊断日志 `trace.log` / `crash.log` 位于 exe 旁。

## 命令行参数

```text
stock-app.exe                     # 启动桌面监控（仅 Windows）
stock-app.exe --settings-ui       # 打开独立 GPUI 设置窗
stock-app.exe --check-update      # 检查 GitHub Release 更新（退出码：0=最新 / 1=有新版 / 2=失败）
stock-app.exe --once              # 无界面取一次行情（联网）
stock-app.exe --stats             # 暗盘 3/5 日统计
stock-app.exe --push-dry-run      # 推送预览，不实发
stock-app.exe --trigger-export    # 手动触发全部导出任务
stock-app.exe --ai-test [代码]    # 用合成封单事件跑一次 AI 解读并打印结果
stock-app.exe --autostart         # 开机启动专用：直接收起到托盘
stock-app.exe --help              # 显示完整帮助
```

## 仓库结构

| 路径 | 说明 |
|---|---|
| `easyquotation` | 数据层：新浪 / 腾讯 A 股实时行情、港股、东财暗盘明盘、日/周/月/分钟 K 线 |
| `stock-core` | 业务纯函数与持久化：涨跌/封单/暗盘统计、交易日历、波浪、指标、AI 证据、更新安装脚本渲染、SQLite |
| `stock-app` | 唯一可执行程序：GPUI 桌面 GUI（仅 Windows）+ CLI + 在线更新器（`src/updater.rs`） |
| `pyeasyquotation` | PyO3 桥，drop-in 替换 Python 版 `easyquotation` |
| `scripts/` | 契约/设置/发布前静态门禁、打包脚本 `package_desktop.ps1`、对拍脚本 |
| `.github/workflows/` | 在线 CI（`ci.yml`）与 `v*` 标签自动发布（`release.yml`） |
| `_archive/2026-12-31-python-legacy/` | 旧 Python 项目只读归档（完整历史仍保留在 git log） |

## GitHub Actions 在线编译与发布

- **CI（`.github/workflows/ci.yml`）**：包含静态契约校验、UI 规范检查、`check_publish_ready.py`、stage 3/4/5 golden 对拍、Linux/Windows 测试矩阵，以及 `desktop-release-build` 任务（在 `windows-latest` 上自动定位 Windows SDK `fxc.exe` 并完成 `cargo build -p stock-app --release`）。
- **Release（`.github/workflows/release.yml`）**：推送 `v*` tag（如 `v1.1.0`）或手动触发 `workflow_dispatch` 时，执行 `scripts/package_desktop.ps1`（门禁 → 构建 → 打包 → 回读校验），上传 artifact 并发布 `stock-app-<版本>.zip` 与 `.zip.sha256` 到 GitHub Release（包内含 `version.json`）。

## 本地构建、测试与打包

环境要求：Windows 11 + Rust stable（`cargo` 默认位于 `%USERPROFILE%\.cargo\bin\cargo.exe`）+ Windows SDK（提供 `fxc.exe` 编译 GPUI 着色器）。

```powershell
# 质量门禁
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings
cargo test --workspace --exclude pyeasyquotation
python scripts/check_desktop_settings.py

# Release 构建（GPUI 需要 GPUI_FXC_PATH）
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo build -p stock-app --release

# 一键门禁 + release + dist 打包 + SHA-256 校验
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1
```

PyO3 桥与历史真源对拍脚本说明见 [`docs/pyo3-bridge.md`](docs/pyo3-bridge.md) 与 [`docs/endpoint-contract.md`](docs/endpoint-contract.md)（本机保留 `.venv` 供对拍脚本使用）。

## 数据来源

| 数据源 | 内容 |
|---|---|
| `Sina` | A 股实时与全市场快照（约 5600 只） |
| `Tencent` | A 股 / 指数实时备用 |
| `HkStockClient` | 港股实时 |
| `Eastmoney` | 暗盘资金、全市场明盘 |
| `KlineClient` | A 股日 / 周 / 月 K 线、新浪分钟 K 线 |

## 相关文档

- 文档总索引：[`docs/README.md`](docs/README.md)
- 更新日志：[`CHANGELOG.md`](CHANGELOG.md)
- 桌面验收与构建部署：[`docs/DESKTOP_ACCEPTANCE.md`](docs/DESKTOP_ACCEPTANCE.md)
- 架构现状与演进：[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- UI 规范（Win11 Fluent v3）：[`docs/UI_STYLE_SPEC.md`](docs/UI_STYLE_SPEC.md)
- 设置窗信息架构：[`docs/SETTINGS_IA_PROPOSAL.md`](docs/SETTINGS_IA_PROPOSAL.md)
- AI 解读说明：[`docs/AI_ASSIST.md`](docs/AI_ASSIST.md)
- 版本策略：[`docs/VERSIONING.md`](docs/VERSIONING.md)
