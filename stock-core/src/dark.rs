//! 暗盘资金统计（移植自 stock_monitor `services/dark_trade/calculator.py`
//! 与 `utils.py`）。

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{Datelike, Duration, NaiveDate, Utc};

// UTC+8 单一实现已上提到 calendar.rs（消除 core 内部第二套 +8），
// 故此处不再导入 FixedOffset，也不再保留私有 cn_offset()。
use crate::calendar::cn_offset;

/// 今天（北京时间）
pub fn today_cn() -> NaiveDate {
    Utc::now().with_timezone(&cn_offset()).date_naive()
}

/// 最近 N 个交易日（跳过周末与休市日），格式 `YYYYMMDD`，最新的在前
///
/// 与 Python 版一致：`_HOLIDAYS` 当前为空集，行为等同只跳过周末。
pub fn recent_trade_dates(n: usize, today: NaiveDate, holidays: &HashSet<String>) -> Vec<String> {
    let mut dates = Vec::with_capacity(n);
    let mut current = today;
    while dates.len() < n {
        let is_weekday = current.weekday().num_days_from_monday() < 5;
        let key = current.format("%Y-%m-%d").to_string();
        if is_weekday && !holidays.contains(&key) {
            dates.push(current.format("%Y%m%d").to_string());
        }
        current -= Duration::days(1);
    }
    dates
}

/// 便捷版：按北京时间取最近 N 个交易日（消费进程级默认节假日源）。
/// 默认源为空表时输出与改动前逐字一致（只跳周末）。
/// **必须传 `as_set()` 全量集合**，不可按 `today.year()` 过滤：1 月初回溯 5 个交易日
/// 会跨到上一年 12 月，若只取当年节假日会漏判。
pub fn recent_trade_dates_now(n: usize) -> Vec<String> {
    let today = today_cn();
    recent_trade_dates(
        n,
        today,
        crate::calendar::default_holiday_calendar().as_set(),
    )
}

/// 新增：显式注入日历源的组合函数，供单测与特殊调用方使用（时间/数据全参数化）。
pub fn recent_trade_dates_from_calendar(
    n: usize,
    today: NaiveDate,
    cal: &crate::calendar::HolidayCalendar,
) -> Vec<String> {
    recent_trade_dates(n, today, cal.as_set())
}

/// 全市场暗盘汇总
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MarketSummary {
    /// 近 3 日累计净流入为正的股票数
    pub inflow_3day_count: usize,
    /// 近 5 日净流入天数为正**超过 3 天**的股票数
    pub inflow_5day_gt3_count: usize,
    /// 全市场累计净流入（万元）
    pub total_inflow_wan: f64,
}

/// 自选股暗盘明细
#[derive(Debug, Clone, PartialEq)]
pub struct WatchlistDetail {
    pub code: String,
    pub name: String,
    /// 近 3 日累计净流入（万元）
    pub inflow_3day_wan: f64,
    /// 近 5 日净流入为正的天数
    pub inflow_5day_count: usize,
    /// 全部日期累计净流入（万元）
    pub total_inflow_wan: f64,
}

/// 暗盘统计结果
#[derive(Debug, Clone, PartialEq)]
pub struct DarkTradeStats {
    pub market_summary: MarketSummary,
    pub watchlist_details: Vec<WatchlistDetail>,
    /// 最近交易日 `YYYYMMDD`
    pub date: String,
}

/// 计算暗盘统计。
///
/// - `recent_dates`：交易日列表，最新在前（决定 3 日/5 日窗口）
/// - `history`：`{日期: {代码: 净流入(万元)}}`，缺失日期/代码按 0 处理
/// - `watchlist`：自选股代码（可带 `sh`/`sz`/`hk` 前缀，内部会清理）
/// - `names`：代码 → 名称（键可以是带前缀或清理后的代码）
///
/// 返回 `None` 表示没有可用交易日（对应 Python 版提前返回空壳）。
pub fn compute_dark_trade_stats(
    recent_dates: &[String],
    history: &HashMap<String, HashMap<String, f64>>,
    watchlist: &[String],
    names: &HashMap<String, String>,
) -> Option<DarkTradeStats> {
    let date = recent_dates.first()?.clone();

    // 全市场代码集合（去重后排序，保证累计顺序确定）
    let mut all_codes: BTreeSet<&str> = BTreeSet::new();
    for d in recent_dates {
        if let Some(m) = history.get(d) {
            all_codes.extend(m.keys().map(String::as_str));
        }
    }

    let mut inflow_3day_count = 0usize;
    let mut inflow_5day_gt3_count = 0usize;
    let mut total_inflow_wan = 0.0f64;

    for code in &all_codes {
        let daily = daily_nets(recent_dates, history, code);
        if daily.iter().take(3).sum::<f64>() > 0.0 {
            inflow_3day_count += 1;
        }
        if daily.iter().filter(|v| **v > 0.0).count() > 3 {
            inflow_5day_gt3_count += 1;
        }
        total_inflow_wan += daily.iter().sum::<f64>();
    }

    // 自选股（代码清理后去重）
    let mut seen = HashSet::new();
    let mut details: Vec<WatchlistDetail> = Vec::new();
    for raw in watchlist {
        let code = crate::calc::clean_code(raw);
        if !seen.insert(code.clone()) {
            continue;
        }
        let daily = daily_nets(recent_dates, history, &code);
        let inflow_3day_wan: f64 = daily.iter().take(3).sum();
        details.push(WatchlistDetail {
            name: names.get(&code).cloned().unwrap_or_else(|| code.clone()),
            code,
            inflow_3day_wan,
            inflow_5day_count: daily.iter().filter(|v| **v > 0.0).count(),
            total_inflow_wan: daily.iter().sum(),
        });
    }
    // Python 版按 inflow_3day_wan 降序（set 迭代顺序在并列时不稳定）；
    // 这里附加 code 升序，保证并列时结果确定
    details.sort_by(|a, b| {
        b.inflow_3day_wan
            .partial_cmp(&a.inflow_3day_wan)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.code.cmp(&b.code))
    });

    Some(DarkTradeStats {
        market_summary: MarketSummary {
            inflow_3day_count,
            inflow_5day_gt3_count,
            total_inflow_wan,
        },
        watchlist_details: details,
        date,
    })
}

/// 主界面「暗盘」列索引：`{纯代码: (当日净流入万元, 连续同向天数)}`。
///
/// `recent_dates` 最新在前，`history` 为 `{YYYYMMDD: {代码: 净流入(万元)}}`。
/// 连续流入记正数、连续流出记负数，符号中断即停止；口径与
/// `dark_trade/service.py::_fetch_history_and_update` 一致。
///
/// 与 [`compute_dark_trade_stats`] 共用同一份历史数据，避免调用方各处重写
/// 连续天数逻辑（历史上 `stock-app::model::fetch_dark_index` 曾复制过一份）。
pub fn consecutive_flow_index(
    recent_dates: &[String],
    history: &HashMap<String, HashMap<String, f64>>,
) -> HashMap<String, (f64, i32)> {
    let Some(today) = recent_dates.first().and_then(|d| history.get(d)) else {
        return HashMap::new();
    };
    let mut index = HashMap::with_capacity(today.len());
    for (code, &net) in today {
        let mut days = 0i32;
        if net > 0.0 {
            for d in recent_dates {
                if history
                    .get(d)
                    .and_then(|m| m.get(code))
                    .copied()
                    .unwrap_or(0.0)
                    > 0.0
                {
                    days += 1;
                } else {
                    break;
                }
            }
        } else if net < 0.0 {
            for d in recent_dates {
                if history
                    .get(d)
                    .and_then(|m| m.get(code))
                    .copied()
                    .unwrap_or(0.0)
                    < 0.0
                {
                    days -= 1;
                } else {
                    break;
                }
            }
        }
        index.insert(code.clone(), (net, days));
    }
    index
}

fn daily_nets(
    recent_dates: &[String],
    history: &HashMap<String, HashMap<String, f64>>,
    code: &str,
) -> Vec<f64> {
    recent_dates
        .iter()
        .map(|d| {
            history
                .get(d)
                .and_then(|m| m.get(code))
                .copied()
                .unwrap_or(0.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn trade_dates_skip_weekend() {
        // 2026-10-26 是周一；往前 5 个交易日 = 26,23,22,21,20
        let dates = recent_trade_dates(5, d("2026-10-26"), &HashSet::new());
        assert_eq!(
            dates,
            vec!["20261026", "20261023", "20261022", "20261021", "20261020"]
        );
    }

    #[test]
    fn trade_dates_from_sunday() {
        // 2026-10-25 周日 → 首个交易日是 10-23（周五）
        let dates = recent_trade_dates(3, d("2026-10-25"), &HashSet::new());
        assert_eq!(dates, vec!["20261023", "20261022", "20261021"]);
    }

    #[test]
    fn trade_dates_skip_holiday() {
        let mut holidays = HashSet::new();
        holidays.insert("2026-10-22".to_string());
        let dates = recent_trade_dates(3, d("2026-10-26"), &holidays);
        assert_eq!(dates, vec!["20261026", "20261023", "20261021"]);
    }

    #[test]
    fn stats_basic() {
        let dates: Vec<String> = ["20261028", "20261027", "20261026", "20261023", "20261022"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut history: HashMap<String, HashMap<String, f64>> = HashMap::new();
        history.insert(
            "20261028".into(),
            HashMap::from([("600519".to_string(), 100.0), ("000001".to_string(), -50.0)]),
        );
        history.insert(
            "20261027".into(),
            HashMap::from([("600519".to_string(), 200.0), ("000001".to_string(), 10.0)]),
        );
        history.insert(
            "20261026".into(),
            HashMap::from([("600519".to_string(), 300.0)]),
        );
        history.insert(
            "20261023".into(),
            HashMap::from([("600519".to_string(), -10.0)]),
        );
        history.insert(
            "20261022".into(),
            HashMap::from([("600519".to_string(), 5.0)]),
        );

        let stats = compute_dark_trade_stats(
            &dates,
            &history,
            &["sh600519".to_string(), "000001".to_string()],
            &HashMap::from([("600519".to_string(), "贵州茅台".to_string())]),
        )
        .unwrap();

        assert_eq!(stats.date, "20261028");
        // 600519: 3日 = 100+200+300 = 600 > 0；5日为正 4 天 → >3
        // 000001: 3日 = -50+10+0 = -40；5日为正 1 天
        assert_eq!(stats.market_summary.inflow_3day_count, 1);
        assert_eq!(stats.market_summary.inflow_5day_gt3_count, 1);
        // 总量 = 600 + (-10) + 5 + (-40) = 555
        assert!((stats.market_summary.total_inflow_wan - 555.0).abs() < 1e-9);

        assert_eq!(stats.watchlist_details.len(), 2);
        assert_eq!(stats.watchlist_details[0].code, "600519");
        assert_eq!(stats.watchlist_details[0].name, "贵州茅台");
        assert!((stats.watchlist_details[0].inflow_3day_wan - 600.0).abs() < 1e-9);
        assert_eq!(stats.watchlist_details[0].inflow_5day_count, 4);
        assert_eq!(stats.watchlist_details[1].code, "000001");
        // 无名称时回退为代码
        assert_eq!(stats.watchlist_details[1].name, "000001");
    }

    #[test]
    fn stats_empty_dates() {
        assert!(compute_dark_trade_stats(&[], &HashMap::new(), &[], &HashMap::new()).is_none());
    }

    #[test]
    fn consecutive_flow_index_sign_runs() {
        let dates: Vec<String> = ["20261028", "20261027", "20261026"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut history: HashMap<String, HashMap<String, f64>> = HashMap::new();
        history.insert(
            "20261028".into(),
            HashMap::from([
                ("600519".to_string(), 100.0),
                ("000001".to_string(), -50.0),
                ("000002".to_string(), 0.0),
            ]),
        );
        history.insert(
            "20261027".into(),
            HashMap::from([("600519".to_string(), 200.0), ("000001".to_string(), -10.0)]),
        );
        history.insert(
            "20261026".into(),
            HashMap::from([("600519".to_string(), 300.0), ("000001".to_string(), 5.0)]),
        );

        let idx = consecutive_flow_index(&dates, &history);
        assert_eq!(idx.get("600519"), Some(&(100.0, 3))); // 连续 3 日流入
        assert_eq!(idx.get("000001"), Some(&(-50.0, -2))); // 第 3 日转正后中断
        assert_eq!(idx.get("000002"), Some(&(0.0, 0))); // 零值不计数
        assert!(consecutive_flow_index(&[], &history).is_empty());
    }

    // ── 阶段 2 新增单测（交易日历消费）──

    #[test]
    fn recent_trade_dates_from_calendar_skips_holiday() {
        let cal = crate::calendar::HolidayCalendar::from_dates(vec!["2026-10-23".to_string()]);
        let dates = recent_trade_dates_from_calendar(3, d("2026-10-26"), &cal);
        assert_eq!(dates, vec!["20261026", "20261022", "20261021"]);
    }

    #[test]
    fn recent_trade_dates_from_calendar_crosses_year() {
        // 2026-01-05 是周一；回溯 5 个交易日会跨到 2025-12。
        // 若默认源按 today.year() 过滤，2025-12-31 会被误当作交易日（不跳过）。
        // 断言消费的是 as_set() 全量集合，跨年节假日仍生效。
        let cal = crate::calendar::HolidayCalendar::from_dates(vec!["2025-12-31".to_string()]);
        let dates = recent_trade_dates_from_calendar(5, d("2026-01-05"), &cal);
        assert_eq!(
            dates,
            vec!["20260105", "20260102", "20260101", "20251230", "20251229"]
        );
        assert!(!dates.iter().any(|x| x == "20251231"));
    }
}
