//! 阶段 4 parity 的 Rust 集成测试（设计 §8.7 T05 / §8.8 / §10.2）。
//!
//! 纪律：
//! - 固定输入、不联网、不读系统时钟；`out/stage4_golden/fixture.json` 缺失时
//!   `fixture_is_deterministic` 安静跳过，保证 `cargo test --workspace` 独立可跑。
//! - 未设置 `STAGE4_EMIT` 时，先跑 **8 条真实内存断言**再 `[SKIP] 不落盘`
//!   （`VERIFY.md:498-502` 口径，不空跑）；设置时才写 `out/stage4_rust/stage4_signals.json`。
//! - 8 个 `#[test]` 全部离线可过（6 个 T05 + 2 个 Q-23 Round 1 覆盖锁定）。
//! - Q-23 Round 1：`format_history_text` = 「今日轨迹」、`format_backtest_stats` =
//!   「历史复盘」；`merge_signals_text` 的 history 非空分支追加今日轨迹。
//! - 静态核对：`quant.rs` 生产区与 `main.rs` 阶段 4 分派区零网络 / 零凭据调用。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use stock_core::{
    calculate_intensity_score, check_and_trigger_reports, describe_macd_divergence,
    emit_parity_artifact, format_backtest_stats, format_history_text, merge_signals_text,
    normalize_signal_name, parse_cache_payload, should_push_signal, volume_pulse, BacktestStats,
    DebounceConfig, HistoryEntry, ReportConfig, ReportType, SignalState, ALL_SIGNAL_NAMES,
    DEFAULT_COOLDOWN_SECONDS, DEFAULT_REPORT_WINDOW_MINUTES, DEFAULT_SCORE_THRESHOLD, MACD_WINDOW,
    REPORT_MORNING_HOUR_CUTOFF, SIGNAL_CACHE_EXPIRY_SECONDS, SIGNAL_MACD_BOTTOM,
    SIGNAL_VOL_PRICE_BOTTOM, VOLUME_LOOKBACK,
};

/// workspace 根（`stock-core` 的上一级），与 `stage3_artifacts.rs` 同一定位方式。
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn golden_dir() -> PathBuf {
    workspace_root().join("out").join("stage4_golden")
}

fn rust_out_dir() -> PathBuf {
    workspace_root().join("out").join("stage4_rust")
}

/// 从 `fixture.json` 或 golden 文件中读一个 case 的 `output`（只读，不联网）。
fn golden_output(category: &str, case: &str) -> Option<Value> {
    let text = std::fs::read_to_string(golden_dir().join(format!("{category}.json"))).ok()?;
    let payload: Value = serde_json::from_str(&text).ok()?;
    payload
        .get("cases")?
        .as_array()?
        .iter()
        .find(|e| e.get("case").and_then(Value::as_str) == Some(case))
        .and_then(|e| e.get("output"))
        .cloned()
}

/// 平台 close 序列 + 注入 `MACDh_12_26_9` 柱（无 `np.random`，默认 RangeIndex 语义）。
/// 平台构造让 `idxmin/idxmax` 落在唯一注入极值点，逐值对齐 §3.5.1 离线样例。
fn platform_bottom() -> (Vec<f64>, Vec<f64>) {
    let mut closes = vec![11.0f64; 60];
    let mut hist = vec![0.0f64; 60];
    closes[25] = 10.0;
    hist[25] = -0.5;
    closes[55] = 9.5;
    hist[55] = -0.3;
    (closes, hist)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9
}

/// 8 条真实内存断言（不依赖 emit、不依赖落盘产物；未设 `STAGE4_EMIT` 也要跑）。
/// 数值/文案均取自 `DESIGN_STAGE4.md` §3.5 与 Python 真源实读（golden 同值）。
fn run_in_memory_assertions() {
    // 1. 12 个信号常量逐字、无空格（F4 事故）。
    assert_eq!(ALL_SIGNAL_NAMES.len(), 12, "12 个 SIGNAL_* 常量");
    assert!(
        ALL_SIGNAL_NAMES.iter().all(|n| !n.contains(' ')),
        "信号常量不含空格（F4）"
    );
    assert_eq!(ALL_SIGNAL_NAMES[0], SIGNAL_MACD_BOTTOM);

    // 2. 归一化：带空格名 → 无空格常量。
    assert_eq!(normalize_signal_name("MACD 底背离"), SIGNAL_MACD_BOTTOM);
    assert_eq!(normalize_signal_name("均线 死叉"), "均线死叉");

    // 3. 评分：9 条权重（正向 5 / 负向 4）合计 2，`clamp[-5,5]` 不触发。
    let nine = [
        "MACD底背离",
        "OBV碎步吸筹",
        "量价背离(底)",
        "KDJ金叉",
        "均线金叉",
        "MACD顶背离",
        "量价背离(顶)",
        "KDJ死叉",
        "均线死叉",
    ];
    assert_eq!(calculate_intensity_score(nine.iter().copied(), 60), 2);
    assert_eq!(calculate_intensity_score(std::iter::empty::<&str>(), 0), 0);
    assert_eq!(
        calculate_intensity_score(
            [
                "MACD底背离",
                "OBV碎步吸筹",
                "量价背离(底)",
                "KDJ金叉",
                "均线金叉"
            ]
            .iter()
            .copied(),
            60
        ),
        5
    );

    // 4. MACD 底背离 6 字段（§3.5.1）。
    let (closes, hist) = platform_bottom();
    let detail = describe_macd_divergence(&closes, &hist, MACD_WINDOW, None, false)
        .expect("平台底背离应命中");
    assert!(near(detail.price_a, 10.0));
    assert!(near(detail.price_b, 9.5));
    assert!(near(detail.price_change_pct, -5.0));
    assert!(near(detail.hist_a, -0.5));
    assert!(near(detail.hist_b, -0.3));
    assert!(near(detail.hist_change_pct, 40.0));

    // 5. 放量脉冲：19×1000 + 3000 → ratio 3000/1100，文案 `🚀 异常放量 (x2.7)`。
    let mut volumes = vec![1000.0f64; 19];
    volumes.push(3000.0);
    let pulse = volume_pulse(&volumes, VOLUME_LOOKBACK);
    assert!(near(pulse.volume_ratio, 3000.0 / 1100.0));
    assert!(pulse.is_pulse);
    assert_eq!(pulse.pulse_text.as_deref(), Some("🚀 异常放量 (x2.7)"));

    // 6. 防抖冷却分支逐字符文案（Q-14 / §3.5.5）。
    let cfg = DebounceConfig {
        cooldown_seconds: DEFAULT_COOLDOWN_SECONDS,
        score_threshold: DEFAULT_SCORE_THRESHOLD,
        min_push_score: 2,
    };
    let state = SignalState {
        last_score: 3,
        last_push_ts: 1000.0,
    };
    let out = should_push_signal(Some(&state), 3, 1000.0, &cfg);
    assert!(!out.allow);
    assert_eq!(out.reason_text, "冷却中 (剩余1800s)");
    assert!(out.placeholder.is_none());

    // 7. 24h 滑动过期：`now-v == 86400` 保留、`86401` 剔除（严格大于，Q-D）。
    let data = json!({"a::exact": 13600.0, "b::over": 13599.0});
    let parsed = parse_cache_payload(&data, 100_000.0, SIGNAL_CACHE_EXPIRY_SECONDS);
    assert_eq!(parsed.expired_count, 1);
    assert_eq!(parsed.last_signal_time.len(), 1);
    assert_eq!(parsed.last_signal_time[0].0.symbol, "a");
    assert_eq!(parsed.last_signal_time[0].0.sig_name, "exact");

    // 8. 复盘触发：11:35 → morning，`report_key = "2026-11-06_morning"`（Q-E / Q-20）。
    let now =
        chrono::DateTime::parse_from_rfc3339("2026-11-06T11:35:00+08:00").expect("注入时刻可解析");
    let report_cfg = ReportConfig {
        report_times: vec!["11:35".to_string(), "15:05".to_string()],
        window_minutes: DEFAULT_REPORT_WINDOW_MINUTES,
    };
    let decision = check_and_trigger_reports(now, &report_cfg, None);
    assert_eq!(decision.triggered, Some(ReportType::Morning));
    assert_eq!(decision.report_key.as_deref(), Some("2026-11-06_morning"));
    assert!(decision.skip_reason.is_none());
    // 11:35 属上午窗口（cutoff 13），`parse_report_time` 手写状态机合法。
    let (h, m) = stock_core::parse_report_time("11:35").expect("11:35 合法");
    assert!(h < REPORT_MORNING_HOUR_CUTOFF);
    assert_eq!(m, 35);
    assert!(stock_core::parse_report_time("25:00").is_none());

    // 9. Q-23 Round 1：今日轨迹（:14-20）与历史复盘（:35-42）语义必须分离。
    let track = format_history_text(Some(&[HistoryEntry {
        time: "11:31".to_string(),
        name: SIGNAL_VOL_PRICE_BOTTOM.to_string(),
    }]));
    assert_eq!(track, "\n今日轨迹：11:31 量价背离(底)");
    assert!(!track.contains("历史复盘"));
    assert_eq!(format_history_text(None), "");
    assert_eq!(format_history_text(Some(&[])), "");

    // 10. Q-23 Round 1：历史复盘三档 icon + total_signals < 3 门槛。
    let stats = BacktestStats {
        total_signals: 3,
        win_rate: 0.62,
        avg_profit: 0.123,
    };
    assert_eq!(
        format_backtest_stats(Some(&stats)),
        "\n历史复盘：✅ 同类评分胜率 62% (均益 +12.3%)"
    );
    assert_eq!(format_backtest_stats(None), "");
    assert_eq!(
        format_backtest_stats(Some(&BacktestStats {
            total_signals: 2,
            ..stats
        })),
        ""
    );
}

/// 递归断言 JSON 中不存在 `np.random` 派生的非确定数值（NaN / Inf / 非有限浮点）。
fn assert_all_finite(value: &Value, path: &str) {
    match value {
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            assert!(f.is_finite(), "{path} 含非有限数值 {f}");
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                assert_all_finite(v, &format!("{path}[{i}]"));
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                assert!(!k.contains("random"), "{path} 出现 random 派生键 {k}");
                assert_all_finite(v, &format!("{path}.{k}"));
            }
        }
        _ => {}
    }
}

#[test]
fn fixture_is_deterministic() {
    let path = golden_dir().join("fixture.json");
    if !path.exists() {
        eprintln!("[SKIP] 未找到 {path:?}，跳过 fixture 确定性核对（离线单测独立可跑）");
        return;
    }
    let text = std::fs::read_to_string(&path).expect("fixture.json 可读");
    let fx: Value = serde_json::from_str(&text).expect("fixture.json 为合法 JSON");
    assert_eq!(fx["source"], json!("python_truth"));
    assert_eq!(fx["window"], json!(30));
    assert_eq!(fx["lookback"], json!(20));
    assert_eq!(fx["score_df_len"], json!(60));
    assert_eq!(fx["now_epoch"], json!(1000.0));
    assert_eq!(fx["now_cn"], json!("2026-11-06 11:35:00"));
    assert!(fx["pos_desc"].as_str().is_some_and(|s| !s.is_empty()));
    let names = fx["signal_names"].as_array().expect("signal_names 为数组");
    assert_eq!(names.len(), 12);
    assert!(names
        .iter()
        .all(|n| n.as_str().is_some_and(|s| !s.contains(' '))));
    let cases = fx["cases"].as_object().expect("cases 为对象");
    assert_eq!(cases.len(), 10, "10 个固定 case");
    assert_all_finite(&fx, "fixture");

    // golden 文件与 fixture 的 Q-A 固定串必须一致（两侧读同一份，Rust 不写死 emoji）。
    let records = golden_output("signal_records", "signal_records_bottom");
    if let Some(Value::Object(out)) = records {
        let signals = out["signals"].as_array().expect("signals 为数组");
        assert_eq!(
            signals[0]["desc"], fx["pos_desc"],
            "Q-A：desc 透传同一注入串"
        );
    }
}

#[test]
fn pipeline_matches_golden_in_memory() {
    // 8 条真实内存断言（不落盘也要跑）。
    run_in_memory_assertions();

    // golden 存在时额外做逐值交叉核对（golden 缺失不阻断 workspace 全量测试）。
    if let Some(Value::Object(out)) = golden_output("intensity_score", "score_all_nine") {
        assert_eq!(
            out["score"],
            json!(2),
            "golden score_all_nine == Rust 内存计算"
        );
    }
    if let Some(Value::Object(out)) = golden_output("divergence_text", "div_text_bottom") {
        assert_eq!(
            out["text"],
            json!("底背离：低点A 10.00 → 低点B 9.50（-5.0%），MACD 柱 -0.500 → -0.300（抬升 40%）")
        );
    }
}

#[test]
fn emit_writes_stage4_signals_json() {
    // 无论是否落盘，先跑 8 条真实内存断言（§8.8「不空跑」）。
    run_in_memory_assertions();

    if std::env::var_os("STAGE4_EMIT").is_none() {
        eprintln!("[SKIP] 未设置 STAGE4_EMIT，仅完成内存自检、不落盘");
        return;
    }

    let out_dir = rust_out_dir();
    let path = emit_parity_artifact(&out_dir).expect("parity 产物发射成功");
    assert!(path.exists(), "产物文件存在");
    let text = std::fs::read_to_string(&path).expect("产物可读");
    let artifact: Value = serde_json::from_str(&text).expect("产物为合法 JSON");
    assert_eq!(artifact["source"], json!("rust_emit"));
    let cases = artifact["cases"].as_object().expect("cases 为对象");
    assert!(
        cases.len() >= 58,
        "至少覆盖 58 个 golden case（Q-23 Round 1 后），实得 {}",
        cases.len()
    );
    assert!(cases.contains_key("signal_names_12"));
    assert!(cases.contains_key("report_1135_morning"));
    for name in [
        "today_track_nonempty",
        "today_track_empty",
        "merge_with_history",
        "backtest_stats_icon_bolt",
        "backtest_stats_icon_warn",
        "backtest_stats_below_threshold",
    ] {
        assert!(
            cases.contains_key(name),
            "Q-23 Round 1：emit 产物必须含 case {name}"
        );
    }
    println!(
        "[EMIT] 已发射 {} 个 Rust 固定 case 到 {path:?}",
        cases.len()
    );
}

#[test]
fn signal_names_12_exact() {
    let expected = [
        "MACD底背离",
        "MACD顶背离",
        "OBV碎步吸筹",
        "RSRS极强",
        "RSRS走强",
        "BB收口变盘",
        "量价背离(顶)",
        "量价背离(底)",
        "KDJ金叉",
        "KDJ死叉",
        "均线金叉",
        "均线死叉",
    ];
    assert_eq!(ALL_SIGNAL_NAMES.len(), expected.len());
    for (i, name) in expected.iter().enumerate() {
        assert_eq!(ALL_SIGNAL_NAMES[i], *name, "第 {i} 个信号名逐字一致");
        assert!(!name.contains(' '), "F4：不含空格");
        assert_eq!(normalize_signal_name(name), *name, "归一化幂等");
    }
    assert_eq!(ALL_SIGNAL_NAMES[0], SIGNAL_MACD_BOTTOM);
}

#[test]
fn no_http_no_credentials_static() {
    // `concat!` 拼接敏感词，避免本测试文件自身含字面量影响静态核对。
    let forbidden = [
        concat!("req", "west"),
        concat!("std::", "net"),
        concat!("Tcp", "Stream"),
        concat!("http", "://"),
        concat!("https", "://"),
    ];
    let root = workspace_root();
    let files = [
        root.join("stock-core/src/quant.rs"),
        root.join("stock-app/src/main.rs"),
    ];
    for file in &files {
        let source = std::fs::read_to_string(file).expect("生产区源码可读");
        // 只核对生产区：截断到首个 `#[cfg(test)]`，并排除注释 / 文档行。
        let production = source.split("#[cfg(test)]").next().unwrap_or("");
        for (line_no, line) in production.lines().enumerate() {
            let code = line.trim();
            if code.starts_with("//") || code.is_empty() {
                continue;
            }
            for token in forbidden {
                assert!(
                    !code.contains(token),
                    "{}:{} 生产区不应含网络/凭据调用 {token:?}：{code}",
                    file.display(),
                    line_no + 1
                );
            }
        }
    }
    // dry-run 预览恒零外发（复用纯函数，不构造任何 HTTP 客户端）。
    let preview = stock_core::build_dry_run_preview("T", "**正文**");
    assert!(!preview.emitted);
    assert_eq!(preview.channel, "disabled");
}

#[test]
fn cargo_lock_and_toml_unchanged() {
    let root = workspace_root();
    let root_toml = std::fs::read_to_string(root.join("Cargo.toml")).expect("根 Cargo.toml 可读");
    assert!(
        root_toml.contains(
            r#"members = ["easyquotation", "pyeasyquotation", "stock-core", "stock-app"]"#
        ),
        "workspace 仍 4 member"
    );
    assert!(
        !root_toml.contains("[dependencies]"),
        "根 Cargo.toml 无新增依赖段"
    );
    assert!(
        !root_toml.contains("quant"),
        "未新增 quant workspace member"
    );

    // 4 个 crate 的依赖键必须全在既有允许集合内（Q-B 零新增第三方 crate）。
    let allowed = [
        "chrono",
        "easyquotation",
        "rusqlite",
        "serde",
        "serde_json",
        "thiserror",
        "rust_xlsxwriter",
        "tempfile",
        "stock-core",
        "eframe",
        "egui",
        "tokio",
        "encoding_rs",
        "futures",
        "regex",
        "reqwest",
        "pyo3",
        // 2026-12-01 收尾任务书明确授权：exe 文件图标嵌入所需的构建期依赖，
        // winresource 只在 [build-dependencies] 编译资源用，不进最终二进制依赖树；
        // 任务书「如确需新依赖需在报告说明」已履行（见交付报告）。
        "winresource",
        // 方案B M1（用户拍板）：Slint 设置窗独立进程所需的渲染栈依赖。
        "slint",
        // 2026-12-18 起 Windows 主窗/行情条/设置窗迁移到本地 vendored GPUI
        // （third_party/gpui，官方 main 0905f88）；gpui、gpui_platform 为路径依赖。
        "gpui",
        "gpui_platform",
        // GPUI 文本输入组件按字素簇移动光标（gpui_input.rs，来自官方 input 示例）。
        "unicode-segmentation",
        // 2026-12-31 v1.1.0 在线更新：SHA-256 校验与 zip 解压自安装。
        "zip",
        "sha2",
    ];
    let crate_tomls = [
        "stock-core/Cargo.toml",
        "stock-app/Cargo.toml",
        "easyquotation/Cargo.toml",
        "pyeasyquotation/Cargo.toml",
    ];
    for rel in crate_tomls {
        let text = std::fs::read_to_string(root.join(rel)).expect("crate Cargo.toml 可读");
        let mut in_deps = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                in_deps = t.contains("dependencies");
                continue;
            }
            if !in_deps || t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some((key, _)) = t.split_once('=') {
                let name = key.trim();
                assert!(
                    allowed.contains(&name),
                    "{rel} 出现新增依赖 {name}（Q-B 零新增 crate）"
                );
            }
        }
    }
    // Cargo.lock 仍为合法 TOML 且含 `[[package]]`（精确哈希由 parity 脚本侧核对）。
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("Cargo.lock 可读");
    assert!(lock.contains("[[package]]"), "Cargo.lock 结构未损坏");
    assert!(
        !lock.contains("name = \"quant\""),
        "Cargo.lock 无新增 quant 包"
    );
}

/// Q-23 Round 1：真源 golden 的新增 case 与 Rust 纯函数逐字符一致（不依赖 emit）。
#[test]
fn q23_golden_cases_match_rust() {
    let path = golden_dir().join("merge_signals.json");
    if !path.exists() {
        eprintln!("[SKIP] 未找到 {path:?}，跳过 Q-23 golden 交叉核对");
        return;
    }
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("merge_signals.json 可读"))
            .expect("merge_signals.json 为合法 JSON");
    let cases = payload["cases"].as_array().expect("cases 为数组");
    let find = |name: &str| {
        cases
            .iter()
            .find(|e| e["case"] == json!(name))
            .map(|e| &e["output"])
    };
    let required = [
        "today_track_nonempty",
        "today_track_empty",
        "merge_with_history",
        "backtest_stats_icon_bolt",
        "backtest_stats_icon_warn",
        "backtest_stats_below_threshold",
    ];
    for name in required {
        assert!(
            find(name).is_some(),
            "Q-23 新增 golden case {name} 必须存在"
        );
    }
    // 与 Rust 纯函数逐字符比对（文本零容差）。
    if let Some(Value::Object(out)) = find("today_track_empty") {
        assert_eq!(out["text"], json!(format_history_text(Some(&[]))));
    }
    if let Some(Value::Object(out)) = find("backtest_stats_below_threshold") {
        assert_eq!(
            out["text"],
            json!(format_backtest_stats(Some(&BacktestStats {
                total_signals: 2,
                win_rate: 0.62,
                avg_profit: 0.123,
            })))
        );
        assert_eq!(out["text"], json!(""));
    }
    if let Some(Value::Object(out)) = find("backtest_stats_icon_bolt") {
        assert_eq!(
            out["text"],
            json!(format_backtest_stats(Some(&BacktestStats {
                total_signals: 3,
                win_rate: 0.50,
                avg_profit: 0.05,
            })))
        );
        assert!(!out["text"].as_str().unwrap_or("").contains("今日轨迹"));
    }
}

/// Q-23 Round 1：history 非空时 merge 追加「今日轨迹」而非「历史复盘」。
#[test]
fn q23_merge_history_is_today_track() {
    let items = vec![stock_core::MergeSignalItem {
        sig_name: SIGNAL_MACD_BOTTOM.to_string(),
        score: 3,
        is_confluence: false,
        is_priority: false,
        p_info: stock_core::QuantPriceInfo {
            price: 1800.5,
            pct: 1.2,
        },
        audit: stock_core::AuditInfo {
            label: "🟢 优质 ROE稳定".to_string(),
            reasons: Vec::new(),
            score_offset: 0.0,
        },
    }];
    let history = vec![HistoryEntry {
        time: "11:31".to_string(),
        name: SIGNAL_VOL_PRICE_BOTTOM.to_string(),
    }];
    let merged =
        merge_signals_text("sh600519", "贵州茅台", &items, Some(&history)).expect("非空信号应合并");
    assert!(merged
        .cycle_info
        .ends_with("\n\n今日轨迹：11:31 量价背离(底)"));
    assert!(!merged.cycle_info.contains("历史复盘"));
    // 产物若存在，锁定 Q-23 新 case 名真实发射（G08 默认强制重新发射时生效）。
    let artifact = rust_out_dir().join("stage4_signals.json");
    if artifact.exists() {
        if let Ok(text) = std::fs::read_to_string(&artifact) {
            let v: Value = serde_json::from_str(&text).expect("产物合法");
            for name in [
                "today_track_nonempty",
                "merge_with_history",
                "backtest_stats_icon_warn",
            ] {
                assert!(v["cases"].get(name).is_some(), "产物含 Q-23 case {name}");
            }
        }
    }
}
