//! A27：跨 crate 一致性测试。
//!
//! 对拍基准是 `stock-core` 的 chrono UTC+8，**不是 Python 真源**（真源用本地时区、
//! 无 UTC+8 单一实现）。本组测试只覆盖固定 epoch 表，不读真实时钟、不联网。

use chrono::{FixedOffset, TimeZone, Utc};
use easyquotation::{hhmm_from_epoch_secs, utc8_ymd_from_epoch_secs};

fn cn() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+8 偏移有效")
}

/// 固定 epoch 表：0 / UTC 16:00 前后 1 秒 / 闰日 / 跨年 / 大整数 / 既有断言点。
const EPOCHS: &[i64] = &[
    0,
    57_599,
    57_600,
    57_601,
    86_400,
    1_709_136_000, // 2024-02-28 16:00 UTC = 北京 2024-02-29 00:00
    1_704_067_200, // 2024-01-01 00:00 UTC
    4_102_444_800, // 2100 年前后的大整数
    19_723 * 86_400,
];

fn expected(secs: i64) -> (String, String) {
    let dt = Utc
        .timestamp_opt(secs, 0)
        .single()
        .expect("固定 epoch 必须可解析")
        .with_timezone(&cn());
    (
        dt.format("%Y%m%d").to_string(),
        dt.format("%H:%M").to_string(),
    )
}

#[test]
fn utc8_ymd_epoch_zero() {
    assert_eq!(utc8_ymd_from_epoch_secs(0), "19700101");
    assert_eq!(utc8_ymd_from_epoch_secs(0), expected(0).0);
}

#[test]
fn utc8_ymd_before_1600utc() {
    let secs = 57_599;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), "19700101");
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn utc8_ymd_at_1600utc_boundary() {
    let secs = 57_600;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), "19700102");
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn utc8_ymd_after_1600utc() {
    let secs = 57_601;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), "19700102");
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn utc8_ymd_leap_day_20240229() {
    let secs = 1_709_136_000;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), "20240229");
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn utc8_ymd_year_cross() {
    let secs = 1_704_067_200;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), "20240101");
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn utc8_ymd_large_epoch() {
    let secs = 4_102_444_800;
    assert_eq!(utc8_ymd_from_epoch_secs(secs), expected(secs).0);
}

#[test]
fn hhmm_epoch_zero() {
    assert_eq!(hhmm_from_epoch_secs(0), "08:00");
    assert_eq!(hhmm_from_epoch_secs(0), expected(0).1);
}

#[test]
fn hhmm_epoch_1600utc() {
    assert_eq!(hhmm_from_epoch_secs(57_599), "23:59");
    assert_eq!(hhmm_from_epoch_secs(57_600), "00:00");
    assert_eq!(hhmm_from_epoch_secs(57_601), "00:00");
    assert_eq!(hhmm_from_epoch_secs(86_400), "08:00");
}

#[test]
fn hhmm_epoch_large() {
    let secs = 4_102_444_800;
    assert_eq!(hhmm_from_epoch_secs(secs), expected(secs).1);
}

#[test]
fn chrono_matches_all_fixed_epochs() {
    for &secs in EPOCHS {
        let (ymd, hhmm) = expected(secs);
        assert_eq!(
            utc8_ymd_from_epoch_secs(secs),
            ymd,
            "epoch={secs} 日期不一致"
        );
        assert_eq!(hhmm_from_epoch_secs(secs), hhmm, "epoch={secs} 时刻不一致");
    }
}
