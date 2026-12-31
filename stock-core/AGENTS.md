# AGENTS.md — stock-core（业务层）

## 模块目的
- 业务纯函数层：涨跌颜色/封单/大单/暗盘统计/拼音/交易日历/RefreshState；SQLite StockStore 与 Python 版逐字兼容；阶段3导出 + 阶段4量化纯函数。依赖 easyquotation 数据层。

## 命令
- cargo test -p stock-core（全量）；按阶段：cargo test -p stock-core --test stage3_artifacts / --test stage4_signals / --test stage5_hk / stage5_longtail / stage5_time_cn / stage5_updater / stage5_wave
- 与 Python 真源对拍（用 D:\code\stock\.venv 的 python）：scripts/parity.py · parity_calc.py · parity_db.py · parity_offline.py · parity_stage3_exports.py · parity_stage4_signals.py · parity_stage5_longtail.py（仅 longtail 有发射对拍路径；hk/time_cn/updater/wave 为纯单测、内联 golden 期望、无发射产物，不适用 parity 脚本）
- golden 复位（仅在 Python 真源行为裁决后）：scripts/gen_stage3_golden.py 等
- Known commands: see docs/endpoint-contract.md（端点契约）与 docs/DECISIONS_2026-11-11.md（裁决清单）

## 本地规则（已验证，勿违反）
- 数据/业务改动必须与 Python 真源对拍，契约以 docs/endpoint-contract.md 为准；Python 真源只读，绝不反向改动 D:\code\stock。
- StockStore SQLite 与 Python 版逐字兼容（表结构/键序），改存储需 parity_db.py 验。
- 未接线配置位以 docs/DECISIONS_2026-11-11.md 为权威依据，不上 UI。
- 新增纯函数必须补对应 stage* 测试 + parity golden。

## 文档
- docs/endpoint-contract.md · docs/DECISIONS_2026-11-11.md · docs/VERSIONING.md
