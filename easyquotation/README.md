# easyquotation

`easyquotation-rs` 4-crate workspace 的**数据层 crate**：免登录抓取 A 股（新浪 / 腾讯）、
港股、集思录、中行、东财暗盘 / 明盘、腾讯日 K 与分钟 K 线等免费行情数据。

> 本 crate **尚未发布到 crates.io，也未上线**；本仓库当前没有 `git remote`。
> 本文只描述本地源码与本地测试方式，**不表示可通过 crates.io 安装**。

## 职责

- 把 Python 版 `easyquotation` 的取数能力移植到 Rust：字段语义、批量策略、端点行为
  与 Python 版保持一致，便于逐项对拍替换。
- 统一数据模型（`Quote` / `SinaQuote` / `TencentQuote` / `HkQuote` / `KlineBar`），
  对外暴露 `use_source()` 统一入口与 `Quotation` trait（对应 Python 版
  `easyquotation.use("sina")`）。
- 不负责业务计算与持久化：那部分在 `stock-core`；Python 绑定在 `pyeasyquotation`；
  GUI / CLI 在 `stock-app`。

## 公开 API 概览

| 入口 | 说明 |
|---|---|
| `use_source` / `SourceKind` / `Quotation` | 统一数据源入口与 trait（`real` / `market_snapshot` 等） |
| `Sina` / `Tencent` / `HkStockClient` | 三个原味行情客户端（含新浪五档、腾讯中文键、港股驼峰键） |
| `Jsl` / `Boc` / `DayKline` / `KlineClient` / `Adjust` / `Period` | 集思录、中行、日 K、通用 K 线 |
| `Eastmoney` / `DarkTradeRecord` / `MarketQuote` | 东财暗盘资金与全市场明盘 |
| `model::{Quote, SinaQuote, TencentQuote, HkQuote, KlineBar, Source}` | 统一 / 原味数据模型 |
| `helpers::{load_stock_codes, fetch_stock_codes_remote, get_stock_type}` | 股票代码表与代码类型判定 |
| `http::{Http, CharsetHint}` / `error::{Error, Result}` | HTTP 与统一错误类型 |

公开的 `pub mod`：`base`、`boc`、`daykline`、`eastmoney`、`error`、`helpers`、
`hkquote`、`http`、`jsl`、`kline`、`model`、`quotation`、`sina`、`tencent`。

## 与 Python 真源 `D:\code\stock` 的关系

- **单一真源**：Python 版行为（上游 `shidenggui/easyquotation`，本地工程位于
  `D:\code\stock` 的 `stock_monitor` 数据层）是本 crate 的验收基准。
- 键名 / 单位 / 类型 / 批量策略逐项对齐；有意偏差（脏数据解析更健壮、名称空格处理、
  港股 `market_snapshot()` 方法面收窄等）与对拍证据登记在
  `docs/endpoint-contract.md`。
- 静态键名契约由 `scripts/check_contract.py` 比对 `py_keys.txt`（从 Python 真源 AST
  导出）与 `pyeasyquotation/src/lib.rs` 的 `set_item` 字面量；离线 / 在线逐字段对拍见
  `scripts/parity_offline.py`、`scripts/parity.py` 等。
- 本 crate **只读引用** `D:\code\stock` 作为验收基准，不修改该目录下任何文件。

## 如何跑本 crate 的测试

在仓库根目录 `D:\code\easyquotation-rs` 执行：

```powershell
cargo test -p easyquotation                                    # 离线解析单测（不联网）
cargo test -p easyquotation --test parsing                     # 解析集成测试
cargo test -p easyquotation --test live_smoke -- --ignored     # 联网冒烟（需可达新浪/腾讯）
"D:\code\stock\.venv\Scripts\python.exe" scripts\check_contract.py   # 静态键名契约门禁
```

> 跑整个 workspace 测试时请排除 `pyeasyquotation`：它是 PyO3 `extension-module`
> cdylib，Windows 下生成 test harness 会 LNK2019，即
> `cargo test --workspace --exclude pyeasyquotation`。
