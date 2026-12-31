//! 行情轮询的休市闸门。
//!
//! 交易时段内正常取数；午间休市、收盘后继续观察 10 分钟（等收盘数据落定），
//! 超过宽限即停止行情类网络轮询；开盘时刻一到自动恢复。周末、节假日与
//! 开盘前（9:15 前）视为已闭市很久，直接暂停。这里只判断「现在该不该取数」，
//! 不改变 stock-core 里与 Python 对拍的 RefreshState / pre_market_sleep_secs。

use std::collections::HashSet;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};

/// 休市后继续轮询的宽限时间（秒）：闭市满 10 分钟后暂停。
pub(super) const CLOSE_GRACE_SECS: i64 = 600;

fn clock(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).expect("静态时刻有效")
}

/// 给定北京时间与交易日历，判断此刻是否应继续行情轮询。
///
/// - 开市（9:15–11:30、13:00–15:00，含边界）：继续。
/// - 午间休市：自 11:30 起 10 分钟内继续，之后暂停，13:00 恢复。
/// - 收盘后：自 15:00 起 10 分钟内继续（最后几笔行情/涨跌家数与暗盘收尾），之后暂停。
/// - 开盘前、周末、节假日：直接暂停。
pub(super) fn should_poll_market(
    now: NaiveDateTime,
    date: NaiveDate,
    holidays: &HashSet<String>,
) -> bool {
    use stock_core::{market_session, MarketSession};

    let session = market_session(now, date, holidays);
    if session.is_open() {
        return true;
    }
    // 取该时段的起点；只有当天确实开过市（不是周末/节假日）才可能还在宽限内。
    let close_at = match session {
        MarketSession::Lunch => date.and_time(clock(11, 30)),
        MarketSession::Closed => {
            let close = date.and_time(clock(15, 0));
            if now > close && market_session(close, date, holidays).is_open() {
                close
            } else {
                return false;
            }
        }
        // 开市已在上面返回；这里兜底防御。
        MarketSession::Morning | MarketSession::Afternoon => return true,
    };
    let elapsed = (now - close_at).num_seconds();
    (0..CLOSE_GRACE_SECS).contains(&elapsed)
}

/// 使用本机当前北京时间与进程级默认节假日表做判断（只读系统时钟）。
pub(super) fn should_poll_market_now() -> bool {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8 偏移有效");
    let now = chrono::Utc::now().with_timezone(&offset);
    should_poll_market(
        now.naive_local(),
        now.date_naive(),
        stock_core::default_holiday_calendar().as_set(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(date: &str, time: &str) -> (NaiveDateTime, NaiveDate) {
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        let time = NaiveTime::parse_from_str(time, "%H:%M:%S").unwrap();
        (date.and_time(time), date)
    }

    fn poll(date: &str, time: &str) -> bool {
        let (now, day) = at(date, time);
        should_poll_market(now, day, &HashSet::new())
    }

    // 2026-12-21 是周一，2026-12-19 是周六。
    const MON: &str = "2026-12-21";
    const SAT: &str = "2026-12-19";

    #[test]
    fn open_sessions_always_poll() {
        for time in ["09:15:00", "10:00:00", "11:30:00", "13:00:00", "15:00:00"] {
            assert!(poll(MON, time), "开市应继续轮询: {time}");
        }
    }

    #[test]
    fn lunch_pauses_after_ten_minutes_and_resumes_at_open() {
        assert!(poll(MON, "11:30:01"));
        assert!(poll(MON, "11:39:59"));
        assert!(!poll(MON, "11:40:00"));
        assert!(!poll(MON, "12:30:00"));
        assert!(!poll(MON, "12:59:59"));
        assert!(poll(MON, "13:00:00"));
    }

    #[test]
    fn after_close_keeps_polling_for_ten_minutes_then_pauses() {
        assert!(poll(MON, "15:00:01"));
        assert!(poll(MON, "15:09:59"));
        assert!(!poll(MON, "15:10:00"));
        assert!(!poll(MON, "15:30:00"));
        assert!(!poll(MON, "20:00:00"));
    }

    #[test]
    fn before_open_weekends_and_holidays_do_not_poll() {
        assert!(!poll(MON, "09:14:59"));
        assert!(!poll(MON, "08:00:00"));
        assert!(poll(MON, "09:15:00"));
        assert!(!poll(SAT, "10:00:00"));
        assert!(!poll(SAT, "13:30:00"));
        assert!(!poll(SAT, "15:05:00"));
        let (now, day) = at(MON, "10:00:00");
        let mut holidays = HashSet::new();
        holidays.insert(MON.to_string());
        assert!(!should_poll_market(now, day, &holidays));
    }

    #[test]
    fn holiday_does_not_inherit_a_close_grace() {
        let (now, day) = at("2026-12-22", "15:05:00");
        let mut holidays = HashSet::new();
        holidays.insert("2026-12-22".to_string());
        assert!(!should_poll_market(now, day, &holidays));
    }
}
