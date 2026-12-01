# 设置窗功能搭配提案（信息架构）· 2026-12-01

> 回答「是否需要讨论设置功能怎么搭配」：**需要，且必须先于 Slint 重写**——重写是推倒重来的机会，只搬旧结构等于把混乱重新装修一遍。本文给出页签划分、字段归组、联动与生效语义，含 3 个待拍板问题。

## 1. 页签提案（5 页 + 关于）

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