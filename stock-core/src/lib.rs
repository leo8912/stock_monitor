//! # stock-core
//!
//! stock_monitor 的**业务层** Rust 移植，配合 `easyquotation`（取数）
//! 构成 Rust 侧完整的数据底座：
//!
//! | 模块 | 内容 | 对应 Python |
//! |---|---|---|
//! | [`calc`] | 涨跌颜色、价格/涨跌幅格式化、封单判定、大单进位、代码清理、名称兜底 | `core/data/stock_data_processor.py`、`stock_data_validator.py` |
//! | [`dark`] | 交易日历、暗盘 3 日/5 日统计 | `services/dark_trade/calculator.py`、`utils.py` |
//! | [`store`] | SQLite 持久化（schema 与 Python 版逐字一致） | `data/stock/stock_db.py` |
//!
//! # 与 Python 版的兼容性
//!
//! - **计算规则**：颜色阈值、浮点容差（`rel_tol=1e-5` / `abs_tol=1e-9`）、
//!   万/亿进位、`k` 单位截断，全部逐条对齐，并由 `scripts/parity_calc.py`
//!   做同输入对拍
//! - **数据库**：表结构、索引、PRAGMA 完全一致，可直接打开 Python 版
//!   生成的 `stocks.db`
//!
//! # 有意偏差
//!
//! - 暗盘自选股明细在 `inflow_3day_wan` 并列时，额外按代码升序排序
//!   （Python 依赖 set 迭代顺序，本身不确定）
//! - 全市场累计按代码字典序累加（Python 依赖 set 顺序，浮点末位可能差 1e-10 量级）
//! - `clean_code` 只认 ASCII 数字（Python `str.isdigit()` 接受全角/Unicode 数字）

pub mod calc;
pub mod dark;
pub mod error;
pub mod store;

// 阶段 2 新增模块（只追加；既有 4 个 `pub mod` 一行不改）
pub mod calendar;
pub mod pinyin;
pub mod seal_alert;
pub mod session;

pub use calc::{
    change_percent, clean_code, color_for_percent, corrected_name, display_name, format_change,
    format_price, large_order_info, price_info, pure_code, seal_info, LargeOrderInfo, PriceInfo,
    SealInputs, SealKind,
};
pub use dark::{
    compute_dark_trade_stats, consecutive_flow_index, recent_trade_dates, recent_trade_dates_now,
    today_cn, DarkTradeStats, MarketSummary, WatchlistDetail,
};
pub use error::{Error, Result};
pub use store::{escape_like_pattern, market_type_for, StockRecord, StockStore};

// ── 阶段 2 新增公开 API 重导出（T01 / T02 / T03 / T05 收口核对）──
// 本轮新增 0 个 Cargo 依赖：以下 API 全部只依赖 stock-core 已有的 chrono /
// rusqlite(bundled) / serde_json；stock-app 只通过 stock_core::* 调用。
pub use calendar::{
    current_year_cn, default_holiday_calendar, holidays_for, market_session, market_session_now,
    market_session_now_default, now_cn_datetime_string, now_epoch_seconds,
    set_default_holiday_calendar, CalendarJsonError, HolidayCalendar, HolidayCalendarParse,
    MarketSession,
};
pub use dark::recent_trade_dates_from_calendar;
pub use pinyin::{apply_pinyin, fallback_pinyin, import_pinyin_from, PinyinMap};
pub use seal_alert::{
    is_in_call_auction, now_naive, SealAlertConfig, SealAlertEvent, SealAlertKind, SealAlertTracker,
};
pub use session::{pre_market_sleep_secs, RefreshAction, RefreshDecision, RefreshState};

// ── 阶段 3 新增模块（T01 一次成型；既有 6 个 mod / 5 组 pub use 一行不改）──
pub mod export;
pub mod indicators;
pub mod notify;
pub mod schedule;

pub use export::{
    build_csv_row, build_csv_rows, build_history_net, build_history_sheets, build_stats_sheets,
    calc_consecutive, csv_bytes, csv_escape, csv_headers, csv_output_path, ensure_export_dir,
    extra_f64, extra_str, filter_stats_details, history_output_path, py_round_str, render_csv,
    resolve_export_dir, stats_output_path, stock_sheet_name, write_csv, write_history_xlsx,
    write_stats_xlsx, write_workbook, Cell, CsvRow, SheetData, CSV_BASE_HEADERS,
    DEFAULT_EXPORT_DIR, OVERVIEW_HEADERS_B, SHEET_ALL, SHEET_COMBINED, SHEET_FILTERED,
    SHEET_OVERVIEW, SHEET_OVERVIEW_A, STATS_HEADERS,
};
pub use indicators::{
    build_history_rows, build_overview_row, derived_amount, ma, rolling_mean, sort_history_desc,
    sort_overview_desc, stock_sheet_title, IndicatorRow, OverviewRow, HISTORY_HEADERS,
    MISSING_COLUMNS_NOTE, OVERVIEW_HEADERS_A,
};
pub use notify::{
    build_app_payload, build_payload, build_webhook_payload, choose_channel, clean_dispatch_text,
    display_date, format_dark_stats_message, format_dark_trade_message, pad_right_chars,
    select_channel, truncate_name_chars, PushChannel, PushConfig, PUSH_TITLE,
};
pub use schedule::{
    default_date_ymd, should_export, should_export_now, summarize_outcomes, CloseExportState,
    CloseWindow, ExportDecision, ExportSummary, SkipReason, TaskOutcome, CHECK_INTERVAL_SECS,
    CLOSE_WINDOW_END_HMS, CLOSE_WINDOW_START_HMS,
};

// ── 阶段 4 新增模块（T01；既有 11 个 `pub mod` / 12 组 `pub use` 一行不改）──
pub mod quant;
pub mod quant_review;

pub use quant::{
    atomic_write_json,
    build_cache_payload,
    build_dry_run_preview,
    build_signal,
    calculate_intensity_score,
    check_and_trigger_reports,
    check_macd_bearish_divergence,
    check_macd_bullish_divergence,
    // 函数
    describe_macd_divergence,
    emit_parity_artifact,
    format_backtest_stats,
    format_divergence_detail,
    format_history_text,
    format_volume_pulse,
    insert_quant_alert,
    intensity_score_for_signals,
    merge_signals_text,
    normalize_signal_name,
    parse_cache_payload,
    parse_report_time,
    push_reason_text,
    quant_alerts_log_integrity,
    rollback_push_state,
    run_quant_pipeline,
    scan_daily,
    scan_daily_snapshot,
    should_push_signal,
    sort_signals,
    volume_pulse,
    AuditInfo,
    BacktestStats,
    CacheValueKind,
    DailyScan,
    DebounceConfig,
    DivergenceDetail,
    // 类型
    DivergenceKind,
    DryRunPreview,
    HistoryEntry,
    MergeSignalItem,
    MergedAlert,
    ParsedCache,
    PipelineInput,
    PipelineOutput,
    // 与 `calc::PriceInfo` 同名，重导出层加别名避免 E0252（quant.rs 内类名不变）。
    PriceInfo as QuantPriceInfo,
    PushOutcome,
    PushReason,
    QuantAlertRecord,
    QuantLogIntegrity,
    ReportConfig,
    ReportDecision,
    ReportSkipReason,
    ReportType,
    SignalKey,
    SignalRecord,
    SignalState,
    VolumePulse,
    ALL_SIGNAL_NAMES,
    DAILY_CATEGORY,
    DAILY_TF,
    DEFAULT_COOLDOWN_SECONDS,
    DEFAULT_DAILY_REPORT_TIMES,
    DEFAULT_MIN_PUSH_SCORE,
    DEFAULT_REPORT_WINDOW_MINUTES,
    DEFAULT_SCAN_INTERVAL,
    DEFAULT_SCORE_THRESHOLD,
    KEY_SEPARATOR,
    LATEST_OK_WINDOW,
    MACD_FAST_PERIOD,
    MACD_HIST_COL_PREFIX,
    MACD_SIGNAL_PERIOD,
    MACD_SLOW_PERIOD,
    // 常量
    MACD_WINDOW,
    MIN_BARS_FOR_SCAN,
    MIN_BARS_FOR_SCORE,
    QUANT_ALERTS_LOG_TABLE,
    REPORT_MORNING_HOUR_CUTOFF,
    REPORT_TIME_RE,
    SCORE_CLAMP_MAX,
    SCORE_CLAMP_MIN,
    SCORE_WEIGHTS,
    SIGNAL_BB_SQUEEZE,
    SIGNAL_CACHE_EXPIRY_SECONDS,
    SIGNAL_COOLDOWN_MINUTES,
    SIGNAL_EMA_DEAD,
    SIGNAL_EMA_GOLDEN,
    SIGNAL_KDJ_DEAD,
    SIGNAL_KDJ_GOLDEN,
    SIGNAL_MACD_BOTTOM,
    SIGNAL_MACD_TOP,
    SIGNAL_OBV_ACCUM,
    SIGNAL_RSRS_EXTREME,
    SIGNAL_RSRS_STRONG,
    SIGNAL_VOL_PRICE_BOTTOM,
    SIGNAL_VOL_PRICE_TOP,
    TF_ORDER_DAILY,
    VOLUME_LOOKBACK,
    VOLUME_PULSE_MULTIPLIER,
    VOLUME_PULSE_TEXT_PREFIX,
};
pub use quant_review::{SignalReviewStore, SignalReviewSummary};

// ── 阶段 5：长尾模块（只追加 pub mod；pub use 重导出在收口统一追加）──
pub mod hk_codes;
pub mod hk_diff;
pub mod log_cleaner;
pub mod stage5_error;
pub mod update_install;
pub mod updater;
pub mod wave;
pub mod wave_prediction;
pub mod wave_report;

// ── P0-2 量化扫描：MACD 柱计算（逐值对齐 pandas_ta，golden 已由测试放行）──
// 只追加 pub mod；既有模块声明与 pub use 一行不改。通过 `stock_core::macd::*`
// 访问，避免与 quant.rs 已重导出的 MACD_* 常量同名冲突。
pub mod macd;

// ── P0-2 量化扫描：布林带位置描述（逐字对齐真源 get_bbands_position_desc）──
// 同上只追加 pub mod，通过 `stock_core::boll::*` 访问。
pub mod boll;

// 新版指标研究：确认摆点 + ATR 尺度、历史事件复盘、独立通知历史。
pub mod indicator_journal;
pub mod indicator_lab;

// 桌面推送通知（封单预警 / AI 解读）的统一历史，历史页与指标观察合并展示。
pub mod notification_journal;

// ── 阶段 6：AI 解读纯逻辑（桌面层新能力，无 Python 真源对应，不做 parity 对拍）──
// 只含纯函数（提示词构造 / 请求体组装 / 解析校验 / 文案排版），绝不发 HTTP；
// HTTP 客户端与触发编排在 stock-app/src/ai.rs。
pub mod ai;
pub use ai::{
    ai_toast_title, evidence_from_event, format_ai_body, normalize, parse_interpretation,
    request_body, user_prompt, AiBias, AiConfig, AiEvidence, AiInterpretation, AiParseError,
    NormalizedInterpretation, AI_RESPONSE_SCHEMA, DEFAULT_AI_ENDPOINT, DEFAULT_AI_MAX_TOKENS,
    DEFAULT_AI_MODEL, DEFAULT_AI_TIMEOUT_SECS, SYSTEM_PROMPT,
};
