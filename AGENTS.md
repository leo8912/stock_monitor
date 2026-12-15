# AGENTS.md — easyquotation-rs 协作约定

## 仓库定位
- 本仓库是 **D:\code\stock（Python 版）的 Rust 架构迁移**：Python 真源只维护、不加新功能；新代码只写在这里，绝不反向改动 D:\code\stock。
- Cargo workspace（resolver="2"）：easyquotation（数据层）· pyeasyquotation（PyO3 桥，drop-in 替换 Python 版）· stock-core（业务层）· stock-app（GUI + CLI，唯一 [[bin]]）。

## 工具链与命令（Windows；cargo 不在 PATH，2026-12-11 实测 %USERPROFILE%\.cargo\bin 不存在——构建/验证以 CI 为门禁，本地需先装 Rust）
- cargo fmt --all -- --check
- cargo test -p <crate>（stock-core 支持 --test stage4_signals 等；stock-app 全量单测零回退）
- cargo build --workspace / cargo build -p stock-app --release
- cargo run -p stock-app -- --once | --stats | --quant-scan（CLI 全集见 stock-app/src/main.rs 顶部注释）
- pyeasyquotation 桥：powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1；静态门禁 python scripts/check_contract.py；联网对拍 D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py
- Known commands: see docs/M1_ACCEPTANCE.md（验收清单）与 docs/pyo3-bridge.md（桥说明）

## 进入 crate 时
- 先读该 crate 的嵌套 AGENTS.md（若已生成）；没有则以本文件 + crate 源码注释 + docs/ 为准，不凭旧印象猜命令。

## 文档导航（docs/，权威在前）
- 端点契约（Rust 移植与对拍验收依据）：docs/endpoint-contract.md
- UI 暂行统一标准 v3（Win11 Fluent）：docs/UI_STYLE_SPEC.md
- Slint 迁移方案B 决策与计划：docs/SLINT_MIGRATION_PLAN.md
- 设置窗最终 IA（用户指定）：docs/SETTINGS_IA_PROPOSAL.md §0
- 整体架构评审：docs/ARCHITECTURE_REVIEW.md · 阶段5后代裁决：docs/DECISIONS_2026-11-11.md
- 版本策略：docs/VERSIONING.md · M1 验收：docs/M1_ACCEPTANCE.md · PyO3 桥：docs/pyo3-bridge.md
- GLASS_UI / UI_ARCHITECTURE / UI_REDESIGN_PROPOSAL 为历史设计稿（已被 v3 取代，仅参考）

## stock-app 本地规则（已验证，勿违反）
- UI 一律按 docs/UI_STYLE_SPEC.md（Win11 Fluent v3：侧栏图标导航、分区+行条、每行副文、8px 圆角、Segoe UI Variable/微软雅黑；accent #4CC2FF 仅浅语义、禁大面积蓝底块；行情红绿只用于数字）。
- 渲染栈方案B 已拍板 → 整体迁移 Slint（docs/SLINT_MIGRATION_PLAN.md）；迁移完成前 egui 只修 bug、不加新 UI 功能。
- 设置窗按 docs/SETTINGS_IA_PROPOSAL.md §0 五页固定顺序（自选股→常规→外观→提醒→关于），自动保存立即生效；未接线配置位不上 UI。
- 部署（用户要求每次修改都自动执行）：cargo build -p stock-app --release → 结束 D:\软件\stock-app\stock-app.exe 进程 → 复制 target/release/stock-app.exe 到 D:\软件\stock-app\ 并启动。
- 改 .rs 后（尤其经 ops_edit_file）LastWriteTime 可能不变，cargo 会误判「无改动」跳过重编译：改完先 touch 源文件或核对 exe 时间戳再 build。
- 构建版本号规则（用户 2026-12-15 要求）：`stock-app/build.rs` 每次真正重编译都会递增构建号并生成 `0.1.0+buildN.时间戳`（cargo 输出里的 `stock-app 编译版本 …`、`--help`、`trace.log` 三处可见）。每次编译后必须把版本号告诉用户，并核对部署 exe 的时间戳/版本，禁止让用户拿旧测试程序复现。
- 数据层/业务层改动需与 Python 真源对拍（scripts/parity*.py，用 D:\code\stock\.venv 的 python），契约以 docs/endpoint-contract.md 为准。
