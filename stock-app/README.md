# stock-app

`easyquotation-rs` 4-crate workspace 的**可执行程序 crate**（egui / eframe 桌面 GUI 原型
+ 无界面 CLI），把 `easyquotation`（取数）与 `stock-core`（业务计算 / 持久化）接成
可运行的股票监控程序。

> 本 crate **尚未发布到 crates.io，也未上线**；本仓库当前没有 `git remote`。
> 本文只描述本地源码与本地测试方式，**不表示可通过 crates.io 安装**。

## 职责

- GUI：真实行情表格、涨跌着色、定时刷新；设置窗口为 3 个页签（自选股管理 /
  显示设置 / 量化预警），采用草稿语义（取消回滚、保存才落盘）。第十四轮起为
  **「交易终端 · 单色仪表」**设计：中性灰阶 + 唯一琥珀强调色、顶栏 / 左侧导航 /
  细线分区的行式表单 / 固定底栏；「显示设置」提供**行情条实时预览**（按当前勾选
  即时查看列组合，涨红跌绿）；未启用能力默认折叠，界面不再摆 disabled 假按钮。
  **设置窗口是独立 OS 视口**（默认 860×620、最小 700×460、带系统标题栏
  与 ✕），不再画在 309×218 的主行情窗内；双击 GUI 启动不残留后台控制台窗口，
  而所有 CLI 动作仍保留 stdout。
- 配置：`AppConfig`（31 字段，含 `#[serde(default)]` 向后兼容）落盘到
  `%LOCALAPPDATA%\stock-app\config.json`。字号 / 透明度 / 刷新频率 /
  任务栏 6 项在「确定」后即时生效；字体族（实际字体由 `STOCK_APP_FONT` 指定）、
  开机启动、量化扫描 / 复盘 / 推送、收盘导出 **仍是仅配置位**，界面显式标注，
  详见 `../docs/DECISIONS_2026-11-11.md` §7 / §10。
- 无界面 CLI：一次性取数、暗盘统计、三套导出产物、推送 dry-run、量化预警扫描 / 对拍。
- 组装层：SQLite `StockStore` 接入、`WorkerMsg::Catalog` → UI 线程 upsert、
  拼音导入、交易日历注入。托盘 / 开机自启等实机能力仍只留配置位，尚未交付；
  任务栏行情条默认显示名称 / 价格 / 涨跌幅 / 暗盘资金（第九轮起
  `taskbar_quote_enabled` 默认 `true`；第十三轮起 `taskbar_show_dark_flow`
  默认 `true`，此前整列从未绘出）。暗盘数据来自东财，默认 600s 刷新、
  失败 60s 重试，取最近可用交易日；指数行无暗盘数据、当日数据未生成时
  显示 `--`。可在「设置 → 显示设置」调整各列开关。若同时运行 Python 版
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

## 与 Python 真源 `D:\code\stock` 的关系

- **单一真源**：Python 版 `stock_monitor` 的主界面、计算规则、数据库 schema 是本程序
  的验收基准；阶段 0 的接线与缺陷修复、阶段 2 的配置层对齐、阶段 3 / 4 的产物与信号
  序列都以 `D:\code\stock` 侧逐值对拍为准。
- 有意偏差与「新增能力、无可对拍基准」项登记在 `docs/endpoint-contract.md`；
  Python 侧完整 `pytest` 基线为 752 passed / 3 skipped / 13 deselected，未回退。
- 导出产物、量化 dry-run 的终点是确定性文本 / JSON：零 HTTP、零凭据、不写 Python 侧
  生产库、不启动后台常驻线程。
- 本 crate **只读引用** `D:\code\stock` 作为验收基准，不修改该目录下任何文件。

## 如何跑本 crate 的测试

在仓库根目录 `D:\code\easyquotation-rs` 执行：

```powershell
cargo test -p stock-app                         # 纯逻辑离线单测（配置 / 窗口 / 模型 / CLI 解析）
cargo check -p stock-app                       # 编译门禁（无需显示器）
cargo run -p stock-app -- --once               # 无界面取数冒烟
cargo run -p stock-app -- --quant-scan         # 确定性信号序列，零联网
cargo run -p stock-app                        # GUI 实机（需要桌面会话）
"D:\code\stock\.venv\Scripts\python.exe" scripts\parity_stage4_signals.py
```

> `cargo test -p stock-app` 只跑纯逻辑单测，不启动窗口；GUI 渲染、托盘、拼音库
> 端到端命中、收盘实盘触发等仍需实机观察，不计入本地离线门禁。
