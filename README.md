# easyquotation-rs

[shidenggui/easyquotation](https://github.com/shidenggui/easyquotation)（MIT）的
**Rust 移植版**：免登录抓取 A 股（新浪/腾讯通道）、港股、集思录、腾讯日 K 线等
免费行情数据。

## 背景

[stock_monitor](https://github.com/)（A 股实时行情监控桌面工具）正在从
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

```toml
[dependencies]
easyquotation = "0.1"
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
| `stock-app` | **GUI 复刻**（egui/eframe）：按 stock_monitor 主界面 1:1 还原 |

![stock-app](docs/stock-app-screenshot.png)

```sh
cargo run -p stock-app              # 打开窗口
cargo run -p stock-app -- --once    # 无界面取一次数据，命令行打印（验证数据链路）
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
use stock_core::{price_info, seal_info, StockStore, SealInputs};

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

## Python 桥（pyeasyquotation）

把本 crate 暴露成 **drop-in 可替换 Python 版 easyquotation** 的扩展模块，
用于把 stock_monitor 的数据底座切到 Rust（业务代码几乎零改动）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1
& D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py   # 兼容性
& D:\code\stock\.venv\Scripts\python.exe scripts\bench_bridge.py    # 性能
```

```python
import pyeasyquotation as easyquotation   # 换这一行即可
rows = easyquotation.use("sina").stocks(["600000"], prefix=True)
```

返回字典的键名/单位/类型与 Python 版完全一致（含腾讯中文键、`datetime` 对象、
港股驼峰键）。详见 [docs/pyo3-bridge.md](docs/pyo3-bridge.md)。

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
& D:\code\stock\.venv\Scripts\python.exe scripts\parity_calc.py

# 数据库：Rust 只读打开 stock_monitor 的生产 stocks.db，逐字段比对
& D:\code\stock\.venv\Scripts\python.exe scripts\parity_db.py
```


两套对拍脚本，**建议优先用离线版**（无时间差干扰）：

```sh
# 1) 确定性对拍：同一份原始响应，两个解析器逐字段比对（容差 1e-9）
D:\code\stock\.venv\Scripts\python.exe scripts\capture_raw.py
D:\code\stock\.venv\Scripts\python.exe scripts\parity_offline.py --source sina
D:\code\stock\.venv\Scripts\python.exe scripts\parity_offline.py --source tencent
D:\code\stock\.venv\Scripts\python.exe scripts\parity_offline.py --source hk

# 2) 在线对拍：Rust 先导出 JSONL，再让 Python 现抓同标的比对（有行情跳动误差）
cargo run --release --example dump -- --source sina --codes 600000,000559 > out/sina.jsonl
D:\code\stock\.venv\Scripts\python.exe scripts\parity.py --source sina \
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
   Rust 版核心字段失败仅跳过该记录，可选字段（PE/市值/量比等）置 `None`。
2. **名称空格保留**：新浪源 Python 版对聚合文本整体去空格（名称里的空格被吃掉）；
   Rust 版仅名称字段去空格。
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
- [ ] stock_monitor 切换数据底座并实盘观察
- [ ] 数据持久化（SQLite）与业务计算层迁到 Rust
- [ ] 港股代码表（HKEX xlsx，stock 项目用于新股/退市同步）
- [ ] crates.io 发布

## 许可

MIT。原始 Python 实现归功于 shidenggui，版权声明见 [LICENSE](LICENSE)。
内置股票代码表副本自 easyquotation。
