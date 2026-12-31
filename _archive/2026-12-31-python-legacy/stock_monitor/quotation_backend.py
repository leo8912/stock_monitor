"""行情数据底座选择 —— Rust 化阶段 1 的**可回退**开关。

为什么是 ``sys.modules`` 注入，而不是改各文件的 import
-------------------------------------------------------
``stock_monitor`` 里有 5 处 ``import easyquotation``（其中 2 处在函数内延迟导入）。
逐个改成 ``try: import pyeasyquotation ... except ImportError`` 有三个问题：

1. 容易漏改，出现「部分模块用 Python 版、部分用 Rust 版」的混用，最难排查；
2. 现有 pytest 依赖 ``patch.dict(sys.modules, {"easyquotation": fake})`` 与
   ``patch("easyquotation.use")`` 的 mock 手法（见
   ``tests/test_quant_worker_concurrency.py``），改成模块顶层绑定后 mock 会失效；
3. 回退要改回 5 处代码，而不是删一个环境变量。

本模块在进程启动时把 ``sys.modules["easyquotation"]`` 整体指向 Rust 桥，
所有既有 ``import easyquotation`` 自动生效，**零业务代码改动、零测试影响**。

用法
----
::

    # 纯 Python（默认，行为与引入本模块之前完全一致）
    python -m stock_monitor.main

    # Rust 数据层（PowerShell）
    $env:PYTHONPATH = "D:\\code\\easyquotation-rs\\python"
    $env:STOCK_QUOTATION_BACKEND = "rust"
    python -m stock_monitor.main

``STOCK_QUOTATION_BACKEND`` 取值：

============  ==========================================================
``python``    默认；纯 Python 底座，不加载桥
``rust``      **严格模式**：桥不可用时直接抛错，避免「以为在验 Rust、实际跑 Python」
``auto``      **宽松模式**：桥不可用时打印告警并回退 Python
============  ==========================================================

回退：删掉环境变量（或设为 ``python``）重启即可，无需改任何代码。

已知边界（切换前必须确认）
--------------------------
* Python 版 ``easyquotation.use()`` 还支持 ``jsl`` / ``boc`` / ``daykline`` /
  ``timekline``；Rust 桥目前只支持 ``sina`` / ``qq`` / ``tencent`` / ``hkquote``。
  当前 ``stock_monitor`` 业务只用到 ``sina`` 与 ``hkquote``，故不受影响；
  若后续新增其它源，需先补桥。
* Rust 桥是单个扩展模块而非包，``import easyquotation.sina`` 这类子模块导入
  会失败。当前业务代码没有这种用法（只调用 ``easyquotation.use(...)``）。
* 必须在**任何业务模块被导入之前**调用 :func:`activate`，见 ``main.py``。
"""

from __future__ import annotations

import importlib
import logging
import os
import sys
from types import ModuleType
from typing import Final

ENV_VAR: Final = "STOCK_QUOTATION_BACKEND"

_PY_VALUES: Final = frozenset({"", "python", "py", "legacy"})
_STRICT_RUST: Final = frozenset({"rust", "rs", "pyeasyquotation"})
_SOFT_RUST: Final = frozenset({"auto", "try-rust", "tryrust"})

_log = logging.getLogger(__name__)

# 进程内只切换一次；避免重复调用时反复清理 sys.modules
_activated = False
_backend = "python"


def backend_name() -> str:
    """返回当前生效的底座名：``python`` 或 ``rust``。"""
    return _backend


def is_rust() -> bool:
    """是否已切到 Rust 数据底座。"""
    return _backend == "rust"


def reset_for_tests() -> None:
    """仅供单元测试重置「进程内只切一次」的状态；正常启动不要调用。

    注意：本函数不还原 ``sys.modules``，测试需自行清理注入的模块。
    """
    global _activated, _backend
    _activated = False
    _backend = "python"


def activate(*, force: str | None = None) -> str:
    """按环境变量选定行情数据底座；幂等，返回 ``backend_name()``。

    ``force`` 仅供测试显式指定取值，正常启动不要传。
    """
    global _activated, _backend
    if _activated:
        return _backend
    _activated = True

    want = (
        (force if force is not None else os.environ.get(ENV_VAR, "python"))
        .strip()
        .lower()
    )
    if want in _PY_VALUES:
        return _backend

    if want not in _STRICT_RUST and want not in _SOFT_RUST:
        _log.warning("未知的 %s=%r，保持 Python 数据底座", ENV_VAR, want)
        return _backend

    strict = want in _STRICT_RUST
    try:
        bridge: ModuleType = importlib.import_module("pyeasyquotation")
    except ImportError as exc:
        message = (
            f"pyeasyquotation 加载失败（{exc}）。请确认："
            "1) 已执行 easyquotation-rs/scripts/build_bridge.ps1；"
            "2) PYTHONPATH 指向 easyquotation-rs/python；"
            "3) .pyd 与当前解释器版本/位数一致。"
        )
        if strict:
            raise RuntimeError(message) from exc
        _log.warning("%s 已回退到 Python 数据底座", message)
        return _backend

    # 清掉可能已加载的 Python 版包及其子模块，保证 `import easyquotation`
    # 拿到的是桥，且不会残留 `easyquotation.sina` 之类的旧引用。
    for name in [
        mod
        for mod in sys.modules
        if mod == "easyquotation" or mod.startswith("easyquotation.")
    ]:
        del sys.modules[name]
    sys.modules["easyquotation"] = bridge

    _backend = "rust"
    _log.info(
        "行情数据底座 = pyeasyquotation v%s（Rust）",
        getattr(bridge, "__version__", "unknown"),
    )
    return _backend


__all__ = ["ENV_VAR", "activate", "backend_name", "is_rust", "reset_for_tests"]
