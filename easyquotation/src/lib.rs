//! # easyquotation-rs
//!
//! [`shidenggui/easyquotation`](https://github.com/shidenggui/easyquotation)
//! 的 **Rust 移植版**：免登录抓取 A 股（新浪/腾讯通道）、港股、集思录、
//! 腾讯日 K 线等免费行情数据。字段语义、批量策略与 Python 版保持一致，
//! 便于逐项对拍替换。
//!
//! # 使用示例
//!
//! ```no_run
//! use easyquotation::{use_source, SourceKind};
//!
//! # async fn demo() -> easyquotation::Result<()> {
//! // 统一入口（对应 Python 版 easyquotation.use("sina")）
//! let qt = use_source("sina")?;
//! // 指定代码实时行情（统一模型）
//! let rows = qt.real(&["600000", "000001"], false).await?;
//! if let Some(row) = rows.get("600000") {
//!     println!("{} {} open={} now={}", row.code, row.name, row.open, row.now);
//! }
//!
//! // 全市场快照（约 5600 只，自动按 800/批并发拉取）
//! let snapshot = qt.market_snapshot(false).await?;
//! println!("快照股票数: {}", snapshot.len());
//!
//! // 新浪原味语义（含五档买卖，完整字段）
//! let sina = easyquotation::Sina::new()?;
//! let detail = sina.real(&["600519"], false).await?;
//! println!("贵州茅台五档买一: {:?}", detail.get("600519").map(|q| q.bid1));
//! # Ok(())
//! # }
//! ```
//!
//! # 与 Python 版的兼容性说明
//!
//! 见仓库 README「兼容性与有意偏差」一节；整体原则是：
//! **字段语义、批量策略、端点行为与 Python 版一致，仅在明显的健壮性缺陷处**
//! （如腾讯版字段解析失败会中断整批）改为更温和的行为并逐条记录。

pub mod base;
pub mod boc;
pub mod daykline;
pub mod eastmoney;
pub mod error;
pub mod helpers;
pub mod hkquote;
pub mod http;
pub mod jsl;
pub mod kline;
pub mod model;
pub mod quotation;
pub mod sina;
pub mod tencent;

pub use boc::Boc;
pub use daykline::{DayKline, DEFAULT_DAYS};
pub use eastmoney::{DarkTradeRecord, Eastmoney, MarketQuote};
pub use error::{Error, Result};
pub use helpers::{fetch_stock_codes_remote, get_stock_type, load_stock_codes};
pub use hkquote::HkStockClient;
pub use http::{CharsetHint, Http};
pub use jsl::Jsl;
pub use kline::{Adjust, KlineClient, Period};
pub use model::{HkQuote, KlineBar, Quote, SinaQuote, Source, TencentQuote};
pub use quotation::{use_source, Quotation, SourceKind};
pub use sina::Sina;
pub use tencent::Tencent;

// ── 阶段 5：UTC+8 单一时间底座（只追加）──
pub mod time_cn;
pub use time_cn::{hhmm_from_epoch_secs, utc8_ymd_from_epoch_secs};
