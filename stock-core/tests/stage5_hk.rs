//! 阶段 5 · T04 港股代码表离线单测（A21 / A22 / A23 / A24 / B08，共 14 个 `#[test]`）。
//!
//! - A21 / A22 / A24：唯一基准是 Python 真源 `fetcher.py:183-253` / `stock_updater.py:43-58`；
//!   golden 样本全部为「已简体 / ASCII 名称」（繁简转换未实现，属有意偏差 17-15）。
//! - A23（`diff_stock_codes`）与 B08 SQL 预览为**新增能力、无可对拍基准**，只验确定性输出
//!   与离线覆盖（空基线 / 全新 / 全删 / 重命名 / 重复），不声称与真源一致。
//! - 全部输入为固定构造数据：零随机、零真时钟、零网络、零文件 IO、零写库。
//!
//! 注意：收口前 `lib.rs` 只追加了 `pub mod`，尚无阶段 5 的 `pub use` 重导出，因此本测试
//! 通过 `stock_core::hk_codes::*` / `stock_core::hk_diff::*` 模块路径访问；A22 的市场类型
//! 判定走既有 `stock_core::market_type_for`（`store` 函数，零改动）。

use stock_core::hk_codes::{
    build_pinyin, deduplicate_stocks, parse_hk_rows, strip_st_prefix, HkCell, HkRow, StockCode,
    HKEX_MAX_STOCKS_LIMIT,
};
use stock_core::hk_diff::{diff_stock_codes, upsert_sql_preview, StockDiff};
use stock_core::{fallback_pinyin, market_type_for};

/// B08 文本 golden：WHERE 用 `IS NOT` 做 null-safe 比较（修正真源 `!=` 遇 NULL 丢弃变更的缺陷）。
const EXPECTED_UPSERT_SQL: &str = r#"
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

fn row(code: HkCell, name: HkCell) -> HkRow {
    HkRow { code, name }
}

fn text(value: &str) -> HkCell {
    HkCell::Text(value.to_string())
}

fn stock(code: &str, name: &str) -> StockCode {
    StockCode {
        code: code.to_string(),
        name: name.to_string(),
    }
}

// ── A21：HKEX 行列解析（fetcher.py:215-243）──

#[test]
fn parse_hk_rows_two_columns() {
    let rows = vec![
        row(HkCell::Int(700), text("TENCENT")),
        row(text("00001"), text("CKH HOLDINGS")),
    ];
    let got = parse_hk_rows(&rows, true);
    assert_eq!(
        got,
        vec![
            stock("hk00700", "TENCENT"),
            stock("hk00001", "CKH HOLDINGS"),
        ]
    );
    // `hk` 前缀逐字符等价；多余列（has_two_columns 为真）按列位置忽略前两列。
    assert!(got.iter().all(|item| item.code.starts_with("hk")));
    assert_eq!(HKEX_MAX_STOCKS_LIMIT, 10000);
}

#[test]
fn parse_hk_rows_less_than_2_columns_empty() {
    let rows = vec![row(HkCell::Int(700), text("TENCENT"))];
    // len(df.columns) < 2 → 整表返回空（:216）。
    assert!(parse_hk_rows(&rows, false).is_empty());
    assert!(parse_hk_rows(&[], false).is_empty());
    assert!(parse_hk_rows(&[], true).is_empty());
}

#[test]
fn parse_hk_rows_int_float_zfill5() {
    let rows = vec![
        row(HkCell::Int(7), text("A")),
        row(HkCell::Int(700), text("B")),
        row(HkCell::Int(123456), text("C")), // 位数已满 5，不截断
        row(HkCell::Int(0), text("D")),
        row(HkCell::Int(-1), text("E")), // "-1".zfill(5) == "-0001"
        row(HkCell::Float(700.9), text("F")), // int(700.9) == 700
        row(HkCell::Float(1.0), text("G")),
        row(HkCell::Float(-0.5), text("H")), // int(-0.5) == 0
    ];
    assert_eq!(
        parse_hk_rows(&rows, true),
        vec![
            stock("hk00007", "A"),
            stock("hk00700", "B"),
            stock("hk123456", "C"),
            stock("hk00000", "D"),
            stock("hk-0001", "E"),
            stock("hk00700", "F"),
            stock("hk00001", "G"),
            stock("hk00000", "H"),
        ]
    );
}

#[test]
fn parse_hk_rows_digit_string_zfill5() {
    let rows = vec![
        row(text("7"), text("A")),
        row(text("00700"), text("B")),
        row(text("123456"), text("C")),
        row(text("00000"), text("D")),
    ];
    assert_eq!(
        parse_hk_rows(&rows, true),
        vec![
            stock("hk00007", "A"),
            stock("hk00700", "B"),
            stock("hk123456", "C"),
            stock("hk00000", "D"),
        ]
    );
}

#[test]
fn parse_hk_rows_nondigit_skip() {
    // 覆盖「其余 continue 跳过」（:225-226）与 pd.notna 双字段校验（:220）、NaN 跳过。
    let rows = vec![
        row(text("HK00700"), text("A")), // 非纯数字
        row(text("7.0"), text("B")),
        row(text(""), text("C")),
        row(text(" 700"), text("D")),
        row(HkCell::Null, text("E")),                   // code 为空
        row(HkCell::Float(f64::NAN), text("F")),        // code 为 NaN
        row(HkCell::Int(700), HkCell::Null),            // name 为空
        row(HkCell::Int(701), HkCell::Float(f64::NAN)), // name 为 NaN
        row(HkCell::Int(702), text("OK")),
    ];
    assert_eq!(parse_hk_rows(&rows, true), vec![stock("hk00702", "OK")]);
    // ±inf 触发真源 int() 的 OverflowError 路径：中止解析，返回此前已收集部分。
    let aborted = vec![
        row(HkCell::Int(1), text("FIRST")),
        row(HkCell::Float(f64::INFINITY), text("BAD")),
        row(HkCell::Int(2), text("NEVER")),
    ];
    assert_eq!(
        parse_hk_rows(&aborted, true),
        vec![stock("hk00001", "FIRST")]
    );
}

#[test]
fn parse_hk_rows_name_strip_dash_split() {
    let rows = vec![
        row(HkCell::Int(1), text("  TENCENT  ")),         // strip
        row(HkCell::Int(2), text("ABC-DEF")),             // "-" 首段
        row(HkCell::Int(3), text("  ABC - DEF - GHI  ")), // 首段再 strip
        row(HkCell::Int(4), text("-LEADING")),            // 首段为空
        row(HkCell::Int(5), text("NO-DASH-HERE")),
        row(HkCell::Int(6), HkCell::Int(2024)), // str(2024)
        row(HkCell::Int(7), HkCell::Float(2024.0)), // str(2024.0)
    ];
    assert_eq!(
        parse_hk_rows(&rows, true),
        vec![
            stock("hk00001", "TENCENT"),
            stock("hk00002", "ABC"),
            stock("hk00003", "ABC"),
            stock("hk00004", ""),
            stock("hk00005", "NO"),
            stock("hk00006", "2024"),
            stock("hk00007", "2024.0"),
        ]
    );
}

// ── A22：保序去重 + market_type_for（复用既有 store 函数）──

#[test]
fn deduplicate_stocks_preserves_order() {
    let stocks = vec![
        stock("hk00700", "TENCENT"),
        stock("hk00001", "CKH"),
        stock("hk00700", "TENCENT-DUP"), // 重复代码，首次出现者胜
        stock("hk00002", "CLP"),
        stock("hk00001", "CKH-DUP"),
    ];
    assert_eq!(
        deduplicate_stocks(&stocks),
        vec![
            stock("hk00700", "TENCENT"),
            stock("hk00001", "CKH"),
            stock("hk00002", "CLP"),
        ]
    );
    assert!(deduplicate_stocks(&[]).is_empty());

    // 端到端：解析（Int 与数字字符串归一到同一代码）后再保序去重。
    let rows = vec![
        row(HkCell::Int(700), text("A")),
        row(text("00700"), text("B")),
    ];
    assert_eq!(
        deduplicate_stocks(&parse_hk_rows(&rows, true)),
        vec![stock("hk00700", "A")]
    );
}

#[test]
fn market_type_for_hk_sh000_sz399() {
    assert_eq!(market_type_for("hk00700"), "HK");
    assert_eq!(market_type_for("hk"), "HK");
    assert_eq!(market_type_for("sh000001"), "INDEX");
    assert_eq!(market_type_for("sz399001"), "INDEX");
    assert_eq!(market_type_for("sh600519"), "A");
    assert_eq!(market_type_for("sz000001"), "A");
    assert_eq!(market_type_for("bj430047"), "A");
    assert_eq!(market_type_for(""), "A");

    let parsed = parse_hk_rows(&[row(HkCell::Int(700), text("TENCENT"))], true);
    assert_eq!(market_type_for(&parsed[0].code), "HK");
}

// ── A24：前缀剥离 + 拼音规则（阶段 2 既有行为零改动）──

#[test]
fn strip_st_prefix_only_leading() {
    assert_eq!(strip_st_prefix("*ST TIGER"), " TIGER"); // 只剥前缀，不去空格
    assert_eq!(strip_st_prefix("ST TIGER"), " TIGER");
    assert_eq!(strip_st_prefix("TIGER"), "TIGER");
    assert_eq!(strip_st_prefix("MID ST NAME"), "MID ST NAME");
    assert_eq!(strip_st_prefix("STST"), "ST"); // 只剥一次开头
    assert_eq!(strip_st_prefix("*ST*ST"), "*ST");
    assert_eq!(strip_st_prefix("st LOWER"), "st LOWER"); // 大小写敏感
    assert_eq!(strip_st_prefix(""), "");
}

#[test]
fn build_pinyin_reuses_fallback() {
    for name in [
        "TENCENT",
        "*ST TIGER",
        "ST TIGER",
        "  HSBC  ",
        "00700",
        "腾讯控股",
        "",
        "ST",
        "*ST",
    ] {
        assert_eq!(build_pinyin(name), fallback_pinyin(name), "name={name}");
    }
    assert_eq!(build_pinyin("*ST TIGER"), (Some("tiger".to_string()), None));
    assert_eq!(build_pinyin("TENCENT"), (Some("tencent".to_string()), None));
    assert_eq!(build_pinyin("腾讯控股"), (None, None));
}

// ── A23：代码表 diff（新增能力，无可对拍基准，只验确定性）──

#[test]
fn diff_empty_baseline() {
    // 空基线 + 空输入：三个集合全空。
    assert_eq!(diff_stock_codes(&[], &[]), StockDiff::default());

    // 空基线 + 非空输入：全部 added，按代码字典序升序（确定性）。
    let incoming = vec![
        stock("hk00700", "TENCENT"),
        stock("hk00001", "CKH"),
        stock("hk00002", "CLP"),
    ];
    let expected = StockDiff {
        added: vec![
            "hk00001".to_string(),
            "hk00002".to_string(),
            "hk00700".to_string(),
        ],
        removed: Vec::new(),
        changed: Vec::new(),
    };
    assert_eq!(diff_stock_codes(&[], &incoming), expected);
    assert_eq!(diff_stock_codes(&[], &incoming), expected); // 同输入恒定同输出
}

#[test]
fn diff_all_new_and_all_removed() {
    let baseline = vec![stock("hk00001", "A"), stock("hk00002", "B")];

    // 全删：incoming 为空，全部进入 removed（只是候选集合，不触发任何真实删除）。
    assert_eq!(
        diff_stock_codes(&baseline, &[]),
        StockDiff {
            added: Vec::new(),
            removed: vec!["hk00001".to_string(), "hk00002".to_string()],
            changed: Vec::new(),
        }
    );

    // 混合：新增 2 / 删除 1 / 不变 1 / 无变更。
    let incoming = vec![
        stock("hk00002", "B"),
        stock("hk00003", "C"),
        stock("hk00004", "D"),
    ];
    let diff = diff_stock_codes(&baseline, &incoming);
    assert_eq!(
        diff.added,
        vec!["hk00003".to_string(), "hk00004".to_string()]
    );
    assert_eq!(diff.removed, vec!["hk00001".to_string()]);
    assert!(diff.changed.is_empty());
}

#[test]
fn diff_changed_and_duplicate_deterministic() {
    // 基线含重复代码：按 A22 口径首个出现者胜。
    let baseline = vec![
        stock("hk00700", "TENCENT"),
        stock("hk00001", "OLD NAME"),
        stock("hk00001", "SECOND BASELINE NAME"),
    ];
    let incoming = vec![
        stock("hk00700", "TENCENT"),      // 不变
        stock("hk00001", "NEW NAME"),     // 重命名
        stock("hk00001", "ANOTHER NAME"), // 重复，首胜
        stock("hk00002", "CLP"),          // 新股
    ];
    let diff = diff_stock_codes(&baseline, &incoming);
    assert_eq!(diff.added, vec!["hk00002".to_string()]);
    assert!(diff.removed.is_empty());
    assert_eq!(diff.changed, vec!["hk00001".to_string()]);

    // 打乱 incoming 顺序后结果不变（首胜去重 + BTreeMap 排序）。
    let reordered = vec![
        stock("hk00002", "CLP"),
        stock("hk00001", "NEW NAME"),
        stock("hk00001", "ANOTHER NAME"),
        stock("hk00700", "TENCENT"),
    ];
    assert_eq!(diff_stock_codes(&baseline, &reordered), diff);
    assert_eq!(diff_stock_codes(&baseline, &incoming), diff);

    // 重复项顺序反向时仍确定性：首个 incoming 名称胜出，变更集合不变。
    let reversed = vec![
        stock("hk00001", "ANOTHER NAME"),
        stock("hk00001", "NEW NAME"),
    ];
    assert_eq!(
        diff_stock_codes(&baseline, &reversed).changed,
        vec!["hk00001".to_string()]
    );
}

// ── B08：UPSERT SQL 预览（只返回文本，不执行、不写库）──

#[test]
fn upsert_sql_preview_no_execution() {
    let stocks = vec![stock("hk00700", "TENCENT"), stock("hk00001", "CKH")];
    let preview = upsert_sql_preview(&stocks);
    assert_eq!(preview.len(), stocks.len());
    for sql in &preview {
        assert_eq!(sql, EXPECTED_UPSERT_SQL); // 与修正后的 B08 口径逐字符
        assert!(sql.contains("ON CONFLICT(code) DO UPDATE SET"));
        assert!(sql.contains("CURRENT_TIMESTAMP"));
        assert!(sql.contains("?, ?, ?, ?, ?"));
        assert!(!sql.contains("DELETE"));
        assert!(!sql.contains("hk00700")); // 纯文本占位符，未绑定任何参数
    }
    assert!(upsert_sql_preview(&[]).is_empty());
    assert_eq!(upsert_sql_preview(&stocks), preview); // 确定性
    assert_eq!(HKEX_MAX_STOCKS_LIMIT, 10000);
}
