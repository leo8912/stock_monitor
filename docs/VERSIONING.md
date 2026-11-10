# 语义化版本策略（VERSIONING）

适用范围：`easyquotation-rs` 的 4 个 workspace member —— `easyquotation`、
`stock-core`、`stock-app`、`pyeasyquotation`。版本策略遵循
[Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)。

## 1. 现状（本轮实读）

| 项 | 实读值 |
|---|---|
| 4 份 `Cargo.toml` 的 `version` | 全部 `0.1.0` |
| `git tag` | 无 |
| crates.io 发布 | **未发布 / 未上线** |
| `git remote -v` | 空（仓库没有 remote） |
| `repository` / `homepage` | 4 份 `Cargo.toml` 均未填，且本轮不编造 |
| `Cargo.lock` | 本轮零改动 |
| `cargo metadata` | 4 个 workspace member，零新增第三方 crate |

> **`0.1.0` 在这里只是 `Cargo.toml` 里的当前版本号，不代表曾经发布过。**
> `CHANGELOG.md` 的 `[0.1.0]` 段汇总的是阶段 0~4 已实跑验收的本地交付事实，
> 不含发布日期。

## 2. 4 crate 版本一致性约定

1. **同步 bump**：4 个 crate 是一起交付、一起验收的整体，`stock-core` / `stock-app` /
   `pyeasyquotation` 通过 `path` 依赖引用 `easyquotation`。发布时 4 份
   `Cargo.toml` 的 `version` 必须**同时**改为同一个值，禁止只改其中一个。
2. **单一真源是 `Cargo.toml`**：版本号以 4 份 `Cargo.toml` 的 `[package].version`
   为准；`CHANGELOG.md`、`docs/VERSIONING.md`、契约文档与 CI 只做引用与说明，
   不另存一份「版本号」。
3. **一致性可机检**：`scripts/check_publish_ready.py` 会解析 4 份 `Cargo.toml` 并
   断言 4 个 `version` 完全相同；不一致即 `[FAIL]` 并 `exit 1`，不降级为 `[WARN]`。
4. **`Cargo.lock`**：bump 后由 cargo 自动更新；本轮**不触发**任何会改动
   `Cargo.lock` 的动作。

## 3. `0.1.x` 递增规则

SemVer 在 `0.y.z` 阶段不承诺 API 稳定，仍按下列约定执行：

| 变更性质 | 版本动作 | 示例（仅示意，不代表已发生） |
|---|---|---|
| 只修缺陷、不改任何公开签名 / 字段语义 / 产物格式 | `0.1.0 → 0.1.1`（patch + 1） | 修一个解析边界 bug |
| 新增向后兼容的公开 API / 能力 | `0.1.x → 0.2.0`（minor + 1，patch 归零） | 阶段式新增一个数据源 |
| 公开 API 破坏性变更、字段语义 / 单位 / 键名变化、产物格式变化 | `0.y.z → 0.(y+1).0` | 改动 `Quote` 字段类型 |
| 首个稳定版 | `1.0.0`（需单独评审，不在本策略内自动触发） | — |

补充约定：

- **patch 只做修复**：`0.1.x` 的 patch 位不得夹带新能力或行为变化，否则会污染
  阶段 0~4 已验收的对拍基准。
- **4 crate 同号**：一次 bump 同时改 4 份 `Cargo.toml`，不存在
  「`easyquotation` 升到 `0.1.1`、`stock-core` 留在 `0.1.0`」的状态。
- **契约与 golden 同步**：任何会改变 `docs/endpoint-contract.md` 键名 / 语义、
  `py_keys.txt`、阶段 3 / 4 golden 与 parity 基准的变更，都不是 patch，且必须
  先更新契约与对拍证据，再考虑版本动作。
- **不写发布日期**：`CHANGELOG.md` 只在真正发布时补日期；本轮不写。

## 4. `env!("CARGO_PKG_VERSION")` 的影响（Q12）

`pyeasyquotation/src/lib.rs:558` 有：

```rust
m.add("__version__", env!("CARGO_PKG_VERSION"))?;
```

这意味着 **`Cargo.toml` 的 `version` 不是纯元数据，而是运行时可观测值**：

1. `pyeasyquotation.__version__` 直接由编译期的 `CARGO_PKG_VERSION` 注入；
   改版本号会改变 Python 侧可见的字符串，进而影响阶段 0~4 已验收的行为
   （`scripts/verify_bridge.py` 的类型 / 签名 / 数值比对链路与相关 golden 基准）。
2. Python 侧的版本比较走 `packaging.version`（PEP 440），与 SemVer 不是同一套
   点分语义；阶段 5 的自动更新相关逻辑对版本字符串有解析 / 比较行为。
   bump 前必须复核这些位置对 `0.1.x` 字符串的假设。
3. 因此本轮（阶段 5 发布就绪子集）**明确不改版本号、不 bump**：4 份
   `Cargo.toml` 的 `version = "0.1.0"` 全部保持不变。版本 bump 属于发布时动作，
   需与 `CHANGELOG.md` 补日期、tag、registry 发布一并规划。
4. 任何未来的 bump 都必须重新跑一次完整门禁（`cargo fmt --all -- --check`、
   `cargo test --workspace --exclude pyeasyquotation`、`check_contract.py`、
   三套 parity、Python 侧 `pytest`），确认 `__version__` 变化没有破坏既有对拍。

## 5. 发布前待用户补齐清单（`[BLOCKED-BY-USER]`）

本轮**只交付文档 / 元数据 / 离线静态检查**，下列项均未做，也不应由本轮代做：

| # | 待补齐项 | 当前实读 / 说明 |
|---|---|---|
| 1 | `git remote` | `git remote -v` 为空；`git push` / tag / GitHub Release 不可能执行。需用户先 `git remote add` 并配置账号权限 |
| 2 | `repository` / `homepage` | 4 份 `Cargo.toml` 均未填；等 remote 确定后再按真实 URL 补，不编造 |
| 3 | crates.io token | 需用户自备 `CARGO_REGISTRY_TOKEN`，先 `cargo publish --dry-run` 再真发布 |
| 4 | **4 处 `path` 依赖无 `version`** | `stock-core/Cargo.toml:10`（`easyquotation`）、`stock-app/Cargo.toml:13-14`（`easyquotation` / `stock-core`）、`pyeasyquotation/Cargo.toml:13`（`easyquotation`）。`cargo package` / `cargo publish` 要求 path 依赖同时声明 `version`，这是发布 `stock-core` / `stock-app` / `pyeasyquotation` 的**前置条件**；`easyquotation` 自身无 path 依赖，可独立 dry-run。按主理人裁决本轮**不修** |
| 5 | 发布顺序 | 若真发布，需先发 `easyquotation`，再按依赖顺序发其余 3 个 crate；每个都要先补齐 `version` 并重新 `cargo package --list` 核对产物清单 |
| 6 | `CHANGELOG.md` 发布日期 | 真正发布时再补；本轮不写 |
| 7 | tag / CI 发布流水线 | 本轮不建 tag、不配 CI 发布 job |
| 8 | 其余 3 个 crate 的 `keywords` / `categories` | 本轮**未补**（`easyquotation` 原有值保留）。原因是保持 4 处 path 依赖行号稳定：在 `[package]` 里加行会让 `stock-core/Cargo.toml:10`、`stock-app/Cargo.toml:13-14`、`pyeasyquotation/Cargo.toml:13` 全部偏移，与 PRD §2.5 / Q11 / Q12 / R12、`scripts/check_publish_ready.py` 输出和 `DESIGN_STAGE5.md` 引用失配。按主理人裁决保持净增 0 行方案；**待用户确定发布日期后再补，并同步更新所有引用行号** |

`scripts/check_publish_ready.py`（纯静态、零网络、零凭据、仅标准库）会**如实列出**
第 4 项的 4 处阻塞点，标记为 `[BLOCKED-BY-USER]` 而**不是 `[FAIL]`**，
不计入失败数、不影响 `exit 0`；但脚本自身的字段 / 文件 / `.gitattributes` 断言
失败时一律 `exit 1`，**不降级为 `[WARN]`**。

## 6. 本轮边界（明确声明）

- **不改版本号、不 bump、不 tag、不 publish**；不执行 `git add` / `commit` /
  `push`，不执行 `cargo publish`。
- 4 份 `Cargo.toml` 只增补 `[package]` 允许的元数据字段
  （`readme`；`easyquotation` 另订正 `documentation`）；`name` / `version` /
  `edition` / `license` / 依赖段 / `[[bin]]` / `[lib]` 一律未动。
- `Cargo.lock` 零改动、`cargo metadata` 仍为 4 member、零新增第三方 crate。
- `docs/endpoint-contract.md` **一个字节都不改**，并由 `.gitattributes` 固化 LF；
  本轮复核其 `CRLF=0 / 裸 CR=0`。
