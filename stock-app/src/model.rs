//! 行模型与取数（复刻 stock_monitor 主窗口的 4/5 列布局）。
//!
//! 显示规则逐条对齐 `stock_monitor/ui/models/stock_model.py`：
//! - 名称：左对齐，前面带一个空格；港股名含 `:` 取冒号后、含 `-` 取横线前
//! - 价格：右对齐，两位小数
//! - 涨跌幅：右对齐，`+6.35%` 后补一个空格
//! - 封单：仅当任意一行为封板状态时才出现该列；文本 `封单量 + 空格`
//! - 暗盘流：`+2.0亿` / `-6014万` / `--`，按连续流入/流出天数换色

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use easyquotation::{HkStockClient, Tencent};
use stock_core::{calc, seal_info, SealInputs, SealKind, StockRecord};

// 阶段 3 新增取数类型（既有 2 行 import 一行不改；H6：stock-app 不命名 rusqlite 类型）
use easyquotation::{
    Adjust, DarkTradeRecord, Eastmoney, KlineBar, KlineClient, MarketQuote, Period,
};

// ── 与 Python 版一致的 UI 常量 ──────────────────────────────
pub const ROW_HEIGHT: f32 = 30.0;
pub const STATUS_BAR_HEIGHT: f32 = 3.0;
pub const COL_NAME: f32 = 90.0;
pub const COL_PRICE: f32 = 66.0;
pub const COL_CHANGE: f32 = 70.0;
pub const COL_SEAL: f32 = 70.0;
pub const COL_DARK: f32 = 78.0;
/// 表格宽度外预留（对应 Python 的 `table_width + 5`）
pub const WIDTH_PADDING: f32 = 5.0;
/// 高度外预留（对应 Python 的 `new_height + 5`）
pub const HEIGHT_PADDING: f32 = 5.0;
pub const FONT_SIZE: f32 = 13.0;

/// 暗盘列颜色（对应 stock_model.py）
pub const DARK_UP_STRONG: &str = "#CC0000";
pub const DARK_UP: &str = "#e74c3f";
pub const DARK_DOWN_STRONG: &str = "#145a32";
pub const DARK_DOWN: &str = "#27ae60";
pub const DARK_GRAY: &str = "#888888";
/// 封板行背景

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// 股票代码（带市场前缀），用于封单骤降提醒按股票追踪
    pub code: String,
    /// 已按港股规则裁剪、并带前导空格的显示名
    pub name_text: String,
    pub price_text: String,
    pub change_text: String,
    pub color_hex: &'static str,

    /// 封单显示（`"2k "`），无封板为空串
    pub seal_text: String,
    pub seal_kind: Option<SealKind>,
    /// 原始封单量（股），无封板为 0；供封单骤降提醒比较
    pub seal_volume: f64,
    /// 现价（元），供封单骤减预警的状态机计算
    pub now: f64,
    /// 累计成交量（股），供封单骤减预警计算窗口内成交量增量 ΔV
    pub cum_vol: f64,

    /// 暗盘显示（已含首尾空格），无数据为 `" -- "`
    pub dark_text: String,
    pub dark_color: &'static str,
}

impl Row {
    /// 整行背景（lbh 2026-11-30：涨停/跌停不再用粉色底色高亮，固定 None）
    #[allow(dead_code)]
    pub fn bg_hex(&self) -> Option<&'static str> {
        None
    }
}

/// 全市场涨跌家数（顶部 3px 状态条）
#[derive(Debug, Clone, Copy, Default)]
pub struct Breadth {
    pub up: usize,
    pub down: usize,
    pub flat: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub rows: Vec<Row>,
    /// 是否存在封板行（决定是否显示封单列）
    pub has_seal: bool,
    pub breadth: Breadth,
    pub elapsed_ms: u64,
    pub errors: Vec<String>,
}

/// 规范化用户输入（`600519` / `sh600519` / `sz000559` / `hk00700`）
///
/// 显式带 `sh` / `sz` / `bj` / `zz` 前缀时**保留该前缀**：
/// `sh000001`（上证指数）与 `sz000001`（平安银行）的 6 位数字相同，
/// 若丢掉前缀再交给 `with_market_prefix` 推断，上证指数会被误判成深市个股。
pub fn normalize_code(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("hk") {
        let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() || digits.len() > 5 {
            return None;
        }
        return Some(format!("hk{:0>5}", digits));
    }
    // 显式市场前缀优先，避免指数/个股代码撞车
    for market in ["sh", "sz", "bj", "zz"] {
        if let Some(rest) = lower.strip_prefix(market) {
            let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() != 6 {
                return None;
            }
            return Some(format!("{market}{digits}"));
        }
    }
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() != 6 {
        return None;
    }
    Some(easyquotation::helpers::with_market_prefix(&digits))
}

/// 暗盘索引：`{纯代码: (净流入万元, 连续天数)}`
pub type DarkIndex = HashMap<String, (f64, i32)>;

/// 拉取自选股行情（A 股/指数走腾讯，港股走腾讯 utf8 通道）
pub async fn fetch(codes: &[String], dark: &DarkIndex) -> Snapshot {
    let started = Instant::now();
    let mut snapshot = Snapshot::default();

    let mut a_codes = Vec::new();
    let mut hk_codes = Vec::new();
    for c in codes {
        if c.starts_with("hk") {
            hk_codes.push(c.clone());
        } else {
            a_codes.push(c.clone());
        }
    }

    // T8：A股与港股两路独立请求并行发出，取数耗时从 max(A,HK) 而非 A+HK。
    let a_fetch = async {
        if a_codes.is_empty() {
            return Ok(HashMap::new());
        }
        let refs: Vec<&str> = a_codes.iter().map(String::as_str).collect();
        let client = Tencent::new().map_err(|e| format!("A股/指数客户端: {e}"))?;
        client
            .real(&refs, true)
            .await
            .map_err(|e| format!("A股/指数: {e}"))
    };
    let hk_fetch = async {
        if hk_codes.is_empty() {
            return Ok(HashMap::new());
        }
        let bare: Vec<String> = hk_codes
            .iter()
            .map(|c| c.trim_start_matches("hk").to_string())
            .collect();
        let refs: Vec<&str> = bare.iter().map(String::as_str).collect();
        let client = HkStockClient::new().map_err(|e| format!("港股客户端: {e}"))?;
        client
            .real(&refs, false)
            .await
            .map_err(|e| format!("港股: {e}"))
    };
    let (a_res, hk_res) = tokio::join!(a_fetch, hk_fetch);
    let mut a_quotes: HashMap<String, easyquotation::TencentQuote> = HashMap::new();
    match a_res {
        Ok(map) => a_quotes = map,
        Err(e) => snapshot.errors.push(e),
    }
    let mut hk_quotes: HashMap<String, easyquotation::HkQuote> = HashMap::new();
    match hk_res {
        Ok(map) => hk_quotes = map,
        Err(e) => snapshot.errors.push(e),
    }

    for code in codes {
        let pure = pure_of(code);
        // 指数没有暗盘数据。注意 Python 版用的是 6 位代码黑名单（含 "000001"），
        // 会把平安银行(sz000001)也误当指数隐藏；这里按市场前缀判定，只排除真指数。
        let dark_entry = if is_index_code(code) {
            None
        } else {
            dark.get(&pure).copied()
        };
        let dark_text = format_dark(dark_entry);
        let dark_color = dark_color(dark_entry);

        if code.starts_with("hk") {
            let Some(q) = hk_quotes.get(&pure) else {
                continue;
            };
            let info = calc::price_info(Some(q.price), Some(q.last_price));
            let (price_text, change_text, color) = match info {
                Some(p) => (p.price, p.change, p.color),
                None => ("--".into(), "--".into(), calc::colors::NEUTRAL),
            };
            snapshot.rows.push(Row {
                code: code.clone(),
                name_text: format!(" {}", hk_display_name(&q.name)),
                price_text,
                // Python 版在涨跌幅末尾补一个空格（右对齐时会占位，影响观感）
                change_text: format!("{change_text} "),
                color_hex: color,
                seal_text: String::new(),
                seal_kind: None,
                seal_volume: 0.0,
                now: q.price,
                cum_vol: 0.0,
                dark_text,
                dark_color,
            });
        } else if let Some(q) = a_quotes.get(code) {
            let info = calc::price_info(Some(q.now), Some(q.close));
            let (price_text, change_text, color) = match info {
                Some(p) => (p.price, p.change, p.color),
                None => ("--".into(), "--".into(), calc::colors::NEUTRAL),
            };
            let (seal_vol, seal_kind) = seal_info(&SealInputs {
                now: q.now,
                high: q.high,
                low: q.low,
                bid1: q.bid1,
                ask1: q.ask1,
                bid1_volume: q.bid1_volume as f64,
                ask1_volume: q.ask1_volume as f64,
            });
            let seal_text = if seal_vol.is_empty() {
                String::new()
            } else {
                format!("{seal_vol} ")
            };
            // 原始封单量（股）：涨停取买一量，跌停取卖一量；非封板为 0。
            // TencentQuote.bid1_volume / ask1_volume 已 ×100（股），与 Python 版
            // seal_alert 的「股」口径一致，净撤离额 = 量 × 现价 单位为元。
            let seal_volume = match seal_kind {
                Some(SealKind::Up) => q.bid1_volume as f64,
                Some(SealKind::Down) => q.ask1_volume as f64,
                None => 0.0,
            };
            snapshot.has_seal |= seal_kind.is_some();
            let name = calc::corrected_name(code, &calc::display_name(code, Some(&q.name)));
            snapshot.rows.push(Row {
                code: code.clone(),
                name_text: format!(" {name}"),
                price_text,
                change_text: format!("{change_text} "),
                color_hex: color,
                seal_text,
                seal_kind,
                seal_volume,
                now: q.now,
                cum_vol: q.volume,
                dark_text,
                dark_color,
            });
        }
    }

    snapshot.elapsed_ms = started.elapsed().as_millis() as u64;
    snapshot
}

/// 全市场涨跌家数（口径与 `market_worker._calculate_stats` 一致）
///
/// 同一次全市场快照顺带产出股票目录记录，供 `StockStore` 落库后做代码/名称
/// 搜索，避免为建目录再发一次 5600 只的请求。这里用 `prefix=true` 取带市场
/// 前缀的键，保证 `sh000001`（上证指数）不会与 `sz000001`（平安银行）撞车。
pub async fn fetch_breadth() -> Option<(Breadth, Vec<StockRecord>)> {
    let sina = easyquotation::Sina::new().ok()?;
    let map = sina.market_snapshot(true).await.ok()?;
    let mut b = Breadth::default();
    let mut records = Vec::with_capacity(map.len());
    for (code, q) in &map {
        if !q.name.is_empty() {
            records.push(StockRecord::new(code.clone(), q.name.clone()));
        }
        // 跳过指数类聚合行
        if q.name.contains("指数") {
            continue;
        }
        // now/close 缺失或无成交时不参与统计
        if q.now <= 0.0 || q.close <= 0.0 {
            continue;
        }
        if q.now > q.close {
            b.up += 1;
        } else if q.now < q.close {
            b.down += 1;
        } else {
            b.flat += 1;
        }
        b.total += 1;
    }
    Some((b, records))
}

/// 取暗盘索引：今天 + 前 2 个交易日 → `(净流入, 连续天数)`
///
/// 连续天数计算已下沉到 `stock_core::consecutive_flow_index`，与
/// `compute_dark_trade_stats` 共用同一份历史数据结构，消除重复实现。
pub async fn fetch_dark_index() -> (DarkIndex, Option<String>) {
    let dates = stock_core::recent_trade_dates_now(3);
    if dates.is_empty() {
        return (HashMap::new(), None);
    }
    let Some(history) = fetch_dark_history(&dates).await else {
        return (HashMap::new(), None);
    };
    let index = stock_core::consecutive_flow_index(&dates, &history);
    (index, dates.first().cloned())
}

/// 【第十二轮】桌面 UI 专用容错版暗盘索引。
///
/// `fetch_dark_index()` 是 CLI / 统计的**严格口径**：3 个交易日必须全部取到，
/// 任一天空数据或任一次分页请求失败即整体返回空（`fetch_dark_history` 的
/// `_ => return None`）。桌面任务栏只要「最近一个有数据的交易日」的净流入，
/// 严格口径会把一次偶发失败放大成整列 `--`，且 `dark_secs` 默认 600s 才重试。
///
/// 本函数逐日独立取数：取最新可用日作为当日，缺失日跳过；连续天数只在
/// **无缺口**的连续日期段上计算。返回 `(索引, 日期, 备注)`，备注供设置界面
/// 如实标注数据完整度。CLI `--stats` / 产物 B / 产物 C 仍走严格版，语义零回退。
pub async fn fetch_dark_index_for_display() -> (DarkIndex, Option<String>, Option<String>) {
    let dates = stock_core::recent_trade_dates_now(3);
    if dates.is_empty() {
        return (HashMap::new(), None, Some("无可用交易日".to_string()));
    }
    let Some(em) = Eastmoney::new().ok() else {
        return (
            HashMap::new(),
            None,
            Some("东财客户端初始化失败".to_string()),
        );
    };
    let mut history: HashMap<String, HashMap<String, f64>> = HashMap::new();
    let mut failed = 0usize;
    for date in &dates {
        match em.dark_trade_index(Some(date.as_str())).await {
            Ok(map) if !map.is_empty() => {
                history.insert(date.clone(), map);
            }
            _ => failed += 1,
        }
    }
    let run = contiguous_dark_dates(&dates, &history);
    if run.is_empty() {
        return (
            HashMap::new(),
            None,
            Some("东财暗盘接口未返回数据".to_string()),
        );
    }
    let note = (failed > 0).then(|| format!("仅取到 {} / {} 个交易日", run.len(), dates.len()));
    let index = stock_core::consecutive_flow_index(&run, &history);
    (index, run.first().cloned(), note)
}

/// 从「按时间倒序的交易日」中取最长**前缀连续可用段**：先从最新可用日开始，
/// 遇到第一个缺失日立即停止，避免连续流入天数跨缺口累加。纯函数，可离线断言。
fn contiguous_dark_dates(
    dates: &[String],
    history: &HashMap<String, HashMap<String, f64>>,
) -> Vec<String> {
    let Some(start) = dates.iter().position(|d| history.contains_key(d)) else {
        return Vec::new();
    };
    dates[start..]
        .iter()
        .take_while(|d| history.contains_key(*d))
        .cloned()
        .collect()
}

/// 按交易日历拉取暗盘历史：`{YYYYMMDD: {纯代码: 净流入万元}}`
///
/// 任一天缺失即返回 `None`（与 Python 版「当天没生成则后续也没有」一致），
/// 供主界面 `fetch_dark_index`（3 日）与 CLI `fetch_dark_stats`（5 日）共用。
pub async fn fetch_dark_history(dates: &[String]) -> Option<HashMap<String, HashMap<String, f64>>> {
    let em = easyquotation::Eastmoney::new().ok()?;
    let mut history = HashMap::with_capacity(dates.len());
    for date in dates {
        match em.dark_trade_index(Some(date.as_str())).await {
            Ok(map) if !map.is_empty() => {
                history.insert(date.clone(), map);
            }
            _ => return None,
        }
    }
    Some(history)
}

/// 暗盘 3/5 日统计（CLI `--stats` 消费 `compute_dark_trade_stats`）
pub async fn fetch_dark_stats(
    watchlist: &[String],
    names: &HashMap<String, String>,
) -> Option<stock_core::DarkTradeStats> {
    let dates = stock_core::recent_trade_dates_now(5);
    if dates.is_empty() {
        return None;
    }
    let history = fetch_dark_history(&dates).await?;
    stock_core::compute_dark_trade_stats(&dates, &history, watchlist, names)
}

// ── 阶段 3 / S3-09：名称映射 + 产物 C / A 取数汇聚 ─────────────────

/// ★ S3-09：`{原码, clean_code(原码)} → name` 双键映射。
/// 对齐 `calculator.py:55-62` 的 `SELECT code, name FROM stocks`（同时存原始码
/// 与清理后的纯码，使带前缀 / 不带前缀的查询都能命中）。
pub fn build_name_map(records: &[stock_core::StockRecord]) -> HashMap<String, String> {
    let mut map: HashMap<String, String> = HashMap::with_capacity(records.len() * 2);
    for r in records {
        map.insert(r.code.clone(), r.name.clone());
        map.insert(stock_core::clean_code(&r.code), r.name.clone());
    }
    map
}

/// 只读打开 `db_path`（`StockStore::open_read_only`）；失败静默降级为空 Map，
/// 不 panic、不写库。**不改 `store.rs` 任何 SQL**（H1），不命名 rusqlite 类型（H6）。
pub fn load_name_map(db_path: &Path) -> HashMap<String, String> {
    let Ok(store) = stock_core::StockStore::open_read_only(db_path) else {
        return HashMap::new();
    };
    match store.all() {
        Ok(records) => build_name_map(&records),
        Err(_) => HashMap::new(),
    }
}

/// 产物 C 取数汇聚：`Eastmoney::dark_trades(Some(date))`（近 N 日）+ `market_quotes()`。
/// 任一步失败降级为 `None` / 空 Map，不 panic；历史某日失败按空数据处理。
#[allow(clippy::type_complexity)]
pub async fn fetch_dark_export_data(
    dates: &[String],
) -> Option<(
    Vec<DarkTradeRecord>,
    HashMap<String, MarketQuote>,
    Vec<(String, Vec<DarkTradeRecord>)>,
)> {
    let em = Eastmoney::new().ok()?;
    let today = dates.first()?;
    let mut today_records: Vec<DarkTradeRecord> = Vec::new();
    let mut history: Vec<(String, Vec<DarkTradeRecord>)> = Vec::with_capacity(dates.len());
    for d in dates {
        match em.dark_trades(Some(d.as_str())).await {
            Ok(recs) => {
                if d == today && !recs.is_empty() {
                    today_records = recs.clone();
                }
                history.push((d.clone(), recs));
            }
            Err(_) => history.push((d.clone(), Vec::new())),
        }
    }
    if today_records.is_empty() {
        return None;
    }
    let quotes = em.market_quotes().await.unwrap_or_default();
    Some((today_records, quotes, history))
}

/// 产物 A 取数：`KlineClient::a_share(codes, Period::Day, Adjust::Qfq, count)`
/// 对齐真源 `category=9 / offset=350`；失败返回空 Map。
pub async fn fetch_daily_bars(codes: &[String], count: usize) -> HashMap<String, Vec<KlineBar>> {
    let Ok(client) = KlineClient::new() else {
        return HashMap::new();
    };
    // 每只股票独立请求：数据层 a_share 遇一只失败会让整批为空，
    // 扫描/图表不应因某只停牌、退市或接口临时异常而丢失全部结果。
    let mut map = HashMap::new();
    for code in codes {
        if let Ok(part) = client
            .a_share(&[code.as_str()], Period::Day, Adjust::Qfq, count)
            .await
        {
            map.extend(part);
        }
    }
    map
}

/// 指数日线基准：指数没有除权复权问题，腾讯指数接口返回未带复权前缀的 `day`。
/// 单独走不复权通道，避免把它与个股的前复权请求混为一条取数语义。
pub async fn fetch_index_daily_bars(count: usize) -> Vec<KlineBar> {
    let Ok(client) = KlineClient::new() else {
        return Vec::new();
    };
    client
        .a_share(&["sh000001"], Period::Day, Adjust::None, count)
        .await
        .ok()
        .and_then(|mut map| map.remove("000001"))
        .unwrap_or_default()
}

/// 是否为指数代码（`sh000xxx` 上证系列 / `sz399xxx` 深证系列）
///
/// 与 Python 版 `_INDEX_CODES` 的**意图**一致，但按市场前缀判定，
/// 避免把 `sz000001`（平安银行）误判为 `sh000001`（上证指数）。
pub fn is_index_code(code: &str) -> bool {
    code.starts_with("sh000") || code.starts_with("sz399")
}

pub(crate) fn pure_of(code: &str) -> String {
    // 与 normalize_code 支持的前缀保持一致：sh/sz/hk/bj/zz 全部剥离。
    // 旧实现漏掉 bj/zz，导致北交所 / 中证代码的暗盘索引永远查不到（显示 --）。
    let lower = code.trim().to_ascii_lowercase();
    for prefix in ["sh", "sz", "hk", "bj", "zz"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return rest.to_string();
        }
    }
    lower
}

/// 港股名称显示：含 `:` 取冒号后，含 `-` 取横线前
fn hk_display_name(name: &str) -> String {
    if let Some((_, rest)) = name.split_once(':') {
        return rest.trim().to_string();
    }
    if let Some((head, _)) = name.split_once('-') {
        return head.trim().to_string();
    }
    name.to_string()
}

/// 暗盘显示文本（对应 stock_model.py 的格式化分支）
pub fn format_dark(entry: Option<(f64, i32)>) -> String {
    let Some((v, _)) = entry else {
        return " -- ".to_string();
    };
    let sign = if v >= 0.0 { "+" } else { "" };
    if v.abs() >= 10_000.0 {
        format!(" {sign}{:.1}亿 ", v / 10_000.0)
    } else if v.abs() >= 1_000.0 {
        format!(" {sign}{v:.0}万 ")
    } else {
        format!(" {sign}{v:.1}万 ")
    }
}

/// 暗盘颜色（对应 stock_model.py 的连续天数着色）
pub fn dark_color(entry: Option<(f64, i32)>) -> &'static str {
    let Some((v, days)) = entry else {
        return DARK_GRAY;
    };
    if v > 0.0 {
        if days >= 3 {
            DARK_UP_STRONG
        } else {
            DARK_UP
        }
    } else if v < 0.0 {
        if days <= -3 {
            DARK_DOWN_STRONG
        } else {
            DARK_DOWN
        }
    } else {
        DARK_GRAY
    }
}

/// 列宽（含封单列时多一列）。GPUI 窗口改用 columns_for_font，本函数保留为测试基准。
#[cfg(test)]
pub fn columns(has_seal: bool) -> Vec<f32> {
    columns_for_font(has_seal, FONT_SIZE as u8)
}

/// 大字号时按字号温和放大列宽；默认 13px 与 Python 版逐值一致。
/// 纯函数：不读字体文件、不读屏幕，便于离线断言。
pub fn columns_for_font(has_seal: bool, font_size: u8) -> Vec<f32> {
    let scale = if font_size > FONT_SIZE as u8 {
        1.0 + (font_size as f32 - FONT_SIZE) * 0.03
    } else {
        1.0
    };
    let mut cols = vec![COL_NAME * scale, COL_PRICE * scale, COL_CHANGE * scale];
    if has_seal {
        cols.push(COL_SEAL * scale);
    }
    cols.push(COL_DARK * scale);
    cols
}

/// 窗口尺寸（对应 `adjust_window_height`）。GPUI 窗口改用 main_window_size，本函数保留为测试基准。
#[cfg(test)]
pub fn window_size(rows: usize, has_seal: bool) -> (f32, f32) {
    let w: f32 = columns(has_seal).iter().sum::<f32>() + WIDTH_PADDING;
    let h = rows as f32 * ROW_HEIGHT + STATUS_BAR_HEIGHT + HEIGHT_PADDING;
    (w, h.max(STATUS_BAR_HEIGHT + HEIGHT_PADDING + ROW_HEIGHT))
}

/// 主窗高度上限：由调用方注入工作区可用高度（建议 80% 屏幕高），
/// 超出时窗口不再继续长高，超出行由 UI 的 ScrollArea 承载。
/// `max_height <= 0` 表示未知屏幕，此时退化为不限制。
#[cfg(test)]
pub fn window_size_capped(rows: usize, has_seal: bool, max_height: f32) -> (f32, f32) {
    let (w, h) = window_size(rows, has_seal);
    if max_height <= 0.0 {
        return (w, h);
    }
    (w, h.min(max_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 第十二轮：容错版暗盘取数的离线锁（零网络）──

    #[test]
    fn contiguous_dark_dates_stops_at_gap() {
        let dates: Vec<String> = ["20261112", "20261111", "20261110", "20261107"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let one_day = |v: f64| HashMap::from([("600519".to_string(), v)]);
        // 今日 + 昨日有数据，前日缺失，再往前一天有数据 → 不能跨缺口算 3 天。
        let history: HashMap<String, HashMap<String, f64>> = HashMap::from([
            ("20261112".to_string(), one_day(100.0)),
            ("20261111".to_string(), one_day(50.0)),
            ("20261107".to_string(), one_day(20.0)),
        ]);
        assert_eq!(
            contiguous_dark_dates(&dates, &history),
            vec!["20261112".to_string(), "20261111".to_string()]
        );
    }

    #[test]
    fn contiguous_dark_dates_falls_back_to_latest_available_day() {
        let dates: Vec<String> = ["20261112", "20261111", "20261110"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let history: HashMap<String, HashMap<String, f64>> = HashMap::from([(
            "20261111".to_string(),
            HashMap::from([("600519".to_string(), 100.0)]),
        )]);
        assert_eq!(
            contiguous_dark_dates(&dates, &history),
            vec!["20261111".to_string()]
        );
        assert!(contiguous_dark_dates(&dates, &HashMap::new()).is_empty());
    }

    #[test]
    fn dark_text_branches() {
        assert_eq!(format_dark(None), " -- ");
        assert_eq!(format_dark(Some((20_000.0, 1))), " +2.0亿 ");
        assert_eq!(format_dark(Some((-20_000.0, -1))), " -2.0亿 ");
        assert_eq!(format_dark(Some((-6_014_000.0, -1))), " -601.4亿 ");
        assert_eq!(format_dark(Some((-6014.0, -1))), " -6014万 ");
        assert_eq!(format_dark(Some((-56.1, -1))), " -56.1万 ");
        assert_eq!(format_dark(Some((475.0, 2))), " +475.0万 ");
    }

    #[test]
    fn dark_color_branches() {
        assert_eq!(dark_color(None), DARK_GRAY);
        assert_eq!(dark_color(Some((1.0, 0))), DARK_UP);
        assert_eq!(dark_color(Some((1.0, 3))), DARK_UP_STRONG);
        assert_eq!(dark_color(Some((-1.0, 0))), DARK_DOWN);
        assert_eq!(dark_color(Some((-1.0, -3))), DARK_DOWN_STRONG);
    }

    #[test]
    fn layout_matches_python() {
        // 与 measure_main_window.py 实测一致：4 列 90/66/70/78 + 5 = 309
        assert_eq!(columns(false), vec![90.0, 66.0, 70.0, 78.0]);
        assert_eq!(window_size(7, false), (309.0, 218.0));
        assert_eq!(columns(true), vec![90.0, 66.0, 70.0, 70.0, 78.0]);
    }

    #[test]
    fn large_font_widens_columns_and_height_is_capped() {
        assert_eq!(columns_for_font(false, 13), columns(false));
        let wide = columns_for_font(false, 32);
        assert!(wide[0] > COL_NAME);
        assert!(wide.iter().sum::<f32>() > columns(false).iter().sum::<f32>());
        // 高度上限由调用方注入；小列表不受影响，大列表被截断。
        assert_eq!(window_size_capped(7, false, 720.0), window_size(7, false));
        assert_eq!(window_size_capped(100, false, 720.0).1, 720.0);
        // 无屏幕信息（<=0）时不限制
        assert_eq!(window_size_capped(100, false, 0.0), window_size(100, false));
    }

    #[test]
    fn index_detection() {
        assert!(is_index_code("sh000001")); // 上证指数
        assert!(is_index_code("sh000300")); // 沪深300
        assert!(is_index_code("sz399001")); // 深证成指
        assert!(!is_index_code("sz000001")); // 平安银行（不是指数）
        assert!(!is_index_code("sh600000"));
        assert!(!is_index_code("hk00700"));
    }

    #[test]
    fn normalize_code_keeps_explicit_prefix() {
        // 回归：sh000001 曾因丢弃前缀被推断成 sz000001（上证指数 → 平安银行）
        assert_eq!(normalize_code("sh000001").as_deref(), Some("sh000001"));
        assert_eq!(normalize_code("sz000001").as_deref(), Some("sz000001"));
        assert_eq!(normalize_code("SH600519").as_deref(), Some("sh600519"));
        assert_eq!(normalize_code("600519").as_deref(), Some("sh600519"));
        assert_eq!(normalize_code("000559").as_deref(), Some("sz000559"));
        assert_eq!(normalize_code("hk700").as_deref(), Some("hk00700"));
        // bj / zz 前缀同样被 normalize_code 接受（回归锁）
        assert_eq!(normalize_code("bj430047").as_deref(), Some("bj430047"));
        assert_eq!(normalize_code("zz000001").as_deref(), Some("zz000001"));
        assert_eq!(normalize_code("123"), None);
        assert_eq!(normalize_code(""), None);
    }

    #[test]
    fn pure_of_strips_all_supported_prefixes() {
        // 暗盘索引键为纯 6 位代码；bj/zz 必须与 sh/sz/hk 一样可命中。
        assert_eq!(pure_of("sh600519"), "600519");
        assert_eq!(pure_of("sz000001"), "000001");
        assert_eq!(pure_of("hk00700"), "00700");
        assert_eq!(pure_of("BJ430047"), "430047");
        assert_eq!(pure_of("zz000001"), "000001");
        assert_eq!(pure_of("600519"), "600519");
        // 暗盘索引命中：北交所代码不再因 pure_of 漏剥前缀而显示 "--"
        let mut dark = DarkIndex::new();
        dark.insert("430047".to_string(), (100.0, 2));
        assert!(dark.contains_key(&pure_of("bj430047")));
        assert_eq!(
            format_dark(dark.get(&pure_of("bj430047")).copied()),
            " +100.0万 "
        );
    }

    #[test]
    fn hk_names() {
        assert_eq!(hk_display_name("腾讯控股-R"), "腾讯控股");
        assert_eq!(hk_display_name("小米集团-W"), "小米集团");
        assert_eq!(hk_display_name("hk:腾讯控股"), "腾讯控股");
        assert_eq!(hk_display_name("腾讯控股"), "腾讯控股");
    }

    // ── 阶段 3 / S3-09 新增单测（固定输入、内存 SQLite，不依赖用户机器文件）──

    #[test]
    fn build_name_map_has_both_raw_and_clean_keys() {
        let records = vec![
            StockRecord::new("sh600519", "贵州茅台"),
            StockRecord::new("sz000001", "平安银行"),
            StockRecord::new("hk00700", "腾讯控股"),
        ];
        let map = build_name_map(&records);
        // 对齐 calculator.py：raw_code 与 clean_code(raw_code) 都写入
        assert_eq!(map.get("sh600519").map(String::as_str), Some("贵州茅台"));
        assert_eq!(map.get("600519").map(String::as_str), Some("贵州茅台"));
        assert_eq!(map.get("sz000001").map(String::as_str), Some("平安银行"));
        assert_eq!(map.get("000001").map(String::as_str), Some("平安银行"));
        assert_eq!(map.get("hk00700").map(String::as_str), Some("腾讯控股"));
        assert_eq!(map.get("00700").map(String::as_str), Some("腾讯控股"));
        assert_eq!(map.len(), 6);
    }

    #[test]
    fn build_name_map_from_in_memory_store() {
        let store = stock_core::StockStore::open_in_memory().unwrap();
        store
            .upsert_stocks(&[
                StockRecord::new("sh600000", "浦发银行"),
                StockRecord::new("sz000002", "万科A"),
            ])
            .unwrap();
        let map = build_name_map(&store.all().unwrap());
        assert_eq!(map.get("sh600000").map(String::as_str), Some("浦发银行"));
        assert_eq!(map.get("600000").map(String::as_str), Some("浦发银行"));
        assert_eq!(map.get("000002").map(String::as_str), Some("万科A"));
    }

    #[test]
    fn load_name_map_missing_file_degrades_to_empty() {
        // 不读用户机器上的任何真实文件：合成一个必定不存在的路径
        let missing = Path::new("stage3_definitely_missing_dir/no_such_stocks.db");
        assert!(load_name_map(missing).is_empty());
        // 空目录 / 空记录同样安全
        assert!(build_name_map(&[]).is_empty());
    }

    #[test]
    fn build_name_map_keeps_unparseable_code_as_is() {
        // 前缀后非全数字时 clean_code 原样返回，双键退化为单键，不产生半截代码
        let records = vec![StockRecord::new("shXYZ123", "占位名称")];
        let map = build_name_map(&records);
        assert_eq!(map.get("shXYZ123").map(String::as_str), Some("占位名称"));
        assert_eq!(map.len(), 1);
    }
}
