# AGENTS.md — stock-app（GUI + CLI）

## 模块目的
- 唯一 [[bin]] crate（无 [lib]，不发布 crates.io）：egui/eframe 主界面 + 任务栏行情条 + Slint 设置窗（方案B，docs/SLINT_MIGRATION_PLAN.md）+ CLI 导出/统计/量化动作。

## 命令（Windows；cargo 在 %USERPROFILE%\.cargo\bin\cargo.exe）
- cargo test -p stock-app（全量单测零回退；改 UI 字段需补单测）
- cargo build -p stock-app --release → 部署：结束 D:\软件\stock-app\stock-app.exe 进程 → 复制 target/release/stock-app.exe 到 D:\软件\stock-app\ 并启动（用户要求每次修改都自动执行）
- cargo run -p stock-app -- --once / --stats / --export-stats / --export-csv / --export-history / --push-dry-run / --quant-scan / --quant-dry-run / --settings-ui（全集见 src/main.rs 顶部注释）
- Known commands: see docs/M1_ACCEPTANCE.md（验收清单）

## 本地规则（已验证，勿违反）
- UI 一律按 docs/UI_STYLE_SPEC.md（Win11 Fluent v3：侧栏图标导航、分区+行条、每行副文、8px 圆角、Segoe UI Variable/微软雅黑；accent #4CC2FF 仅浅语义、禁大面积蓝底块；行情红绿只用于数字）。
- 渲染栈方案B 已拍板 → 整体迁移 Slint；迁移完成前 egui 只修 bug、不加新 UI 功能。
- 设置窗按 docs/SETTINGS_IA_PROPOSAL.md §0 五页固定顺序（自选股→常规→外观→提醒→关于），自动保存立即生效；未接线配置位不上 UI。
- 改 .rs 后（尤其经 ops_edit_file）LastWriteTime 可能不变，cargo 会误判「无改动」跳过重编译：改完先 touch 源文件或核对 exe 时间戳再 build。
- 每次编译必须递增并报告构建版本号（用户 2026-12-15 要求）：build.rs 自动递增 `target/stock-app-build-counter.txt`，生成 `0.1.0+buildN.YYYYMMDD-HHMMSS`；cargo 输出、`stock-app --help`、exe 同目录 `trace.log` 均可见。编译完成后在回复中写出版本号，部署后核对 exe 时间戳，避免用户误用旧测试程序。
- 部署目标 D:\软件\stock-app\ 带空格，命令内路径必须引号；改配置后主窗 1 秒内热重载生效。

## 文档
- 本模块权威：docs/M1_ACCEPTANCE.md · docs/UI_STYLE_SPEC.md · docs/SLINT_MIGRATION_PLAN.md · docs/SETTINGS_IA_PROPOSAL.md §0；其余见根 AGENTS.md「文档导航」。
