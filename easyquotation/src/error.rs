#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HTTP 请求失败: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON 解析失败: {0}")]
    Json(#[from] serde_json::Error),

    #[error("响应解析失败: {0}")]
    Parse(String),

    #[error("未知数据源: {0}")]
    UnknownSource(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
