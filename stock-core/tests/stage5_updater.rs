//! 阶段 5 · T03 离线单测：自动更新纯决策 + BAT/VBS GBK 编码 + 日志清理决策。
//!
//! 30 个单测，全部使用**固定构造数据**（固定 release_info / 固定 URL 集 /
//! 固定字节 / 注入 `now` / fake response / 注入路径），零随机、零真时钟、
//! 零网络、零文件系统副作用；数值容差 1e-9，文本 / 枚举 / int / bool /
//! BAT·VBS 文本与字节 / 版本号逐字符（逐字节）零容差。
//!
//! `EXPECTED_BAT_BYTES` / `EXPECTED_VBS_BYTES` 是独立 golden：由真源
//! `installer.py:84-134` 模板文本 + 固定注入路径经 Python
//! `str.encode("gbk")` 生成，Rust 侧由 UTF-8 模板 + `GBK_MAP` 自行编码，
//! 两侧逐字节比对（禁止编译期嵌入 golden 字节的自证循环）。

use std::cmp::Ordering;

use stock_core::log_cleaner::{clean_old_logs, cutoff_secs, CleanOutcome, LogEntry};
use stock_core::stage5_error::Stage5Error;
use stock_core::update_install::{
    bat_escape, encode_gbk, facade_apply_allowed, facade_download_allowed, gbk_map_lookup,
    render_bat_utf8, render_install_scripts, render_vbs_utf8, InstallPaths, BAT_TEMPLATE, GBK_MAP,
    VBS_TEMPLATE,
};
use stock_core::updater::{
    build_download_urls, build_range_header, check_update_available, compare_pep440_strings,
    extract_body_sha256, find_zip_asset, get_update_mirrors, is_official_url, is_valid_sha256,
    normalize_tag_name, parse_content_range_start, parse_content_range_total, parse_pep440,
    read_version_from_toml, resolve_version, resume_decide, resume_is_complete, sha256_hex_upper,
    verify_hash_decide, FakeResponse, HashResponse, HashVerifyInput, HashVerifyOutcome, MirrorRaw,
    Pep440Version, PreRelease, RejectReason, ReleaseAsset, ReleaseInfo, ResumeAction, ResumeState,
    CHUNK_SIZE, CONNECT_TIMEOUT_SECS, FALLBACK_VERSION, MAX_RETRIES, OFFICIAL_HOSTS,
    READ_TIMEOUT_SECS,
};

/// 固定下载文件字节（对应 `test_app_updater.py:250` 的 payload）。
const PAYLOAD: &[u8] = b"hello update payload";
/// 该字节的 SHA-256 大写 hex（由 Python `hashlib` 独立产出）。
const PAYLOAD_HASH: &str = "84734212296E02E7878775D6983B6EF358F74DD59A3914DB5C568E946BC18F4A";
/// 官方域哈希文件 URL（5 域白名单之一）。
const OFFICIAL_HASH_URL: &str =
    "https://github.com/leo8912/stock_monitor/releases/download/v4.10.10/sha256.txt";

/// golden-p5 `gbk_map_source.json` 登记的 81 个去重非 ASCII 字符：
/// BAT 模板 `::` 注释 69 + 6 组 fixture 注入路径 19 − 重叠 7。
///
/// 该常量是跨 worker 的「映射表来源登记」契约，字符本身是 GBK 码表常量数据、
/// **不是 golden 输出字节**；Rust 侧仍由 `GBK_MAP` 自行编码，字节正确性由
/// 下方 `render_install_scripts_gbk_bytes` 的 6 组摘要断言独立锁定。
const GOLDEN_GBK_SOURCE_CHARS: &str =
    "一个临为主他件例保入全其写出功动包占可名启因在外多失如完实客序录待成户换控放文新时更替最有果标没测清点理用监目确票秒程端等股能行被要记试败运进退释重间险需额（）：";

/// 固定注入的中文路径样本（所有汉字均登记在 `GBK_MAP` 中）。
fn fixture_paths() -> InstallPaths {
    InstallPaths {
        app_dir: r"C:\测试应用\100%主程序".to_string(),
        temp_dir: r"C:\测试应用\临时更新".to_string(),
        source_dir: r"C:\测试应用\临时更新\源目录".to_string(),
        config_dir: r"C:\测试应用\.配置".to_string(),
        bat_path: r"C:\测试应用\更新脚本.bat".to_string(),
        vbs_path: r"C:\测试应用\静默脚本.vbs".to_string(),
        main_exe_name: "stock_monitor.exe".to_string(),
        current_pid: 4242,
    }
}

/// 构造 golden-p5 `install_scripts.json` C-26 的 6 组固定注入路径，
/// 用于跨 worker 逐字节对拍（期望摘要由真源模板 + Python GBK 编码独立产出）。
fn golden_install_paths(
    app: &str,
    temp: &str,
    source: &str,
    config: &str,
    bat: &str,
    vbs: &str,
    pid: u32,
) -> InstallPaths {
    InstallPaths {
        app_dir: app.to_string(),
        temp_dir: temp.to_string(),
        source_dir: source.to_string(),
        config_dir: config.to_string(),
        bat_path: bat.to_string(),
        vbs_path: vbs.to_string(),
        main_exe_name: "stock_monitor.exe".to_string(),
        current_pid: pid,
    }
}

fn release_with_tag(tag: &str) -> ReleaseInfo {
    ReleaseInfo {
        tag_name: Some(tag.to_string()),
        body: None,
        assets: Vec::new(),
    }
}

fn hash_response(status_code: i64, text: &str) -> HashResponse {
    HashResponse {
        status_code,
        text: text.to_string(),
    }
}

/// 构造 `verify_hash_decide` 的输入：`hash_url` 为 `None` 时只有普通 asset。
fn base_verify_input(
    hash_url: Option<&str>,
    body: Option<&str>,
    response: Option<HashResponse>,
) -> HashVerifyInput {
    let assets = match hash_url {
        Some(url) => vec![ReleaseAsset {
            name: "sha256.txt".to_string(),
            browser_download_url: url.to_string(),
        }],
        None => vec![ReleaseAsset {
            name: "update.zip".to_string(),
            browser_download_url: "https://github.com/x/y/update.zip".to_string(),
        }],
    };
    HashVerifyInput {
        assets,
        body: body.map(str::to_string),
        hash_response: response,
        file_data: PAYLOAD.to_vec(),
        compute_error: false,
    }
}

fn fake(
    status_code: i64,
    content_range: Option<&str>,
    content_length: Option<i64>,
    chunk_size: usize,
    cancelled: bool,
) -> FakeResponse {
    FakeResponse {
        status_code,
        content_range: content_range.map(str::to_string),
        content_length,
        chunk_size,
        cancelled,
    }
}

// ── A12 版本解析（3）──────────────────────────────────────────────────────

#[test]
fn read_version_toml_exact() {
    assert_eq!(
        read_version_from_toml("version = \"4.10.10\"\n").as_deref(),
        Some("4.10.10")
    );
    assert_eq!(
        read_version_from_toml("[project]\nname = \"stock_monitor\"\nversion = '4.10.10'\n")
            .as_deref(),
        Some("4.10.10")
    );
    assert_eq!(
        read_version_from_toml("version=4.10.10\n").as_deref(),
        Some("4.10.10")
    );
    assert_eq!(
        read_version_from_toml("   version   =   \"1.2.3\"   \n").as_deref(),
        Some("1.2.3")
    );
    assert_eq!(read_version_from_toml(""), None);
}

#[test]
fn read_version_toml_reject_versioning_and_inline_comment() {
    assert_eq!(
        read_version_from_toml("versioning = \"9.9.9\"\nversion = \"4.10.10\"\n").as_deref(),
        Some("4.10.10")
    );
    assert_eq!(read_version_from_toml("versioning = \"9.9.9\"\n"), None);
    assert_eq!(
        read_version_from_toml("version = \"4.10.10\"  # 唯一版本来源\n").as_deref(),
        Some("4.10.10")
    );
    assert_eq!(
        read_version_from_toml("version = '2.0.0' # comment\n").as_deref(),
        Some("2.0.0")
    );
    assert_eq!(read_version_from_toml("version = \"\"  # empty\n"), None);
    assert_eq!(read_version_from_toml("Version = \"1.0\"\n"), None);
}

#[test]
fn resolve_version_priority() {
    assert_eq!(
        resolve_version(Some("version = \"4.10.10\"\n"), Some("1.0.0")),
        "4.10.10"
    );
    assert_eq!(
        resolve_version(Some("[project]\nname = \"stock_monitor\"\n"), Some("3.2.1")),
        "3.2.1"
    );
    assert_eq!(resolve_version(None, Some("2.0.0")), "2.0.0");
    assert_eq!(resolve_version(None, None), FALLBACK_VERSION);
    assert_eq!(
        resolve_version(Some("no version here\n"), Some("")),
        FALLBACK_VERSION
    );
}

// ── A13 Release 比较（4 组：tag 2 + pep440 2，共 5 个测试）────────────────

#[test]
fn normalize_tag_prefix_and_none() {
    assert_eq!(
        normalize_tag_name(Some("stock_monitor_v4.10.10")),
        "4.10.10"
    );
    assert_eq!(normalize_tag_name(Some("stock_monitor_4.10.10")), "4.10.10");
    assert_eq!(normalize_tag_name(Some("v1.2.3")), "1.2.3");
    assert_eq!(normalize_tag_name(None), "");
    assert_eq!(normalize_tag_name(Some("")), "");
}

#[test]
fn normalize_tag_preserves_inner_v() {
    // 修正真源缺陷（契约第十七节 17-05）：只去掉首个前导 v，dev 段必须保留。
    assert_eq!(normalize_tag_name(Some("1.0.dev1")), "1.0.dev1");
    assert_eq!(
        normalize_tag_name(Some("stock_monitor_v1.0.dev1")),
        "1.0.dev1"
    );
    assert_eq!(normalize_tag_name(Some("v1.0.dev1")), "1.0.dev1");
    assert_eq!(normalize_tag_name(Some("vdev")), "dev");
    // 修正后 1.0.dev1 是合法 PEP 440 串。
    assert!(parse_pep440(&normalize_tag_name(Some("1.0.dev1"))).is_some());
}

#[test]
fn parse_pep440_epoch_pre_post_dev_local() {
    let v = parse_pep440("1!2.3.0rc1.post2.dev3+Ubuntu-1").expect("应可解析");
    assert_eq!(v.epoch, 1);
    assert_eq!(v.release, vec![2, 3, 0]);
    assert_eq!(v.pre, Some(PreRelease::Rc(1)));
    assert_eq!(v.post, Some(2));
    assert_eq!(v.dev, Some(3));
    assert_eq!(v.local.as_deref(), Some("ubuntu.1"));

    let alpha = Pep440Version::parse("1.0alpha2").expect("alpha");
    assert_eq!(alpha.pre, Some(PreRelease::Alpha(2)));
    let beta = parse_pep440("1.0b2").expect("beta");
    assert_eq!(beta.pre, Some(PreRelease::Beta(2)));
    let preview = parse_pep440("1.0preview1").expect("preview");
    assert_eq!(preview.pre, Some(PreRelease::Rc(1)));
    let implicit_post = parse_pep440("1.0-1").expect("implicit post");
    assert_eq!(implicit_post.post, Some(1));
    let dev = parse_pep440("1.0.dev1").expect("dev");
    assert_eq!(dev.dev, Some(1));
    let plain = parse_pep440("v1.2.3").expect("leading v");
    assert_eq!(plain.release, vec![1, 2, 3]);
    assert_eq!(plain.pre, None);
    assert_eq!(plain.local, None);
    assert_eq!(parse_pep440("0.0.0-dev").unwrap().dev, Some(0));
    assert_eq!(parse_pep440("01.02").unwrap().release, vec![1, 2]);
    assert_eq!(parse_pep440("1.0.post").unwrap().post, Some(0));
    assert_eq!(parse_pep440("1.0dev").unwrap().dev, Some(0));
    assert_eq!(parse_pep440("1.0_de_v1"), None);
    assert_eq!(parse_pep440(""), None);
}

#[test]
fn compare_pep440_ordering_12cases() {
    // 12 组固定版本对，期望值由 venv 内 packaging.version.Version 实跑产出。
    let cases: &[(&str, &str, Ordering)] = &[
        ("4.10.10", "4.10.9", Ordering::Greater),
        ("1.0", "1.0.0", Ordering::Equal),
        ("1.0a1", "1.0", Ordering::Less),
        ("1.0.dev1", "1.0a1", Ordering::Less),
        ("1.0", "1.0.dev1", Ordering::Greater),
        ("1.0.post1", "1.0", Ordering::Greater),
        ("1!1.0", "2.0", Ordering::Greater),
        ("1.0b1", "1.0rc1", Ordering::Less),
        ("1.0+abc", "1.0", Ordering::Greater),
        ("1.0+1", "1.0+abc", Ordering::Greater),
        ("0.0.0-dev", "4.10.10", Ordering::Less),
        ("1.0.post1.dev1", "1.0.post1", Ordering::Less),
    ];
    for (a, b, expected) in cases {
        assert_eq!(
            compare_pep440_strings(a, b),
            Some(*expected),
            "版本对 {a} vs {b}"
        );
    }
}

#[test]
fn compare_pep440_invalid_none() {
    assert_eq!(compare_pep440_strings("nope", "1.0"), None);
    assert_eq!(compare_pep440_strings("1.0", "???"), None);
    assert_eq!(compare_pep440_strings("", "1.0"), None);
    assert_eq!(compare_pep440_strings("1.0-de1", "1.0"), None);
    assert_eq!(compare_pep440_strings("1.0.de1", "1.0"), None);
}

#[test]
fn check_update_available_all_branches() {
    assert_eq!(check_update_available(None, "4.10.10"), None);
    assert_eq!(
        check_update_available(Some(&ReleaseInfo::default()), "4.10.10"),
        None
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("")), "4.10.10"),
        None
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("not-a-version")), "4.10.10"),
        None
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("v4.10.11")), "bad-version"),
        None
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("stock_monitor_v4.10.11")), "4.10.10"),
        Some(true)
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("v4.10.10")), "4.10.10"),
        Some(false)
    );
    assert_eq!(
        check_update_available(Some(&release_with_tag("v4.10.9")), "4.10.10"),
        Some(false)
    );
    // 修正前 dev 被破坏成 1.0.de1 导致 None；保留 dev 后可正常比较（1.0.dev1 < 4.10.10）。
    assert_eq!(
        check_update_available(Some(&release_with_tag("v1.0.dev1")), "4.10.10"),
        Some(false)
    );
}

// ── A14 / A15 镜像与 URL（5）──────────────────────────────────────────────

#[test]
fn mirrors_list_and_multiline() {
    assert_eq!(
        get_update_mirrors(&MirrorRaw::List(vec![
            "https://a.example".to_string(),
            "https://b.example/".to_string(),
            "not-a-url".to_string(),
        ])),
        vec!["https://a.example/", "https://b.example/"]
    );
    assert_eq!(
        get_update_mirrors(&MirrorRaw::Text(
            "https://a.example/\n# comment\nhttps://b.example".to_string()
        )),
        vec!["https://a.example/", "https://b.example/"]
    );
    assert_eq!(
        get_update_mirrors(&MirrorRaw::Text(
            "https://a.example,\r\nhttps://b.example".to_string()
        )),
        vec!["https://a.example/", "https://b.example/"]
    );
    // list 元素整体作为一项，不按逗号切分（真源 :56-57）。
    assert_eq!(
        get_update_mirrors(&MirrorRaw::List(vec![
            "https://a.example,https://b.example".to_string()
        ])),
        vec!["https://a.example,https://b.example/"]
    );
}

#[test]
fn mirrors_comment_slash_protocol_dedup() {
    let raw = MirrorRaw::Text(
        "  # 注释\nftp://bad/x\nhttps://ok.example\nhttps://ok.example/\nhttp://ok2.example\n\n#another\nhttps://ok.example".to_string(),
    );
    assert_eq!(
        get_update_mirrors(&raw),
        vec!["https://ok.example/", "http://ok2.example/"]
    );
    // 行内 # 不剥离（真源只跳过以 # 开头的项）：该项含空格，仍以 https:// 开头故保留。
    assert_eq!(
        get_update_mirrors(&MirrorRaw::Text("https://a.example # inline".to_string())),
        vec!["https://a.example # inline/"]
    );
}

#[test]
fn mirrors_other_and_no_builtin() {
    assert!(get_update_mirrors(&MirrorRaw::Other).is_empty());
    assert!(get_update_mirrors(&MirrorRaw::List(Vec::new())).is_empty());
    assert!(get_update_mirrors(&MirrorRaw::Text("# only comments\n".to_string())).is_empty());
    // 不内置任何镜像（含失效镜像 mirror.ghproxy.com / gh.ddlc.top）。
    let official = "https://github.com/o/r/releases/download/v1/app.zip";
    let urls = build_download_urls(official, &[]);
    let joined = urls
        .iter()
        .map(|(_, url)| url.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!joined.contains("mirror.ghproxy.com"));
    assert!(!joined.contains("gh.ddlc.top"));
    assert!(!joined.contains("https://ghproxy"));
}

#[test]
fn build_download_urls_mirror_before_official() {
    let official = "https://github.com/o/r/releases/download/v1/app.zip";
    let mirrors = [
        "https://m1.example/".to_string(),
        "https://m2.example/".to_string(),
    ];
    assert_eq!(
        build_download_urls(official, &mirrors),
        vec![
            (
                "镜像1".to_string(),
                format!("https://m1.example/{official}")
            ),
            (
                "镜像2".to_string(),
                format!("https://m2.example/{official}")
            ),
            ("GitHub原始地址".to_string(), official.to_string()),
        ]
    );
}

#[test]
fn build_download_urls_empty_only_official() {
    let official = "https://github.com/o/r/releases/download/v1/app.zip";
    assert_eq!(
        build_download_urls(official, &[]),
        vec![("GitHub原始地址".to_string(), official.to_string())]
    );
    let with_dup = build_download_urls(
        official,
        &[
            "https://m.example/".to_string(),
            "https://m.example/".to_string(),
        ],
    );
    assert_eq!(with_dup.len(), 3);
    assert_eq!(with_dup.last().unwrap().0, "GitHub原始地址");
}

// ── A16 校验 4 纯函数 + content-range（5）─────────────────────────────────

#[test]
fn is_official_url_5hosts_port443() {
    for host in OFFICIAL_HOSTS {
        assert!(
            is_official_url(&format!("https://{host}/releases/download/v1/x.zip")),
            "{host} 应属于官方域"
        );
    }
    assert_eq!(OFFICIAL_HOSTS.len(), 5);
    assert!(is_official_url("https://github.com"));
    assert!(is_official_url("https://github.com:443/x"));
    assert!(is_official_url("https://GITHUB.COM/x"));
    assert!(is_official_url("HTTPS://api.github.com/x"));
    assert!(is_official_url(
        "https://user:token@raw.githubusercontent.com/x"
    ));
    assert!(is_official_url("https://github.com:/x"));
    assert!(is_official_url("https://codeload.github.com/a/b?x=1#f"));
}

#[test]
fn is_official_url_reject_http_badport() {
    assert!(!is_official_url(""));
    assert!(!is_official_url("not a url"));
    assert!(!is_official_url("http://github.com/x"));
    assert!(!is_official_url("ftp://github.com/x"));
    assert!(!is_official_url("https://github.com:444/x"));
    assert!(!is_official_url("https://github.com:abc/x"));
    assert!(!is_official_url("https://github.com:99999/x"));
    assert!(!is_official_url("https://evil.example.com/x"));
    assert!(!is_official_url("https://github.com.attacker.com/x"));
    assert!(!is_official_url("https://notgithub.com/x"));
    assert!(!is_official_url("https:///x"));
    assert!(!is_official_url("https://github.com:443:444/x"));
}

#[test]
fn is_valid_sha256_strip_64hex() {
    let lower = "abcdef0123456789".repeat(4);
    assert!(is_valid_sha256(&lower));
    assert!(is_valid_sha256(&format!(
        "  {}  \n",
        lower.to_ascii_uppercase()
    )));
    assert!(!is_valid_sha256(""));
    assert!(!is_valid_sha256("   "));
    assert!(!is_valid_sha256(&"0".repeat(63)));
    assert!(!is_valid_sha256(&"0".repeat(65)));
    assert!(!is_valid_sha256(&"z".repeat(64)));
    assert!(!is_valid_sha256("g".repeat(64).as_str()));
    assert!(is_valid_sha256(PAYLOAD_HASH));
}

#[test]
fn sha256_hex_upper_standard_vectors() {
    assert_eq!(
        sha256_hex_upper(b""),
        "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855"
    );
    assert_eq!(
        sha256_hex_upper(b"abc"),
        "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"
    );
    assert_eq!(sha256_hex_upper(PAYLOAD), PAYLOAD_HASH);
    let block: Vec<u8> = (0..(1 << 20)).map(|i| (i % 256) as u8).collect();
    assert_eq!(
        sha256_hex_upper(&block),
        "FBBAB289F7F94B25736C58BE46A994C441FD02552CC6022352E3D86D2FAB7C83"
    );
    // 填充边界（55/56/57/63/64/65/119/120/127/128 字节），由 Python hashlib 独立产出。
    let boundary: &[(usize, &str)] = &[
        (
            55,
            "463EB28E72F82E0A96C0A4CC53690C571281131F672AA229E0D45AE59B598B59",
        ),
        (
            56,
            "DA2AE4D6B36748F2A318F23E7AB1DFDF45ACDC9D049BD80E59DE82A60895F562",
        ),
        (
            57,
            "2FE741AF801CC238602AC0EC6A7B0C3A8A87C7FC7D7F02A3FE03D1C12EAC4D8F",
        ),
        (
            63,
            "29AF2686FD53374A36B0846694CC342177E428D1647515F078784D69CDB9E488",
        ),
        (
            64,
            "FDEAB9ACF3710362BD2658CDC9A29E8F9C757FCF9811603A8C447CD1D9151108",
        ),
        (
            65,
            "4BFD2C8B6F1EEC7A2AFEB48B934EE4B2694182027E6D0FC075074F2FABB31781",
        ),
        (
            119,
            "DA18797ED7C3A777F0847F429724A2D8CD5138E6ED2895C3FA1A6D39D18F7EC6",
        ),
        (
            120,
            "F52B23DB1FBB6DED89EF42A23CE0C8922C45F25C50B568A93BF1C075420BBB7C",
        ),
        (
            127,
            "92CA0FA6651EE2F97B884B7246A562FA71250FEDEFE5EBF270D31C546BFEA976",
        ),
        (
            128,
            "471FB943AA23C511F6F72F8D1652D9C880CFA392AD80503120547703E56A2BE5",
        ),
    ];
    for (n, expected) in boundary {
        let data: Vec<u8> = (0..*n).map(|i| (i % 256) as u8).collect();
        assert_eq!(sha256_hex_upper(&data).as_str(), *expected, "{n} 字节块");
    }
    // 冻结常量（纯数据，不触发任何 IO / 计时）。
    assert_eq!(CONNECT_TIMEOUT_SECS, 15);
    assert_eq!(READ_TIMEOUT_SECS, 30);
    assert_eq!(CHUNK_SIZE, 8192);
    assert_eq!(MAX_RETRIES, 3);
    assert_eq!(FALLBACK_VERSION, "0.0.0-dev");
}

#[test]
fn parse_content_range_start_and_total() {
    assert_eq!(parse_content_range_start("bytes 100-999/1234"), Some(100));
    assert_eq!(parse_content_range_start("bytes\t0-499/500"), Some(0));
    assert_eq!(parse_content_range_start("bytes 200-"), Some(200));
    assert_eq!(parse_content_range_start("bytes   9-10/11"), Some(9));
    assert_eq!(parse_content_range_start("octets 100-999/1234"), None);
    assert_eq!(parse_content_range_start("bytes 100"), None);
    assert_eq!(parse_content_range_start(" bytes 100-"), None);
    assert_eq!(parse_content_range_start("bytes100-"), None);
    assert_eq!(parse_content_range_start("bytes x-"), None);
    assert_eq!(parse_content_range_start(""), None);

    assert_eq!(parse_content_range_total("bytes 100-999/1234"), Some(1234));
    assert_eq!(parse_content_range_total("bytes 0-0/0"), Some(0));
    assert_eq!(parse_content_range_total("bytes 100-999/*"), None);
    assert_eq!(parse_content_range_total("bytes 100-999/"), None);
    assert_eq!(parse_content_range_total("bytes 100-999"), None);
    assert_eq!(parse_content_range_total(""), None);
}

// ── A17 fail-closed（3）───────────────────────────────────────────────────

#[test]
fn verify_hash_body_regex() {
    let hash = "a".repeat(64);
    assert_eq!(
        extract_body_sha256(&format!("SHA256: `{hash}`")).as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(
        extract_body_sha256(&format!("**SHA256**: `{hash}`")).as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(
        extract_body_sha256(&format!("SHA256**: `{hash}`")).as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(
        extract_body_sha256(&format!("SHA256*: {hash}")).as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(
        extract_body_sha256(&format!("prefix\nSHA256:\n   {hash}\nsuffix")).as_deref(),
        Some(hash.as_str())
    );
    // 保留原始大小写（真源 group(1) 原样返回）。
    let upper = "A".repeat(64);
    assert_eq!(
        extract_body_sha256(&format!("SHA256: {upper}")).as_deref(),
        Some(upper.as_str())
    );
    assert_eq!(extract_body_sha256("no hash here"), None);
    assert_eq!(extract_body_sha256("sha256: "), None);
    assert_eq!(extract_body_sha256("SHA256: short"), None);
    assert_eq!(extract_body_sha256("SHA256: "), None);
}

#[test]
fn verify_hash_fail_closed_matrix() {
    // ① 既无 sha256.txt、body 也无 hash → MissingHash，不发起 HTTP。
    let out = verify_hash_decide(&base_verify_input(
        None,
        Some("no hash here"),
        Some(hash_response(404, "")),
    ));
    assert_eq!(
        out,
        HashVerifyOutcome {
            accepted: false,
            reject_reason: RejectReason::MissingHash,
            cleaned: true,
            http_requested: false,
        }
    );

    // ② 哈希文件非官方域 → 立即拒绝且不发起请求（即便 body 有正确 hash）。
    let body = format!("SHA256: `{PAYLOAD_HASH}`");
    let out = verify_hash_decide(&base_verify_input(
        Some("https://evil.example.com/sha256.txt"),
        Some(&body),
        Some(hash_response(200, PAYLOAD_HASH)),
    ));
    assert_eq!(out.reject_reason, RejectReason::NonOfficialHost);
    assert!(!out.accepted);
    assert!(out.cleaned);
    assert!(!out.http_requested);

    // ③ 官方域但响应 404、无 body → MissingHash（HTTP 已尝试）。
    let out = verify_hash_decide(&base_verify_input(
        Some(OFFICIAL_HASH_URL),
        None,
        Some(hash_response(404, PAYLOAD_HASH)),
    ));
    assert_eq!(out.reject_reason, RejectReason::MissingHash);
    assert!(out.http_requested);
    assert!(out.cleaned);

    // ④ 官方域 200 但文本格式非法 → InvalidFormat（不会回退到 body）。
    let out = verify_hash_decide(&base_verify_input(
        Some(OFFICIAL_HASH_URL),
        Some(&body),
        Some(hash_response(200, "not-a-hash")),
    ));
    assert_eq!(out.reject_reason, RejectReason::InvalidFormat);
    assert!(out.http_requested);

    // ⑤ 哈希不匹配 → Mismatch，清理下载文件。
    let out = verify_hash_decide(&base_verify_input(
        Some("https://raw.githubusercontent.com/x/y/sha256.txt"),
        None,
        Some(hash_response(200, &"0".repeat(64))),
    ));
    assert_eq!(out.reject_reason, RejectReason::Mismatch);
    assert!(!out.accepted);
    assert!(out.cleaned);

    // ⑥ 官方域 + 正确大写 hash → 放行，不清理。
    let out = verify_hash_decide(&base_verify_input(
        Some("https://objects.githubusercontent.com/x/y/sha256.txt"),
        Some(""),
        Some(hash_response(200, &format!("  {PAYLOAD_HASH}\n"))),
    ));
    assert_eq!(
        out,
        HashVerifyOutcome {
            accepted: true,
            reject_reason: RejectReason::None,
            cleaned: false,
            http_requested: true,
        }
    );

    // ⑦ 无 sha256.txt 资产、body 提供（含 markdown 加粗）hash → 放行，不发起 HTTP。
    let out = verify_hash_decide(&base_verify_input(
        None,
        Some(&format!("**SHA256**: `{PAYLOAD_HASH}`")),
        None,
    ));
    assert_eq!(
        out,
        HashVerifyOutcome {
            accepted: true,
            reject_reason: RejectReason::None,
            cleaned: false,
            http_requested: false,
        }
    );

    // ⑧ 官方域但网络失败（hash_response = None）→ 回退 body 仍可放行，HTTP 已尝试。
    let out = verify_hash_decide(&base_verify_input(
        Some(OFFICIAL_HASH_URL),
        Some(&body),
        None,
    ));
    assert!(out.accepted);
    assert!(out.http_requested);
    assert!(!out.cleaned);
}

#[test]
fn verify_hash_compute_error_reject() {
    let mut input = base_verify_input(
        Some(OFFICIAL_HASH_URL),
        None,
        Some(hash_response(200, PAYLOAD_HASH)),
    );
    input.compute_error = true;
    assert_eq!(
        verify_hash_decide(&input),
        HashVerifyOutcome {
            accepted: false,
            reject_reason: RejectReason::Exception,
            cleaned: true,
            http_requested: true,
        }
    );

    let mut body_only = base_verify_input(None, Some(&format!("SHA256: `{PAYLOAD_HASH}`")), None);
    body_only.compute_error = true;
    let out = verify_hash_decide(&body_only);
    assert_eq!(out.reject_reason, RejectReason::Exception);
    assert!(!out.http_requested);
    assert!(!out.accepted);
}

// ── A18 续传决策状态机（3）────────────────────────────────────────────────

#[test]
fn resume_200_discard_and_restart() {
    assert_eq!(build_range_header(0), None);
    assert_eq!(build_range_header(-1), None);
    assert_eq!(build_range_header(400), Some("bytes=400-".to_string()));

    // 200 且本地已有部分：服务器忽略 Range → 丢弃本地部分、从头重下。
    let state = ResumeState {
        total_size: 1000,
        downloaded_size: 400,
        retry: 0,
    };
    let decision = resume_decide(&state, Some(&fake(200, None, Some(1000), 1000, false)));
    assert_eq!(decision.action, ResumeAction::CleanupRestart);
    assert_eq!(decision.state.total_size, 1000);
    assert_eq!(decision.state.downloaded_size, 0);
    assert_eq!(decision.range_header, None);

    // 200 从头下载且完整 → Success。
    let fresh = ResumeState {
        total_size: 0,
        downloaded_size: 0,
        retry: 0,
    };
    let decision = resume_decide(&fresh, Some(&fake(200, None, Some(10), 10, false)));
    assert_eq!(decision.action, ResumeAction::Success);
    assert_eq!(decision.state.total_size, 10);
    assert_eq!(decision.state.downloaded_size, 10);
    assert_eq!(decision.range_header, None);

    // 200 不完整 → Continue，Range 头按新的已下载量构造。
    let decision = resume_decide(&fresh, Some(&fake(200, None, Some(10), 4, false)));
    assert_eq!(decision.action, ResumeAction::Continue);
    assert_eq!(decision.state.downloaded_size, 4);
    assert_eq!(decision.state.retry, 1);
    assert_eq!(decision.range_header, Some("bytes=4-".to_string()));

    // 无法确定总长 / 未下载任何数据 → 重试而非判成功。
    let decision = resume_decide(&fresh, Some(&fake(200, None, None, 0, false)));
    assert_eq!(decision.action, ResumeAction::Continue);
    assert_eq!(decision.state.retry, 1);
}

#[test]
fn resume_206_start_mismatch_cleanup() {
    let state = ResumeState {
        total_size: 1000,
        downloaded_size: 400,
        retry: 0,
    };
    // 续传起点 500 != 本地 400 → 清理本地部分重下。
    let decision = resume_decide(
        &state,
        Some(&fake(206, Some("bytes 500-999/1000"), None, 500, false)),
    );
    assert_eq!(decision.action, ResumeAction::CleanupRestart);
    assert_eq!(decision.state.total_size, 0);
    assert_eq!(decision.state.downloaded_size, 0);
    assert_eq!(decision.range_header, None);

    // 起点一致且补齐 → Success。
    let decision = resume_decide(
        &state,
        Some(&fake(206, Some("bytes 400-999/1000"), None, 600, false)),
    );
    assert_eq!(decision.action, ResumeAction::Success);
    assert_eq!(decision.state.total_size, 1000);
    assert_eq!(decision.state.downloaded_size, 1000);
    assert_eq!(decision.range_header, Some("bytes=400-".to_string()));

    // Content-Range 尾部为 * → 无法确定总长，重试。
    let partial = ResumeState {
        total_size: 0,
        downloaded_size: 100,
        retry: 0,
    };
    let decision = resume_decide(
        &partial,
        Some(&fake(206, Some("bytes 100-999/*"), None, 100, false)),
    );
    assert_eq!(decision.action, ResumeAction::Continue);
    assert_eq!(decision.state.retry, 1);

    // 206 但下载仍不完整 → Continue（带续传 Range 头）。
    let decision = resume_decide(
        &state,
        Some(&fake(206, Some("bytes 400-699/1000"), None, 300, false)),
    );
    assert_eq!(decision.action, ResumeAction::Continue);
    assert_eq!(decision.state.downloaded_size, 700);
    assert_eq!(decision.range_header, Some("bytes=700-".to_string()));
}

#[test]
fn resume_complete_and_cancel() {
    let complete = ResumeState {
        total_size: 1000,
        downloaded_size: 1000,
        retry: 0,
    };
    assert!(resume_is_complete(&complete));
    let decision = resume_decide(&complete, Some(&fake(200, None, Some(1000), 1000, false)));
    assert_eq!(decision.action, ResumeAction::Success);
    assert_eq!(decision.state, complete);
    assert_eq!(decision.range_header, None);
    assert!(!resume_is_complete(&ResumeState {
        total_size: 0,
        downloaded_size: 0,
        retry: 0
    }));

    // 取消 → 清理并中止。
    let midway = ResumeState {
        total_size: 1000,
        downloaded_size: 400,
        retry: 1,
    };
    let decision = resume_decide(
        &midway,
        Some(&fake(206, Some("bytes 400-999/1000"), None, 100, true)),
    );
    assert_eq!(decision.action, ResumeAction::Cancelled);
    assert_eq!(decision.state.total_size, 0);
    assert_eq!(decision.state.downloaded_size, 0);
    assert_eq!(decision.range_header, None);

    // 网络失败：retry 未达上限 → Continue；达上限 → SwitchSource。
    let fresh = ResumeState {
        total_size: 1000,
        downloaded_size: 400,
        retry: 0,
    };
    let decision = resume_decide(&fresh, None);
    assert_eq!(decision.action, ResumeAction::Continue);
    assert_eq!(decision.state.retry, 1);
    assert_eq!(decision.range_header, Some("bytes=400-".to_string()));
    let exhausted = ResumeState {
        total_size: 1000,
        downloaded_size: 400,
        retry: MAX_RETRIES - 1,
    };
    let decision = resume_decide(&exhausted, None);
    assert_eq!(decision.action, ResumeAction::SwitchSource);
    assert_eq!(decision.state.retry, 0);

    // 非 200/206（如 416）→ 换源。
    let decision = resume_decide(&fresh, Some(&fake(416, None, None, 0, false)));
    assert_eq!(decision.action, ResumeAction::SwitchSource);
    assert_eq!(decision.state.retry, 0);
}

// ── A19 BAT/VBS + facade（4）──────────────────────────────────────────────

#[test]
fn bat_escape_and_render_bat_utf8() {
    assert_eq!(bat_escape("100%"), "100%%");
    assert_eq!(bat_escape("a!b%c"), "a!b%%c");
    assert_eq!(bat_escape("no percent"), "no percent");
    assert_eq!(bat_escape("%%"), "%%%%");
    assert!(BAT_TEMPLATE.contains("%wait_count%"));
    assert!(VBS_TEMPLATE.contains("{bat_path}"));

    let paths = fixture_paths();
    let bat = render_bat_utf8(&paths);
    // 模板自带 % 变量一律不转义。
    assert!(bat.contains("%wait_count%"));
    assert!(bat.contains("%errorlevel%"));
    assert!(bat.contains("%date% %time%"));
    assert!(bat.contains("%~dp0"));
    assert!(bat.contains("%~f0"));
    assert!(!bat.contains("%%wait_count%%"));
    assert!(!bat.contains("%%date%%"));
    assert!(!bat.contains("%%errorlevel%%"));
    // 注入路径 % 已转义；! 原样。
    assert!(bat.contains("100%%主程序"));
    assert!(!bat.contains("100%主程序"));
    // 占位符全部替换；pid 与 exe 就位。
    assert!(!bat.contains("{pid}"));
    assert!(!bat.contains("{cfg}"));
    assert!(bat.contains("tasklist /FI \"PID eq 4242\""));
    assert!(bat.contains(r##"xcopy /Y /E /H /R "C:\测试应用\临时更新\源目录\*""##));
    assert!(bat.contains("start \"\" \"C:\\测试应用\\100%%主程序\\stock_monitor.exe\""));
    assert!(bat.ends_with("exit /b 1\n"));
    assert!(!bat.contains('{'));
    assert!(!bat.contains('}'));
}

#[test]
fn encode_gbk_ascii_cjk_and_unmappable() {
    assert_eq!(encode_gbk("ABC-123\n").unwrap(), b"ABC-123\n".to_vec());
    assert_eq!(encode_gbk("").unwrap(), Vec::<u8>::new());
    // 汉字 / 全角标点逐字节 golden（Python str.encode("gbk") 独立产出）。
    assert_eq!(encode_gbk("测试").unwrap(), vec![0xB2, 0xE2, 0xCA, 0xD4]);
    assert_eq!(encode_gbk("中文").unwrap(), vec![0xD6, 0xD0, 0xCE, 0xC4]);
    assert_eq!(
        encode_gbk("测试应用（：）").unwrap(),
        vec![0xB2, 0xE2, 0xCA, 0xD4, 0xD3, 0xA6, 0xD3, 0xC3, 0xA3, 0xA8, 0xA3, 0xBA, 0xA3, 0xA9]
    );
    assert_eq!(gbk_map_lookup('测'), Some([0xB2, 0xE2]));
    assert_eq!(gbk_map_lookup('：'), Some([0xA3, 0xBA]));
    assert_eq!(gbk_map_lookup('中'), Some([0xD6, 0xD0]));
    assert_eq!(gbk_map_lookup('监'), Some([0xBC, 0xE0]));
    assert_eq!(gbk_map_lookup('控'), Some([0xBF, 0xD8]));
    assert_eq!(
        encode_gbk("股票监控").unwrap(),
        vec![0xB9, 0xC9, 0xC6, 0xB1, 0xBC, 0xE0, 0xBF, 0xD8]
    );
    assert_eq!(gbk_map_lookup('A'), None);
    assert_eq!(gbk_map_lookup('😀'), None);
    assert_eq!(GBK_MAP.len(), 142);
    // 跨 worker 契约：golden-p5 `gbk_map_source.json` 的 81 个来源字符必须
    // 全部登记在 GBK_MAP 且逐字符可编码（超集 142 项；字节值由 6 组摘要锁定）。
    assert_eq!(GOLDEN_GBK_SOURCE_CHARS.chars().count(), 81);
    for ch in GOLDEN_GBK_SOURCE_CHARS.chars() {
        assert!(gbk_map_lookup(ch).is_some(), "golden 登记字符未覆盖: {ch}");
        assert!(
            encode_gbk(&ch.to_string()).is_ok(),
            "golden 登记字符编码失败: {ch}"
        );
    }
    // 未映射字符 → GbkUnmappable（对齐 UnicodeEncodeError 拒绝）。
    assert_eq!(
        encode_gbk("路径😀").unwrap_err(),
        Stage5Error::GbkUnmappable('😀')
    );
    assert_eq!(
        encode_gbk("é").unwrap_err(),
        Stage5Error::GbkUnmappable('é')
    );
}

#[test]
fn render_install_scripts_gbk_bytes() {
    let paths = fixture_paths();
    let scripts = render_install_scripts(&paths).expect("全部汉字均在 GBK_MAP 中");

    // BAT / VBS 两条失败路径分别隔离验证：真源 `installer.py:139-141`（BAT）
    // 与 `:160-162`（VBS）的 `UnicodeEncodeError` 都映射为
    // `Stage5Error::GbkUnmappable(ch)`，由 `render_install_scripts` 的两次 `?` 传播。
    // `bat_path` 只进入 VBS 模板；`app_dir` 只进入 BAT 模板，故可各自单独触发。
    let mut vbs_bad = fixture_paths();
    vbs_bad.bat_path = r"C:\测试应用\更新😀脚本.bat".to_string();
    assert!(
        encode_gbk(&render_bat_utf8(&vbs_bad)).is_ok(),
        "BAT 模板不受 bat_path 影响，应仍可编码"
    );
    assert_eq!(
        render_install_scripts(&vbs_bad).unwrap_err(),
        Stage5Error::GbkUnmappable('😀')
    );
    let mut bat_bad = fixture_paths();
    bat_bad.app_dir = r"C:\测试应用\100%主程序😀".to_string();
    assert!(
        encode_gbk(&render_vbs_utf8(&bat_bad)).is_ok(),
        "VBS 模板不受 app_dir 影响，应仍可编码"
    );
    assert_eq!(
        render_install_scripts(&bat_bad).unwrap_err(),
        Stage5Error::GbkUnmappable('😀')
    );

    // 独立 golden：真源 installer.py:84-134 模板文本 + 固定注入路径，
    // 经 Python str.encode("gbk") 生成；Rust 侧由模板 + GBK_MAP 自行编码。
    const EXPECTED_BAT_BYTES: &[u8] = b"@echo off\ncd /d \"%~dp0\"\n\n:: \xB5\xC8\xB4\xFD\xD6\xF7\xB3\xCC\xD0\xF2\xCD\xCB\xB3\xF6 (\xD7\xEE\xB6\xE0\xB5\xC8\xB4\xFD 10 \xC3\xEB)\nset \"wait_count=0\"\n:loop\ntasklist /FI \"PID eq 4242\" 2>nul | find \"4242\" >nul 2>&1\nif errorlevel 1 goto proceed\nset /a wait_count+=1\nif %wait_count% GEQ 10 goto force_kill\ntimeout /t 1 /nobreak >nul 2>&1\ngoto loop\n\n:force_kill\necho %date% %time% Timeout waiting for 4242, attempting taskkill... >> \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_log.txt\"\ntaskkill /F /PID 4242 >nul 2>&1\n\n:proceed\n:: \xB6\xEE\xCD\xE2\xB1\xA3\xCF\xD5\xA3\xBA\xC8\xB7\xB1\xA3\xC3\xBB\xD3\xD0\xC6\xE4\xCB\xFB\xD6\xD8\xC3\xFB\xBD\xF8\xB3\xCC\xD4\xDA\xD4\xCB\xD0\xD0\xA3\xA8\xC8\xE7\xB9\xFB\xD3\xD0\xB6\xE0\xB8\xF6\xCA\xB5\xC0\xFD\xA3\xA9\ntaskkill /F /IM \"stock_monitor.exe\" /T >nul 2>&1\ntimeout /t 1 /nobreak >nul 2>&1\n\n:: \xCC\xE6\xBB\xBB\xCE\xC4\xBC\xFE\nxcopy /Y /E /H /R \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\\xC1\xD9\xCA\xB1\xB8\xFC\xD0\xC2\\\xD4\xB4\xC4\xBF\xC2\xBC\\*\" \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\100%%\xD6\xF7\xB3\xCC\xD0\xF2\" >nul 2>&1\nif not errorlevel 1 goto copied\n:: \xBF\xC9\xC4\xDC\xD2\xF2\xCE\xAA\xCE\xC4\xBC\xFE\xB1\xBB\xD5\xBC\xD3\xC3\xD0\xE8\xD2\xAA\xD2\xBB\xB5\xE3\xB5\xE3\xCA\xB1\xBC\xE4\xCD\xEA\xC8\xAB\xCA\xCD\xB7\xC5\ntimeout /t 2 /nobreak >nul 2>&1\nxcopy /Y /E /H /R \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\\xC1\xD9\xCA\xB1\xB8\xFC\xD0\xC2\\\xD4\xB4\xC4\xBF\xC2\xBC\\*\" \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\100%%\xD6\xF7\xB3\xCC\xD0\xF2\" >nul 2>&1\nif errorlevel 1 goto error\n\n:copied\n:: \xC7\xE5\xC0\xED\xC1\xD9\xCA\xB1\xCE\xC4\xBC\xFE\nrmdir /S /Q \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\\xC1\xD9\xCA\xB1\xB8\xFC\xD0\xC2\" >nul 2>&1\n\n:: \xD0\xB4\xC8\xEB\xB8\xFC\xD0\xC2\xB3\xC9\xB9\xA6\xB1\xEA\xBC\xC7\necho %date% %time% SUCCESS > \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_complete.txt\"\n\n:: \xC6\xF4\xB6\xAF\xB3\xCC\xD0\xF2\nstart \"\" \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\100%%\xD6\xF7\xB3\xCC\xD0\xF2\\stock_monitor.exe\"\ndel \"%~f0\" >nul 2>&1\nexit /b 0\n\n:error\n:: \xD0\xB4\xC8\xEB\xB8\xFC\xD0\xC2\xCA\xA7\xB0\xDC\xB1\xEA\xBC\xC7\necho UPDATE_FAILED %date% %time% > \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_failed.txt\"\necho Error: xcopy failed with errorlevel %errorlevel% >> \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_failed.txt\"\necho Source: \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\\xC1\xD9\xCA\xB1\xB8\xFC\xD0\xC2\\\xD4\xB4\xC4\xBF\xC2\xBC\" >> \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_failed.txt\"\necho Target: \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\100%%\xD6\xF7\xB3\xCC\xD0\xF2\" >> \"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\.\xC5\xE4\xD6\xC3\\update_failed.txt\"\ndel \"%~f0\" >nul 2>&1\nexit /b 1\n";
    const EXPECTED_VBS_BYTES: &[u8] = b"CreateObject(\"Wscript.Shell\").Run \"\"\"C:\\\xB2\xE2\xCA\xD4\xD3\xA6\xD3\xC3\\\xB8\xFC\xD0\xC2\xBD\xC5\xB1\xBE.bat\"\"\", 0, False";

    assert_eq!(scripts.bat_bytes.len(), EXPECTED_BAT_BYTES.len());
    for (offset, (actual, expected)) in scripts
        .bat_bytes
        .iter()
        .zip(EXPECTED_BAT_BYTES.iter())
        .enumerate()
    {
        assert_eq!(actual, expected, "BAT 首个差异偏移 {offset}");
    }
    assert_eq!(scripts.bat_bytes.as_slice(), EXPECTED_BAT_BYTES);
    assert_eq!(scripts.vbs_bytes.as_slice(), EXPECTED_VBS_BYTES);
    // 全量摘要（Python hashlib 独立产出）再次锁定逐字节一致性。
    assert_eq!(
        sha256_hex_upper(&scripts.bat_bytes),
        "27ABC314866393FAAC479038F30C1E02E07F44ABA54A637FE04BF18B5EFCAA5E"
    );
    assert_eq!(
        sha256_hex_upper(&scripts.vbs_bytes),
        "4E69EBF58471E786824CE9D9B748BDDFA24EAB6775CDCE67D2B9132FAA81F7BD"
    );
    assert_eq!(
        render_vbs_utf8(&paths),
        "CreateObject(\"Wscript.Shell\").Run \"\"\"C:\\测试应用\\更新脚本.bat\"\"\", 0, False"
    );

    // 跨 worker 对拍：golden-p5 `install_scripts.json` C-26 的 6 组固定注入路径。
    // 期望长度与 SHA-256 摘要由真源模板 + Python `str.encode("gbk")` 独立产出；
    // Rust 侧仍由 UTF-8 模板 + GBK_MAP 自行编码，摘要一致即逐字节一致。
    let golden_cases = [
        (
            golden_install_paths(
                r"D:\Apps\StockMonitor",
                r"D:\Apps\StockMonitor\temp_update",
                r"D:\Apps\StockMonitor\temp_update\pkg",
                r"D:\Apps\StockMonitor\.stock_monitor",
                r"D:\Apps\StockMonitor\update.bat",
                r"D:\Apps\StockMonitor\update_silent.vbs",
                4242,
            ),
            1676,
            81,
            "63E41BAB62E594C4ADF71F58782374362B446DCF7F18B8633B9FA31FC431BD43",
            "F888CF8E44505687A786BA45D7F110B88035F1F56606972D749CA44BEAF8E035",
        ),
        (
            golden_install_paths(
                r"C:\Program Files\Stock%Monitor",
                r"C:\Program Files\Stock%Monitor\temp_update",
                r"C:\Program Files\Stock%Monitor\temp_update\pkg",
                r"C:\Program Files\Stock%Monitor\.stock_monitor",
                r"C:\Program Files\Stock%Monitor\update.bat",
                r"C:\Program Files\Stock%Monitor\update_silent.vbs",
                4243,
            ),
            1830,
            91,
            "B7E0842A0D449F5DE4D9DD71994C50D4E9220A6BB9ED0ABFBD6FAC664C362736",
            "4AAA2D45130E14A74D72C4A17F86A16622B429138F1C82F13EABD3C13997B40B",
        ),
        (
            golden_install_paths(
                r"D:\股票监控\主程序",
                r"D:\股票监控\主程序\临时更新",
                r"D:\股票监控\主程序\临时更新\更新包",
                r"D:\股票监控\主程序\.stock_monitor",
                r"D:\股票监控\主程序\update.bat",
                r"D:\股票监控\主程序\update_silent.vbs",
                4244,
            ),
            1645,
            79,
            "4AAFF5A8AEF38516E1E083866500DECE2B4DDCE052DD7A4D71F90E5EC92FD5E9",
            "9606DB41763D845D3B72ADAD6A72FA1BA644D9C0B5060DF247C3B1FD2EAE72BE",
        ),
        (
            golden_install_paths(
                r"E:\100%_测试目录",
                r"E:\100%_测试目录\temp_update",
                r"E:\100%_测试目录\temp_update\pkg",
                r"E:\100%_测试目录\.stock_monitor",
                r"E:\100%_测试目录\update.bat",
                r"E:\100%_测试目录\update_silent.vbs",
                4245,
            ),
            1634,
            77,
            "66B90CC7E17A80F6A17305B0655C44B0120135387CE1CBD8745D64E70F90E713",
            "0983EF671A6EEF5927DF8930EB168695624BF40577921061E13EF661C2941BD0",
        ),
        (
            golden_install_paths(
                r"C:\A!B%C",
                r"C:\A!B%C\temp_update",
                r"C:\A!B%C\temp_update\pkg",
                r"C:\A!B%C\.stock_monitor",
                r"C:\A!B%C\update.bat",
                r"C:\A!B%C\update_silent.vbs",
                4246,
            ),
            1522,
            69,
            "40EEA3BA39F4C8219C0C043BA3E7F61C761A89D26AD25A95EF741839939711E3",
            "0A2755117711EE1A35C4A0A6C402D923515D80FD0C220B1A1809F54BC94A6BA5",
        ),
        (
            golden_install_paths(
                r"F:\更新\客户端",
                r"F:\更新\客户端\temp_update",
                r"F:\更新\客户端\temp_update\pkg",
                r"F:\更新\客户端\.stock_monitor",
                r"F:\更新\客户端\update.bat",
                r"F:\更新\客户端\update_silent.vbs",
                4247,
            ),
            1592,
            75,
            "F299B45BDFDAD39111BEF1F494C0AE71035EB5952550BDFC267DD0612767ABFC",
            "E6D5920E00A91CDB90A957175C8DEB89CCBA6CBC937AE46BFEF3A0A5D7951DC1",
        ),
    ];
    for (case_paths, bat_len, vbs_len, bat_sha, vbs_sha) in golden_cases {
        let scripts = render_install_scripts(&case_paths)
            .unwrap_or_else(|e| panic!("golden fixture 应全部可编码: {e:?}"));
        assert_eq!(scripts.bat_bytes.len(), bat_len, "BAT 字节长度");
        assert_eq!(scripts.vbs_bytes.len(), vbs_len, "VBS 字节长度");
        assert_eq!(sha256_hex_upper(&scripts.bat_bytes), bat_sha, "BAT 摘要");
        assert_eq!(sha256_hex_upper(&scripts.vbs_bytes), vbs_sha, "VBS 摘要");
    }
}

#[test]
fn facade_and_zip_asset() {
    assert!(!facade_download_allowed(false));
    assert!(facade_download_allowed(true));
    assert!(!facade_apply_allowed("", true));
    assert!(!facade_apply_allowed("/tmp/update.zip", false));
    assert!(facade_apply_allowed("/tmp/update.zip", true));

    let assets = vec![
        ReleaseAsset {
            name: "notes.txt".to_string(),
            browser_download_url: "https://github.com/x/y/notes.txt".to_string(),
        },
        ReleaseAsset {
            name: "update.zip".to_string(),
            browser_download_url: "https://github.com/x/y/update.zip".to_string(),
        },
        ReleaseAsset {
            name: "second.zip".to_string(),
            browser_download_url: "https://github.com/x/y/second.zip".to_string(),
        },
    ];
    assert_eq!(find_zip_asset(&assets).unwrap().name, "update.zip");
    assert!(find_zip_asset(&[]).is_none());
    assert!(find_zip_asset(&[ReleaseAsset {
        name: "x.ZIP".to_string(),
        browser_download_url: String::new(),
    }])
    .is_none());
}

// ── A20 日志清理决策（1，含 OSError 不中断分支）────────────────────────────

#[test]
fn clean_old_logs_only_files_and_cutoff() {
    assert!((cutoff_secs(1_000_000.0, 7) - 395_200.0).abs() < 1e-9);
    assert!((cutoff_secs(0.0, 0) - 0.0).abs() < 1e-9);
    assert_eq!(
        CleanOutcome::default(),
        CleanOutcome {
            deleted_count: 0,
            oserror_count: 0,
            skipped_dirs: 0,
        }
    );

    let entries = [
        LogEntry {
            name: "old.log".to_string(),
            is_file: true,
            mtime_secs: 100_000.0,
            remove_ok: true,
        },
        LogEntry {
            name: "new.log".to_string(),
            is_file: true,
            mtime_secs: 900_000.0,
            remove_ok: true,
        },
        LogEntry {
            name: "subdir".to_string(),
            is_file: false,
            mtime_secs: 1.0,
            remove_ok: true,
        },
        LogEntry {
            name: "old_err.log".to_string(),
            is_file: true,
            mtime_secs: 200_000.0,
            remove_ok: false,
        },
        LogEntry {
            name: "boundary.log".to_string(),
            is_file: true,
            mtime_secs: 395_200.0,
            remove_ok: true,
        },
        LogEntry {
            name: "noext".to_string(),
            is_file: true,
            mtime_secs: 50_000.0,
            remove_ok: true,
        },
    ];

    // 目录不存在 → 全 0（真源 :24-26）。
    assert_eq!(
        clean_old_logs(false, 7, 1_000_000.0, &entries),
        CleanOutcome::default()
    );
    // 只删文件、mtime < cutoff 才删、等于 cutoff 保留、无扩展名过滤、
    // OSError 只计数且**不中断循环**（其后的 noext 仍被删除）。
    assert_eq!(
        clean_old_logs(true, 7, 1_000_000.0, &entries),
        CleanOutcome {
            deleted_count: 2,
            oserror_count: 1,
            skipped_dirs: 1,
        }
    );
    // days_to_keep = 0 → cutoff = now，所有文件过期。
    assert_eq!(
        clean_old_logs(true, 0, 1_000_000.0, &entries),
        CleanOutcome {
            deleted_count: 4,
            oserror_count: 1,
            skipped_dirs: 1,
        }
    );
    // 空目录。
    assert_eq!(
        clean_old_logs(true, 7, 1_000_000.0, &[]),
        CleanOutcome::default()
    );
}
