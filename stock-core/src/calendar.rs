//! 交易日历与市场时段（阶段 2 新增，纯逻辑模块，不含任何平台条件编译）。
//!
//! - `cn_offset()` / `hms()`：全 crate 唯一的 UTC+8 与静态时刻构造，供 `dark.rs`
//!   与时段判定共用，消除 core 内部第二套 +8。
//! - `HolidayCalendar`：可插拔节假日源。Python 真源 `_HOLIDAYS` 为空集，
//!   因此默认空表 = 与真源逐字一致（只跳周末）；用户可用 holidays.json 覆盖。
//! - `MarketSession`：对齐 `MarketManager.is_market_open()` 的闭区间时段判定。
//!
//! # 有意偏差（详见 docs/endpoint-contract.md 登记清单）
//! - 可插拔节假日源是新增能力，非对齐真源（真源为空集，无可对照基准）。
//! - `Lunch` 为单列变体，但 `is_open()` 布尔语义与 Python 完全一致。
//! - 时区统一 chrono UTC+8；Python 用本地时区 `datetime.now()`。
//! - `market_session` 的 `now` / `date` 均为 UTC+8，函数内不做时区换算。

use std::collections::HashSet;
use std::sync::OnceLock;

use chrono::{Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Utc};

// ── UTC+8 单一实现 ──────────────────────────────────────────

/// 全 crate 唯一的 UTC+8 实现（从 `dark.rs` 上提）。`pub(crate)` 供 core 内部复用。
pub(crate) fn cn_offset() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+8 偏移有效")
}

/// 编译期已知的静态时刻构造；仅此处允许 expect（不是 unwrap）。
pub(crate) fn hms(h: u32, m: u32, s: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, s).expect("静态时刻有效")
}

// ── 市场时段 ────────────────────────────────────────────────

/// 交易时段。`Lunch` 单列为有意细分，不改变开闭布尔语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarketSession {
    Morning,
    Lunch,
    Afternoon,
    Closed,
}

impl MarketSession {
    /// 与 Python `is_market_open()` 布尔语义逐字一致：Morning|Afternoon 为 true。
    pub fn is_open(self) -> bool {
        matches!(self, MarketSession::Morning | MarketSession::Afternoon)
    }

    /// UI 展示文案："开市·上午" / "午间休市" / "开市·下午" / "闭市"。
    pub fn as_str(self) -> &'static str {
        match self {
            MarketSession::Morning => "开市·上午",
            MarketSession::Lunch => "午间休市",
            MarketSession::Afternoon => "开市·下午",
            MarketSession::Closed => "闭市",
        }
    }
}

/// 判定交易时段。
/// - `date`：**显式注入的待判定交易日**，用于周末与节假日判定（键 `date.format("%Y-%m-%d")`）。
/// - `now`：**只使用 `now.time()`** 做时段判定；`now.date()` 不参与判定。
/// - 两者不一致时以 `date` 为准（让单测可分别控制「哪一天」与「几点」）。
/// - 时区契约：`now` 与 `date` 均须为 UTC+8 北京时间，本函数不做时区换算。
/// - 周末 / 节假日一律 `Closed`，优先于时段判定。
/// - 闭区间：`11:30:00 → Morning`、`15:00:00 → Afternoon`；`Lunch` 只覆盖开区间
///   `(11:30:00, 13:00:00)`。
pub fn market_session(
    now: NaiveDateTime,
    date: NaiveDate,
    holidays: &HashSet<String>,
) -> MarketSession {
    let key = date.format("%Y-%m-%d").to_string();
    let is_weekend = date.weekday().num_days_from_monday() >= 5;
    let t = now.time();
    // 用 Range/RangesInclusive::contains 表达闭/开区间，避免 `manual_range_contains`。
    // Morning / Afternoon 为闭区间（含 11:30:00 / 15:00:00）。Lunch 用左闭右开
    // [11:30:00, 13:00:00)：11:30:00 已被上方的 Morning 抢先匹配，故实际生效区间
    // 恰为开区间 (11:30:00, 13:00:00)，且对带纳秒的时刻同样精确。
    if is_weekend || holidays.contains(&key) {
        MarketSession::Closed
    } else if (hms(9, 15, 0)..=hms(11, 30, 0)).contains(&t) {
        MarketSession::Morning
    } else if (hms(13, 0, 0)..=hms(15, 0, 0)).contains(&t) {
        MarketSession::Afternoon
    } else if (hms(11, 30, 0)..hms(13, 0, 0)).contains(&t) {
        MarketSession::Lunch
    } else {
        MarketSession::Closed
    }
}

/// 便捷版（供无 chrono 依赖的 stock-app 调用）：内部用 `Utc::now()` → UTC+8，
/// holidays 由调用方显式注入。单测不覆盖（读系统时钟）。
pub fn market_session_now(holidays: &HashSet<String>) -> MarketSession {
    let now_cn = Utc::now().with_timezone(&cn_offset());
    market_session(now_cn.naive_local(), now_cn.date_naive(), holidays)
}

/// 便捷版：使用进程级默认节假日源，零参数、无需 chrono 类型。
pub fn market_session_now_default() -> MarketSession {
    market_session_now(default_holiday_calendar().as_set())
}

/// 当前 UTC+8 的 `"YYYY-MM-DD HH:MM:SS"`。
///
/// 供**无 chrono 依赖**的 `stock-app` 注入 `PipelineInput.now_cn`
/// （`quant::parse_now_cn` 按同一格式解析）。单测不覆盖（读系统时钟）。
pub fn now_cn_datetime_string() -> String {
    Utc::now()
        .with_timezone(&cn_offset())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// 当前 Unix 时间戳（秒，含小数），供 `PipelineInput.now_epoch` 注入。
///
/// 与真源 `time.time()` 同义；单测不覆盖（读系统时钟）。
pub fn now_epoch_seconds() -> f64 {
    Utc::now().timestamp_micros() as f64 / 1_000_000.0
}

/// 当前 UTC+8 年份（供 `config::holidays_for` 等按年查询使用）。
pub fn current_year_cn() -> i32 {
    Utc::now().with_timezone(&cn_offset()).year()
}

// ── 可插拔节假日源 ──────────────────────────────────────────

/// 格式严格 "YYYY-MM-DD" 的日期集合；空表 = 与 Python 真源逐字一致（只跳周末）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HolidayCalendar {
    dates: HashSet<String>,
}

/// `from_json_checked` 的结构化诊断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarJsonError {
    /// 整体 JSON 无法解析为字符串数组（含非数组 / 非字符串项）。
    InvalidJson(String),
    /// 第 `index` 项不是合法 "YYYY-MM-DD"。
    InvalidDate { index: usize, value: String },
}

/// `from_json_checked` 的返回值：日历本体 + 按顺序收集的诊断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolidayCalendarParse {
    pub calendar: HolidayCalendar,
    pub issues: Vec<CalendarJsonError>,
}

impl HolidayCalendar {
    pub fn empty() -> Self {
        Self {
            dates: HashSet::new(),
        }
    }

    /// 供单测/程序构造；逐项经 `normalize_date` 校验，非法项跳过。
    pub fn from_dates<I: IntoIterator<Item = String>>(dates: I) -> Self {
        let set: HashSet<String> = dates
            .into_iter()
            .filter_map(|s| normalize_date(s.as_str()))
            .collect();
        Self { dates: set }
    }

    /// 解析 JSON 字符串数组；非法 JSON / 非数组 / 非字符串项 / 非法日期 / 空文本 → 空集。
    /// 保留原签名以向后兼容；需要诊断时改用 [`Self::from_json_checked`]。
    pub fn from_json(text: &str) -> Self {
        Self::from_json_checked(text).calendar
    }

    /// 带诊断的解析：非法 JSON / 非数组 / 非字符串项给出 `InvalidJson`；
    /// 每一项非法日期给出 `InvalidDate { index, value }`，合法项照常收集。
    /// 损坏配置不再被静默吞掉，调用方可据此提示或拒绝启动。
    pub fn from_json_checked(text: &str) -> HolidayCalendarParse {
        match serde_json::from_str::<Vec<String>>(text) {
            Ok(items) => {
                let mut dates = HashSet::new();
                let mut issues = Vec::new();
                for (index, value) in items.into_iter().enumerate() {
                    match normalize_date(&value) {
                        Some(date) => {
                            dates.insert(date);
                        }
                        None => issues.push(CalendarJsonError::InvalidDate { index, value }),
                    }
                }
                HolidayCalendarParse {
                    calendar: HolidayCalendar { dates },
                    issues,
                }
            }
            Err(err) => HolidayCalendarParse {
                calendar: HolidayCalendar::empty(),
                issues: vec![CalendarJsonError::InvalidJson(err.to_string())],
            },
        }
    }

    /// 纯函数：返回该年份的合法节假日集合；未知年份 → 空集。
    pub fn for_year(&self, year: i32) -> HashSet<String> {
        let prefix = format!("{year:04}-");
        self.dates
            .iter()
            .filter(|dd| dd.starts_with(prefix.as_str()))
            .cloned()
            .collect()
    }

    /// **全量集合**，供 `recent_trade_dates` 消费（跨年回溯必须全量，不按当前年过滤）。
    pub fn as_set(&self) -> &HashSet<String> {
        &self.dates
    }

    pub fn contains_date(&self, date: NaiveDate) -> bool {
        self.dates.contains(&date.format("%Y-%m-%d").to_string())
    }

    /// 与 `is_empty` 成对，避免 `clippy::len_without_is_empty`。
    pub fn len(&self) -> usize {
        self.dates.len()
    }

    pub fn is_empty(&self) -> bool {
        self.dates.is_empty()
    }
}

/// 纯函数（自由函数版，便于离线单测）：从 JSON 文本解析指定年份节假日集合。
/// `json` 是**注入点**，不读文件、不读时钟。空/损坏/未知年份 → 空集。
pub fn holidays_for(year: i32, json: &str) -> HashSet<String> {
    HolidayCalendar::from_json(json).for_year(year)
}

/// 私有：严格校验 "YYYY-MM-DD"（长度 10 + 第 4/7 位 '-' + NaiveDate 可解析），
/// 返回规范化字符串（原样），非法返回 None。
fn normalize_date(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() == 10 && bytes[4] == b'-' && bytes[7] == b'-' {
        NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()
            .map(|_| s.to_string())
    } else {
        None
    }
}

// ── 进程级默认源（唯一的有状态点） ──────────────────────────

/// 进程级默认节假日源；由 `stock-app::main` 在所有路径注入一次。
static DEFAULT_CALENDAR: OnceLock<HolidayCalendar> = OnceLock::new();

/// 未设置默认源时复用的空表（独立 static，避免 `default_holiday_calendar()`
/// 抢先初始化 `DEFAULT_CALENDAR` 导致后续 `set_default_holiday_calendar` 失效）。
static EMPTY_CALENDAR: OnceLock<HolidayCalendar> = OnceLock::new();

/// 设置进程级默认节假日源；只生效一次。true = 本次设置生效，false = 已设置被忽略。
/// **单测禁止调用本函数**（避免全局状态污染）。
pub fn set_default_holiday_calendar(cal: HolidayCalendar) -> bool {
    DEFAULT_CALENDAR.set(cal).is_ok()
}

/// 未设置时返回 `HolidayCalendar::empty()`（默认空表，零偏差）。
pub fn default_holiday_calendar() -> &'static HolidayCalendar {
    DEFAULT_CALENDAR
        .get()
        .unwrap_or_else(|| EMPTY_CALENDAR.get_or_init(HolidayCalendar::empty))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn dt(day: NaiveDate, h: u32, m: u32, s: u32) -> NaiveDateTime {
        day.and_hms_opt(h, m, s).unwrap()
    }

    // ── T01 · 节假日源 ──

    #[test]
    fn holidays_for_filters_year() {
        let json = r#"["2026-01-01","2026-10-01","2025-12-31","bad","2026-13-01"]"#;
        let set = holidays_for(2026, json);
        assert_eq!(set.len(), 2);
        assert!(set.contains("2026-01-01"));
        assert!(set.contains("2026-10-01"));
        assert!(!set.contains("2025-12-31"));
        // 非法项被静默跳过
        assert_eq!(holidays_for(2025, json).len(), 1);
    }

    #[test]
    fn holidays_for_malformed_json_falls_back_empty() {
        for text in ["", "not json", "{}", "null", "[1, 2]", "[true]"] {
            assert!(
                holidays_for(2026, text).is_empty(),
                "文本 {text:?} 应回退空集"
            );
        }
    }

    #[test]
    fn holidays_for_unknown_year_is_empty() {
        let json = r#"["2026-01-01","2025-12-31"]"#;
        assert!(holidays_for(1999, json).is_empty());
        assert!(holidays_for(2030, json).is_empty());
    }

    #[test]
    fn holiday_calendar_roundtrip() {
        let dates = vec![
            "2026-01-01".to_string(),
            "2026-10-01".to_string(),
            "2025-12-31".to_string(),
        ];
        let cal = HolidayCalendar::from_dates(dates.clone());
        assert_eq!(cal.len(), 3);
        assert!(!cal.is_empty());
        assert_eq!(cal.as_set().len(), 3);
        // as_set() 是全量集合，跨年日期也在其中
        assert!(cal.as_set().contains("2025-12-31"));
        assert_eq!(cal.for_year(2026).len(), 2);
        assert!(cal.contains_date(d("2026-01-01")));
        assert!(!cal.contains_date(d("2026-01-02")));

        let text = serde_json::to_string(&dates).unwrap();
        assert_eq!(HolidayCalendar::from_json(&text), cal);
    }

    #[test]
    fn holiday_calendar_rejects_non_iso_dates() {
        let cal = HolidayCalendar::from_dates(vec![
            "2026-1-1".to_string(),
            "2026/01/01".to_string(),
            "2026-02-30".to_string(),
            "2026-01-01x".to_string(),
            "2026-01-01".to_string(),
        ]);
        assert_eq!(cal.len(), 1);
        assert!(cal.contains_date(d("2026-01-01")));
        assert!(HolidayCalendar::from_json(r#"["2026-02-30"]"#).is_empty());
    }

    #[test]
    fn from_json_checked_reports_malformed_json() {
        for text in ["", "not json", "{}", "null", "[1, 2]", "[true]"] {
            let parsed = HolidayCalendar::from_json_checked(text);
            assert!(parsed.calendar.is_empty(), "{text:?}");
            assert!(
                matches!(
                    parsed.issues.first(),
                    Some(CalendarJsonError::InvalidJson(_))
                ),
                "{text:?} 应给出 InvalidJson 诊断: {:?}",
                parsed.issues
            );
            // 兼容入口仍返回同样的空日历
            assert_eq!(HolidayCalendar::from_json(text), parsed.calendar);
        }
    }

    #[test]
    fn from_json_checked_reports_invalid_date_indices() {
        let text = r#"["2026-01-01","bad","2026-13-01","2026-02-30","2026-10-01"]"#;
        let parsed = HolidayCalendar::from_json_checked(text);
        assert_eq!(parsed.calendar.len(), 2);
        assert!(parsed.calendar.contains_date(d("2026-01-01")));
        assert!(parsed.calendar.contains_date(d("2026-10-01")));
        assert_eq!(
            parsed.issues,
            vec![
                CalendarJsonError::InvalidDate {
                    index: 1,
                    value: "bad".into()
                },
                CalendarJsonError::InvalidDate {
                    index: 2,
                    value: "2026-13-01".into()
                },
                CalendarJsonError::InvalidDate {
                    index: 3,
                    value: "2026-02-30".into()
                },
            ]
        );
        // 合法 JSON 无诊断
        let ok = HolidayCalendar::from_json_checked(r#"["2026-01-01"]"#);
        assert!(ok.issues.is_empty());
        assert_eq!(ok.calendar.len(), 1);
    }

    #[test]
    fn empty_calendar_is_noop() {
        let cal = HolidayCalendar::empty();
        assert!(cal.is_empty());
        assert_eq!(cal.len(), 0);
        assert!(cal.as_set().is_empty());
        assert!(cal.for_year(2026).is_empty());
        assert!(!cal.contains_date(d("2026-10-26")));
        assert_eq!(cal, HolidayCalendar::from_json(""));
        assert_eq!(cal, HolidayCalendar::default());
        // 默认空表 = 只跳周末，与 Python 真源一致
        let monday = d("2026-10-26");
        assert_eq!(
            market_session(dt(monday, 10, 0, 0), monday, cal.as_set()),
            MarketSession::Morning
        );
    }

    // ── T02 · 市场时段判定（§4.1 判定表 13 行逐条）──

    #[test]
    fn market_session_boundaries() {
        let date = d("2026-10-26"); // 周一，与 dark.rs 既有单测同一天
        let holidays: HashSet<String> = HashSet::new();
        let at = |h: u32, m: u32, s: u32| market_session(dt(date, h, m, s), date, &holidays);

        assert_eq!(at(9, 14, 0), MarketSession::Closed);
        assert_eq!(at(9, 14, 59), MarketSession::Closed);
        assert_eq!(at(9, 15, 0), MarketSession::Morning);
        assert_eq!(at(10, 0, 0), MarketSession::Morning);
        assert_eq!(at(11, 30, 0), MarketSession::Morning); // 闭区间终点，不可判 Lunch
        assert_eq!(at(11, 30, 1), MarketSession::Lunch);
        assert_eq!(at(11, 31, 0), MarketSession::Lunch);
        assert_eq!(at(12, 0, 0), MarketSession::Lunch);
        assert_eq!(at(12, 59, 59), MarketSession::Lunch);
        assert_eq!(at(13, 0, 0), MarketSession::Afternoon);
        assert_eq!(at(15, 0, 0), MarketSession::Afternoon); // 闭区间终点
        assert_eq!(at(15, 0, 1), MarketSession::Closed);
        assert_eq!(at(15, 1, 0), MarketSession::Closed);
    }

    #[test]
    fn market_session_weekend_closed() {
        let holidays: HashSet<String> = HashSet::new();
        let sunday = d("2026-10-25");
        assert_eq!(
            market_session(dt(sunday, 10, 0, 0), sunday, &holidays),
            MarketSession::Closed
        );
        let saturday = d("2026-10-24");
        assert_eq!(
            market_session(dt(saturday, 10, 0, 0), saturday, &holidays),
            MarketSession::Closed
        );
    }

    #[test]
    fn market_session_holiday_closed() {
        let mut holidays = HashSet::new();
        holidays.insert("2026-10-26".to_string());
        let date = d("2026-10-26");
        assert_eq!(
            market_session(dt(date, 10, 0, 0), date, &holidays),
            MarketSession::Closed
        );
        // 非节假日的另一交易日不受影响
        let other = d("2026-10-27");
        assert_eq!(
            market_session(dt(other, 10, 0, 0), other, &holidays),
            MarketSession::Morning
        );
    }

    #[test]
    fn market_session_is_open_matches_python() {
        assert!(MarketSession::Morning.is_open());
        assert!(MarketSession::Afternoon.is_open());
        assert!(!MarketSession::Lunch.is_open());
        assert!(!MarketSession::Closed.is_open());
        assert_eq!(MarketSession::Morning.as_str(), "开市·上午");
        assert_eq!(MarketSession::Lunch.as_str(), "午间休市");
        assert_eq!(MarketSession::Afternoon.as_str(), "开市·下午");
        assert_eq!(MarketSession::Closed.as_str(), "闭市");
    }

    #[test]
    fn market_session_uses_injected_date_not_now_date() {
        let holidays: HashSet<String> = HashSet::new();
        let monday = d("2026-10-26");
        let sunday = d("2026-10-25");
        // now 的日期是周日，但显式注入 date 为周一 → 按周一开盘
        assert_eq!(
            market_session(dt(sunday, 10, 0, 0), monday, &holidays),
            MarketSession::Morning
        );
        // now 的日期是周一，但注入 date 为周日 → 周末优先，Closed
        assert_eq!(
            market_session(dt(monday, 10, 0, 0), sunday, &holidays),
            MarketSession::Closed
        );
    }
}
