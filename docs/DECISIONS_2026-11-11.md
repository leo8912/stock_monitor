# 阶段 5 后增量：待拍板项代裁决清单

> 日期：2026-11-11
> 授权：用户明确「所有决策你都按最合适决策，不用再问我，我只需要结果」。
> 裁决人：team-lead（本轮不再向用户逐项确认）。
> 基线：代码仓 `b0d7f03`（阶段 5 已验收，工作区干净）；QA 两轮 G01~G24 各 24/24 PASS。

## 0. 裁决原则

按以下优先级排序，冲突时取高位：

1. **不破坏已验收基线**：371/0/9、stage3 73/0/0、stage4 673/0/0、stage5 parity 1864 断言 / 246 case、`Cargo.lock` 零 diff、契约第十七节纯 LF、发布清单 26 项。任何会使这些数字失真或需要「放宽断言」的改动一律否决。
2. **零副作用**：零 HTTP / 零网络业务请求 / 零凭据 / 零实发 / 零注册表写入 / 不改 Python 真源 `D:\code\stock` / 不 push / 不 publish。
3. **诚实优先**：UI 上任何未真正生效的配置位必须显式标注「仅配置位」，禁止虚报为已实现；物理上无法代为执行的实机动作如实登记，不伪造结果。
4. **可逆优先**：不可逆动作（BAT 热更新、写生产库、真发布）默认不做，只给前置条件清单。
5. **用户收益**：在以上约束内，把能离线、可逆、可验收的部分一次性做实。

---

## 1. A 组 · 产品决策

| # | 事项 | 裁决 | 理由 | 落地动作 / 状态 |
|---|---|---|---|---|
| A1 | **C14 退市真实删除**：真源只有 UPSERT、无 DELETE，旧代码永久残留 | **不接受「自动删除」语义**；A23 的 `removed` 集合只作为「退市候选清单」输出，不触发任何 DELETE | 真源无 DELETE，单方面新增删除语义会破坏 golden/parity 的「真源行为一致性」，且删除历史代码不可逆；用户未授权改真源 | 零代码改动；A23 现有实现已符合本裁决。**已裁定** |
| A2 | **Q13 / B07**：HKEX xlsx 是否让 Rust 自己二进制解码 | **否决**，维持「注入解码后行列」 | 需新增 `zip` 直接依赖 → 改 `Cargo.toml`/`Cargo.lock`，与「零新增第三方 crate / 依赖冻结」冲突，且会让已验收的 26 项打包清单与 38 断言发布检查失真 | 保持现状，B07 开关继续默认 `false`。**已裁定** |
| A3 | **设置界面是否补全 / 补哪些页** | **全量补全**：3 个页签（自选股管理 / 显示设置 / 量化预警）+ 底部系统设置行 + 确定/取消栏，并**真正接线**能安全生效的配置位 | 这是用户本轮明确「按建议补全」的主诉求；只补一半会留下「有 UI 但不生效」的假象 | **本轮实施**：设计复核见 `C:\Users\leo89\WorkBuddy\stock_rust\DESIGN_SETTINGS_UI.md`；代码见 `stock-app/src/app.rs` / `taskbar.rs` |
| A4 | **发布元数据**：`repository`/`homepage`、version bump、4 处 path 依赖补 version、LICENSE 是否进 crate 包 | **全部维持现状**：不填 URL、不 bump `0.1.0`、不补 version、不复制 LICENSE 进各 crate | 仓库无 remote、无 `CARGO_REGISTRY_TOKEN`；不编造 URL 是硬约束。补 path version 会动 `Cargo.lock`；把根 LICENSE 复制进 crate 会让 26 项打包清单变 27 项、扰动已验收基线。`license = "MIT"` 字段 4 份齐全且发布脚本第 44 行有断言，SPDX 合法、无合规缺口 | 保持现状；把「真要 publish 时再补」登记为发布前置。**已裁定** |
| A5 | **A13 真源缺陷** `.replace("v","")` 会误删 tag 中间的 v | **不改 Python 真源，Rust 保持逐字对齐**，登记为已知真源缺陷 | Python 真源全程只读；Rust 单方面修正会与 golden 中「真源行为」失配，破坏 246 case 逐字段对拍。修真源应作为真源侧的独立变更，届时同步 golden | 只登记、零代码改动。**已裁定** |

## 2. B 组 · 凭据 / 授权（全部维持默认关闭，**不执行**）

共同理由：本机仓库 `git remote` 为 0 行、`~/.cargo/credentials.toml` 不存在、无企微 webhook / 可信 IP 白名单；`gh` 虽已登录 `leo8912`（keyring 有 `repo` 权限 token），但**没有 remote 就物理上不会自动推送**。任何一项执行都会违反零外发红线。给出的是「用户将来一填凭据即可启用」的前置条件清单，不是本轮动作。

| # | 事项 | 裁决 | 启用前置条件 |
|---|---|---|---|
| B1 | 自动更新外网动作（B01~B03、B06：Release 检查 / 多镜像下载 / `sha256.txt` / HKEX xlsx） | 显式 `--*-live` 开关继续默认 `false` | 用户显式授权 + 允许程序联网；设置窗口「检查更新」按钮为 disabled 状态，点击不产生任何请求 |
| B2 | 远端发布（B09~B11、C15：`cargo publish` / `git push` / GitHub Release） | 不执行 | `git remote add <URL>` + `CARGO_REGISTRY_TOKEN` + 明确 push 授权 + A4 的 path version 决策 |
| B3 | 真实企微外发（B12 payload → C05 实发） | 不执行 | webhook + 企业可信 IP 白名单（否则 `errcode=60020`） |
| B4 | 回写 Python 生产库（C09/C12/C13：`wave_predictions` / `stocks.db` / `stock_codes.conf`） | 不执行 | 先完整备份 `D:\code\stock`，再显式授权；这是唯一会**改真源目录**的一组，且 `stock_codes.conf` 是 5610 行已跟踪文件 |

## 3. C 组 · 只能用户本人完成（**不代为执行、不伪造结果**）

| # | 事项 | 裁决 | 交付给用户的东西 |
|---|---|---|---|
| C1 | 实机 / 时间窗项：15:05 触发与跨日重置、连续一周替代使用、任务栏 z 序与 explorer 重启重嵌入、托盘 / 开机自启 / 窗口位置恢复 / 双击隐藏、波浪 PNG 与 Qt 弹窗、BAT 热更新实机（不可逆）、24h 日志清理长周期 | 不代为执行 | `VERIFY.md` §12 命令清单 + `PRD_STAGE5.md` §4.3 逐项「用户如何自行验收」；本轮设置界面中「开机启动」只落配置位并显式标注不写启动项 |
| C2 | C16 的 D1~D10 顺延（完整 xlsx 样式、BOLL/MACD/RSI 全量指标、全量 A 股 Sheet、多周期扫描、回测引擎等） | **本轮不立项** | 理由：无逐值真源基准、工作量与风险远超「补全设置界面」范围，且需要新的 golden/parity 体系；待用户给出范围与优先级后单独立项。已列入 `ROADMAP.md` 剩余项 |

## 4. 本轮实际落地范围（对照上表）

**会改动 / 新增**：

- `stock-app/src/app.rs`：设置窗口重构为 3 页签 + 底部系统行 + 确定/取消；引入 draft（草稿）语义，取消真正回滚；接线 `font_size` / `transparency` 到渲染；`font_family` 保持「仅配置位」并在 UI 显式标注。纯函数集中在 `app.rs::settings_logic`（含 `try_apply_draft` / `font_candidates`）并配 **20 个**离线单测。
- `stock-app/src/taskbar.rs`：6 个 `taskbar_*` 配置位从「仅 env」升级为「env 优先 + config 生效」，新增 `BarColumn` 列集合驱动 `visible_columns()` / `column_widths()` / `col_right_edges()` / `paint_rows()`，并加 `debug_assert_eq!` 列数防御；`enabled()` 视口生命周期语义与 HEAD 逐字一致。单测合计 **13 个**（4 个既有 + 9 个新增，含 1 列 / 4 列边界用例）。
- `stock-app/src/config.rs`：**零 diff**（字段冻结取最严格口径；纯函数与单测全部落在 `app.rs`）。`sanitize()` 既有规则、31 字段、默认值、serde 键名、H4 凭据恒 `None` 一律零改动。
- `README.md` / `stock-app/README.md`：订正「设置窗口只支持自选股 + 刷新间隔」的过期表述，并写明首次使用提示。
- `docs/DECISIONS_2026-11-11.md`（本文件）。
- `out/dist/stock-app.exe`：离线重编当前版本。

**明确不改动**：`stock-app/src/main.rs`（G24 零 diff 门禁）、`model.rs` 常量区、任何 `Cargo.toml` / `Cargo.lock`、`docs/endpoint-contract.md`、`scripts/*.py`、`out/stage5_golden/*`、`.gitattributes`、`stock-core/**`、`easyquotation/**`、Python 真源 `D:\code\stock`。

**验收口径**：既有 371 passed / 0 failed / 9 ignored 不回退，实测 **400 passed / 0 failed / 9 ignored**（+29 个离线单测：app.rs 20 + taskbar.rs 9 新增；`400 − 371 = 29`，ignored 恒 9）；stage3 73/0/0、stage4 673/0/0、stage5 parity 1864 断言 / 0 FAIL、pytest 752/3、`check_contract.py` 3 源/114 键/6 约束、`check_publish_ready.py` 38 断言/0 FAIL/4 BLOCKED 全部保持；`cargo fmt --all -- --check` 与 `CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings` 全绿；新增单测覆盖 draft apply / rollback / 非法值拒绝 / 区间收敛 / 复盘时刻校验 / 字体候选链优先级 / 任务栏 6 项列组合与 1 列·4 列边界。最终以独立 QA 报告为准。

## 5. 边界声明

- 全程零 HTTP 业务请求、零网络下载、零凭据、零实发、零注册表 / 启动项写入。
- `cargo build --offline` 与 `cargo package` 的工具层行为不计为业务联网。
- 不 push、不 publish、不建 Release；最终只做**本地 git commit**。
- 「零 HTTP」指本轮未执行网络动作，**不等于仓库没有网络代码**（阶段 0~4 既有行情层有 7 个真实 reqwest 调用点）。

---

## 6. 实现期补充裁决（2026-11-11 收口）

架构师只读复核提出 12 项差异（`DESIGN_SETTINGS_UI.md` §9），以下 7 项为 team-lead 补充裁决：

| # | 事项 | 最终裁决 |
|---|---|---|
| S1 | **字体族 (a) 真生效 vs (b) 仅配置位** | **最终采用 (b)「仅配置位」**。实现期曾出现两条方向相反的指令（先裁决 (b)，后基于「实现已安全」短暂追认 (a)），收口时按「不破坏基线 + 可逆优先」取 (b)：`install_fonts()` 保持 `b0d7f03` 的单 `cjk_bold` 注册，`row_font()` 只按 `font_size` 构造、字体族恒 `cjk_bold`，`font_family` 控件改为可编辑文本 + 橙色标注「仅记录偏好，不生效」。理由：(b) 无需重设 `FontDefinitions`、无需 `font_override` 缓存、`STOCK_APP_FONT` 既有能力零回退，且 UI 诚实标注后不构成虚报；(a) 的收益仅为「多一个可切换字体」，却引入无像素级基准的视觉风险。 |
| S2 | **`STOCK_APP_FONT` 优先级回归（主理人独立复核发现）** | 在 (b) 方案下**自动消解、无需 `font_override` 缓存**：`STOCK_APP_FONT` 仍直接决定 `cjk_bold` 的字体文件，而 `row_font()` 恒用 `cjk_bold`，与 `b0d7f03` **行为等价**。收口时把候选链抽成纯函数 `settings_logic::font_candidates(stock_app_font)`（env 值参数注入、本体零 IO）：**字体注册代码与主流程逐字一致，但候选链函数体非逐字一致**（语义等价；删 1 行旧注释、补显式类型标注、env 启动期只读一次），换来优先级成为可离线断言的事实，配 3 个单测（env 非空恒首位 / 空值回落系统字体 / 任意 `font_family` 下 `row_font` 恒 `cjk_bold`）。已独立复核：`FONT_FAMILY_SPECS` / `cjk_msyh` / `font_family_for` 均 0 命中，UI 无「字体族真生效」类虚报。QA 观察项 O2 已按「行为等价、非逐字」口径订正。 |
| S3 | **`taskbar_quote_enabled` 默认 false → 行情条默认只剩名称** | **追认实现**（向 Python 真源默认语义靠拢，`enabled()` 逐字不动，6 项无虚接线）。代价是首次双击 exe 时行情条不显示价格/涨跌幅。裁决：不改 `config.rs` 默认值、不改视口生命周期，改为**文档补偿 + UI 明确提示**——设置 → 显示设置勾选「显示行情数字（价格 / 涨跌幅 / 暗盘）」并点「确定」即可恢复。**【第九轮实机反馈后已修订：默认值改为 `true`，见 §8；本行保留为当时裁决留痕】** |
| S4 | 真源 `fib_target_coefficients` / `auto_export_excel` 在 31 字段中无对应配置位 | **确认不落地**、不新增字段、不提供控件（字段冻结 + `Some(31)` 类硬断言）。量化页用一行小字说明「斐波那契系数 / 收盘自动导出未迁移」。 |
| S5 | 31 字段分类闭合 | 单列**第④类「既有已生效、本轮不新增 UI」**：`breadth_secs` / `dark_secs`（`spawn_worker` 消费）、`pinyin_db_path`（app.rs 启动期导入）、`export_dir`（main.rs CLI 导出）。最终四分类：真生效 9 + 仅配置位 14 + 凭据禁暴露 4 + 既有已生效 4 = **31**，全覆盖。 |
| S6 | 刷新频率非法值：真源回落 5 vs Rust `sanitize()` clamp 边界 | UI 校验层**拒绝并报错、不落盘**，避免「UI 显示 5、实际存 60」；`sanitize()` 零改动。新增 `try_apply_draft()` 把「校验 + 收敛」合成单一纯函数入口，使「拒绝路径不产生待落盘 cfg」成为类型层面可断言的事实；复盘时刻非法值同样硬校验。 |
| S7 | 指令冲突与冻结记录 | 工程师曾按 (a) 实现第一版（393/0/9），收到 C-06 (b) 裁决后改回 (b)（396/0/9），又执行「自查 3」边界补强与字体候选链纯函数化后定稿（**400/0/9**），并主动上报文档口径冲突、未擅自改文档。三版均全门禁全绿。收口时**以磁盘最终代码为准**，文档由 team-lead 订正；随后 team-lead 终止实现 worker 以冻结源码，QA 以 `1711 insertions / 225 deletions` 为唯一验收基线。 |
| S8 | QA 后两处表述订正 | 独立 QA 给出 `IS_PASS: YES / 可提交`（两轮 400/0/9、0 FAIL、智能路由 NoOne）后，team-lead 按观察项 O2 / O6 收口：O2 把本文件 S2 的「逐字一致」改为「字体注册代码逐字一致、候选链函数体语义等价但非逐字」；O6 把 `app.rs` 量化页 UI 文案「留空或全非法 → 回落默认」改为「留空 → 回落默认；含任何非法 HH:MM 时『确定』红字提示且不保存」，与 `try_apply_draft()` 的 Err 路径一致，消除虚报。两处均为纯文字订正，收口后由 team-lead 复跑 fmt / clippy / workspace test / release build 与 5 个 Python 脚本，计数不变。 |

## 7. 首次使用提示（交付给用户）

1. **任务栏行情条**：`taskbar_quote_enabled` 第九轮起默认 `true`，开箱即显示名称 / 价格 / 涨跌幅；在 **设置 → 显示设置** 取消勾选「显示行情数字」可只显示名称（即时生效，无需重启）。若同时运行 Python 版 `stock_monitor`，两条行情条会贴在任务栏同一位置而重叠，可用 `STOCK_APP_TASKBAR=0` 关闭 Rust 这一条。
2. **字体族**：设置页的字体族输入框**仅记录偏好、不生效**；主窗口行文本恒用 `cjk_bold`，其字体文件由 `STOCK_APP_FONT` 环境变量指定（缺省依次尝试 `msyhbd.ttc` / `simhei.ttf` / `Deng.ttf`），重启后生效。字号滑块是即时生效的。
3. **确定 / 取消**：所有编辑先写草稿，点「确定」才落盘并下发；「取消」或右上角 ✕ 一律回滚，不写 `config.json`、不提交自选股。
4. **检查更新 / 测试推送 / 导出 Excel / 抓取全网 / 手动刷新暗盘**：均为 disabled 形态，点击不联网、不写盘、不外发。
5. **量化预警页**：8 个配置位只落盘保存；智能扫描后台线程、定时复盘、真实推送属 C16 D 项顺延，界面已显式标注，不要误认为已启用。
6. **开机启动**：只记录偏好，不写启动项 / 注册表（C04 实机项未执行）。
