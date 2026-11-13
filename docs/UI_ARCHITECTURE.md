# stock-app 设置界面：设计方向与可维护架构

> 2026-11-12 · 第十三轮四区卡片版被实机否决、第十四轮「交易终端 · 单色仪表」
> 已交付但**尚未实机验收**。本文回答两个问题：**什么算好设计**，以及
> **怎么组织代码，让以后改 UI 不用再返工三版**。
> 本轮落地的工具链零重编、零新增依赖、零运行时文件依赖。
>
> **2026-11-12 第十六轮更新**：`settings.spec.js` 升级到 **schema 2**
> （按任务重排 3 页 / 9 字段 / 双主题），守卫扩到 **G1~G6**，
> 新增 `ui/glass.css` 苹果玻璃主题。
>
> **2026-11-12 第十七轮更新**：**schema 3** —— 自选股页把两个输入框合并为
> 单一查询入口，候选行式展示、列表带名称 / 市场 / 撤销 / 排序；交互契约写进
> `watchlist_ux`，`app.rs::settings_watchlist_page` 是其 Rust 实现。
> 本文 §3 的分层结论与 §5 迁移步骤仍有效；§4 的数字已同步到第十七轮。
> 玻璃风能力边界见 `docs/GLASS_UI.md`，整体架构评审见
> `docs/ARCHITECTURE_REVIEW.md`。
>
> **2026-11-13 第十八轮更新（当前）**：验证闭环打通后，schema 3 已**完整落地到
> Rust 渲染器**——页签按真源改为「行情条（默认）/ 自选股 / 外观」，
> `SettingsTab::Appearance` 取代旧「量化预警」页，量化 / 导出 / 推送参数不再有
> 界面开关；玻璃拟态配色、DWM 深色标题栏、滚动条 / 输入框样式同步实现，
> 并修掉实机截图才暴露的按钮竖排、列表横切、预览被裁三处问题。
> 因此本文 §5「本轮故意没做第 1~6 步」与「前置条件：必须由用户手工双击」
> 均为**第十六轮历史快照，现已失效**：门禁、截图、发布归档均已由工具链自跑，
> 当前状态以 `CURRENT_STATUS.md` 为准。

---

## 1. 先诊断：为什么改了三版还是不满意

| 轮次 | 做法 | 问题 |
|---|---|---|
| 11 | 一行页签 + 满屏裸控件 + `available_height()-200` 猜高度 | 上半屏挤、下半屏 190px 空白 |
| 13 | 四个 `egui::Panel` + 卡片 + 4 组彩色徽章 + 大段说明 | 四色无主色、三层描边、说明多于控件、8 滑块 + 4 个点了没反应的按钮 |
| 14 | 中性灰阶 + 唯一琥珀、行式表单、实时预览、折叠假功能 | 方向对了，但**仍无预览闭环**，改一次要「改 Rust → 编译 → 双击 → 截图 → 反馈」 |

共同根因不是配色，是**三件事混在一份 1600 行的 `app.rs` 里**：

1. **数据**（有哪些配置位、叫什么、取值范围、是否真的生效）
2. **版式**（标签宽 96px、行高 24px、15 个 `Color32` 常量）
3. **编排**（哪个页签、哪块折叠、哪个控件联动预览）

于是加一个配置项要动 3~4 处、编译一次、肉眼看一次；而「这个开关到底生效吗」
只能靠读代码，UI 和设计稿必然漂移。egui 是立即模式、没有设计器、没有热重载，
这个成本被进一步放大。

---

## 2. 什么算「好设计」（针对本产品，不是通用审美）

1. **单一强调色纪律**：中性灰阶 + 唯一琥珀 `#E8A94A`；红 / 绿只给行情数值
   （A 股涨红跌绿）。强调色只表示「当前选中 / 主操作」，不用来做装饰。
2. **密度分层**：31 个配置位里日常真正会动的只有 6 个左右。高频项常驻，
   `config-only` 与参数项一律进折叠区。**默认视图必须一屏放得下**。
3. **所见即所得**：任何影响任务栏的开关，旁边就是行情条预览；勾选一列，
   预览立刻变一列。这比任何文字说明都有效。
4. **状态可解释，而不是长句免责**：暗盘数据完整度、拼音库是否命中、
   当前版本、草稿是否未保存 —— 做成 4 个状态灯，不要用三行小字铺在主区。
5. **零假控件**：能力没接上就只给只读摘要，绝不摆 disabled 按钮。
   文字说明移到控件 hover，不常驻占空间。
6. **键盘可达**：Enter 保存 / Esc 取消 / Tab 焦点（egui 需手动接线）。

第 3、4、6 条是第十四轮之后**还值得做**的部分，见 §4 设计提案。

---

## 3. 推荐架构：四层 + 一个单一真源

```
ui/settings.spec.js          ← 单一真源：页签 / 分组 / 字段 / 类型 / 范围 /
        │                      默认值 / effective / 预览联动 / 布局尺寸
        │
        ├──> ui/tokens.css    ← 15 个视觉令牌 + 字阶 + 间距（与 app.rs UI_* 一一对应）
        │         │
        │         └──> ui/preview.html   ← 零编译交互式设计稿（浏览器秒级迭代）
        │                                   「当前实现 / 设计提案」可切换
        │
        └──> out/sync_ui_spec.py ──> ui/settings.spec.json  (严格 JSON)
                                          │
                                          └──> 未来 Rust 渲染器 include_str!
                                                 编译期内嵌，单 exe 零运行时文件

Rust 侧目标分层（下一步迁移，本轮**未改**）：
  ui/theme.rs      15 个 Color32 + 字阶 + 间距，唯一可改配色的地方
  ui/widgets.rs    settings_switch / chip / field / nav / section / bar_preview
                   —— 全是 (ui, &mut value) -> Response 的纯组件，不碰 &mut self
  ui/render.rs     读 spec 生成表单：match kind { bool => switch, range => slider, ... }
  ui/pages.rs      三页只做组装；watchlist 等强交互页保留手写
  app.rs           只剩状态（SettingsDraft / SettingsAction）与视口生命周期
```

**收益（这才是「方便写代码」的实质）**

| 以后要做的事 | 现在 | 架构落地后 |
|---|---|---|
| 加一个配置位 | 改 3~4 处 Rust + 编译 + 双击 | `spec` 加一行 |
| 改一个颜色 | 在 `app.rs` 里找 15 个常量 | `tokens.css` 一处（生成器同步 Rust） |
| 改标签宽 / 行高 | 逐页改 `Vec2::new(96.0, 24.0)` | `spec.layout` 一个字段 |
| 判断某开关是否真生效 | 读代码 | `effective` 字段 + 编译期守卫 G3 |
| 看效果 | 编译 → 双击 → 截图 | 刷新 `preview.html` |
| 验收实现 | 肉眼回忆设计稿 | `preview_ui.bat` 截图与 HTML 稿并排 |

**egui 特有的三个坑，架构上直接规避**

- 组件必须是**纯函数**（只拿 `&mut egui::Ui` 和值，不借 `&mut self`）。
  四个 `Panel` 闭包同时借 `self` 会编译失败；第十四轮用
  `self.settings_draft.take()` 绕开，脆弱但有效。字段表驱动后，整个表单
  只借一次 `&mut SettingsDraft`，可以从根上消掉这个技巧。
- `style_mut()` 只改**当前 Ui 的 Style 副本**，所以 `settings_apply_theme`
  必须留在设置视口入口，不能提到全局，否则会污染 309×218 主行情窗与行情条。
- `include_str!("../../ui/settings.spec.json")` 编译期内嵌，分发仍是单 exe，
  不会像拼音库那样多出一个运行时文件。

---

## 4. 本轮已落地的工具链（零重编，可立即使用）

| 文件 | 作用 |
|---|---|
| `ui/settings.spec.js` | 单一真源；严格 JSON。**第十七轮起为 schema 3**：3 页 / 8 段 / 9 字段（原 19）/ 2 行预览样例，新增 `watchlist_ux` 交互契约 |
| `ui/settings.spec.json` | 由同步脚本导出的严格 JSON，供未来 Rust `include_str!` |
| `ui/tokens.css` | 15 个「单色仪表」令牌 + 字阶 + 间距，对应 `app.rs` 的 `UI_*` 常量 |
| `ui/glass.css` | 第十六轮新增：苹果玻璃令牌层；第十七轮补自选股卡片 / 行 / 徽标样式 |
| `ui/preview.html` | 交互式设计稿：双主题切换、页签、开关 / 滑块 / 输入 / 芯片、行情条实时预览、「关于」状态灯、设计说明；**第十七轮起自选股可真实搜索 / 添加 / 撤销 / 排序** |
| `out/sync_ui_spec.bat` / `.py` | 导出 JSON + 6 条架构守卫；`--check` 供 CI 只读校验 |
| `out/preview_ui.bat` | `STOCK_APP_OPEN_SETTINGS=1` 启动 exe → 自动截设置窗与行情条到 `out/ui/` |
| `scripts/capture_window.py` | 补齐全 64 位 `argtypes`/`restype`；新增 `mode=settings/taskbar/main` |

**6 条守卫**（`sync_ui_spec.py`，失败即 `exit 1`，绝不静默修设计）：

- G1 spec 对象必须是严格 JSON（禁注释 / 尾逗号），否则 Rust 侧无法解析
- G2 `preview.html` 必须引用 `settings.spec.js` **及 `tokens` 声明的每份 CSS**，
  防止设计稿与双主题真源脱钩
- G3 **所有 `config-only` 的可编辑字段必须在折叠区内** —— 直接把第十三轮
  「8 滑块 + 4 个假按钮铺满主区」钉死为不可回归
- G4 `preview=true` 只能挂在开关 / 芯片组上，且预览样例非空
- G5 **文案纪律**：`copy_rules.banned_terms` 里的开发黑话
  （`未启用能力 / 顺延能力 / 仅配置位 / 不落盘 / 自动回滚` 等）不得出现在
  任何面向用户的字符串里；单条 hint ≤ 24 字，细节移到 hover
- G6 **主区零假控件**：非折叠区的每个可编辑控件必须 `effective=live`

第十七轮实跑等价校验：
`schema=3 / tabs=3 / sections=8 / fields=9 / live=7 / config-only=0 /
G1~G6 全部 0 违规 / spec.js 与 spec.json 语义一致`。
CI 侧新增 `ui-contract` job 跑 `sync_ui_spec.py --check`（只读，不写文件）。

**第十七轮新增的设计纪律**：自定义页（`kind=custom`）也必须有交互契约。
`watchlist_ux` 把「单入口 / 回车规则 / 候选过滤 / 反馈位置 / 撤销 / 目录未就绪」
写成数据，避免设计稿与 Rust 各实现一套；`preview.html` 的两个 section 共享
同一份 `WL` 状态，点「取消」会一起回滚。

### 设计提案（`preview.html` 右上「设计提案」开关）

不写一行 Rust 就能先看效果，定了再翻译：

1. 顶栏 4 个状态灯：版本 / 暗盘数据 / 拼音库 / 草稿未保存
2. 高频 6 项常驻，低频项归档到折叠区
3. 说明文字从常驻行改为控件 hover
4. 行情条预览上移进「任务栏行情条」区段，与开关同屏
5. 唯一琥珀主按钮 + Enter 保存 / Esc 取消

---

## 5. 迁移到 Rust 渲染器的步骤（下一次重编再做）

按风险从低到高，**每一步单独可验收**，不要一次全改：

1. **抽令牌**：把 `app.rs:43-57` 的 15 个 `UI_*` 移到 `src/ui/theme.rs`，
   `app.rs` 顶部加 `use crate::ui::theme::*`。机械搬运，零行为变化。
   *注意*：搬走后检查 `app.rs` 的 `use egui::{...}` 是否产生 unused import，
   `clippy -D warnings` 会因此失败。
2. **抽组件**：把 `settings_section/hint/nav_button/field/switch/chip/bar_preview`
   （`app.rs:996-1151`）移到 `src/ui/widgets.rs`。同样检查 import。
3. **接 spec**：`include_str!` + `serde_json` 解析（**不加新 crate**，`serde_json`
   已在依赖里），新增 `ui/render.rs` 按 `kind` 分派；先只接管 `display` 页。
4. **补齐守卫**：`#[cfg(test)]` 断言 spec 里的每个 `key` 都存在于
   `AppConfig::default()` 序列化后的键集合，防止 spec 与结构体漂移。
5. **推广到 quant 页**；`watchlist` 页因交互复杂保持手写，只消费 `spec.sections[i].title`。
6. **最后**才考虑设计提案（状态灯 / 键盘可达），因为它涉及 `app.rs` 状态与视口生命周期。

**本轮故意没做第 1~6 步**：宿主 `CreateProcess` 持续 `0xC0000005`，无法编译、
无法跑门禁、无法实机截图。大范围搬动 `app.rs` 属于「零用户可见收益、最高回归风险」
的改动，塞进一次无法验证的重编里不划算。先把设计层和验收闭环做实，
下一次重编再把渲染器改造与 P1 源码项一起验证。

---

## 6. 以后改 UI 的标准动作（SOP）

```
1. 改 ui/settings.spec.js        （加字段 / 改标签 / 改范围 / 改 effective）
2. 双击 out/sync_ui_spec.bat     （导出 JSON + 跑 G1~G6 守卫）
3. 浏览器打开 ui/preview.html    （秒级确认，切「苹果玻璃 / 单色仪表」看方向）
4. 设计定稿后，才按 §5 的步骤改 Rust；一次只推进一步
5. 双击 out/rebuild_and_commit.bat（9 步门禁；=== FAILED === 回传日志）
6. 双击 out/preview_ui.bat        （实机截图 → out/ui/settings_latest.png）
7. 与 preview.html 并排比对，确认无走样；有差异先改 spec，不直接改 Rust
8. 双击 out/release.bat           （生成 version.json + SHA256 + 归档）
```

**前置条件（第十六轮新增）**：第 5~6 步此前必须由用户手工双击，因为工具宿主的
`CreateProcess` 全线 `0xC0000005`。根因已定位为 MacType 全局注入 × `sandbox-cli`
冲突，解法见 `out/fix_process_blocker.bat` 与 `CURRENT_STATUS.md` §2。打通后
agent 可自行完成第 5~7 步，闭环从「一天一轮」变成「一次一步」。

**纪律**：设计稿与实现不一致时，先问「spec 写错还是渲染器写错」，
不要两边各改一半 —— 那正是第十四轮之前的漂移来源。
