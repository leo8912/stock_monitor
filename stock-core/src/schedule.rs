//! 收盘窗口与防重纯状态机（阶段 3 / S3-01、S3-07 的纯逻辑部分）。
//!
//! 对齐 Python 真源 `services/close_export_scheduler.py`：
//! - 窗口 15:05:00..=15:30:00（闭区间）、北京时间 UTC+8、周末跳过（无节假日判断）
//! - `_last_export_date`（`YYYYMMDD`）防重、`_export_lock.acquire(blocking=False)` 防并发
//! - 仅当 `mark_exported && 至少一个文件产出` 才标记当天；全部失败窗口内可重试
//! - `trigger_now` 用 `mark_exported=False`，不阻止 15:05 的完整收盘导出
//!
//! # 有意偏差（Q-E，见 docs/endpoint-contract.md 转交清单）
//! 真源 `_execute_export` 只收集 `str`/`list[str]`，推送任务返回 `bool` 不计入
//! `exported_files`，导致「只有推送成功」时误报 `所有导出任务均失败`。
//! 本模块用 [`TaskOutcome`] 区分「文件产出」与「推送构造」，[`summarize_outcomes`]
//! 只按导出类任务判定 `all_export_tasks_failed`，不复刻该误报。
//!
//! # 新增能力，无可对拍基准
//! 可插拔 `holidays` 参数：默认空表 = 与真源逐字一致（只跳周末）；非空集合
//! 属新增能力（Q-C）。本轮接线层固定传空表。
//!
//! 模块内**不含线程、不含 IO、不读系统时钟**（仅 [`should_export_now`] 与
//! [`default_date_ymd`] 两个便捷函数读 `Utc::now()`，且不纳入离线单测）。

use std::collections::HashSet;

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Utc};

use crate::calendar::{cn_offset, hms};

/// 收盘窗口起点（对齐 `close_export_scheduler.py:181`）
pub const CLOSE_WINDOW_START_HMS: (u32, u32, u32) = (15, 5, 0);
/// 收盘窗口终点（对齐 `close_export_scheduler.py:182`）
pub const CLOSE_WINDOW_END_HMS: (u32, u32, u32) = (15, 30, 0);
/// 调度检查间隔（对齐 `_check_interval_ms=60000`；本轮不启后台循环，仅登记）
pub const CHECK_INTERVAL_SECS: u64 = 60;

/// 闭区间窗口 `[15:05:00, 15:30:00]`（真源 `start <= t <= end`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseWindow {
    pub start: NaiveTime,
    pub end: NaiveTime,
}

impl CloseWindow {
    /// 15:05:00 ..= 15:30:00；内部用 `hms()` 构造静态时刻，不读时钟。
    pub fn close_default() -> Self {
        Self {
            start: hms(
                CLOSE_WINDOW_START_HMS.0,
                CLOSE_WINDOW_START_HMS.1,
                CLOSE_WINDOW_START_HMS.2,
            ),
            end: hms(
                CLOSE_WINDOW_END_HMS.0,
                CLOSE_WINDOW_END_HMS.1,
                CLOSE_WINDOW_END_HMS.2,
            ),
        }
    }

    /// 闭区间判定（含两个端点）。
    pub fn contains(&self, t: NaiveTime) -> bool {
        self.start <= t && t <= self.end
    }
}

/// 跳过原因（覆盖需求池 10 个场景）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// `close_export_enabled=false` 且非手动触发
    Disabled,
    Weekend,
    /// 新增能力：节假日集合命中（默认空表时不会发生）
    Holiday,
    OutsideWindow,
    AlreadyExported,
    InFlight,
}

/// 收盘导出判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportDecision {
    /// 执行任务链；手动触发为 `false`（对齐 `trigger_now`）
    Run {
        mark_exported: bool,
    },
    Skip(SkipReason),
}

/// 主函数：收盘窗口与防重判定（纯函数，全部参数注入，不读系统时钟）。
///
/// - `now` / `date`：均为 **UTC+8** 语义，由调用方用 `cn_offset()` 换算好；函数内不做时区换算
/// - `date` 用于周末 / 节假日 / 防重判定；`now` 只使用 `now.time()` 做窗口判定
/// - `holidays`：键 `"YYYY-MM-DD"`；接线层固定传空表（Q-C）
/// - `last_export_date`：`Some("YYYYMMDD")` 表示今日已标记
/// - `in_flight`：并发锁占用；优先级最高，手动触发也受其约束
/// - `enabled`：`close_export_enabled`；`manual`：`true` = `trigger_now`
///
/// 判定顺序：`InFlight` → `manual` → `Disabled` → 周末 → 节假日 → 窗口 → 已导出 → `Run`。
///
/// 8 个参数由设计 §3.1 定死（全部注入以保证离线可测），故显式允许
/// `clippy::too_many_arguments`，不改动签名。
#[allow(clippy::too_many_arguments)]
pub fn should_export(
    now: NaiveDateTime,
    date: NaiveDate,
    last_export_date: Option<&str>,
    holidays: &HashSet<String>,
    window: &CloseWindow,
    in_flight: bool,
    enabled: bool,
    manual: bool,
) -> ExportDecision {
    // 并发锁优先于一切（对齐 `_export_lock.acquire(blocking=False)` 失败即跳过）
    if in_flight {
        return ExportDecision::Skip(SkipReason::InFlight);
    }
    // 手动触发：跳过 Disabled / 周末 / 节假日 / 窗口 / 已导出判定，且不置位
    if manual {
        return ExportDecision::Run {
            mark_exported: false,
        };
    }
    if !enabled {
        return ExportDecision::Skip(SkipReason::Disabled);
    }
    // 周末用显式注入的 date 判定（与阶段 2 `market_session` 惯例一致）
    if date.weekday().num_days_from_monday() >= 5 {
        return ExportDecision::Skip(SkipReason::Weekend);
    }
    let holiday_key = date.format("%Y-%m-%d").to_string();
    if holidays.contains(&holiday_key) {
        // 新增能力，无可对拍基准：真源 `_HOLIDAYS` 为空集，只跳周末
        return ExportDecision::Skip(SkipReason::Holiday);
    }
    if !window.contains(now.time()) {
        return ExportDecision::Skip(SkipReason::OutsideWindow);
    }
    let today_ymd = date.format("%Y%m%d").to_string();
    if last_export_date.is_some_and(|d| d == today_ymd.as_str()) {
        return ExportDecision::Skip(SkipReason::AlreadyExported);
    }
    ExportDecision::Run {
        mark_exported: true,
    }
}

/// 当前 UTC+8 日期字符串 `"YYYYMMDD"`（便捷函数，内部读时钟，不纳入离线单测）。
pub fn default_date_ymd() -> String {
    Utc::now()
        .with_timezone(&cn_offset())
        .format("%Y%m%d")
        .to_string()
}

/// 便捷版（供无 chrono 依赖的 `stock-app` 调用）：内部 `Utc::now()` → `cn_offset()`。
///
/// 手动触发时忽略窗口 / 周末 / 节假日 / 已导出判定；不纳入离线单测。
pub fn should_export_now(
    state: &CloseExportState,
    holidays: &HashSet<String>,
    enabled: bool,
    manual: bool,
) -> ExportDecision {
    let now_cn = Utc::now().with_timezone(&cn_offset());
    state.check(
        now_cn.naive_local(),
        now_cn.date_naive(),
        holidays,
        &CloseWindow::close_default(),
        enabled,
        manual,
    )
}

/// 纯状态：不含线程、不含时钟、不含 IO（对齐 Q2「独立第二个循环」）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloseExportState {
    /// `"YYYYMMDD"`；`None` 表示今日未标记
    last_export_date: Option<String>,
    in_flight: bool,
}

impl CloseExportState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_export_date(&self) -> Option<&str> {
        self.last_export_date.as_deref()
    }

    pub fn is_in_flight(&self) -> bool {
        self.in_flight
    }

    /// 委托 [`should_export`]，注入自身的 `last_export_date` / `in_flight`。
    pub fn check(
        &self,
        now: NaiveDateTime,
        date: NaiveDate,
        holidays: &HashSet<String>,
        window: &CloseWindow,
        enabled: bool,
        manual: bool,
    ) -> ExportDecision {
        should_export(
            now,
            date,
            self.last_export_date.as_deref(),
            holidays,
            window,
            self.in_flight,
            enabled,
            manual,
        )
    }

    /// 对齐 `_export_lock.acquire(blocking=False)`：占用成功 `true`，已在执行 `false`。
    pub fn try_begin(&mut self) -> bool {
        if self.in_flight {
            return false;
        }
        self.in_flight = true;
        true
    }

    /// 对齐 `finally: self._export_lock.release()`。
    pub fn end(&mut self) {
        self.in_flight = false;
    }

    /// 对齐 `_mark_exported`：仅当 `mark_exported && files_produced > 0` 才置位当日日期；
    /// 返回是否真的置位。全部失败 → 不置位 → 窗口内每 60s 可重试。
    pub fn mark_exported(
        &mut self,
        date: NaiveDate,
        files_produced: usize,
        mark_exported: bool,
    ) -> bool {
        if !mark_exported || files_produced == 0 {
            return false;
        }
        self.last_export_date = Some(date.format("%Y%m%d").to_string());
        true
    }

    /// 跨日重置（对齐 `service.py::_close_export_date` 每日重置语义，但只用于本状态机）。
    /// 返回是否发生了重置。
    pub fn reset_if_new_day(&mut self, date: NaiveDate) -> bool {
        let today_ymd = date.format("%Y%m%d").to_string();
        let needs_reset = self
            .last_export_date
            .as_deref()
            .is_some_and(|d| d != today_ymd.as_str());
        if needs_reset {
            self.last_export_date = None;
        }
        needs_reset
    }
}

// ── 任务结果汇总（★ Q-E 有意偏差落点）──────────────────────────────

/// 区分「文件产出」与「推送状态」。真源只收 `str`/`list[str]`，推送任务返回 `bool`
/// 不计入 `exported_files`，导致「只有推送成功」会误报「所有导出任务均失败」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskOutcome {
    /// 导出类任务产出至少一个文件
    FileProduced,
    /// 推送任务：已构造、未发送（本轮唯一状态）
    ConstructedOnly,
    /// 导出类任务无产出
    Failed,
}

/// 一次任务链的汇总结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    pub files: Vec<String>,
    pub any_file: bool,
    pub push_constructed: bool,
    /// 只按「导出类任务」判定，不受推送状态污染（Q-E）
    pub all_export_tasks_failed: bool,
    pub failure_message: String,
}

/// 汇总（纯函数）：不复刻真源误报。
///
/// - `files`：实际产出的文件路径（导出类任务）
/// - `outcomes`：每个任务的结果；[`TaskOutcome::ConstructedOnly`] 是推送任务，不参与导出类判定
/// - 仅推送构造成功、无任何导出文件时，`failure_message` 明确写
///   「导出任务无文件产出，推送消息已构造（未发送）」，**不写**「所有导出任务均失败」
pub fn summarize_outcomes(files: Vec<String>, outcomes: &[TaskOutcome]) -> ExportSummary {
    let any_file = !files.is_empty();
    let push_constructed = outcomes
        .iter()
        .any(|o| matches!(o, TaskOutcome::ConstructedOnly));

    // 导出类任务 = FileProduced | Failed（排除推送构造状态）
    let export_outcomes: Vec<&TaskOutcome> = outcomes
        .iter()
        .filter(|o| !matches!(o, TaskOutcome::ConstructedOnly))
        .collect();
    let all_export_tasks_failed = !any_file
        && !export_outcomes.is_empty()
        && export_outcomes
            .iter()
            .all(|o| matches!(o, TaskOutcome::Failed));

    let failure_message = if any_file {
        String::new()
    } else if push_constructed {
        // Q-E：只按导出类任务判定；推送构造成功不构成「所有导出任务均失败」
        "导出任务无文件产出，推送消息已构造（未发送）".to_string()
    } else {
        "所有导出任务均失败".to_string()
    };

    ExportSummary {
        files,
        any_file,
        push_constructed,
        all_export_tasks_failed,
        failure_message,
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

    fn friday() -> NaiveDate {
        d("2026-11-06")
    }

    #[allow(clippy::too_many_arguments)]
    fn call(
        day: NaiveDate,
        h: u32,
        m: u32,
        enabled: bool,
        manual: bool,
        last: Option<&str>,
        holidays: &HashSet<String>,
        in_flight: bool,
    ) -> ExportDecision {
        should_export(
            dt(day, h, m, 0),
            day,
            last,
            holidays,
            &CloseWindow::close_default(),
            in_flight,
            enabled,
            manual,
        )
    }

    #[test]
    fn should_export_window_boundaries() {
        let empty: HashSet<String> = HashSet::new();
        // §3.1 判定表逐行断言（date=2026-11-06 周五，holidays={}）
        assert_eq!(
            call(friday(), 15, 4, true, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::OutsideWindow)
        );
        assert_eq!(
            call(friday(), 15, 5, true, false, None, &empty, false),
            ExportDecision::Run {
                mark_exported: true
            }
        );
        assert_eq!(
            call(friday(), 15, 30, true, false, None, &empty, false),
            ExportDecision::Run {
                mark_exported: true
            }
        );
        assert_eq!(
            call(friday(), 15, 31, true, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::OutsideWindow)
        );
        assert_eq!(
            call(
                friday(),
                15,
                10,
                true,
                false,
                Some("20261106"),
                &empty,
                false
            ),
            ExportDecision::Skip(SkipReason::AlreadyExported)
        );
        assert_eq!(
            call(friday(), 15, 10, true, false, None, &empty, true),
            ExportDecision::Skip(SkipReason::InFlight)
        );
        assert_eq!(
            call(friday(), 15, 10, false, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::Disabled)
        );
        assert_eq!(
            call(friday(), 9, 0, false, true, None, &empty, false),
            ExportDecision::Run {
                mark_exported: false
            }
        );
        // 窗口本身闭区间
        let w = CloseWindow::close_default();
        assert!(w.contains(hms(15, 5, 0)));
        assert!(w.contains(hms(15, 30, 0)));
        assert!(!w.contains(hms(15, 4, 59)));
        assert!(!w.contains(hms(15, 30, 1)));
    }

    #[test]
    fn should_export_weekend_both_days() {
        let empty: HashSet<String> = HashSet::new();
        let saturday = d("2026-11-07");
        let sunday = d("2026-11-08");
        assert_eq!(
            call(saturday, 15, 10, true, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::Weekend)
        );
        assert_eq!(
            call(sunday, 15, 10, true, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::Weekend)
        );
    }

    #[test]
    fn should_export_already_exported() {
        let empty: HashSet<String> = HashSet::new();
        // 非今日的标记不阻止；今日标记阻止
        assert_eq!(
            call(
                friday(),
                15,
                10,
                true,
                false,
                Some("20261105"),
                &empty,
                false
            ),
            ExportDecision::Run {
                mark_exported: true
            }
        );
        assert_eq!(
            call(
                friday(),
                15,
                10,
                true,
                false,
                Some("20261106"),
                &empty,
                false
            ),
            ExportDecision::Skip(SkipReason::AlreadyExported)
        );
    }

    #[test]
    fn should_export_in_flight() {
        let empty: HashSet<String> = HashSet::new();
        // 并发锁优先于窗口、已导出，甚至手动触发
        assert_eq!(
            call(friday(), 9, 0, true, false, None, &empty, true),
            ExportDecision::Skip(SkipReason::InFlight)
        );
        assert_eq!(
            call(friday(), 9, 0, false, true, None, &empty, true),
            ExportDecision::Skip(SkipReason::InFlight)
        );
    }

    #[test]
    fn should_export_disabled_by_default() {
        let empty: HashSet<String> = HashSet::new();
        assert_eq!(
            call(friday(), 15, 10, false, false, None, &empty, false),
            ExportDecision::Skip(SkipReason::Disabled)
        );
        // 窗口内但 enabled=false Manual 仍可执行
        assert_eq!(
            call(friday(), 15, 10, false, true, None, &empty, false),
            ExportDecision::Run {
                mark_exported: false
            }
        );
    }

    #[test]
    fn manual_trigger_does_not_mark() {
        let empty: HashSet<String> = HashSet::new();
        let decision = call(friday(), 9, 0, false, true, None, &empty, false);
        assert_eq!(
            decision,
            ExportDecision::Run {
                mark_exported: false
            }
        );
        // 即使今日已标记 / 周末，手动触发仍不置位
        assert_eq!(
            call(
                friday(),
                15,
                10,
                true,
                true,
                Some("20261106"),
                &empty,
                false
            ),
            ExportDecision::Run {
                mark_exported: false
            }
        );
        assert_eq!(
            call(d("2026-11-07"), 15, 10, true, true, None, &empty, false),
            ExportDecision::Run {
                mark_exported: false
            }
        );
    }

    #[test]
    fn manual_trigger_ignores_window() {
        let empty: HashSet<String> = HashSet::new();
        for (h, m) in [(0, 0), (9, 0), (15, 4), (15, 31), (23, 59)] {
            assert_eq!(
                call(friday(), h, m, false, true, None, &empty, false),
                ExportDecision::Run {
                    mark_exported: false
                },
                "手动触发在 {h:02}:{m:02} 应忽略窗口"
            );
        }
    }

    #[test]
    fn holiday_skip_is_new_capability() {
        // 新增能力，无可对拍基准：真源 `_HOLIDAYS` 为空集，默认不跳过任何工作日
        let mut holidays: HashSet<String> = HashSet::new();
        holidays.insert("2026-11-06".to_string());
        assert_eq!(
            call(friday(), 15, 10, true, false, None, &holidays, false),
            ExportDecision::Skip(SkipReason::Holiday)
        );
        // 手动触发忽略节假日
        assert_eq!(
            call(friday(), 15, 10, true, true, None, &holidays, false),
            ExportDecision::Run {
                mark_exported: false
            }
        );
        // 空表 = 对齐真源
        let empty: HashSet<String> = HashSet::new();
        assert_eq!(
            call(friday(), 15, 10, true, false, None, &empty, false),
            ExportDecision::Run {
                mark_exported: true
            }
        );
    }

    #[test]
    fn state_try_begin_end() {
        let mut state = CloseExportState::new();
        assert_eq!(state.last_export_date(), None);
        assert!(!state.is_in_flight());
        assert!(state.try_begin());
        assert!(state.is_in_flight());
        assert!(!state.try_begin());
        let empty: HashSet<String> = HashSet::new();
        assert_eq!(
            state.check(
                dt(friday(), 15, 10, 0),
                friday(),
                &empty,
                &CloseWindow::close_default(),
                true,
                false,
            ),
            ExportDecision::Skip(SkipReason::InFlight)
        );
        state.end();
        assert!(!state.is_in_flight());
        assert_eq!(
            state.check(
                dt(friday(), 15, 10, 0),
                friday(),
                &empty,
                &CloseWindow::close_default(),
                true,
                false,
            ),
            ExportDecision::Run {
                mark_exported: true
            }
        );
    }

    #[test]
    fn mark_exported_only_when_files_produced() {
        let mut state = CloseExportState::new();
        // 全部失败 → 不置位 → 窗口内可重试
        assert!(!state.mark_exported(friday(), 0, true));
        assert_eq!(state.last_export_date(), None);
        // 手动触发不置位
        assert!(!state.mark_exported(friday(), 2, false));
        assert_eq!(state.last_export_date(), None);
        // 计划任务且至少一个文件 → 置位
        assert!(state.mark_exported(friday(), 2, true));
        assert_eq!(state.last_export_date(), Some("20261106"));
    }

    #[test]
    fn reset_if_new_day() {
        let mut state = CloseExportState::new();
        assert!(!state.reset_if_new_day(friday()));
        assert!(state.mark_exported(friday(), 1, true));
        assert_eq!(state.last_export_date(), Some("20261106"));
        assert!(!state.reset_if_new_day(friday()));
        assert_eq!(state.last_export_date(), Some("20261106"));
        assert!(state.reset_if_new_day(d("2026-11-09")));
        assert_eq!(state.last_export_date(), None);
        assert!(!state.reset_if_new_day(d("2026-11-09")));
    }

    #[test]
    fn push_only_does_not_misreport_all_failed() {
        // ★ Q-E：真源会因推送任务返回 bool 而误报「所有导出任务均失败」
        let summary = summarize_outcomes(vec![], &[TaskOutcome::ConstructedOnly]);
        assert!(summary.files.is_empty());
        assert!(!summary.any_file);
        assert!(summary.push_constructed);
        assert!(!summary.all_export_tasks_failed);
        assert!(!summary.failure_message.contains("所有导出任务均失败"));
        assert!(summary.failure_message.contains("推送消息已构造"));
        assert!(summary.failure_message.contains("未发送"));
    }

    #[test]
    fn summarize_outcomes_all_failed() {
        let summary = summarize_outcomes(vec![], &[TaskOutcome::Failed, TaskOutcome::Failed]);
        assert!(!summary.any_file);
        assert!(!summary.push_constructed);
        assert!(summary.all_export_tasks_failed);
        assert_eq!(summary.failure_message, "所有导出任务均失败");

        // 有文件产出时无失败信息；混合结果也不误报
        let ok = summarize_outcomes(
            vec!["a.xlsx".to_string()],
            &[TaskOutcome::FileProduced, TaskOutcome::ConstructedOnly],
        );
        assert!(ok.any_file);
        assert!(ok.push_constructed);
        assert!(!ok.all_export_tasks_failed);
        assert!(ok.failure_message.is_empty());
        assert_eq!(ok.files, vec!["a.xlsx".to_string()]);
    }
}
