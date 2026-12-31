# 设置窗功能搭配提案（信息架构）· 2026-12-01

> 回答「是否需要讨论设置功能怎么搭配」：**需要，且必须先于 Slint 重写**——重写是推倒重来的机会，只搬旧结构等于把混乱重新装修一遍。本文给出页签划分、字段归组、联动与生效语义，含 3 个待拍板问题。

## 0. 【最终 IA · 2026-12-01 用户指定，覆盖以下所有旧提案】

> 用户把页签称为「列」。以下顺序与内容为**最终版**，M1 按此实现；§1–§4 旧提案保留存档。

| # | 页签 | 内容与交互 |
|---|---|---|
| 1 | **自选股（默认第一页，最常用）** | 页面内**两列并排**：左列输入框（输入代码/名称/拼音时**下方浮出候选列表**，**回车自动选第一条**）；右列自选股列表（**拖拽排序**，每行末尾**删除按钮**）。改动即存，删除可撤销 |
| 2 | **常规** | 开机启动；**主界面**每页个数 + 切换间隔；**任务栏行情界面**每页个数 + 切换间隔 |
| 3 | **外观** | 字体（族 + 字号）、不透明度 |
| 4 | **提醒** | 封单骤减 / 开板提醒（高级阈值折叠） |
| 5 | **历史通知** | 指标观察等已确认的历史通知列表（只读；本地记录来自 `indicator_lab.sqlite`） |
| 6 | **关于** | 版本号 + **检查更新按钮** |

> 2026-12-22 用户确认：**保留「历史通知」页**，位置固定在「提醒」与「关于」之间，共六页。原先的五页口径作废；`settings_gpui.rs` 与 `scripts/check_desktop_settings.py` 都以本表为准。

**落地注记（M1 实现约束）**：
- 现有 AppConfig 只有 `taskbar_per_page` / `taskbar_carousel_interval`（任务栏行情条）。「主界面每页个数 / 切换间隔」是**新配置位**：建议 `main_per_page: u32` 默认 3、`main_carousel_interval: u64` 默认 5，需同步 Default / `#[serde(default)]` / sanitize（区间 1-20 / 1-60），并保证 142 单测零回退。
- `font_family` 现在只记录偏好不参与渲染（app.rs:1278 注释 C-06）；M1 至少让设置可选并落盘，渲染接线风险大则留 TODO。
- 候选检索复用 `settings_logic::add_watchlist_code / remove_watchlist_code / move_watchlist_code`（139/149/180 行）；现有目录缓存与拼音搜索在 stock-core，回车选第一条为新交互（原 spec: 名称/拼音必须点选，此处**以用户新指令为准**）。
- 检查更新：`stock-core::updater::check_update_available(release, current)` 已存在（纯函数），但**没有**拉取 release 的接口/网络调用；按钮先做可点击 + 当前版本展示 + 检查动作占位，**禁止伪造「已是最新」结论**。版本号读 `version.json`。
- 自动保存立即生效、v3 Win11 Fluent 风格、未接线配置位不上 UI 三条不变。

## 1. 页签提案（5 页 + 关于）【存档，已被 §0 覆盖】

| 页 | 内容（config 字段） | 控件 |
|---|---|---|
| 常规 | auto_start；refresh_secs；启动时主窗显隐（main_hidden）；数据目录、拼音库（只读） | 开关 / 步进器 / 只读行 |
| 行情条 | taskbar_quote_enabled；显示列（price / change / dark_flow / seal·仅涨跌停日）；per_page；carousel_interval；实时预览 | 开关 + chips + 步进器 + 预览 |
| 自选股 | 现有单输入框 + 候选 + 列表 + 撤销（spec watchlist_ux 全保留） | 自定义 |
| 提醒 | seal_alert_enabled；开板提醒；高级折叠组（window / decay_ratio / min_seal_amount / min_net_outflow / cooldown / min_seal_duration / sample_interval） | 开关 + 步进器 |
| 外观 | font_size；transparency；主题（当前只读）；font_family 仅记录偏好不参与渲染 → 不上 UI | 步进器 / 只读 |
| 关于 | 版本 / 暗盘 / 拼音库 / 草稿状态灯 + 说明 | 只读 |

- **未接线配置位不上 UI**：quant_*（8 项）、push/wecom（5 项）、close_export（2 项）继续留在 config.json（spec 的 experimental_note 与 copy_rules 本就如此约定），接线后再按本表归页。
- **refresh_secs / breadth_secs / dark_secs**：refresh_secs 上「常规」；breadth/dark 属于取数节奏，配置文件管理即可，不上 UI。

## 2. 联动矩阵（Slint 里用 enabled 绑定实现）

- taskbar_quote_enabled = false → 4 个列 chip + 预览**禁用**（不隐藏，保布局稳定）。
- taskbar_show_seal = true 且当日无涨跌停 → 预览中封单列禁用态（配置保留）。
- seal_alert_enabled = false → 高级折叠组禁用。
- refresh_secs 校验 1-60；transparency 0-100；font_size 8-32（settings_logic 现有校验照搬）。

## 3. 生效语义（待拍板）

- spec 现有字段大多 effective:live。建议采纳 Win顺模型：**自动保存、立即生效**（页脚显示「修改会自动保存，立即生效」）；自选股操作即改即存 + 撤销兜底。
- 保守替代：保留现状「草稿 + 保存 / 取消 + 原子回滚」（persist_settings 单测已覆盖）。

## 4. 拍板结果（2026-12-01，用户确认）

1. 页签划分：**五页**（常规/行情条/自选股/提醒/外观+关于）。
2. 生效模型：**自动保存、立即生效**（Win顺模型；自选股即改即存 + 撤销兜底）。
3. 迁移启动：**跳过 M0 spike，直接 M1 重写设置窗**。

（原「待拍板 3 题」已全部拍板，以下保留原文存档）

## 4b. 待拍板 3 题（原文存档）

1. 页签划分：5 页（推荐）还是维持 3 页？
2. 生效模型：自动保存（推荐）还是草稿 + 保存/取消？
3. 迁移启动：先 M0 spike 验证 Slint 可行性（推荐）还是直接全量重写？