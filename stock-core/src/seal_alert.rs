//! 封单骤减预警状态机（纯逻辑，对齐 Python 版 `core/workers/seal_alert.py`）。
//!
//! 封板判定 / 封单量口径沿用 [`crate::calc::seal_info`]（涨停取 `bid1_volume`、
//! 跌停取 `ask1_volume`）；本模块不重新判定封板，而是消费上游已经算好的
//! `seal_kind` + `seal_volume` + 现价 + 时间，在每只股票的滑动窗口上做阈值判定。
//!
//! 核心公式（与 Python 版一致）：
//! - `R = 1 - S_now / S_peak`（`S_peak` = 窗口内封单量峰值）
//! - `净撤离额 = max(0, S_peak - S_now - ΔV) × 现价`（`ΔV` = 窗口内累计成交量增量）
//!
//! 单位口径：封单量与累计成交量均取 easyquotation 腾讯行情原始值（均为「股」，
//! `TencentQuote.bid1_volume` / `volume` 已 ×100），因此 `ΔV` 与 `S` 同单位，
//! 净撤离额单位为元。

use std::collections::{HashMap, VecDeque};

use chrono::{NaiveDateTime, Timelike};

use crate::calc::SealKind;

/// 早盘集合竞价起点
const MORNING_AUCTION_START: (u32, u32) = (9, 15);
/// 早盘集合竞价终点（不含）
const MORNING_AUCTION_END: (u32, u32) = (9, 30);
/// 尾盘集合竞价起点
const AFTERNOON_AUCTION_START: (u32, u32) = (14, 57);
/// 尾盘集合竞价终点（不含）
const AFTERNOON_AUCTION_END: (u32, u32) = (15, 0);

/// 历史缓冲默认覆盖时长（秒），按 5 秒采样 = 60 点
const BUFFER_HORIZON_SECS: i64 = 300;
/// 超过 `max(60s, 10×采样间隔)` 视为数据断流（午休 / 网络），清空窗口
const DISCONTINUITY_FACTOR: i64 = 10;

/// 当前本地时间（`NaiveDateTime`），供调用方喂入状态机；集中在此避免上层依赖 chrono。
pub fn now_naive() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// 是否处于集合竞价时段：9:15–9:30 / 14:57–15:00。
pub fn is_in_call_auction(ts: NaiveDateTime) -> bool {
    let t = ts.time();
    let hm = (t.hour(), t.minute());
    (hm >= MORNING_AUCTION_START && hm < MORNING_AUCTION_END)
        || (hm >= AFTERNOON_AUCTION_START && hm < AFTERNOON_AUCTION_END)
}

/// 封单骤减预警的全部可调参数（对齐 Python `seal_alert_*` 配置键默认值）。
#[derive(Debug, Clone, PartialEq)]
pub struct SealAlertConfig {
    pub enabled: bool,
    /// 评估窗口（秒）
    pub window: i64,
    /// 缩水比阈值 R
    pub decay_ratio: f64,
    /// 最小封单额（元），`S_peak × 现价`
    pub min_seal_amount: f64,
    /// 最小净撤离额（元）
    pub min_net_outflow: f64,
    /// 同股冷却（秒）
    pub cooldown: i64,
    /// 封板→开板是否立即提醒
    pub open_board: bool,
    /// 本次封板持续时间门槛（秒）
    pub min_seal_duration: i64,
    /// 采样间隔（秒），用于窗口缓冲容量
    pub sample_interval: i64,
}

impl Default for SealAlertConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window: 180,
            decay_ratio: 0.40,
            min_seal_amount: 10_000_000.0,
            min_net_outflow: 3_000_000.0,
            cooldown: 180,
            open_board: true,
            min_seal_duration: 180,
            sample_interval: 5,
        }
    }
}

/// 预警事件类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealAlertKind {
    /// 封单骤减（窗口峰值缩水 + 净撤离超阈值）
    SealDecay,
    /// 封板→开板（立即提醒，不受冷却限制）
    OpenBoard,
}

impl SealAlertKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SealDecay => "SEAL_DECAY",
            Self::OpenBoard => "OPEN_BOARD",
        }
    }
}

/// 一次预警事件（交给 UI 线程弹窗）。
#[derive(Debug, Clone, PartialEq)]
pub struct SealAlertEvent {
    pub code: String,
    pub name: String,
    pub kind: SealAlertKind,
    pub side: SealKind,
    pub ts: NaiveDateTime,
    /// 窗口峰值封单量（股）
    pub seal_peak: f64,
    /// 当前封单量（股）
    pub seal_now: f64,
    /// 缩水比 R
    pub decay_ratio: f64,
    /// 估算净撤离额（元）
    pub net_outflow_amt: f64,
    /// 本次封板内累计开板次数
    pub open_times: u32,
}

impl SealAlertEvent {
    pub fn is_open_board(&self) -> bool {
        matches!(self.kind, SealAlertKind::OpenBoard)
    }

    /// 格式化弹窗文案：返回 `(标题, 正文)`，含股票名、封单量 X→Y、净撤离额、时间。
    pub fn format_popup(&self) -> (String, String) {
        let time_str = self.ts.format("%H:%M:%S").to_string();
        let name = if self.name.trim().is_empty() {
            self.code.as_str()
        } else {
            self.name.trim()
        };
        let side_text = match self.side {
            SealKind::Up => "涨停封单撤离",
            SealKind::Down => "跌停封单撤离",
        };
        if self.is_open_board() {
            let title = format!("🚨 开板提醒: {name} ({})", self.code);
            let body = format!(
                "📉 {side_text}后开板（第 {} 次）\n⏰ 时间: {time_str}",
                self.open_times
            );
            return (title, body);
        }
        let title = format!("🚨 {side_text}: {name} ({})", self.code);
        let net_wan = self.net_outflow_amt / 10_000.0;
        let body = format!(
            "📊 封单量: {:.0} → {:.0} 股\n📉 缩水: {:.0}%\n💰 估算净撤离: {:.0} 万元\n⏰ 时间: {time_str}",
            self.seal_peak,
            self.seal_now,
            self.decay_ratio * 100.0,
            net_wan
        );
        (title, body)
    }
}

/// 单个采样点
#[derive(Debug, Clone, Copy)]
struct SealSnapshot {
    ts: NaiveDateTime,
    seal_kind: Option<SealKind>,
    seal_vol: f64,
    cum_vol: f64,
}

/// 单只股票的状态机
#[derive(Debug, Clone, Default)]
struct StockState {
    seal_kind: Option<SealKind>,
    seal_since: Option<NaiveDateTime>,
    peak: f64,
    open_times: u32,
    last_alert_ts: Option<NaiveDateTime>,
}

/// 封单骤减预警追踪器：每只股票一个状态机 + 滑动窗口历史。
///
/// 线程约束：纯 Rust 值，无共享状态；可在采集线程内持有并 `update`，
/// 产出的事件经 channel 投递 UI 线程弹窗。
#[derive(Debug, Clone)]
pub struct SealAlertTracker {
    config: SealAlertConfig,
    buffers: HashMap<String, VecDeque<SealSnapshot>>,
    states: HashMap<String, StockState>,
}

impl SealAlertTracker {
    pub fn new(config: SealAlertConfig) -> Self {
        Self {
            config,
            buffers: HashMap::new(),
            states: HashMap::new(),
        }
    }

    pub fn with_defaults() -> Self {
        Self::new(SealAlertConfig::default())
    }

    pub fn config(&self) -> &SealAlertConfig {
        &self.config
    }

    /// 热更新参数（配置变更后调用）
    pub fn configure(&mut self, config: SealAlertConfig) {
        self.config = config;
    }

    /// 清空状态（换股 / 测试用）
    pub fn reset(&mut self, code: Option<&str>) {
        match code {
            None => {
                self.buffers.clear();
                self.states.clear();
            }
            Some(c) => {
                self.buffers.remove(c);
                self.states.remove(c);
            }
        }
    }

    fn maxlen(&self) -> usize {
        let interval = self.config.sample_interval.max(1);
        (BUFFER_HORIZON_SECS / interval).max(12) as usize
    }

    /// 喂入一个采样点，返回本次产生的预警事件（可能为空）。
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        code: &str,
        name: &str,
        seal_kind: Option<SealKind>,
        seal_vol: f64,
        price: f64,
        cum_vol: f64,
        ts: NaiveDateTime,
    ) -> Vec<SealAlertEvent> {
        let cfg = self.config.clone();
        if !cfg.enabled || price <= 0.0 {
            return Vec::new();
        }

        let maxlen = self.maxlen();
        let buf = self
            .buffers
            .entry(code.to_string())
            .or_insert_with(|| VecDeque::with_capacity(maxlen));
        let st = self.states.entry(code.to_string()).or_default();

        // 数据断流（午休 / 网络恢复）：清空窗口并重置本次封板起点
        if let Some(last) = buf.back() {
            let gap = (ts - last.ts).num_seconds();
            if gap > 60.max(DISCONTINUITY_FACTOR * cfg.sample_interval) {
                buf.clear();
                if st.seal_kind.is_some() {
                    st.seal_since = Some(ts);
                    st.peak = seal_vol;
                }
            }
        }
        buf.push_back(SealSnapshot {
            ts,
            seal_kind,
            seal_vol,
            cum_vol,
        });
        while buf.len() > maxlen {
            buf.pop_front();
        }

        let mut events = Vec::new();

        // ---- 1. 封板状态机 ----
        if seal_kind.is_none() && st.seal_kind.is_some() {
            // 刚开板：立即报警，不受冷却限制
            st.open_times += 1;
            let previous = st.seal_kind.unwrap();
            if cfg.open_board {
                events.push(SealAlertEvent {
                    code: code.to_string(),
                    name: name.to_string(),
                    kind: SealAlertKind::OpenBoard,
                    side: previous,
                    ts,
                    seal_peak: st.peak,
                    seal_now: 0.0,
                    decay_ratio: 0.0,
                    net_outflow_amt: 0.0,
                    open_times: st.open_times,
                });
            }
            st.seal_kind = None;
            st.seal_since = None;
            st.peak = 0.0;
            return events;
        }

        if seal_kind.is_some() && st.seal_kind.is_none() {
            // 刚封板 / 回封：建立起点与峰值，本点不评估
            st.seal_kind = seal_kind;
            st.seal_since = Some(ts);
            st.peak = seal_vol;
            return events;
        }

        if seal_kind.is_none() {
            return events;
        }

        if seal_kind != st.seal_kind {
            // 封板方向切换（涨停→跌停极罕见）：视为新封板
            st.seal_kind = seal_kind;
            st.seal_since = Some(ts);
            st.peak = seal_vol;
            return events;
        }

        // ---- 2. 前置条件 ----
        st.peak = st.peak.max(seal_vol);
        let Some(since) = st.seal_since else {
            return events;
        };
        if (ts - since).num_seconds() < cfg.min_seal_duration {
            return events;
        }
        if st.peak * price < cfg.min_seal_amount {
            return events;
        }
        if is_in_call_auction(ts) {
            return events;
        }

        // ---- 3. 窗口指标 ----
        let cutoff = ts - chrono::Duration::seconds(cfg.window);
        let window: Vec<SealSnapshot> = buf
            .iter()
            .filter(|s| s.ts >= cutoff && s.seal_kind == seal_kind)
            .copied()
            .collect();
        if window.len() < 2 {
            return events;
        }

        let s_peak = window.iter().map(|s| s.seal_vol).fold(0.0_f64, f64::max);
        let s_now = seal_vol;
        let d_v = (window.last().unwrap().cum_vol - window.first().unwrap().cum_vol).max(0.0);
        let net_out = (s_peak - s_now - d_v).max(0.0);
        let r = 1.0 - s_now / s_peak.max(1e-9);
        let net_amt = net_out * price;

        // ---- 4. 判定 + 冷却 ----
        if r >= cfg.decay_ratio && net_amt >= cfg.min_net_outflow {
            if let Some(last_alert) = st.last_alert_ts {
                if (ts - last_alert).num_seconds() < cfg.cooldown {
                    return events;
                }
            }
            st.last_alert_ts = Some(ts);
            events.push(SealAlertEvent {
                code: code.to_string(),
                name: name.to_string(),
                kind: SealAlertKind::SealDecay,
                side: seal_kind.unwrap(),
                ts,
                seal_peak: s_peak,
                seal_now: s_now,
                decay_ratio: r,
                net_outflow_amt: net_amt,
                open_times: st.open_times,
            });
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    const M: f64 = 1_000_000.0;
    const PRICE: f64 = 10.0;

    fn base() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_opt(10, 0, 0)
            .unwrap()
    }

    fn cfg(overrides: impl FnOnce(&mut SealAlertConfig)) -> SealAlertConfig {
        let mut c = SealAlertConfig {
            min_seal_duration: 0, // 默认关闭持续时间门槛，单独用例再验证
            ..SealAlertConfig::default()
        };
        overrides(&mut c);
        c
    }

    fn feed(
        tracker: &mut SealAlertTracker,
        code: &str,
        vols: &[f64],
        start: NaiveDateTime,
        step_secs: i64,
        cum_vol: f64,
    ) -> Vec<SealAlertEvent> {
        let mut all = Vec::new();
        for (i, &vol) in vols.iter().enumerate() {
            let ts = start + chrono::Duration::seconds((i as i64) * step_secs);
            all.extend(tracker.update(code, "测试股", Some(SealKind::Up), vol, PRICE, cum_vol, ts));
        }
        all
    }

    fn sealed_vol() -> f64 {
        2.0 * M
    }

    #[test]
    fn config_defaults_match_python() {
        let c = SealAlertConfig::default();
        assert!(c.enabled);
        assert_eq!(c.window, 180);
        assert!((c.decay_ratio - 0.40).abs() < 1e-9);
        assert_eq!(c.min_seal_amount, 10_000_000.0);
        assert_eq!(c.min_net_outflow, 3_000_000.0);
        assert_eq!(c.cooldown, 180);
        assert!(c.open_board);
        assert_eq!(c.min_seal_duration, 180);
        assert_eq!(c.sample_interval, 5);
    }

    #[test]
    fn state_machine_new_seal_then_open() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        let mut events = feed(
            &mut t,
            "sh600001",
            &[sealed_vol(), sealed_vol()],
            base(),
            5,
            0.0,
        );
        assert!(events.is_empty());
        // 第三点开板
        let ts = base() + chrono::Duration::seconds(10);
        events.extend(t.update("sh600001", "测试股", None, 0.0, PRICE - 0.2, 0.0, ts));
        assert_eq!(events.len(), 1);
        assert!(events[0].is_open_board());
        assert_eq!(events[0].side, SealKind::Up);
        assert_eq!(events[0].open_times, 1);
    }

    #[test]
    fn open_board_ignores_cooldown() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        // 先触发一次 SEAL_DECAY
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = M;
        let events = feed(&mut t, "sh600002", &vols, base(), 5, 0.0);
        assert_eq!(events.len(), 1);
        // 紧接着开板 → 仍立即报警
        let ts = base() + chrono::Duration::seconds(185);
        let ev = t.update("sh600002", "测试股", None, 0.0, PRICE - 0.2, 0.0, ts);
        assert_eq!(ev.len(), 1);
        assert!(ev[0].is_open_board());
    }

    #[test]
    fn threshold_trigger() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = M;
        let events = feed(&mut t, "sh600010", &vols, base(), 5, 0.0);
        assert_eq!(events.len(), 1);
        let e = &events[0];
        assert_eq!(e.kind, SealAlertKind::SealDecay);
        assert!((e.seal_peak - 2.0 * M).abs() < 1e-6);
        assert!((e.seal_now - M).abs() < 1e-6);
        assert!((e.decay_ratio - 0.5).abs() < 1e-9);
        assert!((e.net_outflow_amt - 10.0 * M).abs() < 1.0);
    }

    #[test]
    fn no_trigger_ratio_below_threshold() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = 1.9 * M; // 缩水 5%
        let events = feed(&mut t, "sh600011", &vols, base(), 5, 0.0);
        assert!(events.is_empty());
    }

    #[test]
    fn no_trigger_net_outflow_below_threshold() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        // 缩水达标但窗口内 ΔV 抵消净撤离
        let mut all = Vec::new();
        for i in 0..37 {
            let vol = if i < 36 { 2.0 * M } else { 1.2 * M };
            let cum = if i < 36 { 0.0 } else { M };
            let ts = base() + chrono::Duration::seconds(i * 5);
            all.extend(t.update(
                "sh600012",
                "测试股",
                Some(SealKind::Up),
                vol,
                PRICE,
                cum,
                ts,
            ));
        }
        assert!(all.is_empty());
    }

    #[test]
    fn no_trigger_below_min_seal_amount() {
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        // 0.5M 股 × 10 元 = 500 万 < 1000 万门槛
        let events = feed(&mut t, "sh600013", &[0.5 * M, 0.1 * M], base(), 5, 0.0);
        assert!(events.is_empty());
    }

    #[test]
    fn cooldown_suppresses_then_allows() {
        let mut t = SealAlertTracker::new(cfg(|c| c.cooldown = 180));
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = M;
        assert_eq!(feed(&mut t, "sh600020", &vols, base(), 5, 0.0).len(), 1);
        // 回封到峰值后 30 秒内再次骤降 → 冷却内不触发
        let mut later = Vec::new();
        for i in 37..43 {
            let vol = if i < 42 { sealed_vol() } else { M };
            let ts = base() + chrono::Duration::seconds(i * 5);
            later.extend(t.update(
                "sh600020",
                "测试股",
                Some(SealKind::Up),
                vol,
                PRICE,
                0.0,
                ts,
            ));
        }
        assert!(later.is_empty());
        // 超过冷却后再次骤降 → 触发
        let mut after = Vec::new();
        for i in 43..74 {
            let vol = if i < 73 { sealed_vol() } else { M };
            let ts = base() + chrono::Duration::seconds(i * 5);
            after.extend(t.update(
                "sh600020",
                "测试股",
                Some(SealKind::Up),
                vol,
                PRICE,
                0.0,
                ts,
            ));
        }
        assert_eq!(after.len(), 1);
    }

    #[test]
    fn call_auction_exclusion() {
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = M;
        // 早盘集合竞价 9:20（37 点 × 5s = 180s，末点 9:23 仍在窗口）
        let mut t = SealAlertTracker::new(cfg(|_| {}));
        let morning = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_opt(9, 17, 0)
            .unwrap();
        assert!(feed(&mut t, "sh600030", &vols, morning, 5, 0.0).is_empty());
        // 尾盘集合竞价 14:57–15:00（4 秒间隔确保 37 点都落在窗口内）
        let mut t2 = SealAlertTracker::new(cfg(|_| {}));
        let tail = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_opt(14, 57, 0)
            .unwrap();
        assert!(feed(&mut t2, "sh600031", &vols, tail, 4, 0.0).is_empty());
    }

    #[test]
    fn auction_boundaries() {
        fn ts(h: u32, m: u32, s: u32) -> NaiveDateTime {
            NaiveDate::from_ymd_opt(2026, 11, 30)
                .unwrap()
                .and_hms_opt(h, m, s)
                .unwrap()
        }
        assert!(is_in_call_auction(ts(9, 15, 0)));
        assert!(is_in_call_auction(ts(9, 29, 59)));
        assert!(!is_in_call_auction(ts(9, 30, 0)));
        assert!(is_in_call_auction(ts(14, 57, 0)));
        assert!(!is_in_call_auction(ts(15, 0, 0)));
        assert!(!is_in_call_auction(ts(10, 0, 0)));
    }

    #[test]
    fn disabled_emits_nothing() {
        let mut t = SealAlertTracker::new(cfg(|c| c.enabled = false));
        let mut vols = vec![sealed_vol(); 37];
        vols[36] = M;
        assert!(feed(&mut t, "sh600040", &vols, base(), 5, 0.0).is_empty());
    }

    #[test]
    fn min_seal_duration_guard() {
        let mut t = SealAlertTracker::new(cfg(|c| c.min_seal_duration = 180));
        // 封板仅 60 秒（12 点）就骤降 → 不触发
        let mut vols = vec![sealed_vol(); 12];
        vols[11] = M;
        assert!(feed(&mut t, "sh600041", &vols, base(), 5, 0.0).is_empty());
    }

    #[test]
    fn popup_format_contains_required_fields() {
        let e = SealAlertEvent {
            code: "sh600010".to_string(),
            name: "测试股".to_string(),
            kind: SealAlertKind::SealDecay,
            side: SealKind::Up,
            ts: base(),
            seal_peak: 2.0 * M,
            seal_now: M,
            decay_ratio: 0.5,
            net_outflow_amt: 10.0 * M,
            open_times: 0,
        };
        let (title, body) = e.format_popup();
        assert!(title.contains("测试股") && title.contains("sh600010"));
        assert!(body.contains("2000000") && body.contains("1000000"));
        assert!(body.contains("1000 万元"));
        assert!(body.contains("10:00:00"));
    }
}
