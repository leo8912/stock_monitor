# easyquotation-rs

Rust 版 A 股行情与桌面监控工具：数据层移植自 [shidenggui/easyquotation](https://github.com/shidenggui/easyquotation)（MIT），业务与桌面应用逐阶段迁自本地 Python 项目 `stock_monitor`。Python 真源只读，新功能只在本仓库。

## Crate

| crate | 定位 |
|---|---|
| `easyquotation` | 数据层：新浪 / 腾讯 A 股与港股实时行情、东财暗盘明盘、日/周/月/分钟 K 线 |
| `stock-core` | 业务纯函数与持久化：涨跌 / 封单 / 暗盘统计、交易日历、提示、波浪、量化与导出、SQLite（schema 与 Python 版一致） |
| `stock-app` | 唯一可执行程序：**单一 GPUI 桌面 GUI（仅 Windows）+ CLI**（取数、统计、推送预览、导出触发、设置窗） |
| `pyeasyquotation` | PyO3 桥，drop-in 替换 Python 版 `easyquotation`（单独构建与验证） |

## 桌面应用现状（2026-12-22 build158）

- **主窗 + 任务栏行情条 + 设置窗 + 波浪 / 指标对比**全部为 GPUI；主窗、行情条、弹窗共用一个进程与事件循环，设置窗独立进程 `--settings-ui`。Slint / egui 依赖和回退代码均已移除，桌面 GUI 仅支持 Windows；桌面入口为 GUI 子系统，双击/开机启动不闪控制台，CLI 输出仍保留给终端和管道。
- 设置窗六页：**自选股 → 常规 → 外观 → 提醒 → 历史通知 → 关于**；自动保存、立即生效，历史通知只读最近 200 条指标日记。
- **UI 与业务显式分层**：窗口发 `UiCommand`、执行业务返回的 `UiEffect`；业务经 `UiFrame` 给画面；后台经 `WorkerInbox` 交付（行情 / 广度 / 暗盘最新值合并，封单提醒独立逐条队列，封单评估在 worker）。
- **休市 10 分钟后暂停行情轮询**：午休 11:30 后或收盘 15:00 后约 10 分钟暂停；盘前、周末、节假日不轮询，开盘 / 13:00 自动恢复。托盘、配置热重载、导出调度不受影响。
- **边界修正**：主窗菜单绑定打开时的股票代码，翻页或改序后仍打开原股票；封单提醒逐条按当前自选过滤，不再整批误丢；历史通知移到后台读取并缓存，刷新保留旧列表、错误态不再显示空库提示；暗盘/广度冷却每秒重看休市闸门；菜单被系统关窗也会释放状态。
- **主题与交付**：颜色、统一界面字体与输入占位色集中在 `gpui_theme.rs`，各窗口按语义令牌引用；`scripts/package_desktop.ps1` 一条命令依次跑门禁、release、独立包与校验（`dist/stock-app-<版本>/` 与 `.zip`，不含用户数据，不自动部署）。
- **质量门禁**：fmt / clippy / workspace 单测全绿（2026-12-22 build158：484 通过 / 0 失败 / 8 联网忽略，其中 stock-app 137）；桌面设置守卫扫 `settings_gpui.rs`，六页 / 13 个开关或步进键。
- **验证边界**：单测不启动窗口；build158 已 release 部署、截图核对主窗并核对 exe 哈希 / `trace.log` / 无控制台探针，但**未完成真实鼠标交互验收**（弹窗 / 设置逐页 / 休市实时）。旧 `out/` 交付脚本、旧发布包与截图已归档，不作现行依据。

详见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)、[`docs/UI_STACK.md`](docs/UI_STACK.md)、[`docs/DESKTOP_ACCEPTANCE.md`](docs/DESKTOP_ACCEPTANCE.md)、[`docs/SETTINGS_IA_PROPOSAL.md`](docs/SETTINGS_IA_PROPOSAL.md) §0。

## 构建与运行

Windows 11；cargo 在 `%USERPROFILE%\.cargo\bin\cargo.exe`（可能不在 PATH）。release 需把 `GPUI_FXC_PATH` 指向 Windows SDK `fxc.exe`。

```powershell
cargo test --workspace --exclude pyeasyquotation
cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings
python scripts/check_desktop_settings.py
cargo run -p stock-app                         # 打开桌面应用（仅 Windows）
cargo run -p stock-app -- --once               # 无界面取一次行情（联网）
cargo run -p stock-app -- --stats              # 暗盘 3/5 日统计
cargo run -p stock-app -- --push-dry-run       # 推送预览，不实发
cargo run -p stock-app -- --trigger-export     # 手动触发收盘导出
cargo run -p stock-app -- --settings-ui        # 独立设置窗（仅 Windows）
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1  # 门禁 + release + dist 包
```

更完整的门禁、部署、版本号与验收见 [`docs/DESKTOP_ACCEPTANCE.md`](docs/DESKTOP_ACCEPTANCE.md) 与 [`docs/BUILD_AND_TEST_GUIDE.md`](docs/BUILD_AND_TEST_GUIDE.md)。

## 数据层与配置

| 源 | 内容 |
|---|---|
| `Sina` | A 股实时与全市场快照（约 5600 只） |
| `Tencent` | A 股 / 指数实时备用 |
| `HkStockClient` | 港股实时 |
| `Eastmoney` | 暗盘资金、全市场明盘 |
| `KlineClient` | A 股日 / 周 / 月 K 线、新浪分钟 K 线 |

绿色版桌面运行数据在 exe 同目录 `data\`：`config.json`、`watchlist.json`、`holidays.json`、`stocks.db`、`indicator_lab.sqlite`；诊断日志 `trace.log` / `crash.log` 在 exe 旁。启动时会把旧版 `%LOCALAPPDATA%\stock-app` 的缺失文件一次性迁入。设置窗写 `config.json`（原子写），主进程约 1 秒热重载；主窗 / 行情条的具体配置项以 [`docs/SETTINGS_IA_PROPOSAL.md`](docs/SETTINGS_IA_PROPOSAL.md) §0 为准。

## Python 桥与对拍

- 桥：`powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1`；静态契约 `python scripts/check_contract.py`；联网对拍用 `D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py`。详见 [`docs/pyo3-bridge.md`](docs/pyo3-bridge.md)。
- 业务与 Python 真源对拍：`scripts/parity*.py`（需要 `D:\code\stock\.venv`）；数据契约见 [`docs/endpoint-contract.md`](docs/endpoint-contract.md)。桥与联网对拍不在 workspace 离线单测里，本轮未重跑。

## 仍需推进

1. 提交 GPUI 迁移、本地 fork 与后续改造到 git，保证新克隆 / CI 可复现。
2. 补真实桌面交互验收：主窗菜单打开波浪 / 对比、设置六页逐页点击、休市实际暂停与恢复。
3. 视需要更新仍在用 `out/` 路径的网页设计稿引用与旧界面截图；其余中低优先级项（配置拆分、大文件整理、indicator scan 休市仍每 600 秒扫描等）见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) §8。

文档索引见 [`docs/README.md`](docs/README.md)。历史归档在 `_archive/`，只作参考。
