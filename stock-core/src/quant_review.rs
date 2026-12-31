//! Indicator signal review history kept apart from the Python-compatible stocks.db.
//! Each signal is recorded once per symbol/name/bar date and measured at the close
//! of the fifth later daily bar. Outcomes are retrospective observations, not advice.
use rusqlite::{params, Connection};
use std::path::Path;

/// Excludes today's unfinished daily candle before 15:10 local time. The app
/// machine is configured to Asia/Shanghai; this keeps repeated intraday refreshes
/// from recording a provisional close as a completed signal.
pub fn completed_daily_bars(bars: &[easyquotation::KlineBar]) -> &[easyquotation::KlineBar] {
    let now = chrono::Local::now();
    let today = now.format("%Y-%m-%d").to_string();
    let market_closed =
        now.time() >= chrono::NaiveTime::from_hms_opt(15, 10, 0).expect("valid market close time");
    if !market_closed && bars.last().is_some_and(|bar| bar.date.starts_with(&today)) {
        &bars[..bars.len() - 1]
    } else {
        bars
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SignalReviewSummary {
    pub pending: i64,
    pub evaluated: i64,
    pub wins: i64,
    pub expired: i64,
}
impl SignalReviewSummary {
    pub fn win_rate(self) -> Option<f64> {
        (self.evaluated > 0).then_some(self.wins as f64 / self.evaluated as f64)
    }
}

/// Separate local database for indicator signal observations and outcomes.
pub struct SignalReviewStore {
    conn: Connection,
}
impl SignalReviewStore {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS indicator_signal_reviews (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                symbol TEXT NOT NULL, name TEXT, signal_type TEXT NOT NULL,
                timeframe TEXT NOT NULL, signal_date TEXT NOT NULL,
                entry_price REAL NOT NULL, status TEXT NOT NULL DEFAULT 'pending',
                evaluated_date TEXT, exit_price REAL, return_pct REAL,
                UNIQUE(symbol, signal_type, timeframe, signal_date)
            );
            CREATE INDEX IF NOT EXISTS idx_indicator_signal_reviews_date
                ON indicator_signal_reviews(signal_date DESC);",
        )?;
        Ok(Self { conn })
    }

    /// Records one signal per bar date. Repeated scans are idempotent.
    pub fn record_signal(
        &self,
        symbol: &str,
        name: Option<&str>,
        signal_type: &str,
        signal_date: &str,
        entry_price: f64,
    ) -> rusqlite::Result<bool> {
        if !entry_price.is_finite() || entry_price <= 0.0 || signal_date.is_empty() {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "INSERT OR IGNORE INTO indicator_signal_reviews
             (symbol, name, signal_type, timeframe, signal_date, entry_price)
             VALUES (?1, ?2, ?3, 'daily', ?4, ?5)",
            params![symbol, name, signal_type, signal_date, entry_price],
        )?;
        Ok(changed == 1)
    }

    /// Evaluates at the close of the fifth subsequent daily bar; bars are oldest-first.
    pub fn evaluate_from_bars(
        &self,
        symbol: &str,
        bars: &[(String, f64)],
        horizon: usize,
    ) -> rusqlite::Result<usize> {
        let Some((first_date, _)) = bars.first() else {
            return Ok(0);
        };
        let mut stmt = self.conn.prepare("SELECT id, signal_date, entry_price FROM indicator_signal_reviews WHERE symbol = ?1 AND status = 'pending'")?;
        let pending = stmt
            .query_map([symbol], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, f64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        let mut updated = 0;
        for (id, signal_date, entry_price) in pending {
            let Some(index) = bars.iter().position(|(date, _)| date == &signal_date) else {
                if signal_date.as_str() < first_date.as_str() {
                    updated += self.conn.execute("UPDATE indicator_signal_reviews SET status = 'expired' WHERE id = ?1 AND status = 'pending'", [id])?;
                }
                continue;
            };
            let Some((evaluated_date, exit_price)) = bars.get(index.saturating_add(horizon)) else {
                continue;
            };
            if !exit_price.is_finite() || entry_price <= 0.0 {
                continue;
            }
            let return_pct = (exit_price - entry_price) / entry_price * 100.0;
            let status = if return_pct > 0.0 {
                "win"
            } else if return_pct < 0.0 {
                "loss"
            } else {
                "flat"
            };
            updated += self.conn.execute(
                "UPDATE indicator_signal_reviews SET status = ?1, evaluated_date = ?2, exit_price = ?3, return_pct = ?4 WHERE id = ?5 AND status = 'pending'",
                params![status, evaluated_date, exit_price, return_pct, id],
            )?;
        }
        Ok(updated)
    }

    pub fn summary(&self) -> rusqlite::Result<SignalReviewSummary> {
        let row = self.conn.query_row(
            "SELECT SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status IN ('win', 'loss', 'flat') THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status = 'win' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN status = 'expired' THEN 1 ELSE 0 END)
             FROM indicator_signal_reviews",
            [],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )?;
        Ok(SignalReviewSummary {
            pending: row.0.unwrap_or(0),
            evaluated: row.1.unwrap_or(0),
            wins: row.2.unwrap_or(0),
            expired: row.3.unwrap_or(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_signal_is_ignored_and_fifth_later_bar_is_reviewed() {
        let store = SignalReviewStore::open(":memory:").unwrap();
        assert!(store
            .record_signal("sh600000", Some("测试"), "MACD金叉", "2026-01-01", 10.0)
            .unwrap());
        assert!(!store
            .record_signal("sh600000", Some("测试"), "MACD金叉", "2026-01-01", 10.0)
            .unwrap());
        let bars = (1..=7)
            .map(|day| (format!("2026-01-{day:02}"), 10.0 + day as f64 * 0.1))
            .collect::<Vec<_>>();
        assert_eq!(store.evaluate_from_bars("sh600000", &bars, 5).unwrap(), 1);
        let summary = store.summary().unwrap();
        assert_eq!(summary.evaluated, 1);
        assert_eq!(summary.wins, 1);
        assert_eq!(summary.pending, 0);
    }
}
