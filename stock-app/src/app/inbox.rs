//! 行情 worker → UI 的显式数据通道。
//!
//! 展示類数据只保留「最新一份」（新的覆盖未消费的旧值），UI 忙时不会积压陈旧快照；
//! 封单提醒是事件，必须逐条保留，不能随快照一起被覆盖。行情快照携带自选列表
//! 代号，UI 只接受与当前列表同一个 Arc 的结果；提醒则由 UI 按股票代码逐条筛选，
//! 调整自选股时不会连带丢掉仍在列表中的其它股票已经产生的提醒。

use super::*;
use std::collections::VecDeque;

/// 单槽最新值。写端覆盖，读端取走；同一时刻最多保留一份。
struct Latest<T>(Mutex<Option<T>>);

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Latest<T> {
    fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn publish(&self, value: T) {
        *self.0.lock().unwrap() = Some(value);
    }

    fn take(&self) -> Option<T> {
        self.0.lock().unwrap().take()
    }
}

/// 一次行情抓取的结果（未经过 UI 侧缓存合并的原始行）。
pub(super) struct QuoteBatch {
    pub codes: Arc<Vec<String>>,
    pub at: Instant,
    pub rows: Vec<Row>,
}

#[derive(Default)]
pub(super) struct WorkerInbox {
    quotes: Latest<QuoteBatch>,
    breadth: Latest<Breadth>,
    dark: Latest<(DarkIndex, bool)>,
    alerts: Mutex<VecDeque<SealAlertEvent>>,
}

impl WorkerInbox {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn publish_quotes(&self, codes: Arc<Vec<String>>, at: Instant, rows: Vec<Row>) {
        self.quotes.publish(QuoteBatch { codes, at, rows });
    }

    pub(super) fn publish_breadth(&self, breadth: Breadth) {
        self.breadth.publish(breadth);
    }

    pub(super) fn publish_dark(&self, index: DarkIndex, stale: bool) {
        self.dark.publish((index, stale));
    }

    pub(super) fn push_alerts(&self, events: Vec<SealAlertEvent>) {
        if events.is_empty() {
            return;
        }
        self.alerts.lock().unwrap().extend(events);
    }

    pub(super) fn take_quotes(&self) -> Option<QuoteBatch> {
        self.quotes.take()
    }

    pub(super) fn take_breadth(&self) -> Option<Breadth> {
        self.breadth.take()
    }

    pub(super) fn take_dark(&self) -> Option<(DarkIndex, bool)> {
        self.dark.take()
    }

    pub(super) fn take_alerts(&self) -> Vec<SealAlertEvent> {
        self.alerts.lock().unwrap().drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_value_overwrites_unread_and_is_taken_once() {
        let slot: Latest<u32> = Latest::new();
        assert_eq!(slot.take(), None);
        slot.publish(1);
        slot.publish(2);
        assert_eq!(slot.take(), Some(2));
        assert_eq!(slot.take(), None);
    }

    #[test]
    fn alert_queue_keeps_every_event_in_arrival_order() {
        let inbox = WorkerInbox::new();
        let make = |code: &str| SealAlertEvent {
            code: code.to_string(),
            name: "测试".into(),
            kind: stock_core::SealAlertKind::SealDecay,
            side: stock_core::SealKind::Up,
            ts: stock_core::now_naive(),
            seal_peak: 1000.0,
            seal_now: 500.0,
            decay_ratio: 0.5,
            net_outflow_amt: 5000.0,
            open_times: 0,
        };
        inbox.push_alerts(vec![make("a"), make("b")]);
        inbox.publish_quotes(Arc::new(vec!["a".into()]), Instant::now(), Vec::new());
        inbox.publish_quotes(Arc::new(vec!["a".into()]), Instant::now(), Vec::new());
        let events: Vec<_> = inbox
            .take_alerts()
            .into_iter()
            .map(|event| event.code)
            .collect();
        assert_eq!(events, vec!["a", "b"]);
        assert!(inbox.take_alerts().is_empty());
        assert!(inbox.take_quotes().is_some());
        assert!(inbox.take_quotes().is_none());
    }
}
