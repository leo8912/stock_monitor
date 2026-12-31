# 版本号规则（VERSIONING）

适用范围：`easyquotation-rs` 的 4 个 workspace crate 与 Windows 桌面交付物。语义版本遵循 [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)。本文规则自 2026-12-22 起生效。

## 1. 两个层次：手写语义版本 + 自动构建标签

| 名称 | 形如 | 谁生成 | 用途 |
|---|---|---|---|
| 语义版本 | `0.1.0` | 人决定，写入 4 份 `Cargo.toml` 的 `[package].version` | 对外版本比较、兼容性承诺、真发布 tag |
| 桌面运行版本 | `0.1.0+build158.20261222-150507` | `stock-app/build.rs` 在编译时自动生成 | `--help`、`trace.log`、发版包与排障；确认没有拿旧程序 |

- **唯一手写真源是 `Cargo.toml`**。4 个 crate 同步同号；`easyquotation`、`stock-core`、`stock-app`、`pyeasyquotation` 不允许各自起飞。`pyeasyquotation.__version__` 直接读取 crate 的 `CARGO_PKG_VERSION`（只有语义版本，不含构建标签）。`stock-app/build.rs` 对 `env!("CARGO_PKG_VERSION")` 对应的编译期包版本概念采用运行期 `env::var("CARGO_PKG_VERSION")` 读取：改 `Cargo.toml` 版本会改变构建脚本的输入并触发重编译，生成标签的前缀随之改变，不需要改 `build.rs`。
- **自动标签不改语义版本**。`+buildN.YYYYMMDD-HHMMSS` 是 SemVer 的 build metadata，不参与版本先后比较；构建号每次 `stock-app` 真正重编译递增（计数在 `target/stock-app-build-counter.txt`），时间是 UTC+08:00。`cargo clean` 可能重置计数，时间戳仍用于区分。
- **禁止手改生成号**：不要编辑 `target` 或 `OUT_DIR` 中的版本，也不要为了改标签而改 `build.rs` 的显示格式。需要发布语义版本时改 `Cargo.toml`，下一次真正编译自动带上新前缀。纯文档改动不重编，线上运行版本可保持不变。
- **三处核对**：cargo 编译警告 `stock-app 编译版本 …`、`stock-app.exe --help` 末尾的版本行、exe 同目录 `trace.log` 的启动记录。部署后核对 exe 时间戳与版本，回复与 CHANGELOG 写全号。

## 2. 什么时候升语义版本

当前是 `0.1.0`。0.x 阶段允许继续演进；按下面的项目规则同步 4 份 `Cargo.toml` 与 `Cargo.lock`，并记到 CHANGELOG。

| 变更性质 | 版本动作 | 例子 |
|---|---|---|
| 只修缺陷，不改变兼容契约/工作流 | patch + 1 | 修一个崩溃、错位或数据解析边界 |
| 新能力、可见交互或行为变化（0.x 阶段含不兼容调整） | minor + 1，patch 归零 | 设置项新增、桌面栈更换、默认行为调整 |
| 1.0 之后的破坏性公开 API/契约变更 | major + 1，minor/patch 归零 | 删除公开 API、改字段类型/单位 |
| 首个稳定版 | 1.0.0，单独评审 | — |

- 一次逻辑变更只升一次。同一轮内多次试编译只增加 `+buildN`，不重复升语义版本。
- 不兼容的 0.x 变化至少升 minor；在 0.y 内不得以 patch 偷渡行为变化。
- **不在本轮编造发布动作**：当前无 git remote/tag，未发布 crates.io。真正发布时才补 CHANGELOG 日期、创建 `vX.Y.Z` tag、配置 registry；不要先把“已发布”写上。crates.io 的 `path` 依赖发布条件仍见 `scripts/check_publish_ready.py` 的已知阻塞报告。

## 3. 一次版本提升的清单

1. 同时把 4 份 `Cargo.toml` 的 `[package].version` 改成同一新值；运行 cargo 让 `Cargo.lock` 同步。
2. 在 `CHANGELOG.md` 的 `[Unreleased]` 写清原因、修改、文件、验证、影响、回滚；真发布时才转成带日期的版本段。
3. 跑门禁（见 `docs/BUILD_AND_TEST_GUIDE.md`）：`cargo fmt --all -- --check`、workspace clippy `-D warnings`、测试、静态契约、publish-ready；数据/业务层还要跑 Python 对拍。
4. 正式 Windows 交付走 `scripts/package_desktop.ps1`：默认先跑门禁，再重编 release，核对产物 exe 的版本与哈希，生成独立 `dist/` 包与校验清单；不读取也不包含 `D:\软件\stock-app\data` 的用户数据，不自动覆盖安装。`-SkipChecks` / `-SkipBuild` 仅用于复用已有产物，不替代正式发版门禁。
5. 部署改用新包时按 AGENTS 的流程退出旧进程、替换 `D:\软件\stock-app\stock-app.exe` 并启动；回报完整运行版本。

## 4. 桌面发版包怎么标

- 目录/压缩包用**完整桌面运行版本**（含 `+buildN.时间`）命名，包内 `version.json` 同样记录完整版本、语义版本、构建号、时间戳、exe SHA-256、文件大小与生成时间；同目录的校验文件可独立重算。
- `version.json` 是构建产物事实清单，不是第二份手写版本源；其中语义版本/构建号都来自刚构建的 exe。任何不一致都让打包失败，而不是手改清单。
- 发布标签（将来）只用语义版本 `vX.Y.Z`；`+buildN...` 留在本地包名/运行 trace，禁止拿来当 crates.io 版本或 SemVer 排序依据。

## 5. 相关文件

- 自动标签：`stock-app/build.rs` → `OUT_DIR/build_version.rs` → `stock-app/src/build_version.rs` 的 `BUILD_VERSION`。
- 部署与验收：`docs/DESKTOP_ACCEPTANCE.md`、`AGENTS.md`、`stock-app/AGENTS.md`。
- 静态发布就绪检查：`scripts/check_publish_ready.py`（只读；已知本地 GPUI fork / path 依赖阻塞按清单列出，不表示已发布）。
- 打包与校验：`scripts/package_desktop.ps1`（见 `docs/BUILD_AND_TEST_GUIDE.md`）。
