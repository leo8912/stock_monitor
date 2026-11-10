# stock-core

`easyquotation-rs` 4-crate workspace 的**业务层 crate**：行情业务计算 + SQLite 持久化，
配合 `easyquotation`（取数）构成 Rust 侧完整数据底座。

> 本 crate **尚未发布到 crates.io，也未上线**；本仓库当前没有 `git remote`。
> 本文只描述本地源码与本地测试方式，**不表示可通过 crates.io 安装**。

## 职责

- 涨跌颜色 / 价格与涨跌幅格式化 / 封单判定 / 大单进位 / 代码清理与名称兜底。
- 暗盘资金 3 日 / 5 日统计、连续流入天数、可插拔交易日历 `HolidayCalendar`、
  开市 / 闭市 `MarketSession` 与刷新状态机 `RefreshState`、拼音 / 首字母搜索映射。
- SQLite 持久化 `StockStore`：表结构、索引、PRAGMA 与 Python 版逐字一致，可直接打开
  Python 版生成的 `stocks.db`。
- 阶段 3 导出与推送纯函数（CSV / xlsx 产物、Webhook payload 构造，**零 HTTP、零凭据**）。
- 阶段 4 量化预警最小闭环：MACD 底 / 顶背离判定、放量脉冲指标快照、最小评分、
  防抖 / 合并 / 24h 去重 / 复盘纯状态机、dry-run preview。闭环终点是确定性文本 / JSON。

## 公开 API 概览

| 模块 | 代表性公开 API |
|---|---|
| `calc` | `change_percent`、`color_for_percent`、`format_price`、`seal_info`、`large_order_info`、`clean_code`、`display_name` |
| `dark` | `compute_dark_trade_stats`、`consecutive_flow_index`、`recent_trade_dates`、`DarkTradeStats`、`MarketSummary`、`WatchlistDetail` |
| `store` | `StockStore`、`StockRecord`、`market_type_for`、`escape_like_pattern` |
| `calendar` | `HolidayCalendar`、`MarketSession`、`market_session`、`holidays_for` |
| `pinyin` | `PinyinMap`、`apply_pinyin`、`import_pinyin_from`、`fallback_pinyin` |
| `session` | `RefreshState`、`RefreshDecision`、`RefreshAction`、`pre_market_sleep_secs` |
| `export` | `build_csv_rows`、`write_stats_xlsx`、`write_history_xlsx`、`resolve_export_dir`、`CsvRow`、`SheetData` |
| `indicators` | `ma`、`rolling_mean`、`build_history_rows`、`build_overview_row`、`IndicatorRow` |
| `notify` | `build_payload`、`choose_channel`、`format_dark_trade_message`、`PushConfig`、`PushChannel` |
| `schedule` | `should_export`、`CloseExportState`、`ExportDecision`、`summarize_outcomes` |
| `quant` | `scan_daily`、`run_quant_pipeline`、`build_signal`、`should_push_signal`、`merge_signals_text`、`check_macd_bullish_divergence`、`calculate_intensity_score`、`PipelineInput` / `PipelineOutput`、`SCORE_WEIGHTS` |
| `error` | `Error`、`Result` |

以上 API 均由 `src/lib.rs` 以 `pub use` 重导出，可直接 `stock_core::*` 调用。

## 与 Python 真源 `D:\code\stock` 的关系

- **单一真源**：Python 版是验收基准。计算规则（颜色阈值、`rel_tol=1e-5` /
  `abs_tol=1e-9`、万 / 亿进位、`k` 单位截断）、`stocks.db` schema、暗盘统计与导出
  产物格式均逐条对齐，并由 `scripts/parity_calc.py`、`scripts/parity_db.py`、
  `scripts/parity_stage3_exports.py`、`scripts/parity_stage4_signals.py` 对拍。
- 有意偏差（并列时按代码升序、全市场累加按代码字典序、`clean_code` 只认 ASCII 数字等）
  与阶段 3 / 4 的「新增能力、无可对拍基准」项登记在 `docs/endpoint-contract.md`
  第十四 ~ 十六节。
- 阶段 4 的 `quant_alerts_log` 表在 Python 真源中只有 DDL、无 INSERT / SELECT，属 Rust
  **新增能力**，落库默认关闭、仅 `--quant-log` 显式触发且只写内存库。
- 本 crate **只读引用** `D:\code\stock` 作为验收基准，不修改该目录下任何文件。

## 如何跑本 crate 的测试

在仓库根目录 `D:\code\easyquotation-rs` 执行：

```powershell
cargo test -p stock-core                                  # 全量离线单测
cargo test -p stock-core --test stage3_artifacts         # 阶段 3 产物内存自检
cargo test -p stock-core --test stage4_signals           # 阶段 4 信号序列
"D:\code\stock\.venv\Scripts\python.exe" scripts\parity_calc.py
"D:\code\stock\.venv\Scripts\python.exe" scripts\parity_db.py
"D:\code\stock\.venv\Scripts\python.exe" scripts\parity_stage3_exports.py
"D:\code\stock\.venv\Scripts\python.exe" scripts\parity_stage4_signals.py
```

> 对拍脚本必须使用 `D:\code\stock\.venv\Scripts\python.exe`（3.13.17，含
> `openpyxl` / `pandas` / Python 真源模块）。`parity_stage3_exports.py` 与
> `parity_stage4_signals.py` 默认会重新发射 Rust 产物后再逐字段比对。
