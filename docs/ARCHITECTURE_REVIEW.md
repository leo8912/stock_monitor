# stock_rust 整体架构评审与改进方向

> 2026-11-12 · 第十六轮 · 评审范围：`easyquotation-rs` 4 crates + 交付链路。
> 立场：这是**单人维护的桌面行情终端**，不是服务端系统。所有建议以
> 「降低返工成本 / 提高可验证性」为唯一标尺，凡不服务这两个目标的
> 架构动作一律列为「不建议」。
>
> **2026-11-13 第十八轮更新（当前）**：**P0-1 验证闭环断裂已解决**。用户退出
> MacType 后 `CreateProcess` 恢复正常，工具链可自跑 fmt / clippy / 417 单测 /
> release build / CLI 冒烟 / 5 组 Python 对拍 / 实机截图 / 发布归档，
> 闭环从「一天一轮」变为「一次一步」。P0-2（交付脚本入库）与 CI UI 守卫
> 亦已落地。本文 §2 表格里 P0-1/P0-2 的状态、以及「Rust 渲染器本轮未改」
> 均为第十六轮历史快照；P1（平台层抽 crate、渲染器四层、AppConfig 分层）
> 与 P2 战略裁决**未变**，仍需拍板。

---

## 1. 现状拓扑（磁盘实读）

```
workspace (4 crates, resolver 2)
├── easyquotation      网络取数：东财/新浪/腾讯 行情、暗盘、目录
├── stock-core         纯逻辑 20+ 模块：calc/dark/store/pinyin/session/
│                      export/indicators/notify/schedule/quant/
│                      wave/wave_prediction/wave_report/updater/...
├── stock-app          eframe/egui GUI + CLI（13 个 CliAction）+ Win32 FFI
│   ├── app.rs         1700+ 行：状态 + 渲染 + 编排 + 视口生命周期
│   ├── taskbar.rs     1000+ 行：任务栏业务 + Win32 FFI 混写
│   ├── config.rs      31 个配置字段
│   └── model.rs       快照 / 名称映射 / 暗盘格式化
└── pyeasyquotation    PyO3 bridge（独立，供 Python 真源逐值对拍）

运行时：单进程 · 3 线程（UI / tokio worker / Win32 协调）· 3 个 OS 视口
        （ROOT 309×218 无边框浮窗 / 任务栏嵌入条 / 设置窗 860×620）
分发：  out/dist/stock-app.exe 单文件 14.84 MB（字体取系统 CJK，拼音库外挂）
```

**已经做对的事**（不要推翻）：依赖方向单向（app → core → easyquotation）；
纯逻辑下沉 `stock-core` 且可离线单测（410+）；Python 真源逐值对拍；
取数与渲染分离（mpsc + `AtomicU64` 下发间隔）；单 exe 分发。

---

## 2. 六个结构性问题（按严重度排序）

| # | 问题 | 证据 | 后果 |
|---|---|---|---|
| **P0-1** | **验证闭环断裂** | 宿主 `CreateProcess` → `0xC0000005`，本轮定位为 MacType 全局注入 × `sandbox-cli` 冲突 | 无法编译 / 跑门禁 / 截图，任何改动只能靠用户双击 bat 验证；这是所有返工的总根源 |
| **P0-2** | **交付资产不在版本库** | `out/` 被 `.gitignore`；`rebuild_and_commit.bat` / `release.bat` / `update.bat` 全在 `out/` | 换机即丢；CI 里没有任何一条能复现本地 9 步门禁 |
| **P1-1** | **`stock-core` 职责过载** | `lib.rs` 挂 20+ 模块，其中 `quant/wave/wave_prediction/wave_report/notify/schedule/updater` 都是「配置存在、后台未启用」 | 与 UI 里 8 个假滑块同病根：核心库背着 1:1 复刻的 dead weight，编译变慢、认知负担变重 |
| **P1-2** | **`app.rs` 是 God Object** | 状态、`SettingsDraft`、3 个视口、7 个绘制组件、4 个 Panel 全在 1700 行里；靠 `self.settings_draft.take()` 绕借用 | 改一个颜色要读全文件；egui 立即模式 + 闭包双重借用让 UI 逻辑无法单测 |
| **P1-3** | **平台层未隔离** | `taskbar.rs:632-1000` 把 FFI 声明、常量、`RectL`/`Msg`、DWM、协调线程和行情条业务写在一起 | 非 Windows 目标靠 `#[cfg(windows)]` 整块跳过；Win32 逻辑零单测；边框类 bug 只能实机撞 |
| **P1-4** | **三处口径漂移** | `AppConfig` 31 字段 / UI 只暴露 9 个 / 工作区 12 份 md ≈1.14 MB 各有快照 | 反复出现「README 说 3 页签 + 确定/取消、实际是别的」；`spec` 已建但 Rust 侧尚未 `include_str!` |

**一句话诊断**：代码质量（数据层 A / 业务层 A-）明显高于**工程闭环**（验证 D / 交付 D+）。
前十五轮几乎都在补数据和 UI，真正卡住的是「改完没法自己验证」。

---

## 3. 改进方向（按 ROI 排序）

### P0 · 先打通闭环，零重编、零风险

| 动作 | 具体做法 | 验证 |
|---|---|---|
| 解除进程阻断 | 双击 `out/fix_process_blocker.bat`（先 dry-run 看证据，再 `--apply` 备份后追加 `[UnloadDll]`，重启 MacType + WorkBuddy） | 让 agent 跑 `pwd` 与 `cargo --version`，能出输出即通 |
| 交付脚本入库 | 把 `out/*.bat` 与 `out/*.py` **复制**到 `scripts/delivery/` 并纳入 git；`out/` 只留产物（gitignore 不变） | `git status` 能看到脚本；换机 clone 后可跑 |
| CI 补齐本地门禁 | `.github/workflows/ci.yml` 增加 `contract` + 5 个 `parity_stage*.py` + `check_publish_ready.py`，与本地 9 步对齐 | 本地 `act` 或 push 后 3 个 job 全绿 |
| 状态单一入口 | 继续使用 `CURRENT_STATUS.md`；其余 md 标注「历史快照」，新结论只写一处 | 全文搜「当前状态」只命中 1 份 |

> **为什么排第一**：P0-1 不解决，P1 的每一步都要「改 → 请用户双击 → 等截图」，
> 一轮 15 秒的门禁被拉成一天。修好后我可以自己编译、跑 410 单测、截图比对，
> 玻璃主题与渲染器迁移才能按「单次一步」推进。

### P1 · 结构收敛（需重编，必须一次一步）

1. **平台层抽 crate**：新建 `stock-platform`（或先 `stock-app/src/platform/`），
   把 FFI 声明 / 常量 / `RectL` / `Msg` / `wide()` 搬进去，导出
   `strip_frame(hwnd)` / `find_bar_window()` / `push_bar_size()` 三个纯接口，
   `taskbar.rs` 只剩业务。这样可给 `compute_bar_rect` 等纯几何加离线单测，
   边框类 bug 不再只能实机撞。
   *坑*：先只搬声明与常量，确认编译通过再搬协调线程；一次搬一类。
2. **渲染器分四层**（`docs/UI_ARCHITECTURE.md` §5 已给 6 步）：
   `ui/theme.rs`（令牌）→ `ui/widgets.rs`（纯组件）→ `ui/render.rs`（读 spec
   按 `kind` 分派）→ `ui/pages.rs`（组装）。`app.rs` 只留 `AppState` 与视口生命周期。
   *坑*：搬走常量后 `use egui::{...}` 会产生 unused import，`clippy -D warnings`
   直接失败；每步都要单独过门禁。
3. **`AppConfig` 分层**：把 31 字段拆成
   `UiConfig`（真生效，约 9 个）/ `FeaturePrefs`（未启用，约 12 个）/
   `RuntimeState`（不落盘）。`serde` 用扁平 `#[serde(flatten)]` 保持
   `config.json` 向后兼容，**不删字段、不改键名**。
   然后 `#[cfg(test)]` 断言 `spec.tabs[].fields[].key` ⊆ 序列化键集合，
   把 G6 守卫从 Python 侧提升到 Rust 编译期。
4. **`stock-core` 瘦身**：把 `wave*` / `quant` / `notify` / `schedule` /
   `updater` 移到 `stock-core/src/deferred/` 并加 `#[cfg(feature = "full")]`，
   default feature 不编译。收益不是体积（这些是纯逻辑），而是
   **让「哪些能力真的在跑」在 `Cargo.toml` 里一眼可见**。
   *坑*：`parity_stage4_signals.py` 的 `CARGO_BASELINE` 对根 `Cargo.toml` /
   `Cargo.lock` 做 SHA-256 断言，改 feature 前必须同步基线，否则 stage4 直接红。

### P2 · 战略层（要你拍板，不代为决定）

| 方向 | 说明 | 代价 |
|---|---|---|
| **A · 轻量行情终端（推荐）** | 冻结 1:1 复刻，只维护「单 exe 常驻行情条 + 精简设置 + 可靠数据底座」 | 最低；与实测优势（14.84 MB / 无限流丢批 / 410 单测）一致 |
| B · 完整 Python 替代 | 补齐剩余 1,320 个 py 的能力 | 最高；速度实测仅 1.0~1.3x，瓶颈是 ~290ms 网络 RTT，收益不成比例 |
| C · 只做数据底座 | 砍掉 GUI，保留 CLI + PyO3 桥给 Python 用 | 中；放弃单 exe 优势，但可专注数据契约 |

**建议仍选 A**，理由见 `CURRENT_STATUS.md` §6。选定后，P1-4 的
`FeaturePrefs` 才能真正确定「哪些字段该留、哪些该标 deprecated」。

---

## 4. 目标架构（收敛后）

```
                    ┌──────────────────────────────┐
                    │ ui/settings.spec.json        │  单一真源（编译期内嵌）
                    │ ui/glass.css / tokens.css    │  设计令牌
                    └──────────┬───────────────────┘
                               │ include_str!
┌──────────────────────────────▼──────────────────────────────┐
│ stock-app                                                    │
│  app.rs        AppState + 视口生命周期（<300 行）            │
│  ui/           theme · widgets · render · pages              │
│  platform/     Win32 FFI（cfg(windows)，纯接口可测）         │
│  config.rs     UiConfig / FeaturePrefs / RuntimeState        │
└───────┬─────────────────────────────────┬───────────────────┘
        │ mpsc<Snapshot>                   │ trait DataSource
┌───────▼──────────┐            ┌──────────▼─────────────────┐
│ easyquotation    │            │ stock-core                  │
│ 网络 / 重试 / 限流│            │ 纯逻辑 + 410 单测 + 对拍    │
└──────────────────┘            │ deferred/ (feature=full)    │
                                └─────────────────────────────┘
        └────────────── scripts/delivery/ ──────────────┘
              门禁 / 版本 / 备份 / 回滚 / 截图（全部入库）
```

---

## 5. 明确「不建议做」

| 不要做 | 原因 |
|---|---|
| 换 WebView / Tauri / Slint 只为拿 CSS 毛玻璃 | 推翻单 exe 14.84 MB 这个唯一被实测证实的优势；FFI 重写；410 单测作废 |
| 引入 ECS / 复杂状态管理框架 | 立即模式 GUI 只需要一个 `AppState` + 纯函数 reducer，框架是净负担 |
| 加 `#[profile.release]` 优化体积 / 速度 | `CARGO_BASELINE` 断言；且瓶颈是网络 RTT，不是 CPU |
| 给 `CliAction` 新增 `--version` 变体 | 13 个变体顺序被 stage5 对拍基准锁定；版本行直接写进 `HELP_TEXT` 即可 |
| 在无法编译验证时做「抽模块 + 换主题 + 改结构」三合一重编 | 正是第十~十四轮三次返工的模式；解锁 P0-1 后按单步推进 |
| 拆微服务 / 加数据库 / 上消息队列 | 单机单人桌面程序，零收益 |

---

## 6. 风险 · 部署步骤 · 常见坑

**风险**
- `fix_process_blocker.bat --apply` 会改 `C:\Program Files\MacType\MacType.ini`
  （UTF-16LE）。脚本先备份、只追加、写后校验、失败自动还原；但仍需管理员权限。
  最快零风险验证是**只退出 MacTray 并重启 WorkBuddy** 做 A/B，不改任何文件。
- 修改 `[UnloadDll]` 只影响字体平滑，不影响行情逻辑；若字体观感变化，
  `--restore <backup>` 一键回滚。
- P1 的 `Cargo.toml` feature 改动会触发 `CARGO_BASELINE`，必须同步
  `scripts/parity_stage4_signals.py` 里的两个哈希，否则 stage4/5 全红。
- `out/` 脚本入库后，`rebuild_and_commit.bat` 里的绝对路径
  （`D:\code\easyquotation-rs`、`C:\Users\leo89\.cargo\bin`）在换机时会失效，
  应改为 `%~dp0..` 相对定位 + `where cargo`。

**部署步骤（dev，本机）**
1. 双击 `fix_process_blocker.bat`（dry-run）→ 确认诊断与 §2 P0-1 一致
2. 零文件改动 A/B：退出 MacTray → 重启 WorkBuddy → 让 agent 跑 `pwd`
3. 通过则可不动 MacType 配置（每次启动手工退出）或 `--apply` 永久修
4. agent 自行跑 `rebuild_and_commit.bat` 等价门禁 → `preview_ui.bat` 截图
5. 按 P1 顺序单次推进一步，每步单独 `fmt / clippy / test / build`

**部署步骤（prod，分发给他人）**
1. `release.bat` → `version.json` + SHA-256 + `out/releases/build-NNNN/`
2. 分发 `stock-app.exe` + `version.json` + 可选 `resources/stocks_base.db`
3. 更新用 `update.bat <new.exe> --sha256 <hex>`（校验 → 备份 → 冒烟 → 失败回滚）
4. 回滚用 `rollback.bat`；复核用 `verify_release.bat`

**常见坑**
- Windows CJK 字体取系统（`STOCK_APP_FONT` / `cjk_bold`），换机若无微软雅黑
  会显示方框；设计稿用 PingFang / SF，实机需以截图为准。
- 设置视口必须 `with_transparent(false)`：eframe 子视口会继承 ROOT 的
  `transparent=true`，否则背后窗口内容透上来（第十四轮已修，勿回退）。
- `style_mut()` 只改当前 Ui 的 Style 副本，主题改动**不能**提到全局，
  否则 309×218 主窗与行情条一起变色。
- `scripts/parity_stage4_signals.py` 的 `CARGO_BASELINE` 与 `CliAction`
  顺序是两条隐形契约，改动前先读 `docs/endpoint-contract.md`。
- 同时运行 Python 版 `stock_monitor` 会让两条行情条重叠，
  用 `STOCK_APP_TASKBAR=0` 规避。

---

## 7. 本轮落地清单

| 文件 | 类型 | 说明 |
|---|---|---|
| `out/fix_process_blocker.bat` / `.ps1` | 新增 · 零重编 | 诊断 / A/B 指引 / 备份式修复 / 一键回滚 |
| `ui/settings.spec.js` | 重写 · schema 2 | 按任务重排 3 页、去 8 个假滑块、文案规则数据化、玻璃分层声明 |
| `ui/glass.css` | 新增 | 苹果玻璃令牌层，叠在 `tokens.css` 上，一个 `<link>` 切换 |
| `ui/preview.html` | 重写 | 双主题 / 设计说明 / 关于状态灯，零编译可交互 |
| `ui/settings.spec.json` | 重生成 | 严格 JSON，6 条守卫全绿 |
| `out/sync_ui_spec.py` | 增强 | 新增 G2 双主题资源、G5 文案黑话、G6 主区零假控件 |
| `docs/GLASS_UI.md` | 新增 | 三档方案裁决 + egui 能力边界 + 落地清单 + 风险 |
| `docs/ARCHITECTURE_REVIEW.md` | 新增 | 本文 |

**Rust 渲染器本轮未改**：设计未定稿 + 验证闭环未打通时把 6 处绘制改动
塞进一次无法编译验证的重编，正是前三次返工的模式。请先看
`ui/preview.html` 拍板方向，再按 P0 → P1 推进。
