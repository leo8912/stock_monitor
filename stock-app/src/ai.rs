//! 盘中封单提醒的 AI 解读（阶段 6 薄 IO 层）。
//!
//! 规则提醒（弹窗）照旧由 `app::StockApp` 发出；本模块只在提醒发出后派一个后台线程，
//! 把同一份**盘面证据**（不含账户信息）交给本机 OpenAI 兼容端点，拿到结构化解读后
//! 再用托盘气泡追加第二条「🤖 AI解读」通知。任何失败（端点不可达、超时、空正文、
//! JSON 不合法）只写 trace.log，绝不影响原提醒。纯逻辑（请求体 / 解析 / 归一化 / 排版）
//! 全部在 `stock-core::ai`，这里只做 HTTP 与线程。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use stock_core::{
    ai_toast_title, evidence_from_event, format_ai_body, parse_interpretation, request_body,
    AiConfig, NormalizedInterpretation, SealAlertEvent,
};

use crate::config::AppConfig;

/// 同股同 kind 的 AI 解读冷却（秒）：规则提醒每条都弹，AI 解读最多 10 分钟一次。
pub const AI_COOLDOWN_SECS: u64 = 600;
/// 冷却表最多保留的条目数（防止长期运行无限增长）。
const COOLDOWN_CAP: usize = 512;
/// TCP 连接超时（秒）；读取/写入沿用 `AiConfig::timeout_secs`。
const CONNECT_TIMEOUT_SECS: u64 = 5;

static AI_COOLDOWN: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

fn cooldown_map() -> &'static Mutex<HashMap<String, Instant>> {
    AI_COOLDOWN.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 同股同 kind 冷却判定：未冷却（或首次）返回 true 并记下本次时间；冷却中返回 false。
pub fn should_interpret(code: &str, kind: &str, now: Instant, cooldown: Duration) -> bool {
    let mut map = cooldown_map()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = format!("{code}|{kind}");
    if let Some(last) = map.get(&key) {
        if now.saturating_duration_since(*last) < cooldown {
            return false;
        }
    }
    map.insert(key, now);
    if map.len() > COOLDOWN_CAP {
        map.retain(|_, t| now.saturating_duration_since(*t) < cooldown);
    }
    true
}

/// 从 AppConfig 的 `ai_*` 字段构造调用参数（空值回退 stock-core 默认）。
pub fn ai_config_from(app_cfg: &AppConfig) -> AiConfig {
    let mut cfg = AiConfig::default();
    let endpoint = app_cfg.ai_endpoint.trim();
    if !endpoint.is_empty() {
        cfg.endpoint = endpoint.to_string();
    }
    let model = app_cfg.ai_model.trim();
    if !model.is_empty() {
        cfg.model = model.to_string();
    }
    cfg
}

/// 解析后的端点：host（IPv6 不带方括号）、port、路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// 把配置里的端点根（如 `http://127.0.0.1:47831/v1`）解析成可直接发请求的三元组。
/// 只接受 `http://`；路径为空、`/` 或不以 `/chat/completions` 结尾时自动补全。
pub fn parse_endpoint(raw: &str) -> Result<Endpoint, String> {
    let raw = raw.trim();
    let rest = raw
        .strip_prefix("http://")
        .ok_or_else(|| format!("AI 端点仅支持 http://：{raw}"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err(format!("AI 端点缺少主机名：{raw}"));
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (h, tail) = v6
                .split_once(']')
                .ok_or_else(|| format!("AI 端点 IPv6 缺少 ]：{raw}"))?;
            let port = match tail.strip_prefix(':') {
                Some(p) => p
                    .parse::<u16>()
                    .map_err(|e| format!("AI 端点端口非法：{e}"))?,
                None if tail.is_empty() => 80,
                None => return Err(format!("AI 端点主机格式非法：{raw}")),
            };
            (h.to_string(), port)
        }
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|e| format!("AI 端点端口非法：{e}"))?,
            ),
            None => (authority.to_string(), 80),
        },
    };
    if host.is_empty() {
        return Err(format!("AI 端点缺少主机名：{raw}"));
    }
    let mut path = path.to_string();
    if path.is_empty() || path == "/" {
        path = "/chat/completions".to_string();
    } else if path.ends_with('/') {
        path.push_str("chat/completions");
    } else if !path.ends_with("/chat/completions") {
        path.push_str("/chat/completions");
    }
    Ok(Endpoint { host, port, path })
}

/// 发一次 `/chat/completions` 请求并返回 `choices[0].message.content` 正文。
/// 阻塞调用：连接超时 [`CONNECT_TIMEOUT_SECS`]，读写超时 `cfg.timeout_secs`。
pub fn chat(cfg: &AiConfig, body: &serde_json::Value) -> Result<String, String> {
    let ep = parse_endpoint(&cfg.endpoint)?;
    let payload = serde_json::to_vec(body).map_err(|e| format!("AI 请求体序列化失败：{e}"))?;
    let timeout = Duration::from_secs(cfg.timeout_secs.max(1));
    let connect_timeout = Duration::from_secs(CONNECT_TIMEOUT_SECS).min(timeout);
    let addr = (ep.host.as_str(), ep.port)
        .to_socket_addrs()
        .map_err(|e| format!("AI 端点 {}:{} 解析失败：{e}", ep.host, ep.port))?
        .next()
        .ok_or_else(|| format!("AI 端点 {}:{} 没有可用地址", ep.host, ep.port))?;
    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|e| format!("连接 AI 端点失败 {addr}：{e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let host_header = if ep.port == 80 {
        ep.host.clone()
    } else {
        format!("{}:{}", ep.host, ep.port)
    };
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: {host_header}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ep.path,
        payload.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(&payload))
        .map_err(|e| format!("发送 AI 请求失败：{e}"))?;
    let _ = stream.flush();
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("读取 AI 响应失败：{e}")),
        }
    }
    let value = parse_http_response(&raw)?;
    extract_content(&value)
}

/// 解析 HTTP/1.1 响应（只要求 200 + JSON 正文；支持 Content-Length 与 chunked）。
pub fn parse_http_response(raw: &[u8]) -> Result<serde_json::Value, String> {
    let split = find_bytes(raw, b"\r\n\r\n").ok_or_else(|| "AI 响应缺少 HTTP 头".to_string())?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("AI 响应状态行非法：{status_line}"))?;
    if status != 200 {
        let snippet: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(format!("AI 端点返回 HTTP {status}：{snippet}"));
    }
    let mut chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        } else if k == "content-length" {
            content_length = v.parse::<usize>().ok();
        }
    }
    if chunked {
        body = decode_chunked(&body)?;
    } else if let Some(len) = content_length {
        if body.len() > len {
            body.truncate(len);
        }
    }
    serde_json::from_slice(&body).map_err(|e| format!("AI 响应不是合法 JSON：{e}"))
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end =
            find_bytes(data, b"\r\n").ok_or_else(|| "AI 响应 chunked 缺少块头".to_string())?;
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size_part = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_part, 16)
            .map_err(|_| format!("AI 响应 chunked 块大小非法：{size_part}"))?;
        data = &data[line_end + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size {
            return Err("AI 响应 chunked 被截断".to_string());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    Ok(out)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// 从 OpenAI 兼容响应里取 `choices[0].message.content`；空正文视为失败（思考型模型
/// token 预算不够时会返回空 content，需要报错而不是弹空通知）。
pub fn extract_content(value: &serde_json::Value) -> Result<String, String> {
    if let Some(err) = value.get("error") {
        return Err(format!("AI 端点返回错误：{err}"));
    }
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if content.is_empty() {
        let reason = value
            .pointer("/choices/0/finish_reason")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        return Err(format!("AI 模型返回空正文（finish_reason={reason}）"));
    }
    Ok(content.to_string())
}

/// 完整链路（阻塞）：事件 + 当时的现价/涨跌幅 → 证据 → 请求 → 解析归一化。
pub fn interpret_event(
    app_cfg: &AppConfig,
    event: &SealAlertEvent,
    price: Option<f64>,
    change_pct: Option<f64>,
) -> Result<NormalizedInterpretation, String> {
    let cfg = ai_config_from(app_cfg);
    let evidence = evidence_from_event(event, price, change_pct);
    let body = request_body(&evidence, &cfg);
    let content = chat(&cfg, &body)?;
    parse_interpretation(&content).map_err(|e| e.to_string())
}

/// 规则提醒发出后调用：开关关闭 / 同股同 kind 冷却中直接返回；否则派后台线程，
/// 成功后追加第二条托盘通知，失败只记 trace.log。绝不阻塞 UI 线程。
pub fn spawn_interpret(
    app_cfg: &AppConfig,
    event: &SealAlertEvent,
    price: Option<f64>,
    change_pct: Option<f64>,
) {
    if !app_cfg.ai_interpret_enabled {
        return;
    }
    let kind = event.kind.as_str().to_string();
    let now = Instant::now();
    if !should_interpret(
        &event.code,
        &kind,
        now,
        Duration::from_secs(AI_COOLDOWN_SECS),
    ) {
        return;
    }
    let app_cfg = app_cfg.clone();
    let event = event.clone();
    let log_code = event.code.clone();
    let log_kind = kind.clone();
    let code = event.code.clone();
    let name = event.name.clone();
    let started = Instant::now();
    let spawned = std::thread::Builder::new()
        .name("ai-interpret".to_string())
        .spawn(move || {
            let elapsed = || started.elapsed().as_millis();
            match interpret_event(&app_cfg, &event, price, change_pct) {
                Ok(result) => {
                    let title = ai_toast_title(&code, &name);
                    let body = format_ai_body(&result);
                    crate::trace_log(&format!(
                        "ai interpret ok: code={code} kind={kind} elapsed_ms={} bias={}",
                        elapsed(),
                        result.bias.label()
                    ));
                    show_ai_toast(&title, &body);
                    crate::app::record_push_history(
                        stock_core::notification_journal::PushKind::AiInterpret,
                        &code,
                        &name,
                        &title,
                        &body,
                    );
                }
                Err(e) => {
                    crate::trace_log(&format!(
                        "ai interpret failed: code={code} kind={kind} elapsed_ms={} err={e}",
                        elapsed()
                    ));
                }
            }
        });
    if let Err(e) = spawned {
        crate::trace_log(&format!(
            "ai interpret spawn failed: code={log_code} kind={log_kind} err={e}"
        ));
    }
}

#[cfg(windows)]
fn show_ai_toast(title: &str, body: &str) {
    crate::taskbar::show_seal_alert(title, body);
}

#[cfg(not(windows))]
fn show_ai_toast(title: &str, body: &str) {
    eprintln!("{title}\n{body}");
}

/// 解析行情涨跌幅文本（`calc::format_change` 产出的 `"+6.35%"`，行内还带尾随空格）为百分数值。
pub fn parse_change_pct(text: &str) -> Option<f64> {
    let t = text.trim();
    let t = t.strip_suffix('%').map(str::trim).unwrap_or(t);
    if t.is_empty() || t == "--" || t == "-" {
        return None;
    }
    let v = t.parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

/// 波浪分析弹窗的「AI 解读」：读取点击时的 AI 开关与端点，返回已排版的正文。
/// 阻塞调用，只能在后台线程里跑。
pub fn interpret_wave(evidence: &stock_core::ai::WaveAiEvidence) -> Result<String, String> {
    let app_cfg = crate::config::load();
    if !app_cfg.ai_interpret_enabled {
        return Err("AI 解读已在设置中关闭".to_string());
    }
    let cfg = ai_config_from(&app_cfg);
    let body = stock_core::ai::wave_ai_request_body(evidence, &cfg);
    let content = chat(&cfg, &body)?;
    let note = stock_core::ai::parse_ai_note(&content).map_err(|e| e.to_string())?;
    Ok(stock_core::ai::format_ai_note(&note))
}

/// 指标观察弹窗的「AI 解读」：读取点击时的 AI 开关与端点，返回已排版的正文。
/// 阻塞调用，只能在后台线程里跑。
pub fn interpret_indicator(
    evidence: &stock_core::ai::IndicatorAiEvidence,
) -> Result<String, String> {
    let app_cfg = crate::config::load();
    if !app_cfg.ai_interpret_enabled {
        return Err("AI 解读已在设置中关闭".to_string());
    }
    let cfg = ai_config_from(&app_cfg);
    let body = stock_core::ai::indicator_ai_request_body(evidence, &cfg);
    let content = chat(&cfg, &body)?;
    let note = stock_core::ai::parse_ai_note(&content).map_err(|e| e.to_string())?;
    Ok(stock_core::ai::format_ai_note(&note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_endpoint_appends_chat_completions() {
        let ep = parse_endpoint("http://127.0.0.1:47831/v1").unwrap();
        assert_eq!(ep.host, "127.0.0.1");
        assert_eq!(ep.port, 47831);
        assert_eq!(ep.path, "/v1/chat/completions");

        let ep = parse_endpoint("http://127.0.0.1:47831/v1/").unwrap();
        assert_eq!(ep.path, "/v1/chat/completions");

        let ep = parse_endpoint("http://localhost").unwrap();
        assert_eq!(ep.host, "localhost");
        assert_eq!(ep.port, 80);
        assert_eq!(ep.path, "/chat/completions");

        let ep = parse_endpoint("http://127.0.0.1:47831/v1/chat/completions").unwrap();
        assert_eq!(ep.path, "/v1/chat/completions");

        assert!(parse_endpoint("https://127.0.0.1/v1").is_err());
        assert!(parse_endpoint("http://").is_err());
        assert!(parse_endpoint("http://host:notaport/v1").is_err());
        assert!(parse_endpoint("127.0.0.1:47831/v1").is_err());
    }

    #[test]
    fn parse_change_pct_handles_signs_spaces_and_missing() {
        assert_eq!(parse_change_pct("+6.35% "), Some(6.35));
        assert_eq!(parse_change_pct("-2.10% "), Some(-2.1));
        assert_eq!(parse_change_pct("0.00%"), Some(0.0));
        assert_eq!(parse_change_pct("--"), None);
        assert_eq!(parse_change_pct(""), None);
        assert_eq!(parse_change_pct("abc%"), None);
        assert_eq!(parse_change_pct("NaN%"), None);
    }

    #[test]
    fn should_interpret_cooldown_is_per_code_and_kind() {
        let t0 = Instant::now();
        let cd = Duration::from_secs(AI_COOLDOWN_SECS);
        assert!(should_interpret("t27a600000", "SEAL_DECAY", t0, cd));
        assert!(!should_interpret(
            "t27a600000",
            "SEAL_DECAY",
            t0 + Duration::from_secs(599),
            cd
        ));
        // 同股不同 kind 各自计算冷却。
        assert!(should_interpret(
            "t27a600000",
            "OPEN_BOARD",
            t0 + Duration::from_secs(1),
            cd
        ));
        // 不同股票互不影响。
        assert!(should_interpret(
            "t27a600001",
            "SEAL_DECAY",
            t0 + Duration::from_secs(1),
            cd
        ));
        // 冷却到点后可以再次解读。
        assert!(should_interpret(
            "t27a600000",
            "SEAL_DECAY",
            t0 + Duration::from_secs(AI_COOLDOWN_SECS),
            cd
        ));
    }

    #[test]
    fn extract_content_reads_assistant_message() {
        let v = serde_json::json!({"choices": [{"message": {"role": "assistant", "content": " {\"conclusion\": \"ok\"} "}, "finish_reason": "stop"}]});
        let content = extract_content(&v).unwrap();
        assert!(content.starts_with('{') && content.ends_with('}'));
    }

    #[test]
    fn extract_content_rejects_empty_and_error_envelopes() {
        let v = serde_json::json!({"choices": [{"message": {"content": ""}, "finish_reason": "length"}]});
        let err = extract_content(&v).unwrap_err();
        assert!(err.contains("空正文") && err.contains("length"));
        let v = serde_json::json!({"error": {"message": "boom"}});
        assert!(extract_content(&v).unwrap_err().contains("boom"));
    }

    #[test]
    fn parse_http_response_handles_content_length() {
        let body = "{\"choices\":[]}";
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}TRAILING",
            body.len(),
            body
        );
        let v = parse_http_response(raw.as_bytes()).unwrap();
        assert!(v.get("choices").is_some());
    }

    #[test]
    fn parse_http_response_handles_chunked() {
        let chunk = "{\"choices\":[{\"message\":{\"content\":\"hi\"}}]}";
        let (a, b) = chunk.split_at(10);
        let raw = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            a.len(),
            a,
            b.len(),
            b
        );
        let v = parse_http_response(raw.as_bytes()).unwrap();
        assert_eq!(extract_content(&v).unwrap(), "hi");
    }

    #[test]
    fn parse_http_response_reports_non_200_status() {
        let raw = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\n\r\nboom";
        let err = parse_http_response(raw.as_bytes()).unwrap_err();
        assert!(err.contains("500") && err.contains("boom"));
    }
}
