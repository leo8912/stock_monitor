//! 桌面推送通知的统一历史（封单预警、AI 解读），独立 sqlite 文件，
//! 历史页与指标观察（indicator_journal）合并展示。
//! 指标观察保留自己的结构化去重表；这里只记录「实际弹出过的通知」，
//! 推送失败不落盘，保证历史 = 用户看到过的通知。
use rusqlite::{params, Connection};
use std::path::Path;
use std::time::Duration;

/// 推送类别：与历史页展示一一对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushKind {
    /// 封单骤减 / 开板预警。
    SealAlert,
    /// 封单事件的 AI 解读推送。
    AiInterpret,
}

impl PushKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::SealAlert => "seal",
            Self::AiInterpret => "ai",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SealAlert => "封单预警",
            Self::AiInterpret => "AI解读",
        }
    }

    fn from_key(key: &str) -> Self {
        if key == "ai" {
            Self::AiInterpret
        } else {
            Self::SealAlert
        }
    }
}

#[derive(Clone, Debug)]
pub struct NotificationRecord {
    pub id: i64,
    pub created_at: String,
    pub kind: PushKind,
    pub symbol: String,
    pub name: String,
    pub title: String,
    pub message: String,
}

pub struct NotificationJournal {
    conn: Connection,
}

impl NotificationJournal {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        // 封单预警与 AI 解读来自不同线程，短连接并发写可能撞锁，给 1 秒重试窗口。
        conn.busy_timeout(Duration::from_secs(1))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS desktop_notifications (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                kind TEXT NOT NULL,
                symbol TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL DEFAULT '',
                title TEXT NOT NULL DEFAULT '',
                message TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_desktop_notifications_created
                ON desktop_notifications(created_at DESC, id DESC);",
        )?;
        Ok(Self { conn })
    }

    /// 追加一条推送记录；created_at 由调用方生成，与 indicator_journal 同一格式。
    pub fn record(
        &self,
        kind: PushKind,
        symbol: &str,
        name: &str,
        title: &str,
        message: &str,
        created_at: &str,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO desktop_notifications(created_at,kind,symbol,name,title,message)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![created_at, kind.key(), symbol, name, title, message],
        )?;
        Ok(())
    }

    pub fn recent(&self, limit: usize) -> rusqlite::Result<Vec<NotificationRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id,created_at,kind,symbol,name,title,message
             FROM desktop_notifications ORDER BY created_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit.clamp(1, 500) as i64], |r| {
                let kind: String = r.get(2)?;
                Ok(NotificationRecord {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    kind: PushKind::from_key(&kind),
                    symbol: r.get(3)?,
                    name: r.get(4)?,
                    title: r.get(5)?,
                    message: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn count(&self) -> rusqlite::Result<i64> {
        self.conn
            .query_row("SELECT COUNT(*) FROM desktop_notifications", [], |r| {
                r.get(0)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "stock-core-notif-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn record_and_recent_roundtrip_keeps_order() {
        let dir = temp_dir("roundtrip");
        let journal = NotificationJournal::open(dir.join("n.sqlite")).unwrap();
        journal
            .record(
                PushKind::SealAlert,
                "sz000559",
                "浪潮海工",
                "🚨 涨停封单撤离: 浪潮海工 (sz000559)",
                "📊 封单量: 100 → 60 股",
                "2026-12-24 10:30:00",
            )
            .unwrap();
        journal
            .record(
                PushKind::AiInterpret,
                "sz000559",
                "浪潮海工",
                "🤖 AI解读: 浪潮海工 (sz000559)",
                "结论：短线分歧加大",
                "2026-12-24 10:31:00",
            )
            .unwrap();
        let rows = journal.recent(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, PushKind::AiInterpret);
        assert_eq!(rows[0].created_at, "2026-12-24 10:31:00");
        assert_eq!(rows[1].kind, PushKind::SealAlert);
        assert_eq!(rows[1].symbol, "sz000559");
        assert_eq!(journal.count().unwrap(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_respects_limit_and_unknown_kind_falls_back() {
        let dir = temp_dir("limit");
        let journal = NotificationJournal::open(dir.join("n.sqlite")).unwrap();
        for i in 0..5 {
            journal
                .record(
                    PushKind::SealAlert,
                    "sh600519",
                    "贵州茅台",
                    "标题",
                    &format!("正文 {i}"),
                    &format!("2026-12-24 10:0{i}:00"),
                )
                .unwrap();
        }
        assert_eq!(journal.recent(3).unwrap().len(), 3);
        let conn = rusqlite::Connection::open(dir.join("n.sqlite")).unwrap();
        conn.execute("INSERT INTO desktop_notifications(created_at,kind,message) VALUES ('2026-12-24 11:00:00','other','未知类别')", [])
            .unwrap();
        drop(conn);
        let rows = journal.recent(10).unwrap();
        assert_eq!(rows[0].kind, PushKind::SealAlert);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
