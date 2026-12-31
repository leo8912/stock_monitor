# 搭建 · 编译 · 测试指南

> 适用仓库：`D:\code\easyquotation-rs`（Cargo workspace，resolver = "2"）。基线：2026-12-22 本机实测（build158）+ `.github/workflows/ci.yml` + `scripts/` 现状。
> 验收清单、部署步骤与已知限制以 [`DESKTOP_ACCEPTANCE.md`](DESKTOP_ACCEPTANCE.md) 为准；本文只讲环境与命令。

## 0. 本机工具链（2026-12-22）

| 组件 | 现状 | 用途 / 影响 |
|---|---|---|
| Rust | `%USERPROFILE%\.cargo\bin\cargo.exe` 1.100.1（rustc 1.100.1）；不在默认 PATH，可直接写全路径 | 所有 cargo 命令 |
| MSVC BuildTools | 已装，链接器可用 | Windows 链接必需 |
| Windows SDK | `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe` | GPUI release 构建需要 `GPUI_FXC_PATH` 指向它（当前 shell 未设，要临时设） |
| 系统 Python | `python` 为 3.15.3 | 只跑标准库门禁脚本（需 3.11+） |
| 对拍 Python | `D:\code\stock\.venv\Scripts\python.exe`，3.13.17，可启动（仅核对版本，本轮未重跑 parity） | parity / verify_bridge |
| CI | `.github/workflows/ci.yml` 是唯一 workflow（push main/master + pull_request） | 本地没跑完时以 CI 为准 |

## 1. 搭建

### 1.1 Rust 与原生依赖

```powershell
# 已装则跳过。rustup-init 从 https://win.rustup.rs/x86_64 获取
rustup-init.exe -y --default-toolchain stable
rustup component add clippy rustfmt
cargo --version
```

Windows 链接需要 MSVC BuildTools（`winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`）；GPUI 还需要 Windows SDK（含 `fxc.exe`）。
仓库 `rust-toolchain.toml` 固定 stable，CI 用 dtolnay/rust-toolchain@stable + clippy/rustfmt。
镜像（可选）：`RUSTUP_DIST_SERVER=https://mirrors.ustc.edu.cn/rust-static`，cargo 源可用 rsproxy。

### 1.2 Python 对拍环境

`D:\code\stock\.venv` 的 python 3.13.17 现在可以启动（2026-12-22 核对）。若以后 venv 损坏：

```powershell
py -3.13 -m venv D:\code\stock\.venv
D:\code\stock\.venv\Scripts\python.exe -m pip install -r D:\code\stock\requirements.txt
D:\code\stock\.venv\Scripts\python.exe -c "import easyquotation; print('venv OK')"
```

`scripts/build_bridge.ps1` 默认用这个 venv，可用 `-Python <路径>` 覆盖。该脚本必须保持 ASCII-only（Windows PowerShell 5.1 按 ANSI 读无 BOM 的 .ps1）。

### 1.3 静态门禁脚本

`scripts/check_contract.py`、`scripts/check_publish_ready.py`、`scripts/check_desktop_settings.py` 均为纯标准库、零网络，系统 `python` 即可。`out/sync_ui_spec.py --check` 只校验网页设计稿，不覆盖 GPUI 实现。

## 2. 编译

所有 cargo 命令在仓库根 `D:\code\easyquotation-rs` 执行。

### 2.1 通用纪律（Windows 已验证）

- 改 `.rs` 后（尤其经 ops_edit_file）文件修改时间可能不变，cargo 会误判「无改动」跳过重编译。改完先 touch 或核对产物时间戳：
  `(Get-Item stock-app\src\main.rs).LastWriteTime = Get-Date`
- 每次真正重编译 `build.rs` 会递增 `target\stock-app-build-counter.txt`，读取 `Cargo.toml` 的语义版本并产出 `1.1.0+buildN.YYYYMMDD-HHMMSS`。交付时报告这个版本号，并核对部署后的 exe 与 `trace.log`。语义版本升级与运行标签规则见 [`VERSIONING.md`](VERSIONING.md)。

### 2.2 格式与构建

```powershell
cargo fmt --all -- --check
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo build --workspace                  # debug
cargo build -p stock-app --release       # 部署用；手动构建前设 GPUI_FXC_PATH
```

- 部署：结束 `D:\软件\stock-app\stock-app.exe` → 备份旧 exe → 复制 `target\release\stock-app.exe` → 启动 → 核对新 build 号。详见 `DESKTOP_ACCEPTANCE.md` §3。
- 仅改文档 / 注释 / CHANGELOG 不需要构建与部署。

### 2.3 自动打包（本机 Windows）

```powershell
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1
```

- 默认顺序：fmt / clippy / 全量离线单测 / 静态门禁 → `cargo build -p stock-app --release` → 校验 exe 版本与哈希 → 生成 `dist/stock-app-<完整运行版本>/` 与同名 `.zip` → 解压重算校验。脚本自动定位 Windows SDK `fxc.exe`，已有 `GPUI_FXC_PATH` 时优先使用。
- 包内只有 `stock-app.exe`、`README.txt`、`version.json`、`SHA256SUMS.txt`（zip 另有一个 `.zip.sha256`）。不含用户数据、测试库或 trace，也不自动停止/替换正在运行的 `D:\软件\stock-app\` 程序。
- `-SkipChecks` / `-SkipBuild` 只用于复用已通过验证的构建，不用于正式交付。打包校验通过后仍需按 §2.2 部署并核对 `--help` 与 `trace.log`。
- 新语义版本先改四份 `Cargo.toml`（见 `VERSIONING.md`），构建标签由 `build.rs` 自动生成，不要手写。

### 2.4 分 crate 与桥

```powershell
cargo build -p stock-core
cargo build -p easyquotation
powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1   # 产物 python\pyeasyquotation.pyd
```

桥的静态契约用 `python scripts/check_contract.py`；联网对拍用 venv 的 `python.exe scripts/verify_bridge.py`（加 `--gate` 为门禁模式）。

## 3. 测试与静态门禁

### 3.1 Rust（本地）

```powershell
cargo test -p stock-app                                  # 2026-12-22 build158 代码：137 通过 / 0 失败
cargo test -p stock-core                                  # 业务层 + stage3/4/5
cargo test --workspace --exclude pyeasyquotation          # 2026-12-22 build158：484 通过 / 0 失败 / 8 忽略（联网冒烟）
cargo clippy --workspace --all-targets -- -D warnings     # 本地没装桥依赖时加 --exclude pyeasyquotation
cargo doc --workspace --no-deps                           # RUSTDOCFLAGS=-D warnings
```

pyeasyquotation 在 Windows 下是 cdylib，跑 test harness 会 LNK2019，因此单测排除它、单独 build 验证；CI 不做 `--exclude`，其 clippy 依赖桥的环境。

### 3.2 Python 静态门禁

```powershell
python scripts\check_contract.py                # 桥键名契约
python scripts\check_desktop_settings.py         # 扫描 settings_gpui.rs：六页、13 个已接线键与处理器
python out\sync_ui_spec.py --check               # 网页设计稿一致性
python scripts\check_publish_ready.py            # 2026-12-22 修复后：39 断言 / 0 FAIL / 6 BLOCKED-BY-USER
```

`check_publish_ready.py` 的豁免按 `(文件, 依赖名)` 匹配、行号只作展示：4 处 crate 间 path 依赖 + 2 处 GPUI 本地 fork（`gpui`、`gpui_platform`）。任何其他无 version 的 path 依赖仍判 FAIL。

### 3.3 parity 对拍（venv，务必设编码）

```powershell
$env:PYTHONIOENCODING = 'utf-8'
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage3_exports.py
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage4_signals.py
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage5_longtail.py
```

脚本默认删旧产物并用 `STAGE*_EMIT=1 cargo test -p stock-core --test stage*` 重新发射，不读旧缓存；阶段 3 需要 openpyxl。通用字段对拍可用 `scripts/parity.py` / `parity_calc.py` / `parity_db.py` 等，用法见各脚本顶部。Python 版 `D:\code\stock` 只读，绝不反向修改。

## 4. CI 门禁（`.github/workflows/ci.yml`）

| Job（runner） | 等价本地命令 |
|---|---|
| contract | `python scripts/check_contract.py` |
| ui-contract | `python scripts/check_desktop_settings.py` + `python out/sync_ui_spec.py --check` |
| publish-ready | `python scripts/check_publish_ready.py` |
| parity-stage3 / 4 / 5 | 对应 `scripts/parity_stage*_*.py`（现场重新发射） |
| test-linux | fmt、clippy workspace、`cargo test --workspace --all-targets`、`cargo doc --no-deps` |
| test（windows-latest，py 3.11/3.13） | fmt、clippy、`cargo test --workspace --exclude pyeasyquotation`、桥 build + 离线 import 冒烟；live_smoke 仅 push 且 `continue-on-error` |

CI 不构建 GPUI 的 release 桌面二进制（`GPUI_FXC_PATH` 仅本机有）；桌面界面验收必须在 Windows 上手动做。

## 5. 常见坑

1. **文件时间戳不变导致不重编译**：改 `.rs` 后 touch 或核对产物时间戳（§2.1）。
2. **GPUI release 需要 `GPUI_FXC_PATH`**：没设会找不到 `fxc.exe`。
3. **Cargo.lock 不手改**；Cargo.toml / Cargo.lock / 契约文件保持 LF（`.gitattributes` 已锁定）。
4. **只有一个 UI 栈**：Slint、egui 依赖与 `*_slint.rs` 均已删除；主窗、行情条、设置窗、波浪/对比都是 GPUI，仅 Windows。架构常量在 `gpui_dialogs.rs` / `waves_core.rs` 等文件，见 `UI_STACK.md`。
5. **设置窗是六页，不是五页**：`settings_gpui.rs` 的「历史通知」页夹在「提醒」与「关于」之间，只读展示 `indicator_lab.sqlite` 中最近记录。静态守卫检查六页、13 个开关/步进键的接线与处理器；改页面后还要实际打开设置窗核验布局。
6. **旧 `out/` 交付脚本已归档**：`preview_ui.bat`、旧发布/回滚脚本、`out/dist`、`out/releases` 与 `verify_window_behavior.py` 已移到 `_archive/2026-12-22-legacy-out/`，不再属于现行流程；不要照归档说明验收。
7. **pyeasyquotation 不在 workspace 单测里**：要单独 build + verify_bridge。
8. **parity 前设 `PYTHONIOENCODING=utf-8`**；脚本不读旧缓存；venv 坏了先重建。
9. **Python 真源只读**：`D:\code\stock` 只维护、不反向改；新功能只写本仓库。

## 6. 快速自检

```powershell
cargo --version
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --exclude pyeasyquotation -- -D warnings
cargo test --workspace --exclude pyeasyquotation
python scripts\check_contract.py
python scripts\check_desktop_settings.py
python out\sync_ui_spec.py --check
python scripts\check_publish_ready.py
# 完整本机打包（包含以上门禁）：
powershell -ExecutionPolicy Bypass -File scripts\package_desktop.ps1
# 以下需要 venv 与联网：
$env:PYTHONIOENCODING='utf-8'
D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py --gate
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage4_signals.py
```