# -*- coding: utf-8 -*-
"""独立复核 BOLL 位置描述 golden：直接调用 Python 真源函数逐例重算。

真源：D:\\code\\stock\\stock_monitor\\core\\engine\\quant_indicators.py:288
      get_bbands_position_desc(df) -> str

本脚本证明 out/boll_golden/boll_pos_desc_golden.json 不是 Rust 实现自证，
而是由真源函数直接产出的基准。

运行（真源 venv，需 pandas / pandas_ta_classic）：
    D:\\code\\stock\\.venv\\Scripts\\python.exe scripts/verify_boll_golden.py

退出码 0 = 全部 case 逐字一致；1 = 存在 mismatch。零网络 / 零凭据 / 只读。
"""
import json
import os
import sys

import pandas as pd  # noqa: F401
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
STOCK_ROOT = Path(r"D:\\code\\stock")
sys.path.insert(0, str(STOCK_ROOT))

import pandas  # noqa: E402
from stock_monitor.core.engine.quant_indicators import (  # noqa: E402
    get_bbands_position_desc,
)

GOLDEN = REPO_ROOT / "out" / "boll_golden" / "boll_pos_desc_golden.json"
print("golden =", GOLDEN)
doc = json.loads(GOLDEN.read_text(encoding="utf-8"))
print("params =", doc["params"])

all_ok = True
for case in doc["cases"]:
    name = case["name"]
    closes = case["closes"]
    expected = case["desc"]
    df = pandas.DataFrame({"close": [float(c) for c in closes]})
    got = get_bbands_position_desc(df)
    ok = got == expected
    print("  %-18s n=%-4d got=%r expected=%r -> %s"
          % (name, len(closes), got, expected, "OK" if ok else "FAIL"))
    all_ok = all_ok and ok

print("\nVERDICT:", "ALL CASES MATCH" if all_ok else "MISMATCH")
sys.exit(0 if all_ok else 1)
