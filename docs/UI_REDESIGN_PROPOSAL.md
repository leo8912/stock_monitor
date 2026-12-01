# 设置窗 UI 重设计框架（v2 提案）· 2026-12-01

> 目标：以**主行情窗的暗色玻璃观感**统一整个应用；只动 egui 层，零新依赖、零窗口机制改动。
> **2026-12-01 用户裁决：否决蓝底**（#0A84FF / #122A48 系全部弃用）；结构与配色都可调。
> 样图 v2（石墨单色 / 琥珀仪表双主题可切换）：`out/probe/settings_mockup_v2.html`
> （artifact: http://127.0.0.1:3425/a/4de6opwwpxgcg4fymxl5t42lty/）。
> 现状截图对照：`out/probe/settings_real.png`（当前设置窗实机）。

> **2026-12-01 二次更新：用户拍板方案B（Slint 迁移），本节 egui 结论降级为历史记录。**现行标准见 [docs/UI_STYLE_SPEC.md](UI_STYLE_SPEC.md)，迁移计划见 [docs/SLINT_MIGRATION_PLAN.md](SLINT_MIGRATION_PLAN.md)，设置功能搭配见 [docs/SETTINGS_IA_PROPOSAL.md](SETTINGS_IA_PROPOSAL.md)。

## 0. 架构裁决：为什么继续用 egui（历史，已被方案B取代）

| 项 | 说明 |
|---|---|
| 硬约束 | Win11 任务栏 overlay（透明置顶 + 250ms z 序重抢）、托盘自绘菜单、单实例锁、绿色版单 exe、零新依赖（Cargo.lock SHA-256 门禁） |
| 结论 | **egui/eframe 继续作为渲染栈**（当前 0.37）。迁移 iced/Slint/Tauri/gpui 都要重写上述 Win32 层，与「好不好看」无关，成本/收益严重倒挂 |
| 依据 | docs/GLASS_UI.md 第十六/十八轮已裁决「换 WebView/Slint = 重写，否决」；本轮白边修复进一步验证 Win32 层是项目核心资产 |
| 例外 | 产品要做 CSS 级动效/复杂设计系统时才考虑 Tauri，需先出迁移评估（WebView2 运行时 + 任务栏 overlay 仍需原生窗口） |

## 0.5 v3 结构提案（2026-12-01 用户反馈 v2 仍丑后重做）

> 用户给的「好看」参照：Win顺 设置（Win11 Fluent）。要素：
> 侧栏 280px + 顶部搜索框；导航=图标+文字+圆角 8px 悬停/选中，选中左侧 3px 强调竖条；
> 内容=**分区(section)** 而非卡片：区头 = 彩色小图标 + 14.5px 标题 + 灰字说明段；
> 行 = 圆角 8px 独立矩形条(约 6px 间距)，内含 label+11.5px 灰副文 + 右侧控件（开关/步进器/按钮）；
> 交互控件右上对齐、正文左对齐；强调色 #4CC2FF（Win11 亮蓝，**浅底语义**：主按钮/选中态，非蓝底块）。
> 字体：Segoe UI Variable / Microsoft YaHei UI，13px 正文 / 11.5px 副文。
> 样图：`out/probe/settings_mockup_v3_fluent.html`（渲染图 mockup_v3_fluent.png）。

**v3 相比 v2 的结构差异**：卡片容器改为「分区+行条」两层层级（更接近系统设置观感）；
说明文字从 hover 提升为可见副文（每行都有 11.5px 灰说明）；区头加彩色图标锚点；
轮播用步进器代替滑杆（设置页更适合精确值）。

## 1. 设计原则（沿用主窗暗色玻璃语言）

1. **零蓝**：交互 / 选中一律石墨单色（accent = 石墨 #E8EBF0、选中底 #262D37）；红 #E5484D / 绿 #30A46C 只给行情数字。备选「琥珀仪表」整套令牌见 §2b（tokens.css 原本就是琥珀系，样图里两套可切换）。
2. **卡片化层级**：页 = 卡片（UI_PANEL #161B26、14px 圆角、6% 白描边）→ 行 = 分隔线。废除现在「满屏细线分区 + 蓝色小节标题」的线性观感。
3. **左导航升级**：图标 + 文字 + 选中态（accent-dim 底 + accent 文字），代替现在的整行蓝块。
4. **控件重塑**（全部 egui 自绘，settings_switch / chip 已有基础）：开关 38×20 胶囊（白点带阴影）；选项组改胶囊 chip（选中 accent-dim 底 + accent 字，未选中透明底 + line 描边）；滑杆 4px 细轨 + 白色圆点；行式表单保留（左标签 96px）。
5. **实时预览升级**：行情条预览加顶部 2px 红绿幅度条（与真实行情条同构）；封单列在无涨跌停时显示为禁用 chip「封单（仅涨跌停日）」。
6. **布局**：内容列最大宽度 ~640px；页面标题 17px/600 + 一行副说明放内容区顶部。
7. **底部操作栏**：左状态行、右「取消 / 保存设置」，primary 按钮改 accent 胶囊。

## 2. 令牌对照（全部已存在于 app.rs UI_*）

| 令牌 | 值 | 用途 |
|---|---|---|
| UI_BG | #10141C | 页面底 |
| UI_PANEL | #161B26 | 卡片底 |
| UI_SURFACE | #1C2230 | 列表项 / 预览底 |
| UI_LINE | #3A465C | 分隔 / 描边 |
| UI_INPUT | #212837 | 输入框 / 徽标底 |
| UI_TEXT / SUB / MUTED / FAINT | #F2F6FC / #C6D0E0 / #8E9BB0 / #647084 | 四级文字 |
**§2a 石墨单色系（推荐）**：UI_BG #0B0E13 / PANEL #14181F / SURFACE #1B2029 / LINE #2E353F / INPUT #20262F / 文字四级 #ECEFF3·#C3CBD5·#8993A1·#5C6674 / ACCENT **#E8EBF0**（石墨，按钮底石墨字深色）/ ACCENT_DIM #262D37 / UP-DOWN #E5484D·#30A46C。

**§2b 琥珀仪表（备选，tokens.css 现成）**：BG #0E1013 / PANEL #16191D / SURFACE #1E2228 / LINE #33383F / INPUT #24282E / ACCENT #E8A94A / ACCENT_DIM #221E17 / UP-DOWN #F0544C·#35B27A。

新增 2 个（两系通用）：`UI_LINE_HOVER`=#46546E；`UI_CARD_STROKE`=white_alpha(15)（卡片 6% 白描边，替代 1px 全描边）。
镜像规则：ui/tokens.css 顶部 MIRROR RULE 要求两侧同步修改。

## 3. 落地清单（纯 egui，预计 1 轮）

1. settings_ui.rs：`settings_section` → 卡片容器 `card_frame()`（UI_PANEL + 圆角 14 + 白 alpha 描边 + 内边距 18/16）；`settings_nav_button` 加自绘几何图标与样图配色
2. `settings_switch` 胶囊化；`settings_chip` 选中态改 accent-dim 底 + accent 字
3. `settings_bar_preview` 顶部加 2px 渐变幅度条；封单 chip 无涨跌停时禁用化
4. Slider 样式覆写（rail 4px + 白 handle）
5. app.rs：新增 `UI_CARD_STROKE` / `UI_LINE_HOVER`；`settings_apply_theme` 统一控件 hover 圆角 8px
6. ui/tokens.css 同步新令牌
7. 门禁：cargo test 全绿 + settings 截图进 out/probe 对照

## 4. 验收口径

- 样图 ↔ 实机截图并排对比（本轮已产出两图）
- 不改任何 settings_logic 校验 / 落盘行为；142 单测零回退
- 主行情窗 / 行情条 / 托盘菜单零改动