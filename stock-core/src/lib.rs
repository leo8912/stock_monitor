//! # stock-core
//!
//! stock_monitor 的**业务层** Rust 移植，配合 `easyquotation`（取数）
//! 构成 Rust 侧完整的数据底座：
//!
//! | 模块 | 内容 | 对应 Python |
//! |---|---|---|
//! | [`calc`] | 涨跌颜色、价格/涨跌幅格式化、封单判定、大单进位、代码清理、名称兜底 | `core/data/stock_data_processor.py`、`stock_data_validator.py` |
//! | [`dark`] | 交易日历、暗盘 3 日/5 日统计 | `services/dark_trade/calculator.py`、`utils.py` |
//! | [`store`] | SQLite 持久化（schema 与 Python 版逐字一致） | `data/stock/stock_db.py` |
//!
//! # 与 Python 版的兼容性
//!
//! - **计算规则**：颜色阈值、浮点容差（`rel_tol=1e-5` / `abs_tol=1e-9`）、
//!   万/亿进位、`k` 单位截断，全部逐条对齐，并由 `scripts/parity_calc.py`
//!   做同输入对拍
//! - **数据库**：表结构、索引、PRAGMA 完全一致，可直接打开 Python 版
//!   生成的 `stocks.db`
//!
//! # 有意偏差
//!
//! - 暗盘自选股明细在 `inflow_3day_wan` 并列时，额外按代码升序排序
//!   （Python 依赖 set 迭代顺序，本身不确定）
//! - 全市场累计按代码字典序累加（Python 依赖 set 顺序，浮点末位可能差 1e-10 量级）
//! - `clean_code` 只认 ASCII 数字（Python `str.isdigit()` 接受全角/Unicode 数字）

pub mod calc;
pub mod dark;
pub mod error;
pub mod store;

pub use calc::{
    change_percent, clean_code, color_for_percent, corrected_name, display_name, format_change,
    format_price, large_order_info, price_info, pure_code, seal_info, LargeOrderInfo, PriceInfo,
    SealInputs, SealKind,
};
pub use dark::{
    compute_dark_trade_stats, recent_trade_dates, recent_trade_dates_now, today_cn, DarkTradeStats,
    MarketSummary, WatchlistDetail,
};
pub use error::{Error, Result};
pub use store::{escape_like_pattern, market_type_for, StockRecord, StockStore};
