//! 阶段 5 · 自动更新纯决策逻辑（对齐 `version.py` / `checker.py` / `downloader.py`）。
//!
//! 本模块只做「给定注入数据 → 确定性决策」：`check_update_available`、
//! `get_update_mirrors` / `build_download_urls`、`sha256_hex_upper`、
//! `verify_hash_decide`、`resume_decide` 等均不发起网络请求、不读配置、不碰文件系统。
//! SHA-256（FIPS 180-4）、PEP 440 子集解析、URL 拆分全部仅用 `std` 手写（零新增 crate）。
//!
//! 行为基准（唯一真源）：`D:\code\stock\stock_monitor\core\app_update\`。

use std::cmp::Ordering;

// ── 常量（S-105 ~ S-110）──────────────────────────────────────────────────

/// S-105 官方发布域名白名单，hostname 精确匹配（真源 `downloader.py:19-25`）。
pub const OFFICIAL_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "raw.githubusercontent.com",
    "codeload.github.com",
];

/// S-106 版本解析兜底值（真源 `version.py:85`）。
pub const FALLBACK_VERSION: &str = "0.0.0-dev";

/// S-107 建连超时秒数（真源 `downloader.py:28`），纯常量、不触发任何计时。
pub const CONNECT_TIMEOUT_SECS: u64 = 15;

/// S-108 读取超时秒数（真源 `downloader.py:29`），纯常量、不触发任何计时。
pub const READ_TIMEOUT_SECS: u64 = 30;

/// S-109 单次读取块大小（真源 `downloader.py:32`），纯常量。
pub const CHUNK_SIZE: usize = 8192;

/// S-110 每个下载源的最大重试次数（真源 `downloader.py:33`）。
pub const MAX_RETRIES: usize = 3;

// ── 类型（S-111 ~ S-123）──────────────────────────────────────────────────

/// S-111 注入的镜像配置原值：真源从 `config_center` 读 `update_mirrors`，
/// Rust 侧为纯函数、由调用方注入（含配置读取异常路径 `Other`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorRaw {
    /// `list[str]` / `tuple[str]` 配置值，每个元素整体作为一项，不按逗号切分。
    List(Vec<String>),
    /// 字符串配置值，按 `\r` / `\n` / `,` 切分。
    Text(String),
    /// 其它类型或配置读取异常：真源直接返回 `[]`（`:50-51` / `:58-59`）。
    Other,
}

/// S-112 PEP 440 预发布标签（`a` / `b` / `rc`，括号内为序号，缺省 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreRelease {
    /// alpha / a。
    Alpha(u64),
    /// beta / b。
    Beta(u64),
    /// rc / c / pre / preview。
    Rc(u64),
}

/// S-113 PEP 440 子集解析结果（epoch / release / pre / post / dev / local）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pep440Version {
    /// epoch 段 `N!`，缺省 0。
    pub epoch: u64,
    /// release 点分数段，至少一段；比较时尾部 0 会被裁掉（PEP 440）。
    pub release: Vec<u64>,
    /// 预发布标签。
    pub pre: Option<PreRelease>,
    /// post 段序号。
    pub post: Option<u64>,
    /// dev 段序号。
    pub dev: Option<u64>,
    /// local 段（已小写、`-`/`_` 归一为 `.`）。
    pub local: Option<String>,
}

/// S-114 注入的 GitHub release 信息（真源 `release_info` 字典的相关字段）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReleaseInfo {
    /// `tag_name`，可能显式为 `None`（真源用 `or ""` 兜底）。
    pub tag_name: Option<String>,
    /// `body`，可能含 markdown 加粗写法的 SHA256。
    pub body: Option<String>,
    /// `assets` 列表。
    pub assets: Vec<ReleaseAsset>,
}

/// S-115 release 资产（真源 `asset.get("name")` / `get("browser_download_url")`）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReleaseAsset {
    /// 资产文件名。
    pub name: String,
    /// 浏览器下载 URL。
    pub browser_download_url: String,
}

/// S-116 fail-closed 拒绝原因；`None` 表示校验通过（真源返回 `True`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// 未取得任何哈希值（无 `sha256.txt`、响应非 200、body 无 SHA256）。
    MissingHash,
    /// 哈希文件来源非官方域名（真源 `:517-523`，且不发起 HTTP）。
    NonOfficialHost,
    /// 哈希值非空但格式非法（非 64 位 hex）。
    InvalidFormat,
    /// 计算出的文件哈希与期望值不匹配。
    Mismatch,
    /// 哈希计算过程异常（真源 `:581-587` 的 fail-closed 兜底）。
    Exception,
    /// 校验通过，无拒绝原因。
    None,
}

/// S-117 注入的哈希文件 HTTP 响应（零 HTTP，状态与文本由调用方给出）。
#[derive(Debug, Clone, PartialEq)]
pub struct HashResponse {
    /// HTTP 状态码；只有 `200` 时文本才被采用（真源 `:532-533`）。
    pub status_code: i64,
    /// 响应文本；真源使用 `.strip()` 后作为期望哈希。
    pub text: String,
}

/// S-118 `verify_hash_decide` 的全部注入输入。
#[derive(Debug, Clone, PartialEq)]
pub struct HashVerifyInput {
    /// release 资产列表（用于找 `sha256.txt`）。
    pub assets: Vec<ReleaseAsset>,
    /// release body，哈希回退来源。
    pub body: Option<String>,
    /// 注入的哈希文件响应；`None` 表示网络失败（真源 `hash_resp is None`）。
    pub hash_response: Option<HashResponse>,
    /// 已下载文件的字节（替代真源 `_calculate_sha256(download_path)` 的磁盘读取）。
    pub file_data: Vec<u8>,
    /// 是否注入「哈希计算抛异常」路径（对齐 `compute_error` / `builtins.open` OSError）。
    pub compute_error: bool,
}

/// S-119 fail-closed 判定结果。
#[derive(Debug, Clone, PartialEq)]
pub struct HashVerifyOutcome {
    /// 是否放行安装（等价真源 `_verify_hash` 返回 `True`）。
    pub accepted: bool,
    /// 拒绝原因；放行时为 `RejectReason::None`。
    pub reject_reason: RejectReason,
    /// 是否已清理被拒绝的下载文件（真源 `_reject_update` / `_cleanup_download` 均删除）。
    pub cleaned: bool,
    /// 是否尝试过哈希文件 HTTP 请求；非官方域分支必须为 `false`。
    pub http_requested: bool,
}

/// S-120 断点续传状态机决策动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeAction {
    /// 继续当前源的下一轮（本地部分保留，带 `Range` 头）。
    Continue,
    /// 当前源不可用（非 200/206 或重试耗尽），切换下一个下载源。
    SwitchSource,
    /// 文件已完整下载。
    Success,
    /// 用户取消，清理并中止。
    Cancelled,
    /// 服务器忽略 Range 或续传起点错位：丢弃本地部分、从 0 重下。
    CleanupRestart,
}

/// S-121 注入的 fake response（零 HTTP，一次请求的全部可观测字段）。
#[derive(Debug, Clone, PartialEq)]
pub struct FakeResponse {
    /// HTTP 状态码；只接受 200 / 206。
    pub status_code: i64,
    /// `Content-Range` 头文本，如 `bytes 100-999/1234`。
    pub content_range: Option<String>,
    /// `Content-Length` 头（200 分支用作总长）。
    pub content_length: Option<i64>,
    /// 本次实际写入的字节数（替代 `iter_content` 的 chunk 循环）。
    pub chunk_size: usize,
    /// 是否注入取消（真源 `is_cancelled_callback()`）。
    pub cancelled: bool,
}

/// S-122 续传状态（真源局部变量 `total_size` / `downloaded_size` / `retry`）。
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeState {
    /// 已知文件总大小，0 表示未知。
    pub total_size: i64,
    /// 本地已下载字节数。
    pub downloaded_size: i64,
    /// 当前源已用重试次数（0 起算，`MAX_RETRIES` 为上限）。
    pub retry: usize,
}

/// S-123 一次续传决策的产物：动作 + 下一状态 + 本轮/下一轮 `Range` 头。
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeDecision {
    /// 决策动作。
    pub action: ResumeAction,
    /// 决策后的状态。
    pub state: ResumeState,
    /// `Range` 请求头；`downloaded_size == 0` 时为 `None`。
    pub range_header: Option<String>,
}

// ── A12 版本解析（S-124 ~ S-125）─────────────────────────────────────────

/// S-124 逐行匹配 `version` 键并解析值（真源 `version.py:10-31`）。
///
/// 只认以 `version` 开头且后续首个非空字符为 `=` 的行（据此拒绝 `versioning`
/// 等前缀键）；剥行内 `#` 注释、去 `"` / `'` 引号；首个非空值即返回。
/// 传入的是 `pyproject.toml` 全文文本，Rust 侧零文件 IO。
pub fn read_version_from_toml(text: &str) -> Option<String> {
    for line in text.lines() {
        let stripped = line.trim();
        if !stripped.starts_with("version") {
            continue;
        }
        let remainder = stripped["version".len()..].trim_start();
        if !remainder.starts_with('=') {
            continue;
        }
        let after_eq = remainder.split_once('=')?.1.trim();
        let value_part = match after_eq.split_once('#') {
            Some((before_comment, _)) => before_comment.trim(),
            None => after_eq,
        };
        let value = value_part.trim_matches('"').trim_matches('\'');
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

/// S-125 版本解析优先级：`pyproject.toml` > installed metadata > `"0.0.0-dev"`
/// （真源 `version.py:70-85`）。
///
/// `pyproject` 为 `pyproject.toml` 全文文本（或 `None` 表示找不到文件）；
/// `installed_metadata` 为已安装元数据返回的版本串（或 `None`，对齐异常兜底）。
pub fn resolve_version(pyproject: Option<&str>, installed_metadata: Option<&str>) -> String {
    if let Some(text) = pyproject {
        if let Some(version) = read_version_from_toml(text) {
            return version;
        }
    }
    if let Some(metadata_version) = installed_metadata {
        if !metadata_version.is_empty() {
            return metadata_version.to_string();
        }
    }
    FALLBACK_VERSION.to_string()
}

// ── A13 Release 比较（S-126 ~ S-129）─────────────────────────────────────

/// S-126 归一化 release tag：去掉 `stock_monitor_` 前缀后，仅剥离首个前导 `v`
/// （`"v1.2.3"` → `"1.2.3"`），保留版本号内部的 `v`（`"1.0.dev1"` 不变）。
///
/// 有意修正真源缺陷（契约第十七节 17-05 登记的 `.replace("v","")` 全局替换会把
/// `"1.0.dev1"` 破坏成 `"1.0.de1"`）。`None` / 空值按真源 `or ""` 兜底为 `""`。
pub fn normalize_tag_name(tag: Option<&str>) -> String {
    let stripped = tag.unwrap_or("").replace("stock_monitor_", "");
    match stripped.strip_prefix('v') {
        Some(rest) => rest.to_string(),
        None => stripped,
    }
}

/// S-127 解析 PEP 440 版本串子集（epoch / release / pre / post / dev / local）。
/// 无法解析返回 `None`（对齐 `packaging.version.Version` 抛 `InvalidVersion`）。
pub fn parse_pep440(s: &str) -> Option<Pep440Version> {
    Pep440Version::parse(s)
}

/// S-128 比较两个 PEP 440 版本串；任一无法解析返回 `None`
/// （对齐 `checker.py:58-72` 的异常 → `None`）。
pub fn compare_pep440_strings(a: &str, b: &str) -> Option<Ordering> {
    let pa = Pep440Version::parse(a)?;
    let pb = Pep440Version::parse(b)?;
    Some(pa.cmp_version(&pb))
}

/// S-129 检查是否有新版本（真源 `checker.py:20-72`）。
///
/// release 为空 / tag 归一化后为空 / 任一版本串解析失败 → `None`；
/// 否则返回 `latest > current`。
pub fn check_update_available(
    release: Option<&ReleaseInfo>,
    current_version: &str,
) -> Option<bool> {
    let info = release?;
    let tag = normalize_tag_name(info.tag_name.as_deref());
    if tag.is_empty() {
        return None;
    }
    let latest = Pep440Version::parse(&tag)?;
    let current = Pep440Version::parse(current_version)?;
    Some(latest.cmp_version(&current) == Ordering::Greater)
}

// ── A14 / A15 镜像与 URL（S-130 ~ S-131）─────────────────────────────────

/// S-130 规范化用户配置的更新镜像前缀（真源 `downloader.py:39-71`）。
///
/// 支持 `List` / `Text`（按 `\r`→`\n` 再按换行与逗号切分）/ `Other`。
/// 每项 `trim`、跳过空项与 `#` 开头的注释项、补尾 `/`、只保留 http(s) 前缀、
/// 保序去重。**不内置任何默认镜像**（`Other` 与异常路径均返回 `[]`）。
pub fn get_update_mirrors(raw: &MirrorRaw) -> Vec<String> {
    let parts: Vec<String> = match raw {
        MirrorRaw::List(items) => items.clone(),
        MirrorRaw::Text(text) => {
            let normalized = text.replace('\r', "\n");
            normalized
                .split('\n')
                .flat_map(|chunk| chunk.split(','))
                .map(str::to_string)
                .collect()
        }
        MirrorRaw::Other => return Vec::new(),
    };

    let mut mirrors: Vec<String> = Vec::new();
    for part in &parts {
        let mut prefix = part.trim().to_string();
        if prefix.is_empty() || prefix.starts_with('#') {
            continue;
        }
        if !prefix.ends_with('/') {
            prefix.push('/');
        }
        if !prefix.starts_with("https://") && !prefix.starts_with("http://") {
            continue;
        }
        if !mirrors.contains(&prefix) {
            mirrors.push(prefix);
        }
    }
    mirrors
}

/// S-131 按优先级构造下载 URL 列表（真源 `downloader.py:142-160`）。
///
/// 镜像在前（`镜像{i+1}` + `prefix + download_url`），末尾恒追加
/// `("GitHub原始地址", download_url)`；镜像为空时只返回官方地址。
pub fn build_download_urls(download_url: &str, mirrors: &[String]) -> Vec<(String, String)> {
    let mut urls: Vec<(String, String)> = mirrors
        .iter()
        .enumerate()
        .map(|(i, prefix)| (format!("镜像{}", i + 1), format!("{prefix}{download_url}")))
        .collect();
    urls.push(("GitHub原始地址".to_string(), download_url.to_string()));
    urls
}

// ── A16 校验 4 纯函数（S-132 ~ S-135）────────────────────────────────────

/// 判断 ASCII 空白（对齐 Python 正则 `\s` 在固定 ASCII 样本上的行为）。
fn is_ascii_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

/// S-132 解析 `Content-Range` 头起点（真源 `downloader.py:74-83` 的
/// `re.match(r"bytes\s+(\d+)-", s)`）。锚定字符串开头；无法解析返回 `None`。
pub fn parse_content_range_start(s: &str) -> Option<i64> {
    let bytes = s.as_bytes();
    if !s.starts_with("bytes") {
        return None;
    }
    let mut i = "bytes".len();
    let ws_start = i;
    while i < bytes.len() && is_ascii_space(bytes[i]) {
        i += 1;
    }
    if i == ws_start {
        return None;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start || i >= bytes.len() || bytes[i] != b'-' {
        return None;
    }
    s[digits_start..i].parse::<i64>().ok()
}

/// 拆分 `scheme://[userinfo@]host[:port]/...`，返回 `(scheme, hostname, port)`。
/// 非法端口 / 空 host / 多个裸冒号 → `None`（对齐 `urllib.parse.urlsplit`）。
fn split_url(url: &str) -> Option<(String, String, Option<u16>)> {
    if url.is_empty() {
        return None;
    }
    let scheme_end = url.find("://")?;
    let scheme = url[..scheme_end].to_ascii_lowercase();
    let rest = &url[scheme_end + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let hostport = match authority.rfind('@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    if hostport.is_empty() {
        return None;
    }

    let (host, port_text): (&str, Option<&str>) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let host = &hostport[1..close];
        let after = &hostport[close + 1..];
        if after.is_empty() {
            (host, None)
        } else {
            let port = after.strip_prefix(':')?;
            (host, Some(port))
        }
    } else if hostport.as_bytes().iter().filter(|&&b| b == b':').count() > 1 {
        return None;
    } else {
        match hostport.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        }
    };
    if host.is_empty() {
        return None;
    }

    let port = match port_text {
        None | Some("") => None,
        Some(text) => {
            if !text.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let value: u32 = text.parse().ok()?;
            if value > u32::from(u16::MAX) {
                return None;
            }
            Some(value as u16)
        }
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

/// S-133 判断 URL 是否属于官方发布域名（真源 `downloader.py:86-112`）。
///
/// 要求 `https` scheme、hostname 小写精确匹配 [`OFFICIAL_HOSTS`] 之一、
/// 端口为「未显式指定」或 `443`；http / 伪装域 / 非 443 端口 / 非法端口全部拒绝。
pub fn is_official_url(url: &str) -> bool {
    match split_url(url) {
        Some((scheme, hostname, port)) => {
            scheme == "https"
                && OFFICIAL_HOSTS.contains(&hostname.as_str())
                && matches!(port, None | Some(443))
        }
        None => false,
    }
}

/// S-134 校验合法 SHA256（真源 `downloader.py:115-119`）：
/// `strip()` 后必须恰好 64 位 `[a-fA-F0-9]`。
pub fn is_valid_sha256(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let trimmed = value.trim();
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

/// S-135 纯 Rust FIPS 180-4 SHA-256，返回**大写** hex（对齐
/// `hashlib.sha256(...).hexdigest().upper()`，真源 `downloader.py:122-128`）。
///
/// 标准 8 个初值 + 64 个 K 常量、64 轮压缩、`0x80` 填充与 64 位大端长度编码，
/// 全程仅用 `std`，未引入任何第三方 crate。
pub fn sha256_hex_upper(data: &[u8]) -> String {
    const H0: [u32; 8] = [
        0x6A09_E667,
        0xBB67_AE85,
        0x3C6E_F372,
        0xA54F_F53A,
        0x510E_527F,
        0x9B05_688C,
        0x1F83_D9AB,
        0x5BE0_CD19,
    ];
    const K: [u32; 64] = [
        0x428A_2F98,
        0x7137_4491,
        0xB5C0_FBCF,
        0xE9B5_DBA5,
        0x3956_C25B,
        0x59F1_11F1,
        0x923F_82A4,
        0xAB1C_5ED5,
        0xD807_AA98,
        0x1283_5B01,
        0x2431_85BE,
        0x550C_7DC3,
        0x72BE_5D74,
        0x80DE_B1FE,
        0x9BDC_06A7,
        0xC19B_F174,
        0xE49B_69C1,
        0xEFBE_4786,
        0x0FC1_9DC6,
        0x240C_A1CC,
        0x2DE9_2C6F,
        0x4A74_84AA,
        0x5CB0_A9DC,
        0x76F9_88DA,
        0x983E_5152,
        0xA831_C66D,
        0xB003_27C8,
        0xBF59_7FC7,
        0xC6E0_0BF3,
        0xD5A7_9147,
        0x06CA_6351,
        0x1429_2967,
        0x27B7_0A85,
        0x2E1B_2138,
        0x4D2C_6DFC,
        0x5338_0D13,
        0x650A_7354,
        0x766A_0ABB,
        0x81C2_C92E,
        0x9272_2C85,
        0xA2BF_E8A1,
        0xA81A_664B,
        0xC24B_8B70,
        0xC76C_51A3,
        0xD192_E819,
        0xD699_0624,
        0xF40E_3585,
        0x106A_A070,
        0x19A4_C116,
        0x1E37_6C08,
        0x2748_774C,
        0x34B0_BCB5,
        0x391C_0CB3,
        0x4ED8_AA4A,
        0x5B9C_CA4F,
        0x682E_6FF3,
        0x748F_82EE,
        0x78A5_636F,
        0x84C8_7814,
        0x8CC7_0208,
        0x90BE_FFFA,
        0xA450_6CEB,
        0xBEF9_A3F7,
        0xC671_78F2,
    ];
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = Vec::with_capacity(data.len() + 72);
    message.extend_from_slice(data);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    let mut h = H0;
    for block in message.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let big_sigma1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(big_sigma1)
                .wrapping_add(choice)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let big_sigma0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let t2 = big_sigma0.wrapping_add(majority);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut result = String::with_capacity(64);
    for word in h {
        for shift in [28, 24, 20, 16, 12, 8, 4, 0] {
            result.push(HEX[((word >> shift) & 0xF) as usize] as char);
        }
    }
    result
}

// ── A17 fail-closed（S-136 ~ S-137）──────────────────────────────────────

/// 跳过 Unicode 空白（对齐 Python `\s` 在 `str` 上的语义）。
fn skip_whitespace(text: &str, start: usize) -> usize {
    let mut i = start;
    while i < text.len() {
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        if !ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    i
}

/// S-136 从 release body 提取 SHA256（真源 `downloader.py:543-549` 的
/// `re.search(r"SHA256\**\s*:\s*`?([a-fA-F0-9]{64})`?", body)`）。
///
/// 手写等价扫描：`SHA256` + 任意个 `*` + 空白 + `:` + 空白 + 可选反引号 +
/// 恰好 64 位 hex + 可选反引号。返回原始大小写（真源 `group(1)` 原样）。
pub fn extract_body_sha256(body: &str) -> Option<String> {
    let bytes = body.as_bytes();
    let mut search_from = 0usize;
    while let Some(relative) = body[search_from..].find("SHA256") {
        let start = search_from + relative;
        let mut i = start + "SHA256".len();
        while i < bytes.len() && bytes[i] == b'*' {
            i += 1;
        }
        i = skip_whitespace(body, i);
        if i >= bytes.len() || bytes[i] != b':' {
            search_from = start + 1;
            continue;
        }
        i += 1;
        i = skip_whitespace(body, i);
        if i < bytes.len() && bytes[i] == b'`' {
            i += 1;
        }
        let mut hex = String::with_capacity(64);
        while i < bytes.len() && hex.len() < 64 && bytes[i].is_ascii_hexdigit() {
            hex.push(bytes[i] as char);
            i += 1;
        }
        if hex.len() == 64 {
            return Some(hex);
        }
        search_from = start + 1;
    }
    None
}

/// 构造拒绝结果：所有拒绝路径均清理下载文件（对齐 `_reject_update` / `_cleanup_download`）。
fn reject(reason: RejectReason, http_requested: bool) -> HashVerifyOutcome {
    HashVerifyOutcome {
        accepted: false,
        reject_reason: reason,
        cleaned: true,
        http_requested,
    }
}

/// S-137 `_verify_hash` 的**纯决策** fail-closed 矩阵（真源 `downloader.py:483-587`）。
///
/// 顺序：① 找 `sha256.txt` 资产 → 非官方域立即拒绝（不发起 HTTP）→
/// 官方域则注入响应，仅 `status_code == 200` 时取 `.strip()` 文本；
/// ② 期望哈希为空时回退到 body 正则；③ 缺失 / 格式非法拒绝；
/// ④ 计算异常 / 不匹配拒绝；⑤ 完全一致才放行。
pub fn verify_hash_decide(input: &HashVerifyInput) -> HashVerifyOutcome {
    let mut expected_hash = String::new();
    let mut http_requested = false;

    if let Some(asset) = input.assets.iter().find(|a| a.name == "sha256.txt") {
        if !asset.browser_download_url.is_empty() {
            if !is_official_url(&asset.browser_download_url) {
                return reject(RejectReason::NonOfficialHost, http_requested);
            }
            http_requested = true;
            if let Some(response) = &input.hash_response {
                if response.status_code == 200 {
                    expected_hash = response.text.trim().to_string();
                }
            }
        }
    }

    if expected_hash.is_empty() {
        if let Some(body) = &input.body {
            if let Some(from_body) = extract_body_sha256(body) {
                expected_hash = from_body;
            }
        }
    }

    if expected_hash.is_empty() {
        return reject(RejectReason::MissingHash, http_requested);
    }
    if !is_valid_sha256(&expected_hash) {
        return reject(RejectReason::InvalidFormat, http_requested);
    }
    if input.compute_error {
        return reject(RejectReason::Exception, http_requested);
    }

    let expected_upper = expected_hash.trim().to_ascii_uppercase();
    let calculated = sha256_hex_upper(&input.file_data);
    if calculated != expected_upper {
        return reject(RejectReason::Mismatch, http_requested);
    }

    HashVerifyOutcome {
        accepted: true,
        reject_reason: RejectReason::None,
        cleaned: false,
        http_requested,
    }
}

// ── A18 续传决策状态机（S-138 ~ S-141）───────────────────────────────────

/// S-138 构造 `Range` 头（真源 `downloader.py:298-301`）：
/// `bytes={downloaded_size}-`；`downloaded_size <= 0` 返回 `None`。
pub fn build_range_header(downloaded_size: i64) -> Option<String> {
    if downloaded_size <= 0 {
        None
    } else {
        Some(format!("bytes={downloaded_size}-"))
    }
}

/// S-139 解析 `Content-Range` 尾部总长（真源 `downloader.py:338-347`）：
/// 取最后一个 `/` 之后的片段，非纯数字（如 `*`）→ `None`。
pub fn parse_content_range_total(s: &str) -> Option<i64> {
    let tail = s.rsplit('/').next().unwrap_or(s);
    if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    tail.parse::<i64>().ok()
}

/// 失败/不完整后推进状态：`MAX_RETRIES` 耗尽 → `SwitchSource`（retry 归零供下一源），
/// 否则 → `Continue`（retry + 1）。
fn advance_after_attempt(original: &ResumeState, range_header: Option<String>) -> ResumeDecision {
    let next_retry = original.retry + 1;
    if next_retry >= MAX_RETRIES {
        ResumeDecision {
            action: ResumeAction::SwitchSource,
            state: ResumeState {
                total_size: original.total_size,
                downloaded_size: original.downloaded_size,
                retry: 0,
            },
            range_header,
        }
    } else {
        ResumeDecision {
            action: ResumeAction::Continue,
            state: ResumeState {
                total_size: original.total_size,
                downloaded_size: original.downloaded_size,
                retry: next_retry,
            },
            range_header,
        }
    }
}

/// S-140 `_download_with_resume` 的**纯决策状态机**（真源 `downloader.py:259-437`）。
///
/// 一次调用 = 一次请求尝试：`response = None` 表示网络失败；`FakeResponse`
/// 注入状态码 / `Content-Range` / `Content-Length` / 本次 chunk 字节数 / 是否取消。
/// 分支顺序对齐真源：完成预检 → 取消 → 非 200/206 换源 → 206 解析总长与起点一致性
/// → 200 忽略 Range 丢弃重下 → 写入 chunk → 完整性判定 / 续传 / 成功。
pub fn resume_decide(state: &ResumeState, response: Option<&FakeResponse>) -> ResumeDecision {
    // :294-296 已完成则跳过
    if resume_is_complete(state) {
        return ResumeDecision {
            action: ResumeAction::Success,
            state: state.clone(),
            range_header: None,
        };
    }
    let this_header = build_range_header(state.downloaded_size);

    let response = match response {
        None => return advance_after_attempt(state, this_header),
        Some(value) => value,
    };

    // :389-395 取消：清理本地部分并中止
    if response.cancelled {
        return ResumeDecision {
            action: ResumeAction::Cancelled,
            state: ResumeState {
                total_size: 0,
                downloaded_size: 0,
                retry: state.retry,
            },
            range_header: None,
        };
    }

    // :327-332 显式拒绝非 200/206（镜像常以 2xx 携带错误页）
    if response.status_code != 200 && response.status_code != 206 {
        return ResumeDecision {
            action: ResumeAction::SwitchSource,
            state: ResumeState {
                total_size: state.total_size,
                downloaded_size: state.downloaded_size,
                retry: 0,
            },
            range_header: this_header,
        };
    }

    let content_range = response.content_range.as_deref().unwrap_or("");
    let mut total_size = state.total_size;
    let mut downloaded_size = state.downloaded_size;

    if response.status_code == 206 {
        // :335-350 从 Content-Range 尾部解析总长
        if content_range.contains('/') {
            match parse_content_range_total(content_range) {
                Some(total) => total_size = total,
                None => return advance_after_attempt(state, this_header.clone()),
            }
        }
        // :360-373 续传起点必须与本地大小一致，否则丢弃本地部分重下
        if downloaded_size > 0 && parse_content_range_start(content_range) != Some(downloaded_size)
        {
            return ResumeDecision {
                action: ResumeAction::CleanupRestart,
                state: ResumeState {
                    total_size: 0,
                    downloaded_size: 0,
                    retry: state.retry,
                },
                range_header: None,
            };
        }
    } else {
        // :352-353 200 分支：Content-Length 即文件总长
        total_size = response.content_length.unwrap_or(0);
        // :355-357 服务器忽略 Range，本地已有部分必须丢弃、从头重下
        if downloaded_size > 0 {
            return ResumeDecision {
                action: ResumeAction::CleanupRestart,
                state: ResumeState {
                    total_size,
                    downloaded_size: 0,
                    retry: state.retry,
                },
                range_header: None,
            };
        }
    }

    // :374-379 写入本次 chunk
    downloaded_size += response.chunk_size as i64;

    let after = ResumeState {
        total_size,
        downloaded_size,
        retry: state.retry,
    };

    // :397-403 总大小未知或未下载任何数据 → 换源重试
    if total_size <= 0 || downloaded_size <= 0 {
        return advance_after_attempt(&after, build_range_header(downloaded_size));
    }
    // :404-409 下载不完整 → 从断点继续（Range 头按新的已下载量构造）
    if downloaded_size < total_size {
        let mut next = after;
        next.retry += 1;
        if next.retry >= MAX_RETRIES {
            return ResumeDecision {
                action: ResumeAction::SwitchSource,
                state: ResumeState { retry: 0, ..next },
                range_header: build_range_header(downloaded_size),
            };
        }
        return ResumeDecision {
            action: ResumeAction::Continue,
            state: next,
            range_header: build_range_header(downloaded_size),
        };
    }

    // :411-414 下载完整
    ResumeDecision {
        action: ResumeAction::Success,
        state: after,
        range_header: this_header,
    }
}

/// S-141 判断是否已完整下载（真源 `:294`）：
/// `total_size > 0 && downloaded_size >= total_size`。
pub fn resume_is_complete(state: &ResumeState) -> bool {
    state.total_size > 0 && state.downloaded_size >= state.total_size
}

// ── B05 辅助（S-142 ~ S-143）─────────────────────────────────────────────

/// S-142 返回首个 `.zip` 资产（真源 `downloader.py:196-203`）。
/// 大小写敏感、按原始顺序；未找到返回 `None`。
pub fn find_zip_asset(assets: &[ReleaseAsset]) -> Option<ReleaseAsset> {
    assets
        .iter()
        .find(|asset| asset.name.ends_with(".zip"))
        .cloned()
}

/// PEP 440 解析游标：所有被消费字符均为 ASCII，`pos` 恒在 UTF-8 字符边界。
struct VersionCursor<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    /// 数值溢出等非法输入标记（由解析 helper 置位，`parse` 末尾统一判非法）。
    invalid: bool,
}

impl<'a> VersionCursor<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
            invalid: false,
        }
    }

    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn is_separator(&self) -> bool {
        matches!(self.peek(), Some(b'-' | b'_' | b'.'))
    }

    fn skip_separator(&mut self) {
        if self.is_separator() {
            self.pos += 1;
        }
    }

    /// 大小写不敏感地匹配 ASCII 标签（长标签优先由调用方保证顺序）。
    fn starts_with_ci(&self, tag: &str) -> bool {
        let end = self.pos + tag.len();
        end <= self.bytes.len() && self.bytes[self.pos..end].eq_ignore_ascii_case(tag.as_bytes())
    }

    /// 消费至少一位十进制数字并解析；不足返回 `None`。
    fn take_digits(&mut self) -> Option<u64> {
        let start = self.pos;
        while !self.at_end() && self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        self.text[start..self.pos].parse::<u64>().ok()
    }

    /// 标签后的可选序号：允许「可选分隔符 + 数字」或「数字」，缺省 0；
    /// 若只出现分隔符而无数字则回退分隔符（留给最终残留校验判非法）。
    fn optional_number(&mut self) -> u64 {
        let save = self.pos;
        if self.is_separator() {
            self.pos += 1;
        }
        let start = self.pos;
        while !self.at_end() && self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos > start {
            return match self.text[start..self.pos].parse::<u64>() {
                Ok(value) => value,
                Err(_) => {
                    self.invalid = true;
                    0
                }
            };
        }
        self.pos = save;
        0
    }

    /// 匹配任意标签（按传入顺序），命中后消费并返回标签长度。
    fn take_tag(&mut self, tags: &[&str]) -> Option<usize> {
        for tag in tags {
            if self.starts_with_ci(tag) {
                self.pos += tag.len();
                return Some(tag.len());
            }
        }
        None
    }
}

/// 裁掉 release 尾部连续的 0（PEP 440：末尾 0 不参与优先级）。
fn trimmed_release(release: &[u64]) -> Vec<u64> {
    let mut out = release.to_vec();
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}

/// 比较 release 段：逐段数值比较，前段相同则较短者更小。
fn cmp_release(a: &[u64], b: &[u64]) -> Ordering {
    let left = trimmed_release(a);
    let right = trimmed_release(b);
    for (x, y) in left.iter().zip(right.iter()) {
        match x.cmp(y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    left.len().cmp(&right.len())
}

/// PEP 440 的 pre 键：dev-only（无 pre/post）为 -∞，无 pre 为 +∞，
/// 实际预发布按 `a < b < rc` 再比序号。
fn pre_key(v: &Pep440Version) -> (u8, u8, u64) {
    if v.pre.is_none() && v.post.is_none() && v.dev.is_some() {
        (0, 0, 0)
    } else if let Some(pre) = v.pre {
        match pre {
            PreRelease::Alpha(n) => (1, 0, n),
            PreRelease::Beta(n) => (1, 1, n),
            PreRelease::Rc(n) => (1, 2, n),
        }
    } else {
        (2, 0, 0)
    }
}

/// post 键：`None` 为 -∞。
fn post_key(v: &Pep440Version) -> (u8, u64) {
    match v.post {
        None => (0, 0),
        Some(n) => (1, n),
    }
}

/// dev 键：`None` 为 +∞（即无 dev 的版本更高）。
fn dev_key(v: &Pep440Version) -> (u8, u64) {
    match v.dev {
        None => (1, 0),
        Some(n) => (0, n),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum LocalSegment {
    Numeric(u64),
    Alpha(String),
}

/// 拆 local 段：数字段与字母段；数字段 > 字母段（PEP 440 `_cmpkey`）。
fn split_local(local: &str) -> Vec<LocalSegment> {
    local
        .split(['.', '-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            if part.bytes().all(|b| b.is_ascii_digit()) {
                LocalSegment::Numeric(part.parse::<u64>().unwrap_or(0))
            } else {
                LocalSegment::Alpha(part.to_ascii_lowercase())
            }
        })
        .collect()
}

fn cmp_local_segment(a: &LocalSegment, b: &LocalSegment) -> Ordering {
    match (a, b) {
        (LocalSegment::Numeric(x), LocalSegment::Numeric(y)) => x.cmp(y),
        (LocalSegment::Alpha(x), LocalSegment::Alpha(y)) => x.cmp(y),
        (LocalSegment::Numeric(_), LocalSegment::Alpha(_)) => Ordering::Greater,
        (LocalSegment::Alpha(_), LocalSegment::Numeric(_)) => Ordering::Less,
    }
}

/// local 键：`None` 为 -∞；逐段比较，前缀相同时段数多者更大。
fn cmp_local(a: Option<&String>, b: Option<&String>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(x), Some(y)) => {
            let xs = split_local(x);
            let ys = split_local(y);
            for (left, right) in xs.iter().zip(ys.iter()) {
                match cmp_local_segment(left, right) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            xs.len().cmp(&ys.len())
        }
    }
}

impl Pep440Version {
    /// S-143 解析 PEP 440 版本串子集；非法串返回 `None`。
    ///
    /// 支持 `N!` epoch、`v` 前缀、点分 release、`a/b/rc/alpha/beta/pre/preview`
    /// 预发布、`post/rev/r` 与隐式 `-N` post、`dev`、`+local`，段间允许 `[-_.]`。
    pub fn parse(s: &str) -> Option<Pep440Version> {
        let text = s.trim();
        if text.is_empty() {
            return None;
        }
        let mut cursor = VersionCursor::new(text);

        // 可选前导 v / V
        if matches!(cursor.peek(), Some(b'v' | b'V')) {
            cursor.pos += 1;
        }

        // epoch：数字 + '!'，否则回退把数字留给 release
        let mut epoch = 0u64;
        let epoch_start = cursor.pos;
        let epoch_value = cursor.take_digits();
        if let Some(digits) = epoch_value {
            if cursor.peek() == Some(b'!') {
                epoch = digits;
                cursor.pos += 1;
            } else {
                cursor.pos = epoch_start;
            }
        } else {
            cursor.pos = epoch_start;
        }

        // release：至少一段数字，段间以 '.' 分隔
        let mut release: Vec<u64> = Vec::new();
        loop {
            let segment = cursor.take_digits()?;
            release.push(segment);
            let save = cursor.pos;
            if cursor.peek() == Some(b'.') {
                cursor.pos += 1;
                if cursor.peek().is_some_and(|b| b.is_ascii_digit()) {
                    continue;
                }
                cursor.pos = save;
            }
            break;
        }

        let mut local: Option<String> = None;

        // pre / post / dev / local 依次解析；未命中段落由 helper 回退游标。
        let pre = parse_pre(&mut cursor, text);
        let post = parse_post(&mut cursor);
        let dev = parse_dev(&mut cursor);
        if cursor.invalid {
            return None;
        }

        // local
        if cursor.peek() == Some(b'+') {
            cursor.pos += 1;
            let start = cursor.pos;
            while !cursor.at_end() {
                let b = cursor.bytes[cursor.pos];
                if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                    cursor.pos += 1;
                } else {
                    break;
                }
            }
            if cursor.pos == start {
                return None;
            }
            let raw = &text[start..cursor.pos];
            let normalized = raw.to_ascii_lowercase().replace(['-', '_'], ".");
            if normalized.is_empty() {
                return None;
            }
            local = Some(normalized);
        }

        if !cursor.at_end() {
            return None;
        }

        Some(Pep440Version {
            epoch,
            release,
            pre,
            post,
            dev,
            local,
        })
    }

    /// S-143 按 PEP 440 优先级比较两个已解析版本。
    ///
    /// 键顺序：epoch → release（尾部 0 裁掉）→ pre（dev-only 为 -∞，无 pre 为 +∞）
    /// → post（`None` 为 -∞）→ dev（`None` 为 +∞）→ local（`None` 为 -∞）。
    pub fn cmp_version(&self, other: &Pep440Version) -> Ordering {
        self.epoch
            .cmp(&other.epoch)
            .then_with(|| cmp_release(&self.release, &other.release))
            .then_with(|| pre_key(self).cmp(&pre_key(other)))
            .then_with(|| post_key(self).cmp(&post_key(other)))
            .then_with(|| dev_key(self).cmp(&dev_key(other)))
            .then_with(|| cmp_local(self.local.as_ref(), other.local.as_ref()))
    }
}

/// 解析可选 pre 段；未命中返回 `None` 并回退游标。
fn parse_pre(cursor: &mut VersionCursor<'_>, text: &str) -> Option<PreRelease> {
    let save = cursor.pos;
    cursor.skip_separator();
    let tag_save = cursor.pos;
    let hit = cursor
        .take_tag(&["preview", "alpha", "beta", "pre", "rc", "a", "b", "c"])
        .is_some();
    if !hit {
        cursor.pos = save;
        return None;
    }
    let label = text[tag_save..cursor.pos].to_ascii_lowercase();
    let n = cursor.optional_number();
    Some(if label == "alpha" || label == "a" {
        PreRelease::Alpha(n)
    } else if label == "beta" || label == "b" {
        PreRelease::Beta(n)
    } else {
        PreRelease::Rc(n)
    })
}

/// 解析可选 post 段（显式 `post/rev/r` 或隐式 `-N`）；未命中回退游标。
fn parse_post(cursor: &mut VersionCursor<'_>) -> Option<u64> {
    let save = cursor.pos;
    // 隐式 post：'-' 紧跟数字（如 `1.0-1`）
    if cursor.peek() == Some(b'-')
        && cursor
            .bytes
            .get(cursor.pos + 1)
            .is_some_and(|b| b.is_ascii_digit())
    {
        cursor.pos += 1;
        return match cursor.take_digits() {
            Some(n) => Some(n),
            None => {
                cursor.invalid = true;
                None
            }
        };
    }
    cursor.skip_separator();
    if cursor.take_tag(&["post", "rev", "r"]).is_some() {
        return Some(cursor.optional_number());
    }
    cursor.pos = save;
    None
}

/// 解析可选 dev 段；未命中回退游标。
fn parse_dev(cursor: &mut VersionCursor<'_>) -> Option<u64> {
    let save = cursor.pos;
    cursor.skip_separator();
    if cursor.take_tag(&["dev"]).is_some() {
        return Some(cursor.optional_number());
    }
    cursor.pos = save;
    None
}
