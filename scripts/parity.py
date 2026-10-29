# -*- coding: utf-8 -*-
"""Python 版 easyquotation ↔ easyquotation-rs 对拍脚本。

前置（一次）：
  1. 用 Rust 侧导出 JSONL：
     cd D:\\code\\easyquotation-rs
     cargo run --release --example dump -- --source sina --codes 600000,000001,600519 > out\\sina.jsonl
  2. 用能 import easyquotation 的 Python 环境跑本脚本（例如 stock 项目的 venv）：
     D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity.py --source sina ^
       --codes 600000,000001,600519 --rust out\\sina.jsonl

对拍以"价格语义核心字段"（now/open/close/high/low/change_pct）为准；
两次独立请求之间可能恰好跨了一笔成交，因此默认容差 --tol 0.02（元）。
"""

import argparse
import json
import sys

KEYS = {
    "sina": ("now", "open", "close", "high", "low"),
    "tencent": ("now", "open", "close", "high", "low"),
    "hk": ("price", "openPrice", "lastPrice", "high", "low"),
}


def to_f(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def change_pct_of(source, d, now, close):
    if source == "tencent":
        return to_f(d.get("涨跌(%)"))
    if source == "hk":
        return to_f(d.get("dtd"))
    if now is not None and close:
        return (now - close) / close * 100.0
    return None


def load_python(source, codes):
    import easyquotation

    engine = easyquotation.use({"hk": "hkquote"}.get(source, source))
    rows = engine.real(codes, True) if source == "hk" else engine.real(codes, False)
    out = {}
    for key, d in rows.items():
        code = key if source == "hk" else key[-6:]
        now_k, open_k, close_k, high_k, low_k = KEYS[source]
        now = to_f(d.get(now_k))
        if now is None:
            continue  # 停牌/无数据
        close = to_f(d.get(close_k))
        out[code] = {
            "code": code,
            "name": d.get("name", ""),
            "now": now,
            "open": to_f(d.get(open_k)),
            "close": close,
            "high": to_f(d.get(high_k)),
            "low": to_f(d.get(low_k)),
            "change_pct": change_pct_of(source, d, now, close),
        }
    return out


def load_rust(path):
    out = {}
    with open(path, "r", encoding="utf-8-sig") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            record = json.loads(line)
            out[record["code"]] = record
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", required=True, choices=["sina", "tencent", "hk"])
    parser.add_argument("--codes", required=True, help="英文逗号分隔的代码")
    parser.add_argument("--rust", required=True, help="Rust dump 输出的 JSONL 文件")
    parser.add_argument("--tol", type=float, default=0.02, help="价格容差（元）")
    parser.add_argument("--tol-pct", type=float, default=0.05, help="涨跌幅容差（%)")
    args = parser.parse_args()

    codes = [c.strip() for c in args.codes.split(",") if c.strip()]
    py = load_python(args.source, codes)
    rs = load_rust(args.rust)

    failures = []
    for code in codes:
        p, r = py.get(code), rs.get(code)
        if p is None and r is None:
            print(f"[跳过] {code} 两边都无数据")
            continue
        if p is None or r is None:
            failures.append(code)
            print(f"[缺失] {code} python={p is not None} rust={r is not None}")
            continue
        diffs = []
        if p["name"] != r["name"]:
            print(f"[名称差异，仅提示] {code}: py={p['name']!r} rs={r['name']!r}")
        for key in ("now", "open", "close", "high", "low"):
            a, b = p.get(key), r.get(key)
            if a is None or b is None:
                continue
            if abs(a - b) > args.tol:
                diffs.append(f"{key}: py={a} rs={b}")
        ap, ar = p.get("change_pct"), r.get("change_pct")
        if ap is not None and ar is not None and abs(ap - ar) > args.tol_pct:
            diffs.append(f"change_pct: py={ap} rs={ar}")
        if diffs:
            failures.append(code)
            print(f"[不一致] {code} → " + "; ".join(diffs))
        else:
            print(f"[一致] {code}")

    print()
    if failures:
        print(f"对拍结果：{len(codes) - len(failures)}/{len(codes)} 一致，{len(failures)} 个失败代码")
        sys.exit(1)
    print("对拍结果：全部核心字段一致")


if __name__ == "__main__":
    main()
