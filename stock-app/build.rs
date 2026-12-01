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
