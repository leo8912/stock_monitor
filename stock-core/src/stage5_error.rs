//! 阶段 5 新增模块统一错误类型（不改动既有 `crate::error::Error`）。
//!
//! 只覆盖纯逻辑层的输入 / 编码 / 版本解析错误；`store.rs` 追加的访问函数
//! 沿用既有 `crate::error::Result<T>`，不引入本枚举。

/// 阶段 5 纯逻辑错误。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Stage5Error {
    /// GBK 编码表中不存在该字符（BAT 脚本模板用 GBK 字节落盘）。
    #[error("GBK 无法编码字符: {0}")]
    GbkUnmappable(char),
    /// PEP 440 版本串无法解析。
    #[error("PEP 440 版本串无法解析: {0}")]
    InvalidVersion(String),
    /// 输入不合法。
    #[error("输入不合法: {0}")]
    InvalidInput(String),
}

/// 阶段 5 纯逻辑返回值别名。
pub type Stage5Result<T> = std::result::Result<T, Stage5Error>;
