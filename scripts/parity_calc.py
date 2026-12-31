# -*- coding: utf-8 -*-
"""业务计算的确定性对拍：stock_monitor 的 Python 实现 vs stock-core（Rust）。

为什么这么做：颜色阈值、封单浮点容差、万/亿进位这些规则，靠“读代码抄一遍”
很容易抄错（本项目已经踩过一次：`now=0` 的假值语义）。所以这里**直接调用
stock_monitor 里真实的 Python 实现**，把同一批输入分别喂给两边，逐字段比对。

用法（仓库根目录）：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts/parity_calc.py
  ... --random 300        # 额外跑 300 组随机用例
"""

import argparse
import json
import os
import random
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STOCK = r"D:\code\stock"
sys.path.insert(0, REPO)
sys.path.insert(0, STOCK)

CARGO = os.path.expanduser(r"~\.cargo\bin\cargo.exe")

from stock_monitor.core.data.stock_data_processor import StockDataProcessor  # noqa: E402
from stock_monitor.services.dark_trade.utils import (  # noqa: E402
    clean_code,
    get_recent_trade_dates,
)


def rust_calc(cases):
    payload = json.dumps(cases, ensure_ascii=False)
    proc = subprocess.run(
        [CARGO, "run", "--quiet", "-p", "stock-core", "--example", "calc_dump"],
        input=payload,
        capture_output=True,
        text=True,
        encoding="utf-8",
        cwd=REPO,
    )
    if proc.returncode != 0:
        print("Rust 侧执行失败：")
        print(proc.stderr[-3000:])
        sys.exit(2)
    return json.loads(proc.stdout)


def build_row_case(code, name, now, close, high, low, bid1, ask1, b1v, a1v, buy, sell, recent):
    return {
        "kind": "row",
        "code": code,
        "name": name,
        "now": now,
        "close": close,
        "high": high,
        "low": low,
        "bid1": bid1,
        "ask1": ask1,
        "bid1_volume": b1v,
        "ask1_volume": a1v,
        "buy": buy,
        "sell": sell,
        "recent": recent,
    }


def python_row(case):
    """调用 stock_monitor 真实实现，产出与 Rust 同结构的字典"""
    code = case["code"]
    info = {
        "name": case["name"],
        "now": case["now"],
        "close": case["close"],
        "high": case["high"],
        "low": case["low"],
        "bid1": case["bid1"],
        "ask1": case["ask1"],
        "bid1_volume": case["bid1_volume"],
        "ask1_volume": case["ask1_volume"],
        "large_order_vol": (case["buy"], case["sell"], case["recent"]),
    }
    row = StockDataProcessor.process_raw_data(code, info)
    return {
        "name": row.name,
        "price": row.price,
        "change": row.change_str,
        "color": row.color_hex,
        "seal_vol": row.seal_vol,
        "seal_type": row.seal_type,
        "large_order": row.large_order_info,
        "recent_net": row.recent_net_out,
    }


def compare_row(case, rs):
    py = python_row(case)
    diffs = []
    for key in ("name", "price", "change", "color", "seal_vol", "seal_type", "large_order"):
        if py[key] != rs[key]:
            diffs.append(f"{key}: py={py[key]!r} rs={rs[key]!r}")
    if abs(py["recent_net"] - rs["recent_net"]) > 1e-9:
        diffs.append(f"recent_net: py={py['recent_net']} rs={rs['recent_net']}")
    return diffs, py


def fixed_row_cases():
    """固定边界用例：颜色阈值、回退链、封单、大单进位"""
    cases = []
    common = dict(high=0.0, low=0.0, bid1=0.0, ask1=0.0, b1v=0.0, a1v=0.0, buy=0.0, sell=0.0, recent=0.0)

    # 涨跌幅档位（以 close=10 为基准）
    for pct in [-10.0, -9.99, -5.0, -4.99, -0.01, 0.0, 0.01, 4.99, 5.0, 9.99, 10.0, 11.0]:
        now = round(10 * (1 + pct / 100), 4)
        cases.append(build_row_case("sh600000", "浦发银行", now, 10.0, **common))

    # 价格回退链
    cases.append(build_row_case("sz000001", "平安银行", 0, 10.0, **common))
    cases.append(build_row_case("sz000001", "平安银行", 0, 0.0, **common))
    cases.append(build_row_case("sz000001", "平安银行", 5.0, 0.0, **common))

    # 封单：涨停/跌停/大额/挂单存在
    cases.append(build_row_case("sh600000", "A", 11.0, 10.0, 11.0, 10.0, 11.0, 0.0, 12345.0, 0.0, 0.0, 0.0, 0.0))
    cases.append(build_row_case("sh600000", "A", 11.0, 10.0, 11.0, 10.0, 11.0, 0.0, 250000.0, 0.0, 0.0, 0.0, 0.0))
    cases.append(build_row_case("sh600000", "A", 9.0, 10.0, 10.0, 9.0, 0.0, 9.0, 0.0, 150000.0, 0.0, 0.0, 0.0))
    cases.append(build_row_case("sh600000", "A", 11.0, 10.0, 11.0, 10.0, 11.0, 11.01, 12345.0, 100.0, 0.0, 0.0, 0.0))

    # 大单进位
    for buy, sell in [
        (382_000_000.0, 0.0),
        (0.0, 27_450_000.0),
        (500.0, 0.0),
        (10_000.0, 0.0),
        (0.0, 0.0),
        (100_000_000.0, 0.0),
        (5_000.0, 5_000.0),
        (1e8, 1e8),
    ]:
        cases.append(build_row_case("sh600000", "A", 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 0.0, 0.0, buy, sell, 12.5))

    # 港股名称裁剪
    cases.append(build_row_case("hk00700", "腾讯控股-R", 380.0, 378.0, **common))
    return cases


def random_row_cases(n, seed=20261029):
    rng = random.Random(seed)
    cases = []
    for _ in range(n):
        close = round(rng.uniform(1, 2000), 2)
        pct = rng.choice(
            [
                rng.uniform(-11, 11),
                rng.choice([-10.0, -5.0, 0.0, 5.0, 10.0]),
                rng.uniform(-0.001, 0.001),
            ]
        )
        now = round(close * (1 + pct / 100), rng.choice([2, 3, 4]))
        high = max(now, close)
        low = min(now, close)
        sealed = rng.random() < 0.3
        bid1 = now if sealed else round(now - 0.01, 2)
        ask1 = 0.0 if sealed else round(now + 0.01, 2)
        cases.append(
            build_row_case(
                "sh600000",
                "随机股",
                now,
                close,
                high,
                low,
                bid1,
                ask1,
                round(rng.uniform(0, 300_000), 0),
                round(rng.uniform(0, 300_000), 0),
                round(rng.uniform(0, 4e8), 0),
                round(rng.uniform(0, 4e8), 0),
                round(rng.uniform(-1e5, 1e5), 2),
            )
        )
    return cases


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--random", type=int, default=200)
    args = ap.parse_args()

    failures = 0
    checked = 0

    print("== 1. 行计算（固定边界 + 随机） ==")
    cases = fixed_row_cases() + random_row_cases(args.random)
    results = rust_calc(cases)
    for case, rs in zip(cases, results):
        diffs, py = compare_row(case, rs)
        checked += 1
        if diffs:
            failures += 1
            if failures <= 8:
                print(f"  [不一致] {json.dumps(case, ensure_ascii=False)}")
                for d in diffs:
                    print(f"      {d}")
    print(f"  比对 {len(cases)} 组，失败 {failures} 组")

    print("\n== 2. 代码清理 ==")
    codes = [
        "sh600519", "sz000559", "hk00700", "SH600519", "SZ000001", "HK09988",
        "600519", "shh600519", "", "sh", "shabc123", "bj430047", "000001",
    ]
    rs = rust_calc([{"kind": "clean", "code": c} for c in codes])
    clean_fail = 0
    for code, r in zip(codes, rs):
        expect = clean_code(code)
        if expect != r["clean"]:
            clean_fail += 1
            print(f"  [不一致] {code!r}: py={expect!r} rs={r['clean']!r}")
    print(f"  比对 {len(codes)} 组，失败 {clean_fail} 组")
    failures += clean_fail

    print("\n== 3. 交易日历 ==")
    date_fail = 0
    # 与 Python 版同一“今天”比对（Python 版用 now()，故只测当前日期）
    py_dates = get_recent_trade_dates(5)
    from stock_monitor.services.dark_trade.utils import _CN_TZ  # noqa: E402
    from datetime import datetime  # noqa: E402

    today = datetime.now(_CN_TZ).strftime("%Y-%m-%d")
    r = rust_calc([{"kind": "dates", "days": 5, "today": today, "holidays": []}])[0]
    if py_dates != r["dates"]:
        date_fail += 1
        print(f"  [不一致] py={py_dates} rs={r['dates']}")
    # 跨周末的日子（固定日期，Python 版无法注入，这里人工核对预期）
    for day, expect in [
        ("2026-10-26", ["20261026", "20261023", "20261022", "20261021", "20261020"]),
        ("2026-10-25", ["20261023", "20261022", "20261021", "20261020", "20261019"]),
    ]:
        got = rust_calc([{"kind": "dates", "days": 5, "today": day, "holidays": []}])[0]["dates"]
        if got != expect:
            date_fail += 1
            print(f"  [不一致] {day}: expect={expect} rs={got}")
    print(f"  比对 3 组，失败 {date_fail} 组")
    failures += date_fail

    print()
    if failures:
        print(f"对拍结果：{failures} 处不一致（共 {checked + len(codes) + 3} 项）")
        sys.exit(1)
    print(f"对拍结果：全部一致（行计算 {len(cases)} 组 + 代码清理 {len(codes)} 组 + 交易日 3 组）")


if __name__ == "__main__":
    main()
