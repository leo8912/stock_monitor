# AGENTS.md — stock-app 项目协作约定

## UI（2026-12-01 起暂行标准，用户拍板）

- 全部 UI 按 docs/UI_STYLE_SPEC.md 执行（Win11 Fluent v3）：侧栏 280px 图标导航、分区 + 行条、每行副文、8px 圆角、Segoe UI Variable / 微软雅黑；accent #4CC2FF 仅浅语义（开关 ON / 主按钮 / 选中竖条 / 链接），禁止大面积蓝底块；行情红绿只用于数字。
- 渲染栈：方案B 已拍板 → 迁移 Slint（docs/SLINT_MIGRATION_PLAN.md）；迁移完成前 egui 代码只修 bug、不加新 UI 功能。
- 设置功能搭配按 docs/SETTINGS_IA_PROPOSAL.md **§0 最终 IA（用户指定）**：5 页顺序固定 = 自选股（默认、两列并排：左输入框+下方浮出候选、回车选第一条 / 右列表拖拽排序+行尾删除）→ 常规（开机启动、主界面每页个数与切换间隔、任务栏行情每页个数与切换间隔）→ 外观（字体、不透明度）→ 提醒 → 关于（版本号 + 检查更新按钮）；自动保存立即生效。未接线配置位（quant_* / push_* / wecom_* / close_export_*）不上 UI；文案禁「仅配置位 / 未启用」等词。样图 out/probe/settings_mockup_v4_watchlist.html。