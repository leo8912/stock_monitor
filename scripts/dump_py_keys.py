# -*- coding: utf-8 -*-
"""导出 Python 版 easyquotation 各源返回字典的**精确键名与类型**。

用于 PyO3 桥（pyeasyquotation）实现 drop-in 兼容：
键名、单位、类型必须与 Python 版逐一对齐。
"""

import inspect
import io
import re

import easyquotation.hkquote as h
import easyquotation.sina as s
import easyquotation.tencent as t

out = io.StringIO()

src = inspect.getsource(s.Sina.format_response_data)
out.write("== SINA ==\n")
for m in re.finditer(r"^\s+([A-Za-z_0-9]+)=(.*),$", src, re.M):
    out.write(f"{m.group(1)} = {m.group(2)}\n")

src2 = inspect.getsource(t.Tencent.format_response_data)
out.write("\n== TENCENT ==\n")
for m in re.finditer(r'^\s+"([^"]+)":\s*(.*),$', src2, re.M):
    out.write(f"{m.group(1)} = {m.group(2)}\n")

src3 = inspect.getsource(h.HKQuote.format_response_data)
out.write("\n== HKQUOTE ==\n")
for m in re.finditer(r"^\s+([A-Za-z_0-9]+)=(.*),$", src3, re.M):
    out.write(f"{m.group(1)} = {m.group(2)}\n")

# 方法签名
out.write("\n== 公共方法 ==\n")
for cls in (s.Sina, t.Tencent, h.HKQuote):
    out.write(f"\n{cls.__name__}:\n")
    for name, fn in inspect.getmembers(cls, predicate=inspect.isfunction):
        if name.startswith("_"):
            continue
        out.write(f"  {name}{inspect.signature(fn)}\n")

with open("py_keys.txt", "w", encoding="utf-8") as f:
    f.write(out.getvalue())
print("written py_keys.txt")
