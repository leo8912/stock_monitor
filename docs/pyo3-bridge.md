# pyeasyquotation —— PyO3 桥接层

把 `easyquotation-rs` 暴露成 **drop-in 可替换 Python 版 easyquotation** 的扩展模块。
目标是让 stock_monitor 改一行 import 就跑在 Rust 数据层上，验证通过后再继续深迁。

## 1. 为什么要桥接而不是直接重写

| 做法 | 成本 | 风险 |
|---|---|---|
| 直接上 Rust GUI | 高（界面全重写） | 数据层问题要等界面做完才暴露 |
| **先桥接数据层** | 低（只换数据底座） | 可随时回滚，业务逻辑零改动 |

桥接是**可回滚的最小一步**：数据不对就 `import easyquotation`，立刻退回旧实现。

## 2. API（与 Python 版逐一对齐）

```python
import pyeasyquotation as easyquotation

engine = easyquotation.use("sina")        # sina / tencent / qq / hkquote
rows = engine.stocks(["600000"], prefix=True)   # == real()
snapshot = engine.market_snapshot(prefix=False) # 全市场 5600+ 只
all_ = engine.all_market                        # 带前缀快照（属性）
```

返回字典的**键名、单位、类型**与 Python 版完全一致，包括这些历史包袱：

| 源 | 需要特别注意的点 |
|---|---|
| sina | `turnover` 是成交量(**手**)且为 `int`；`volume` 是成交额(**元**)且为 `float` |
| tencent | 中文键名（`涨跌(%)`、`成交量(手)`、`成交额(万)`）；`datetime` 是 **datetime 对象**；`成交量(手)` 是 `int` |
| hkquote | 驼峰键名（`lotSize`、`lastPrice`、`Pchange`、`dtd`、`amountYuan`、`MA` …）；Python 版**忽略 `prefix`**，键恒为纯代码 |

实例属性 `stock_list` 也已对齐：与 Python 版 `BaseQuotation.stock_list` 逐元素一致的
「逗号分隔 + 市场前缀」分批代码表（sina 800 / tencent 60 / hkquote 800 每批）。
`stock_monitor/data/fetcher.py` 和 `core/data/market_data_adapter.py` 直接读取它，
缺了会在切换后立刻 `AttributeError`。两份 `stock_codes.conf` 已核对 SHA256 一致。

键名契约由 `scripts/dump_py_keys.py` 从**已安装的 Python 版**用 AST 导出
（`py_keys.txt`），`scripts/check_contract.py` 做不联网的静态门禁，
`scripts/verify_bridge.py` 做联网的逐字段比对。

### 额外能力（Python 版没有）

```python
pyeasyquotation.dark_trade_index("20261028")   # {代码: 暗盘主力净流入(万元)}
pyeasyquotation.market_quotes()                # {代码: {name, price, change_pct, volume, amount}}
pyeasyquotation.kline_a_share(["600000"], period="day", adjust="qfq", count=250)
pyeasyquotation.kline_minute(["600000"], scale=5, datalen=250)
pyeasyquotation.stock_codes()                  # 内置代码表 5610 只
```

## 3. 构建

```powershell
# 仓库根目录
powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1
# 指定其它解释器
powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1 -Python "C:\Python313\python.exe"
```

产物：`python/pyeasyquotation.pyd`（Windows 下 `.dll` 改名而来，Python 只认 `.pyd`）。

> `PYO3_PYTHON` 环境变量指向目标解释器，`pyo3-build-config` 用它读取编译配置。

## 4. 验证

```powershell
# 静态契约门禁（CI 必跑；不联网、不编译、不 import 桥）
python scripts/check_contract.py

# 兼容性（真实联网比对字段/类型/数值 + stock_list + 港股 prefix 语义）
& D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py

# 性能对比（全市场快照 / 批量个股 / 港股）
& D:\code\stock\.venv\Scripts\python.exe scripts\bench_bridge.py --rounds 3
```

契约快照过期时，在装有 Python 版 `easyquotation` 的 venv 里重新导出：

```powershell
& D:\code\stock\.venv\Scripts\python.exe scripts\dump_py_keys.py
git diff -- py_keys.txt
```

> 旧版 `dump_py_keys.py` 用行尾正则，漏掉了腾讯 `high_2`/`low_2`（行尾有注释）
> 和**整段港股键**，曾据此误判桥的键名不一致。2026-11-05 已改为 AST 解析。

## 5. 在 stock_monitor 里试用（默认零改动、可回退）

因为 `pyeasyquotation` 与 `easyquotation` 是两个不同模块名，光设 `PYTHONPATH`
不会自动接管 `import easyquotation`。2026-11-05 落地的方案是
**入口处整体替换 `sys.modules`**，见 `stock_monitor/quotation_backend.py`：

```powershell
$env:PYTHONPATH = "D:\code\easyquotation-rs\python"
$env:STOCK_QUOTATION_BACKEND = "rust"   # 或 auto（桥不可用则告警回退）
cd D:\code\stock
& .venv\Scripts\python.exe -m stock_monitor.main
```

删掉环境变量（或设为 `python`）重启即回退，无需改任何代码。

**为什么不用「逐个文件改 import」**：`stock_monitor` 里共有 5 处
`import easyquotation`（2 处在函数内延迟导入），逐个改容易漏，会出现
「部分模块用 Python 版、部分用 Rust 版」的混用；而且现有 pytest 依赖
`patch.dict(sys.modules, {"easyquotation": fake})` 与 `patch("easyquotation.use")`
的 mock 手法（`tests/test_quant_worker_concurrency.py`），改成模块顶层绑定后 mock 会失效。
`sys.modules` 注入是在**所有业务模块导入之前**于 `main.py` 完成，业务代码零改动、
测试零影响。

**严格模式很重要**：`rust` 在桥加载失败时直接抛 `RuntimeError`，避免
「以为在验 Rust 数据层、实际一直跑 Python」的假绿；需要静默回退时才用 `auto`。

**切换前必须确认的边界**：

| 项 | 现状 |
| --- | --- |
| 数据源覆盖 | Python 版 `use()` 还支持 `jsl`/`boc`/`daykline`/`timekline`，桥只支持 `sina`/`qq`/`tencent`/`hkquote`。当前业务只用 `sina` 与 `hkquote`，不受影响 |
| 子模块导入 | 桥是单个扩展模块而非包，`import easyquotation.sina` 会失败。当前业务只调 `use(...)`，无此用法 |
| `stock_list` | 已补齐（见第 2 节），否则 `data/fetcher.py` 会 `AttributeError` |
| `_session` 补丁 | `market_data_adapter.py` 的 `_ThreadLocalSession` 在 Rust 桥下自动跳过（info 级日志，不再误报 warning）；reqwest 连接池本身线程安全 |

## 6. 性能实测（2026-10-29，盘中，3 轮取中位数）

| 场景 | Python 版 | pyeasyquotation | 加速 |
|---|---|---|---|
| 全市场快照（5516 只，8 批并发） | 330 ms | 291 ms | 1.1x |
| 个股 200 只 | 70 ms | 69 ms | 1.0x |

**结论（重要，避免误判）**：行情获取是**网络 RTT 主导**的，两边都是 8 批并发、
单次快照都约等于 1 个往返时间（~290ms）。换语言在**延迟上没有明显收益**。

那为什么还值得换？真正收益在别处：

1. **限流/抖动下的健壮性**：实测高频请求时新浪会 `RemoteDisconnected`，
   Python 版直接抛 `ConnectionError` 导致**整批数据丢失**（主界面刷新会崩）；
   Rust 版内置 3 次重试（200/400ms 退避），批次不丢。
2. **线程安全**：Python 版 `requests.Session` 非线程安全，stock_monitor 不得不
   塞 `_ThreadLocalSession` 补丁；Rust 侧 reqwest 连接池天生可跨线程共享，
   这块补丁可以删。
3. **调用期间释放 GIL**：`allow_threads` 让取数不阻塞主线程/其它线程的 Python 代码。
4. **部署**：一个约 5MB 的 `.pyd`，替代 `requests` + `easyquotation` 依赖链；
   后续 GUI 阶段不再需要 Python 运行时。

> 备注：压测会把新浪/东财打到限流（连第 1 页都拒），批量跑 bench 后建议冷却几分钟。

## 7. 线程模型

- Python 侧同步调用；内部用共享 tokio 多线程运行时 `block_on`
- 调用期间**释放 GIL**（`allow_threads`），所以 stock_monitor 的 QThread 池可以并发调用
  而不会互相阻塞——这正是 Python 版做不到的（它要在 GIL 下做解析）
- Python 版的 `_ThreadLocalSession` 补丁（绕开 requests.Session 线程竞态）
  **不再需要**：reqwest 的 Client 本身是 Send+Sync 的连接池

## 8. 已知偏差

| 项 | Python 版 | pyeasyquotation | 影响 |
|---|---|---|---|
| 字段解析失败 | 腾讯/港股源整体抛异常中断整批 | 跳过该条记录 | 更健壮，不会因个别脏数据丢整批 |
| 真 Optional 字段 | `_safe_float` / `_safe_acquire_float` 的 9 个字段返回 `None` | 同样 `None` | **类型对称**，无偏差 |
| 恒 float 字段 | `high_2`/`low_2`/`振幅`/`PB`/涨跌停价无条件 `float()` | 已改为 `f64`（2026-11-05 修正，此前误用 `Option<f64>` 会产出 `None`） | 消除类型契约破裂 |
| 港股 `prefix=True` | 恒返回纯代码（忽略 `prefix`） | 已改为恒纯代码（2026-11-05 修正，此前误加 `r_hk`） | 消除键集合不一致 |
| 新浪名称空格 | 全文去空格 | 名称字段同样去空格，仅**非名称字段**保留空格 | 名称结果一致；旧文档「名称更准」表述已订正 |
| 港股 `market_snapshot` | 拿 A 股代码表请求港股通道（无效调用） | 抛 `NotImplementedError` | 该路径本来就没用 |
| 多线程 | `requests.Session` 非线程安全，需线程本地化补丁 | 连接池天生线程安全 | 可删补丁，切换时自动跳过 |
| 数据源覆盖 | 另支持 `jsl`/`boc`/`daykline`/`timekline` | 仅 4 个源 | 当前业务未用到，见第 5 节 |

## 9. 回滚

删除 `STOCK_QUOTATION_BACKEND` 环境变量（或设为 `python`）后重启即可。
桥接层不修改任何 Python 侧数据，也没有持久化副作用；`sys.modules` 注入只影响
当前进程。
