//! `use(source)` 风格的统一入口（对应 Python 版 `easyquotation/api.py`）。

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::hkquote::HkStockClient;
use crate::model::Quote;
use crate::sina::Sina;
use crate::tencent::Tencent;

/// 可通过统一入口使用的数据源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Sina,
    Tencent,
    HkQuote,
}

/// 解析 Python 版 `use(source)` 字符串风格的等价物。
///
/// 兼容别名：`"qq"` / `"tencent"` → 腾讯；`"hkquote"` → 港股。
/// （`jsl` / `daykline` / `boc` 有各自专属 API，请直接使用对应结构体）
pub fn use_source(source: &str) -> Result<Quotation> {
    match source {
        "sina" => Ok(Quotation::Sina(Sina::new()?)),
        "qq" | "tencent" => Ok(Quotation::Tencent(Tencent::new()?)),
        "hkquote" => Ok(Quotation::HkQuote(HkStockClient::new()?)),
        _ => Err(Error::UnknownSource(source.to_string())),
    }
}

/// 支持实时行情语义的统一封装（返回跨源统一的 [`Quote`]）
#[derive(Debug, Clone)]
pub enum Quotation {
    Sina(Sina),
    Tencent(Tencent),
    HkQuote(HkStockClient),
}

impl Quotation {
    /// 指定代码实时行情；`prefix=True` 时键为带市场前缀的代码
    pub async fn real(&self, codes: &[&str], prefix: bool) -> Result<HashMap<String, Quote>> {
        match self {
            Self::Sina(inner) => Ok(inner
                .real(codes, prefix)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()),
            Self::Tencent(inner) => Ok(inner
                .real(codes, prefix)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()),
            Self::HkQuote(inner) => Ok(inner
                .real(codes, prefix)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()),
        }
    }

    /// 全市场快照。港股源不支持（Python 版该路径对港股本来就是坏的，
    /// 它会拿 A 股代码表去请求港股通道）。
    pub async fn market_snapshot(&self, prefix: bool) -> Result<HashMap<String, Quote>> {
        match self {
            Self::Sina(inner) => Ok(inner
                .market_snapshot(prefix)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()),
            Self::Tencent(inner) => Ok(inner
                .market_snapshot(prefix)
                .await?
                .into_values()
                .map(|q| (q.code.clone(), Quote::from(&q)))
                .collect()),
            Self::HkQuote(_) => Err(Error::UnknownSource(
                "港股通道请用 real(codes)（Python 版的 market_snapshot 对港股同样不可用）"
                    .to_string(),
            )),
        }
    }
}
