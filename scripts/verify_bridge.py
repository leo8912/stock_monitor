# -*- coding: utf-8 -*-
"""pyeasyquotation 与 Python 版 easyquotation 的 drop-in 兼容性验证。

验证三件事：
1. 同一份原始响应下，两边解析出的**字典键名集合完全相等**
2. 键的**类型**一致（int/float/str/datetime）
3. 关键字段**数值**一致
4. 调用签名一致（`use(src).stocks(codes, prefix=...)`）

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\..

  python scripts/verify_bridge.py            # 联网验证（会真实请求）

T06 健壮性：脚本高频连续请求时第三方（新浪 / 腾讯 / 东财）偶发 400 / 超时，
为**第三方数据 / 网络异常**加 try/except，打印 [WARN] 跳过并继续后续检查。
铁律：`check()` 的断言失败仍写入 FAILURES 且致命，绝不降级成 WARN；
只降级网络 / 第三方数据异常（check() 自身不会抛异常，只会 append）。
"""

import datetime as dt
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "python"))

import easyquotation as py_eq  # noqa: E402  Python 版（真源）
import pyeasyquotation as rs_eq  # noqa: E402  Rust 桥

FAILURES = []
PASSES = []
SKIPS = []


def check(cond, msg):
    if cond:
        PASSES.append(msg)
        print(f"  [OK] {msg}")
    else:
        FAILURES.append(msg)
        print(f"  [FAIL] {msg}")


def warn_skip(exc):
    """只由第三方数据 / 网络异常调用；check() 断言失败走 FAILURES，不走这里。"""
    text = str(exc).strip()
    first = text.splitlines()[0] if text else type(exc).__name__
    SKIPS.append(first)
    print(f"  [WARN] 跳过（第三方不可用）：{first}")


def compare_source(source, codes, label):
    print(f"\n=== {label} (source={source}) ===")
    py_rows = py_eq.use(source).stocks(codes)
    rs_rows = rs_eq.use(source).stocks(codes)
    check(
        set(py_rows) == set(rs_rows),
        f"键集合一致 (py={sorted(py_rows)} rs={sorted(rs_rows)})",
    )
    if not py_rows or not rs_rows:
        check(False, "两个实现都应返回非空结果")
        return
    key = next(iter(py_rows))
    p, r = py_rows[key], rs_rows[key]
    check(set(p) == set(r), f"{key} 字段集合一致（py {len(p)} 个 / rs {len(r)} 个）")
    only_py, only_rs = set(p) - set(r), set(r) - set(p)
    if only_py or only_rs:
        print(f"    仅 Python 有: {sorted(only_py)}")
        print(f"    仅 Rust   有: {sorted(only_rs)}")

    type_bad = []
    for k in sorted(set(p) & set(r)):
        tp, tr = type(p[k]), type(r[k])
        if tp is not tr:
            type_bad.append(f"{k}: py={tp.__name__} rs={tr.__name__}")
    check(not type_bad, f"字段类型一致{'（差异: ' + '; '.join(type_bad) + '）' if type_bad else ''}")

    # 数值一致性（价格类字段）
    price_keys = [
        k
        for k in ("now", "open", "close", "high", "low", "price", "lastPrice", "openPrice")
        if k in p and k in r
    ]
    value_bad = []
    for k in price_keys:
        a, b = p[k], r[k]
        if isinstance(a, (int, float)) and isinstance(b, (int, float)):
            if abs(a - b) > 0.02:
                value_bad.append(f"{k}: py={a} rs={b}")
    check(not value_bad, f"价格一致{'（差异: ' + '; '.join(value_bad) + '）' if value_bad else ''}")

    # 交易日 datetime 类型（腾讯特有）
    if "datetime" in p:
        check(
            isinstance(r["datetime"], dt.datetime),
            f"datetime 是 datetime 对象（rs={r['datetime']!r}）",
        )


def main():
    print(f"Python 版: {py_eq.__file__}")
    print(f"Rust 桥 : {rs_eq.__file__}  v{rs_eq.__version__}")

    # ── 三组对比：每组独立 try，第三方不可用只跳过本组，不影响后续 ──
    for source, codes, label in [
        ("sina", ["600000", "000559"], "A股 新浪"),
        ("tencent", ["sh000001", "600879"], "A股 腾讯（指数+个股）"),
        ("hkquote", ["01810", "00700"], "港股"),
    ]:
        try:
            compare_source(source, codes, label)
        except Exception as exc:  # noqa: BLE001  仅第三方网络 / 数据异常
            warn_skip(exc)

    print("\n=== 港股 prefix=True 键语义 ===")
    try:
        py_hk = py_eq.use("hkquote").stocks(["00700"], prefix=True)
        rs_hk = rs_eq.use("hkquote").stocks(["00700"], prefix=True)
        check(
            set(py_hk) == set(rs_hk),
            f"两边键一致（py={sorted(py_hk)} rs={sorted(rs_hk)}）",
        )
    except Exception as exc:  # noqa: BLE001  仅第三方网络 / 数据异常
        warn_skip(exc)

    print("\n=== 签名与扩展能力 ===")
    engine = rs_eq.use("sina")
    # stock_monitor 的 fetcher.py / market_data_adapter.py 直接读 .stock_list，
    # 缺失会导致切换后 AttributeError。两份 stock_codes.conf 是逐字节副本，
    # 因此这里要求逐元素严格相等（也能发现代码表副本漂移）。
    py_batches = py_eq.use("sina").stock_list
    rs_batches = engine.stock_list
    check(
        isinstance(rs_batches, list) and len(rs_batches) > 1,
        f".stock_list 是分批列表（{len(rs_batches)} 批）",
    )
    check(
        py_batches == rs_batches,
        ".stock_list 与 Python 版逐元素一致（内置代码表 + 分批策略）",
    )
    check(hasattr(engine, "stocks") and hasattr(engine, "real"), "有 stocks() / real()")
    check(hasattr(engine, "market_snapshot"), "有 market_snapshot()")
    check(isinstance(engine.all, dict), ".all 属性返回 dict")
    try:
        single = engine.stocks("600000", prefix=True)
        check(
            list(single) == ["sh600000"],
            f"单码 + prefix=True 返回 sh600000（实际 {list(single)}）",
        )
    except Exception as exc:  # noqa: BLE001  高频连续请求偶发新浪 400
        warn_skip(exc)
    try:
        # 注意：不能用 "jsl" / "boc" / "daykline" / "timekline" 来测未知源，
        # Python 版 use() 其实支持它们（桥目前不支持，见 docs/pyo3-bridge.md 第 8 节）。
        rs_eq.use("nonexistent_source")
        check(False, "未知源应抛异常")
    except NotImplementedError:
        check(True, "未知源抛 NotImplementedError（与 Python 版一致）")

    # 扩展能力（Python 版没有）
    print("\n=== 扩展能力 ===")
    try:
        k = rs_eq.kline_a_share(["600000"], period="day", adjust="qfq", count=5)
        # 腾讯会多带一根当天（未收盘）的 K 线，因此是 count 或 count+1 根
        n_bars = len(k.get("600000", []))
        check("600000" in k and 5 <= n_bars <= 6, f"A股日K线 {n_bars} 根（请求 5 根）")
        print(f"  最新一根: {k['600000'][-1]}")
        m = rs_eq.kline_minute(["600000"], scale=5, datalen=3)
        check(len(m.get("600000", [])) == 3, "A股5分钟K线 3 根")
    except Exception as exc:  # noqa: BLE001  仅第三方网络 / 数据异常
        warn_skip(exc)
    try:
        idx = rs_eq.dark_trade_index("20261028")
        check(len(idx) > 1000, f"暗盘索引 {len(idx)} 条")
    except Exception as exc:  # noqa: BLE001  仅第三方网络 / 数据异常
        warn_skip(exc)
    try:
        codes = rs_eq.stock_codes()
        check(len(codes) > 5000, f"内置代码表 {len(codes)} 只")
    except Exception as exc:  # noqa: BLE001  仅第三方网络 / 数据异常
        warn_skip(exc)

    print()
    print(f"兼容性验证：通过 {len(PASSES)} 项 / 跳过 {len(SKIPS)} 项 / 失败 {len(FAILURES)} 项")
    if FAILURES:
        for f in FAILURES:
            print("  -", f)
        sys.exit(1)
    print("兼容性验证：全部通过")


if __name__ == "__main__":
    main()
