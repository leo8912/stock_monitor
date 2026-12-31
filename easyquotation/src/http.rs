//! 极简 HTTP 层：共享连接池客户端 + 按源指定的字符集解码响应。
//!
//! Python 版（requests 库）会依据响应头自动选择编码，这里显式传入字符集
//! 提示（CharsetHint），优先使用响应声明的 charset，否则回落到提示值。

use std::sync::OnceLock;
use std::time::Duration;

use encoding_rs::GB18030;
use reqwest::{Client, Response};

use crate::error::{Error, Result};

pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/54.0.2840.100 Safari/537.36";

/// 默认请求超时（秒）
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;

/// 响应体大小上限（32 MiB）：超时只限制等待时间，此上限防止异常/恶意大响应耗尽内存
pub const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// 响应解码字符集提示
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharsetHint {
    Utf8,
    Gbk,
}

impl CharsetHint {
    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::Gbk => {
                // 新浪/腾讯通道实际声明 GB18030（GBK 超集），用 GB18030 解码更准
                let (s, _, _) = GB18030.decode(bytes);
                s.into_owned()
            }
        }
    }
}

/// 共享请求客户端
#[derive(Debug, Clone)]
pub struct Http {
    client: Client,
}

impl Http {
    /// 构造客户端。底层 reqwest::Client 由 `shared_client()` 进程级共享，
    /// 每个 `Http` 只克隆一个句柄（连接池共享），避免轮询刷新反复重建连接池。
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: shared_client()?.clone(),
        })
    }

    /// GET 请求并把响应解码为文本。
    ///
    /// `extra_headers` 会追加在客户端默认头之上（如新浪要求的 Referer）。
    pub async fn get_text(
        &self,
        url: &str,
        extra_headers: &[(&str, &str)],
        hint: CharsetHint,
    ) -> Result<String> {
        let resp = self
            .client
            .get(url)
            .headers(tuples_to_headers(extra_headers)?)
            .send()
            .await?
            .error_for_status()?;

        // Content-Length 预检：提前拒绝超大响应，避免无谓的流式读取
        if let Some(len) = resp.content_length() {
            if len > MAX_RESPONSE_BYTES as u64 {
                return Err(Error::Parse(format!(
                    "响应体过大：Content-Length={len}，上限={MAX_RESPONSE_BYTES}"
                )));
            }
        }

        let charset = declared_charset(&resp).unwrap_or(hint);
        // 流式读取并按块累加大小；30 秒超时只限时间，这里补上空间上限
        let mut resp = resp;
        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            push_limited(&mut buf, &chunk)?;
        }
        Ok(charset.decode(&buf))
    }

    /// 带重试的 GET（用于东财等会偶发截断/限流的分页接口）。
    ///
    /// `attempts` 为总尝试次数（≥1）；退避 200ms、400ms、800ms…
    pub async fn get_text_retry(
        &self,
        url: &str,
        extra_headers: &[(&str, &str)],
        hint: CharsetHint,
        attempts: u32,
    ) -> Result<String> {
        let attempts = attempts.max(1);
        let mut last_err = None;
        for i in 0..attempts {
            match self.get_text(url, extra_headers, hint).await {
                Ok(text) => return Ok(text),
                Err(e) => {
                    last_err = Some(e);
                    if i + 1 < attempts {
                        let backoff = 200u64 * (1 << i.min(4));
                        tokio::time::sleep(Duration::from_millis(backoff)).await;
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| Error::Parse("重试未执行".to_string())))
    }

    pub fn client(&self) -> &Client {
        &self.client
    }
}

/// 进程级共享的底层 reqwest 客户端（连接池复用，避免重复 TLS/建连开销）。
fn shared_client() -> Result<&'static Client> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let client = Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
        .gzip(true)
        .deflate(true)
        // 行情源（新浪/腾讯/东财/腾讯 K 线/集思录）均为国内接口，直连即可。
        // 2026-12-21 事故：启动时 Clash 系统代理开启，reqwest 建客户端时读一次
        // 系统代理并缓存；之后 Clash 退出、7897 端口关闭，长驻客户端仍往死端口
        // 发请求，全部行情 12s 超时显示「过期」。强制不走代理，Clash 开关不再影响。
        .no_proxy()
        .build()?;
    Ok(CLIENT.get_or_init(|| client))
}

fn tuples_to_headers(headers: &[(&str, &str)]) -> Result<reqwest::header::HeaderMap> {
    use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

    let mut map = HeaderMap::new();
    for (k, v) in headers {
        let name = HeaderName::from_bytes(k.as_bytes())
            .map_err(|e| Error::Parse(format!("无效 HTTP 头名 {k}: {e}")))?;
        let value = HeaderValue::from_str(v)
            .map_err(|e| Error::Parse(format!("无效 HTTP 头值 {k}: {e}")))?;
        map.insert(name, value);
    }
    Ok(map)
}

/// 把一个响应块追加到缓冲区；累计大小超过上限时返回错误。
fn push_limited(buf: &mut Vec<u8>, chunk: &[u8]) -> Result<()> {
    if buf.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
        return Err(Error::Parse(format!(
            "响应体过大：累计字节超过上限 {MAX_RESPONSE_BYTES}"
        )));
    }
    buf.extend_from_slice(chunk);
    Ok(())
}

/// 从响应头 Content-Type 中解析 charset（例如 "text/html; charset=GBK"）
fn declared_charset(resp: &Response) -> Option<CharsetHint> {
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?;
    for part in ct.split(';') {
        let part = part.trim();
        let Some(value) = part.strip_prefix("charset=") else {
            continue;
        };
        return match value.trim_matches('"').to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" => Some(CharsetHint::Utf8),
            "gbk" | "gb2312" | "gb18030" => Some(CharsetHint::Gbk),
            _ => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_body_size_limit() {
        let mut buf = vec![0u8; MAX_RESPONSE_BYTES - 4];
        assert!(push_limited(&mut buf, &[1, 2, 3, 4]).is_ok());
        assert_eq!(buf.len(), MAX_RESPONSE_BYTES);
        assert!(push_limited(&mut buf, &[5]).is_err(), "超过上限应报错");
    }

    #[test]
    fn push_limited_accumulates_and_decodes() {
        let mut buf = Vec::new();
        push_limited(&mut buf, b"hello").unwrap();
        push_limited(&mut buf, b" world").unwrap();
        assert_eq!(CharsetHint::Utf8.decode(&buf), "hello world");
    }
}
