# -*- coding: utf-8 -*-
"""生成 BOLL 位置描述的 golden 基准（由 Python 真源函数直接产出）。

真源：D:\code\stock\stock_monitor\core\engine\quant_indicators.py:288
      get_bbands_position_desc(df) -> str

本脚本**直接调用真源函数**，不重写逻辑，因此 golden 不是 Rust 实现自证。
输出：out/boll_golden/boll_pos_desc_golden.json

用法（真源 venv）：
    D:\code\stock\.venv\Scripts\python.exe scripts/gen_boll_golden.py
零网络 / 零凭据 / 只读真源。
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
STOCK_ROOT = Path(r"D:\code\stock")
OUT = REPO_ROOT / "out" / "boll_golden"
sys.path.insert(0, str(STOCK_ROOT))

import pandas as pd  # noqa: E402
import pandas_ta  # noqa: E402,F401  真源需要 df.ta 访问器

from stock_monitor.core.engine.quant_indicators import (  # noqa: E402
    get_bbands_position_desc,
)


def linear(start: float, step: float, n: int) -> list[float]:
    return [round(start + i * step, 10) for i in range(n)]


CASES = [
    # n < 20：pandas_ta 不产 BB 列 -> 真源走 fallback 分支
    ("n19_no_columns", linear(10.0, 0.1, 19)),
    ("n20_boundary", linear(10.0, 0.1, 20)),
    ("n30_linear_up", linear(1.0, 1.0, 30)),
    ("n100_linear_up", linear(1.0, 1.0, 100)),
    ("n100_flat", [10.0] * 100),
    ("n120_flat", [10.0] * 120),
    # 收口变盘：末 20 根振幅极小，BBB 打到近 100 根最小值附近
    ("n100_squeeze", [10.0] * 80 + [10.0 + i * 0.002 for i in range(20)]),
    # 下轨支撑：末值贴住下轨
    ("n100_bottom", [20.0] * 80 + [20.0 - i * 0.5 for i in range(19)] + [12.0]),
    # 上轨阻力：末值贴上轨
    ("n100_top", [10.0] * 80 + [10.0 + i * 0.5 for i in range(19)] + [22.0]),
    # 中位震荡：温和上行
    ("n60_mid", linear(10.0, 0.05, 60)),
    # 下跌后反弹
    ("n120_v_shape", linear(30.0, -0.2, 60) + linear(18.2, 0.15, 60)),
]


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    cases = []
    for name, closes in CASES:
        df = pd.DataFrame({"close": [float(c) for c in closes]})
        desc = get_bbands_position_desc(df)
        tmp = df.copy(deep=False)
        tmp.ta.bbands(length=20, std=2, append=True)
        cols = list(tmp.columns)
        detail = {"has_bbands": any(c.startswith("BBL_") for c in cols)}
        if detail["has_bbands"]:
            bbl = [c for c in cols if c.startswith("BBL_")][0]
            bbm = [c for c in cols if c.startswith("BBM_")][0]
            bbu = [c for c in cols if c.startswith("BBU_")][0]
            bbb = [c for c in cols if c.startswith("BBB_")][0]
            last = tmp.iloc[-1]
            detail.update(
                {
                    "lower": float(last[bbl]),
                    "mid": float(last[bbm]),
                    "upper": float(last[bbu]),
                    "bandwidth": float(last[bbb]),
                    "close": float(last["close"]),
                }
            )
        cases.append(
            {
                "name": name,
                "closes": [float(c) for c in closes],
                "desc": desc,
                "detail": detail,
            }
        )
        print("%-18s n=%-4d desc=%r" % (name, len(closes), desc))

    # 真源 QuantEngine._ensure_ta_active 优先 import pandas_ta_classic，
    # 其 bbands 默认 ddof=0（pandas_ta 才是 ddof=1），实测 df.ta 访问器来自 classic。
    payload = {
        "source": "python_truth",
        "truth": "stock_monitor/core/engine/quant_indicators.py:288 get_bbands_position_desc",
        "params": {"length": 20, "std": 2, "ddof": 0, "mamode": "sma"},
        "note": (
            "golden 由真源函数直接产出，未重写逻辑；desc 含前导空格，"
            "与 quant_indicators.py:298-316 的 f-string 逐字一致。"
        ),
        "cases": cases,
    }
    path = OUT / "boll_pos_desc_golden.json"
    path.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print("\nwrote", path)
    return 0


if __name__ == "__main__":
    sys.exit(main())
