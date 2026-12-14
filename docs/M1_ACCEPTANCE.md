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

- [x] 侧栏 230–280px 图标导航 + 搜索框；选中灰底 + 左侧 3px `#4CC2FF` 竖条
- [x] 分区标题 + 行条（8px 圆角、每行副文）；字号层级 20/14.5/13/11.5
- [x] `#4CC2FF` 仅用于开关 ON / 主按钮 / 选中竖条 / 链接；无大面积蓝底块
- [x] 行情红绿仅用于数字
- [x] 页脚「修改会自动保存，立即生效」

## 5. 实机证据

- 设置窗截图存 `out/probe/settings_slint.png`（脚本 `scripts/capture_window.py`）
- 对照样图 `out/probe/mockup_v4_watchlist.png`
- 托盘点「设置」后主进程仍存活（trace.log 有 `dispatch SETTINGS`，无 Close）

## 5b. M1 集成验收结果（2026-12-01，lead 复核）

- `cargo fmt --all` ✅；`cargo test -p stock-app` **144 passed / 0 failed**（原 142 + 新增 2）✅；`cargo build -p stock-app --release` ✅（3 条既有 win32 警告）
- `cargo test -p stock-core --test stage4_signals --test stage5_longtail` 9/9 ✅；`scripts/parity_stage4_signals.py` **673/0** ✅；`scripts/check_publish_ready.py` **39 断言 / 0 FAIL** ✅（4 处既有 BLOCKED-BY-USER）
- **集成期修复**（lead 审查发现）：① Slint 设置窗写 watchlist.json 后主窗原先不重载，导致增删/拖拽自选股不生效 → 新增 `reload_watchlist_if_changed()` + `commit_watchlist()` 下发；② 热重载 mtime 改毫秒精度，避免同秒连点漏刷；③ ✕ 字形缺字改「×」/「行尾删除」。
- **已知既有真源漂移（非 M1 引入，本轮不修）**：`parity_stage5_longtail.py` 的 `C-19/release/global_replace_defect` 失败：Python 真源 `gen_stage5_golden.py:1362` 输入 `"1.0.dev1"` 期望 `'1.0.de1'`（全局替换掉 dev 里的 v），Rust `updater::normalize_tag_name` 按单测「只剥首个前导 v、dev 段保留」得 `'1.0.dev1'`。该 golden 与本轮改动零交集；Rust 侧 `stage5_longtail` 9/9 全绿。处置：**保留为真源缺陷记录**，另起任务裁决是否修 Python 真源，M1 不因此阻塞。
- **M2 遗留**：worker 的 breadth/dark/quant 周期仍读启动快照；`font_family` 落盘但 egui 渲染未接线；拖拽无实时幽灵预览；侧栏搜索框为视觉占位；连续删除 toast 计时不重启；自动保存失败仅写 trace_log。

## 6. 提交纪律

- M1 子任务不提交；由 lead 审查 diff 后统一提交
- 发布前核对 Slint Royalty-free 全文义务（docs/SLINT_MIGRATION_PLAN.md §1）