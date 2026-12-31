//! 构建期资源嵌入：把 `assets/app_icon.ico` 编译进 stock-app.exe 的 PE 资源表，
//! 让 exe 文件在资源管理器 / 任务栏 / 进程列表里显示自己的图标（而非默认空白图标）。
//!
//! 仅用 `winresource`（build-dependencies，**仅构建期**，不进最终二进制的依赖树，
//! 不影响 win32.rs「零运行时依赖」原则）。非 Windows 目标直接跳过；
//! 资源编译失败（如缺少 rc.exe / windres）只告警不阻断构建，功能不受影响。

fn main() {
    // 重新构建触发条件：图标或本脚本变化时。
    println!("cargo:rerun-if-changed=../assets/app_icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    // 2026-12-15 用户规则：每次真正重编译（源码变动）都必须递增构建号并
    // 把版本号显示在 cargo 输出里，避免拿旧测试程序误判。
    println!("cargo:rerun-if-changed=src");
    let version = bump_build_version();
    println!("cargo:warning=stock-app 编译版本 {version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    // 图标路径相对本 crate 根（stock-app/），指向 workspace 根的 assets/。
    res.set_icon("../assets/app_icon.ico");
    // 让 exe 属性「详细信息」里也带上产品名 / 描述，便于识别。
    res.set("ProductName", "A股行情监控");
    res.set("FileDescription", "A股行情监控 stock-app");
    if let Err(e) = res.compile() {
        // 缺资源编译器（非 MSVC 工具链、精简环境）时降级：exe 仍能正常构建运行，
        // 只是文件图标退回系统默认，窗口 / 托盘图标不受影响（它们走内嵌 rgba / ico）。
        println!("cargo:warning=winresource 图标嵌入失败（不影响功能）: {e}");
    }
}

/// 构建号递增 + 版本常量写入 OUT_DIR。计数文件放在 workspace 的 target 目录，
/// `cargo clean` 会重置为 1，但时间戳始终变化，不会重复旧版本号。
fn bump_build_version() -> String {
    let manifest = std::path::PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()),
    );
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| manifest.join("..").join("target"));
    let counter = target.join("stock-app-build-counter.txt");
    let n: u64 = std::fs::read_to_string(&counter)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
        + 1;
    let _ = std::fs::create_dir_all(&target);
    let _ = std::fs::write(&counter, n.to_string());

    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
        + 8 * 3600; // 本机时区 Asia/Singapore / Asia/Shanghai：+08:00
    let (year, month, day) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    let stamp = format!(
        "{year:04}{month:02}{day:02}-{hh:02}{mm:02}{ss:02}",
        hh = rem / 3600,
        mm = rem % 3600 / 60,
        ss = rem % 60,
    );
    // 语义版本只认 Cargo.toml（4 个 crate 同号）；+buildN.时间 是每次编译追加的构建元数据。
    let base = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let version = format!("{base}+build{n}.{stamp}");

    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default())
        .join("build_version.rs");
    let generated = format!(
        "/// 由 build.rs 每次重编译生成，禁止手工编辑。\npub const BUILD_VERSION: &str = {version:?};\npub const BUILD_STAMP: &str = {stamp:?};\n"
    );
    if let Err(e) = std::fs::write(&out, generated) {
        println!("cargo:warning=构建版本号写入失败: {e}");
    }
    version
}

/// 公历天数 → (年, 月, 日)，纯算术，无 chrono 依赖（Howard Hinnant 算法）。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}
