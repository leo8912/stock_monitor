# GPUI Windows 字体探针（gpui-font-probe）

独立评估探针：只在本目录写文件，不属于 easyquotation-rs workspace，不引用 stock-app、股票数据层或其他应用代码，也不连接行情。目标是用原生 GPUI 在 Windows 11 上显示一个深色中文“外观”设置界面，评估字体渲染及最小可运行窗口。

## 结论速览

- GPUI 官方 `main`（zed-industries/gpui，commit `0905f884a690af7dd70e260767bad81ec3d8c862`，workspace 版本 0.3.0，edition 2024）在本机用 Rust 1.100.1 完成了 **debug 与 release 构建并实际运行**；release 触发了 Windows SDK 的 `fxc.exe`，16 个着色器 `.cso` 全部生成。
- 原生窗口真实出现在本机 2560x1600、150% DPI 的桌面上：类名 `Zed::Window`，逻辑尺寸 900x620，外框 1368x939（含窗口边框/标题栏），客户区 1346x883。Win32 `EnumWindows/GetWindowRect`、截图和 Windows OCR 都确认了内容。
- `Microsoft YaHei UI` 由 GPUI 的 `.font_family(SharedString::new_static("Microsoft YaHei UI"))` 直接渲染；中文标题、正文、辅助文字、三行股票样例、400/500/700 字重样例及 24px 粗体大数字都能被 OCR 读出。OCR 对少许汉字/符号有误识别，仅用于确认“显示出来的是什么”，不能判断字形美观；PNG 可人工复核。
- 三种 `TextRenderingMode` 都实际跑过并截图：本机系统 ClearType 开启时，`PlatformDefault` 与 `Subpixel` 的内容区**逐像素完全相同（0/1,116,224 像素不同）**；`Grayscale` 与它们有 42,374 像素不同，32,072 个像素的通道差 >8，符合次像素抗锯齿会产生彩色边缘的特征。
- **设置窗建议**：使用 `TextRenderingMode::PlatformDefault`（跟随 Windows ClearType 设置），不强制 `Subpixel`，暂不强制 `Grayscale`。这是应用全局设置；灰度选项如以后要做，应作为用户可选并单独验证动态切换，探针只验证了启动时设置。
- 交付时探针窗口已全部关闭（release 进程 PID 44356 于 13:51 停止；此前三个 debug 进程在 13:37 前已不在运行）。截图、OCR、像素数据和日志都留在本目录。

## 关键源码

源码 [src/main.rs](src/main.rs)（561 行）由 `AppearanceProbe { mode: TextRenderingMode, mode_label }` 加几个纯函数组成，根视图是深色、flex 两栏设置界面：左侧 204px 侧栏（自选股 / 常规 / 外观[选中] / 提醒 / 关于，顺序对齐现有设置的 IA），右侧“外观”页含字体字重卡片和行情样例卡片。颜色、字号与行高都是 [src/main.rs](src/main.rs) 中的常量/字面量：

- 根节点：`div().size_full().flex().bg(rgb(BG)).text_color(rgb(TEXT)).font_family(SharedString::new_static("Microsoft YaHei UI"))`（[src/main.rs:39-60](src/main.rs#L39-L60)）。
- 标题“外观”：`text_size(px(32.0)).line_height(px(42.0)).font_weight(FontWeight::BOLD)`；分区标题 15/22 `SEMIBOLD`；正文 13/20；辅助文字 11.5/16 或 12/18 并使用 `MUTED`/`MUTED_DIM`。
- 字重样例 `weight_tile`：18/25，分别传 `FontWeight::NORMAL / MEDIUM / BOLD`；大数字 `24/29 + FontWeight::BOLD`（[src/main.rs:324-380](src/main.rs#L324-L380)）。本机安装的是 msyh.ttc / msyhbd.ttc / msyhl.ttc；“中等 500”实际匹配到哪个 face 或是否合成未验证。
- 股票行 `stock_row`（[src/main.rs:446-517](src/main.rs#L446-L517)）：名称 16/22 SEMIBOLD，代码 11.5/16 MUTED_DIM；价格列 w150 右对齐 20/26 SEMIBOLD；涨跌幅列 w100 右对齐 15/22 SEMIBOLD；名称列 `flex_1`。三行分别为：贵州茅台 600519·沪市 1,486.20 +1.28%（红）；宁德时代 300750·深市 246.38 −0.64%（绿，U+2212 减号）；中国移动 600941·沪市 107.42 0.00%（中性灰）。
- 入口 [src/main.rs:519-561](src/main.rs#L519-L561)：

```rust
fn main() {
    // GPUI_PROBE_TEXT_MODE = default | grayscale | subpixel（默认 default）
    println!("[gpui-font-probe] mode={requested:?} ({mode_label}); font={FONT_FAMILY}");
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.set_text_rendering_mode(mode);
            let bounds = Bounds::centered(None, size(px(900.0), px(620.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("GPUI 字体探针 — 外观".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |_window, cx| {
                    cx.new(|_| AppearanceProbe { mode, mode_label })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
```

必需的导入：`gpui::{App, AppContext, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, QuitMode, Render, SharedString, Styled, TaskExt, TextRenderingMode, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, rgb, size}` 和 `gpui_platform::application`。其中 `InteractiveElement` 必须导入才能对 `Div` 调用 `.id(...)`；`TaskExt` 提供 `detach_and_log_err`。

## 依赖与构建命令

[probe/Cargo.toml](Cargo.toml)：独立 `[workspace]`，`exclude = [".dsh-tmp/gpui"]`；路径依赖 `.dsh-tmp/gpui/crates/gpui` 与 `.dsh-tmp/gpui/crates/gpui_platform`，两者 `default-features = false`。`gpui_platform` 的 Cargo.toml 在 Windows 目标上固定启用 `gpui_platform_windows` 的 `d3d11` + `windows-manifest` 特性，所以不需要 `font-kit` 或 Linux 的 x11/wayland 特性。gpui 仓库克隆在 [.dsh-tmp/gpui](.dsh-tmp/gpui)（24.4 MB 浅克隆；仅本探针用，不要当生产依赖提交）。如果该目录被清掉，需按同一 commit 重新准备，或把 [Cargo.toml](Cargo.toml) 的两条 path 依赖改成带 `rev = "0905f884a690af7dd70e260767bad81ec3d8c862"` 的 git 依赖后重新验证（本次实际编译的是本地 path 版本）。

在 PowerShell 5.1 下实际执行的命令（cargo 不在 PATH）：

```powershell
Set-Location 'D:\code\easyquotation-rs\spikes\gpui-font-probe'
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
$env:CARGO_TERM_COLOR = 'never'
& 'C:\Users\leo89\.cargo\bin\cargo.exe' build
& 'C:\Users\leo89\.cargo\bin\cargo.exe' build --release
```

- **debug**：成功。`target\debug\gpui-font-probe.exe`，15,682,048 字节，2026-12-18 13:13:43；日志 [build-debug.log](build-debug.log)。
- **release**：成功，退出码 0，`Finished release profile [optimized] target(s) in 3m 07s`。`target\release\gpui-font-probe.exe`，5,400,064 字节，2026-12-18 13:41:09；日志 [build-release.log](build-release.log)。生成了 16 个非空 `.cso`（位于 `target/release/build/gpui_renderer_d3d11/*/out/`，时间 13:39:44–13:39:45）。
- 唯一警告（debug/release 相同）：`field mode is never read`（`src\main.rs:33`），因为只用了 `mode_label`，不影响运行；本探针保留它作为所选模式记录。
- **fxc 事实（更正一个容易误解的点）**：在这台 Windows 上，**debug 与 release 都需要 fxc.exe**。`crates/gpui_renderer_d3d11/build.rs:53-59` 在 `cfg(windows)` 时无条件调用 `compile_shaders(..., debug_assertions)`；`build.rs:204-240` 每次都启动 fxc，debug 用 `/Od /Zi`，release 用 `/O3`，profile 如 `vs_4_1`/`ps_4_1`。非 Windows 主机才有空占位着色器（`build.rs:184-195`，注释明确说生成的二进制不能创建 D3D11 renderer）。`build.rs:243-263` 优先读 `GPUI_FXC_PATH`，否则找 Windows SDK 的 `fxc.exe`，找不到会 panic 并提示设置 `GPUI_FXC_PATH`。也可用 `GPUI_SHADERS_DIR` 指向匹配摘要的预编译 .cso 目录，本次未用。
- 未成功/已绕过的过程：最初写 `git` 依赖时 Cargo 拉取长时间停滞，改为在 `.dsh-tmp/gpui` 浅克隆后走 path 依赖（未确认是网络还是 Cargo 侧原因），随后 debug 在数分钟内编出依赖树；Windows 上 fxc 路径在两次构建前均已设置好，所以没有遇到找不到 fxc 的实际错误。

### 编过过程中的源码错误与修复

| 现象 | 修复 |
|---|---|
| `error[E0599]: no method named 'id' found for struct 'gpui::Div'`（`nav_item` 的 `.id(label)`，原 main.rs:224） | 引入 `gpui::InteractiveElement`；`id` 是它的 trait 方法，不需要为静态探针添加交互处理器。 |
| `error[E0373]: closure may outlive the current function, but it borrows 'mode'`（`open_window` 的构建闭包） | 改为 `move |_window, cx| { cx.new(|_| AppearanceProbe { mode, mode_label }) }`。 |

## 运行与窗口验证

运行（三种模式只需要环境变量不同；release 只跑了 default）：

```powershell
$env:GPUI_PROBE_TEXT_MODE = 'default'    # 或 'grayscale' / 'subpixel'
.\target\debug\gpui-font-probe.exe
# release 默认模式
.\target\release\gpui-font-probe.exe
```

stdout 会打印实际选择的模式和字体；stderr 三次 debug 运行和 release 运行都是 0 字节。程序保留控制台（console subsystem）来输出日志，所以启动时还有一个独立 `ConsoleWindowClass` 窗口；生产 stock-app 若要隐藏它，应自行加 `windows_subsystem = "windows"`，这不是 GPUI 的限制。

### 实际窗口和截图

| 构建 / 模式 | PID | HWND | 截图捕获时间 | 截图 |
|---|---:|---|---|---|
| debug / `PlatformDefault`（`GPUI_PROBE_TEXT_MODE=default`） | 50680 | `0x53D075E` | 2026-12-18 13:22:58 | [window-default.png](window-default.png) |
| debug / `Grayscale` | 23444 | `0x33C0CA6` | 2026-12-18 13:23:56 | [window-grayscale.png](window-grayscale.png) |
| debug / `Subpixel` | 17968 | `0x4120D6E` | 2026-12-18 13:24:40 | [window-subpixel.png](window-subpixel.png) |
| release / `PlatformDefault`（`GPUI_PROBE_TEXT_MODE=default`） | 44356 | `0x45F0D3E` | 2026-12-18 13:48:01 | [window-release-default.png](window-release-default.png) |

四个窗口（不同时刻）的共同观测值，来自每次的 `window-*.json`：

- 标题：`GPUI 字体探针 — 外观`；类名：`Zed::Window`。
- `outerRect {x:596,y:311,width:1368,height:939}`；`clientRect {x:607,y:356,width:1346,height:883}`；屏幕 `{x:0,y:0,width:2560,height:1600}`。
- GPUI 逻辑尺寸 900x620，在 150% 缩放的 2560x1600 屏幕上对应上述物理像素外框；说明这个最小探针的 DPI 缩放实际工作。没有测其他缩放比例或多显示器。
- 进程均 `Responding=True`，有真正可见的 GPUI 窗口。三个 debug 进程在 13:37 查询时已不在运行（不是本探针关闭的，原因未查明；截图和 OCR 在此之前完成）；release PID 44356 由本探针在收尾时正常停止。交付时已无 `gpui-font-probe` 进程。

验证方法：[capture-window.ps1](capture-window.ps1) 用 Win32 `EnumWindows / GetWindowThreadProcessId / GetClassName / GetWindowText / GetWindowRect / GetClientRect / ClientToScreen`，按 PID + 窗口类 `Zed::Window` + 标题子串定位，`SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` 后 `CopyFromScreen` 截图并写 `.json`。在本机 `SetForegroundWindow` 受前台锁限制，日志会打印 `WARNING_FOREGROUND_MISMATCH expected=... actual=...`；脚本在截图前临时 `SetWindowPos(HWND_TOPMOST)`，所以裁到的是正确窗口（首次未置顶时曾误截到浏览器，该错误截图已被覆盖）。这说明 `cx.activate(true)` 并不能保证在本机抢到前台；对 stock-app 而言，不要依赖程序化抢焦点，且截图/自动化要认真校验目标 HWND。

[ocr-screenshot.ps1](ocr-screenshot.ps1) 用 Windows 自带 `Windows.Media.Ocr`（zh-Hans-CN）识别截图，生成 `window-*.ocr.json`。每次都是 45 行；release 也识别出“外观”、三只股票名称及代码、1,486.20 / +1.28%、246.38 / −0.64%（OCR 写作“一0.64%”）、107.42 / 0.00%、三种字重样例、24px 大数字、DirectWrite 和模式标签。OCR 会在汉字间加空格并偶有误识别（如“锯齿”“字体”“比例”），只作为存在性证据；原图可直接打开。

### 三种抗锯齿的像素证据

[pixel-diff.json](pixel-diff.json) 对比三张 debug 截图的同一内容区 ROI full-screenshot 坐标 `(32,56,1336,912)`（1,116,224 像素；只排除标题栏、圆角外桌面和模式标签文本）。跨模式对比排除了模式标签矩形 `(40,752,235,800)`，因为那里本来就写着不同模式名。

| 对比 | 不同像素 | 最大通道差 | 差异像素平均绝对通道差 | 通道差极差 &gt;2 / &gt;8 的像素 |
|---|---:|---:|---:|---:|
| PlatformDefault vs Subpixel | 0 | 0 | 0 | 0 / 0 |
| Grayscale vs Subpixel | 42,374 | 171 | 20.48 | 39,828 / 32,072 |
| PlatformDefault vs Grayscale | 42,374 | 171 | 20.48 | 39,828 / 32,072 |

也就是本机启动时系统 ClearType 是开启的，所以“平台默认”落到 Subpixel；灰度模式会明显改变文字边缘的 RGB 通道分布。[font-comparison-grayscale-vs-cleartype.png](font-comparison-grayscale-vs-cleartype.png)（3 倍最近邻放大的局部截图，带说明文字）和 [overview-three-modes.png](overview-three-modes.png) 是给人工对比的拼图；没有视觉模型参与评判，未得出“灰度更好看/更清晰”的主观结论。

release 验证：[release-pixel-check.json](release-pixel-check.json) 显示 release 默认模式与 debug 默认模式的**内容 ROI 逐像素完全一致（0 不同）**；整张截图有 33,496 像素不同，全部位于内容 ROI 之外（窗口 chrome/标题栏/圆角边缘），不影响字体渲染结论。release 进程的 OCR 与响应性也正常。

## Windows 字体渲染能力与限制（基于源码）

以下路径相对 [.dsh-tmp/gpui](.dsh-tmp/gpui)。Windows 后端文本系统是 `crates/gpui_platform_windows/src/direct_write.rs`（DirectWrite），渲染器为 `gpui_renderer_d3d11`（D3D11）。本次没有用 GPU 抓帧工具验证每一步，但该后端被实际编译、窗口成功显示文字，与源码一致。

1. **文字抗锯齿模式：应用级三选一**。`gpui::TextRenderingMode` 定义在 `crates/gpui/src/platform.rs:3256-3266`：`PlatformDefault`（默认）、`Subpixel`、`Grayscale`。`App::set_text_rendering_mode(&mut self, mode)`（`crates/gpui/src/app.rs:2094-2102`）写入一个全应用共享的 `Rc&lt;Cell&lt;TextRenderingMode&gt;&gt;`（`app.rs:1069` 等），不是 per-view 样式。探针在 `run` 开头、开窗前设置；未验证运行中切换是否即时重绘。
2. **Windows 默认策略**。`crates/gpui/src/window.rs:5466-5474`：实际是否用次像素 = `self.can_use_subpixel_rendering &amp;&amp; mode == Subpixel`，其中 `PlatformDefault` 会询问 `TextSystem::recommended_rendering_mode`。`direct_write.rs:286-296` 返回 Subpixel 当且仅当启动快照 `system_subpixel_rendering` 为真；该值来自 `direct_write.rs:2298-2313` 的 `SystemParametersInfoW(SPI_GETFONTSMOOTHINGTYPE, ...)`，等于 `FE_FONTSMOOTHINGCLEARTYPE` 时为真，查询失败时默认真。故默认模式跟随系统 ClearType，不是 GPUI 永远强制次像素；在非 ClearType 的 Windows 机器上默认应是灰度。`can_use_subpixel_rendering` 还有窗口级条件（例如透明/合成窗可能不允许）；本探针的标准不透明窗口满足条件，没测透明窗。
3. **两条栅格化路径**。`direct_write.rs:1000-1010` 用 `DWRITE_TEXT_ANTIALIAS_MODE_CLEARTYPE` 或 `DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE`；`:1104-1108` 选择 3x1 次像素纹理 `DWRITE_TEXTURE_CLEARTYPE_3x1` 或 `DWRITE_TEXTURE_ALIASED_1x1`。`:992-996` 在“渲染到位图”的路径下把 `DWRITE_RENDERING_MODE1_OUTLINE` 换成 `NATURAL_SYMMETRIC`（源码注释：outline rendering can't produce bitmaps）。所以可调的是抗锯齿/次像素策略，不是任意 DirectWrite outline/bitmap 或 gamma 参数。
4. **gamma、对比度、BGR/RGB 不能从 GPUI 公共 API 调**。`direct_write.rs:55-70` 在进程内 `OnceLock` 一次读取 `IDWriteFactory5::CreateRenderingParams` 的 `IDWriteRenderingParams1`：`GetGamma()`、`GetGrayscaleEnhancedContrast()`、`GetEnhancedContrast()`、`GetPixelGeometry() == BGR`，之后用这些快照做字形位图计算。在 `crates/gpui/src` 里搜索与渲染参数/对比度/gamma 相关的公共函数，只找到 `set_text_rendering_mode / text_rendering_mode` 两个公共入口（搜索范围内没有公开的 gamma/对比度/次像素几何 setter）；所以不能指望 GPUI 提供逐控件或运行时细调 ClearType 对比度的按钮，需改上游或用 Windows 系统级 ClearType 设置（且进程已读取快照后是否生效未测）。
5. **字体与字重**。`font_family` 接收 `SharedString`；`FontWeight` 是 100–900 的数值（`FontWeight::NORMAL=400、MEDIUM=500、SEMIBOLD=600、BOLD=700`）。本次只验证了系统安装的 Microsoft YaHei UI 能显示中文/拉丁/符号；没有测试缺字回退顺序、emoji、彩色字体、字距/OpenType 特性、文本换行或省略号。若缺字，GPUI 有字体回退机制，但本探针未触发验证。
6. **DPI 与窗口**。`WindowOptions`（`crates/gpui/src/platform.rs:2931-3016`）包含 `window_bounds,titlebar,focus,show,kind,is_resizable,is_minimizable,window_min_size,window_background,app_id,...`；`WindowKind`（`:3174-3200`）有 Normal / PopUp / AnchoredPopup / Floating / Dialog。原始探针只用了默认 `WindowKind::Normal` 与原生 `TitlebarOptions { title }`，其余没有实测。

## 没有验证的范围

- 探针是**静态**界面：没有点击、键盘焦点、文本输入/中文 IME、滚动、拖拽、右键菜单、窗口 resize/minimize/close/自绘标题栏或无障碍树测试。设置窗后续需要输入框、候选、可滚动列表，这些必须再做交互验证。
- 没有验证多显示器、热插拔、100%/200% 缩放、窗口跨显示器移动；只在单屏 150% 上观察。
- 没有验证运行时切换 `TextRenderingMode` 后已有窗口/字形缓存是否立刻刷新；当前结论只针对启动时设定。
- 没有验证任务栏行情条需要的 always-on-top、跳过任务栏按钮、不抢焦点/点击穿透、透明/圆角、按工作区定位等。**`WindowOptions` 没有公共 `always_on_top` 字段**（`gpui/src` 搜索 0 命中；Windows 内部的 `WS_EX_TOPMOST/WS_EX_TOOLWINDOW` 只在平台实现里出现）。`WindowKind::PopUp` 的文档是“appears above all other windows, usually used for alerts or popups; use sparingly!”，没有证据证明它适合常驻任务栏条，必须单独探针验证。若 GPUI 不暴露所需控制，可能要用平台扩展或用 Win32 单独管理该条。
- 未测字体 500 是否真正命中 medium face；未测性能、内存、启动时间、CPU/GPU 占用、打包体积；5.4 MB 的 release 可执行文件仅证明能编出，不用于和现有 UI 技术栈比较优劣。
- 没有改动 stock-app、根 Cargo.toml、CHANGELOG、docs 或任何已有项目文件；仓库里既有的 Slint 决策/文档仍保持原样，是否调整迁移决策应由负责人另行决定。

## 对 stock-app 迁移的下一步建议

1. **先用 PlatformDefault 落地设置窗排版**。把“外观”的探针结构迁成真正 `Entity`/`Render` 页面时，采用根节点全局 Microsoft YaHei UI、上述字号/字重/行高 token（标题 32/42 Bold、分区 15/22 SemiBold、正文 13/20、辅助 11.5/16–12/18、价格 20/26 SEMIBOLD、大数字 24/29 BOLD），数字用固定列宽 + `justify_end` 对齐。保持 `PlatformDefault`：本机默认与强制 Subpixel 像素相同，且它能遵循用户 Windows ClearType 偏好；如果产品最终偏好灰度，把它作为应用级设置（建议需重启或先验证动态重绘），不要逐控件甚至逐标签混用。
2. **先验证交互，再做视觉精修**。当前只有静态渲染。下一步把“外观”页接到真实设置状态前，应验证 `on_click`、输入框/中文 IME、键盘焦点、滚动、checkbox/segmented control，以及窗口尺寸变化与最小尺寸。字体渲染可行不等于这些控件都现成——GPUI 是偏底层的 div/flex 元素树，探针没有引入任何组件库。
3. **主窗先在独立分支/spike 复刻一屏真实行情表**。先用真实数据接口只接 3–10 行，确认价格和涨跌幅高频变化时不会抖动（固定宽度、同位宽数字未验证）；然后再评估数百行虚拟滚动/刷新开销。不要直接把整个主窗一次切换。
4. **任务栏条单独做前置探针**。在动 stock-app 前验证 PopUp/工具窗能否置顶、不抢焦点、隐藏任务栏按钮、全屏应用之上仍可见、随该显示器工作区定位、DPI 变化、透明背景。若用 GPUI 现成 API 做不到，提前决定是否接受少量 Windows 平台补丁，或让任务栏条继续由独立 Win32 窗承担；这是最大未知项，不应等主窗迁完才发现。
5. **锁定依赖并准备 Windows 构建环境**。生产接 GPUI 时不要用探针的 `.dsh-tmp` 路径；用固定 git rev（或 vendor）并提交 lockfile。保持 `GPUI_FXC_PATH` 或在构建镜像中安装 Windows SDK 的 fxc.exe——debug 也需要。GPUI 0.3.0/当前 main 的 API 仍可能变，升级前固定版本并重跑探针/截图对比。
6. **明确验收记录**。把本目录的截图和像素统计作为“Windows 中文字体可渲染”的起点证据，同时把未验证项（交互、IME、无障碍、任务栏、性能）列为后续验收清单；迁移方案的既有文档目前写的是 Slint 决策，若要转为 GPUI，应由负责人更新决策记录与 CHANGELOG（本探针无权也不应修改它们）。

## 文件索引

- 源码/清单：[src/main.rs](src/main.rs)、[Cargo.toml](Cargo.toml)、[Cargo.lock](Cargo.lock)、[.gitignore](.gitignore)（忽略本目录的 `target/` 和 `.dsh-tmp/` 缓存；两者不在 Git 中提交）。
- 脚本：[capture-window.ps1](capture-window.ps1)、[ocr-screenshot.ps1](ocr-screenshot.ps1)、[analyze-screenshots.py](analyze-screenshots.py)、[inspect-diff.py](inspect-diff.py)、[make-comparison.py](make-comparison.py)。
- 截图：上述四张 `window-*.png` + 各自的 `window-*.json` / `window-*.ocr.json`；对比拼图 [overview-three-modes.png](overview-three-modes.png)、[font-comparison-grayscale-vs-cleartype.png](font-comparison-grayscale-vs-cleartype.png)。
- 统计：[pixel-diff.json](pixel-diff.json)、[release-pixel-check.json](release-pixel-check.json)。
- 日志：`build-debug.log`、`build-release.log`、`run-{default,grayscale,subpixel}.stdout/stderr.log`、`run-release-default.stdout/stderr.log`。

复现截图/OCR：先启动对应模式的探针，然后（Windows PowerShell 5.1，执行策略需 Bypass）：
```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\capture-window.ps1 -OutFile .\window-default.png -ProcessId <PID> -Title 'GPUI'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\ocr-screenshot.ps1 -InFile .\window-default.png
```
`-Title 'GPUI'` 用 ASCII 子串是因为无 BOM 的 UTF-8 脚本在 Windows PowerShell 5.1 默认按 ANSI 读取，中文默认标题会乱码；脚本仍按 PID 与类名 `Zed::Window` 筛选，所以不会抓到探针自己的控制台窗口。截图脚本需要桌面可见；无桌面/锁屏环境不能以它作为窗口可见性的证据。
