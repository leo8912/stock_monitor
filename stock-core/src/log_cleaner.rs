//! 阶段 5 · 日志清理**决策逻辑**（对齐 `utils/log_cleaner.py:7-56`）。
//!
//! 零文件系统副作用：目录是否存在、目录条目、`now` 全部由调用方注入；
//! 本模块只返回「哪些文件应删 / 删除失败多少 / 跳过多少目录」的确定性决策，
//! 真正的删除动作由调用方按 `LogEntry::remove_ok` 执行。
//!
//! 【实读订正】真源 `:48-49` 的 `OSError` 分支只打 warning，
//! **不增加 `deleted_count`、不中断循环**；真源返回值只是成功删除数。
//! `oserror_count` 与 `skipped_dirs` 是 Rust 侧诊断字段，不进 golden 逐值比对。

/// S-157 注入的目录条目（替代 `os.listdir` / `os.path.isfile` / `os.path.getmtime`）。
#[derive(Debug, Clone, PartialEq)]
pub struct LogEntry {
    /// 条目名（真源 `filename`；不参与过滤，无扩展名过滤）。
    pub name: String,
    /// 是否为文件；`false` 表示目录，真源直接跳过（`:37-38`）。
    pub is_file: bool,
    /// 文件修改时间（epoch 秒，注入值替代 `os.path.getmtime`）。
    pub mtime_secs: f64,
    /// 删除是否成功；`false` 模拟 `os.remove` 抛 `OSError`（`:48-49`）。
    pub remove_ok: bool,
}

/// S-158 清理决策结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CleanOutcome {
    /// 成功删除的文件数（唯一真源返回值）。
    pub deleted_count: usize,
    /// 删除失败（`OSError`）计数，Rust 侧诊断字段。
    pub oserror_count: usize,
    /// 因是目录而跳过的条目数，Rust 侧诊断字段。
    pub skipped_dirs: usize,
}

/// S-159 删除阈值：`cutoff = now - days * 86400`（真源 `:29`）。
pub fn cutoff_secs(now_secs: f64, days_to_keep: i64) -> f64 {
    now_secs - (days_to_keep as f64) * 86_400.0
}

/// S-160 `clean_old_logs` 决策（真源 `:23-56`）。
///
/// 目录不存在 → 全 0（`:24-26`）；只处理 `is_file` 条目（`:38`）；
/// 只有 `mtime_secs < cutoff` 才删（`:43`）；删除失败记 `oserror_count`
/// 但**不计入** `deleted_count` 且不中断循环（`:48-49`）。
/// 无扩展名过滤、不删除目录。
pub fn clean_old_logs(
    dir_exists: bool,
    days_to_keep: i64,
    now_secs: f64,
    entries: &[LogEntry],
) -> CleanOutcome {
    if !dir_exists {
        return CleanOutcome::default();
    }
    let cutoff = cutoff_secs(now_secs, days_to_keep);
    let mut outcome = CleanOutcome::default();
    for entry in entries {
        if !entry.is_file {
            outcome.skipped_dirs += 1;
            continue;
        }
        if entry.mtime_secs < cutoff {
            if entry.remove_ok {
                outcome.deleted_count += 1;
            } else {
                outcome.oserror_count += 1;
            }
        }
    }
    outcome
}
