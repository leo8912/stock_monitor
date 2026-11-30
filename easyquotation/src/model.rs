//! 行情数据模型。
//!
//! - 各源的原生结构（`SinaQuote` / `TencentQuote` / `HkQuote`）忠实还原
//!   Python 版对应字典的字段与语义，供精确移植与对拍。
//! - [`Quote`] 是跨源统一模型（超集），方便下游（GUI 工程）统一消费。
//! - [`KlineBar`] 用于腾讯日 K 线。

/// 数据来源标记
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Sina,
    Tencent,
    TencentHk,
    Jsl,
    DayKline,
    Boc,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sina => "sina",
            Self::Tencent => "tencent",
            Self::TencentHk => "hkquote",
            Self::Jsl => "jsl",
            Self::DayKline => "daykline",
            Self::Boc => "boc",
        }
    }
}

/// 跨源统一行情模型（字段为各源超集，未知字段为 `None`）。
#[derive(Debug, Clone, Default)]
pub struct Quote {
    /// 纯数字代码（无市场前缀），如 `600000`
    pub code: String,
    pub name: String,

    pub open: f64,
    /// 昨收
    pub close: f64,
    /// 当前价
    pub now: f64,
    pub high: f64,
    pub low: f64,

    /// 涨跌额（腾讯直接给出，其余源可根据 now/close 推导）
    pub change: Option<f64>,
    /// 涨跌幅（%）
    pub change_pct: Option<f64>,

    /// 成交量：腾讯为"手*100"（股），新浪为"成交额（元）"。
    /// 统一为"成交量（股）"，新浪源 `/1000`? 不——新浪字段语义不同，见源注释。
    pub volume: Option<f64>,
    pub amount: Option<f64>,

    pub turnover: Option<f64>,
    pub pe: Option<f64>,
    pub pb: Option<f64>,

    pub limit_up: Option<f64>,
    pub limit_down: Option<f64>,

    pub date: Option<String>,
    pub time: Option<String>,

    pub source: Option<Source>,
}

impl Quote {
    /// 导出为对拍脚本使用的 JSON 记录（键名与 Python 版语义对齐的通用子集）：
    /// `code/name/now/open/close/high/low/change/change_pct`
    pub fn to_record(&self) -> serde_json::Map<String, serde_json::Value> {
        use serde_json::Value;
        let mut m = serde_json::Map::new();
        m.insert("code".into(), Value::String(self.code.clone()));
        m.insert("name".into(), Value::String(self.name.clone()));
        m.insert("now".into(), Value::from(self.now));
        m.insert("open".into(), Value::from(self.open));
        m.insert("close".into(), Value::from(self.close));
        m.insert("high".into(), Value::from(self.high));
        m.insert("low".into(), Value::from(self.low));
        if let Some(c) = self.change {
            m.insert("change".into(), Value::from(c));
        }
        if let Some(c) = self.change_pct {
            m.insert("change_pct".into(), Value::from(c));
        }
        m
    }
}

/// 新浪实时行情（字段与 Python 版键一一对应）。
///
/// 注意：Python 版把第 9 个数值字段命名为 `turnover`（实为无量纲成交量相关），
/// 第 10 个命名为 `volume`。这里保持同名以拆卸/移植对拍，含注释说明。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SinaQuote {
    /// 请求键（prefix=True 时含市场前缀，如 `sh600000`）
    pub code: String,
    pub name: String,

    pub open: f64,
    pub close: f64,
    pub now: f64,
    pub high: f64,
    pub low: f64,
    pub buy: f64,
    pub sell: f64,
    /// Python 版键名 `turnover`（成交量，手）
    pub turnover: i64,
    /// Python 版键名 `volume`（成交额，元）
    pub volume: f64,

    pub bid1_volume: i64,
    pub bid1: f64,
    pub bid2_volume: i64,
    pub bid2: f64,
    pub bid3_volume: i64,
    pub bid3: f64,
    pub bid4_volume: i64,
    pub bid4: f64,
    pub bid5_volume: i64,
    pub bid5: f64,

    pub ask1_volume: i64,
    pub ask1: f64,
    pub ask2_volume: i64,
    pub ask2: f64,
    pub ask3_volume: i64,
    pub ask3: f64,
    pub ask4_volume: i64,
    pub ask4: f64,
    pub ask5_volume: i64,
    pub ask5: f64,

    /// 形如 `2024-04-09`
    pub date: String,
    /// 形如 `15:00:00`
    pub time: String,
}

impl From<&SinaQuote> for Quote {
    fn from(q: &SinaQuote) -> Self {
        let change = if q.close != 0.0 {
            Some(q.now - q.close)
        } else {
            None
        };
        let change_pct = if q.close != 0.0 {
            Some((q.now - q.close) / q.close * 100.0)
        } else {
            None
        };
        Self {
            code: q
                .code
                .chars()
                .skip(q.code.chars().count().saturating_sub(6))
                .collect(),
            name: q.name.clone(),
            open: q.open,
            close: q.close,
            now: q.now,
            high: q.high,
            low: q.low,
            change,
            change_pct,
            // SinaQuote.turnover 单位为“手”，统一模型 volume 单位为“股”，需 ×100
            volume: Some(q.turnover as f64 * 100.0),
            // 新浪 volume 字段实为成交额（元）
            amount: Some(q.volume),
            turnover: None,
            pe: None,
            pb: None,
            limit_up: None,
            limit_down: None,
            date: Some(q.date.clone()),
            time: Some(q.time.clone()),
            source: Some(Source::Sina),
        }
    }
}

/// 腾讯实时行情（字段与 Python 版键一一对应，索引语义见各注释）。
///
/// Python 版 `_safe_float` / `_safe_acquire_float` 对应的 9 个字段真实返回
/// `Optional[float]`，Rust 侧同样用 `Option<f64>`；其余无条件 `float()` 的字段
/// （含 `high_2` / `low_2` / `振幅` / `PB` / 涨跌停价）必须是 `f64`，
/// 否则桥会产出 Python `None` 而真源恒为 `float`，破坏类型契约。
/// 核心字段解析失败时 Rust 跳过该条记录（Python 会抛异常中断整批）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TencentQuote {
    /// Python 版键：prefix=True 时取 `?<=_)\w+`（如 `sh600000`），否则 `stock[2]`
    pub code: String,
    pub name: String,

    pub now: f64,
    pub close: f64,
    pub open: f64,
    pub volume: f64,

    /// Python 版键 `bid_volume`
    pub bid_volume: i64,
    /// Python 版键 `ask_volume`（float 同界）——实际数量与 bid 同侧（*100）
    pub ask_volume: f64,

    pub bid1: f64,
    pub bid1_volume: i64,
    pub bid2: f64,
    pub bid2_volume: i64,
    pub bid3: f64,
    pub bid3_volume: i64,
    pub bid4: f64,
    pub bid4_volume: i64,
    pub bid5: f64,
    pub bid5_volume: i64,

    pub ask1: f64,
    pub ask1_volume: i64,
    pub ask2: f64,
    pub ask2_volume: i64,
    pub ask3: f64,
    pub ask3_volume: i64,
    pub ask4: f64,
    pub ask4_volume: i64,
    pub ask5: f64,
    pub ask5_volume: i64,

    /// 最近逐笔成交（原始字符串）
    pub recent_ticks: String,
    /// 原始时间戳，形如 `20240409150001`
    pub datetime: String,

    /// 涨跌
    pub change: f64,
    /// 涨跌幅（%）
    pub change_pct: f64,

    pub high: f64,
    pub low: f64,

    /// 价格/成交量(手)/成交额 的原始拼接串
    pub price_volume_amount: String,
    /// 成交量（手，Python 版乘 100）
    pub deal_volume: f64,
    /// 成交额（Python 版乘 10000）
    pub turnover_amount: f64,

    /// 换手率（%）
    pub turnover: Option<f64>,
    /// PE
    pub pe: Option<f64>,
    /// Python 版键 `unknown`（意义不明的原始字段，保持原样）
    pub unknown: String,
    /// Python 版键 `high_2`（意义不明；真源无条件 `float()`，恒为 float）
    pub high_2: f64,
    /// Python 版键 `low_2`（意义不明；真源无条件 `float()`，恒为 float）
    pub low_2: f64,
    /// 振幅（真源无条件 `float()`，恒为 float）
    pub amplitude: f64,
    /// 流通市值
    pub float_market_cap: Option<f64>,
    /// 总市值
    pub total_market_cap: Option<f64>,
    /// PB（真源无条件 `float()`，恒为 float）
    pub pb: f64,
    /// 涨停价
    pub limit_up: f64,
    /// 跌停价
    pub limit_down: f64,
    /// 量比
    pub volume_ratio: Option<f64>,
    /// 委差
    pub order_diff: Option<f64>,
    /// 均价
    pub avg_price: Option<f64>,
    /// 市盈（动）
    pub pe_dynamic: Option<f64>,
    /// 市盈（静）
    pub pe_static: Option<f64>,
}

impl From<&TencentQuote> for Quote {
    fn from(q: &TencentQuote) -> Self {
        Self {
            code: q
                .code
                .chars()
                .skip(q.code.chars().count().saturating_sub(6))
                .collect(),
            name: q.name.clone(),
            open: q.open,
            close: q.close,
            now: q.now,
            high: q.high,
            low: q.low,
            change: Some(q.change),
            change_pct: Some(q.change_pct),
            volume: Some(q.deal_volume),
            amount: Some(q.turnover_amount),
            turnover: q.turnover,
            pe: q.pe.or(q.pe_dynamic),
            pb: Some(q.pb),
            limit_up: Some(q.limit_up),
            limit_down: Some(q.limit_down),
            date: q.datetime.get(0..8.min(q.datetime.len())).map(String::from),
            time: q
                .datetime
                .get(8..)
                .map(|t| t.to_string())
                .filter(|t| !t.is_empty()),
            source: Some(Source::Tencent),
        }
    }
}

/// 港股实时行情（腾讯 utf8 通道，字段与 Python 版键一一对应）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HkQuote {
    /// 每手数量
    pub lot_size: f64,
    pub name: String,
    /// 当前价
    pub price: f64,
    /// 昨收
    pub last_price: f64,
    /// 今开
    pub open_price: f64,
    /// 成交量
    pub amount: f64,
    pub now_1: f64,
    pub now_2: f64,
    pub volume_2: f64,
    /// 形如 `2024-04-09`
    pub date: String,
    /// 形如 `15:40:05`
    pub time: String,
    /// 涨跌（Python 版键 `Pchange`）
    pub p_change: f64,
    /// 涨跌幅（%）（Python 版键 `dtd`）
    pub dtd: f64,
    pub high: f64,
    pub low: f64,
    pub now_3: f64,
    pub volume_3: f64,
    /// 成交额（Python 版键 `amountYuan`）
    pub amount_yuan: f64,
    /// 振幅（Python 版键 `Amp`）
    pub amp: f64,
    /// 流通市值（Python 版键 `FFMCap`）
    pub ffm_cap: f64,
    /// 总市值（Python 版键 `MarketCap`）
    pub market_cap: f64,
    /// 52 周最高价
    pub year_high: f64,
    /// 52 周最低价
    pub year_low: f64,
    /// 委比（Python 版键 `ODR`）
    pub odr: f64,
    /// 换手率（%）
    pub turnover: f64,
    /// Python 版键 `lotSize_2`
    pub lot_size_2: f64,
    /// 流通股本（Python 版键 `FF`）
    pub ff: f64,
    /// 总股本（Python 版键 `TE`）
    pub te: f64,
    /// 均价（Python 版键 `MA`，索引 73）
    pub ma: f64,
    /// 港股代码（来自 `quotation[2]`，如 `00700`）
    pub code: String,
}

impl From<&HkQuote> for Quote {
    fn from(q: &HkQuote) -> Self {
        Self {
            code: q.code.clone(),
            name: q.name.clone(),
            open: q.open_price,
            close: q.last_price,
            now: q.price,
            high: q.high,
            low: q.low,
            change: Some(q.p_change),
            change_pct: Some(q.dtd),
            volume: Some(q.amount),
            amount: Some(q.amount_yuan),
            turnover: Some(q.turnover),
            date: Some(q.date.clone()),
            time: Some(q.time.clone()),
            source: Some(Source::TencentHk),
            ..Default::default()
        }
    }
}

/// 腾讯日 K 线单根（复权前 SYMBOL 取决于请求 `qfq` 通道）。
/// 字段与 Python 版（返回原始字符串数组）相比做了类型化提炼：
/// `date` 之外的数值字段建模为 f64，其余字段保留在 `extra`（原始字符串）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KlineBar {
    pub date: String,
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    /// 成交量（手）
    pub volume: f64,
    /// 原始行里第 7 列及以后的所有字段
    pub extra: Vec<String>,
}

impl KlineBar {
    /// 从腾讯 K 线行 `[日期, 开, 收, 高, 低, 量, ...]` 解析（港股/A股通用）。
    ///
    /// 腾讯行里第 7 列起可能是 JSON 对象（如 `{}`）或数字/字符串，
    /// 统一转成字符串保留在 `extra`。
    pub fn from_row(row: &[serde_json::Value]) -> Option<Self> {
        let need = |i: usize| -> Option<&str> { row.get(i).and_then(serde_json::Value::as_str) };
        let num = |i: usize| -> Option<f64> { need(i)?.parse::<f64>().ok() };
        Some(Self {
            date: need(0)?.to_string(),
            open: num(1)?,
            close: num(2)?,
            high: num(3)?,
            low: num(4)?,
            volume: num(5)?,
            extra: row
                .iter()
                .skip(6)
                .map(|v| match v {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect(),
        })
    }
}
