# 方案B · Slint 迁移决策与计划 · 2026-12-01

> 用户拍板：渲染栈从 egui/eframe 迁移到 **Slint**（推翻此前 egui 原地重构建议）；UI 一律按 docs/UI_STYLE_SPEC.md 执行。

## 1. 授权核对（迁移前必须确认）

- Slint 框架为三重许可：GPLv3 / Royalty-free / Commercial（[LICENSE.md](https://github.com/slint-ui/slint/blob/master/LICENSE.md)、[FAQ.md](https://github.com/slint-ui/slint/blob/master/FAQ.md)、[官方博客](https://www.slint.dev/blog/making-slint-desktop-ready)）。
- 本项目 = 闭源专有**桌面**应用：适用 **Royalty-free license**（免费、自己的代码可保持 MIT）；嵌入式设备才需要商业授权。
- ⚠ Royalty-free 的具体义务（许可声明保留等）以 LicenseRef-Slint-Royalty-free-2.0 全文为准，M0 前逐条核对——本轮抓到的只有目录摘要，不足以断言全部义务。

## 2. 技术可行性（关键证据与风险）

| 项 | 结论 | 证据/风险 |
|---|---|---|
| Windows 透明背景 | 可行 | winit 后端在 Windows 以 WM_ERASEBKGND 透明位图配合 alpha 呈现（winitwindowadapter.rs 源码） |
| always-on-top / 无框 | 需 M0 实测 | 官方 issue #324（always stay on top）已关闭，但 Window 参考页未抓到字段；spike 第 1 优先验证，兜底 = winit 暴露 hwnd() 后走 Win32 SetWindowPos TOPMOST |
| 与 eframe 共存 | **不可行** | eframe 与 Slint 各自拥有 winit event loop（每进程仅一个）→ 方案B 是**三窗整体切换**（主窗 + 设置窗 + 行情条），不能渐进混用 |
| 托盘/热键/单实例/边框剥离 | 保留 | win32.rs 通用 FFI 与渲染栈无关；taskbar::spawn_coordinator 的 egui_ctx 耦合改为 Slint 事件回推 |
| 体积/内存 | 可接受 | Slint 静态编译进单 exe；预计 +8~12MB；Cargo.lock 门禁更新 |

## 3. 范围

- **保留不动**：easyquotation / stock-core 全部逻辑；config.rs；settings_logic.rs（校验/回滚/单测）；win32.rs；quant / seal worker 线程（回推改 Slint 事件）。
- **重写**：app.rs 的 eframe App 与主窗绘制、settings viewport、taskbar::bar_ui → .slint 组件 + Rust 胶囊；install_fonts 换 Slint 字体注册。
- **新增依赖**：slint + slint-build（build.rs 编译 .slint）。

## 3b. 拍板更新（2026-12-01）

- 用户选择**跳过 M0 spike，直接进入 M1**。透明/置顶/无框等 Win32 验证顺延：设置窗是普通窗口用不到这些能力，可先行；M2/M3 动工前再做前置检查（兜底 hwnd()→SetWindowPos TOPMOST 不变）。
- **M1 策略（因 eframe/Slint 不能同进程共存）**：设置窗做成**独立 Slint 进程**——`stock-app --settings-ui` 子命令自启动；单实例锁对带该标志的实例放行；主窗（egui）增加 config.json 热重载线程（mtime 轮询）实现「自动保存、立即生效」；托盘「设置」改为拉起子进程。M2/M3 完成整体切换后回收该子进程模式。

## 4. 里程碑（整体切换、分步开发）

1. **M0 spike（先行）**：新分支最小窗验证 = 透明 + 无框 + always-on-top + 深色标题栏 + Segoe 字体 + 拖拽 + 与托盘线程并存；不通过 → 回滚方案A（egui 上 v3 风格）。
2. **M1 设置窗**：按 docs/SETTINGS_IA_PROPOSAL.md 落 .slint；settings_logic 单测零回退。
3. **M2 主行情窗**：行情列表 + 玻璃观感 + 涨跌色 + 托盘隐藏/恢复联动。
4. **M3 行情条**：overlay 迁移 + z 序协调线程回归（250ms 重抢等）。
5. **M4 验收**：实机截图对照规范 + 全量单测 + CLI 冒烟 + Python 对拍。

**进度（2026-12-11）**：M0 跳过（用户拍板）；M1/M2/M3 已完成（代码级：设置窗 / 主窗 / 行情条均 Slint，egui/eframe 依赖已删，仅注释提及历史栈）；编译与测试门禁以 CI 为准（本机无 cargo）。M4 静态部分已完成（依赖清理、font_family 接线、验收文档 docs/M4_ACCEPTANCE.md）；本地门禁已全绿（fmt/clippy/test/静态门禁，2026-12-14），待 CI push 复核 + 实机验收。