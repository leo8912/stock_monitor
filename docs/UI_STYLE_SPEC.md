# stock-app UI 风格规范（暂行标准）· v3 · 2026-12-01

> **状态**：用户拍板——本规范为 stock-app **全部 UI 的暂行统一标准**（设置窗、主行情窗、任务栏行情条、托盘菜单观感），后续所有 UI 工作先对照本文件，直至用户改判。
> 参照物：Win顺 设置界面（Win11 Fluent 语言）+ v3 样图 out/probe/settings_mockup_v3_fluent.html（渲染图 out/probe/mockup_v3_fluent.png）。
>
> **代码令牌（2026-12-22）**：颜色、统一界面字体与输入占位色已集中到 `stock-app/src/gpui_theme.rs`；改视觉规范时同步该文件与本文。字号和局部圆角/布局参数仍由各窗口定义，本规范与网页设计稿用于人读对照，不代替窗口实际渲染。

## 1. 色彩令牌（Fluent 暗色）

| 令牌 | 值 | 用途 |
|---|---|---|
| bg | #202020 | 内容区底 |
| panel | #2b2b2b | 侧栏底 |
| card | #2d2d2d | 行条/卡片底 |
| stroke | white 7% | 行条/卡片描边 |
| text / sub / muted / faint | #ffffff / #c8c8c8 / #9a9a9a / #7a7a7a | 四级文字 |
| hover | white 5% | 导航与行悬停 |
| **accent** | **#4CC2FF** | **仅浅语义**：开关 ON、主按钮、选中竖条、链接。禁止大面积蓝底块 |
| up / down | 沿用主窗 UI_UP / UI_DOWN | 仅行情数字（A 股红涨绿跌） |

## 2. 字体与字号

- 字族：Segoe UI Variable Text → Segoe UI → Microsoft YaHei UI（回退链）。
- 层级：h1 20px/600；区标题 14.5px/600；正文 13px；导航 12.5px；副文 11.5px；页脚 11px。

## 3. 结构（三段式）

1. **侧栏 280px**：顶部搜索框（Ctrl+F）；图标导航（选中 = 灰底 + 左侧 3px accent 竖条，悬停 = white 5%）；底部两行状态（保存提示 + 版本）。
2. **内容区**：h1 + 一行副说明；**分区(section)** = 彩色小图标 + 标题 + 灰字说明段；**行条** = 独立圆角 8px 矩形（card 底、1px 描边、间距 6px、内边距 12×16），行内左侧 label + 副文、右侧控件。
3. **页脚 40px**：左侧状态行，右侧操作按钮（次按钮描边、主按钮 accent 实底深字）。

## 4. 控件

- 开关：40×20 胶囊；ON = accent 实底 + 深色圆点（右），OFF = 透明底 + 灰描边 + 灰点（左）。
- 步进器（— n +）：精确数值（每页只数、间隔秒数、字号、不透明度）；滑杆仅用于连续量。
- chip：描边式（选中 = accent 描边 + accent 字；未选中 = 灰描边灰字）；实心彩底禁用。
- 行内反馈：错误/轻提示写在行副文位，不进全局错误区。

## 5. 窗口与文案

- 系统深色标题栏（DWMWA_USE_IMMERSIVE_DARK_MODE，taskbar.rs::tint_settings_border 已接）；窗口圆角 8px。
- 文案沿用 ui/settings.spec.json 的 copy_rules：禁用「仅配置位 / 未启用」等词；未接线能力不上 UI。
- 若采纳自动保存（见 SETTINGS_IA_PROPOSAL）：页脚与侧栏底部统一显示「修改会自动保存，立即生效」。