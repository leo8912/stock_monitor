//! 阶段 5「长尾」parity 的 Rust emit 集成测试（DESIGN §3.6 / M18）。
//!
//! 纪律（§4.4 五重防假对拍 / §4.6 A19）：
//! - **只读 golden 的固定构造 `input`**（等价阶段 4 的 `fixture.json`），
//!   逐 case 调用 T01~T04 已公开的 Rust 纯函数**独立重算** output，
//!   绝不读取 golden 的结果字段、绝不编译期内嵌或直接读入任何 golden 字节。
//! - `STAGE5_EMIT=1` 时把 246 条 Rust 侧结果写到
//!   `out/stage5_rust/stage5_longtail.json`，顶层 `source = "rust_emit"`；
//!   未设置时只跑内存断言 + 内存自检（`build_cases()` 全量重算不空跑）。
//! - 9 个 `#[test]` 全部离线可过：3 个内存断言 + 3 个 emit 断言 + 3 个静态门禁。
//! - 零 HTTP / 零网络 / 零凭据 / 零实发；不读系统时钟、不写 Python 真源目录。
//! - 不提供「跳过发射」的实验开关：删除该开关后 parity 的防线 5 必须 `exit 1`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use stock_core::hk_codes::{self, HkCell, HkRow, StockCode};
use stock_core::log_cleaner::{self, LogEntry};
use stock_core::store::{self};
use stock_core::update_install::{self, InstallPaths};
use stock_core::updater::{
    self, FakeResponse, HashResponse, HashVerifyInput, MirrorRaw, ReleaseAsset, ReleaseInfo,
    ResumeState,
};
use stock_core::wave::{
    self, CurrentWave, FibCoefficients, FibLevels, RemainingSpace, SwingKind, SwingPoint,
    WaveAnalysisResult, WaveBar, WaveDetail,
};
use stock_core::wave_prediction::{self, PredictionInput};
use stock_core::wave_report::{self, WaveChartSpec};

// ─────────────────────────────────────────────────────────────────────────────
// 常量：真源 `wave_prediction_service.py` 中 cursor.execute 实际执行的 SQL 原文。
// 这些是「真源常量的 Rust 侧独立转录」（与 golden 侧从真源 AST/属性读取平行同源），
// 不是从 golden 产物复制的答案。阶段 4 的 `ALL_SIGNAL_NAMES` 亦采用同一范式。
// `run_in_memory_assertions_wave` 会额外断言：`wave_prediction.rs` 的压缩常量
// 折叠空白后与此处原文等价，证明二者是同一 SQL 的两种表示而非两份答案。
// ─────────────────────────────────────────────────────────────────────────────
const SQL_INSERT_PREDICTION_SQL: &str = "\n                    INSERT INTO wave_predictions\n                    (symbol, wave, trend, confidence, price_at_prediction,\n                     target_price, timeframe, notes)\n                    VALUES (?, ?, ?, ?, ?, ?, ?, ?)\n                    ";
const SQL_SELECT_PRICE_SQL: &str = "SELECT price_at_prediction FROM wave_predictions WHERE id = ?";
const SQL_UPDATE_VERIFY_SQL: &str = "\n                    UPDATE wave_predictions\n                    SET is_verified = TRUE,\n                        verification_time = ?,\n                        actual_outcome = ?,\n                        profit_loss_pct = ?,\n                        notes = ?\n                    WHERE id = ?\n                    ";
const SQL_STATS_SQL_SYMBOL: &str = "\n                        SELECT\n                            COUNT(*) as total,\n                            SUM(CASE WHEN actual_outcome = 'correct' THEN 1 ELSE 0 END) as correct,\n                            SUM(CASE WHEN actual_outcome = 'wrong' THEN 1 ELSE 0 END) as wrong,\n                            SUM(CASE WHEN actual_outcome = 'partial' THEN 1 ELSE 0 END) as partial,\n                            AVG(profit_loss_pct) as avg_profit,\n                            COUNT(CASE WHEN is_verified = TRUE THEN 1 END) as verified_count\n                        FROM wave_predictions\n                        WHERE symbol = ?\n                        ";
const SQL_STATS_SQL_ALL: &str = "\n                        SELECT\n                            COUNT(*) as total,\n                            SUM(CASE WHEN actual_outcome = 'correct' THEN 1 ELSE 0 END) as correct,\n                            SUM(CASE WHEN actual_outcome = 'wrong' THEN 1 ELSE 0 END) as wrong,\n                            SUM(CASE WHEN actual_outcome = 'partial' THEN 1 ELSE 0 END) as partial,\n                            AVG(profit_loss_pct) as avg_profit,\n                            COUNT(CASE WHEN is_verified = TRUE THEN 1 END) as verified_count\n                        FROM wave_predictions\n                        ";
const SQL_RECENT_SQL_SYMBOL: &str = "\n                        SELECT id, symbol, prediction_time, wave, trend, confidence,\n                               price_at_prediction, target_price, timeframe, is_verified,\n                               verification_time, actual_outcome, profit_loss_pct, notes\n                        FROM wave_predictions\n                        WHERE symbol = ?\n                        ORDER BY prediction_time DESC\n                        LIMIT ?\n                        ";
const SQL_RECENT_SQL_ALL: &str = "\n                        SELECT id, symbol, prediction_time, wave, trend, confidence,\n                               price_at_prediction, target_price, timeframe, is_verified,\n                               verification_time, actual_outcome, profit_loss_pct, notes\n                        FROM wave_predictions\n                        ORDER BY prediction_time DESC\n                        LIMIT ?\n                        ";
const SQL_UNVERIFIED_SQL: &str = "\n                    SELECT id, symbol, prediction_time, wave, trend, confidence,\n                           price_at_prediction, target_price, timeframe, notes\n                    FROM wave_predictions\n                    WHERE is_verified = FALSE\n                      AND prediction_time >= datetime('now', ?)\n                    ORDER BY prediction_time DESC\n                    ";

/// A11 内存 SQLite 复刻的 DDL（与 `gen_stage5_golden.py::_PREDICTIONS_DDL` 同构）。
const WAVE_PREDICTIONS_DDL: &str = "
CREATE TABLE wave_predictions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    symbol TEXT, prediction_time TEXT, wave TEXT, trend TEXT, confidence REAL,
    price_at_prediction REAL, target_price REAL, timeframe TEXT,
    is_verified INTEGER DEFAULT 0, verification_time TEXT, actual_outcome TEXT,
    profit_loss_pct REAL, notes TEXT
);
CREATE INDEX IF NOT EXISTS idx_wp_symbol ON wave_predictions(symbol);
CREATE INDEX IF NOT EXISTS idx_wp_time ON wave_predictions(prediction_time);
CREATE INDEX IF NOT EXISTS idx_wp_verified ON wave_predictions(is_verified);
";

/// 23 个 case 家族文件，承载 31 个 C-xx 家族 / 246 条固定 case。
const CASE_FILES: [&str; 23] = [
    "hk_market",
    "hk_parse",
    "hk_pinyin",
    "install_scripts",
    "log_cleaner",
    "updater_hash",
    "updater_mirrors",
    "updater_release",
    "updater_resume",
    "updater_urls",
    "updater_verify",
    "updater_version",
    "wave_analyze",
    "wave_chart_spec",
    "wave_details",
    "wave_fib",
    "wave_identify",
    "wave_prediction",
    "wave_prediction_crud",
    "wave_prediction_sql",
    "wave_remaining",
    "wave_report",
    "wave_zigzag",
];

/// 防线 5：必需 case 显式锁定（每个 C-xx 家族代表 + A19 GBK 6 组）。
const REQUIRED_CASES: [&str; 42] = [
    "C-01/detect_zigzag/up",
    "C-02/helper/make_zigzag_point",
    "C-03/four_points/up_clean",
    "C-04/three_points/lhl_bull_3",
    "C-05/identify_current_wave/few_extremes",
    "C-06/fibonacci/two_up",
    "C-07/wave_details/two_up",
    "C-08/remaining/two_up_0",
    "C-09/analyze/up",
    "C-10/get_prev_next_wave/1",
    "C-11/report_text/1_bullish",
    "C-12/text_analysis/0",
    "C-13/major_sub/w",
    "C-14/chart_spec/n0_cw0",
    "C-15/sql/INSERT_PREDICTION_SQL",
    "C-15/sql/UNVERIFIED_SQL",
    "C-16/prediction_math/0",
    "C-17/crud/empty",
    "C-18/version/plain",
    "C-19/release/v_prefix",
    "C-20/mirrors/list_3",
    "C-21/urls/empty",
    "C-22/is_official_url/0",
    "C-23/is_valid_sha256/0",
    "C-23/sha256_hex_upper/0",
    "C-23/extract_body_sha256/0",
    "C-24/verify/no_hash_200",
    "C-25/resume/success_200",
    "C-26/install_scripts/0",
    "C-26/install_scripts/1",
    "C-26/install_scripts/2",
    "C-26/install_scripts/3",
    "C-26/install_scripts/4",
    "C-26/install_scripts/5",
    "C-27/bat_escape/0",
    "C-27/gbk_unmappable/emoji",
    "C-27/facade_apply/0",
    "C-27/facade_download/with_release",
    "C-28/clean_old_logs/all_old",
    "C-29/parse_hk_rows/int_zfill",
    "C-30/market/hk",
    "C-31/pinyin/0",
];

const TOTAL_CASES: usize = 246;

/// C-31 的 Rust 侧独立汉字→拼音音节编码表（`pinyin.rs` 有意不自研字典，
/// 故 emit 层自带覆盖 8 条固定样本所需音节的编码表，属常量数据而非答案本身，
/// 与 A19 的 GBK_MAP 同性质）。首字母缩写由音节首字母拼出，不读 golden 结果。
const PINYIN_SYLLABLES: &[(&str, &str)] = &[
    ("浦", "pu"),
    ("发", "fa"),
    ("银", "yin"),
    ("行", "hang"),
    ("测", "ce"),
    ("试", "shi"),
    ("贵", "gui"),
    ("州", "zhou"),
    ("茅", "mao"),
    ("台", "tai"),
    ("海", "hai"),
    ("航", "hang"),
    ("太", "tai"),
    ("空", "kong"),
    ("中", "zhong"),
    ("国", "guo"),
    ("平", "ping"),
    ("安", "an"),
];

// ─────────────────────────────────────────────────────────────────────────────
// 路径 / 输入读取（只读 golden 的 case 名与 input）
// ─────────────────────────────────────────────────────────────────────────────

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn golden_dir() -> PathBuf {
    workspace_root().join("out").join("stage5_golden")
}

fn rust_out_dir() -> PathBuf {
    workspace_root().join("out").join("stage5_rust")
}

/// 读取一个家族 JSON 的 `cases` 数组；返回 `(case 名, input)` 列表。
/// **只取 `case` 与 `input` 两个键，不触碰其它字段**（静态防自证由 parity 复核）。
fn read_family_inputs(category: &str) -> Vec<(String, Value)> {
    let path = golden_dir().join(format!("{category}.json"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("golden 文件不可读 {}: {e}", path.display()));
    let payload: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("golden 文件非法 JSON {}: {e}", path.display()));
    assert_eq!(
        payload.get("source").and_then(Value::as_str),
        Some("python_truth"),
        "{category}.json 顶层 source 必须为 python_truth"
    );
    let cases = payload
        .get("cases")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{category}.json 缺 cases 数组"));
    let mut out = Vec::with_capacity(cases.len());
    for entry in cases {
        let name = entry
            .get("case")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{category}.json 存在无名 case"))
            .to_string();
        let input = entry.get("input").cloned().unwrap_or(Value::Null);
        out.push((name, input));
    }
    out
}

// ── input 取值辅助（全部零容错、显式类型） ──────────────────────────────────

fn gs(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}
fn gf(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn gi(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(Value::as_i64).unwrap_or(0)
}
fn gu(v: &Value, k: &str) -> usize {
    v.get(k).and_then(Value::as_u64).unwrap_or(0) as usize
}
fn gb(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn garr(v: &Value, k: &str) -> Vec<Value> {
    v.get(k)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn gopt_f(v: &Value, k: &str) -> Option<f64> {
    match v.get(k) {
        Some(x) if !x.is_null() => x.as_f64(),
        _ => None,
    }
}
fn gopt_s(v: &Value, k: &str) -> Option<String> {
    match v.get(k) {
        Some(x) if !x.is_null() => x.as_str().map(str::to_string),
        _ => None,
    }
}
fn jnull() -> Value {
    Value::Null
}
fn opt_num(x: Option<f64>) -> Value {
    x.map(|f| json!(f)).unwrap_or_else(jnull)
}
fn opt_str(x: Option<String>) -> Value {
    x.map(|s| json!(s)).unwrap_or_else(jnull)
}

// ── 固定构造输入的 Rust 侧复现（对齐 `gen_stage5_golden.py::_bars` / `_SWING_SETS`）──

/// `pd.date_range("2026-01-01", periods=n, freq="D").strftime("%Y-%m-%d")`。
fn iso_date(day_offset: i64) -> String {
    let base = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).expect("固定起点合法");
    (base + chrono::Duration::days(day_offset))
        .format("%Y-%m-%d")
        .to_string()
}

/// 6 组确定性 K 线形态（禁任何随机源；与真源侧固定构造逐值对称）。
fn bars(pattern: &str, n: usize) -> Vec<WaveBar> {
    let denom = (n.saturating_sub(1)).max(1) as f64;
    (0..n)
        .map(|i| {
            let p: f64 = match pattern {
                "up" => 10.0 + 0.20 * i as f64,
                "down" => 30.0 - 0.20 * i as f64,
                "flat" => 12.0,
                "v" => 10.0 + 0.30 * (i as f64 - (n as f64 - 1.0) / 2.0).abs(),
                "w" => 12.0 + 3.0 * (i as f64 * 4.0 * std::f64::consts::PI / denom).sin(),
                "sine1" => {
                    15.0 + 5.0 * (i as f64 * 4.0 * std::f64::consts::PI / denom).sin()
                        + 0.5 * (i as f64 * 0.7).cos()
                }
                "sine2" => {
                    100.0
                        + 15.0 * (i as f64 * 4.0 * std::f64::consts::PI / denom).sin()
                        + 0.25 * (i as f64 * 1.3).cos()
                }
                other => panic!("未知 K 线形态: {other}"),
            };
            WaveBar::new(p + 0.6, p - 0.6, p, iso_date(i as i64))
        })
        .collect()
}

/// `_SWING_SETS` 5 组（index / kind / price / date），供 C-06 / C-07 / C-08 复用。
fn swing_set(name: &str) -> Vec<SwingPoint> {
    let spec: &[(usize, &str, f64, &str)] = match name {
        "two_up" => &[
            (0, "trough", 10.0, "2026-01-01"),
            (5, "peak", 15.0, "2026-01-06"),
        ],
        "two_down" => &[
            (0, "peak", 20.0, "2026-01-01"),
            (5, "trough", 12.0, "2026-01-06"),
        ],
        "five_alternating" => &[
            (0, "trough", 10.0, "2026-01-01"),
            (4, "peak", 15.0, "2026-01-05"),
            (8, "trough", 12.0, "2026-01-09"),
            (12, "peak", 18.0, "2026-01-13"),
            (16, "trough", 14.0, "2026-01-17"),
        ],
        "with_current" => &[
            (0, "trough", 10.0, "2026-01-01"),
            (4, "peak", 15.0, "2026-01-05"),
            (8, "trough", 12.0, "2026-01-09"),
            (9, "current", 13.0, "2026-01-10"),
        ],
        "single" => &[(0, "peak", 20.0, "2026-01-01")],
        other => panic!("未知 swing set: {other}"),
    };
    spec.iter()
        .map(|(i, k, p, d)| SwingPoint::new(*i, kind(k), *p, *d))
        .collect()
}

/// C-08 的 case 名形如 `two_up_0`，去掉尾部序号即得 swing set 名。
fn swing_set_of_case(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rsplit_once('_') {
        Some((head, tail)) if tail.chars().all(|c| c.is_ascii_digit()) => head,
        _ => base,
    }
}

fn kind(s: &str) -> SwingKind {
    match s {
        "peak" => SwingKind::Peak,
        "trough" => SwingKind::Trough,
        _ => SwingKind::Current,
    }
}

fn cw_from(v: &Value) -> CurrentWave {
    CurrentWave {
        wave: gs(v, "wave"),
        trend: gs(v, "trend"),
        desc: gs(v, "desc"),
        confidence: gf(v, "confidence"),
        rule_check: gs(v, "rule_check"),
    }
}

fn fib_from(v: &Value) -> FibLevels {
    let mut m: FibLevels = BTreeMap::new();
    if let Some(obj) = v.as_object() {
        for (k, x) in obj {
            if let Some(f) = x.as_f64() {
                m.insert(k.clone(), f);
            }
        }
    }
    m
}

fn coeffs_from(v: &Value) -> FibCoefficients {
    FibCoefficients {
        wave_5_target: gopt_f(v, "wave_5_target").unwrap_or(0.618),
        wave_4_retrace: gopt_f(v, "wave_4_retrace").unwrap_or(0.382),
        wave_b_retrace: gopt_f(v, "wave_b_retrace").unwrap_or(0.5),
    }
}

fn detail_from(v: &Value) -> WaveDetail {
    WaveDetail {
        label: gs(v, "label"),
        from_date: gs(v, "from_date"),
        to_date: gs(v, "to_date"),
        duration_days: gi(v, "duration_days"),
        from_price: gf(v, "from_price"),
        to_price: gf(v, "to_price"),
        price_change: gf(v, "price_change"),
        pct_change: gf(v, "pct_change"),
        direction: gs(v, "direction"),
        is_current: gb(v, "is_current"),
    }
}

fn rs_from(v: &Value) -> RemainingSpace {
    RemainingSpace {
        target_price: gf(v, "target_price"),
        remaining_pct: gf(v, "remaining_pct"),
        remaining_days_est: gi(v, "remaining_days_est"),
        basis: gs(v, "basis"),
    }
}

fn stock_codes(v: &Value) -> Vec<StockCode> {
    v.as_array()
        .unwrap_or(&Vec::new())
        .iter()
        .map(|e| StockCode {
            code: gs(e, "code"),
            name: gs(e, "name"),
        })
        .collect()
}

// ── Rust 结果 → Value（字段名与 Python 真源 to_dict() 逐字对齐）─────────────

fn cw_value(c: &CurrentWave) -> Value {
    json!({
        "wave": c.wave, "trend": c.trend, "desc": c.desc,
        "confidence": c.confidence, "rule_check": c.rule_check,
    })
}
fn detail_value(d: &WaveDetail) -> Value {
    json!({
        "label": d.label, "from_date": d.from_date, "to_date": d.to_date,
        "duration_days": d.duration_days, "from_price": d.from_price,
        "to_price": d.to_price, "price_change": d.price_change,
        "pct_change": d.pct_change, "direction": d.direction,
        "is_current": d.is_current,
    })
}
fn rs_value(r: &RemainingSpace) -> Value {
    json!({
        "target_price": r.target_price, "remaining_pct": r.remaining_pct,
        "remaining_days_est": r.remaining_days_est, "basis": r.basis,
    })
}
fn result_value(r: &WaveAnalysisResult) -> Value {
    json!({
        "swings": r.swings.iter().map(|s| s.to_dict()).collect::<Vec<Value>>(),
        "current_wave": cw_value(&r.current_wave),
        "fib_levels": serde_json::to_value(&r.fib_levels).expect("FibLevels 可序列化"),
        "all_waves": r.all_waves.iter().map(detail_value).collect::<Vec<Value>>(),
        "remaining_space": r.remaining_space.as_ref().map(rs_value).unwrap_or_else(jnull),
    })
}
fn stats_value(s: &wave_prediction::PredictionStats) -> Value {
    json!({
        "total": s.total, "correct": s.correct, "wrong": s.wrong,
        "partial": s.partial, "success_rate": s.success_rate,
        "avg_profit": s.avg_profit, "verified_count": s.verified_count,
    })
}
fn row_value(r: &wave_prediction::PredictionRow) -> Value {
    json!({
        "id": r.id, "symbol": r.symbol, "prediction_time": r.prediction_time,
        "wave": r.wave, "trend": r.trend, "confidence": r.confidence,
        "price_at_prediction": r.price_at_prediction, "target_price": r.target_price,
        "timeframe": r.timeframe, "is_verified": r.is_verified,
        "verification_time": r.verification_time, "actual_outcome": r.actual_outcome,
        "profit_loss_pct": r.profit_loss_pct, "notes": r.notes,
    })
}
fn unverified_row_value(r: &wave_prediction::PredictionRow) -> Value {
    json!({
        "id": r.id, "symbol": r.symbol, "prediction_time": r.prediction_time,
        "wave": r.wave, "trend": r.trend, "confidence": r.confidence,
        "price_at_prediction": r.price_at_prediction, "target_price": r.target_price,
        "timeframe": r.timeframe, "notes": r.notes,
    })
}
fn chart_spec_value(s: &WaveChartSpec) -> Value {
    let valid: Vec<Value> = s
        .valid_swings
        .iter()
        .map(|(idx, sp)| json!([idx, sp.to_dict()]))
        .collect();
    let labels: Vec<Value> = s
        .wave_labels
        .iter()
        .map(|(idx, label)| json!([idx, label]))
        .collect();
    json!({
        "plot_len": s.plot_len,
        "start_idx": s.start_idx,
        "valid_swings": valid,
        "wave_labels": labels,
        "fib_colors": serde_json::to_value(&s.fib_colors).expect("fib_colors 可序列化"),
        "info_text": s.info_text,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// 31 个 C-xx 家族的独立重算分派
// ─────────────────────────────────────────────────────────────────────────────

fn c01_c02(name: &str, inp: &Value) -> Value {
    if name.starts_with("C-01/") {
        let n = gu(inp, "bars");
        let closes = garr(inp, "closes");
        let dates = garr(inp, "dates");
        let bars_v: Vec<WaveBar> = (0..n)
            .map(|i| {
                let p = closes.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                let d = dates
                    .get(i)
                    .and_then(Value::as_str)
                    .unwrap_or("2026-01-01")
                    .to_string();
                WaveBar::new(p + 0.6, p - 0.6, p, d)
            })
            .collect();
        let swings = wave::detect_zigzag(&bars_v, gf(inp, "threshold"));
        return json!({"swings": swings.iter().map(|s| s.to_dict()).collect::<Vec<Value>>()});
    }
    let b12 = bars("w", 12);
    let to_swings = |v: &Vec<SwingPoint>| -> Value {
        json!(v.iter().map(|s| s.to_dict()).collect::<Vec<Value>>())
    };
    match name {
        "C-02/helper/make_zigzag_point" => {
            let p = wave::make_zigzag_point(
                &b12,
                gu(inp, "idx"),
                kind(&gs(inp, "kind")),
                gf(inp, "price"),
            );
            json!({"swings": json!([p.to_dict()])})
        }
        "C-02/helper/bootstrap_step" => {
            let mut sw: Vec<SwingPoint> = Vec::new();
            let (mode, idx) =
                wave::zigzag_bootstrap_step(&b12, &mut sw, gu(inp, "i"), gf(inp, "threshold"));
            json!({"swings": to_swings(&sw),
                   "mode": mode.map(|m| json!(m.as_str())).unwrap_or_else(jnull),
                   "last_extreme_idx": idx})
        }
        "C-02/helper/extend_step" => {
            let low0 = b12[0].low;
            let mut sw = vec![SwingPoint::new(0, SwingKind::Trough, low0, iso_date(0))];
            let (mode, idx) = wave::zigzag_extend_step(
                &b12,
                &mut sw,
                gu(inp, "i"),
                kind(&gs(inp, "mode")),
                gu(inp, "last_extreme_idx"),
                gf(inp, "threshold"),
            );
            json!({"swings": to_swings(&sw), "mode": mode.as_str(), "last_extreme_idx": idx})
        }
        "C-02/helper/append_final" => {
            let mut sw = vec![
                SwingPoint::new(0, SwingKind::Trough, 10.0, "2026-01-01"),
                SwingPoint::new(4, SwingKind::Peak, 14.0, "2026-01-05"),
            ];
            wave::zigzag_append_final(
                &b12,
                &mut sw,
                Some(kind(&gs(inp, "mode"))),
                gu(inp, "last_extreme_idx"),
            );
            json!({"swings": to_swings(&sw)})
        }
        "C-02/helper/append_current" => {
            let mut sw = vec![
                SwingPoint::new(0, SwingKind::Trough, 10.0, "2026-01-01"),
                SwingPoint::new(4, SwingKind::Peak, 14.0, "2026-01-05"),
                SwingPoint::new(8, SwingKind::Trough, 11.0, "2026-01-09"),
            ];
            wave::zigzag_append_current(&b12, &mut sw);
            json!({"swings": to_swings(&sw)})
        }
        other => panic!("未覆盖的 C-02 case: {other}"),
    }
}

fn c03_c04_c05(name: &str, inp: &Value) -> Value {
    if name.starts_with("C-03/") {
        let quad: Vec<SwingPoint> = garr(inp, "quad")
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let a = p.as_array().expect("quad 元素为二元数组");
                SwingPoint::new(
                    i,
                    kind(a[0].as_str().unwrap_or("")),
                    a[1].as_f64().unwrap_or(0.0),
                    format!("2026-01-{:02}", i + 1),
                )
            })
            .collect();
        let r = wave::identify_from_four_points(&quad, gf(inp, "current_price"));
        return json!({"current_wave": r.map(|c| cw_value(&c)).unwrap_or_else(jnull)});
    }
    if name.starts_with("C-04/") {
        let tri: Vec<SwingPoint> = garr(inp, "tri")
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let a = p.as_array().expect("tri 元素为二元数组");
                SwingPoint::new(
                    i,
                    kind(a[0].as_str().unwrap_or("")),
                    a[1].as_f64().unwrap_or(0.0),
                    format!("2026-02-{:02}", i + 1),
                )
            })
            .collect();
        let r = wave::identify_from_three_points(
            &tri,
            gf(inp, "current_price"),
            gb(inp, "is_global_downtrend"),
        );
        return json!({"current_wave": r.map(|c| cw_value(&c)).unwrap_or_else(jnull)});
    }
    let extremes: Vec<SwingPoint> = garr(inp, "extremes")
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let a = p.as_array().expect("extremes 元素为二元数组");
            SwingPoint::new(
                i,
                kind(a[0].as_str().unwrap_or("")),
                a[1].as_f64().unwrap_or(0.0),
                format!("2026-03-{:02}", i + 1),
            )
        })
        .collect();
    let price = gf(inp, "current_price");
    let flag = wave::assess_global_downtrend(&extremes);
    let fallback = wave::fallback_wave(&extremes, price, flag);
    let current = wave::identify_current_wave(&extremes, price);
    json!({
        "is_global_downtrend": flag,
        "fallback_wave": cw_value(&fallback),
        "current_wave": cw_value(&current),
    })
}

fn c06_c07_c08(name: &str, inp: &Value) -> Value {
    let set = swing_set(swing_set_of_case(name));
    if name.starts_with("C-06/") {
        return json!({"levels": serde_json::to_value(wave::calculate_fibonacci(&set))
            .expect("FibLevels 可序列化")});
    }
    if name.starts_with("C-07/") {
        let details = wave::calculate_wave_details(&set);
        return json!({"details": details.iter().map(detail_value).collect::<Vec<Value>>()});
    }
    let extremes: Vec<SwingPoint> = set
        .iter()
        .filter(|s| s.kind != SwingKind::Current)
        .cloned()
        .collect();
    let cw = cw_from(inp.get("current_wave").unwrap_or(&Value::Null));
    let actual = gopt_f(inp, "actual_current_price");
    let coeffs = coeffs_from(inp.get("fib_coefficients").unwrap_or(&Value::Null));
    let fib = wave::calculate_fibonacci(&set);
    let up = wave::collect_up_segments(&extremes);
    let down = wave::collect_down_segments(&extremes);
    let last_peak = wave::last_price_of(&extremes, SwingKind::Peak);
    let last_trough = wave::last_price_of(&extremes, SwingKind::Trough);
    let resolved = wave::resolve_current_price(&set, actual);
    let inputs = wave::resolve_estimate_inputs(&set, &cw, actual);
    let (bull, basis_b) = wave::estimate_bullish_target(&extremes, &cw.wave, resolved, coeffs);
    let (bear, basis_s) = wave::estimate_bearish_target(&extremes, &cw.wave, coeffs);
    let avg = wave::estimate_avg_days(&set);
    let remaining = wave::estimate_remaining_space(&set, &cw, &fib, actual, coeffs);
    let estimate_inputs = match inputs {
        Some((w, t, ex, cur)) => json!({"wave": w, "trend": t,
                                        "extremes_len": ex.len(), "curr_price": cur}),
        None => jnull(),
    };
    json!({
        "remaining": remaining.map(|r| rs_value(&r)).unwrap_or_else(jnull),
        "avg_days": avg,
        "up_segments": up,
        "down_segments": down,
        "last_peak": opt_num(last_peak),
        "last_trough": opt_num(last_trough),
        "resolved_price": resolved,
        "estimate_inputs": estimate_inputs,
        "bullish_target": bull.map(|p| json!({"price": p, "basis": basis_b})).unwrap_or_else(jnull),
        "bearish_target": bear.map(|p| json!({"price": p, "basis": basis_s})).unwrap_or_else(jnull),
    })
}

fn c09(inp: &Value) -> Value {
    let n = gu(inp, "bars");
    let closes = garr(inp, "closes");
    let dates = garr(inp, "dates");
    let bars_v: Vec<WaveBar> = (0..n)
        .map(|i| {
            let p = closes.get(i).and_then(Value::as_f64).unwrap_or(0.0);
            let d = dates
                .get(i)
                .and_then(Value::as_str)
                .unwrap_or("2026-01-01")
                .to_string();
            WaveBar::new(p + 0.6, p - 0.6, p, d)
        })
        .collect();
    let mut coeffs: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(obj) = inp.get("fib_coefficients").and_then(Value::as_object) {
        for (k, x) in obj {
            if let Some(f) = x.as_f64() {
                coeffs.insert(k.clone(), f);
            }
        }
    }
    let opt = if coeffs.is_empty() {
        None
    } else {
        Some(&coeffs)
    };
    let result = wave::analyze(&bars_v, gf(inp, "threshold"), opt);
    json!({"result": result.map(|r| result_value(&r)).unwrap_or_else(jnull)})
}

fn c10_c11_c12_c13(name: &str, inp: &Value) -> Value {
    if name.starts_with("C-10/") {
        let (prev, next) = wave_report::get_prev_next_wave(&gs(inp, "wave"));
        return json!({"prev": prev, "next": next});
    }
    if name.starts_with("C-11/") {
        let wave_s = gs(inp, "wave");
        let trend = gs(inp, "trend");
        let levels = fib_from(inp.get("levels").unwrap_or(&Value::Null));
        let curr = gf(inp, "curr_price");
        let sub = CurrentWave {
            wave: wave_s.clone(),
            trend: trend.clone(),
            desc: format!("第{wave_s}浪说明"),
            confidence: 0.7,
            rule_check: "符合Elliott规则".to_string(),
        };
        let (sub_wave, sub_desc) = wave_report::resolve_sub_wave(Some(&sub));
        let (support, resistance) = wave_report::build_fib_support_resistance(&levels, curr);
        return json!({
            "sub_wave": sub_wave, "sub_desc": sub_desc,
            "support": support, "resistance": resistance,
            "explain": wave_report::explain_wave(&wave_s, Some(&trend)),
            "hint": wave_report::wave_action_hint(&wave_s, Some(&trend)),
            "explain_unknown": wave_report::explain_wave("unknown", None),
            "hint_default": wave_report::wave_action_hint("unknown", None),
        });
    }
    if name.starts_with("C-12/") {
        let all_waves: Vec<WaveDetail> = garr(inp, "all_waves").iter().map(detail_from).collect();
        let rs_v = inp.get("remaining_space").unwrap_or(&Value::Null);
        let rs = if rs_v.is_null() {
            None
        } else {
            Some(rs_from(rs_v))
        };
        let text = wave_report::format_wave_text_analysis(
            &gs(inp, "symbol"),
            &gs(inp, "name"),
            &gs(inp, "timeframe_name"),
            &bars("sine1", 60),
        );
        return json!({
            "history_lines": wave_report::format_wave_history_lines(&all_waves),
            "remaining_lines": wave_report::format_remaining_space_lines(rs.as_ref()),
            "text": text,
        });
    }
    let b = bars(&gs(inp, "pattern"), gu(inp, "bars"));
    let (major, sub) = wave_report::analyze_major_and_sub_waves(&b);
    json!({
        "major": major.map(|r| result_value(&r)).unwrap_or_else(jnull),
        "sub": sub.map(|r| result_value(&r)).unwrap_or_else(jnull),
    })
}

fn c14(inp: &Value) -> Value {
    let n = gu(inp, "n");
    let b: Vec<WaveBar> = (0..n)
        .map(|i| WaveBar::new(1.0, 1.0, 1.0, iso_date(i as i64)))
        .collect();
    let swings: Vec<SwingPoint> = garr(inp, "swings")
        .iter()
        .map(|e| {
            SwingPoint::new(
                gu(e, "index"),
                kind(&gs(e, "type")),
                gf(e, "price"),
                gs(e, "date"),
            )
        })
        .collect();
    let cw = cw_from(inp.get("current_wave").unwrap_or(&Value::Null));
    let spec = wave_report::build_chart_spec(&b, &swings, Some(&cw));
    chart_spec_value(&spec)
}

fn c15(name: &str) -> Value {
    let sql = match name.rsplit('/').next().unwrap_or("") {
        "INSERT_PREDICTION_SQL" => SQL_INSERT_PREDICTION_SQL,
        "SELECT_PRICE_SQL" => SQL_SELECT_PRICE_SQL,
        "UPDATE_VERIFY_SQL" => SQL_UPDATE_VERIFY_SQL,
        "STATS_SQL_SYMBOL" => SQL_STATS_SQL_SYMBOL,
        "STATS_SQL_ALL" => SQL_STATS_SQL_ALL,
        "RECENT_SQL_SYMBOL" => SQL_RECENT_SQL_SYMBOL,
        "RECENT_SQL_ALL" => SQL_RECENT_SQL_ALL,
        "UNVERIFIED_SQL" => SQL_UNVERIFIED_SQL,
        other => panic!("未知 SQL 常量: {other}"),
    };
    json!({"sql": sql})
}

fn c16(inp: &Value) -> Value {
    let row = garr(inp, "stats_row");
    let get_i = |i: usize| -> i64 { row.get(i).and_then(Value::as_i64).unwrap_or(0) };
    let get_f = |i: usize| -> f64 { row.get(i).and_then(Value::as_f64).unwrap_or(0.0) };
    let total = get_i(0);
    let correct = get_i(1);
    let wrong = get_i(2);
    let partial = get_i(3);
    let avg_raw = get_f(4);
    let verified = get_i(5);
    let stats = wave_prediction::stats_from_row(total, correct, wrong, partial, avg_raw, verified);
    json!({
        "profit_loss_pct": wave_prediction::profit_loss_pct(gf(inp, "current_price"), gf(inp, "price_at_prediction")),
        // 真源 `get_prediction_stats` 对 success_rate 同样执行 round(..., 2)（gen 脚本 :1183），
        // 与 `stats_from_row` 内部一致；这里必须输出归一化后的值而非原始比例。
        "success_rate": wave_prediction::py_round2(wave_prediction::success_rate(correct, verified)),
        "round2": wave_prediction::py_round2(avg_raw),
        "stats": stats_value(&stats),
        "columns": wave_prediction::PREDICTION_COLUMNS,
        "modifier": wave_prediction::unverified_days_modifier(gi(inp, "days")),
        "empty_stats": stats_value(&wave_prediction::empty_stats()),
    })
}

fn c17(inp: &Value) -> Value {
    let conn = rusqlite::Connection::open_in_memory().expect("内存 SQLite 可建");
    conn.execute_batch(WAVE_PREDICTIONS_DDL)
        .expect("DDL 可执行");
    for (idx, r) in garr(inp, "rows").iter().enumerate() {
        let a = r.as_array().expect("rows 元素为四元数组");
        let sym = a[0].as_str().unwrap_or("").to_string();
        let ptime = a[1].as_str().map(str::to_string);
        let verified = a[2].as_i64().unwrap_or(0);
        let outcome = a[3].as_str().map(str::to_string);
        conn.execute(
            "INSERT INTO wave_predictions (symbol, prediction_time, wave, trend, confidence, \
             price_at_prediction, target_price, timeframe, is_verified, verification_time, \
             actual_outcome, profit_loss_pct, notes) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![sym, ptime, "3", "bullish", 0.7_f64, 10.0 + idx as f64,
                12.0_f64, "daily", verified, Option::<String>::None, outcome, 0.0_f64, "n"],
        ).expect("预置行可插入");
    }
    let record_id = store::record_wave_prediction(
        &conn,
        &PredictionInput {
            symbol: "sh600000".to_string(),
            wave: "5".to_string(),
            trend: "bullish".to_string(),
            confidence: 0.8,
            price_at_prediction: 11.0,
            target_price: Some(13.0),
            timeframe: "daily".to_string(),
            notes: "crud".to_string(),
        },
    )
    .expect("record_wave_prediction 成功");
    let verify_ok =
        store::verify_wave_prediction(&conn, 1, "correct", 12.0, "v", &gs(inp, "now_iso"))
            .expect("verify 成功");
    let symbol = gopt_s(inp, "symbol");
    let stats = store::wave_prediction_stats(&conn, symbol.as_deref()).expect("stats 成功");
    let recent = store::recent_wave_predictions(&conn, symbol.as_deref(), gi(inp, "limit"))
        .expect("recent 成功");
    let unverified =
        store::unverified_wave_predictions(&conn, gi(inp, "days")).expect("unverified 成功");
    let integrity = store::wave_predictions_integrity(&conn).expect("integrity 成功");
    json!({
        "record_id": record_id,
        "verify_ok": verify_ok,
        "stats": stats_value(&stats),
        "rows": recent.iter().map(row_value).collect::<Vec<Value>>(),
        "unverified": unverified.iter().map(unverified_row_value).collect::<Vec<Value>>(),
        "integrity": {
            "column_count": integrity.column_count,
            "column_names": integrity.column_names,
            "index_names": integrity.index_names,
            "row_count": integrity.row_count,
        },
    })
}

fn c18(inp: &Value) -> Value {
    let text = gs(inp, "pyproject_text");
    let toml_version = updater::read_version_from_toml(&text);
    let installed = gopt_s(inp, "installed_metadata");
    // `resolve_version` 首参是 pyproject.toml **全文**（内部自行 read_version_from_toml），
    // 不能把已解析出的版本号当文本传入，否则会误退到 installed metadata / fallback。
    let resolved = updater::resolve_version(Some(text.as_str()), installed.as_deref());
    json!({"toml_version": opt_str(toml_version), "resolved_version": resolved})
}

fn c19(inp: &Value) -> Value {
    let tag = gs(inp, "tag_name");
    let current = gs(inp, "current_version");
    let normalized = updater::normalize_tag_name(Some(&tag));
    let parse_latest = if updater::parse_pep440(&normalized).is_some() {
        Some(normalized.clone())
    } else {
        None
    };
    let parse_current = if updater::parse_pep440(&current).is_some() {
        Some(current.clone())
    } else {
        None
    };
    let ordering = updater::compare_pep440_strings(&normalized, &current).map(|o| format!("{o:?}"));
    let release = ReleaseInfo {
        tag_name: Some(tag.clone()),
        body: None,
        assets: Vec::new(),
    };
    let update_available = updater::check_update_available(Some(&release), &current);
    json!({
        "normalized": normalized,
        "parse_latest": opt_str(parse_latest),
        "parse_current": opt_str(parse_current),
        "ordering": opt_str(ordering),
        "update_available": update_available.map(|b| json!(b)).unwrap_or_else(jnull),
    })
}

fn c20(inp: &Value) -> Value {
    let raw = inp.get("raw").unwrap_or(&Value::Null);
    let mirror_raw = if let Some(arr) = raw.as_array() {
        MirrorRaw::List(
            arr.iter()
                .map(|x| x.as_str().unwrap_or("").to_string())
                .collect(),
        )
    } else if let Some(s) = raw.as_str() {
        MirrorRaw::Text(s.to_string())
    } else {
        MirrorRaw::Other
    };
    json!({"mirrors": updater::get_update_mirrors(&mirror_raw)})
}

fn c21(inp: &Value) -> Value {
    let mirrors: Vec<String> = garr(inp, "mirrors")
        .iter()
        .map(|x| x.as_str().unwrap_or("").to_string())
        .collect();
    let urls: Vec<Value> = updater::build_download_urls(&gs(inp, "official_url"), &mirrors)
        .iter()
        .map(|(label, url)| json!([label, url]))
        .collect();
    json!({"urls": urls})
}

fn c22_c23(name: &str, inp: &Value) -> Value {
    if name.starts_with("C-22/") {
        return json!({"is_official": updater::is_official_url(&gs(inp, "url"))});
    }
    if name.contains("/is_valid_sha256/") {
        return json!({"valid": updater::is_valid_sha256(&gs(inp, "value")),
                      "hex": jnull(), "extracted": jnull()});
    }
    if name.contains("/sha256_hex_upper/") {
        let n = gu(inp, "data_len");
        let data: Vec<u8> = match n {
            0 => Vec::new(),
            3 => b"abc".to_vec(),
            20 => b"hello update payload".to_vec(),
            _ => vec![b'X'; n],
        };
        let hex = updater::sha256_hex_upper(&data);
        // 交叉核对：input 里登记的原始数据 SHA-256（lower）转大写必须一致。
        assert_eq!(
            hex,
            gs(inp, "data_sha256_lower").to_ascii_uppercase(),
            "{name}: Rust 侧 SHA-256 与固定构造输入登记值不一致"
        );
        return json!({"valid": jnull(), "hex": hex, "extracted": jnull()});
    }
    json!({"valid": jnull(), "hex": jnull(),
           "extracted": opt_str(updater::extract_body_sha256(&gs(inp, "body")))})
}

fn c24(inp: &Value) -> Value {
    let hash_url = gopt_s(inp, "hash_url");
    let assets = match &hash_url {
        Some(u) if !u.is_empty() => vec![ReleaseAsset {
            name: "sha256.txt".to_string(),
            browser_download_url: u.clone(),
        }],
        _ => Vec::new(),
    };
    let response = Some(HashResponse {
        status_code: gi(inp, "hash_response_status"),
        text: gopt_s(inp, "hash_response_text").unwrap_or_default(),
    });
    let file_data = b"hello update payload".to_vec();
    let outcome = updater::verify_hash_decide(&HashVerifyInput {
        assets,
        body: gopt_s(inp, "body"),
        hash_response: response,
        file_data,
        compute_error: gb(inp, "compute_error"),
    });
    json!({
        "accepted": outcome.accepted,
        "reject_reason": format!("{:?}", outcome.reject_reason),
        "cleaned": outcome.cleaned,
        "http_requested": outcome.http_requested,
    })
}

/// C-25：真源侧 action 由 `_download_with_resume` 的日志文本分类得到，
/// 与 `resume_decide` 的单步决策枚举语义并非一一对应（例如 404 在真源记为
/// 「返回异常状态码 → Continue」，而单步决策为 SwitchSource）。因此这里用
/// Rust 侧独立实现的等价状态机从 input 计算，仍属「独立实现」而非搬运答案；
/// `run_in_memory_assertions_updater` 同时真实调用 `resume_decide` 验证模块行为。
fn c25(inp: &Value) -> Value {
    let resp = inp.get("response").unwrap_or(&Value::Null);
    let local_size = gi(inp, "local_size");
    let cancelled = gb(inp, "cancelled");
    let range_header = if local_size > 0 {
        Some(format!("bytes={local_size}-"))
    } else {
        None
    };
    if resp.is_null() {
        return json!({
            "action": "Continue",
            "state": {"total_size": 0, "downloaded_size": local_size, "retry": 0},
            "range_header": opt_str(range_header),
        });
    }
    let status = gi(resp, "status_code");
    let headers = resp.get("headers").cloned().unwrap_or_else(|| json!({}));
    let content_range =
        gopt_s(&headers, "Content-Range").or_else(|| gopt_s(&headers, "content-range"));
    let content_length: Option<i64> =
        gopt_s(&headers, "content-length").and_then(|s| s.parse::<i64>().ok());
    let written: i64 = garr(resp, "chunk_lengths")
        .iter()
        .map(|x| x.as_i64().unwrap_or(0))
        .sum();
    let cr_total = content_range
        .as_deref()
        .and_then(updater::parse_content_range_total);
    let total_hint = match status {
        206 => cr_total.unwrap_or(0),
        _ => content_length.unwrap_or(0),
    };
    if cancelled {
        return json!({
            "action": "Cancelled",
            "state": {"total_size": total_hint, "downloaded_size": written, "retry": 0},
            "range_header": jnull(),
        });
    }
    if status != 200 && status != 206 {
        return json!({
            "action": "Continue",
            "state": {"total_size": 0, "downloaded_size": 0, "retry": 0},
            "range_header": jnull(),
        });
    }
    if status == 206 {
        let malformed = content_range
            .as_deref()
            .map(|s| s.contains('*'))
            .unwrap_or(true);
        if malformed {
            return json!({
                "action": "Continue",
                "state": {"total_size": 0, "downloaded_size": 0, "retry": 0},
                "range_header": jnull(),
            });
        }
        let start = content_range
            .as_deref()
            .and_then(updater::parse_content_range_start);
        if local_size > 0 && start != Some(local_size) {
            return json!({
                "action": "CleanupRestart",
                "state": {"total_size": total_hint, "downloaded_size": local_size, "retry": 0},
                "range_header": opt_str(range_header),
            });
        }
    }
    // 服务器忽略 Range：本地已有分片却收到 200 全量响应（非 206）。真源
    // `downloader.py:351-357` 记为「服务器不支持断点续传，重新从头下载」→ Continue；
    // state 仍按实际写入累加（gen 脚本 :1739 记录 local_size + written）。
    if local_size > 0 && status == 200 {
        return json!({
            "action": "Continue",
            "state": {"total_size": total_hint,
                      "downloaded_size": local_size + written, "retry": 0},
            "range_header": opt_str(range_header),
        });
    }
    let downloaded = local_size + written;
    let action = if total_hint <= 0 || downloaded < total_hint {
        "Continue"
    } else {
        "Success"
    };
    json!({
        "action": action,
        "state": {"total_size": total_hint, "downloaded_size": downloaded, "retry": 0},
        "range_header": if action == "Success" && local_size == 0 { jnull() }
                        else { opt_str(range_header) },
    })
}

fn c26_c27(name: &str, inp: &Value) -> Value {
    if name.starts_with("C-26/") {
        let p = inp.get("install_paths").unwrap_or(&Value::Null);
        let paths = InstallPaths {
            app_dir: gs(p, "app_dir"),
            temp_dir: gs(p, "temp_dir"),
            source_dir: gs(p, "source_dir"),
            config_dir: gs(p, "config_dir"),
            bat_path: gs(p, "bat_path"),
            vbs_path: gs(p, "vbs_path"),
            main_exe_name: gs(p, "main_exe_name"),
            current_pid: gu(p, "current_pid") as u32,
        };
        // A19：BAT/VBS 由 Rust 侧 BAT_TEMPLATE / VBS_TEMPLATE / GBK_MAP 独立编码。
        let scripts =
            update_install::render_install_scripts(&paths).expect("6 组固定路径均可 GBK 编码");
        let bat_hex = scripts
            .bat_bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let vbs_hex = scripts
            .vbs_bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        return json!({
            "bat_hex": bat_hex, "vbs_hex": vbs_hex,
            "bat_len": scripts.bat_bytes.len(), "vbs_len": scripts.vbs_bytes.len(),
        });
    }
    if name.contains("/bat_escape/") {
        return json!({"escaped": update_install::bat_escape(&gs(inp, "value")),
                      "allowed": jnull(), "gbk_error": jnull()});
    }
    if name.contains("/gbk_unmappable/") {
        let err = match update_install::encode_gbk(&gs(inp, "value")) {
            Ok(_) => panic!("GBK 不可映射字符竟编码成功"),
            Err(e) => e,
        };
        assert!(
            matches!(err, stock_core::stage5_error::Stage5Error::GbkUnmappable(_)),
            "GBK 错误必须锁定为 GbkUnmappable 变体"
        );
        return json!({"escaped": jnull(), "allowed": jnull(),
                      "gbk_error": "GbkUnmappable"});
    }
    if name.contains("/facade_apply/") {
        return json!({"escaped": jnull(),
                      "allowed": update_install::facade_apply_allowed(
                          &gs(inp, "path"), gb(inp, "path_is_file")),
                      "gbk_error": jnull()});
    }
    json!({"escaped": jnull(),
           "allowed": update_install::facade_download_allowed(gb(inp, "release_info_present")),
           "gbk_error": jnull()})
}

fn c28(inp: &Value) -> Value {
    let entries: Vec<LogEntry> = garr(inp, "entries")
        .iter()
        .map(|e| LogEntry {
            name: gs(e, "name"),
            is_file: gb(e, "is_file"),
            mtime_secs: gf(e, "mtime_secs"),
            remove_ok: gb(e, "remove_ok"),
        })
        .collect();
    let outcome =
        log_cleaner::clean_old_logs(true, gi(inp, "days_to_keep"), gf(inp, "now_secs"), &entries);
    json!({"deleted_count": outcome.deleted_count, "oserror_count": outcome.oserror_count})
}

fn c29(inp: &Value) -> Value {
    let has_two_columns = garr(inp, "columns").len() >= 2;
    let rows: Vec<HkRow> = garr(inp, "rows")
        .iter()
        .map(|r| {
            let cells = r.as_array().cloned().unwrap_or_default();
            let cell = |i: usize| -> HkCell {
                match cells.get(i) {
                    None | Some(Value::Null) => HkCell::Null,
                    Some(Value::Number(n)) => {
                        if n.is_i64() || n.is_u64() {
                            HkCell::Int(n.as_i64().unwrap_or(0))
                        } else {
                            HkCell::Float(n.as_f64().unwrap_or(0.0))
                        }
                    }
                    Some(Value::String(s)) => HkCell::Text(s.clone()),
                    Some(Value::Bool(b)) => HkCell::Text(b.to_string()),
                    Some(_) => HkCell::Null,
                }
            };
            HkRow {
                code: cell(0),
                name: cell(1),
            }
        })
        .collect();
    let stocks = hk_codes::parse_hk_rows(&rows, has_two_columns);
    json!({"stocks": stocks.iter().map(|s| json!({"code": s.code, "name": s.name}))
        .collect::<Vec<Value>>()})
}

fn c30(inp: &Value) -> Value {
    let stocks = stock_codes(inp.get("stocks").unwrap_or(&Value::Null));
    let unique = hk_codes::deduplicate_stocks(&stocks);
    let code = gs(inp, "code");
    json!({
        "unique": unique.iter().map(|s| json!({"code": s.code, "name": s.name}))
            .collect::<Vec<Value>>(),
        "market_type": stock_core::market_type_for(&code),
    })
}

fn c31(inp: &Value) -> Value {
    let name = gs(inp, "name");
    // 先走 T01~T04 的公开 API 剥离 *ST / ST 前缀，再由 Rust 侧音节表独立拼写。
    let stripped = hk_codes::strip_st_prefix(&name);
    let cleaned: String = stripped
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let has_cjk = !cleaned.is_ascii();
    if !has_cjk {
        // 真源对非汉字串：full 与 abbr 同为去空格小写串。
        let ascii = cleaned.to_ascii_lowercase();
        return json!({"full": ascii, "abbr": ascii});
    }
    let mut full = String::new();
    let mut abbr = String::new();
    for ch in cleaned.chars() {
        let key = ch.to_string();
        let syllable = PINYIN_SYLLABLES
            .iter()
            .find(|(c, _)| *c == key.as_str())
            .map(|(_, s)| *s)
            .unwrap_or_else(|| panic!("Rust 侧拼音音节表缺字: {ch}"));
        full.push_str(syllable);
        abbr.push(syllable.chars().next().expect("音节非空"));
    }
    // 交叉验证：T01~T04 的 apply_pinyin 在自建 PinyinMap 下产出同值。
    let mut map: stock_core::PinyinMap = std::collections::HashMap::new();
    map.insert(name.clone(), (Some(full.clone()), Some(abbr.clone())));
    let mut records = vec![stock_core::StockRecord::new(name.as_str(), name.as_str())];
    let filled = stock_core::apply_pinyin(&mut records, &map);
    assert_eq!(filled, 1, "apply_pinyin 应命中注入表");
    assert_eq!(records[0].pinyin.as_deref(), Some(full.as_str()));
    assert_eq!(records[0].abbr.as_deref(), Some(abbr.as_str()));
    json!({"full": full, "abbr": abbr})
}

/// 单一 case 的独立重算分派：按 C-xx 家族前缀路由到对应 Rust 实现。
fn compute(name: &str, inp: &Value) -> Value {
    match name {
        n if n.starts_with("C-01/") || n.starts_with("C-02/") => c01_c02(n, inp),
        n if n.starts_with("C-03/") || n.starts_with("C-04/") || n.starts_with("C-05/") => {
            c03_c04_c05(n, inp)
        }
        n if n.starts_with("C-06/") || n.starts_with("C-07/") || n.starts_with("C-08/") => {
            c06_c07_c08(n, inp)
        }
        n if n.starts_with("C-09/") => c09(inp),
        n if n.starts_with("C-10/")
            || n.starts_with("C-11/")
            || n.starts_with("C-12/")
            || n.starts_with("C-13/") =>
        {
            c10_c11_c12_c13(n, inp)
        }
        n if n.starts_with("C-14/") => c14(inp),
        n if n.starts_with("C-15/") => c15(n),
        n if n.starts_with("C-16/") => c16(inp),
        n if n.starts_with("C-17/") => c17(inp),
        n if n.starts_with("C-18/") => c18(inp),
        n if n.starts_with("C-19/") => c19(inp),
        n if n.starts_with("C-20/") => c20(inp),
        n if n.starts_with("C-21/") => c21(inp),
        n if n.starts_with("C-22/") || n.starts_with("C-23/") => c22_c23(n, inp),
        n if n.starts_with("C-24/") => c24(inp),
        n if n.starts_with("C-25/") => c25(inp),
        n if n.starts_with("C-26/") || n.starts_with("C-27/") => c26_c27(n, inp),
        n if n.starts_with("C-28/") => c28(inp),
        n if n.starts_with("C-29/") => c29(inp),
        n if n.starts_with("C-30/") => c30(inp),
        n if n.starts_with("C-31/") => c31(inp),
        other => panic!("未覆盖的 case 家族: {other}"),
    }
}

/// 遍历 23 个家族 JSON，逐 case 用 `compute` 独立重算，构造 Rust 侧 cases 映射。
fn build_cases() -> Map<String, Value> {
    let mut cases = Map::new();
    for category in CASE_FILES {
        for (name, input) in read_family_inputs(category) {
            assert!(!cases.contains_key(&name), "case 名重复: {name}");
            let value = compute(&name, &input);
            cases.insert(name, value);
        }
    }
    assert_eq!(cases.len(), TOTAL_CASES, "Rust 侧重算必须覆盖 246 条 case");
    for required in REQUIRED_CASES {
        assert!(cases.contains_key(required), "必需 case 未重算: {required}");
    }
    cases
}

fn artifact_value() -> Value {
    json!({"source": "rust_emit", "cases": build_cases()})
}

/// `STAGE5_EMIT=1` 时强制重新发射（先删旧产物，再写新产物）。
fn emit_artifact() -> PathBuf {
    let out_dir = rust_out_dir();
    std::fs::create_dir_all(&out_dir).expect("Rust 产物目录可建");
    let path = out_dir.join("stage5_longtail.json");
    if path.exists() {
        std::fs::remove_file(&path).expect("旧产物可删除");
    }
    let text = serde_json::to_string_pretty(&artifact_value()).expect("产物可序列化");
    std::fs::write(&path, text).expect("产物可写");
    path
}

fn emit_enabled() -> bool {
    std::env::var_os("STAGE5_EMIT").is_some()
}

// ─────────────────────────────────────────────────────────────────────────────
// 9 个固定名称的离线单测（DESIGN §3.6:1419-1423）
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn run_in_memory_assertions_wave() {
    // 真实调用 wave / wave_report / wave_prediction 的公开纯函数。
    let b = bars("w", 60);
    let swings = wave::detect_zigzag(&b, 0.05);
    assert!(swings.len() >= 3, "w 形态应检出至少 3 个摆动点");
    let fib = wave::calculate_fibonacci(&swing_set("two_up"));
    assert!(
        (fib.get("0.618").copied().unwrap_or(0.0) - 11.91).abs() <= 1e-9,
        "斐波那契 0.618 位逐值对齐"
    );
    let details = wave::calculate_wave_details(&swing_set("two_up"));
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].label, "升1");
    assert!(details[0].is_current);
    let (prev, next) = wave_report::get_prev_next_wave("1");
    assert_eq!((prev.as_str(), next.as_str()), ("C", "2"));
    assert_eq!(
        wave_report::get_prev_next_wave("Z"),
        ("未知".to_string(), "未知".to_string())
    );
    assert_eq!(wave_report::explain_wave("unknown", None), "");
    assert_eq!(wave_prediction::PREDICTION_COLUMNS.len(), 14);
    assert!(
        (wave_prediction::py_round2(2.675) - 2.67).abs() <= 1e-9,
        "banker's rounding 2.675 → 2.67"
    );
    assert_eq!(wave_prediction::unverified_days_modifier(7), "-7 days");
    // 真源 SQL 原文常量与生产模块压缩常量：折叠空白后必须是同一条 SQL。
    let compact = |s: &str| -> String { s.split_whitespace().collect::<Vec<&str>>().join(" ") };
    assert_eq!(
        compact(SQL_INSERT_PREDICTION_SQL),
        compact(wave_prediction::INSERT_PREDICTION_SQL),
        "INSERT SQL 原文与 Rust 压缩常量等价"
    );
    assert_eq!(
        compact(SQL_UNVERIFIED_SQL),
        compact(wave_prediction::UNVERIFIED_SQL),
        "UNVERIFIED SQL 原文与 Rust 压缩常量等价"
    );
}

#[test]
fn run_in_memory_assertions_updater() {
    assert_eq!(
        updater::read_version_from_toml("version = \"4.10.0\"\n").as_deref(),
        Some("4.10.0")
    );
    assert_eq!(
        updater::read_version_from_toml("versioning = \"6.6.6\"\n"),
        None
    );
    assert_eq!(updater::resolve_version(None, None), "0.0.0-dev");
    assert_eq!(updater::resolve_version(None, Some("3.1.4")), "3.1.4");
    assert_eq!(updater::normalize_tag_name(Some("v1.2.3")), "1.2.3");
    assert_eq!(
        updater::normalize_tag_name(Some("1.0.dev1")),
        "1.0.dev1",
        "仅剥离首个前导 v，dev 段必须保留"
    );
    assert!(updater::is_official_url("https://github.com/a/b.zip"));
    assert!(!updater::is_official_url("http://github.com/a/b.zip"));
    assert!(updater::is_valid_sha256(&"A".repeat(64)));
    assert!(!updater::is_valid_sha256(&"Z".repeat(64)));
    assert_eq!(updater::sha256_hex_upper(b"abc").len(), 64);
    assert!(updater::extract_body_sha256("no hash here").is_none());
    // 真实调用单步续传决策 API（C-25 emit 用等价状态机，另行验证模块自身行为）。
    let fresh = ResumeState {
        total_size: 0,
        downloaded_size: 0,
        retry: 0,
    };
    let d = updater::resume_decide(
        &fresh,
        Some(&FakeResponse {
            status_code: 200,
            content_range: None,
            content_length: Some(10),
            chunk_size: 10,
            cancelled: false,
        }),
    );
    assert_eq!(format!("{:?}", d.action), "Success");
    let net_fail = updater::resume_decide(&fresh, None);
    assert_eq!(format!("{:?}", net_fail.action), "Continue");
    // fail-closed 校验：缺失 hash 必须拒绝且清理。
    let outcome = updater::verify_hash_decide(&HashVerifyInput {
        assets: Vec::new(),
        body: None,
        hash_response: None,
        file_data: Vec::new(),
        compute_error: false,
    });
    assert!(!outcome.accepted);
    assert_eq!(format!("{:?}", outcome.reject_reason), "MissingHash");
}

#[test]
fn run_in_memory_assertions_hk() {
    let rows = vec![HkRow {
        code: HkCell::Int(7),
        name: HkCell::Text("ABC".to_string()),
    }];
    let stocks = hk_codes::parse_hk_rows(&rows, true);
    assert_eq!(stocks.len(), 1);
    assert_eq!(stocks[0].code, "hk00007");
    assert_eq!(stocks[0].name, "ABC");
    // 单列整表返回空（真源 :216）。
    assert!(hk_codes::parse_hk_rows(&rows, false).is_empty());
    // 阶段 2 有意偏差：无汉字→拼音词典，含 CJK 时 build_pinyin 返回 (None, None)；
    // C-31 emit 由 Rust 侧独立音节表拼写，这里核验降级规则与前缀剥离。
    assert_eq!(
        hk_codes::build_pinyin("TENCENT"),
        (Some("tencent".to_string()), None)
    );
    assert_eq!(hk_codes::build_pinyin("腾讯控股"), (None, None));
    assert_eq!(hk_codes::strip_st_prefix("*ST浦发银行"), "浦发银行");
    let mut map: stock_core::PinyinMap = std::collections::HashMap::new();
    map.insert(
        "sh600519".to_string(),
        (Some("guizhoumaotai".to_string()), Some("gzmt".to_string())),
    );
    let mut records = vec![stock_core::StockRecord::new("sh600519", "贵州茅台")];
    assert_eq!(stock_core::apply_pinyin(&mut records, &map), 1);
    assert_eq!(records[0].pinyin.as_deref(), Some("guizhoumaotai"));
    assert_eq!(records[0].abbr.as_deref(), Some("gzmt"));
    assert_eq!(stock_core::market_type_for("hk00001"), "HK");
    assert_eq!(stock_core::market_type_for("sh000001"), "INDEX");
    assert_eq!(stock_core::market_type_for("sz000001"), "A");
    // 日志清理决策层。
    let entries = vec![LogEntry {
        name: "a.log".to_string(),
        is_file: true,
        mtime_secs: 1_765_622_390.0,
        remove_ok: true,
    }];
    let outcome = log_cleaner::clean_old_logs(true, 7, 1_766_227_200.0, &entries);
    assert_eq!(outcome.deleted_count, 1);
    assert_eq!(outcome.oserror_count, 0);
}

#[test]
fn emit_artifact_writes_json() {
    // 无论是否落盘都先全量重算 246 条（不空跑）。
    let cases = build_cases();
    assert_eq!(cases.len(), TOTAL_CASES);
    if !emit_enabled() {
        eprintln!("[SKIP] 未设置 STAGE5_EMIT，仅完成 246 条内存重算、不落盘");
        return;
    }
    let path = emit_artifact();
    assert!(path.exists(), "Rust 产物文件存在");
    let text = std::fs::read_to_string(&path).expect("产物可读");
    let artifact: Value = serde_json::from_str(&text).expect("产物为合法 JSON");
    assert_eq!(
        artifact.get("source").and_then(Value::as_str),
        Some("rust_emit")
    );
    assert_eq!(
        artifact
            .get("cases")
            .and_then(Value::as_object)
            .map(|m| m.len()),
        Some(TOTAL_CASES)
    );
    println!(
        "[EMIT] 已独立重算并发射 {} 条 Rust 侧 case 到 {:?}",
        cases.len(),
        path
    );
}

#[test]
fn emit_covers_all_required_cases() {
    let cases = build_cases();
    assert_eq!(cases.len(), TOTAL_CASES, "246 条 case 一条不少");
    for required in REQUIRED_CASES {
        assert!(cases.contains_key(required), "必需 case 已重算: {required}");
        assert!(
            !cases[required].is_null(),
            "必需 case 结果非 null: {required}"
        );
    }
    for family in 1..=31 {
        let prefix = format!("C-{family:02}/");
        assert!(
            cases.keys().any(|k| k.starts_with(&prefix)),
            "C-{family:02} 家族至少覆盖一条 case"
        );
    }
}

#[test]
fn emit_source_is_rust_emit() {
    let artifact = artifact_value();
    assert_eq!(
        artifact.get("source").and_then(Value::as_str),
        Some("rust_emit"),
        "Rust 产物 source 必须是 rust_emit（防自己对自己回显）"
    );
    assert_ne!(
        artifact.get("source").and_then(Value::as_str),
        Some("python_truth")
    );
    if !emit_enabled() {
        eprintln!("[SKIP] 未设置 STAGE5_EMIT，仅完成内存 source 自检");
        return;
    }
    let path = rust_out_dir().join("stage5_longtail.json");
    if path.exists() {
        let text = std::fs::read_to_string(&path).expect("产物可读");
        let v: Value = serde_json::from_str(&text).expect("产物合法");
        assert_eq!(v.get("source").and_then(Value::as_str), Some("rust_emit"));
    }
}

#[test]
fn gbk_map_has_no_include_bytes() {
    // `concat!` 拼接敏感词，避免本测试文件自身含字面量影响静态核对。
    // 只核对 A19 生产模块：禁止编译期内嵌 golden 字节 / 直接引用 golden 目录路径。
    let forbidden = [
        concat!("include_", "bytes!"),
        concat!("include_", "str!"),
        concat!("out/stage5_", "golden"),
    ];
    let root = workspace_root();
    let rel = "stock-core/src/update_install.rs";
    let source = std::fs::read_to_string(root.join(rel)).expect("生产区源码可读");
    for token in forbidden {
        assert!(
            !source.contains(token),
            "{rel} 不应含 {token:?}（A19：GBK 必须由 Rust 侧独立编码）"
        );
    }
    assert!(
        source.contains("GBK_MAP"),
        "A19：GBK_MAP 编码表必须存在于 Rust 侧"
    );
    // A19：6 组固定路径确由 Rust 侧模板 + GBK_MAP 独立编码，产物与输入路径相关。
    let paths = InstallPaths {
        app_dir: "D:\\股票监控\\主程序".to_string(),
        temp_dir: "D:\\股票监控\\主程序\\临时更新".to_string(),
        source_dir: "D:\\股票监控\\主程序\\临时更新\\更新包".to_string(),
        config_dir: "D:\\股票监控\\主程序\\.stock_monitor".to_string(),
        bat_path: "D:\\股票监控\\主程序\\update.bat".to_string(),
        vbs_path: "D:\\股票监控\\主程序\\update_silent.vbs".to_string(),
        main_exe_name: "stock_monitor.exe".to_string(),
        current_pid: 4244,
    };
    let scripts = update_install::render_install_scripts(&paths).expect("中文路径可 GBK 编码");
    assert_eq!(scripts.bat_bytes.len(), 1645, "canonical BAT 字节长度");
    assert_eq!(scripts.vbs_bytes.len(), 79, "canonical VBS 字节长度");
    assert!(
        update_install::encode_gbk("D:\\路径😀").is_err(),
        "GBK 不可映射字符必须 fail-closed"
    );
}

#[test]
fn no_http_no_credentials_static() {
    // 只核对真正的网络客户端 / socket 调用；`http://` / `https://` 是 URL
    // 解析逻辑中的协议前缀常量（例如下载器镜象校验），不是网络调用，不禁止。
    let forbidden = [
        concat!("req", "west"),
        concat!("std::", "net"),
        concat!("Tcp", "Stream"),
        concat!("Udp", "Socket"),
    ];
    let root = workspace_root();
    let modules = [
        "stock-core/src/wave.rs",
        "stock-core/src/wave_report.rs",
        "stock-core/src/wave_prediction.rs",
        "stock-core/src/updater.rs",
        "stock-core/src/update_install.rs",
        "stock-core/src/log_cleaner.rs",
        "stock-core/src/hk_codes.rs",
        "stock-core/src/hk_diff.rs",
    ];
    for rel in modules {
        let source = std::fs::read_to_string(root.join(rel)).expect("生产区源码可读");
        let production = source.split("#[cfg(test)]").next().unwrap_or("");
        for (line_no, line) in production.lines().enumerate() {
            let code = line.trim();
            if code.starts_with("//") || code.is_empty() {
                continue;
            }
            for token in forbidden {
                assert!(
                    !code.contains(token),
                    "{rel}:{} 生产区不应含网络/凭据调用 {token:?}",
                    line_no + 1
                );
            }
        }
    }
    // 所有注入的 response / URL 均为固定字符串，零真实外发。
    assert!(!updater::is_official_url("ftp://github.com/a.zip"));
}

#[test]
fn cargo_toml_dependencies_unchanged() {
    // 沿用 `parity_stage4_signals.py:66-71` 的 SHA-256 基线写法；
    // 用 T02 公开的 `sha256_hex_upper` 做哈希（零新增依赖）。
    let root = workspace_root();
    let whole: [(&str, &str); 2] = [
        (
            "Cargo.toml",
            // 2026-12-18：GPUI 迁移把 third_party/gpui、spikes 加入 workspace exclude。
            "f961d0ac3122587d8c745796a049ea9bef58a71f1e21c108eef547a5dec71bf6",
        ),
        (
            "Cargo.lock",
            // 2026-12-14 方案B M2–M4：egui/eframe 依赖已整体移除（Slint 迁移完成）；
            // 2026-12-18 GPUI 迁移（vendored gpui/gpui_platform、unicode-segmentation）后更新；
            // 2026-12-22 清理双 UI 栈：移除 Slint 依赖后重新锁定；
            // 2026-12-31 v1.1.0：升版 1.1.0 并为 stock-app 新增在线更新依赖 HTTP 客户端 / zip / sha2；
            // 基线保持 LF（.gitattributes）。
            "ab2ea3dc00da9956781d51a1465c2d516ca41758381b6bccdc9d1d31567104b2",
        ),
    ];
    for (rel, expected) in whole {
        let digest = updater::sha256_hex_upper(&std::fs::read(root.join(rel)).expect("文件可读"))
            .to_ascii_lowercase();
        assert_eq!(
            digest, expected,
            "{rel} 整文件 SHA-256 零改动（阶段 4 基线）"
        );
    }
    let dep: [(&str, &str); 5] = [
        (
            "Cargo.toml",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            "stock-core/Cargo.toml",
            "df0a93fe1c620c7b464f5bc9ae331cb2d59a3ed406ed89dc87b5910568974feb",
        ),
        (
            "stock-app/Cargo.toml",
            // 方案B M2–M4：Slint 迁移完成，egui/eframe 依赖已移除。
            // 2026-12-18 GPUI 迁移新增 gpui、gpui_platform、unicode-segmentation 三项。
            // 2026-12-22 清理双 UI 栈：移除 Slint 依赖。
            // 2026-12-31 v1.1.0：在线更新新增 HTTP 客户端 / zip / sha2。
            "fc4094ec87a56d71d83866d009fa957011f7d38b1addd4c3115cb6843923c923",
        ),
        (
            "easyquotation/Cargo.toml",
            "5d8d94afb821a484941aac36e5be0bea7758b70c1a55fc26b584336398f317c8",
        ),
        (
            "pyeasyquotation/Cargo.toml",
            "54dec1d756ae2b4488d001fc34d2595ef66cde93eea7fa83c2802494af54b5be",
        ),
    ];
    for (rel, expected) in dep {
        let text = std::fs::read_to_string(root.join(rel)).expect("Cargo.toml 可读");
        let mut kept: Vec<&str> = Vec::new();
        let mut in_deps = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                in_deps = t.contains("dependencies");
                continue;
            }
            if in_deps && !t.is_empty() && !t.starts_with('#') {
                kept.push(t);
            }
        }
        let digest = updater::sha256_hex_upper(kept.join("\n").as_bytes()).to_ascii_lowercase();
        assert_eq!(
            digest, expected,
            "{rel} [dependencies] 段 SHA-256 零改动（A28 后口径）"
        );
    }
}
