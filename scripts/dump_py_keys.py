# -*- coding: utf-8 -*-
"""从 Python 版 easyquotation **真源**导出各数据源返回字典的精确键名与表达式。

用途：为 PyO3 桥（pyeasyquotation）提供 drop-in 兼容的键名契约，
输出 ``<仓库根>/py_keys.txt``，供 ``scripts/check_contract.py`` 做静态门禁。

实现说明（2026-11-05 重写）：
旧版用正则匹配源码行 ``^\\s+("key"|key)=(.*),$``，要求逗号是**行尾最后一个字符**。
Python 真源里大量行带行尾注释，例如：

    "high_2": float(stock[41]),  # 意义不明
    lotSize=float(quotation[0]),                  # 每手数量

导致旧版导出结果缺失腾讯 ``high_2`` / ``low_2`` 两键、**港股整段为空**。
曾据此误判「桥的键名与契约不一致」，实际是导出脚本的缺陷。

本版改用 ``ast`` 解析 ``format_response_data`` 语法树，同时支持：
- 字典字面量 ``{"key": expr, ...}``（腾讯）
- ``dict(key=expr, ...)`` 关键字参数形式（新浪、港股）
行尾注释、缩进、引号风格都不再影响结果。

用法（需在装有 easyquotation 的 venv 中运行）：
  & D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\dump_py_keys.py
"""

from __future__ import annotations

import ast
import inspect
import io
import textwrap
from pathlib import Path

import easyquotation.hkquote as h
import easyquotation.sina as s
import easyquotation.tencent as t


def keys_and_exprs(func) -> list[tuple[str, str]]:
    """从函数语法树中提取「返回的那本行情字典」的 (键名, 值表达式)。

    一个函数里可能有多个 dict（如 ``stock_dict = dict()`` 是空壳），
    取键最多的一组即为目标字典。
    """
    source = textwrap.dedent(inspect.getsource(func))
    tree = ast.parse(source)
    candidates: list[list[tuple[str, str]]] = []

    for node in ast.walk(tree):
        if isinstance(node, ast.Dict):
            pairs = [
                (key.value, ast.unparse(value))
                for key, value in zip(node.keys, node.values)
                if isinstance(key, ast.Constant) and isinstance(key.value, str)
            ]
            if pairs:
                candidates.append(pairs)
        elif (
            isinstance(node, ast.Call)
            and isinstance(node.func, ast.Name)
            and node.func.id == "dict"
        ):
            pairs = [
                (kw.arg, ast.unparse(kw.value))
                for kw in node.keywords
                if kw.arg is not None
            ]
            if pairs:
                candidates.append(pairs)

    if not candidates:
        raise RuntimeError(f"{func.__qualname__}: 未找到任何字典，请检查上游版本")
    return max(candidates, key=len)


def main() -> None:
    """导出全部数据源契约并写入仓库根目录的 py_keys.txt。"""
    out = io.StringIO()
    out.write(
        "# 由 scripts/dump_py_keys.py 从 Python 版 easyquotation 真源（AST）导出\n"
        "# 请勿手工编辑；重新导出：python scripts/dump_py_keys.py\n"
        "# 键名逐一对齐是 pyeasyquotation drop-in 兼容的硬约束\n\n"
    )

    for label, func in (
        ("SINA", s.Sina.format_response_data),
        ("TENCENT", t.Tencent.format_response_data),
        ("HKQUOTE", h.HKQuote.format_response_data),
    ):
        pairs = keys_and_exprs(func)
        out.write(f"== {label} ==\n")
        for key, expr in pairs:
            out.write(f"{key} = {expr}\n")
        out.write(f"# 共 {len(pairs)} 个键\n\n")
        print(f"{label}: {len(pairs)} 个键")

    out.write("== 公共方法 ==\n")
    for cls in (s.Sina, t.Tencent, h.HKQuote):
        out.write(f"\n{cls.__name__}:\n")
        for name, fn in inspect.getmembers(cls, predicate=inspect.isfunction):
            if name.startswith("_"):
                continue
            out.write(f"  {name}{inspect.signature(fn)}\n")

    dest = Path(__file__).resolve().parent.parent / "py_keys.txt"
    dest.write_text(out.getvalue(), encoding="utf-8")
    print(f"written {dest}")


if __name__ == "__main__":
    main()
