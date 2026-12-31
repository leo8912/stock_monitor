#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("数据库错误: {0}")]
    Store(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
