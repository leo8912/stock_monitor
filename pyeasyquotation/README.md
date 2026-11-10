# pyeasyquotation

`easyquotation-rs` 4-crate workspace 的 **PyO3 Python 绑定 crate**：把
`easyquotation` 编译成 `cdylib` 扩展模块，作为 Python 版 `easyquotation` 的
drop-in 替换件。

> 本 crate **尚未发布到 crates.io，也未上线**；本仓库当前没有 `git remote`。
> 本文只描述本地源码与本地测试方式，**不表示可通过 crates.io 安装**。

## 职责

- 暴露一个名为 `pyeasyquotation` 的 Python 扩展模块，键名 / 单位 / 类型 / 方法语义
  与 Python 版 `easyquotation` 一致（含腾讯中文键、`datetime` 对象、港股驼峰键）。
- 在内部用 `tokio` 运行时 `block_on` 承载 Rust 异步取数，Python 侧保持同步调用。
- 通过 `python/` 下的 shim 与 `stock_monitor/quotation_backend.py::activate()`
  整体替换 `sys.modules["easyquotation"]`；**默认仍走纯 Python，行为零变化**，
  删除环境变量即回退。
- 附带少量 Python 侧没有对应物的扩展能力（东财暗盘 / 明盘、K 线、内置代码表）。

## 公开 API 概览

本 crate 的「公开 API」是 **Python 模块级接口**（`Cargo.toml` 声明
`crate-type = ["cdylib"]`，不产生 Rust 侧可链接的 rlib）：

| Python 接口 | 说明 |
|---|---|
| `use(source)` | 对应 `easyquotation.use(...)`，返回 `Quotation` 对象 |
| `Quotation` 类 | `real` / `market_snapshot` / `stock_list` 等取数方法 |
| `dark_trade_index(date=None)` | 东财暗盘资金：`{代码: 主力净流入(万元)}` |
| `market_quotes()` | 东财全市场明盘行情 |
| `kline_a_share(...)` / `kline_minute(...)` | A 股日 / 周 / 月线与分钟 K 线 |
| `stock_codes()` | 内置股票代码表（对应 Python 版 `helpers.get_stock_codes()`） |
| `__version__` | 由 `env!("CARGO_PKG_VERSION")` 注入，见 `docs/VERSIONING.md` |

## 与 Python 真源 `D:\code\stock` 的关系

- **单一真源**：Python 版 `easyquotation`（本地工程 `D:\code\stock`）是键名契约与
  数值对拍的基准。静态门禁 `scripts/check_contract.py` 比对 `py_keys.txt`（真源 AST
  导出，SINA 32 / TENCENT 53 / HKQUOTE 29 键）与桥里 `set_item` 字面量，并约束
  `high_2` / `low_2` / `振幅` / `PB` / 涨跌停价等「真源恒为 float」字段不得
  Option 化。
- `scripts/verify_bridge.py` 做逐元素键集合 / 类型 / 数值 / 签名 / `stock_list`
  比对；`scripts/bench_bridge.py` 做性能取样。港股盘前空委比会让 Python 真源
  `float('')` 中断，属已知边界，按真源行为登记而非「修正」。
- 切换底座（默认纯 Python、行为零变化，删环境变量即回退）：
  ```powershell
  $env:PYTHONPATH = "D:\code\easyquotation-rs\python"
  $env:STOCK_QUOTATION_BACKEND = "rust"
  & D:\code\stock\.venv\Scripts\python.exe -m stock_monitor.main
  ```
- 本 crate **只读引用** `D:\code\stock` 作为验收基准，不修改该目录下任何文件。

## 如何跑本 crate 的测试

在仓库根目录 `D:\code\easyquotation-rs` 执行：

```powershell
cargo build -p pyeasyquotation --release                # 编译 cdylib（不生成 test harness）
"D:\code\stock\.venv\Scripts\python.exe" scripts\check_contract.py
"D:\code\stock\.venv\Scripts\python.exe" scripts\verify_bridge.py
"D:\code\stock\.venv\Scripts\python.exe" scripts\bench_bridge.py --rounds 3
```

> **不要**对本 crate 跑 `cargo test`：它是 PyO3 `extension-module` cdylib，Windows 下
> 不链接 `python3.lib`，生成 test harness 会 LNK2019。整个 workspace 的测试命令为
> `cargo test --workspace --exclude pyeasyquotation`。
> `verify_bridge.py` / `bench_bridge.py` 需要先执行 `scripts/build_bridge.ps1`
> 生成 `.pyd`；这些脚本必须用 `D:\code\stock\.venv\Scripts\python.exe`（3.13.17）。
