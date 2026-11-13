# 苹果玻璃风：能做到哪一步，代价是什么

> 2026-11-12 · 第十六轮。回答「有没有苹果玻璃风」以及「为什么前几版总是
> 设计稿好看、实机难看」。**本文是技术裁决，不是效果图**。
> 配套可交互稿：`ui/preview.html`（右上切「苹果玻璃 / 单色仪表」）。
>
> **2026-11-13 第十八轮更新（当前）**：方案 A「拟态玻璃」已**落地到 Rust**：
> `app.rs` 的 `UI_*` 令牌改为深蓝灰三层递进 + 系统蓝 `#0A84FF`，
> 卡片 14px 圆角 + 1px 冷光边，`extreme_bg_color` / `ScrollStyle::solid()`
> 修掉纯黑输入框与白色滚动条，`taskbar.rs::tint_settings_border()` 增加
> `DWMWA_USE_IMMERSIVE_DARK_MODE` 让系统标题栏跟随深色。方案 B（DWM
> Mica/Acrylic）与 C（换 WebView 栈）的裁决**不变**。本文 §4 与文末
> 「Rust 渲染器未改」是第十六 / 十七轮历史快照，已失效。

---

## 1. 先说结论

| 方案 | 观感 | 改动面 | 能否在本机验证 | 建议 |
|---|---|---|---|---|
| **A · 拟态玻璃**（推荐） | 接近 macOS 设置窗 80% | 纯 egui 绘制 + 令牌，不动窗口 | 需一次重编 + 截图 | **本轮采纳，先定稿设计** |
| B · 系统真毛玻璃 | 100% 原生 Mica / Acrylic | DWM + 透明视口 + 自绘标题栏 | 需 2~3 轮实机调试 | 暂缓，等 A 验收后 |
| C · 换渲染栈 | 100% CSS `backdrop-filter` | 推翻 egui，换 WebView/Slint | 等于重写 | **否决** |

**一句话**：egui 用 glow 光栅化，渲染时**拿不到窗口背后的桌面像素**，
所以在纯 Rust 里做不出 `backdrop-filter: blur()`。能做的、且视觉上足够像的，
是「分层半透明 + 1px 镜面高光 + 20px 大圆角 + 多层柔和阴影 + 蓝色系统强调色」，
即方案 A。真模糊必须借 Windows DWM（方案 B），那是操作系统替你画的。

---

## 2. 能力边界（逐项核对 egui 0.37 本地 registry）

| 玻璃层 | CSS 做法 | egui 0.37 原语 | 判定 |
|---|---|---|---|
| 桌面层（壁纸） | 渐变 + 光斑 | 窗口外内容不可采样 | **做不到**，只能画在窗口内 |
| 窗口模糊 | `backdrop-filter: blur(32px)` | `Frame` 只有 `fill/stroke/corner_radius/shadow` | **做不到**，需 DWM |
| 半透明面板 | `rgba(255,255,255,.07)` | `Color32::from_rgba_unmultiplied` + `Frame::fill` | ✅ |
| 1px 镜面高光边 | `inset 0 1px 0 rgba(...)` | `Frame::stroke` 或 `Shape::rect_filled` 叠一层 | ✅ |
| 20px 大圆角 | `border-radius: 20px` | `CornerRadius::same(20)` | ✅ |
| 多层柔和阴影 | `box-shadow: 0 24px 60px ...` | `Frame::shadow(Shadow)`（`frame.rs:327`） | ✅ |
| 渐变 / 色彩渗透 | `radial-gradient` | `Mesh` 顶点色（`app.rs:1722` 已有 `h_gradient`） | ✅ |
| iOS 圆形开关 | 自定义 | `Shape::rect_filled + circle_filled`（`app.rs:1067` 已是自绘） | ✅ |
| 分段控件 | 自定义 | `Shape` 自绘 + `Sense::click` | ✅ |
| 动画过渡 | `transition` | 立即模式需手动插值 / `ctx.request_repaint` | ⚠️ 可省 |

关键取舍：**方案 A 把「窗内光斑」画进窗口**，让面板看起来像浮在一层有深度的
材质上；视觉上足够，但不要把设计稿里的桌面渐变误当成实机能透出壁纸。

---

## 3. 方案 A 落地清单（下一次重编，按风险排序）

全部是纯绘制层改动，**不碰 `AppConfig` / `CliAction` / `Cargo.toml` / `Cargo.lock`**：

1. **令牌替换**：`app.rs:47-61` 的 15 个 `UI_*` 换成 `glass.css` 的色值。
   强调色 `UI_ACCENT` 由琥珀 `#E8A94A` → 系统蓝 `#0A84FF`；
   `UI_UP/UI_DOWN` 保持 A 股涨红跌绿（`#FF453A` / `#30D158`）。
   ⚠️ 注意 `Color32::from_rgb` → `from_rgba_unmultiplied` 时 alpha 要乘进 RGB，
   否则半透明色会在 glow 混合下发灰。
2. **圆角与描边**：`settings_apply_theme` 的 `CornerRadius::same(5)` → `same(10~20)`；
   `settings_bar_preview` / banner 的 `Frame` 加 `.shadow(Shadow::default())`
   与 1px `UI_LINE` 描边。
3. **顶部光斑**：`draw_settings` 入口用 `h_gradient()` 扩展一个 `radial_bloom()`
   （`Mesh` 顶点色，2~3 个大色块，alpha < 0.15）铺在内容区底层。
4. **控件自绘**：`settings_switch` 改 42×24 药丸 + 白圆钮；`settings_chip`
   改分段控件（选中项实底、未选透明）。两者现在就是自绘函数，改动局部。
5. **导航**：`settings_nav_button` 的「3px 左侧竖条」改「圆角淡蓝底 + 无竖条」，
   行高 34 → 38，边距 18 → 20。
6. **状态灯**：`draw_settings` 顶栏右侧从「草稿 · 未保存」改 4 个胶囊状态灯
   （版本 / 暗盘 / 拼音库 / 未保存），数据来自 `about.status_lights`。

**风险与坑**

- `style_mut()` 只改设置视口 Ui 的副本，**不要提到全局**：主行情窗 309×218
  与任务栏会一起变色。
- 所有 Panel 闭包仍要 `self.settings_draft.take()` 绕借用；本次不改这个机制，
  否则会和第 3 节的信息架构改动互相干扰。
- 中文手绘 `Painter::text` 的 `FontFamily::Proportional` 在蓝色淡底上对比度
  要实机确认；`UI_TEXT #F5F6F8` 对 `rgba(255,255,255,.07)` 约 12:1，安全。
- `CARGO_BASELINE` 断言根 `Cargo.toml` / `Cargo.lock` 的 SHA-256，**不要为了
  阴影 / 模糊顺手加依赖**，全部用 egui 自带原语。

**验收**：`out/rebuild_and_commit.bat` → `out/preview_ui.bat` →
`out/ui/settings_latest.png` 与 `ui/preview.html` 并排比对；重点看圆角、
开关命中区、蓝底中文清晰度、DPI 1.5x 下 1px 高光是否消失。

---

## 4. 方案 B（真毛玻璃）为什么暂缓

需要同时满足四件事，且每一件都可能触发新一轮「还是有边框」：

1. `settings_viewport_builder()` 从 `with_decorations(true)` /
   `with_transparent(false)` 改为 `with_transparent(true)`；
   ⚠️ `app.rs:955-968` 注释明确写：子视口会继承 ROOT 的 `transparent=true`，
   当初正是为了挡这个才显式设 false。改回去会让背后窗口内容透上来。
2. 无系统标题栏后要**自绘标题栏 + 关闭按钮 + 拖拽区**（`Sense::drag` +
   `ctx.send_viewport_cmd`），并处理右上角命中测试。
3. Win11：`DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE=38, ...)`，
   值 `3=DWMSBT_TRANSIENTWINDOW`(Acrylic) / `2=DWMSBT_MAINWINDOW`(Mica)。
   Win10：只能用未文档化的 `SetWindowCompositionAttribute` +
   `ACCENT_ENABLE_ACRYLICBLURBEHIND`，兼容性与稳定性都差。
   现有 `taskbar.rs:736` 已声明 `DwmSetWindowAttribute`，FFI 可复用。
4. DWM 会按窗口样式画边框 —— 这正是第十一轮修过的问题，
   `strip_window_frame()` 可能被重新触发。

**另一个现实约束**：本机 MacType 全局注入导致工具宿主无法启动外部进程
（见 §6 与 `out/fix_process_blocker.bat`）。方案 B 需要 2~3 轮
「改 → 编译 → 截图 → 反馈」，在验证闭环打通前做它，返工概率极高。

**建议顺序**：先跑 `fix_process_blocker.bat` 恢复编译 / 截图 →
落地方案 A 并验收 → 若仍要真模糊，单独立项做 B，且保留
`STOCK_APP_GLASS=0` 环境变量一键回退到 A。

---

## 5. 方案 C 为什么否决

换 Tauri / WebView2 / Slint 能直接拿 CSS `backdrop-filter`，但要付出：

- 单 exe 14.84 MB → WebView2 运行时 ~120 MB+，或直接依赖系统 WebView2；
- 现有 410 单测 + Python 逐值对拍 + 4-crate 分层全部要重接 UI 层；
- 任务栏嵌入 / 无边框 / DPI 那套 Win32 FFI 要重写一遍。

为了一个模糊效果推翻「单文件分发」这个**唯一被实测证实的 Rust 优势**，
投入产出比不成立。

---

## 6. 本轮已落地的部分（零重编）

| 文件 | 内容 |
|---|---|
| `ui/settings.spec.js` | schema 2：按任务重排 3 页 / 去掉 8 个假滑块 / 文案规则数据化 / 玻璃分层声明 |
| `ui/glass.css` | 完整苹果玻璃令牌层，覆盖在 `tokens.css` 之上，一个 `<link>` 即可切换 |
| `ui/preview.html` | 双主题切换 + 「设计说明」+ 「关于」状态灯页；零编译可交互 |
| `ui/settings.spec.json` | 严格 JSON，6 条守卫全绿（3 页 / 9 字段 / G3–G6 零违规） |
| `out/sync_ui_spec.py` | 新增 G5 文案黑话 / 长度守卫、G6 主区零假控件守卫、G2 双主题资源检查 |
| `out/fix_process_blocker.bat/.ps1` | 诊断 + 备份 + 可回滚地解除 MacType 注入冲突 |

> **2026-11-12 第十七轮补记**：`settings.spec.js` 已升级到 **schema 3**
> （自选股单入口 + 行式候选），上表「schema 2」是第十六轮快照；
> 玻璃分层声明与 A/B/C 三档裁决不变。第十七轮在自选股页落地了方案 A 的
> 最小试点：半透明圆角面 + 1px 描边 + 内高光，仍零 OS 依赖、零新依赖。

**第十六轮 Rust 渲染器未改**，理由见 §4：设计未定稿 + 验证闭环未打通时，
把 6 处绘制改动塞进一次无法编译验证的重编，正是前三次返工的模式。
第十七轮只改了设置窗口自选股这一页的渲染（见 `CURRENT_STATUS.md`）。
先请你看 `ui/preview.html` 拍板方向，再一次性翻译到 egui。
