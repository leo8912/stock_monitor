//! 统计推送消息格式化、payload 构造与通道选择（阶段 3 / S3-04）。
//!
//! 对齐 Python 真源：
//! - `services/dark_trade/formatter.py::format_dark_trade_stats_message`（逐字符模板）
//! - `services/notifier.py::dispatch_custom_message` 的正文清洗与两个请求体
//! - `services/dark_trade/pusher.py` 的标题常量
//!
//! # 硬约束（H4 / Q3 / C2）
//! 本模块**只含纯函数**：**绝不发 HTTP**、不硬编码 / 读取 / 落盘任何凭据、
//! 不引入任何网络客户端。`PushConfig` 只含 `bool` 与模式名，不含凭据值；
//! `build_app_payload` 的 `agent_id` 是显式纯参数（dry-run 传 `""`）。
//! 真实外发（S3-11）顺延。

use chrono::NaiveDate;
use serde_json::{json, Value};

use crate::dark::DarkTradeStats;

/// 对齐 `pusher.py:29` 的推送标题
pub const PUSH_TITLE: &str = "📊 暗盘资金统计";

/// 逐字符对齐 `formatter.py::format_dark_trade_stats_message`（17-58 行）。
///
/// 模板要点：标题 `📊 暗盘资金统计 (YYYY-MM-DD)`；空行；【全市场概览】3 行
/// （合计净流入 `万/10000` = 亿元，`:.2f`）；空行 + 【自选股暗盘明细】
/// （无论有无自选股都有）；watchlist 非空时输出固定表头与逐行明细，否则「（无自选股）」。
/// `lines.join("\n")`，**末尾无换行**。
pub fn format_dark_stats_message(stats: &DarkTradeStats) -> String {
    let market = &stats.market_summary;
    let mut lines: Vec<String> = vec![
        format!("📊 暗盘资金统计 ({})", display_date(&stats.date)),
        String::new(),
        "【全市场概览】".to_string(),
        format!("• 近3日净流入股票数：{} 只", market.inflow_3day_count),
        format!("• 近5日流入天数>3天：{} 只", market.inflow_5day_gt3_count),
        format!(
            "• 合计净流入金额：{:.2} 亿元",
            market.total_inflow_wan / 10000.0
        ),
        String::new(),
        "【自选股暗盘明细】".to_string(),
    ];

    if stats.watchlist_details.is_empty() {
        lines.push("（无自选股）".to_string());
    } else {
        lines.push("代码    名称    3日净流入(万)  5日流入天数  合计流入(万)".to_string());
        for item in &stats.watchlist_details {
            // 名称按字符截断（>6 字 → 前 6 字符 + ".."），再按字符数左对齐补空格到 8
            let name = pad_right_chars(&truncate_name_chars(&item.name), 8);
            // `>= 0` 含 0，与 Python 一致；数值格式 `{:.2}` 补零（勿与 py_round_str 混用）
            let sign_3day = if item.inflow_3day_wan >= 0.0 { "+" } else { "" };
            let sign_total = if item.total_inflow_wan >= 0.0 {
                "+"
            } else {
                ""
            };
            lines.push(format!(
                "{}  {}  {}{:.2}      {}天        {}{:.2}",
                item.code,
                name,
                sign_3day,
                item.inflow_3day_wan,
                item.inflow_5day_count,
                sign_total,
                item.total_inflow_wan
            ));
        }
    }

    lines.join("\n")
}

/// PRD S3-04 命名别名（QA 按任一名比对均可命中）。
pub use self::format_dark_stats_message as format_dark_trade_message;

/// 日期 `"YYYYMMDD"` → `"YYYY-MM-DD"`；解析失败回退原串（对齐 `formatter.py:21-25`）。
pub fn display_date(date: &str) -> String {
    match NaiveDate::parse_from_str(date, "%Y%m%d") {
        Ok(d) => d.format("%Y-%m-%d").to_string(),
        Err(_) => date.to_string(),
    }
}

/// 名称按**字符**截断：`len > 6` → 前 6 字符 + `".."`（对齐 `formatter.py:43`）。
/// 禁止按字节切片。
pub fn truncate_name_chars(name: &str) -> String {
    if name.chars().count() > 6 {
        let head: String = name.chars().take(6).collect();
        format!("{head}..")
    } else {
        name.to_string()
    }
}

/// 按**字符数**左对齐补空格到 `width`（对齐 Python `f"{name:<8}"`），禁止按字节。
pub fn pad_right_chars(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + (width - len));
    out.push_str(s);
    out.push_str(&" ".repeat(width - len));
    out
}

/// 剥离 `<[^>]+>` 标签（手写状态机，不引入 regex crate）。
///
/// 对齐 `re.sub(r"<[^>]+>", "", text)`：`<` 后需至少一个非 `>` 字符，再遇 `>` 结束；
/// `<>` 等不成标签的片段原样保留。
fn strip_html_tags(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '<' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '>' {
                j += 1;
            }
            if j < chars.len() && j > i + 1 {
                // 命中 <...>，整段跳过
                i = j + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// 去掉行首 `#+` 后跟至少一个空白（对齐 `re.sub(r"^#+\s+", "", flags=MULTILINE)`）。
/// 逐行处理、保留换行；行内空白含空格 / 制表符 / 垂直制表符 / 换页符。
fn strip_heading_prefix(line: &str) -> String {
    let Some(rest) = line.strip_prefix('#') else {
        return line.to_string();
    };
    let rest = rest.trim_start_matches('#');
    let mut cut = 0usize;
    for (i, ch) in rest.char_indices() {
        if matches!(ch, ' ' | '\t' | '\x0b' | '\x0c') {
            cut = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if cut == 0 {
        line.to_string()
    } else {
        rest[cut..].to_string()
    }
}

/// 对齐 `notifier.py:458-465` 正文清洗（手写状态机，**不引入 regex crate**）：
/// ① 若含 `<` 且 `>`：剥离 `<...>` 标签、`&nbsp;` → 空格、整体 `.trim()`
/// ② 去掉所有 `**`
/// ③ 逐行去掉行首 `#+` 后跟至少一个空白
pub fn clean_dispatch_text(content: &str) -> String {
    let mut text = content.to_string();
    if text.contains('<') && text.contains('>') {
        text = strip_html_tags(&text)
            .replace("&nbsp;", " ")
            .trim()
            .to_string();
    }
    let no_bold = text.replace("**", "");
    let mut out = String::with_capacity(no_bold.len());
    for line in no_bold.split_inclusive('\n') {
        out.push_str(&strip_heading_prefix(line));
    }
    out
}

/// 对齐 `notifier.py:467-468` 的 Webhook 请求体（**仅构造，不发送**）：
/// `{"msgtype":"text","text":{"content":"【title】\n\n<clean_dispatch_text(content)>"}}`
pub fn build_webhook_payload(title: &str, content: &str) -> Value {
    json!({
        "msgtype": "text",
        "text": {
            "content": format!("【{title}】\n\n{}", clean_dispatch_text(content))
        }
    })
}

/// 对齐 `notifier.py:135-141` 的企业自建应用请求体（**仅构造，不发送**）：
/// `{"touser":"@all","msgtype":"text","agentid":agent_id,
///   "text":{"content":"<title>\n\n<content.replace(\"**\",\"\")>"},"safe":0}`
///
/// `agent_id` 为显式纯参数，dry-run 传 `""`；不从任何配置读取凭据。
pub fn build_app_payload(title: &str, description: &str, agent_id: &str) -> Value {
    json!({
        "touser": "@all",
        "msgtype": "text",
        "agentid": agent_id,
        "text": {
            "content": format!("{title}\n\n{}", description.replace("**", ""))
        },
        "safe": 0
    })
}

/// 推送通道（本轮只做静态选择，不模拟「app 发送失败回退 webhook」——那需要网络结果，
/// 顺延 S3-11）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushChannel {
    App,
    Webhook,
    Disabled,
}

/// 通道选择（纯函数，零网络、不接触任何凭据值）。
/// `!push_enabled → Disabled`；`prefer_app → App`；`has_webhook → Webhook`；否则 `Disabled`。
///
/// 对齐 `dispatch_custom_message:434`（`push_mode=="app"` 或存在 corpsecret → app 优先）
/// 与 `:448`（webhook 兜底）。
pub fn choose_channel(push_enabled: bool, prefer_app: bool, has_webhook: bool) -> PushChannel {
    if !push_enabled {
        return PushChannel::Disabled;
    }
    if prefer_app {
        return PushChannel::App;
    }
    if has_webhook {
        return PushChannel::Webhook;
    }
    PushChannel::Disabled
}

/// PRD 名薄封装：`PushConfig` **只含布尔/模式标记，不含任何凭据字符串**（H4）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PushConfig {
    pub push_enabled: bool,
    /// 仅 `"app"` / `"webhook"` / None，值本身不是凭据
    pub push_mode: Option<String>,
    /// 由调用方从 `Option<String>` 推导（`is_some()`），本轮 CLI 恒传 false
    pub has_app_credentials: bool,
    pub has_webhook: bool,
}

/// PRD 名：从 `PushConfig` 选择通道（app 优先 / webhook 兜底）。
pub fn select_channel(cfg: &PushConfig) -> PushChannel {
    let prefer_app = cfg.push_mode.as_deref() == Some("app") || cfg.has_app_credentials;
    choose_channel(cfg.push_enabled, prefer_app, cfg.has_webhook)
}

/// 统一 payload 入口（派单名）：按通道分派到 `build_webhook_payload` / `build_app_payload`；
/// `Disabled → None`。`agent_id` 为显式纯参数，dry-run 传 `""`，不从配置读取凭据。
pub fn build_payload(
    channel: PushChannel,
    title: &str,
    content: &str,
    agent_id: &str,
) -> Option<Value> {
    match channel {
        PushChannel::Disabled => None,
        PushChannel::App => Some(build_app_payload(title, content, agent_id)),
        PushChannel::Webhook => Some(build_webhook_payload(title, content)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dark::{MarketSummary, WatchlistDetail};

    fn fixture_stats() -> DarkTradeStats {
        DarkTradeStats {
            market_summary: MarketSummary {
                inflow_3day_count: 3,
                inflow_5day_gt3_count: 2,
                total_inflow_wan: 12345.678,
            },
            watchlist_details: vec![
                WatchlistDetail {
                    code: "600519".to_string(),
                    name: "贵州茅台酒股份".to_string(),
                    inflow_3day_wan: 123.456,
                    inflow_5day_count: 4,
                    total_inflow_wan: 234.5,
                },
                WatchlistDetail {
                    code: "000001".to_string(),
                    name: "平安银行".to_string(),
                    inflow_3day_wan: -50.0,
                    inflow_5day_count: 2,
                    total_inflow_wan: -80.25,
                },
                WatchlistDetail {
                    code: "600036".to_string(),
                    name: "招商银行股份有限公司".to_string(),
                    inflow_3day_wan: 0.0,
                    inflow_5day_count: 0,
                    total_inflow_wan: 0.0,
                },
            ],
            date: "20261106".to_string(),
        }
    }

    #[test]
    fn message_exact_with_watchlist() {
        // 与 Python `formatter.format_dark_trade_stats_message` 逐字符一致（golden 由
        // scripts/gen_stage3_golden.py 用同一 FIXTURE 生成）；末尾无换行。
        let expected = concat!(
            "📊 暗盘资金统计 (2026-11-06)\n",
            "\n",
            "【全市场概览】\n",
            "• 近3日净流入股票数：3 只\n",
            "• 近5日流入天数>3天：2 只\n",
            "• 合计净流入金额：1.23 亿元\n",
            "\n",
            "【自选股暗盘明细】\n",
            "代码    名称    3日净流入(万)  5日流入天数  合计流入(万)\n",
            "600519  贵州茅台酒股..  +123.46      4天        +234.50\n",
            "000001  平安银行      -50.00      2天        -80.25\n",
            "600036  招商银行股份..  +0.00      0天        +0.00",
        );
        assert_eq!(format_dark_stats_message(&fixture_stats()), expected);
        // PRD 别名命中同一实现
        assert_eq!(format_dark_trade_message(&fixture_stats()), expected);
    }

    #[test]
    fn message_exact_empty_watchlist() {
        let mut stats = fixture_stats();
        stats.watchlist_details.clear();
        let expected = concat!(
            "📊 暗盘资金统计 (2026-11-06)\n",
            "\n",
            "【全市场概览】\n",
            "• 近3日净流入股票数：3 只\n",
            "• 近5日流入天数>3天：2 只\n",
            "• 合计净流入金额：1.23 亿元\n",
            "\n",
            "【自选股暗盘明细】\n",
            "（无自选股）",
        );
        assert_eq!(format_dark_stats_message(&stats), expected);
    }

    #[test]
    fn message_date_parse_fallback() {
        let mut stats = fixture_stats();
        stats.date = "not-a-date".to_string();
        stats.watchlist_details.clear();
        let msg = format_dark_stats_message(&stats);
        assert!(msg.starts_with("📊 暗盘资金统计 (not-a-date)\n"));
        assert_eq!(display_date("20261106"), "2026-11-06");
        assert_eq!(display_date("2026-1-6"), "2026-1-6");
        assert_eq!(display_date(""), "");
    }

    #[test]
    fn truncate_name_chars_cjk() {
        assert_eq!(truncate_name_chars("平安银行"), "平安银行");
        assert_eq!(truncate_name_chars("贵州茅台"), "贵州茅台");
        assert_eq!(truncate_name_chars("贵州茅台酒股份"), "贵州茅台酒股..");
        assert_eq!(truncate_name_chars("ABCDEFG"), "ABCDEF..");
        assert_eq!(truncate_name_chars(""), "");
    }

    #[test]
    fn pad_right_chars_cjk() {
        // Python f"{name:<8}" 按码点数补空格，中文一个字符算 1
        assert_eq!(pad_right_chars("平安银行", 8), "平安银行    ");
        assert_eq!(pad_right_chars("ABC", 8), "ABC     ");
        assert_eq!(pad_right_chars("12345678", 8), "12345678");
        assert_eq!(pad_right_chars("123456789", 8), "123456789");
        assert_eq!(pad_right_chars("贵州茅台酒股..", 8), "贵州茅台酒股..");
    }

    #[test]
    fn clean_dispatch_text_html_bold_heading() {
        let input = "<b>**股价**</b>&nbsp;上涨\n## 小结\n#无空格标题\n正文";
        assert_eq!(
            clean_dispatch_text(input),
            "股价 上涨\n小结\n#无空格标题\n正文"
        );
        // 无 HTML 标签时不 trim（只去 ** 与行首标题）
        assert_eq!(clean_dispatch_text("  **加粗**  "), "  加粗  ");
        // 孤立 <> 不成标签，原样保留
        assert_eq!(clean_dispatch_text("<>保留"), "<>保留");
    }

    #[test]
    fn choose_channel_app_preferred() {
        assert_eq!(choose_channel(true, true, true), PushChannel::App);
        assert_eq!(choose_channel(true, true, false), PushChannel::App);
    }

    #[test]
    fn choose_channel_webhook_fallback() {
        assert_eq!(choose_channel(true, false, true), PushChannel::Webhook);
    }

    #[test]
    fn choose_channel_disabled() {
        assert_eq!(choose_channel(false, true, true), PushChannel::Disabled);
        assert_eq!(choose_channel(true, false, false), PushChannel::Disabled);
    }

    #[test]
    fn build_webhook_payload_structure() {
        let payload = build_webhook_payload("📊 暗盘资金统计", "**加粗**\n# 标题\n内容");
        assert_eq!(payload["msgtype"], "text");
        assert_eq!(
            payload["text"]["content"],
            "【📊 暗盘资金统计】\n\n加粗\n标题\n内容"
        );
        assert_eq!(payload.as_object().map(|m| m.len()), Some(2));
        // select_channel 的 app 优先路径
        let cfg = PushConfig {
            push_enabled: true,
            push_mode: Some("app".to_string()),
            has_app_credentials: false,
            has_webhook: true,
        };
        assert_eq!(select_channel(&cfg), PushChannel::App);
        let cfg2 = PushConfig {
            push_mode: None,
            has_app_credentials: true,
            ..cfg
        };
        assert_eq!(select_channel(&cfg2), PushChannel::App);
    }

    #[test]
    fn build_app_payload_structure() {
        let payload = build_app_payload("标题", "**说明**\n内容", "");
        assert_eq!(payload["touser"], "@all");
        assert_eq!(payload["msgtype"], "text");
        assert_eq!(payload["agentid"], "");
        assert_eq!(payload["safe"], 0);
        assert_eq!(payload["text"]["content"], "标题\n\n说明\n内容");
        // 显式参数透传（不是从配置读取）
        let with_id = build_app_payload("T", "D", "1000002");
        assert_eq!(with_id["agentid"], "1000002");
    }

    #[test]
    fn build_payload_disabled_is_none() {
        assert_eq!(build_payload(PushChannel::Disabled, "T", "C", ""), None);
        assert!(build_payload(PushChannel::Webhook, "T", "C", "").is_some());
        assert!(build_payload(PushChannel::App, "T", "C", "").is_some());
    }

    #[test]
    fn no_network_calls_in_notify() {
        // 静态断言：生产代码区不含任何网络 / 文件 IO / 凭据读取引用。
        // 只检查 #[cfg(test)] 之前的部分，避免测试代码自身的字符串造成自指。
        let src = include_str!("notify.rs");
        let production = src.split("#[cfg(test)]").next().unwrap_or(src);
        for forbidden in [
            "reqwest",
            "TcpStream",
            "std::net",
            "std::fs",
            "Http::",
            "https://",
            "http://",
        ] {
            assert!(
                !production.contains(forbidden),
                "notify.rs 生产代码不得含 {forbidden:?}"
            );
        }
    }
}
