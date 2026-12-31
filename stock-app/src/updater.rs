//! 在线更新：检查 GitHub Release、多镜像加速下载、SHA-256 校验、自安装。
//!
//! 数据源：<https://github.com/leo8912/stock_monitor> 的 Latest Release，资产为
//! `package_desktop.ps1` 产出的 `stock-app-*.zip` / `.zip.sha256` / `version.json`。
//! 安装阶段复用 `stock-core::update_install` 渲染的 BAT / VBS（GBK 编码）：
//! 退出等待 → 全实例 taskkill → xcopy 覆盖 → 重启，与旧 Python 版语义一致。
//!
//! 加速策略：内置多个镜像前缀按优先级尝试，失败自动切换；下载断点续传
//! （Range 头 + 追加写），镜像间共享同一个半成品文件。

use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;

/// 更新源仓库（GitHub Release 所在仓库）。
pub const RELEASE_REPO: &str = "leo8912/stock_monitor";

/// 最新发布页 URL（检查失败时给用户兜底入口）。
pub const RELEASE_PAGE: &str = "https://github.com/leo8912/stock_monitor/releases/latest";

/// 内置下载加速镜像前缀（拼在完整 github URL 之前），空串 = 官方直连。
/// 顺序即优先级：国内镜像在前，直连兜底；镜像失效自动切换下一个。
/// （gh-proxy.com / gh-proxy.org / 直连于 2026-12-31 本机实测 HTTP 200；
/// ghfast.top / ghproxy.net 留作下载通道备选，因 API 与大文件转发策略可能不同。）
const MIRROR_PREFIXES: &[&str] = &[
    "https://gh-proxy.com/",
    "https://gh-proxy.org/",
    "https://ghfast.top/",
    "https://ghproxy.net/",
    "",
];

/// 设置窗「下载并安装」按钮可用的待装更新描述。
#[derive(Debug, Clone)]
pub struct PendingUpdate {
    /// 语义版本，如 `1.2.0`。
    pub version: String,
    /// zip 资产下载地址（github.com 原始 URL，下载时再加镜像前缀）。
    pub zip_url: String,
    /// `.zip.sha256` 资产地址。
    pub sha256_url: String,
    /// Release 说明（原样展示）。
    pub notes: String,
}

/// 后台任务向 UI 推送的进度事件。
#[derive(Debug, Clone)]
pub enum ProgressEvent {
    /// 进度 / 状态文本（覆盖显示）。
    Msg(String),
    /// 检查结果（`check_latest_release` 的返回，检查流程的终态）。
    Checked(Result<Option<PendingUpdate>, String>),
    /// 终态：整个流程成功或失败，只出现一次。
    Done(Result<String, String>),
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct ReleaseInfo {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

fn emit(sink: &Mutex<Vec<ProgressEvent>>, event: ProgressEvent) {
    if let Ok(mut q) = sink.lock() {
        q.push(event);
    }
}

fn api_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("stock-app/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

fn download_client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(format!("stock-app/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        // 总超时兜底：超时后可断点续传重试，不至于永久卡死。
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| e.to_string())
}

/// 从 Rust 桌面版 tag 提取语义版本（只认 `v1.2.0` 或裸 `1.2.0`）。
/// 故意忽略旧 Python 版的 `stock_monitor_v*` tag，避免把遗留 4.x 当成新版。
fn parse_tag_version(tag: &str) -> Option<String> {
    let t = tag.trim();
    if t.starts_with("stock_monitor_") {
        return None;
    }
    let t = t.strip_prefix('v').unwrap_or(t);
    let digits: String = t
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let parts: Vec<&str> = digits.split('.').collect();
    if parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && digits.len() == t.len()
    {
        Some(digits)
    } else {
        None
    }
}

fn version_cmp(a: &str, b: &str) -> Ordering {
    let pa: Vec<u64> = a.split('.').map(|s| s.parse().unwrap_or(0)).collect();
    let pb: Vec<u64> = b.split('.').map(|s| s.parse().unwrap_or(0)).collect();
    for i in 0..3 {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

fn fetch_releases() -> Result<Vec<ReleaseInfo>, String> {
    let client = api_client()?;
    let api = format!("https://api.github.com/repos/{RELEASE_REPO}/releases?per_page=20");
    let mut last_err = String::from("无可用网络路径");
    for prefix in MIRROR_PREFIXES {
        let url = format!("{prefix}{api}");
        let label = if prefix.is_empty() { "direct" } else { prefix };
        let req = client
            .get(&url)
            .header("Accept", "application/vnd.github+json");
        match req.send() {
            Ok(resp) if resp.status().is_success() => match resp.json::<Vec<ReleaseInfo>>() {
                Ok(list) => {
                    crate::trace_log(&format!(
                        "updater: fetched {} releases via {label}",
                        list.len()
                    ));
                    return Ok(list);
                }
                Err(e) => {
                    last_err = format!("{label}: 解析发布列表失败（{e}）");
                }
            },
            Ok(resp) => {
                last_err = format!("{label}: HTTP {}", resp.status());
            }
            Err(e) => {
                last_err = format!("{label}: {e}");
            }
        }
        crate::trace_log(&format!("updater: mirror failed ({last_err})"));
    }
    Err(format!("无法访问 GitHub 发布信息（{last_err}）"))
}

/// 从 Release 列表中挑出适用于 Rust 桌面版的最高可用版本（忽略草稿、预发布、
/// 旧 Python `stock_monitor_*` tag 及缺少资产的条目）。
fn pick_latest_update(releases: Vec<ReleaseInfo>, current: &str) -> Option<PendingUpdate> {
    let mut best: Option<(String, PendingUpdate)> = None;
    for info in releases {
        if info.draft || info.prerelease {
            continue;
        }
        let Some(ver) = parse_tag_version(&info.tag_name) else {
            continue;
        };
        if version_cmp(&ver, current) != Ordering::Greater {
            continue;
        }
        let Some(zip) = info
            .assets
            .iter()
            .find(|a| a.name.starts_with("stock-app-") && a.name.ends_with(".zip"))
        else {
            continue;
        };
        let sha_name = format!("{}.sha256", zip.name);
        let Some(sha) = info.assets.iter().find(|a| a.name == sha_name) else {
            continue;
        };
        let is_newer = best
            .as_ref()
            .is_none_or(|(bver, _)| version_cmp(&ver, bver) == Ordering::Greater);
        if is_newer {
            best = Some((
                ver.clone(),
                PendingUpdate {
                    version: ver,
                    zip_url: zip.browser_download_url.clone(),
                    sha256_url: sha.browser_download_url.clone(),
                    notes: info.body,
                },
            ));
        }
    }
    best.map(|(_, u)| u)
}

/// 查询最新 Release 并与当前版本比较；有更新返回待装信息。
pub fn check_latest_release() -> Result<Option<PendingUpdate>, String> {
    let releases = fetch_releases()?;
    let current = env!("CARGO_PKG_VERSION");
    let picked = pick_latest_update(releases, current);
    crate::trace_log(&format!(
        "updater: check current={current} result={}",
        picked
            .as_ref()
            .map(|p| p.version.as_str())
            .unwrap_or("up-to-date")
    ));
    Ok(picked)
}

/// 解析 `.sha256` 文本中的哈希（取前 64 个十六进制字符，格式无关）。
fn parse_sha256(text: &str) -> Option<String> {
    let hex: String = text
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_lowercase();
    (hex.len() == 64).then_some(hex)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn fmt_mb(bytes: u64) -> String {
    format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
}

/// 单镜像单次尝试：支持 Range 续传，返回累计字节数。
fn attempt_download(
    client: &reqwest::blocking::Client,
    full_url: &str,
    dest: &Path,
    sink: &Mutex<Vec<ProgressEvent>>,
) -> Result<u64, String> {
    let mut existing = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    let mut req = client.get(full_url);
    if existing > 0 {
        req = req.header("Range", format!("bytes={existing}-"));
    }
    let mut resp = req.send().map_err(|e| e.to_string())?;
    match resp.status().as_u16() {
        206 => { /* 续传 */ }
        200 => {
            // 服务器不支持 Range，从头下载。
            existing = 0;
        }
        416 => {
            return Err("HTTP 416".into());
        }
        s => {
            return Err(format!("HTTP {s}"));
        }
    }
    let total = resp.content_length().map(|l| l + existing);
    let mut file = OpenOptions::new()
        .create(true)
        // 续传场景保留旧内容（fresh 下载用 set_len(0) 显式清空）。
        .truncate(false)
        .write(true)
        .open(dest)
        .map_err(|e| e.to_string())?;
    if existing == 0 {
        file.set_len(0).map_err(|e| e.to_string())?;
    } else {
        file.seek(SeekFrom::Start(existing))
            .map_err(|e| e.to_string())?;
    }
    let mut downloaded = existing;
    let mut last_emit = existing;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        downloaded += n as u64;
        if let Some(t) = total {
            if downloaded.saturating_sub(last_emit) >= 256 * 1024 {
                last_emit = downloaded;
                let pct = (downloaded * 100).checked_div(t).unwrap_or(0);
                emit(
                    sink,
                    ProgressEvent::Msg(format!(
                        "下载中 {pct}%（{}/{}）",
                        fmt_mb(downloaded),
                        fmt_mb(t)
                    )),
                );
            }
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(downloaded)
}

/// 多镜像顺序尝试 + 断点续传，镜像失败自动切换。
fn download_file(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
    sink: &Mutex<Vec<ProgressEvent>>,
) -> Result<u64, String> {
    for _round in 0..2 {
        for prefix in MIRROR_PREFIXES {
            let full = format!("{prefix}{url}");
            let label = if prefix.is_empty() {
                "官方直连".to_string()
            } else {
                format!("加速源 {}", prefix.trim_end_matches('/'))
            };
            match attempt_download(client, &full, dest, sink) {
                Ok(size) => {
                    emit(
                        sink,
                        ProgressEvent::Msg(format!("下载完成（{}）", fmt_mb(size))),
                    );
                    return Ok(size);
                }
                Err(e) => {
                    if e.contains("416") {
                        // 半成品比服务器内容长（换源/换版本）：清空重来。
                        let _ = fs::remove_file(dest);
                        continue;
                    }
                    emit(
                        sink,
                        ProgressEvent::Msg(format!("{label} 失败（{e}），切换下一个…")),
                    );
                }
            }
        }
    }
    Err("所有加速源均下载失败".into())
}

fn fetch_text_via_mirrors(client: &reqwest::blocking::Client, url: &str) -> Result<String, String> {
    let mut last_err = String::new();
    for prefix in MIRROR_PREFIXES {
        match client.get(format!("{prefix}{url}")).send() {
            Ok(resp) if resp.status().is_success() => {
                return resp.text().map_err(|e| e.to_string());
            }
            Ok(resp) => last_err = format!("HTTP {}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!("校验文件获取失败（{last_err}）"))
}

/// 解压 zip 到 dest，返回实际源目录（zip 内唯一顶层目录，或解压根）。
fn extract_zip(zip_path: &Path, dest: &Path) -> Result<PathBuf, String> {
    let file = File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        // enclosed_name 拒绝绝对路径与 .. 穿越（zip-slip）。
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    let mut dirs = Vec::new();
    let mut files = 0usize;
    for entry in fs::read_dir(dest).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            dirs.push(entry.path());
        } else {
            files += 1;
        }
    }
    if dirs.len() == 1 && files == 0 {
        Ok(dirs.remove(0))
    } else {
        Ok(dest.to_path_buf())
    }
}

/// 包内 version.json 的语义版本必须与发布版本一致，否则判定资产错配。
fn check_package_version(source: &Path, pending: &PendingUpdate) -> Result<(), String> {
    let manifest_path = source.join("version.json");
    let text = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("读取包内 version.json 失败：{e}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 version.json 失败：{e}"))?;
    let semantic = manifest
        .get("semantic_version")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if semantic != pending.version {
        return Err(format!(
            "包内版本 {semantic} 与发布版本 {} 不一致，已中止安装",
            pending.version
        ));
    }
    Ok(())
}

/// 将 BAT/VBS 安装脚本编码为 Windows 脚本引擎可执行的本地代码页字节。
/// 优先复用 `stock_core::update_install::encode_gbk`（与阶段5对拍一致）；
/// 遇到静态映射表未覆盖的中文目录字符（如 `D:\软件\stock-app`）时，
/// 在 Windows 上回退到系统 ANSI 代码页（简体中文即 CP936/GBK）。
fn encode_script_bytes(text: &str) -> Result<Vec<u8>, String> {
    match stock_core::update_install::encode_gbk(text) {
        Ok(bytes) => Ok(bytes),
        Err(err) => {
            #[cfg(windows)]
            {
                let _ = err;
                // 先用 CP936 (GBK) 编码（即使在英文版 Windows/CI 上也有效），失败再退回 CP_ACP。
                encode_windows_codepage(text, 936).or_else(|_| encode_windows_codepage(text, 0))
            }
            #[cfg(not(windows))]
            {
                Err(format!("渲染安装脚本失败（路径含不可编码字符？）：{err}"))
            }
        }
    }
}

#[cfg(windows)]
fn encode_windows_codepage(text: &str, code_page: u32) -> Result<Vec<u8>, String> {
    const WC_NO_BEST_FIT_CHARS: u32 = 0x0400;
    unsafe extern "system" {
        fn WideCharToMultiByte(
            code_page: u32,
            flags: u32,
            wide_char_str: *const u16,
            wide_char_len: i32,
            multi_byte_str: *mut u8,
            multi_byte_len: i32,
            default_char: *const u8,
            used_default_char: *mut i32,
        ) -> i32;
    }
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut used_default: i32 = 0;
    // SAFETY: `wide` 非空且只读；首轮传 null/0 查询目标代码页缓冲长度。
    let needed = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide.as_ptr(),
            wide.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            &mut used_default,
        )
    };
    if needed <= 0 {
        return Err(format!("Windows 代码页 {code_page} 编码安装脚本失败"));
    }
    let mut buf = vec![0u8; needed as usize];
    used_default = 0;
    // SAFETY: `buf` 容量严格等于首轮返回的 `needed`，写入不会越界。
    let written = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide.as_ptr(),
            wide.len() as i32,
            buf.as_mut_ptr(),
            needed,
            std::ptr::null(),
            &mut used_default,
        )
    };
    if written <= 0 || used_default != 0 {
        return Err(format!(
            "安装路径包含 Windows 代码页 {code_page} 无法编码的字符"
        ));
    }
    Ok(buf)
}

/// 写 GBK/ANSI 安装脚本并启动 VBS（BAT 完成替换与重启）。
fn install_update(source: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app_dir = exe.parent().ok_or("无法定位安装目录")?.to_path_buf();
    let cfg_dir = crate::config::data_dir();
    let tmp_root = std::env::temp_dir().join(format!("stock-app-update-{}", std::process::id()));
    let bat_path = cfg_dir.join("update.bat");
    let vbs_path = cfg_dir.join("update_silent.vbs");
    let paths = stock_core::update_install::InstallPaths {
        app_dir: app_dir.to_string_lossy().into_owned(),
        temp_dir: tmp_root.to_string_lossy().into_owned(),
        source_dir: source.to_string_lossy().into_owned(),
        config_dir: cfg_dir.to_string_lossy().into_owned(),
        bat_path: bat_path.to_string_lossy().into_owned(),
        vbs_path: vbs_path.to_string_lossy().into_owned(),
        main_exe_name: exe
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "stock-app.exe".to_string()),
        current_pid: std::process::id(),
    };
    let bat_utf8 = stock_core::update_install::render_bat_utf8(&paths);
    let vbs_utf8 = stock_core::update_install::render_vbs_utf8(&paths);
    let bat_bytes = encode_script_bytes(&bat_utf8)?;
    let vbs_bytes = encode_script_bytes(&vbs_utf8)?;
    fs::write(&bat_path, &bat_bytes).map_err(|e| e.to_string())?;
    fs::write(&vbs_path, &vbs_bytes).map_err(|e| e.to_string())?;
    // 清理上次更新的结果标记，避免读到旧结论。
    let _ = fs::remove_file(cfg_dir.join("update_complete.txt"));
    let _ = fs::remove_file(cfg_dir.join("update_failed.txt"));
    if !stock_core::update_install::facade_apply_allowed(&paths.vbs_path, vbs_path.is_file()) {
        return Err("更新脚本未能写入，已中止安装".into());
    }
    crate::trace_log(&format!(
        "updater: launching install script (source={} app={})",
        paths.source_dir, paths.app_dir
    ));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("wscript.exe")
            .arg(&vbs_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("启动安装脚本失败：{e}"))?;
    }
    Ok(())
}

/// 下载 → 校验 → 解压 → 安装的完整流程（后台线程调用）。
/// 终态通过 `ProgressEvent::Done` 恰好推送一次。
pub fn download_and_install(pending: &PendingUpdate, sink: &Mutex<Vec<ProgressEvent>>) {
    let result = (|| -> Result<String, String> {
        if !stock_core::update_install::facade_download_allowed(true) {
            return Err("无发布信息，拒绝下载".into());
        }
        let tmp = std::env::temp_dir().join(format!("stock-app-update-{}", std::process::id()));
        fs::create_dir_all(&tmp).map_err(|e| format!("创建临时目录失败：{e}"))?;
        let zip_path = tmp.join(format!("stock-app-{}.zip", pending.version));
        let client = download_client()?;
        emit(sink, ProgressEvent::Msg("正在从加速源下载更新包…".into()));
        download_file(&client, &pending.zip_url, &zip_path, sink)?;
        emit(sink, ProgressEvent::Msg("正在获取校验值…".into()));
        let sha_text = fetch_text_via_mirrors(&client, &pending.sha256_url)?;
        let expected = parse_sha256(&sha_text).ok_or("校验文件格式异常")?;
        emit(sink, ProgressEvent::Msg("正在校验 SHA-256…".into()));
        let actual = sha256_file(&zip_path)?;
        if actual != expected {
            return Err("SHA-256 校验失败（下载可能损坏），已中止安装".into());
        }
        emit(sink, ProgressEvent::Msg("正在解压更新包…".into()));
        let source = extract_zip(&zip_path, &tmp.join("extract"))?;
        check_package_version(&source, pending)?;
        emit(sink, ProgressEvent::Msg("正在准备安装…".into()));
        install_update(&source)?;
        Ok(format!(
            "更新 {} 已启动，程序将自动退出并重启。",
            pending.version
        ))
    })();
    emit(
        sink,
        ProgressEvent::Done(result.map_err(|e| {
            crate::trace_log(&format!("updater FAILED: {e}"));
            e
        })),
    );
}

/// `--check-update`：只检查并打印，返回进程退出码。
pub fn cli_check_update() -> i32 {
    let current = env!("CARGO_PKG_VERSION");
    match check_latest_release() {
        Ok(Some(pending)) => {
            println!("发现新版本 {}（当前 {current}）", pending.version);
            println!("发布页: {RELEASE_PAGE}");
            let notes = pending.notes.trim();
            if !notes.is_empty() {
                println!("--- 更新说明 ---");
                println!("{notes}");
            }
            1
        }
        Ok(None) => {
            println!("已是最新版本 {current}。");
            0
        }
        Err(e) => {
            eprintln!("检查更新失败：{e}");
            eprintln!("可手动访问发布页: {RELEASE_PAGE}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_versions_parse_and_compare() {
        assert_eq!(parse_tag_version("v1.1.0").as_deref(), Some("1.1.0"));
        assert_eq!(parse_tag_version("stock_monitor_v4.11.0"), None);
        assert_eq!(parse_tag_version("1.2.3").as_deref(), Some("1.2.3"));
        assert_eq!(parse_tag_version("v1.1"), None);
        assert_eq!(parse_tag_version("v1.1.0-beta.1"), None);
        assert_eq!(parse_tag_version("release-1.1.0"), None);
    }

    #[test]
    fn pick_latest_ignores_python_legacy_and_picks_highest_rust_release() {
        let asset = |name: &str| ReleaseAsset {
            name: name.to_string(),
            browser_download_url: format!(
                "https://github.com/leo8912/stock_monitor/releases/download/x/{name}"
            ),
        };
        let releases = vec![
            ReleaseInfo {
                tag_name: "stock_monitor_v4.11.0".into(),
                draft: false,
                prerelease: false,
                body: "legacy python".into(),
                assets: vec![asset("stock_monitor.zip"), asset("sha256.txt")],
            },
            ReleaseInfo {
                tag_name: "v1.1.0".into(),
                draft: false,
                prerelease: false,
                body: "current".into(),
                assets: vec![
                    asset("stock-app-1.1.0.zip"),
                    asset("stock-app-1.1.0.zip.sha256"),
                ],
            },
            ReleaseInfo {
                tag_name: "v1.3.0-rc.1".into(),
                draft: false,
                prerelease: true,
                body: "pre".into(),
                assets: vec![
                    asset("stock-app-1.3.0.zip"),
                    asset("stock-app-1.3.0.zip.sha256"),
                ],
            },
            ReleaseInfo {
                tag_name: "v1.2.0".into(),
                draft: false,
                prerelease: false,
                body: "new!".into(),
                assets: vec![
                    asset("stock-app-1.2.0.zip"),
                    asset("stock-app-1.2.0.zip.sha256"),
                ],
            },
        ];
        assert!(pick_latest_update(
            releases[..2]
                .iter()
                .map(|r| ReleaseInfo {
                    tag_name: r.tag_name.clone(),
                    draft: r.draft,
                    prerelease: r.prerelease,
                    body: r.body.clone(),
                    assets: r
                        .assets
                        .iter()
                        .map(|a| ReleaseAsset {
                            name: a.name.clone(),
                            browser_download_url: a.browser_download_url.clone()
                        })
                        .collect(),
                })
                .collect(),
            "1.1.0"
        )
        .is_none());
        let got = pick_latest_update(releases, "1.1.0").expect("should pick v1.2.0");
        assert_eq!(got.version, "1.2.0");
        assert_eq!(got.notes, "new!");
    }

    #[test]
    fn semantic_compare_ignores_build_suffix() {
        assert_eq!(version_cmp("1.1.1", "1.1.0"), Ordering::Greater);
        assert_eq!(version_cmp("1.1.0", "1.1.0"), Ordering::Equal);
        assert_eq!(version_cmp("1.0.9", "1.1.0"), Ordering::Less);
        assert_eq!(version_cmp("2.0.0", "1.9.9"), Ordering::Greater);
    }

    #[test]
    fn sha_text_parses_first_hash() {
        assert_eq!(
            parse_sha256("ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789  stock-app-1.1.0.zip"),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".into())
        );
        assert_eq!(parse_sha256("short"), None);
    }

    #[cfg(windows)]
    #[test]
    fn script_encoding_supports_chinese_install_dir() {
        let paths = stock_core::update_install::InstallPaths {
            app_dir: r"D:\软件\stock-app".into(),
            temp_dir: r"C:\Temp\stock-app-update-1".into(),
            source_dir: r"C:\Temp\stock-app-update-1\extract".into(),
            config_dir: r"D:\软件\stock-app\data".into(),
            bat_path: r"D:\软件\stock-app\data\update.bat".into(),
            vbs_path: r"D:\软件\stock-app\data\update_silent.vbs".into(),
            main_exe_name: "stock-app.exe".into(),
            current_pid: 1234,
        };
        let bat = stock_core::update_install::render_bat_utf8(&paths);
        let vbs = stock_core::update_install::render_vbs_utf8(&paths);
        let bat_bytes = encode_script_bytes(&bat).expect("bat should encode Chinese install dir");
        let vbs_bytes = encode_script_bytes(&vbs).expect("vbs should encode Chinese install dir");
        assert!(!bat_bytes.is_empty());
        assert!(!vbs_bytes.is_empty());
    }
}
