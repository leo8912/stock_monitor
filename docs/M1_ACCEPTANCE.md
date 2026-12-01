# M1 验收清单 · Slint 设置窗（方案B）

> 最终 IA 见 docs/SETTINGS_IA_PROPOSAL.md §0；风格见 docs/UI_STYLE_SPEC.md；架构见 docs/SLINT_MIGRATION_PLAN.md。
> 用户 2026-12-01 拍板：删除按钮不弹确认，删除后 5 秒内可撤销。

## 1. 构建与测试（必须全绿）

1. `cargo fmt --all -- --check`
2. `cargo test -p stock-app`（现有 142 单测零回退；新增字段需补单测）
3. `cargo build -p stock-app --release`
4. `python scripts/check_publish_ready.py`（Cargo.lock 变更需保持 LF；`.gitattributes` 已有 `Cargo.lock text eol=lf`）

## 2. 启动路径

1. `stock-app.exe --settings-ui` 单独启动设置窗（不占单实例锁）
2. 托盘「设置」→ 拉起该子进程（**不得发送 Close/退出**）
3. 主 GUI 运行时改动配置 → 1 秒内热重载生效（app_cfg 更新 + taskbar::configure）
4. `STOCK_APP_OPEN_SETTINGS=1` 旧路径不回归（保留 egui 视口或明确下线）

## 3. 五页功能（按最终 IA 顺序）

- [ ] 自选股（默认首页）：两列并排；输入框下方浮出候选；回车自动选第一条；右列拖拽排序；行尾删除按钮（不弹确认，5 秒撤销）
- [ ] 常规：开机启动；主界面每页个数 / 切换间隔（新增 main_per_page / main_carousel_interval）；任务栏行情每页个数 / 切换间隔
- [ ] 外观：字体（族+字号）、不透明度
- [ ] 提醒：封单骤减 / 开板提醒，阈值参数折叠
- [ ] 关于：版本号（读 version.json）+ 检查更新按钮（不伪造「已是最新」结论）

## 4. 风格（v3 Win11 Fluent）

- [ ] 侧栏 230–280px 图标导航 + 搜索框；选中灰底 + 左侧 3px `#4CC2FF` 竖条
- [ ] 分区标题 + 行条（8px 圆角、每行副文）；字号层级 20/14.5/13/11.5
- [ ] `#4CC2FF` 仅用于开关 ON / 主按钮 / 选中竖条 / 链接；无大面积蓝底块
- [ ] 行情红绿仅用于数字
- [ ] 页脚「修改会自动保存，立即生效」

## 5. 实机证据

- 设置窗截图存 `out/probe/settings_slint.png`（脚本 `scripts/capture_window.py`）
- 对照样图 `out/probe/mockup_v4_watchlist.png`
- 托盘点「设置」后主进程仍存活（trace.log 有 `dispatch SETTINGS`，无 Close）

## 6. 提交纪律

- M1 子任务不提交；由 lead 审查 diff 后统一提交
- 发布前核对 Slint Royalty-free 全文义务（docs/SLINT_MIGRATION_PLAN.md §1）