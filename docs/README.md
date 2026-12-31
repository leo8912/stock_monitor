# 文档索引

> 基线：2026-12-22。先看本页，再按任务读对应文档；标「历史」的只作记录，不作现行依据。

## 现行文档

| 文档 | 回答什么问题 | 什么时候读 |
|---|---|---|
| [`../README.md`](../README.md) | 项目是什么、怎么跑、用户可见行为 | 第一次接触仓库 |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | 四个 crate 怎么分层、Windows 运行态有哪些线程/进程、有哪些架构债与演进顺序 | 做架构判断、排重构优先级 |
| [`UI_STACK.md`](UI_STACK.md) | 现在到底用 GPUI 还是 Slint、各窗口在哪个文件、为什么迁移过三次 | 改界面前 |
| [`DESKTOP_ACCEPTANCE.md`](DESKTOP_ACCEPTANCE.md) | 构建门禁、版本号、部署流程、各窗口验收清单、已知限制 | 每次改完代码要验收时 |
| [`UI_STYLE_SPEC.md`](UI_STYLE_SPEC.md) | Win11 Fluent v3 视觉规范（侧栏、行条、圆角、强调色、字体） | 改样式或评审界面 |
| [`SETTINGS_IA_PROPOSAL.md`](SETTINGS_IA_PROPOSAL.md) | 设置窗的页面顺序与每页内容（§0 为最终 IA） | 改设置窗 |
| [`endpoint-contract.md`](endpoint-contract.md) | 数据口径、导出格式、与 Python 版的逐值语义（数据层权威） | 改 easyquotation / stock-core 的业务语义 |
| [`DECISIONS_2026-11-11.md`](DECISIONS_2026-11-11.md) | 2026-11-11 阶段 5 后代裁决与未接线配置位的权威依据 | 查某个配置位/行为为何如此 |
| [`VERSIONING.md`](VERSIONING.md) | 版本号、构建号、发布前待补事项 | 发版、改版本 |
| [`BUILD_AND_TEST_GUIDE.md`](BUILD_AND_TEST_GUIDE.md) | 本机工具链、构建/测试命令、CI 说明 | 环境或命令不熟时 |
| [`pyo3-bridge.md`](pyo3-bridge.md) | pyeasyquotation 桥怎么构建、怎么对拍 | 改桥 |
| [`AI_ASSIST.md`](AI_ASSIST.md) | 封单提醒与指标/波浪页面的 AI 解读怎么触发、传什么数据、用什么配置、怎么自测 | 改 AI 解读或排查其不弹通知 / 不出解读时 |

根目录另有 [`../AGENTS.md`](../AGENTS.md)（协作约定与硬规则）、[`../CHANGELOG.md`](../CHANGELOG.md)（每次改动的原因/验证/回滚）。

## 历史归档（只读，不作现行依据）

| 位置 | 内容 | 为什么归档 |
|---|---|---|
| [`_archive/2026-12-22-pre-gpui-docs/`](../_archive/2026-12-22-pre-gpui-docs/README.md) | `ARCHITECTURE_REVIEW.md`（egui 时代评审）、`SLINT_MIGRATION_PLAN.md`（Slint 方案 B）、`M1_ACCEPTANCE.md`、`M4_ACCEPTANCE.md` | 2026-12-18 起 Windows 已切 GPUI，这些文档描述的渲染器、接口与验收证据均过期；由 `ARCHITECTURE.md` / `UI_STACK.md` / `DESKTOP_ACCEPTANCE.md` 取代 |
| [`_archive/2026-12-16-historical-ui-docs/`](../_archive/2026-12-16-historical-ui-docs/) | GLASS_UI、UI_ARCHITECTURE、UI_REDESIGN_PROPOSAL 等 | 已被 `UI_STYLE_SPEC.md` v3 取代 |
| `_archive/2026-12-11-*` | 更早的诊断记录与 M2 材料 | 过程资料 |

## 约定

- 活文档用任务命名（架构 / 栈 / 验收），不再用 M1/M2 里程碑名；每篇开头写事实基线日期。
- 事实以代码与最近一次实测为准；文档与代码不一致时，先在 CHANGELOG 记下偏差，再决定改文档还是改代码。
- `docs/stock-app-screenshot.png` 是 2026-10-29 的 egui 时期截图，已过时，不要拿它代表当前界面（见 `ARCHITECTURE.md` §8）。
