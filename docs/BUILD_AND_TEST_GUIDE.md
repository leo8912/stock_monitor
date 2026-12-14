# easyquotation-rs 搭建 · 编译 · 测试落地指南

> 适用仓库：D:\code\easyquotation-rs（Cargo workspace，resolver="2"）
> 成员：easyquotation（数据层）· pyeasyquotation（PyO3 桥）· stock-core（业务层）· stock-app（GUI+CLI，唯一 [[bin]]）
> 事实基线：2026-12-11 本机实测 + .github/workflows/ci.yml + scripts/ 现状核对。本文命令均可照抄执行。

## 0. 本机现状（先认清再动手）

| 事实 | 现状 | 影响 |
|---|---|---|
| Rust/cargo | **已安装（2026-12-14 实测）**：cargo/rustc 1.100.1；MSVC BuildTools 14.44 已补装（link.exe 就绪，§1.1 前置） | 本地 cargo 命令可直接跑；fmt/clippy/test 门禁已本地全绿 |
| Python 对拍环境 | D:\code\stock\.venv 存在，但 pyvenv.cfg 指向的基解释器 C:\Users\leo89\AppData\Local\Programs\Python\Python313\python.exe **已不存在** → venv 的 python.exe 启动报 "did not find executable" | parity*.py / verify_bridge.py 目前跑不通，需先修复 venv（见 §1.3） |
| 系统 Python | PATH 的 python 为 Microsoft Store 3.15.3（无项目依赖） | 只够跑纯标准库门禁脚本（check_contract.py / check_publish_ready.py 需 3.11+） |
| CI | .github/workflows/ci.yml 是唯一 workflow（push main/master + pull_request 触发） | **构建/验证以 CI 为门禁**；本地没跑通不算过 |

## 1. 搭建

### 1.1 安装 Rust（Windows，推荐 rustup）

```bat
:: 1) 下载 rustup-init（win.rustup.rs 官方引导器）
powershell -NoProfile -Command "iwr https://win.rustup.rs/x86_64 -OutFile rustup-init.exe"

:: 2) 安装 stable 工具链（仓库 rust-toolchain.toml 已固定 channel = "stable"，保持一致）
rustup-init.exe -y --default-toolchain stable

:: 3) 补 CI 需要的组件（rustup 管理组件，不是 cargo）
rustup component add clippy rustfmt
```

**安装后验证**（新开终端，PATH 才会刷新；以下为 bat 语法，请在 cmd 里跑；PowerShell 里 `::` 注释会报解析错误，且 `where` 是 Where-Object 别名，请改用 Get-Command cargo）：

```bat
cargo --version      :: 有输出版本号即成功
rustc --version
where cargo          :: cmd 语法；PowerShell 用 Get-Command cargo
```

PATH 未刷新时可直接全路径调用：`%USERPROFILE%\.cargo\bin\cargo.exe --version`（scripts\build_bridge.ps1 内部就是这么假定 cargo 位置的）。

**前置（2026-12-14 实测补充）**：rustup 只装编译器，Windows 上编译链接还需要 MSVC 链接器 link.exe——本机未装 Visual Studio Build Tools 时 cargo build 报 `linker `link.exe` not found`。补装：

```bat
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

装完新开终端再 cargo build（winget 安装较慢，约数 GB）。

**离线 / 镜像注意**：
- rustup 默认从 static.rust-lang.org 下载工具链，国内网络慢时可换镜像：`set RUSTUP_DIST_SERVER=https://mirrors.ustc.edu.cn/rust-static`（或 rsproxy/sjtug 镜像）后再跑 rustup-init。
- cargo 拉 crates.io 依赖同理可配镜像（如 rsproxy：`set CARGO_REGISTRIES_CRATES_IO_PROTOCOL=sparse` + 配置 [source] 镜像源），装好后依赖缓存在 %USERPROFILE%\.cargo。
- 仓库 rust-toolchain.toml 固定 stable；CI 用 dtolnay/rust-toolchain@stable + clippy/rustfmt 组件，本地组件不齐会在 clippy/fmt 步骤红。

### 1.2 前置检查清单

```bat
cargo --version
python --version        :: 门禁脚本需 3.11+；对拍需 venv（见下）
```

### 1.3 Python 对拍环境（parity / verify_bridge 专用）

文档与脚本默认用 **D:\code\stock\.venv\Scripts\python.exe**（该 venv 能 import Python 版 easyquotation 真源）。

**已知坑（2026-12-11 实测）**：该 venv 的 pyvenv.cfg 指向的基解释器
C:\Users\leo89\AppData\Local\Programs\Python\Python313\python.exe 已不存在 → venv 的 python.exe 无法启动。
修复二选一：

```bat
:: a) 重装 Python 3.13 到原路径（保留 venv 直接可用）
:: b) 重建 venv（需 Python 3.13+ 在 PATH 或指定路径）
py -3.13 -m venv D:\code\stock\.venv
D:\code\stock\.venv\Scripts\python.exe -m pip install -r D:\code\stock\requirements.txt
D:\code\stock\.venv\Scripts\python.exe -c "import easyquotation; print('venv OK')"
```

验证 venv 可用后再跑 parity*.py / verify_bridge.py。build_bridge.ps1 的默认 -Python 也是该 venv，可用
`scripts\build_bridge.ps1 -Python "C:\Python313\python.exe"` 覆盖。

### 1.4 静态门禁脚本（纯标准库，系统 Python 3.11+ 即可）

- scripts\check_contract.py、scripts\check_publish_ready.py：零网络、零编译、仅标准库，PATH 的 python 直接可跑。
- out\sync_ui_spec.py --check：设计真源守卫，同源脚本在 out\sync_ui_spec.bat。

## 2. 编译

**所有 cargo 命令都在仓库根 D:\code\easyquotation-rs 执行。**

### 2.0 通用纪律（Windows 已验证）

- **改 .rs 后（尤其经 ops_edit_file）LastWriteTime 可能不变**，cargo 会误判「无改动」跳过重编译（Finished 0.5s 但产物时间戳不变）。改完先 touch 源文件再 build：

```powershell
powershell -NoProfile -Command "(Get-Item stock-app\src\main.rs).LastWriteTime = Get-Date"
```

或 build 后核对 target\release\stock-app.exe 时间戳已更新，否则部署的是旧二进制。

### 2.1 格式检查（CI 第一步）

```bat
cargo fmt --all -- --check
```

### 2.2 全量编译

```bat
cargo build --workspace                  :: debug 全量
cargo build --workspace --release        :: release 全量
cargo build -p stock-app --release       :: 只编译 GUI/CLI（部署用）
```

### 2.3 分 crate

```bat
cargo build -p stock-app                 :: 唯一 [[bin]]，GUI + CLI
cargo build -p stock-core               :: 业务层（组表/状态机/导出任务）
cargo build -p easyquotation            :: 数据层
cargo build -p pyeasyquotation --release :: PyO3 桥（Windows 下 extension-module 不链接 python3.lib）
```

pyeasyquotation 编译需指向可用解释器：`set PYO3_PYTHON=D:\code\stock\.venv\Scripts\python.exe`（build_bridge.ps1 已自动设置）。

### 2.4 CLI 冒烟（全集见 stock-app/src/main.rs 顶部注释）

```bat
cargo run -p stock-app -- --once         :: 取一次行情打印后退出
cargo run -p stock-app -- --stats        :: 暗盘 3/5 日统计
cargo run -p stock-app -- --quant-scan   :: 阶段 4 固定日线扫描（确定性 JSON）
cargo run -p stock-app -- --export-csv   :: 产物 C 暗盘全市场 CSV（utf-8-sig）
```

### 2.5 pyeasyquotation 桥构建

```bat
powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1
:: 产物：python\pyeasyquotation.pyd（target\release\pyeasyquotation.dll 改名复制）
```

- 脚本假定 cargo 在 %USERPROFILE%\.cargo\bin\cargo.exe（未装 Rust 会直接失败）。
- 脚本必须保持 ASCII-only：Windows PowerShell 5.1 把 BOM-less .ps1 按 ANSI 读，非 ASCII 字符会损坏脚本——**不要往里加中文注释**。
- 构建后验证：`D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py`。

## 3. 测试

### 3.1 Rust 单测与门禁（本地）

```bat
cargo test -p stock-app                                  :: stock-app 全量单测（基线 142 零回退）
cargo test -p stock-core                                  :: 业务层单测 + stage3/4/5 测试目标
cargo test -p stock-core --test stage3_artifacts          :: 阶段 3 产物发射（STAGE3_EMIT=1 时写产物）
cargo test -p stock-core --test stage4_signals            :: 阶段 4 信号
cargo test -p stock-core --test stage5_longtail          :: 阶段 5 长尾（246 case / 31 families）
cargo test --workspace --exclude pyeasyquotation          :: CI Windows 同款（cdylib test harness 会 LNK2019，故排除）
cargo clippy --workspace --all-targets -- -D warnings     :: clippy 零警告
cargo doc --workspace --no-deps                           :: 断链按错误（RUSTDOCFLAGS=-D warnings）
```

### 3.2 Python 静态门禁（系统 Python 3.11+，零网络）

```bat
python scripts\check_contract.py                        :: py_keys.txt ↔ 桥 set_item 字面量契约；--verbose 打印键清单
python out\sync_ui_spec.py --check                      :: spec.js / spec.json / preview.html 三者一致
python scripts\check_publish_ready.py                   :: 发布就绪（4 处 path 依赖无 version 为 BLOCKED-BY-USER，不计 FAIL）
```

### 3.3 parity 对拍（必须用 D:\code\stock\.venv 的 python；venv 前提见 §1.3）

**Windows 控制台先设**：`set PYTHONIOENCODING=utf-8`（golden 文案含 ⟷ U+27F7，GBK 控制台会崩）。

**通用对拍**（价格语义核心字段，容差默认 --tol 0.02）：

```bat
cargo run --release --example dump -- --source sina --codes 600000,000001,600519 > out\sina.jsonl
D:\code\stock\.venv\Scripts\python.exe scripts\parity.py --source sina --codes 600000,000001,600519 --rust out\sina.jsonl
```

**阶段 3（离线导出对拍，需 openpyxl）**：

```bat
python -m pip install openpyxl
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage3_exports.py --artifact-dir analysis_reports
```

Rust 产物由 `STAGE3_EMIT=1 cargo test -p stock-core --test stage3_artifacts` 用同一 fixture 发射，读 out\stage3_golden frozen golden；xlsx 不做哈希比对（openpyxl 读回比对 Sheet/单元格/格式），CSV utf-8-sig 逐字符比对。

**阶段 4（信号闭环）**：

```bat
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage4_signals.py
```

默认**强制重新发射**：先删旧产物，再 `STAGE4_EMIT=1 cargo test -p stock-core --test stage4_signals -- --nocapture`，产物写 out\stage4_rust\stage4_signals.json；**不读旧缓存**（防「自己对自己」）。浮点容差 1e-9，文本/枚举/int 零容差。`--no-emit` 是删除实验专用开关（产物缺失即致命 exit 1）。

**阶段 5（长尾）**：

```bat
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage5_longtail.py
```

同口径：`STAGE5_EMIT=1 cargo test -p stock-core --test stage5_longtail -- --nocapture`，246 case 集合严格一致 + source 标记区分（golden 必须 python_truth，Rust 产物必须 rust_emit）+ 五重防假对拍守卫；含 GBK .bin 字节快照的 SHA-256 断言（.gitattributes 已固化 out/stage5_golden/*.bin binary）。

### 3.4 桥验证（pyeasyquotation）

```bat
python scripts\check_contract.py                        :: 静态键名契约（不联网不编译）
D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py            :: 联网逐字段对拍（键名/类型/数值/签名）
D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py --gate    :: 门禁模式：核心检查不可跳过 + 最低实际验证数
D:\code\stock\.venv\Scripts\python.exe scripts\bench_bridge.py             :: 桥性能基准
```

### 3.5 发布就绪

```bat
python scripts\check_publish_ready.py                   :: Python 3.11+（标准库 tomllib）；--json 输出
```

## 4. CI 门禁（.github/workflows/ci.yml，唯一 workflow）

**触发**：push 到 main/master + pull_request。本地未跑通不算过——CI 是门禁。

| CI job（runner） | 等价本地命令 |
|---|---|
| contract（ubuntu, py3.11） | `python scripts\check_contract.py` |
| ui-contract（ubuntu, py3.11） | `python out\sync_ui_spec.py --check` |
| publish-ready（ubuntu, py3.11） | `python scripts\check_publish_ready.py` |
| parity-stage3（ubuntu, rust stable, PYTHONIOENCODING=utf-8） | `pip install openpyxl` + `python scripts\parity_stage3_exports.py` |
| parity-stage4（同上） | `python scripts\parity_stage4_signals.py` |
| parity-stage5（同上） | `python scripts\parity_stage5_longtail.py` |
| test-linux（ubuntu, clippy+rustfmt） | `cargo fmt --all -- --check`；`cargo clippy --workspace --all-targets -- -D warnings`；`cargo test --workspace --all-targets`；`cargo doc --workspace --no-deps`（RUSTDOCFLAGS=-D warnings） |
| test（windows-latest, py 3.11/3.13 matrix） | fmt；clippy；`cargo test --workspace --exclude pyeasyquotation`；`cargo build -p pyeasyquotation --release`（PYO3_PYTHON=pythonLocation）；Copy-Item dll→python\pyeasyquotation.pyd；offline import smoke（codes>5000）；push-only `cargo test --test live_smoke -- --ignored --nocapture`（continue-on-error，**非门禁**） |

- live_smoke 测试目标在 easyquotation/tests/live_smoke.rs，仅 push 触发且 continue-on-error：第三方限流不设门禁。
- pyeasyquotation 在 Windows 下为 cdylib 生成 test harness 会 LNK2019，故 CI 用 --exclude 单独做 build 检查。
- CI 的 parity job 现场重新发射 Rust 产物（cargo test 带 STAGE*_EMIT），产物不入库、不读旧缓存。

## 5. 常见坑与纪律

1. **ops_edit_file 后 mtime 不变**：cargo 误判无改动跳过重编译。改 .rs 后先 touch 源文件或核对 exe 时间戳再 build（§2.0）。
2. **Cargo.lock 由 cargo 自动更新**：不要手改；.gitattributes 已固化 Cargo.toml/Cargo.lock `text eol=lf`，提交时保持 LF（check_publish_ready 校验该契约；autocrlf 检出转 CRLF 会让 SHA-256 基线断言红）。
3. **Slint Royalty-free 义务核对**：stock-app 依赖 slint = "1.19"（Slint 为 Royalty-Free 双许可）。发布前按 docs/VERSIONING.md 与 LICENSE 核对依赖许可义务与 crate 元数据（check_publish_ready.py 的发布检查项）。
4. **Python 真源只读纪律**：D:\code\stock 是 Python 真源，只维护、不加新功能；新代码只写本仓库，**绝不反向改动 D:\code\stock**。
5. **venv 基解释器失效**：D:\code\stock\.venv 的 python.exe 依赖已不存在的 Python313 基解释器，跑不通先修 venv（§1.3）。
6. **build_bridge.ps1 保持 ASCII-only**：PowerShell 5.1 按 ANSI 读 BOM-less .ps1，加中文会损坏脚本。
7. **PYTHONIOENCODING=utf-8**：跑 parity*/verify_bridge 前必设（⟷ U+27F7 在 GBK 控制台崩）。
8. **parity 不读旧缓存**：脚本默认先删旧产物再重新发射（STAGE*_EMIT=1），防「自己对自己」；--no-emit 分支产物缺失即致命。
9. **CI 是门禁**：本地没条件全跑时，至少跑 §6 清单里最关键的 fmt/clippy/test/check_contract 四项，其余以 CI 结果为准。

## 6. 快速自检清单（按顺序执行）

```bat
cargo --version                                          :: 0. Rust 已装
cargo fmt --all -- --check                               :: 1. 格式
cargo clippy --workspace --all-targets -- -D warnings    :: 2. clippy
cargo test --workspace --exclude pyeasyquotation         :: 3. 全量单测（Windows）
cargo test -p stock-core                                 :: 4. 业务层 + stage 发射
python scripts\check_contract.py                        :: 5. 键名契约
python out\sync_ui_spec.py --check                      :: 6. UI 设计真源
python scripts\check_publish_ready.py                   :: 7. 发布就绪
set PYTHONIOENCODING=utf-8
D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py --gate   :: 8. 桥门禁（需 venv 可用）
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage3_exports.py  :: 9. 阶段 3 对拍
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage4_signals.py  :: 10. 阶段 4 对拍
D:\code\stock\.venv\Scripts\python.exe scripts\parity_stage5_longtail.py :: 11. 阶段 5 对拍
```

> 静态门禁（5–7）用系统 Python 3.11+ 即可；对拍与桥验证（8–11）必须用 D:\code\stock\.venv 的 python。
