//! 开闭市刷新纯状态机（阶段 2 / S2-03，只交付纯逻辑，不接刷新循环）。
//!
//! 对齐 `stock_monitor/core/workers/refresh_worker.py` 的
//! `_last_market_open` / `_closing_data_fetched` / `_closing_data_date` /
//! `first_fetch_done` 与 `_get_pre_market_sleep_time()`。
//! 本模块不含线程、不含时钟、不含 IO、不含任何平台条件编译；所有时刻与日期全部参数注入。

use std::collections::HashSet;

use chrono::{Datelike, NaiveDate, NaiveDateTime};

use crate::calendar::{hms, market_session, MarketSession};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshAction {
    /// 正常取行情
    FetchQuotes,
    /// 闭市后仅取一次收盘数据
    FetchClosingOnce,
    /// 闭市且当日收盘已取，仅休眠
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshDecision {
    pub session: MarketSession,
    pub action: RefreshAction,
    pub sleep_secs: u64,
    /// 当前 `date` 的收盘数据是否已被标记取过（便于单测断言「只取一次」）
    pub closing_fetched: bool,
}

/// 纯状态：不含线程、不含时钟、不含 IO。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshState {
    last_market_open: Option<bool>,
    /// Some(d) 表示「d 日的收盘数据已成功取过」；跨日自然失效，等价于 Python 每日重置。
    closing_fetched_date: Option<NaiveDate>,
    /// Some(d) 表示已决策取 d 日收盘但结果尚未确认；成功/失败标记负责清除。
    closing_fetch_pending: Option<NaiveDate>,
    first_fetch_done: bool,
}

impl RefreshState {
    /// 等价 `Default`（`#[derive(Default)]` 已满足 `clippy::new_without_default`）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 核心决策（纯函数式状态转移）。顺序严格对齐 `refresh_worker.run` 146-183 行：
    /// 1) `session = market_session(now, date, holidays)`；`market_open = session.is_open()`
    /// 2) 若 `last_market_open == Some(true) && !market_open` → 重置收盘标志（开→闭转换）
    /// 3) 更新 `last_market_open = Some(market_open)`
    /// 4) `force_fetch = !first_fetch_done || manual`（首次/手动跳过闭市检查）
    /// 5) 开市或强制 → `FetchQuotes`，`sleep = base_interval_secs.clamp(1, 60)`；
    ///    闭市且非强制 → 未取过收盘则 `FetchClosingOnce` 并标记日期，否则 `Idle`；
    ///    `sleep = pre_market_sleep_secs(now, date, holidays)`
    pub fn decide(
        &mut self,
        now: NaiveDateTime,
        date: NaiveDate,
        holidays: &HashSet<String>,
        base_interval_secs: u64,
        manual: bool,
    ) -> RefreshDecision {
        let session = market_session(now, date, holidays);
        let market_open = session.is_open();

        if self.last_market_open == Some(true) && !market_open {
            self.closing_fetched_date = None;
            self.closing_fetch_pending = None;
        }
        self.last_market_open = Some(market_open);

        let force_fetch = !self.first_fetch_done || manual;

        if market_open || force_fetch {
            RefreshDecision {
                session,
                action: RefreshAction::FetchQuotes,
                sleep_secs: base_interval_secs.clamp(1, 60),
                closing_fetched: self.closing_fetched_date == Some(date),
            }
        } else {
            let sleep_secs = pre_market_sleep_secs(now, date, holidays);
            // 决策与成功标记分离：此处只登记“待确认”，真正“已取”由成功标记置位。
            // 待确认期间后续周期仍返回 Idle（保持“只取一次”的兼容语义）；
            // 取数失败时调用 mark_closing_fetch_failed()，下一周期即可重新触发。
            let already_fetched =
                self.closing_fetched_date == Some(date) || self.closing_fetch_pending == Some(date);
            if !already_fetched {
                self.closing_fetch_pending = Some(date);
            }
            RefreshDecision {
                session,
                action: if already_fetched {
                    RefreshAction::Idle
                } else {
                    RefreshAction::FetchClosingOnce
                },
                sleep_secs,
                closing_fetched: true,
            }
        }
    }

    /// 调用方在**成功取到行情后**调用（对齐 Python「仅成功才 first_fetch_done=True」）。
    /// 本轮刷新循环不接线，故该方法为预留 API（library crate 的 pub 项不触发 dead_code）。
    pub fn mark_quotes_fetched(&mut self) {
        self.first_fetch_done = true;
    }

    /// 调用方在**成功取到收盘数据后**调用：把待确认标记升级为当日已取。
    pub fn mark_closing_fetch_succeeded(&mut self, date: NaiveDate) {
        if self.closing_fetch_pending == Some(date) {
            self.closing_fetch_pending = None;
            self.closing_fetched_date = Some(date);
        }
    }

    /// 调用方在**收盘取数失败后**调用：清除待确认标记，使下一周期可再次触发 FetchClosingOnce。
    pub fn mark_closing_fetch_failed(&mut self) {
        self.closing_fetch_pending = None;
    }
}

/// 盘前/闭市休眠秒数，对齐 `_get_pre_market_sleep_time()`：
/// - 周末 → 60；**节假日 → 60（有意偏差，真源节假日为空集故无此分支）**
/// - `09:10:00 <= t < 09:15:00` → 5
/// - `12:55:00 <= t < 13:00:00` → 5
/// - 其余 → 60
pub fn pre_market_sleep_secs(
    now: NaiveDateTime,
    date: NaiveDate,
    holidays: &HashSet<String>,
) -> u64 {
    let key = date.format("%Y-%m-%d").to_string();
    let weekend = date.weekday().num_days_from_monday() >= 5;
    // 有意偏差：Python 未判节假日（因 `_HOLIDAYS` 为空集），Rust 显式处理。
    let holiday = holidays.contains(&key);
    let t = now.time();
    let near_open =
        (hms(9, 10, 0)..hms(9, 15, 0)).contains(&t) || (hms(12, 55, 0)..hms(13, 0, 0)).contains(&t);

    if weekend || holiday {
        60
    } else if near_open {
        5
    } else {
        60
    }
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

    fn monday() -> NaiveDate {
        d("2026-10-26")
    }

    #[test]
    fn open_to_closed_resets_closing_flag() {
        let mut state = RefreshState::new();
        state.mark_quotes_fetched(); // 模拟首次行情已成功，避免 force_fetch
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();

        // 前置：盘前 09:00 闭市先取一次收盘，令 closing_fetched_date = Some(date)。
        // 09:00 早于 9:15，market_session = Closed；mark_quotes_fetched() 已置
        // first_fetch_done = true，排除 force_fetch，故此处稳定返回 FetchClosingOnce。
        let pre_open = state.decide(dt(date, 9, 0, 0), date, &holidays, 5, false);
        assert_eq!(pre_open.session, MarketSession::Closed);
        assert_eq!(pre_open.action, RefreshAction::FetchClosingOnce);
        assert!(pre_open.closing_fetched);

        // 开市 10:00：上一次是闭→开，不触发 step 2 重置，
        // closing_fetched_date 仍为 Some(date)。
        let a = state.decide(dt(date, 10, 0, 0), date, &holidays, 5, false);
        assert_eq!(a.action, RefreshAction::FetchQuotes);
        assert_eq!(a.session, MarketSession::Morning);

        // 闭市 15:01 → 开→闭转换（last_market_open: Some(true) → false）触发
        // step 2 重置 closing_fetched_date = None，故能再取一次收盘。
        // 锁定作用：若删掉 step 2 重置，closing_fetched_date 仍是 Some(date)，
        // 此处将返回 Idle，本断言必须失败。
        let b = state.decide(dt(date, 15, 1, 0), date, &holidays, 5, false);
        assert_eq!(b.action, RefreshAction::FetchClosingOnce);
        assert!(b.closing_fetched);

        // 同一天再次闭市 → Idle
        let c = state.decide(dt(date, 15, 2, 0), date, &holidays, 5, false);
        assert_eq!(c.action, RefreshAction::Idle);
        assert!(c.closing_fetched);
    }

    #[test]
    fn closing_fetched_once_per_day() {
        let mut state = RefreshState::new();
        state.mark_quotes_fetched();
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();

        let a = state.decide(dt(date, 20, 0, 0), date, &holidays, 5, false);
        assert_eq!(a.action, RefreshAction::FetchClosingOnce);
        assert!(a.closing_fetched);
        let b = state.decide(dt(date, 20, 0, 1), date, &holidays, 5, false);
        assert_eq!(b.action, RefreshAction::Idle);
        assert!(b.closing_fetched);

        // 跨日自然失效：次日的收盘标志重新可用
        let next = d("2026-10-27");
        let c = state.decide(dt(next, 20, 0, 0), next, &holidays, 5, false);
        assert_eq!(c.action, RefreshAction::FetchClosingOnce);
    }

    #[test]
    fn lunch_does_not_consume_closing_flag() {
        let mut state = RefreshState::new();
        state.mark_quotes_fetched();
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();

        // 11:31 Lunch（闭市）→ 取一次收盘
        let a = state.decide(dt(date, 11, 31, 0), date, &holidays, 5, false);
        assert_eq!(a.session, MarketSession::Lunch);
        assert_eq!(a.action, RefreshAction::FetchClosingOnce);

        // 13:30 开市 → 正常取行情（不会因午休误判为「收盘已取」而跳过）
        let b = state.decide(dt(date, 13, 30, 0), date, &holidays, 5, false);
        assert_eq!(b.session, MarketSession::Afternoon);
        assert_eq!(b.action, RefreshAction::FetchQuotes);

        // 15:01 再次闭市 → 开→闭转换重置，收盘标志可再次触发
        let c = state.decide(dt(date, 15, 1, 0), date, &holidays, 5, false);
        assert_eq!(c.session, MarketSession::Closed);
        assert_eq!(c.action, RefreshAction::FetchClosingOnce);
    }

    #[test]
    fn failed_closing_fetch_retries_next_cycle() {
        let mut state = RefreshState::new();
        state.mark_quotes_fetched();
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();

        let a = state.decide(dt(date, 20, 0, 0), date, &holidays, 5, false);
        assert_eq!(a.action, RefreshAction::FetchClosingOnce);
        assert!(a.closing_fetched);

        // 取数失败：不置成功标记，下一周期必须再次触发。
        state.mark_closing_fetch_failed();
        let b = state.decide(dt(date, 20, 1, 0), date, &holidays, 5, false);
        assert_eq!(b.action, RefreshAction::FetchClosingOnce);

        // 仅在成功后落“已取”标记：再下一周期回到 Idle。
        state.mark_closing_fetch_succeeded(date);
        let c = state.decide(dt(date, 20, 2, 0), date, &holidays, 5, false);
        assert_eq!(c.action, RefreshAction::Idle);
        assert!(c.closing_fetched);
    }

    #[test]
    fn first_fetch_forces_quotes_when_closed() {
        let mut state = RefreshState::new(); // first_fetch_done = false
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();
        let decision = state.decide(dt(date, 20, 0, 0), date, &holidays, 5, false);
        assert_eq!(decision.session, MarketSession::Closed);
        assert_eq!(decision.action, RefreshAction::FetchQuotes);
        assert_eq!(decision.sleep_secs, 5);
    }

    #[test]
    fn manual_trigger_forces_quotes_when_closed() {
        let mut state = RefreshState::new();
        state.mark_quotes_fetched();
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();
        let decision = state.decide(dt(date, 20, 0, 0), date, &holidays, 5, true);
        assert_eq!(decision.action, RefreshAction::FetchQuotes);
    }

    #[test]
    fn pre_market_sleep_shortens_near_open() {
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();
        assert_eq!(
            pre_market_sleep_secs(dt(date, 9, 10, 0), date, &holidays),
            5
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 9, 14, 59), date, &holidays),
            5
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 12, 55, 0), date, &holidays),
            5
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 12, 59, 59), date, &holidays),
            5
        );
        // 窗口外一律 60
        assert_eq!(
            pre_market_sleep_secs(dt(date, 9, 9, 59), date, &holidays),
            60
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 9, 15, 0), date, &holidays),
            60
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 13, 0, 0), date, &holidays),
            60
        );
        assert_eq!(
            pre_market_sleep_secs(dt(date, 20, 0, 0), date, &holidays),
            60
        );
    }

    #[test]
    fn pre_market_sleep_weekend_and_holiday() {
        let holidays: HashSet<String> = HashSet::new();
        let sunday = d("2026-10-25");
        assert_eq!(
            pre_market_sleep_secs(dt(sunday, 9, 12, 0), sunday, &holidays),
            60
        );

        let mut with_holiday = HashSet::new();
        with_holiday.insert("2026-10-26".to_string());
        let date = monday();
        // 有意偏差：节假日显式降频到 60（Python 真源空集时无此分支）
        assert_eq!(
            pre_market_sleep_secs(dt(date, 9, 12, 0), date, &with_holiday),
            60
        );
    }

    #[test]
    fn open_interval_is_base_clamped() {
        let holidays: HashSet<String> = HashSet::new();
        let date = monday();
        let mut low = RefreshState::new();
        low.mark_quotes_fetched();
        let a = low.decide(dt(date, 10, 0, 0), date, &holidays, 0, false);
        assert_eq!(a.action, RefreshAction::FetchQuotes);
        assert_eq!(a.sleep_secs, 1); // 0 → 1

        let mut high = RefreshState::new();
        high.mark_quotes_fetched();
        let b = high.decide(dt(date, 10, 0, 0), date, &holidays, 999, false);
        assert_eq!(b.action, RefreshAction::FetchQuotes);
        assert_eq!(b.sleep_secs, 60); // 999 → 60
    }
}
