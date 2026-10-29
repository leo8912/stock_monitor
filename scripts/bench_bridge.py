# -*- coding: utf-8 -*-
"""Python 版 easyquotation vs pyeasyquotation（Rust）性能对比。

测三个真实场景（各跑 N 轮取中位数）：
  1. 全市场快照 sina（约 5610 只，8 批并发）
  2. 批量个股 sina（200 只）
  3. 港股（20 只）

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts/bench_bridge.py --rounds 3
"""

import argparse
import os
import statistics
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "python"))

import easyquotation as py_eq  # noqa: E402
import pyeasyquotation as rs_eq  # noqa: E402


def timed(fn, rounds):
    times = []
    rows = 0
    for _ in range(rounds):
        t0 = time.perf_counter()
        result = fn()
        times.append(time.perf_counter() - t0)
        rows = len(result)
    return statistics.median(times), rows


def fmt(t):
    return f"{t * 1000:8.0f} ms"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--skip-market", action="store_true", help="跳过全市场快照（较慢）")
    args = ap.parse_args()

    rows = {
        "全市场快照 sina": (
            None if args.skip_market else (lambda: py_eq.use("sina").market_snapshot()),
            None if args.skip_market else (lambda: rs_eq.use("sina").market_snapshot()),
        ),
        "个股 200 只 sina": (
            lambda: py_eq.use("sina").stocks([f"{600000 + i}" for i in range(200)]),
            lambda: rs_eq.use("sina").stocks([f"{600000 + i}" for i in range(200)]),
        ),
        "港股 20 只": (
            lambda: py_eq.use("hkquote").stocks([f"{700 + i:05d}" for i in range(20)]),
            lambda: rs_eq.use("hkquote").stocks([f"{700 + i:05d}" for i in range(20)]),
        ),
    }

    print(f"{'场景':<20}{'Python':>12}{'Rust':>12}{'加速':>10}{'条数':>8}")
    print("-" * 64)
    for name, (py_fn, rs_fn) in rows.items():
        if py_fn is None:
            continue
        py_t, py_n = timed(py_fn, args.rounds)
        rs_t, rs_n = timed(rs_fn, args.rounds)
        speed = py_t / rs_t if rs_t else 0
        print(f"{name:<20}{fmt(py_t):>12}{fmt(rs_t):>12}{speed:>9.1f}x{rs_n:>8}")
        if abs(py_n - rs_n) > max(5, py_n * 0.02):
            print(f"    [warning] 条数差异较大: python={py_n} rust={rs_n}")

    # 并发场景：stock_monitor 的量化线程池会多线程同时取数，
    # 这里正是 Python 版 GIL 争用 / Session 竞态暴露的地方
    import threading

    def concurrent(factory, workers, per_worker, rounds):
        best = None
        for _ in range(rounds):
            errors = []

            def worker():
                try:
                    for _ in range(per_worker):
                        factory()
                except Exception as e:  # noqa: BLE001
                    errors.append(e)

            threads = [threading.Thread(target=worker) for _ in range(workers)]
            t0 = time.perf_counter()
            for t in threads:
                t.start()
            for t in threads:
                t.join()
            elapsed = time.perf_counter() - t0
            best = elapsed if best is None else min(best, elapsed)
            if errors:
                return best, f"错误 {len(errors)} 次: {errors[0]}"
        return best, ""

    codes200 = [f"{600000 + i}" for i in range(200)]
    workers = 4
    print()
    print(f"并发 {workers} 线程 × 个股 200 只 × 3 轮（GIL 争用场景）")
    py_t, py_err = concurrent(lambda: py_eq.use("sina").stocks(codes200), workers, 3, 2)
    rs_t, rs_err = concurrent(lambda: rs_eq.use("sina").stocks(codes200), workers, 3, 2)
    speed = py_t / rs_t if rs_t else 0
    print(f"{'并发取数':<20}{fmt(py_t):>12}{fmt(rs_t):>12}{speed:>9.1f}x{'':>8}")
    if py_err:
        print(f"    Python 侧: {py_err}")
    if rs_err:
        print(f"    Rust 侧  : {rs_err}")


if __name__ == "__main__":
    main()
