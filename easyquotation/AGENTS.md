# AGENTS.md — easyquotation（数据层）

## 模块目的
- Rust 移植 Python 版 easyquotation 数据层：sina/tencent/hkquote/daykline/jsl/boc + 东财暗盘明盘、K线扩展源；公开 API use_source/Quotation trait/model；键名契约与 Python 版逐字段对齐。

## 命令
- cargo test -p easyquotation（parsing 离线单测；live_smoke 需联网，实机跑）
- 与 Python 真源对拍：scripts/parity.py · parity_calc.py（用 D:\code\stock\.venv 的 python）
- Known commands: see docs/endpoint-contract.md（端点契约，权威）

## 本地规则（已验证，勿违反）
- 键名/单位/类型与 Python 版一致，含历史包袱：sina turnover=成交量(手,int)、volume=成交额(元,float)；tencent 中文键名、datetime 为 datetime 对象；hkquote 驼峰键、忽略 prefix。
- Python 真源只读，绝不反向改动 D:\code\stock；新数据源先在 Python 版核对端点契约再移植。
- live_smoke 是实机冒烟，不进 CI 全量门禁。

## 文档
- docs/endpoint-contract.md · docs/pyo3-bridge.md（下游桥如何消费本层）
