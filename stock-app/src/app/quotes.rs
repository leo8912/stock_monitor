//! 原始报价与展示分离。断网、超时、换页和暗盘更新都不得重复采样。
use crate::model::{self, DarkIndex, Row, DARK_GRAY};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

struct Sample {
    row: Row,
    at: Instant,
    missing: bool,
}

#[derive(Default)]
pub(super) struct Quotes {
    last: HashMap<String, Sample>,
    attempted: HashSet<String>,
    dark: DarkIndex,
    dark_old: bool,
}

fn placeholder(code: &str) -> Row {
    Row {
        code: code.into(),
        name_text: format!(" {}", model::pure_of(code)),
        price_text: "--".into(),
        change_text: "等待 ".into(),
        color_hex: DARK_GRAY,
        seal_text: String::new(),
        seal_kind: None,
        seal_volume: 0.0,
        now: 0.0,
        cum_vol: 0.0,
        dark_text: " -- ".into(),
        dark_color: DARK_GRAY,
    }
}

impl Quotes {
    pub(super) fn retain(&mut self, codes: &[String]) {
        let keep: HashSet<_> = codes.iter().collect();
        self.last.retain(|code, _| keep.contains(code));
        self.attempted.retain(|code| keep.contains(code));
    }

    pub(super) fn receive(
        &mut self,
        codes: &[String],
        rows: Vec<Row>,
        at: Instant,
        mut fresh: impl FnMut(&Row),
    ) {
        self.attempted = codes.iter().cloned().collect();
        for sample in self.last.values_mut() {
            sample.missing = true;
        }
        for row in rows {
            if !self.attempted.contains(&row.code) || !row.now.is_finite() || row.now <= 0.0 {
                continue;
            }
            fresh(&row);
            self.last.insert(
                row.code.clone(),
                Sample {
                    row,
                    at,
                    missing: false,
                },
            );
        }
    }

    pub(super) fn update_dark(&mut self, index: DarkIndex, old: bool) {
        self.dark_old = old || index.is_empty();
        if !index.is_empty() {
            self.dark = index;
        }
    }

    pub(super) fn display(
        &self,
        codes: &[String],
        now: Instant,
        interval: u64,
        open: bool,
    ) -> Vec<Row> {
        let expiry = Duration::from_secs((interval * 3).max(15));
        codes
            .iter()
            .map(|code| {
                let mut row = if let Some(sample) = self.last.get(code) {
                    let mut row = sample.row.clone();
                    let expired = now.saturating_duration_since(sample.at) >= expiry;
                    // 只有开市时段的数据超时才视为陈旧：休市时展示的就是最近收盘价，
                    // 正常着色，不因「变旧」灰显。
                    let stale = expired && open;
                    if sample.missing || stale {
                        // 取数缺失标「未更新」；开市中数据变旧只把数字置灰，不显示「过期」提示。
                        if sample.missing {
                            row.change_text = "未更新 ".into();
                        }
                        row.color_hex = DARK_GRAY;
                        row.seal_text.clear();
                        row.seal_kind = None;
                        row.seal_volume = 0.0;
                    } else if !open && !code.starts_with("hk") {
                        row.name_text = format!("休·{}", row.name_text.trim());
                    }
                    row
                } else {
                    let mut row = placeholder(code);
                    if self.attempted.contains(code) {
                        row.change_text = "未获取 ".into();
                    }
                    row
                };
                let entry = if model::is_index_code(code) {
                    None
                } else {
                    self.dark.get(&model::pure_of(code)).copied()
                };
                row.dark_text = model::format_dark(entry);
                row.dark_color = model::dark_color(entry);
                if self.dark_old && entry.is_some() {
                    row.dark_text = format!("旧{}", row.dark_text.trim());
                    row.dark_color = DARK_GRAY;
                }
                row
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quote(code: &str) -> Row {
        let mut row = placeholder(code);
        row.now = 10.0;
        row.price_text = "10.00".into();
        row.change_text = "+1% ".into();
        row
    }
    #[test]
    fn partial_outage_expiry_and_recovery_only_sample_fresh_rows() {
        let mut book = Quotes::default();
        let t = Instant::now();
        let codes = vec!["sz000001".into(), "sh000001".into()];
        assert_eq!(
            book.display(&codes, t, 5, true)[0].change_text.trim(),
            "等待"
        );
        let mut n = 0;
        book.receive(&codes, vec![quote(&codes[1])], t, |_| n += 1);
        let rows = book.display(&codes, t, 5, true);
        assert_eq!(rows[0].change_text.trim(), "未获取");
        assert_eq!(rows[1].price_text, "10.00");
        book.receive(&codes, vec![quote(&codes[0])], t, |_| n += 1);
        assert_eq!(
            book.display(&codes, t, 5, true)[1].change_text.trim(),
            "未更新"
        );
        book.receive(&codes, vec![], t, |_| n += 1);
        let later = t + Duration::from_secs(20);
        let rows = book.display(&codes, later, 5, true);
        assert!(rows
            .iter()
            .all(|r| r.change_text.trim() == "未更新" && r.price_text == "10.00"));
        book.receive(
            &codes,
            vec![quote(&codes[0]), quote(&codes[1])],
            later,
            |_| n += 1,
        );
        assert_eq!(n, 4);
        assert_eq!(book.display(&codes, later, 5, true)[0].change_text, "+1% ");
        assert!(book.display(&codes, later, 5, false)[0]
            .name_text
            .starts_with("休"));
        // 数据变旧但取数未缺失：不再改写成「过期」，保留最后一次涨幅并置灰。
        let stale = book.display(&codes, later + Duration::from_secs(20), 5, true);
        assert!(stale
            .iter()
            .all(|r| r.change_text.trim() == "+1%" && r.color_hex == DARK_GRAY));
        book.retain(&codes[1..]);
        assert_eq!(book.last.len(), 1);
        book.retain(&[]);
        assert!(book.last.is_empty());
    }

    #[test]
    fn closed_session_keeps_last_price_and_normal_color() {
        let mut book = Quotes::default();
        let codes = vec!["sz000001".to_string()];
        let t = Instant::now();
        let mut row = quote(&codes[0]);
        row.color_hex = "#ff0000";
        book.receive(&codes, vec![row], t, |_| {});
        // 休市时段：采样即使远超超时阈值，也只展示最近收盘价，正常着色、不标未更新。
        let later = t + Duration::from_secs(3600);
        let closed = book.display(&codes, later, 5, false);
        assert_eq!(closed[0].price_text, "10.00");
        assert_eq!(closed[0].change_text, "+1% ");
        assert_eq!(closed[0].color_hex, "#ff0000");
    }
    #[test]
    fn dark_failure_keeps_cache_and_recovery_removes_marker() {
        let mut book = Quotes::default();
        let codes = vec!["sz000001".into(), "sh000001".into()];
        let index = DarkIndex::from([("000001".into(), (15000000.0, 1))]);
        let draw = |b: &Quotes| b.display(&codes, Instant::now(), 5, true);
        book.update_dark(index.clone(), false);
        let before = draw(&book);
        book.update_dark(DarkIndex::new(), true);
        let stale = draw(&book);
        assert_eq!(
            stale[0].dark_text,
            format!("旧{}", before[0].dark_text.trim())
        );
        assert_eq!(stale[1].dark_text.trim(), "--");
        book.update_dark(index, false);
        assert_eq!(draw(&book), before);
    }

    #[test]
    fn long_session_cache_tracks_only_current_codes() {
        let mut book = Quotes::default();
        let start = Instant::now();
        for i in 0..20000 {
            let t = start + Duration::from_secs(5 * i);
            let mut codes = vec!["sz000001".to_string(), format!("sh{:06}", 600000 + i / 100)];
            if i % 2 == 0 {
                codes.reverse();
            }
            book.retain(&codes);
            let rows = if i % 7 == 0 {
                vec![]
            } else {
                codes.iter().map(|c| quote(c)).collect()
            };
            book.receive(&codes, rows, t, |_| {});
            let shown = book.display(&codes, t, 5, true);
            assert!(shown.iter().map(|r| &r.code).eq(codes.iter()));
            assert!(book.last.len() <= codes.len());
            assert_eq!(book.attempted.len(), codes.len());
        }
    }
}
