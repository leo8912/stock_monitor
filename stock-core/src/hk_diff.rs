//! 阶段 5 · M11：代码表 diff 与 UPSERT SQL 预览（A23 / B08）。
//!
//! # 新增能力，无可对拍基准
//!
//! 真源只有「全量拉取 + UPSERT」（`fetcher.py:183-253` + `stock_db.py:438-518`），
//! **没有 diff、没有 DELETE**（PRD Q3 / Q7 / Q23）：新股仅表现为新记录被插入，退市记录则永久
//! 残留。因此 [`diff_stock_codes`] 的新股 / 退市 / 变更集合是**新增能力、无可对拍基准**，
//! 只保证确定性输出与离线单测覆盖，**不得声称与真源一致**。真实的「退市删除」属 C14，
//! 本模块一律不实现。
//!
//! [`upsert_sql_preview`] 只返回 SQL 文本（B08 dry-run），**不执行、不写库、不回写 conf**；
//! SQL 文本保留真源前导换行、20 / 24 空格缩进、末尾 16 空格；WHERE 已改为 IS NOT
//! null-safe 比较（修正真源 != 遇 NULL 丢弃变更的缺陷）。
//!
//! 本模块零网络、零文件 IO、零真实时钟、零第三方 crate，只依赖 `std` 与 M10 的类型。

use std::collections::BTreeMap;

use crate::hk_codes::{deduplicate_stocks, StockCode};

/// `stock_db.py:481-495` 的 `sql` 三引号字面量，逐字符复刻（含缩进与首尾空白）。
///
/// 与 `store.rs::UPSERT_SQL` 是**两份不同的文本**：后者用 `?1..?5` 编号占位符且无缩进，
/// 此处必须与 Python 真源 B08 口径一致，故保留 `?` 占位符与原样缩进。
const UPSERT_SQL: &str = r#"
                    INSERT INTO stocks (code, name, pinyin, abbr, market_type, updated_at)
                    VALUES (?, ?, ?, ?, ?, CURRENT_TIMESTAMP)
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

/// S-170 代码表差异结果：新股 / 退市候选 / 名称变更，均为代码集合。
///
/// 三个集合按代码**字典序升序**输出（由 `BTreeMap` 迭代保证），同一输入恒定同一输出。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StockDiff {
    /// 仅出现在 `incoming` 的代码（新股）。
    pub added: Vec<String>,
    /// 仅出现在 `baseline` 的代码（退市候选；真源无 DELETE，不触发任何删除）。
    pub removed: Vec<String>,
    /// 两侧都存在但 `name` 不同的代码（重命名 / 名称变更）。
    pub changed: Vec<String>,
}

/// S-171 计算基线 → 新代码表的差异（**新增能力，无可对拍基准**）。
///
/// 语义（本实现自定义，非真源行为）：
/// - 两侧各自先经 [`deduplicate_stocks`] **首胜去重**，与 A22 的保序去重口径一致；
/// - `added` = 仅新表有的代码；`removed` = 仅基线有的代码；
/// - `changed` = 两侧都有且名称不同的代码；
/// - 三者均按代码字典序升序；重复输入、输入顺序不改变结果的确定性。
///
/// 本函数不删除任何数据、不访问数据库；`removed` 只是候选集合，真实删除属 C14（不实现）。
pub fn diff_stock_codes(baseline: &[StockCode], incoming: &[StockCode]) -> StockDiff {
    let base_map = sorted_name_map(baseline);
    let incoming_map = sorted_name_map(incoming);
    let mut diff = StockDiff::default();

    for (code, name) in &incoming_map {
        match base_map.get(code) {
            None => diff.added.push(code.clone()),
            Some(old_name) if old_name != name => diff.changed.push(code.clone()),
            Some(_) => {}
        }
    }
    for code in base_map.keys() {
        if !incoming_map.contains_key(code) {
            diff.removed.push(code.clone());
        }
    }
    diff
}

/// S-172 B08 dry-run：返回 UPSERT SQL 预览文本，**不执行、不写库**。
///
/// `WHERE` 用 `IS NOT` 做 null-safe 比较（真源 `!=` 遇 NULL 得 NULL 会丢弃变更，属有意修正）。
/// 其余逐字符复刻 `stock_db.py:481-495` 的 `sql` 字面量：`?` 占位符原样保留，不绑定参数、
/// 不插值、不改写大小写 / 空白 / 换行。返回 `Vec` 长度等于 `stocks.len()`，每条记录对应
/// 真源 `cursor.executemany(sql, data_to_insert)` 的一次执行；空输入返回空 `Vec`。
///
/// `stock_db.py:470-477` 的 `market_type` 计算在 `executemany` 时以参数绑定，预览文本中
/// 不含任何代码 / 名称值，故本函数不需要也不修改 `crate::store::market_type_for`。
pub fn upsert_sql_preview(stocks: &[StockCode]) -> Vec<String> {
    stocks.iter().map(|_| UPSERT_SQL.to_string()).collect()
}

/// 把代码表折叠为 `code -> name` 的有序映射：先首胜去重，再按 `BTreeMap` 排序保证确定性。
fn sorted_name_map(stocks: &[StockCode]) -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for stock in deduplicate_stocks(stocks) {
        map.insert(stock.code, stock.name);
    }
    map
}
