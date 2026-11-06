//! 拼音只读导入与降级填充（阶段 2 / S2-04）。
//!
//! 主方案 = 只读导入 Python `resources/stocks_base.db` 里已算好的 `pinyin` / `abbr`，
//! 不自研汉字→拼音字典、不引入 pinyin crate。任何失败（文件不存在 / 无表 / 字段缺失 /
//! NULL / 空串）一律静默降级为「保持 None」，不返回 Result、不 panic、不创建文件。
//!
//! # 有意偏差
//! - 数据源为只读导入现成 SQLite，Python 为 `pypinyin` 实时生成。
//! - 降级规则对纯 ASCII 名称生成小写别名、`abbr=None`：Python `Style.FIRST_LETTER`
//!   对非汉字串的行为本会话无法静态确证，保守置 None，需实机对拍。
//! - `contains_cjk` 仅覆盖 CJK 基本区，不引入 unicode crate，扩展区不处理。

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::store::StockRecord;

/// code → (pinyin, abbr)。类型别名同时规避 `clippy::type_complexity`。
pub type PinyinMap = HashMap<String, (Option<String>, Option<String>)>;

/// 【主入口】只读导入现成 SQLite 的 pinyin/abbr，按 code 关联。
///
/// 打开方式：`Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)`
/// （**不加 URI、不加 CREATE**，文件不存在即 Err，绝不创建/写入用户 Python 库）。
/// 查询 `SELECT code, pinyin, abbr FROM stocks`；无该表 / 字段缺失 → 空 Map。
pub fn import_pinyin_from(path: impl AsRef<Path>) -> PinyinMap {
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return PinyinMap::new();
    };
    read_pinyin_map(&conn)
}

/// 私有：从已打开的连接读取（供 `#[cfg(test)]` 用 `Connection::open_in_memory()`
/// 直接测，使单测完全不依赖用户机器上的 db 文件）。
fn read_pinyin_map(conn: &Connection) -> PinyinMap {
    let mut map = PinyinMap::new();
    let Ok(mut stmt) = conn.prepare("SELECT code, pinyin, abbr FROM stocks") else {
        return map;
    };
    let Ok(rows) = stmt.query_map(
        (),
        |row| -> rusqlite::Result<(String, Option<String>, Option<String>)> {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        },
    ) else {
        return map;
    };
    for row in rows {
        let Ok((code, pinyin, abbr)) = row else {
            continue;
        };
        if code.is_empty() {
            continue;
        }
        // NULL 与空串统一归一为 None（有意保留 code 键，语义更可预测）。
        let pinyin = pinyin.filter(|s| !s.is_empty());
        let abbr = abbr.filter(|s| !s.is_empty());
        map.insert(code, (pinyin, abbr));
    }
    map
}

/// 【纯函数，可离线单测】用导入表 + 降级规则填充一批目录记录。
/// 命中 `imported` 时按 code 取 (pinyin, abbr)；未命中时调 `fallback_pinyin(&r.name)`。
/// **只覆盖 `r.pinyin` / `r.abbr`**，`code` / `name` / `market_type` 一律不动。
/// 返回「被填充（pinyin 或 abbr 至少一个为 Some）的记录数」。
pub fn apply_pinyin(records: &mut [StockRecord], imported: &PinyinMap) -> usize {
    let mut filled = 0usize;
    for r in records.iter_mut() {
        let (pinyin, abbr) = match imported.get(&r.code) {
            Some((p, a)) => (p.clone(), a.clone()),
            None => fallback_pinyin(&r.name),
        };
        r.pinyin = pinyin;
        r.abbr = abbr;
        if r.pinyin.is_some() || r.abbr.is_some() {
            filled += 1;
        }
    }
    filled
}

/// 【纯函数】轻量降级规则，无汉字→拼音字典。
///
/// 1. 剥离开头 `*ST`（3 字符）/ `ST`（2 字符）；
/// 2. 去掉所有 ASCII 空格 `' '`（等价 Python `replace(" ", "")`）；
/// 3. `to_lowercase()`；
/// 4. 结果为空或含 CJK 基本区汉字 → `(None, None)`；
/// 5. 纯 ASCII → `(Some(cleaned), None)`。
pub fn fallback_pinyin(name: &str) -> (Option<String>, Option<String>) {
    let stripped = name
        .strip_prefix("*ST")
        .or_else(|| name.strip_prefix("ST"))
        .unwrap_or(name);
    let cleaned = stripped.replace(' ', "").to_lowercase();
    if cleaned.is_empty() || contains_cjk(&cleaned) {
        (None, None)
    } else {
        // 有意偏差：Python Style.FIRST_LETTER 对非汉字串的行为未静态确证，
        // abbr 保守置 None，需实机对拍（不臆造缩写语义）。
        (Some(cleaned), None)
    }
}

/// 私有：CJK 基本区 `'\u{4e00}'..='\u{9fff}'` 判定（不引入 unicode crate）。
fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::StockStore;

    fn create_stocks_table(conn: &Connection) {
        conn.execute_batch(
            "CREATE TABLE stocks (
                code TEXT PRIMARY KEY, name TEXT NOT NULL, pinyin TEXT, abbr TEXT,
                market_type TEXT, updated_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );",
        )
        .unwrap();
    }

    #[test]
    fn import_pinyin_from_memory_db() {
        let conn = Connection::open_in_memory().unwrap();
        create_stocks_table(&conn);
        conn.execute_batch(
            "INSERT INTO stocks (code,name,pinyin,abbr,market_type) VALUES
                ('sh600519','贵州茅台','guizhoumaotai','gzmt','A'),
                ('sz000001','平安银行','pinganyinhang','payh','A');",
        )
        .unwrap();

        let map = read_pinyin_map(&conn);
        assert_eq!(map.len(), 2);
        assert_eq!(
            map.get("sh600519"),
            Some(&(Some("guizhoumaotai".to_string()), Some("gzmt".to_string())))
        );
        assert_eq!(
            map.get("sz000001"),
            Some(&(Some("pinganyinhang".to_string()), Some("payh".to_string())))
        );
    }

    #[test]
    fn import_pinyin_missing_table_returns_empty() {
        // 无 stocks 表
        let conn = Connection::open_in_memory().unwrap();
        assert!(read_pinyin_map(&conn).is_empty());
        // 有表但缺 pinyin/abbr 字段 → prepare 失败 → 空 Map，不 panic
        let conn2 = Connection::open_in_memory().unwrap();
        conn2
            .execute_batch("CREATE TABLE stocks (code TEXT PRIMARY KEY);")
            .unwrap();
        assert!(read_pinyin_map(&conn2).is_empty());
    }

    #[test]
    fn import_pinyin_null_and_empty_strings_are_none() {
        let conn = Connection::open_in_memory().unwrap();
        create_stocks_table(&conn);
        conn.execute_batch(
            "INSERT INTO stocks (code,name,pinyin,abbr,market_type) VALUES
                ('sh600001','甲',NULL,NULL,'A'),
                ('sh600002','乙','','','A'),
                ('sh600003','丙','p3',NULL,'A');",
        )
        .unwrap();

        let map = read_pinyin_map(&conn);
        assert_eq!(map.get("sh600001"), Some(&(None, None)));
        assert_eq!(map.get("sh600002"), Some(&(None, None)));
        assert_eq!(map.get("sh600003"), Some(&(Some("p3".to_string()), None)));
    }

    #[test]
    fn import_pinyin_from_read_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stocks_base.db");
        {
            let conn = Connection::open(&path).unwrap();
            create_stocks_table(&conn);
            conn.execute_batch(
                "INSERT INTO stocks (code,name,pinyin,abbr,market_type) VALUES
                    ('sh600519','贵州茅台','guizhoumaotai','gzmt','A');",
            )
            .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let map = import_pinyin_from(&path);
        assert_eq!(
            map.get("sh600519"),
            Some(&(Some("guizhoumaotai".to_string()), Some("gzmt".to_string())))
        );
        // 只读打开不得改动源库一个字节（无 CREATE / 无写 PRAGMA）
        let after = std::fs::read(&path).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn import_pinyin_missing_file_returns_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("does_not_exist.db");
        assert!(!path.exists());
        let map = import_pinyin_from(&path);
        assert!(map.is_empty());
        // 关键：只读打开（无 SQLITE_OPEN_CREATE）绝不创建文件
        assert!(!path.exists());
    }

    #[test]
    fn apply_pinyin_fills_only_pinyin_abbr() {
        let mut records = vec![
            StockRecord::new("sh600519", "贵州茅台"),
            StockRecord::new("sz000001", "平安银行"),
        ];
        let before_codes: Vec<String> = records.iter().map(|r| r.code.clone()).collect();
        let before_names: Vec<String> = records.iter().map(|r| r.name.clone()).collect();
        let before_mt: Vec<Option<String>> =
            records.iter().map(|r| r.market_type.clone()).collect();

        let mut imported = PinyinMap::new();
        imported.insert(
            "sh600519".to_string(),
            (Some("guizhoumaotai".to_string()), Some("gzmt".to_string())),
        );
        let filled = apply_pinyin(&mut records, &imported);
        assert_eq!(filled, 1);
        assert_eq!(records[0].pinyin.as_deref(), Some("guizhoumaotai"));
        assert_eq!(records[0].abbr.as_deref(), Some("gzmt"));
        // 未命中且含 CJK → 保持 None
        assert_eq!(records[1].pinyin, None);
        assert_eq!(records[1].abbr, None);

        // code / name / market_type 逐字段不变
        assert_eq!(
            records.iter().map(|r| r.code.clone()).collect::<Vec<_>>(),
            before_codes
        );
        assert_eq!(
            records.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
            before_names
        );
        assert_eq!(
            records
                .iter()
                .map(|r| r.market_type.clone())
                .collect::<Vec<_>>(),
            before_mt
        );
    }

    #[test]
    fn apply_pinyin_fallback_for_new_stock() {
        let mut records = vec![
            StockRecord::new("hk00700", "TENCENT"),
            StockRecord::new("sh600519", "贵州茅台"),
            StockRecord::new("sh600001", ""),
        ];
        let imported = PinyinMap::new();
        let filled = apply_pinyin(&mut records, &imported);
        assert_eq!(filled, 1);
        assert_eq!(records[0].pinyin.as_deref(), Some("tencent"));
        assert_eq!(records[0].abbr, None);
        assert_eq!(records[1].pinyin, None);
        assert_eq!(records[1].abbr, None);
        assert_eq!(records[2].pinyin, None);
        assert_eq!(records[2].abbr, None);
    }

    #[test]
    fn fallback_pinyin_strips_st_prefix() {
        assert_eq!(fallback_pinyin("*ST 茅台"), (None, None));
        assert_eq!(fallback_pinyin("ST贵州茅台"), (None, None));
        assert_eq!(
            fallback_pinyin("*ST TIGER"),
            (Some("tiger".to_string()), None)
        );
        assert_eq!(
            fallback_pinyin("ST TIGER"),
            (Some("tiger".to_string()), None)
        );
    }

    #[test]
    fn fallback_pinyin_keeps_none_for_cjk_and_empty() {
        assert_eq!(fallback_pinyin(""), (None, None));
        assert_eq!(fallback_pinyin("   "), (None, None));
        assert_eq!(fallback_pinyin("贵州茅台"), (None, None));
        assert_eq!(fallback_pinyin("*ST 茅台"), (None, None));
        assert_eq!(fallback_pinyin("ST贵州茅台"), (None, None));
    }

    #[test]
    fn fallback_pinyin_ascii_alias() {
        assert_eq!(
            fallback_pinyin("TENCENT"),
            (Some("tencent".to_string()), None)
        );
        assert_eq!(
            fallback_pinyin("*ST TIGER"),
            (Some("tiger".to_string()), None)
        );
        assert_eq!(fallback_pinyin("00700"), (Some("00700".to_string()), None));
    }

    #[test]
    fn apply_pinyin_then_search_by_abbr() {
        // 端到端：模拟 WorkerMsg::Catalog 产出的目录记录（pinyin/abbr 均为 None）
        let mut records = vec![
            StockRecord::new("sh600519", "贵州茅台"),
            StockRecord::new("hk00700", "腾讯控股"),
        ];
        let mut imported = PinyinMap::new();
        imported.insert(
            "sh600519".to_string(),
            (Some("guizhoumaotai".to_string()), Some("gzmt".to_string())),
        );
        assert_eq!(apply_pinyin(&mut records, &imported), 1);

        let db = StockStore::open_in_memory().unwrap();
        db.upsert_stocks(&records).unwrap();
        // 缩写 / 全拼 / 中文名称三种检索均命中 sh600519
        for kw in ["gzmt", "guizhoumaotai", "茅台"] {
            let hits = db.search(kw, 8).unwrap();
            assert!(
                hits.iter().any(|r| r.code == "sh600519"),
                "搜索 {kw} 应命中 sh600519"
            );
        }
    }
}
