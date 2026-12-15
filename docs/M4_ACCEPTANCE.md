# M4 验收清单 · Slint 迁移收尾（方案B）

> 迁移计划见 docs/SLINT_MIGRATION_PLAN.md §4；风格见 docs/UI_STYLE_SPEC.md；字体族裁决以 docs/DECISIONS_2026-11-11.md §6 为权威。
> 进度：M1（设置窗）/ M2（主行情窗）/ M3（行情条）已完成（2026-12-11，代码级；编译门禁在 CI）。M4 = 依赖清理 + font_family 接线 + 本验收文档。

## 1. 构建与测试（CI 必须全绿）

> 本地门禁实测（2026-12-14，本机已装 Rust 1.100.1 + MSVC BuildTools）：1 ✅ fmt；2 ✅ stock-app 134 单测零回退；3 ✅ stock-core 全阶段零回退；4 ✅ workspace build exit=0；5 ✅ parity stage3/4/5 全过（stage4 基线哈希随 M4 依赖清理更新后 673 项零失败）；6 ✅ check_contract + verify_bridge 联网对拍 25 项全过；7 ✅ 发布就绪 39 断言 0 FAIL。CI push 后复核。

1. `cargo fmt --all -- --check`
2. `cargo test -p stock-app`（全量单测零回退；M4 只加纯函数 resolve_font_family，无新增单测，CI 冒烟覆盖）
3. `cargo test -p stock-core`（全阶段既有门禁零回退：stage4_signals / stage5_longtail 等）
4. `cargo build --workspace`（删 eframe/egui 后依赖树收缩；**Cargo.lock 由 cargo 自动更新**，集成方构建时生效，勿手改）
5. `scripts/parity*.py`（用 `D:\code\stock\.venv` 的 python）——**UI 迁移不动数据层，parity 预期零变化**，作为回归门禁
6. pyeasyquotation 桥：`python scripts/check_contract.py`（静态门禁）+ `D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py`（联网对拍）
7. `python scripts/check_publish_ready.py`

## 2. 依赖清理核验

- [x] stock-app/Cargo.toml 已删 eframe / egui 两行；slint、winresource 及其他依赖不动
- [x] 全 stock-app/src grep：egui/eframe 仅存于注释（历史说明），零代码级引用
- [ ] Cargo.lock 不手改：cargo build 时自动更新（eframe/egui 相关条目消失）

## 3. font_family 接线核验（M1 遗留 TODO(M2)）

- [x] 主窗字体族 = STOCK_APP_FONT env 覆盖 > app_cfg.font_family 配置位（docs/DECISIONS_2026-11-11.md §6 为权威）
- [ ] env 沿用既有约定（值为字体文件路径）：msyhbd/simhei/Deng 映射到系统族名，未知文件回落配置位
- [ ] Slint 未装族名时自动回落系统默认字体（不改模板，Text 统一走窗口 default-font-family）
- [ ] 设置窗改字体族 → 主窗下一拍（30ms）生效（渲染线程每拍 set，热重载链路同 font_size）

## 4. 实机清单

- 运行验证（2026-12-15，本机）：重新编译 release 并部署 D:\软件\stock-app 后启动正常——主窗「A股行情监控」visible=True（GetWindowRect=1202,107,1581,205）、行情条「stock-app-taskbar」visible=True（GetWindowRect=845,1036,1309,1065）、进程稳定存活、trace.log 新条目无 error；cargo test -p stock-app 134 项全过。2026-12-14 的同款记录因 exe 未重新编译部署、配置仍为 main_hidden=true 而作废。视觉截图仍留待用户实机确认。
- [ ] 主窗截图（行情行 / 涨跌色 / 玻璃底色 / 右键菜单 / 轮播翻页）——P0 实机已抓图确认行情行渲染且无系统标题栏，完整视觉仍待用户实机确认
- [x] 启动即显示主窗——2026-12-15 P0 整改：config::sanitize() 加载即清 main_hidden、app.rs 不再拉起 startup-hide 兜底线程与初始隐藏计时、set_main_hidden 不再写盘；部署配置 main_hidden=false / font_family=微软雅黑。新 exe 的 GetWindowRect/IsWindowVisible 实测 visible=True、rect=1202,107,1526,242。
- [ ] 行情条截图对照 docs/UI_STYLE_SPEC.md（红涨绿跌仅数字、overlay 观感）——P0 实机已抓图确认窗口创建、贴任务栏、红绿盘比例条与行情行渲染；完整视觉仍待用户实机确认
- [ ] 托盘联动：隐藏主界面 / 恢复 / 退出 / 设置拉起（2026-12-15 已实测设置子进程拉起与关闭，主窗保持响应）
- [x] 设置窗热重载：改配置 1 秒内主窗生效（2026-12-15 实测：外部写 main_per_page=3→4 后约 1 秒主窗高度 250→280、hot-reloaded 日志出现、主进程 Responding=True；连续 8 次快速写盘无卡死、配置无回落）
- [x] 配置与窗口位置健壮性：sanitize 拒绝 -21333 隐藏哨兵/离屏坐标；隐藏窗口时不再保存 position；热重载遇 atomic_write rename 间隙保留内存配置；位置写盘改为读-改-写避免覆盖设置子进程新值。实测隐藏主窗 3 秒后 window_pos 保持 [152,152]，重启恢复在屏内。
- [x] 主窗可拖动（2026-12-15 实测）：原全屏 TouchArea 吞掉 WindowMoveArea 事件；改为 TouchArea 回调内用屏幕坐标（GetCursorPos）驱动窗口移动，3px 内抖动仍按点击处理。debug 构建经 Slint 事件派发合成按下→移动→抬起，窗口从 152,152 移到 247,217；release 部署后主窗 visible、rect=152,152,531,250。
- [x] 任务栏行情条分列（2026-12-15 实测）：原所有数字列 width=parent.width 且右对齐导致文字重叠；改为按 taskbar_data::column_right_edges 下发各列右缘、列间留 10px，字号 12px→10px。实机截图确认「胜宏科技 127.68 -0.52%」三列分离、无重叠。
- [ ] 单实例：第二实例启动不重复开窗；--settings-ui 子进程不占单实例锁

## 5. 提交纪律

- M4 子任务不提交；由 lead 审查 diff 后统一提交
- 改 .rs 后 LastWriteTime 可能不变（ops_edit_file 特性）：集成方先 touch 源文件或核对 exe 时间戳再 cargo build
- 发布前核对 Slint Royalty-free 全文义务（docs/SLINT_MIGRATION_PLAN.md §1）
