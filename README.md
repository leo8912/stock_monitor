# easyquotation-rs

[shidenggui/easyquotation](https://github.com/shidenggui/easyquotation)（MIT）的
**Rust 移植版**：免登录抓取 A 股（新浪/腾讯通道）、港股、集思录、腾讯日 K 线等
免费行情数据。

## 背景

本地 Python 项目 `stock_monitor`（未开源；A 股实时行情监控桌面工具）正在从
Python/PyQt6 分阶段迁移到 Rust——数据层先行。把 easyquotation 原样移植
（字段语义、批量策略一致），可以做逐项对拍，替换 Python 数据底座后
整个程序不再需要内置 Python 运行时。

## 当前能力

| 源 | 内容 | 对应 Python 类 |
|---|---|---|
| `Sina` / `use_source("sina")` | A 股实时行情 + 全市场快照（约 5600 只，800/批并发） | `sina.Sina` |
| `Tencent` / `use_source("tencent")` / `use_source("qq")` | A 股/指数实时备用（60/批） | `tencent.Tencent` |
| `HkStockClient` / `use_source("hkquote")` | 港股实时行情 | `hkquote.HKQuote` |
| `DayKline` | 港股日 K 线（前复权） | `daykline.DayKline` |
| `Jsl` | 集思录 ETF/QDII/可转债 | `jsl.Jsl` |
| `Boc` | 中行美元汇率 | `boc.Boc` |
| `Eastmoney`（扩展源，非 easyquotation 原生能力） | 东财暗盘资金（分页全量 / 代码→净流入索引） | `services/dark_trade` |
| `Eastmoney::market_quotes`（扩展源） | 东财全市场明盘行情（沪+深 5400+ 只） | `services/dark_trade_exporter` |
| `KlineClient`（扩展源） | A 股日/周/月 K 线（前/后复权）+ 新浪分钟 K 线 | `core/data/market_data_adapter` |

跨源统一模型见 [`model::Quote`](easyquotation/src/model.rs)。

## 快速开始

本仓库**尚未发布到 crates.io**；workspace 内以本地 `path` 依赖引用（发布前需补 `version`）：

```toml
[dependencies]
easyquotation = { path = "../easyquotation" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use easyquotation::{use_source, Sina};

#[tokio::main]
async fn main() -> easyquotation::Result<()> {
    // 指定代码实时行情
    let rows = Sina::new()?.real(&["600000", "600519"], false).await?;
    println!("{:?}", rows["600000"]);

    // 全市场快照（约 5600 只）
    let qt = use_source("sina")?;
    let snapshot = qt.market_snapshot(false).await?;
    println!("全市场 {} 只", snapshot.len());
    Ok(())
}
```

## workspace 结构

| crate | 定位 |
|---|---|
| `easyquotation` | 数据源：sina / tencent / hkquote / daykline / jsl / boc + 东财、A股K线扩展源 |
| `pyeasyquotation` | PyO3 桥：drop-in 替换 Python 版 easyquotation |
| `stock-core` | 业务层：涨跌颜色/封单/大单/暗盘统计 + SQLite 持久化（schema 与 Python 版一致） |
| `stock-app` | **可运行的 GUI 原型**（egui/eframe）：主窗口逐项对齐 + 任务栏行情条；系统托盘（托盘菜单 + Ctrl+Shift+S 热键）已实装；开机自启仍为配置位，窗口位置恢复等尚未交付 |

![stock-app](docs/stock-app-screenshot.png)

```sh
cargo run -p stock-app              # 打开窗口
cargo run -p stock-app -- --once    # 无界面取一次数据，命令行打印（验证数据链路）
cargo run -p stock-app -- --stats   # 暗盘 3/5 日统计（无界面，消费 compute_dark_trade_stats）
```

与 PyQt 主窗口的对齐参数（实测自 `scripts/dev/measure_main_window.py`）：

| 项 | 值 |
|---|---|
| 窗口 | 无边框 + 置顶 + 半透明，宽 = 各列之和 + 5 |
| 背景 | `#1e1e1e`，alpha = 128 + 127 × 透明度/100 |
| 顶部状态条 | 3px，红(上涨)-灰(平盘)-绿(下跌) 按家数比例渐变 |
| 行高 / 字体 | 30px / 13px 微软雅黑 Bold |
| 列宽 | 名称 90、价格 66、涨跌幅 70、(封单 70)、暗盘 78 |
| 暗盘列 | `+2.0亿 / -6014万 / --`，按连续流入(出)天数换色 |
| 封板行 | 涨停底色 `#ffecec`，跌停 `#e8f5e9` |

```rust
use stock_core::{price_info, seal_info, SealInputs};

let row = price_info(Some(11.0), Some(10.0)).unwrap();
assert_eq!(row.change, "+10.00%");
assert_eq!(row.color, stock_core::calc::colors::UP_LIMIT);

let (vol, kind) = seal_info(&SealInputs {
    now: 11.0, high: 11.0, low: 10.0, bid1: 11.0, ask1: 0.0,
    bid1_volume: 250_000.0, ask1_volume: 0.0,
});
assert_eq!((vol.as_str(), kind.map(|k| k.as_str())), ("2k", Some("up")));
```

`stock-core` 的 SQLite 表结构与 stock_monitor 的 `stocks.db` **逐字一致**
（含 `quant_alerts_log` / `wave_predictions`），可直接打开已有库文件。

## 配置与本地股票库（stock-app）

首次运行会在 `%LOCALAPPDATA%\stock-app\` 下创建：

| 文件 | 内容 |
|---|---|
| `config.json` | `transparency` / `refresh_secs`(1-60) / `breadth_secs` / `dark_secs`。缺字段或文件损坏时回退默认值 |
| `watchlist.json` | 自选股列表（兼容旧版路径） |
| `stocks.db` | 股票目录库，schema 与 stock_monitor 的 `stocks.db` 一致；由全市场快照自动填充，供设置窗口按代码/名称搜索 |

设置窗口（主界面右键菜单 / 「设置…」）是**独立 OS 视口**（860×620，最小 700×460）。
第十八轮起采用**「苹果玻璃」拟态**：深蓝灰三层递进 + 系统蓝 `#0A84FF` 强调 +
圆角半透明卡片 + 1px 冷光描边；系统标题栏由 DWM 深色模式跟随，红绿只给行情数值。
页签按用户任务组织为「行情条 / 自选股 / 外观」（默认行情条），与设计真源
`ui/settings.spec.js` schema 3 一致：

- **行情条**：显示列开关（实心蓝底表示开启）、每页显示 / 切换间隔、两行实时预览；
- **自选股**：单一查询入口（代码 / 名称 / 拼音），列表带名称与市场徽标，
  支持上移下移、移除撤销、独立限高滚动；
- **外观**：字号 / 不透明度 / 刷新间隔，主题与高级偏好默认折叠，关于区为简短状态行。

量化 / 导出 / 推送参数只保留在 `config.json`，界面不提供无效开关，也不写免责长句。
底部只有「取消 / 保存设置」；所有编辑先写草稿（`SettingsDraft`），点「保存设置」
才校验 → 落盘 → 下发；「取消」或右上角 ✕ 一律回滚，不写 `config.json`、
不提交自选股。交互式设计稿见 `ui/preview.html`，架构与迁移步骤见
`docs/UI_ARCHITECTURE.md`，玻璃风能力边界见 `docs/GLASS_UI.md`。

- **即时生效**：字号、透明度、刷新频率、任务栏 6 项、自选股。
- **仅配置位 / 能力顺延**（界面已显式标注）：字体族（仅记录偏好，实际字体由
  `STOCK_APP_FONT` 指定、重启生效）、开机启动（不写启动项 / 注册表）、
  量化扫描 / 定时复盘 / 真实推送、收盘导出。企微凭据不提供输入控件、不落盘；
  第十四轮起界面不再提供 disabled 假按钮，顺延能力只作只读摘要、点击零联网。详见
  `docs/DECISIONS_2026-11-11.md` §6 / §7。
- **首次使用提示**：设置窗口是**独立 OS 窗口**（右键主行情窗 →「设置…」打开，默认
  860×620、可缩放，第十四轮起为「交易终端 · 单色仪表」的顶栏 / 左侧导航 /
  行式表单 / 固定底栏布局，带行情条实时预览），不与
  309×218 的行情小窗共用布局；双击启动 GUI 不再残留后台命令行窗口，而
  `--help` / `--quant-*` 等 CLI 动作仍照常输出到控制台；设
  `STOCK_APP_OPEN_SETTINGS=1` 可在启动时直接打开设置页（便于快速调整或截图验收）。
  `taskbar_quote_enabled` 第九轮起默认 `true`，`taskbar_show_dark_flow` 第十三轮起
  默认 `true`，任务栏行情条开箱即显示名称 / 价格 / 涨跌幅 / 暗盘资金；取消勾选
  「显示行情数字」可只显示名称。暗盘取最近可用交易日数据，指数行或当日数据
  未生成时显示 `--`。若同时运行 Python 版
  `stock_monitor`，两条行情条会贴在任务栏同一位置而重叠，可用
  `STOCK_APP_TASKBAR=0` 关闭 Rust 这一条。字体文件缺省依次尝试
  `msyhbd.ttc` / `simhei.ttf` / `Deng.ttf`，可用 `STOCK_APP_FONT` 环境变量覆盖
  （重启生效）。

拼音 / 首字母搜索由启动期只读导入的 `stocks_base.db` 拼音表填充（`apply_pinyin`）。
按 `AppConfig::resolve_pinyin_db_path()` 的候选链查找：
**exe 同目录 `resources/stocks_base.db`（随分发目录自包含）** → exe 同目录 →
`%LOCALAPPDATA%\stock-app\` → 旧开发机路径（仅兼容兜底）；
也可用 `config.json` 的 `pinyin_db_path` 显式覆盖。库缺失时静默降级为空 Map
（仅拼音搜索不可用，代码 / 名称搜索不受影响），不创建文件、不阻断主界面。
`out/release.bat` 会把它一并放进 `resources/` 并记录 SHA-256。

数据层接线关系：全市场快照 → `WorkerMsg::Catalog` → UI 线程 `StockStore::upsert_stocks`；
暗盘连续天数由 `stock_core::consecutive_flow_index` 统一计算，
3/5 日汇总由 `compute_dark_trade_stats` 提供（CLI `--stats`）。

### 主界面收起与窗口层级

| 操作 | 结果 | 如何恢复 |
|---|---|---|
| 双击主行情窗 / 右键「收起主界面」 | 最小化到任务栏，窗口从屏幕消失，后台照常刷新 | 点击任务栏按钮 |
| 右键任务栏行情条 →「显示主界面」 | 取消最小化并聚焦 | 辅助入口 |
| 右键主行情窗 →「设置…」 | 打开独立设置窗口 | ✕ / 取消 / 保存设置 |

这里用 `ViewportCommand::Minimized(true)` 而不是 `Visible(false)` 真隐藏，
是实机验证后的决定：ROOT 视口隐藏后 egui 子视口的右键菜单不再可靠弹出，
若把唯一恢复入口挂在这个菜单上，等于把界面藏死。最小化后系统任务栏按钮
是 100% 可靠的恢复入口，行情条菜单只是辅助；`app.rs::restore_steps` 用
离线单测锁定「先取消最小化、再聚焦」的顺序（`Focus` 对最小化窗口无效）。

设置窗口是**普通层级、不再置顶**：切到别的程序时会被正常遮住。由于主行情窗
始终是 `always_on_top`，打开设置期间会把主窗临时降为 `Normal`（否则
309×218 的置顶浮窗会盖住设置窗），关闭后恢复；z 序切换只在状态变化时
下发一次，不每帧刷窗口。

## Python 桥（pyeasyquotation）

把本 crate 暴露成 **drop-in 可替换 Python 版 easyquotation** 的扩展模块，
用于把 stock_monitor 的数据底座切到 Rust（业务代码几乎零改动）：

```powershell
py -3.11 scripts/check_contract.py                                # 静态键名契约门禁（不联网/不编译；无 py 时改用 python）
powershell -ExecutionPolicy Bypass -File scripts/build_bridge.ps1
py -3.11 scripts/verify_bridge.py                                 # 兼容性（需已装 Python 版 easyquotation）
py -3.11 scripts/bench_bridge.py                                  # 性能
```

在 stock_monitor 里切换（**默认仍走纯 Python，行为零变化**）：

```powershell
$env:PYTHONPATH = "$PWD/python"          # 本仓库根目录；无 py 启动器时把下面 py -3.11 改成 python
$env:STOCK_QUOTATION_BACKEND = "rust"   # 严格模式：桥不可用直接报错，避免假验证
cd <stock_monitor 本地根目录>            # Python 版 stock_monitor 未开源，按你的本地路径填写
py -3.11 -m stock_monitor.main
```

删掉环境变量重启即回退。实现见 `stock_monitor/quotation_backend.py`：在入口把
`sys.modules["easyquotation"]` 整体指向桥，业务代码 5 处 `import easyquotation` 一行不改，
也不会破坏现有 pytest 的 mock 手法。

返回字典的键名/单位/类型与 Python 版完全一致（含腾讯中文键、`datetime` 对象、
港股驼峰键），并补齐了 `stock_list` 分批代码表（`stock_monitor` 两处直接依赖）。
详见 [docs/pyo3-bridge.md](docs/pyo3-bridge.md)。

## 开发

```sh
cargo test              # 离线解析测试（不访问网络）
cargo clippy --all-targets -- -D warnings
cargo test -- --ignored # 联网冒烟（需可达新浪/腾讯通道）
```

## 与 Python 版对拍

业务计算与持久化另有两套对拍（直接调用 stock_monitor 的真实实现，而非另抄一遍）：

```powershell
# 业务计算：228 组行计算 + 13 组代码清理 + 3 组交易日历
py -3.11 scripts/parity_calc.py

# 数据库：Rust 只读打开 stock_monitor 的生产 stocks.db，逐字段比对
py -3.11 scripts/parity_db.py
```


两套对拍脚本，**建议优先用离线版**（无时间差干扰）：

```sh
# 1) 确定性对拍：同一份原始响应，两个解析器逐字段比对（容差 1e-9）
py -3.11 scripts/capture_raw.py
py -3.11 scripts/parity_offline.py --source sina
py -3.11 scripts/parity_offline.py --source tencent
py -3.11 scripts/parity_offline.py --source hk

# 2) 在线对拍：Rust 先导出 JSONL，再让 Python 现抓同标的比对（有行情跳动误差）
cargo run --release --example dump -- --source sina --codes 600000,000559 > out/sina.jsonl
py -3.11 scripts/parity.py --source sina \
  --codes 600000,000559 --rust out/sina.jsonl
```

实测结果（2026-10-29，盘中）：

| 源 | 标的 | 结果 |
|---|---|---|
| sina | 600000 浦发银行、000559 万向钱潮、600879 航天电子、sh000001 上证指数 | 4/4 严格一致 |
| tencent | 同上（含指数，87 字段响应） | 4/4 严格一致 |
| hkquote | 01810 小米集团-W、00700 腾讯控股 | 2/2 严格一致 |

> 注意：PowerShell 传参时 `000559` 会被折成 `559`，务必加引号
> （`--codes "600000,000559"`）。

## 兼容性与有意偏差

以 Python 版为真源逐文件还原，但以下差异为**有意为之、已在
[docs/endpoint-contract.md](docs/endpoint-contract.md) 记案**：

1. **字段解析更健壮**：腾讯/港股源里 Python `float()` 失败会中断整批调用；
   Rust 版核心字段失败仅跳过该记录。只有 Python 真源 `_safe_float` /
   `_safe_acquire_float` 对应的 9 个字段才允许 `None`；`high_2`/`low_2`/
   `振幅`/`PB`/涨跌停价是真源的**无条件 `float()`**，Rust 侧必须是 `f64`
   （2026-11-05 修正，此前误建模为 `Option<f64>` 会让桥产出 Python `None`）。
2. **空格处理**：新浪源 Python 版对聚合文本整体去空格；Rust 版名称字段同样
   去空格（名称结果一致），差异仅在于非名称字段保留空格。
3. **方法面收窄**：港股 `market_snapshot()`（Python 版对港股本就无效的调用）
   不再提供，主路径为 `real(codes)`。
4. **统一模型**：新增 `model::Quote` 统一模型与跨源 `From` 转换（增值部分），
   各源原生结构亦保留。

## Roadmap

- [x] 核心 crate：sina / tencent / hkquote / daykline / jsl / boc
- [x] 离线解析测试 + 联网冒烟
- [x] 与 Python 版离线/在线对拍脚本
- [x] 扩展到扩展源：东财暗盘资金 + 东财全市场明盘 + A 股日/周/月/分钟 K 线
- [x] `pyeasyquotation`（PyO3 桥）：可 drop-in 替换 Python 版 easyquotation
- [x] 数据持久化（SQLite）与业务计算层迁到 Rust（`stock-core`）
- [x] 业务层接线：`StockStore` / `compute_dark_trade_stats` / 暗盘连续天数接入 `stock-app`
- [x] 键名契约：`dump_py_keys.py` 改 AST 导出 + `check_contract.py` 静态门禁 + CI job
- [x] 桥契约修正：港股 `prefix` 语义、腾讯 4 个恒 float 字段、`stock_list` 分批代码表
- [x] stock_monitor 单点可回退数据底座开关（默认纯 Python，业务代码零改动）
- [ ] **阶段 1 实跑验收**：`verify_bridge.py` / 4 套对拍 / 盘中 1~2 日观察（需本地执行）
- [x] `stock-app` 系统托盘：托盘菜单 + Ctrl+Shift+S 全局热键（第二十四轮）
- [ ] `stock-app` 桌面最小集剩余项：开机自启 / 窗口位置记忆 / 开闭市策略（拼音搜索已接线）
- [ ] 量化预警最小闭环（K 线指标 + 推送防抖）
- [ ] 港股代码表（HKEX xlsx，stock 项目用于新股/退市同步）
- [ ] crates.io 发布

## 许可

MIT。原始 Python 实现归功于 shidenggui，版权声明见 [LICENSE](LICENSE)。
内置股票代码表副本自 easyquotation。
