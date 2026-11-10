//! 阶段 5 · M10：HKEX 代码表解析、保序去重与拼音规则（A21 / A22 / A24）。
//!
//! # 行为基准（唯一基准是 Python 真源）
//!
//! - `fetcher.py:183-243` `_fetch_hk_stocks()`：`pd.read_excel(..., header=1)` 之后按**列位置**
//!   取前两列（不校验列名）；`len(df.columns) >= 2` 才解析；`pd.notna` 双字段校验；
//!   数字 → `str(int(code)).zfill(5)`、数字字符串 → `code.zfill(5)`、其余 `continue` 跳过；
//!   `name` 走 `str(name).strip()`，含 `-` 时取首段再 `strip()`；输出
//!   `{"code": f"hk{code}", "name": ...}`。
//! - `fetcher.py:245-253` `_deduplicate_stocks()`：按 `code` **保序去重**，首次出现者优先。
//! - `stock_updater.py:43-58`：`*ST` / `ST` 前缀剥离 → 去空格 → 全拼 / 缩写规则。本模块只暴露
//!   前缀剥离与 [`build_pinyin`]，后者薄包装阶段 2 已验收的 `pinyin::fallback_pinyin`。
//!
//! # 输入边界（B07 不接线）
//!
//! A21 的输入是**注入的解码后行列**（`&[HkRow]`），不是 xlsx 二进制。零新增 crate 下不引入
//! `zip` / `calamine` / `openpyxl` 等价物；xlsx 解码属 B07，交用户拍板。本模块零网络、
//! 零文件 IO、零写库、零真实时钟，只依赖 `std`。
//!
//! # 有意偏差（契约第十七节 17-15）
//!
//! - **繁简未转换，属有意偏差**：真源 `convert(s_name, "zh-hans")`（`zhconv`）在 Rust 侧
//!   零新增 crate 下不实现；golden 样本限定「已简体 / ASCII 名称」。`strip` / `-` 首段切分 /
//!   `hk` 前缀 / `zfill(5)` 仍与真源逐字符等价。
//! - Python `str.isdigit()` 另接受全角 / 上标等 Unicode 数字字符，本模块只认 ASCII 数字
//!   （与既有 `calc::clean_code` 同一口径，零新增 Unicode 表）。
//! - Python `str.strip()` 与 Rust `str::trim()` 在极少数非 White_Space 控制字符上不同；
//!   `str(float)` 在 `|x| >= 1e16` 或 `0 < |x| < 1e-4` 的科学计数法区间不同。二者均在
//!   golden 域（已简体 / ASCII 名称、五位数代码）之外。
//! - `HkCell::Float` 为 `NaN` 时按 `pd.notna == False` 跳过该行；为 `±inf` 时真源 `int()`
//!   抛 `OverflowError` 被外层 `except` 吞掉，本实现同样**中止解析并返回已收集部分**。
//!
//! # 重名避让（设计 §2.11 末尾）
//!
//! A22 的市场类型判定**直接复用** `crate::store::market_type_for`（由 `lib.rs` 既有
//! `pub use store::{... market_type_for ...}` 暴露为 `stock_core::market_type_for`）。本模块
//! **不定义同名 `pub fn`**，避免收口重导出时的 E0252；对拍口径见 golden C-30。

use std::collections::HashSet;

/// S-161 HKEX 全表条目的声明上限（10000），供 dry-run 调用方做出输出 / 内存保护。
///
/// 真源 `fetcher.py` **没有**该截断逻辑；本模块的纯函数（[`parse_hk_rows`] /
/// [`deduplicate_stocks`]）一律不应用此上限，以保持与真源逐值零 diff。该常量是公开 API，
/// 由 `lib.rs` 重导出，供 B 类 dry-run 侧自行决定是否使用。
pub const HKEX_MAX_STOCKS_LIMIT: usize = 10000;

/// S-162 注入的单元格值，对齐 pandas 读取 xlsx 后的 int / float / str / NaN 四类分支。
///
/// 对应真源 `fetcher.py:221-226` 的 `isinstance(code, (int, float))` /
/// `isinstance(code, str) and code.isdigit()` / `pd.notna` 判定。
#[derive(Debug, Clone, PartialEq)]
pub enum HkCell {
    /// 整数单元格（Python `int` / `numpy.int64`），走 `str(int(x)).zfill(5)`。
    Int(i64),
    /// 浮点单元格（Python `float` / `numpy.float64`）；`NaN` 的 `pd.notna` 为 False。
    Float(f64),
    /// 字符串单元格（Python `str`）；仅全 ASCII 数字时走 `zfill(5)`。
    Text(String),
    /// 空单元格（pandas `NaN` / `None`），`pd.notna` 为 False。
    Null,
}

/// S-163 注入的一行：按**列位置**取到的前两列（`df.columns[0]` / `df.columns[1]`）。
///
/// 真源不校验列名；`has_two_columns` 为真时，额外的列一律忽略。
#[derive(Debug, Clone, PartialEq)]
pub struct HkRow {
    /// 第一列：证券代码单元格。
    pub code: HkCell,
    /// 第二列：证券名称单元格。
    pub name: HkCell,
}

/// S-164 解析 / diff 的最小代码表记录。
///
/// `code` 形如 `hk00700`；`name` 为经 `strip` / `-` 首段切分后的名称（繁简未转换）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StockCode {
    /// 带 `hk` 前缀、代码部分左补零至 5 位的证券代码。
    pub code: String,
    /// 清洗后的证券名称。
    pub name: String,
}

/// S-165 对齐 `_fetch_hk_stocks()` 的行列解析（`fetcher.py:215-243`）。
///
/// - `has_two_columns == false` 对应 `len(df.columns) < 2`，**整表返回空**（`:216`）。
/// - 逐行 `pd.notna(code) && pd.notna(name)` 双字段校验，任一为 `Null` / `NaN` 则跳过（`:220`）。
/// - [`HkCell::Int`] / [`HkCell::Float`] → `str(int(x)).zfill(5)`（`:221-222`）；
///   [`HkCell::Text`] 且全为 ASCII 数字 → `s.zfill(5)`（`:223-224`）；其余跳过（`:225-226`）。
/// - 名称 `str(name).strip()`；含 ASCII `-` 时取 `split("-")[0]` 再 `strip()`（`:228-232`）。
/// - 输出 `code = format!("hk{code}")`（`:238`），按输入顺序保序返回。
///
/// 繁简转换（`zhconv`）未实现，属有意偏差；详见模块文档。
pub fn parse_hk_rows(rows: &[HkRow], has_two_columns: bool) -> Vec<StockCode> {
    if !has_two_columns {
        return Vec::new();
    }

    let mut stocks: Vec<StockCode> = Vec::new();
    for row in rows {
        if !cell_notna(&row.code) || !cell_notna(&row.name) {
            continue;
        }

        let normalized: Option<String> = match &row.code {
            HkCell::Int(value) => Some(py_zfill(&value.to_string(), 5)),
            HkCell::Float(value) => {
                if value.is_infinite() {
                    // 真源 `int(float('inf'))` 抛 OverflowError，被 :239-240 外层 except
                    // 吞掉并返回已收集部分；此处同样中止整轮解析。
                    break;
                }
                Some(py_zfill(&py_int_float_str(*value), 5))
            }
            HkCell::Text(value) => {
                if py_isdigit(value) {
                    Some(py_zfill(value, 5))
                } else {
                    None
                }
            }
            // `cell_notna` 已保证不会走到这里。
            HkCell::Null => None,
        };

        let code = match normalized {
            Some(code) => code,
            None => continue,
        };
        let name = clean_name(&py_str_cell(&row.name));
        stocks.push(StockCode {
            code: format!("hk{code}"),
            name,
        });
    }
    stocks
}

/// S-166 对齐 `_deduplicate_stocks()`（`fetcher.py:245-253`）：按 `code` 保序去重，首次出现者优先。
///
/// 同一代码后续出现的不同名称会被丢弃（与真源 `seen` set + `unique` list 行为一致）。
/// 返回新分配的 `Vec`，不修改入参。
pub fn deduplicate_stocks(stocks: &[StockCode]) -> Vec<StockCode> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut unique: Vec<StockCode> = Vec::new();
    for stock in stocks {
        if seen.insert(stock.code.clone()) {
            unique.push(stock.clone());
        }
    }
    unique
}

/// S-168 仅移除**开头**的 `*ST` / `ST` 前缀（`stock_updater.py:46-51`），大小写敏感、只剥一次。
///
/// 与真源一致：此步骤**不**去空格、不小写化（去空格与 `lazy_pinyin` 在 [`build_pinyin`]
/// 复用的 `pinyin::fallback_pinyin` 内完成）；名称中间的 `ST` 不动。
pub fn strip_st_prefix(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("*ST") {
        rest.to_string()
    } else if let Some(rest) = name.strip_prefix("ST") {
        rest.to_string()
    } else {
        name.to_string()
    }
}

/// S-169 薄包装 `crate::pinyin::fallback_pinyin(name)`，返回 `(全拼, 首字母缩写)`。
///
/// 阶段 2 已验收行为零改动：内部完成 `*ST`/`ST` 剥离、去空格、小写化；含 CJK 或空串时返回
/// `(None, None)`，非汉字串的缩写保守置 `None`。本函数**不**再调用 [`strip_st_prefix`]，
/// 避免双重剥离前缀改变语义。
pub fn build_pinyin(name: &str) -> (Option<String>, Option<String>) {
    crate::pinyin::fallback_pinyin(name)
}

/// 对齐 `pd.notna(cell)`：`Null` 与浮点 `NaN` 为 False，其余为 True。
fn cell_notna(cell: &HkCell) -> bool {
    match cell {
        HkCell::Null => false,
        HkCell::Float(value) => !value.is_nan(),
        HkCell::Int(_) | HkCell::Text(_) => true,
    }
}

/// 对齐 `str(cell)`；`Null` 分支由 [`cell_notna`] 保证不可达，`str(None)` 记为 "None"。
fn py_str_cell(cell: &HkCell) -> String {
    match cell {
        HkCell::Int(value) => value.to_string(),
        HkCell::Float(value) => py_str_float(*value),
        HkCell::Text(value) => value.clone(),
        HkCell::Null => "None".to_string(),
    }
}

/// 对齐 `str(float)`：整数值补 `.0`（`str(2024.0) == "2024.0"`），`inf` / `nan` 取 Python 拼写。
///
/// 极端量级（科学计数法区间）与 Python 不同，属模块文档登记的有意偏差，不在 golden 域内。
fn py_str_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf"
        } else {
            "inf"
        }
        .to_string();
    }
    let rendered = value.to_string();
    if rendered.contains('.') || rendered.contains('e') || rendered.contains('E') {
        rendered
    } else {
        format!("{rendered}.0")
    }
}

/// 对齐 `str(int(float))`：`int()` 向零取整，再以定点 0 位小数输出，规避浮点相等比较。
fn py_int_float_str(value: f64) -> String {
    let rendered = format!("{:.0}", value.trunc());
    if rendered == "-0" {
        "0".to_string()
    } else {
        rendered
    }
}

/// 对齐 `str.isdigit()` 的 ASCII 子集；空串为 False。
///
/// Python 另接受全角 / 上标等 Unicode 数字字符，零新增 crate 下不引入 Unicode 表，登记为偏差。
fn py_isdigit(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit())
}

/// 对齐 `str.zfill(width)`：符号位（ASCII `+` / `-`）保留在首位，其余补 `'0'`；长度足够则原样返回。
fn py_zfill(text: &str, width: usize) -> String {
    let length = text.chars().count();
    if length >= width {
        return text.to_string();
    }
    let padding = width - length;
    let (sign, digits) = if let Some(rest) = text.strip_prefix('-') {
        ("-", rest)
    } else if let Some(rest) = text.strip_prefix('+') {
        ("+", rest)
    } else {
        ("", text)
    };
    let mut out = String::with_capacity(width + sign.len());
    out.push_str(sign);
    out.push_str(&"0".repeat(padding));
    out.push_str(digits);
    out
}

/// 对齐 `str(name).strip()` + `convert(..., "zh-hans")` + 含 `-` 取首段再 `strip()`。
///
/// 繁简转换未实现（有意偏差）；`-` 切分仍逐字符等价：`split_once('-')` 的首段即
/// Python `s_name.split("-")[0]`。
fn clean_name(raw: &str) -> String {
    let stripped = raw.trim();
    if let Some((first, _)) = stripped.split_once('-') {
        first.trim().to_string()
    } else {
        stripped.to_string()
    }
}
