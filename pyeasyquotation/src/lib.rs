//! # pyeasyquotation
//!
//! [`easyquotation`](../easyquotation/index.html) 的 Python 绑定（PyO3）。
//!
//! 目标：**drop-in 替换** Python 版 `easyquotation`，让 stock_monitor 只改 import
//! 就能跑在 Rust 数据层上。因此这里刻意做了两件事：
//!
//! 1. **函数/方法签名一致**：`use(source)`、`.stocks(codes, prefix=False)`、
//!    `.real(...)`、`.market_snapshot(prefix=False)`、`.all` / `.all_market`
//! 2. **返回字典的键名、单位、类型逐一对齐** Python 版
//!    （包括腾讯源的中文键 `涨跌(%)`、港股的 `lotSize`/`lastPrice` 等，
//!    以及腾讯 `datetime` 返回 `datetime` 对象而非字符串）
//!
//! 键名契约由 `scripts/dump_py_keys.py` 从已安装的 Python 版导出，
//! 见 `py_keys.txt`。
//!
//! # 用法
//!
//! ```python
//! import pyeasyquotation as easyquotation   # 关键：直接别名替换
//!
//! engine = easyquotation.use("sina")
//! rows = engine.stocks(["600000", "000559"])          # 与 Python 版同签名
//! snapshot = engine.market_snapshot(prefix=False)     # 全市场 5600+ 只
//! hk = easyquotation.use("hkquote").stocks(["00700"], prefix=False)
//! ```
//!
//! 另外暴露 easyquotation-rs 的扩展能力（Python 版没有的）：
//! `dark_trade_index()`、`market_quotes()`、`kline_a_share()`、`kline_minute()`。

use std::collections::HashMap;
use std::sync::OnceLock;

use easyquotation::{
    Adjust, Eastmoney, HkQuote, HkStockClient, KlineBar, KlineClient, Period, Sina, SinaQuote,
    Tencent, TencentQuote,
};
use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use tokio::runtime::Runtime;

/// 共享异步运行时（Python 侧是同步调用，内部 block_on）
fn runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("创建 tokio 运行时失败")
    })
}

fn py_err(e: easyquotation::Error) -> PyErr {
    PyRuntimeError::new_err(e.to_string())
}

/// 接受单个代码字符串或代码列表
fn parse_codes(obj: &Bound<'_, PyAny>) -> PyResult<Vec<String>> {
    if let Ok(single) = obj.extract::<String>() {
        return Ok(vec![single]);
    }
    let mut out = Vec::new();
    let iter = obj
        .try_iter()
        .map_err(|_| PyTypeError::new_err("stock_codes 必须是 str 或 str 列表"))?;
    for item in iter {
        out.push(item?.extract::<String>()?);
    }
    Ok(out)
}

fn as_refs(codes: &[String]) -> Vec<&str> {
    codes.iter().map(String::as_str).collect()
}

// ────────────────────────────── 统一入口 ──────────────────────────────

/// 数据源种类
enum Inner {
    Sina(Sina),
    Tencent(Tencent),
    Hk(HkStockClient),
}

/// 行情客户端（对应 Python 版 `easyquotation.use(...)` 的返回值）
#[pyclass(module = "pyeasyquotation", name = "Quotation")]
struct Quotation {
    kind: &'static str,
    inner: Inner,
}

#[pymethods]
impl Quotation {
    /// 指定股票实时行情（与 Python 版同签名）
    #[pyo3(signature = (stock_codes, prefix=false))]
    fn real(
        &self,
        py: Python<'_>,
        stock_codes: &Bound<'_, PyAny>,
        prefix: bool,
    ) -> PyResult<Py<PyDict>> {
        let codes = parse_codes(stock_codes)?;
        let refs = as_refs(&codes);
        let out = py.allow_threads(|| match &self.inner {
            Inner::Sina(c) => runtime()
                .block_on(c.real(&refs, prefix))
                .map(SinaRows::from)
                .map(Rows::Sina),
            Inner::Tencent(c) => runtime()
                .block_on(c.real(&refs, prefix))
                .map(TencentRows::from)
                .map(Rows::Tencent),
            Inner::Hk(c) => runtime()
                .block_on(c.real(&refs, prefix))
                .map(HkRows::from)
                .map(Rows::Hk),
        });
        let rows = out.map_err(py_err)?;
        rows.into_pydict(py)
    }

    /// 与 `real` 等价（Python 版 `stocks()` 只是转发）
    #[pyo3(signature = (stock_codes, prefix=false))]
    fn stocks(
        &self,
        py: Python<'_>,
        stock_codes: &Bound<'_, PyAny>,
        prefix: bool,
    ) -> PyResult<Py<PyDict>> {
        self.real(py, stock_codes, prefix)
    }

    /// 全市场快照
    #[pyo3(signature = (prefix=false))]
    fn market_snapshot(&self, py: Python<'_>, prefix: bool) -> PyResult<Py<PyDict>> {
        let out = py.allow_threads(|| match &self.inner {
            Inner::Sina(c) => runtime()
                .block_on(c.market_snapshot(prefix))
                .map(SinaRows::from)
                .map(Rows::Sina),
            Inner::Tencent(c) => runtime()
                .block_on(c.market_snapshot(prefix))
                .map(TencentRows::from)
                .map(Rows::Tencent),
            Inner::Hk(_) => Err(easyquotation::Error::UnknownSource(
                "港股通道没有全市场快照（Python 版同样不可用），请用 stocks(codes)".to_string(),
            )),
        });
        let rows = out.map_err(|e| match e {
            easyquotation::Error::UnknownSource(msg) => PyNotImplementedError::new_err(msg),
            other => py_err(other),
        })?;
        rows.into_pydict(py)
    }

    /// 全市场快照（Python 版 `.all`，已废弃别名）
    #[getter]
    fn all(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        self.market_snapshot(py, false)
    }

    /// 带市场前缀的全市场快照（Python 版 `.all_market`）
    #[getter]
    fn all_market(&self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        self.market_snapshot(py, true)
    }

    /// 内置 A 股代码分批表（对应 Python 版 `BaseQuotation.stock_list` 实例属性）。
    ///
    /// `stock_monitor` 有两处直接读它：
    /// `data/fetcher.py::_fetch_a_stocks_parallel` 遍历所有批次并 `split(",")`，
    /// `core/data/market_data_adapter.py::stocks` 取第 0 批再按市场前缀筛选。
    /// 缺了这个属性，切换数据底座后会立刻 `AttributeError`，因此必须提供。
    ///
    /// 元素为「逗号分隔、带市场前缀」的请求串；分批大小对齐 Python 版
    /// `max_num`：sina=800 / tencent=60 / hkquote=800（港股前缀为 `r_hk{code}`）。
    /// 内置代码表是 Python 版 `stock_codes.conf` 的逐字节副本，故逐元素一致。
    #[getter]
    fn stock_list(&self) -> Vec<String> {
        let codes = easyquotation::load_stock_codes();
        let is_hk = matches!(&self.inner, Inner::Hk(_));
        let max_num = match &self.inner {
            Inner::Sina(_) => easyquotation::sina::MAX_NUM,
            Inner::Tencent(_) => easyquotation::tencent::MAX_NUM,
            Inner::Hk(_) => easyquotation::hkquote::MAX_NUM,
        };
        let prefixed: Vec<String> = codes
            .iter()
            .map(|code| {
                if is_hk {
                    format!("r_hk{code}")
                } else {
                    easyquotation::helpers::with_market_prefix(code)
                }
            })
            .collect();
        easyquotation::base::gen_request_batches(&prefixed, max_num)
    }

    /// 数据源名（便于排查）
    #[getter]
    fn source(&self) -> &'static str {
        self.kind
    }

    fn __repr__(&self) -> String {
        format!("<pyeasyquotation.Quotation source={}>", self.kind)
    }
}

/// `pyeasyquotation.use(source)`（与 Python 版 `easyquotation.use` 同名同义）
#[pyfunction(name = "use")]
fn use_source(source: &str) -> PyResult<Quotation> {
    match source {
        "sina" => Ok(Quotation {
            kind: "sina",
            inner: Inner::Sina(Sina::new().map_err(py_err)?),
        }),
        "qq" | "tencent" => Ok(Quotation {
            kind: "tencent",
            inner: Inner::Tencent(Tencent::new().map_err(py_err)?),
        }),
        "hkquote" => Ok(Quotation {
            kind: "hkquote",
            inner: Inner::Hk(HkStockClient::new().map_err(py_err)?),
        }),
        other => Err(PyNotImplementedError::new_err(format!(
            "不支持的数据源 {other}（支持 sina / tencent / qq / hkquote）"
        ))),
    }
}

// ────────────────────────────── 行集合 → dict ──────────────────────────────

enum Rows {
    Sina(SinaRows),
    Tencent(TencentRows),
    Hk(HkRows),
}

impl Rows {
    fn into_pydict(self, py: Python<'_>) -> PyResult<Py<PyDict>> {
        let dict = PyDict::new(py);
        match self {
            Rows::Sina(rows) => {
                for (key, q) in rows.0 {
                    dict.set_item(key, sina_quote_to_dict(py, &q)?)?;
                }
            }
            Rows::Tencent(rows) => {
                for (key, q) in rows.0 {
                    dict.set_item(key, tencent_quote_to_dict(py, &q)?)?;
                }
            }
            Rows::Hk(rows) => {
                for (key, q) in rows.0 {
                    dict.set_item(key, hk_quote_to_dict(py, &q)?)?;
                }
            }
        }
        Ok(dict.unbind())
    }
}

struct SinaRows(Vec<(String, SinaQuote)>);
struct TencentRows(Vec<(String, TencentQuote)>);
struct HkRows(Vec<(String, HkQuote)>);

impl From<HashMap<String, SinaQuote>> for SinaRows {
    fn from(m: HashMap<String, SinaQuote>) -> Self {
        Self(m.into_iter().collect())
    }
}
impl From<HashMap<String, TencentQuote>> for TencentRows {
    fn from(m: HashMap<String, TencentQuote>) -> Self {
        Self(m.into_iter().collect())
    }
}
impl From<HashMap<String, HkQuote>> for HkRows {
    fn from(m: HashMap<String, HkQuote>) -> Self {
        Self(m.into_iter().collect())
    }
}

/// 新浪源 → 与 Python 版完全一致的字典
///
/// 注意单位/类型的“历史包袱”，必须原样保留：
/// - `turnover` = 成交量(**手**)，int
/// - `volume`   = 成交额(**元**)，float（Python 版就是这么命名的）
fn sina_quote_to_dict(py: Python<'_>, q: &SinaQuote) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    d.set_item("name", &q.name)?;
    d.set_item("open", q.open)?;
    d.set_item("close", q.close)?;
    d.set_item("now", q.now)?;
    d.set_item("high", q.high)?;
    d.set_item("low", q.low)?;
    d.set_item("buy", q.buy)?;
    d.set_item("sell", q.sell)?;
    d.set_item("turnover", q.turnover)?;
    d.set_item("volume", q.volume)?;
    d.set_item("bid1_volume", q.bid1_volume)?;
    d.set_item("bid1", q.bid1)?;
    d.set_item("bid2_volume", q.bid2_volume)?;
    d.set_item("bid2", q.bid2)?;
    d.set_item("bid3_volume", q.bid3_volume)?;
    d.set_item("bid3", q.bid3)?;
    d.set_item("bid4_volume", q.bid4_volume)?;
    d.set_item("bid4", q.bid4)?;
    d.set_item("bid5_volume", q.bid5_volume)?;
    d.set_item("bid5", q.bid5)?;
    d.set_item("ask1_volume", q.ask1_volume)?;
    d.set_item("ask1", q.ask1)?;
    d.set_item("ask2_volume", q.ask2_volume)?;
    d.set_item("ask2", q.ask2)?;
    d.set_item("ask3_volume", q.ask3_volume)?;
    d.set_item("ask3", q.ask3)?;
    d.set_item("ask4_volume", q.ask4_volume)?;
    d.set_item("ask4", q.ask4)?;
    d.set_item("ask5_volume", q.ask5_volume)?;
    d.set_item("ask5", q.ask5)?;
    d.set_item("date", &q.date)?;
    d.set_item("time", &q.time)?;
    Ok(d.unbind())
}

/// 腾讯源 → 与 Python 版完全一致的字典（含中文键名）
fn tencent_quote_to_dict(py: Python<'_>, q: &TencentQuote) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    d.set_item("name", &q.name)?;
    d.set_item("code", &q.code)?;
    d.set_item("now", q.now)?;
    d.set_item("close", q.close)?;
    d.set_item("open", q.open)?;
    d.set_item("volume", q.volume)?;
    d.set_item("bid_volume", q.bid_volume)?;
    d.set_item("ask_volume", q.ask_volume)?;
    d.set_item("bid1", q.bid1)?;
    d.set_item("bid1_volume", q.bid1_volume)?;
    d.set_item("bid2", q.bid2)?;
    d.set_item("bid2_volume", q.bid2_volume)?;
    d.set_item("bid3", q.bid3)?;
    d.set_item("bid3_volume", q.bid3_volume)?;
    d.set_item("bid4", q.bid4)?;
    d.set_item("bid4_volume", q.bid4_volume)?;
    d.set_item("bid5", q.bid5)?;
    d.set_item("bid5_volume", q.bid5_volume)?;
    d.set_item("ask1", q.ask1)?;
    d.set_item("ask1_volume", q.ask1_volume)?;
    d.set_item("ask2", q.ask2)?;
    d.set_item("ask2_volume", q.ask2_volume)?;
    d.set_item("ask3", q.ask3)?;
    d.set_item("ask3_volume", q.ask3_volume)?;
    d.set_item("ask4", q.ask4)?;
    d.set_item("ask4_volume", q.ask4_volume)?;
    d.set_item("ask5", q.ask5)?;
    d.set_item("ask5_volume", q.ask5_volume)?;
    d.set_item("最近逐笔成交", &q.recent_ticks)?;
    // Python 版这里是 datetime 对象，不是字符串
    d.set_item("datetime", tencent_datetime(py, &q.datetime)?)?;
    d.set_item("涨跌", q.change)?;
    d.set_item("涨跌(%)", q.change_pct)?;
    d.set_item("high", q.high)?;
    d.set_item("low", q.low)?;
    d.set_item("价格/成交量(手)/成交额", &q.price_volume_amount)?;
    // Python 版是 `int(stock[36]) * 100`，类型必须是 int
    d.set_item("成交量(手)", q.deal_volume as i64)?;
    d.set_item("成交额(万)", q.turnover_amount)?;
    d.set_item("turnover", q.turnover)?;
    d.set_item("PE", q.pe)?;
    d.set_item("unknown", &q.unknown)?;
    d.set_item("high_2", q.high_2)?;
    d.set_item("low_2", q.low_2)?;
    d.set_item("振幅", q.amplitude)?;
    d.set_item("流通市值", q.float_market_cap)?;
    d.set_item("总市值", q.total_market_cap)?;
    d.set_item("PB", q.pb)?;
    d.set_item("涨停价", q.limit_up)?;
    d.set_item("跌停价", q.limit_down)?;
    d.set_item("量比", q.volume_ratio)?;
    d.set_item("委差", q.order_diff)?;
    d.set_item("均价", q.avg_price)?;
    d.set_item("市盈(动)", q.pe_dynamic)?;
    d.set_item("市盈(静)", q.pe_static)?;
    Ok(d.unbind())
}

/// `"20261029115000"` → Python `datetime.datetime(2026, 10, 29, 11, 50, 0)`
fn tencent_datetime(py: Python<'_>, raw: &str) -> PyResult<PyObject> {
    let dt = py.import("datetime")?.getattr("datetime")?;
    let parsed = dt.call_method1("strptime", (raw, "%Y%m%d%H%M%S"))?;
    Ok(parsed.unbind())
}

/// 港股源 → 与 Python 版完全一致的字典（驼峰键名）
fn hk_quote_to_dict(py: Python<'_>, q: &HkQuote) -> PyResult<Py<PyDict>> {
    let d = PyDict::new(py);
    d.set_item("lotSize", q.lot_size)?;
    d.set_item("name", &q.name)?;
    d.set_item("price", q.price)?;
    d.set_item("lastPrice", q.last_price)?;
    d.set_item("openPrice", q.open_price)?;
    d.set_item("amount", q.amount)?;
    d.set_item("now_1", q.now_1)?;
    d.set_item("now_2", q.now_2)?;
    d.set_item("volume_2", q.volume_2)?;
    d.set_item("date", &q.date)?;
    d.set_item("time", &q.time)?;
    d.set_item("Pchange", q.p_change)?;
    d.set_item("dtd", q.dtd)?;
    d.set_item("high", q.high)?;
    d.set_item("low", q.low)?;
    d.set_item("now_3", q.now_3)?;
    d.set_item("volume_3", q.volume_3)?;
    d.set_item("amountYuan", q.amount_yuan)?;
    d.set_item("Amp", q.amp)?;
    d.set_item("FFMCap", q.ffm_cap)?;
    d.set_item("MarketCap", q.market_cap)?;
    d.set_item("year_high", q.year_high)?;
    d.set_item("year_low", q.year_low)?;
    d.set_item("ODR", q.odr)?;
    d.set_item("turnover", q.turnover)?;
    d.set_item("lotSize_2", q.lot_size_2)?;
    d.set_item("FF", q.ff)?;
    d.set_item("TE", q.te)?;
    d.set_item("MA", q.ma)?;
    Ok(d.unbind())
}

// ────────────────────────────── 扩展能力（Python 版没有）──────────────────────────────

/// 东财暗盘资金：`{代码: 主力净流入(万元)}`
#[pyfunction]
#[pyo3(signature = (date=None))]
fn dark_trade_index(py: Python<'_>, date: Option<String>) -> PyResult<Py<PyDict>> {
    let em = Eastmoney::new().map_err(py_err)?;
    let out = py.allow_threads(|| runtime().block_on(em.dark_trade_index(date.as_deref())));
    let map = out.map_err(py_err)?;
    let d = PyDict::new(py);
    for (k, v) in map {
        d.set_item(k, v)?;
    }
    Ok(d.unbind())
}

/// 东财全市场明盘行情：`{代码: {name, price, change_pct, volume, amount}}`
#[pyfunction]
fn market_quotes(py: Python<'_>) -> PyResult<Py<PyDict>> {
    let em = Eastmoney::new().map_err(py_err)?;
    let out = py.allow_threads(|| runtime().block_on(em.market_quotes()));
    let map = out.map_err(py_err)?;
    let d = PyDict::new(py);
    for (code, q) in map {
        let row = PyDict::new(py);
        row.set_item("code", &q.code)?;
        row.set_item("name", &q.name)?;
        row.set_item("price", q.price)?;
        row.set_item("change_pct", q.change_pct)?;
        row.set_item("volume", q.volume)?;
        row.set_item("amount", q.amount)?;
        d.set_item(code, row)?;
    }
    Ok(d.unbind())
}

/// A 股 K 线：`{代码: [{date, open, close, high, low, volume}]}`
///
/// `period`: day/week/month；`adjust`: none/qfq/hfq
#[pyfunction]
#[pyo3(signature = (codes, period="day", adjust="qfq", count=250))]
fn kline_a_share(
    py: Python<'_>,
    codes: &Bound<'_, PyAny>,
    period: &str,
    adjust: &str,
    count: usize,
) -> PyResult<Py<PyDict>> {
    let period = match period.to_ascii_lowercase().as_str() {
        "day" => Period::Day,
        "week" => Period::Week,
        "month" => Period::Month,
        other => return Err(PyValueError::new_err(format!("period 不支持: {other}"))),
    };
    let adjust = match adjust.to_ascii_lowercase().as_str() {
        "none" | "" | "bfq" => Adjust::None,
        "qfq" => Adjust::Qfq,
        "hfq" => Adjust::Hfq,
        other => return Err(PyValueError::new_err(format!("adjust 不支持: {other}"))),
    };
    let code_list = parse_codes(codes)?;
    let refs = as_refs(&code_list);
    let client = KlineClient::new().map_err(py_err)?;

    let out = py.allow_threads(|| runtime().block_on(client.a_share(&refs, period, adjust, count)));
    let map = out.map_err(py_err)?;

    let d = PyDict::new(py);
    for (code, bars) in map {
        d.set_item(code, bars_to_pylist(py, &bars)?)?;
    }
    Ok(d.unbind())
}

/// A 股分钟 K 线：`{代码: [{date, open, close, high, low, volume}]}`
#[pyfunction]
#[pyo3(signature = (codes, scale=5, datalen=250))]
fn kline_minute(
    py: Python<'_>,
    codes: &Bound<'_, PyAny>,
    scale: u32,
    datalen: usize,
) -> PyResult<Py<PyDict>> {
    let code_list = parse_codes(codes)?;
    let refs = as_refs(&code_list);
    let client = KlineClient::new().map_err(py_err)?;

    let out = py.allow_threads(|| runtime().block_on(client.minute(&refs, scale, datalen)));
    let map = out.map_err(py_err)?;

    let d = PyDict::new(py);
    for (code, bars) in map {
        d.set_item(code, bars_to_pylist(py, &bars)?)?;
    }
    Ok(d.unbind())
}

fn bars_to_pylist(py: Python<'_>, bars: &[KlineBar]) -> PyResult<Py<PyList>> {
    let list = PyList::empty(py);
    for bar in bars {
        let row = PyDict::new(py);
        row.set_item("date", &bar.date)?;
        row.set_item("open", bar.open)?;
        row.set_item("close", bar.close)?;
        row.set_item("high", bar.high)?;
        row.set_item("low", bar.low)?;
        row.set_item("volume", bar.volume)?;
        list.append(row)?;
    }
    Ok(list.unbind())
}

/// 内置股票代码表（对应 Python 版 `helpers.get_stock_codes()`）
#[pyfunction]
fn stock_codes(py: Python<'_>) -> PyResult<Py<PyList>> {
    let list = PyList::empty(py);
    for code in easyquotation::load_stock_codes() {
        list.append(code)?;
    }
    Ok(list.unbind())
}

// ────────────────────────────── 模块定义 ──────────────────────────────

#[pymodule]
fn pyeasyquotation(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(use_source, m)?)?;
    m.add_class::<Quotation>()?;
    // 扩展能力
    m.add_function(wrap_pyfunction!(dark_trade_index, m)?)?;
    m.add_function(wrap_pyfunction!(market_quotes, m)?)?;
    m.add_function(wrap_pyfunction!(kline_a_share, m)?)?;
    m.add_function(wrap_pyfunction!(kline_minute, m)?)?;
    m.add_function(wrap_pyfunction!(stock_codes, m)?)?;
    Ok(())
}
