//! UTC+8（北京时间）纯函数时间换算：全 workspace 唯一的日期 / 时刻来源。
//!
//! 无 chrono 依赖；算法原样抽自 `eastmoney.rs` 原有的 `today_ymd_cn()` +
//! `civil_from_days()` 与 `stock-app/src/app.rs` 原有的 `now_hhmm()`。
//! 生产函数只负责读系统时钟，本模块只做纯换算，便于离线逐值对拍。
//!
//! 输入域契约为 `0 <= secs <= i64::MAX`（调用方由 `SystemTime::as_secs()`
//! 转换而来，时钟异常时 `unwrap_or(0)` 退化为 0）。负 `secs` 的整除 / 取模
//! 语义与原先的 `u64` 不同，属有意边界，不进入离线对拍 golden。

/// 由 Unix epoch 秒换算 UTC+8 的 `YYYYMMDD`（16:00 UTC 起算次日）。
pub fn utc8_ymd_from_epoch_secs(secs: i64) -> String {
    // 16:00 UTC = 次日 00:00（北京时间）
    let bump: i64 = if secs % 86_400 >= 57_600 { 1 } else { 0 };
    let days = secs / 86_400 + bump;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}")
}

/// 由 Unix epoch 秒换算 UTC+8 的 `HH:MM`（等价 `(secs + 8*3600) % 86400`）。
pub fn hhmm_from_epoch_secs(secs: i64) -> String {
    let t = (secs + 8 * 3600) % 86_400;
    format!("{:02}:{:02}", t / 3600, t % 3600 / 60)
}

/// Howard Hinnant `civil_from_days`（1970-01-01 = 0），供 `eastmoney` 既有单测复用。
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let far = z + 719_468;
    let era = far / 146_097;
    let doe = far - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_19723_is_20240101() {
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
    }

    #[test]
    fn ymd_boundary_and_zero() {
        assert_eq!(utc8_ymd_from_epoch_secs(0), "19700101");
        assert_eq!(utc8_ymd_from_epoch_secs(57_599), "19700101");
        assert_eq!(utc8_ymd_from_epoch_secs(57_600), "19700102");
        assert_eq!(utc8_ymd_from_epoch_secs(57_601), "19700102");
        assert_eq!(utc8_ymd_from_epoch_secs(86_400), "19700102");
    }

    #[test]
    fn hhmm_boundary_and_zero() {
        assert_eq!(hhmm_from_epoch_secs(0), "08:00");
        assert_eq!(hhmm_from_epoch_secs(57_599), "23:59");
        assert_eq!(hhmm_from_epoch_secs(57_600), "00:00");
        assert_eq!(hhmm_from_epoch_secs(57_601), "00:00");
        assert_eq!(hhmm_from_epoch_secs(86_400), "08:00");
    }
}
