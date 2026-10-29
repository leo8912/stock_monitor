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
| hkquote | 驼峰键名（`lotSize`、`lastPrice`、`Pchange`、`dtd`、`amountYuan`、`MA` …） |

键名契约由 `scripts/dump_py_keys.py` 从**已安装的 Python 版**导出（`py_keys.txt`），
`scripts/verify_bridge.py` 做逐字段比对。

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
# 兼容性（真实联网比对字段/类型/数值）
& D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py

# 性能对比（全市场快照 / 批量个股 / 港股）
& D:\code\stock\.venv\Scripts\python.exe scripts\bench_bridge.py --rounds 3
```

## 5. 在 stock_monitor 里试用（不改代码）

```powershell
$env:PYTHONPATH = "D:\code\easyquotation-rs\python"
cd D:\code\stock
& .venv\Scripts\python.exe -m stock_monitor
```

因为 `pyeasyquotation` 与 `easyquotation` 是两个不同模块名，`PYTHONPATH` 不会自动接管
`import easyquotation`。要真正替换，有两种方式：

**方式 A：改 import（推荐，改动可见、可回滚）**

```python
# stock_monitor/core/data/stock_data_fetcher.py 顶部
try:
    import pyeasyquotation as easyquotation   # Rust 数据层
except ImportError:
    import easyquotation                      # 回退到 Python 实现
```

**方式 B：临时软链接（不改任何源码）**

```powershell
# 在 venv 里放一个 easyquotation 转发壳，或直接把 .pyd 复制成 easyquotation.pyd
Copy-Item D:\code\easyquotation-rs\python\pyeasyquotation.pyd .venv\Lib\site-packages\easyquotation.pyd
```

> ⚠️ 方式 B 会与已安装的 `easyquotation` 包目录**同名冲突**（包优先于 .pyd），
> 稳妥做法是在 `.venv\Lib\site-packages\easyquotation\__init__.py` 顶部加一行转发，
> 或直接采用方式 A。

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

## 7. 已知偏差

| 项 | Python 版 | pyeasyquotation | 影响 |
|---|---|---|---|
| 字段解析失败 | 腾讯/港股源整体抛异常中断整批 | 跳过该条记录；可选字段为 `None` | 更健壮，不会因个别脏数据丢整批 |
| 新浪名称空格 | 全文去空格，名称内空格被吃掉 | 仅名称字段去空格 | 名称更准 |
| 港股 `market_snapshot` | 拿 A 股代码表请求港股通道（无效调用） | 抛 `NotImplementedError` | 该路径本来就没用 |
| 多线程 | `requests.Session` 非线程安全，需线程本地化补丁 | 连接池天生线程安全 | 可以删掉补丁代码 |

## 8. 回滚

删掉 `import pyeasyquotation` 那一行，恢复 `import easyquotation` 即可。
桥接层不修改任何 Python 侧数据，也没有持久化副作用。
