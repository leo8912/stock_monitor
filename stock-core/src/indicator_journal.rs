//! 指标提醒历史，独立于需要兼容 Python 的 stocks.db。
use crate::indicator_lab::{Divergence, DivergenceKind};
use rusqlite::{params, Connection};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct IndicatorNotice {
    pub id: i64,
    pub created_at: String,
    pub symbol: String,
    pub name: String,
    pub kind: DivergenceKind,
    pub signal_date: String,
    pub first_date: String,
    pub second_date: String,
    pub rule_version: String,
    pub message: String,
}

pub struct IndicatorJournal {
    conn: Connection,
}
impl IndicatorJournal {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS indicator_notifications (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                symbol TEXT NOT NULL, name TEXT NOT NULL,
                direction TEXT NOT NULL,
                signal_date TEXT NOT NULL, first_date TEXT NOT NULL, second_date TEXT NOT NULL,
                rule_version TEXT NOT NULL, message TEXT NOT NULL,
                UNIQUE(symbol, direction, first_date, second_date, rule_version)
            );
            CREATE INDEX IF NOT EXISTS idx_indicator_notifications_created
                ON indicator_notifications(created_at DESC, id DESC);
            CREATE TABLE IF NOT EXISTS indicator_rule_versions (
                version TEXT PRIMARY KEY, params TEXT NOT NULL, created_at TEXT NOT NULL
            );",
        )?;
        Ok(Self { conn })
    }
    /// 同一标的、方向、两个摆点日期和规则版本只触发一次。新插入返回 true。
    pub fn record_once(
        &self,
        symbol: &str,
        name: &str,
        d: &Divergence,
        version: &str,
        created_at: &str,
        message: &str,
    ) -> rusqlite::Result<bool> {
        let changed = self.conn.execute(
            "INSERT OR IGNORE INTO indicator_notifications
             (created_at,symbol,name,direction,signal_date,first_date,second_date,rule_version,message)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![created_at, symbol, name, d.kind.key(), d.signal_date, d.first_date, d.second_date, version, message],
        )?;
        Ok(changed == 1)
    }
    pub fn recent(&self, limit: usize) -> rusqlite::Result<Vec<IndicatorNotice>> {
        let mut stmt = self.conn.prepare("SELECT id,created_at,symbol,name,direction,signal_date,first_date,second_date,rule_version,message FROM indicator_notifications ORDER BY created_at DESC, id DESC LIMIT ?1")?;
        let rows = stmt
            .query_map([limit.clamp(1, 500) as i64], |r| {
                let direction: String = r.get(4)?;
                Ok(IndicatorNotice {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    symbol: r.get(2)?,
                    name: r.get(3)?,
                    kind: if direction == "top" {
                        DivergenceKind::Top
                    } else {
                        DivergenceKind::Bottom
                    },
                    signal_date: r.get(5)?,
                    first_date: r.get(6)?,
                    second_date: r.get(7)?,
                    rule_version: r.get(8)?,
                    message: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
    pub fn count(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM indicator_notifications", [], |r| {
                r.get(0)
            })
    }
    /// 记录实际用过的规则版本；同一版本只留一行，参数完全不同则按版本号区分。
    pub fn record_rule_version(
        &self,
        version: &str,
        params: &str,
        created_at: &str,
    ) -> rusqlite::Result<bool> {
        let changed=self.conn.execute("INSERT OR IGNORE INTO indicator_rule_versions(version,params,created_at) VALUES (?1,?2,?3)", params![version,params,created_at])?;
        Ok(changed == 1)
    }
}
