# AGENTS.md — pyeasyquotation（PyO3 桥）

## 模块目的
- PyO3 cdylib 桥（crate-type=["cdylib"]，无 rlib），drop-in 替换 Python 版 easyquotation；产物 python/pyeasyquotation.pyd，让 stock_monitor 改一行 import 即跑在 Rust 数据层上，可回滚。

## 命令（Windows）
- 构建：powershell -ExecutionPolicy Bypass -File scripts\build_bridge.ps1（默认 PYO3_PYTHON=D:\code\stock\.venv；cargo 在 %USERPROFILE%\.cargo\bin\cargo.exe）
- 静态门禁（CI 必跑，不联网不编译）：python scripts/check_contract.py
- 联网对拍：D:\code\stock\.venv\Scripts\python.exe scripts\verify_bridge.py；性能对比：... bench_bridge.py --rounds 3
- 契约快照过期重导：D:\code\stock\.venv\Scripts\python.exe scripts\dump_py_keys.py
- Known commands: see docs/pyo3-bridge.md（权威说明）

## 本地规则（已验证，勿违反）
- 键名契约由 scripts/dump_py_keys.py 从已装 Python 版 AST 导出（py_keys.txt）；check_contract.py 不联网门禁，verify_bridge.py 联网逐字段比对。
- 桥只支持 sina/qq/tencent/hkquote（Python 版还有 jsl/boc/daykline/timekline）；桥是单个扩展模块而非包，import easyquotation.sina 会失败。
- 在 stock_monitor 启用：PYTHONPATH=仓库\python + STOCK_QUOTATION_BACKEND=rust（入口 sys.modules 整体替换，见 stock_monitor/quotation_backend.py）；Python 真源只读。

## 文档
- docs/pyo3-bridge.md · docs/endpoint-contract.md
