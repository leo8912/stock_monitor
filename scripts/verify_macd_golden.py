# -*- coding: utf-8 -*-
"""独立复核 MACD 柱 golden：用真源完全相同的 pandas_ta 调用逐值重算。

真源口径：quant_indicators.py 的 df.ta.macd(append=True) 取 MACDh_12_26_9 列。
本脚本证明 out/macd_golden/macd_hist_golden.json 不是 Rust 实现自证，
而是独立由 Python 真源重算出来的基准。

运行（真源 venv，需 pandas / pandas_ta）：
    D:\code\stock\.venv\Scripts\python.exe scripts/verify_macd_golden.py

退出码 0 = 全部 case 逐值一致；1 = 存在 mismatch。零网络 / 零凭据 / 只读。
"""
import json
import math
import os
import sys

import pandas as pd
import pandas_ta as ta

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GOLDEN = os.path.join(REPO_ROOT, "out", "macd_golden", "macd_hist_golden.json")
print("golden =", GOLDEN)
d = json.load(open(GOLDEN, "r", encoding="utf-8"))
print("params =", d["params"])
print("note =", d["note"])

def eq(a, b, tol=1e-9):
    # None/NaN 位置视为同一类"无值"
    an = a is None or (isinstance(a, float) and math.isnan(a))
    bn = b is None or (isinstance(b, float) and math.isnan(b))
    if an or bn:
        return an and bn
    return abs(float(a) - float(b)) <= tol * max(1.0, abs(float(a)), abs(float(b)))

all_ok = True
for case in d["cases"]:
    name = case.get("name")
    closes = case.get("closes")
    g_hist = case.get("histogram")
    print("\n=== case %s : closes=%d golden_hist=%d ===" % (name, len(closes), len(g_hist)))
    df = pd.DataFrame({"close": [float(c) for c in closes]})
    # 真源调用：quant_indicators.py:55 df.ta.macd(append=True)，取 MACDh_ 列
    try:
        df.ta.macd(append=True)
    except Exception as e:
        print("  pandas_ta.macd raised:", repr(e))
        recomputed = None
    else:
        cols = [c for c in df.columns if c.startswith("MACDh_")]
        print("  MACDh cols =", cols)
        recomputed = df[cols[0]].tolist() if cols else None
    if recomputed is None:
        # 真源行为：短序列不产生 MACD 列 -> 期望 golden 全为 None
        nonnull_g = [i for i, v in enumerate(g_hist) if v is not None]
        ok = len(nonnull_g) == 0
        print("  真源无 MACD 列；golden 非 None 位置数 =", len(nonnull_g), "->", "OK" if ok else "FAIL")
    else:
        if len(recomputed) != len(g_hist):
            print("  长度不符 recomputed=%d golden=%d -> FAIL" % (len(recomputed), len(g_hist)))
            ok = False
        else:
            bad = []
            for i, (a, b) in enumerate(zip(recomputed, g_hist)):
                if not eq(a, b):
                    bad.append((i, a, b))
            ok = len(bad) == 0
            nn = sum(1 for v in g_hist if v is not None)
            print("  非空柱数 =", nn, "逐值不符数 =", len(bad), "->", "OK" if ok else "FAIL")
            for i, a, b in bad[:5]:
                print("    idx %d recomputed=%r golden=%r" % (i, a, b))
    all_ok = all_ok and ok

print("\nVERDICT:", "ALL CASES MATCH" if all_ok else "MISMATCH")
sys.exit(0 if all_ok else 1)
