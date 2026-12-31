//! 股票数据持久化（移植自 stock_monitor `data/stock/stock_db.py`）。
//!
//! **表结构与 PRAGMA 与 Python 版逐字一致**，因此可以：
//! - 直接打开 stock_monitor 已有的 `stocks.db`（两个实现可共存/平滑切换）
//! - 用 Rust 版写入、Python 版读取，或反过来
//!
//! 表：
//! - `stocks(code PK, name NOT NULL, pinyin, abbr, market_type, updated_at)`
//! - `quant_alerts_log(...)`（量化预警日志）
//! - `wave_predictions(...)`（波浪预测历史）
//!
//! 说明：Python 版为绕开 `sqlite3.Connection` 的线程归属限制做了连接池 +
//! 线程本地连接；Rust 侧由调用方持有一个连接（`Connection` 非 `Sync`，
//! 跨线程请用互斥锁包裹或每线程一个实例）。

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::error::{Error, Result};

/// 一条股票记录
#[derive(Debug, Clone, PartialEq)]
pub struct StockRecord {
    /// 完整代码（`sh600000` / `sz000559` / `hk00700`）
    pub code: String,
    pub name: String,
    /// 拼音（搜索用），可为空
    pub pinyin: Option<String>,
    /// 拼音缩写（搜索用），可为空
    pub abbr: Option<String>,
    /// `A` / `INDEX` / `HK`
    pub market_type: Option<String>,
}

impl StockRecord {
    /// 仅带代码与名称构造（其余字段为空）
    pub fn new(code: impl Into<String>, name: impl Into<String>) -> Self {
        let code = code.into();
        Self {
            market_type: Some(market_type_for(&code).to_string()),
            code,
            name: name.into(),
            pinyin: None,
            abbr: None,
        }
    }
}

/// 按代码前缀判定市场类型（与 Python 版 `insert_stocks` 的规则一致）
pub fn market_type_for(code: &str) -> &'static str {
    if code.starts_with("hk") {
        "HK"
    } else if code.starts_with("sh000") || code.starts_with("sz399") {
        "INDEX"
    } else {
        "A"
    }
}

/// LIKE 模式转义（与 Python 版 `_escape_like_pattern` 一致）
pub fn escape_like_pattern(keyword: &str) -> String {
    let escaped = keyword
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS stocks (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    pinyin TEXT,
    abbr TEXT,
    market_type TEXT,
    updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_name ON stocks(name);
CREATE INDEX IF NOT EXISTS idx_market_type ON stocks(market_type);

CREATE TABLE IF NOT EXISTS quant_alerts_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp DATETIME DEFAULT CURRENT_TIMESTAMP,
    symbol TEXT NOT NULL,
    name TEXT,
    signal_type TEXT NOT NULL,
    timeframe TEXT NOT NULL,
    status TEXT NOT NULL,
    price REAL,
    win_rate REAL
);
CREATE INDEX IF NOT EXISTS idx_qlog_symbol ON quant_alerts_log(symbol);
CREATE INDEX IF NOT EXISTS idx_qlog_time ON quant_alerts_log(timestamp);

CREATE TABLE IF NOT EXISTS wave_predictions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    symbol TEXT NOT NULL,
    prediction_time DATETIME DEFAULT CURRENT_TIMESTAMP,
    wave TEXT NOT NULL,
    trend TEXT NOT NULL,
    confidence REAL,
    price_at_prediction REAL,
    target_price REAL,
    timeframe TEXT,
    is_verified BOOLEAN DEFAULT FALSE,
    verification_time DATETIME,
    actual_outcome TEXT,
    profit_loss_pct REAL,
    notes TEXT
);
CREATE INDEX IF NOT EXISTS idx_wp_symbol ON wave_predictions(symbol);
CREATE INDEX IF NOT EXISTS idx_wp_time ON wave_predictions(prediction_time);
CREATE INDEX IF NOT EXISTS idx_wp_verified ON wave_predictions(is_verified);
"#;

const UPSERT_SQL: &str = r#"
INSERT INTO stocks (code, name, pinyin, abbr, market_type, updated_at)
VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
ON CONFLICT(code) DO UPDATE SET
    name = excluded.name,
    pinyin = excluded.pinyin,
    abbr = excluded.abbr,
    market_type = excluded.market_type,
    updated_at = CURRENT_TIMESTAMP
WHERE
    stocks.name IS NOT excluded.name OR
    stocks.pinyin IS NOT excluded.pinyin OR
    stocks.abbr IS NOT excluded.abbr OR
    stocks.market_type IS NOT excluded.market_type
"#;

const SELECT_COLS: &str = "SELECT code, name, pinyin, abbr, market_type FROM stocks";

/// 股票数据库（与 Python 版同一份 schema）
pub struct StockStore {
    conn: Connection,
}

impl StockStore {
    /// 打开（不存在则创建）数据库文件，建表并设置 PRAGMA
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.apply_pragmas()?;
        store.init_schema()?;
        Ok(store)
    }

    /// 以**只读**方式打开已有数据库（不建表、不写 PRAGMA）。
    ///
    /// 用于读取 stock_monitor 的生产库、做比对或只读展示，保证零副作用。
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        Ok(Self { conn })
    }

    /// 内存数据库（测试用）
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn apply_pragmas(&self) -> Result<()> {
        // journal_mode 在纯内存库上不可设为 WAL，失败不算错误
        let _ = self.conn.pragma_update(None, "journal_mode", "WAL");
        self.conn.execute_batch(
            "PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-64000;
             PRAGMA temp_store=MEMORY;
             PRAGMA mmap_size=268435456;",
        )?;
        Ok(())
    }

    /// 建表 + 建索引（幂等）
    pub fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA)?;
        Ok(())
    }

    /// 批量插入/更新（UPSERT）。
    ///
    /// 与 Python 版一致：
    /// - `code` 或 `name` 为空的记录跳过
    /// - 字段未变化时不触发更新（`WHERE` 子句）
    /// - 返回实际处理的记录数（不含跳过项）
    pub fn upsert_stocks(&self, stocks: &[StockRecord]) -> Result<usize> {
        let mut count = 0usize;
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(UPSERT_SQL)?;
            for s in stocks {
                if s.code.is_empty() || s.name.is_empty() {
                    continue;
                }
                stmt.execute(rusqlite::params![
                    s.code,
                    s.name,
                    s.pinyin,
                    s.abbr,
                    s.market_type
                ])?;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    /// 按代码精确查询
    pub fn get_by_code(&self, code: &str) -> Result<Option<StockRecord>> {
        let row = self
            .conn
            .query_row(&format!("{SELECT_COLS} WHERE code = ?1"), [code], map_row)
            .optional()?;
        Ok(row)
    }

    /// 搜索（代码精确匹配优先，其次名称/拼音/缩写模糊匹配）
    ///
    /// 排序与 Python 版一致：命中方式 1~4 分组，再按 code 升序。
    pub fn search(&self, keyword: &str, limit: usize) -> Result<Vec<StockRecord>> {
        let pattern = escape_like_pattern(keyword);
        let sql = r#"
            SELECT code, name, pinyin, abbr, market_type
            FROM stocks
            WHERE code = ?1 OR name LIKE ?2 ESCAPE '\' OR pinyin LIKE ?2 ESCAPE '\' OR abbr LIKE ?2 ESCAPE '\'
            ORDER BY
                CASE
                    WHEN code = ?1 THEN 1
                    WHEN name LIKE ?2 ESCAPE '\' THEN 2
                    WHEN pinyin LIKE ?2 ESCAPE '\' THEN 3
                    WHEN abbr LIKE ?2 ESCAPE '\' THEN 4
                    ELSE 5
                END,
                code
            LIMIT ?3
        "#;
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(rusqlite::params![keyword, pattern, limit as i64], map_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 按市场类型查询（`A` / `INDEX` / `HK`）
    pub fn by_market_type(&self, market_type: &str) -> Result<Vec<StockRecord>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{SELECT_COLS} WHERE market_type = ?1"))?;
        let rows = stmt.query_map([market_type], map_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 全部股票（按代码升序）
    pub fn all(&self) -> Result<Vec<StockRecord>> {
        let mut stmt = self.conn.prepare(&format!("{SELECT_COLS} ORDER BY code"))?;
        let rows = stmt.query_map([], map_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// 股票总数
    pub fn count(&self) -> Result<i64> {
        let n = self
            .conn
            .query_row("SELECT COUNT(*) FROM stocks", [], |r| r.get(0))?;
        Ok(n)
    }

    /// 是否为空库
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.count()? == 0)
    }

    /// 底层连接（高级用法：自定义查询、事务）
    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<StockRecord> {
    Ok(StockRecord {
        code: row.get(0)?,
        name: row.get(1)?,
        pinyin: row.get(2)?,
        abbr: row.get(3)?,
        market_type: row.get(4)?,
    })
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Store(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<StockRecord> {
        vec![
            StockRecord {
                code: "sh600000".into(),
                name: "浦发银行".into(),
                pinyin: Some("pufayinhang".into()),
                abbr: Some("pfyh".into()),
                market_type: Some("A".into()),
            },
            StockRecord {
                code: "sh000001".into(),
                name: "上证指数".into(),
                pinyin: Some("shangzhengzhishu".into()),
                abbr: Some("szzs".into()),
                market_type: Some("INDEX".into()),
            },
            StockRecord {
                code: "hk00700".into(),
                name: "腾讯控股".into(),
                pinyin: None,
                abbr: None,
                market_type: Some("HK".into()),
            },
        ]
    }

    #[test]
    fn upsert_and_query() {
        let db = StockStore::open_in_memory().unwrap();
        assert!(db.is_empty().unwrap());
        assert_eq!(db.upsert_stocks(&sample()).unwrap(), 3);
        assert_eq!(db.count().unwrap(), 3);

        let pufa = db.get_by_code("sh600000").unwrap().unwrap();
        assert_eq!(pufa.name, "浦发银行");
        assert_eq!(pufa.abbr.as_deref(), Some("pfyh"));

        // 更新（同 code 不同名称）
        let updated = vec![StockRecord {
            name: "浦发银行A".into(),
            ..sample()[0].clone()
        }];
        assert_eq!(db.upsert_stocks(&updated).unwrap(), 1);
        assert_eq!(
            db.get_by_code("sh600000").unwrap().unwrap().name,
            "浦发银行A"
        );
    }

    #[test]
    fn skip_invalid_records() {
        let db = StockStore::open_in_memory().unwrap();
        let bad = vec![
            StockRecord::new("", "空代码"),
            StockRecord::new("sh600519", ""),
            StockRecord::new("sh600519", "贵州茅台"),
        ];
        assert_eq!(db.upsert_stocks(&bad).unwrap(), 1);
        assert_eq!(db.count().unwrap(), 1);
    }

    #[test]
    fn search_ordering_and_escape() {
        let db = StockStore::open_in_memory().unwrap();
        db.upsert_stocks(&sample()).unwrap();

        // 代码精确匹配排第一
        let r = db.search("sh600000", 10).unwrap();
        assert_eq!(r[0].code, "sh600000");

        // 名称模糊
        let r = db.search("银行", 10).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].code, "sh600000");

        // 拼音缩写
        let r = db.search("szzs", 10).unwrap();
        assert_eq!(r[0].code, "sh000001");

        // LIKE 特殊字符被转义（不应把 % 当通配符）
        let r = db.search("%", 10).unwrap();
        assert!(r.is_empty(), "转义后不应匹配全部: {r:?}");

        // limit 生效
        let r = db.search("", 2).unwrap();
        assert!(r.len() <= 2);
    }

    #[test]
    fn market_type_grouping() {
        let db = StockStore::open_in_memory().unwrap();
        db.upsert_stocks(&sample()).unwrap();
        assert_eq!(db.by_market_type("A").unwrap().len(), 1);
        assert_eq!(db.by_market_type("INDEX").unwrap().len(), 1);
        assert_eq!(db.by_market_type("HK").unwrap().len(), 1);
        assert_eq!(db.all().unwrap()[0].code, "hk00700");
    }

    #[test]
    fn market_type_rules() {
        assert_eq!(market_type_for("sh600000"), "A");
        assert_eq!(market_type_for("sh000001"), "INDEX");
        assert_eq!(market_type_for("sz399001"), "INDEX");
        assert_eq!(market_type_for("hk00700"), "HK");
        assert_eq!(market_type_for("sz000001"), "A");
    }

    #[test]
    fn upsert_null_safe_comparison() {
        let db = StockStore::open_in_memory().unwrap();
        let old = StockRecord {
            code: "sh600000".into(),
            name: "浦发银行".into(),
            pinyin: None,
            abbr: None,
            market_type: Some("A".into()),
        };
        db.upsert_stocks(&[old]).unwrap();
        let freeze = || {
            db.connection()
                .execute(
                    "UPDATE stocks SET updated_at = '2000-01-01 00:00:00' WHERE code = 'sh600000'",
                    [],
                )
                .unwrap();
        };
        let updated_at = || -> String {
            db.connection()
                .query_row(
                    "SELECT updated_at FROM stocks WHERE code = 'sh600000'",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        };

        // NULL → 值：旧 pinyin/abbr 为 NULL 时 != 得 NULL（假），IS NOT 必须命中。
        freeze();
        let to_value = StockRecord {
            pinyin: Some("pufayinhang".into()),
            abbr: Some("pfyh".into()),
            ..StockRecord::new("sh600000", "浦发银行")
        };
        db.upsert_stocks(&[to_value]).unwrap();
        let rec = db.get_by_code("sh600000").unwrap().unwrap();
        assert_eq!(rec.pinyin.as_deref(), Some("pufayinhang"));
        assert_eq!(rec.abbr.as_deref(), Some("pfyh"));
        assert_ne!(updated_at(), "2000-01-01 00:00:00");

        // 值 → NULL：同样必须命中并落库为 NULL。
        freeze();
        let to_null = StockRecord {
            pinyin: None,
            abbr: None,
            ..rec.clone()
        };
        db.upsert_stocks(&[to_null]).unwrap();
        let rec = db.get_by_code("sh600000").unwrap().unwrap();
        assert_eq!(rec.pinyin, None);
        assert_eq!(rec.abbr, None);
        assert_ne!(updated_at(), "2000-01-01 00:00:00");

        // NULL → NULL（其余列未变）：IS NOT 对 NULL↔NULL 为假，不应触发更新。
        freeze();
        db.upsert_stocks(std::slice::from_ref(&rec)).unwrap();
        let rec2 = db.get_by_code("sh600000").unwrap().unwrap();
        assert_eq!(rec2.pinyin, None);
        assert_eq!(rec2.abbr, None);
        assert_eq!(updated_at(), "2000-01-01 00:00:00");

        // 可空列 market_type：值 → NULL 也必须命中。
        freeze();
        let mut to_mt_null = rec2.clone();
        to_mt_null.market_type = None;
        db.upsert_stocks(&[to_mt_null]).unwrap();
        let rec3 = db.get_by_code("sh600000").unwrap().unwrap();
        assert_eq!(rec3.market_type, None);
        assert_ne!(updated_at(), "2000-01-01 00:00:00");
    }

    #[test]
    fn opens_existing_python_schema() {
        // 模拟 Python 版写入的库：只建 stocks 表
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stocks.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE stocks (
                    code TEXT PRIMARY KEY, name TEXT NOT NULL, pinyin TEXT, abbr TEXT,
                    market_type TEXT, updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                );
                INSERT INTO stocks (code,name,pinyin,abbr,market_type) VALUES
                    ('sh600519','贵州茅台','guizhoumaotai','gzmt','A');",
            )
            .unwrap();
        }
        let db = StockStore::open(&path).unwrap();
        assert_eq!(db.count().unwrap(), 1);
        assert_eq!(
            db.get_by_code("sh600519").unwrap().unwrap().name,
            "贵州茅台"
        );
    }
}

// ── 阶段 5 追加：wave_predictions 访问函数（A11 / 裁决 8；只在末尾追加）──
// 不改动 `SCHEMA` / `UPSERT_SQL` / `search()` / 任何既有 `pub fn`。
// 沿用既有 `crate::error::Result<T>`（`Error::Store`），不新增错误枚举。

use crate::wave_prediction::{
    empty_stats, profit_loss_pct, stats_from_row, unverified_days_modifier, PredictionInput,
    PredictionRow, PredictionStats, INSERT_PREDICTION_SQL, RECENT_SQL_ALL, RECENT_SQL_SYMBOL,
    SELECT_PRICE_SQL, STATS_SQL_ALL, STATS_SQL_SYMBOL, UNVERIFIED_SQL, UPDATE_VERIFY_SQL,
};

/// S-098 内存库回读校验结构（14 列 / 3 索引 / 行数）。
#[derive(Debug, Clone, PartialEq)]
pub struct WaveTableIntegrity {
    /// 列数。
    pub column_count: usize,
    /// 列名（DDL 顺序）。
    pub column_names: Vec<String>,
    /// 索引名（字典序，保证确定性）。
    pub index_names: Vec<String>,
    /// 行数。
    pub row_count: i64,
}

/// S-099 对齐 `record_prediction`：返回 `lastrowid`；异常映射为 `Err`（真源返回 `-1`）。
pub fn record_wave_prediction(conn: &rusqlite::Connection, input: &PredictionInput) -> Result<i64> {
    conn.execute(
        INSERT_PREDICTION_SQL,
        rusqlite::params![
            input.symbol,
            input.wave,
            input.trend,
            input.confidence,
            input.price_at_prediction,
            input.target_price,
            input.timeframe,
            input.notes
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// S-100 对齐 `verify_prediction`；`now_iso` **注入**（真源 `:135` 的 `datetime.now().isoformat()`）。
/// 查不到 id → `Ok(false)`；`price_at_prediction` 为 0 → 盈亏 0.0；成功 → `Ok(true)`。
pub fn verify_wave_prediction(
    conn: &rusqlite::Connection,
    id: i64,
    outcome: &str,
    current_price: f64,
    notes: &str,
    now_iso: &str,
) -> Result<bool> {
    let row: Option<Option<f64>> = conn
        .query_row(SELECT_PRICE_SQL, [id], |r| r.get::<_, Option<f64>>(0))
        .optional()?;
    let price_at_prediction = match row {
        None => return Ok(false),
        Some(value) => value.unwrap_or(0.0),
    };
    let pl = profit_loss_pct(current_price, price_at_prediction);
    conn.execute(
        UPDATE_VERIFY_SQL,
        rusqlite::params![now_iso, outcome, pl, notes, id],
    )?;
    Ok(true)
}

/// S-101 对齐 `get_prediction_stats`，空表 7 字段全 0。
pub fn wave_prediction_stats(
    conn: &rusqlite::Connection,
    symbol: Option<&str>,
) -> Result<PredictionStats> {
    let row = if let Some(sym) = symbol {
        conn.query_row(STATS_SQL_SYMBOL, [sym], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
            ))
        })
        .optional()?
    } else {
        conn.query_row(STATS_SQL_ALL, [], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<f64>>(4)?,
                r.get::<_, Option<i64>>(5)?,
            ))
        })
        .optional()?
    };

    match row {
        None => Ok(empty_stats()),
        Some((total, correct, wrong, partial, avg_profit, verified_count)) => {
            if total == 0 {
                return Ok(empty_stats());
            }
            Ok(stats_from_row(
                total,
                correct.unwrap_or(0),
                wrong.unwrap_or(0),
                partial.unwrap_or(0),
                avg_profit.unwrap_or(0.0),
                verified_count.unwrap_or(0),
            ))
        }
    }
}

/// 映射 `get_recent_predictions` 的 14 列。
fn map_recent_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PredictionRow> {
    Ok(PredictionRow {
        id: row.get(0)?,
        symbol: row.get(1)?,
        prediction_time: row.get(2)?,
        wave: row.get(3)?,
        trend: row.get(4)?,
        confidence: row.get(5)?,
        price_at_prediction: row.get(6)?,
        target_price: row.get(7)?,
        timeframe: row.get(8)?,
        is_verified: row.get(9)?,
        verification_time: row.get(10)?,
        actual_outcome: row.get(11)?,
        profit_loss_pct: row.get(12)?,
        notes: row.get(13)?,
    })
}

/// 映射 `get_unverified_predictions` 的 10 列（其余字段保持默认 `None`）。
fn map_unverified_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PredictionRow> {
    Ok(PredictionRow {
        id: row.get(0)?,
        symbol: row.get(1)?,
        prediction_time: row.get(2)?,
        wave: row.get(3)?,
        trend: row.get(4)?,
        confidence: row.get(5)?,
        price_at_prediction: row.get(6)?,
        target_price: row.get(7)?,
        timeframe: row.get(8)?,
        notes: row.get(9)?,
        ..PredictionRow::default()
    })
}

/// S-102 对齐 `get_recent_predictions`，14 列映射。
pub fn recent_wave_predictions(
    conn: &rusqlite::Connection,
    symbol: Option<&str>,
    limit: i64,
) -> Result<Vec<PredictionRow>> {
    let sql = if symbol.is_some() {
        RECENT_SQL_SYMBOL
    } else {
        RECENT_SQL_ALL
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = if let Some(sym) = symbol {
        stmt.query_map(rusqlite::params![sym, limit], map_recent_row)?
    } else {
        stmt.query_map([limit], map_recent_row)?
    };
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// S-103 对齐 `get_unverified_predictions`，SQL **逐字复刻**（含 `datetime('now', ?)`）。
pub fn unverified_wave_predictions(
    conn: &rusqlite::Connection,
    days: i64,
) -> Result<Vec<PredictionRow>> {
    let modifier = unverified_days_modifier(days);
    let mut stmt = conn.prepare(UNVERIFIED_SQL)?;
    let rows = stmt.query_map([modifier], map_unverified_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// S-104 内存库回读 14 列 / 3 索引 / 空表不报错。
pub fn wave_predictions_integrity(conn: &rusqlite::Connection) -> Result<WaveTableIntegrity> {
    let column_names: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_info(wave_predictions)")?;
        let names = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        names
    };
    let mut index_names: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA index_list(wave_predictions)")?;
        let names = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        names
    };
    index_names.sort();
    let row_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM wave_predictions", [], |r| r.get(0))?;
    Ok(WaveTableIntegrity {
        column_count: column_names.len(),
        column_names,
        index_names,
        row_count,
    })
}
