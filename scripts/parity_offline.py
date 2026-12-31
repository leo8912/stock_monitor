# -*- coding: utf-8 -*-
"""同一份原始响应的确定性对拍：Python 版解析器 vs easyquotation-rs 解析器。

与 parity.py（两次独立联网抓取，受行情跳动影响）互补，本脚本完全排除时间差：
  1. scripts/capture_raw.py 抓一份原始响应落盘（只抓一次）
  2. 本脚本用 Python 版 easyquotation 的 format_response_data 解析该文件
  3. 同时调用 Rust 示例 parse_raw 解析同一文件
  4. 逐字段比对

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_offline.py --source sina
"""

import argparse
import json
import os
import subprocess
import sys

CARGO = os.path.expanduser(r"~\.cargo\bin\cargo.exe")

# 各源在 Python 版字典里的字段名 → 统一模型字段名
FIELD_MAP = {
    "sina": {
        "now": "now",
        "open": "open",
        "close": "close",
        "high": "high",
        "low": "low",
    },
    "hk": {
        "now": "price",
        "open": "openPrice",
        "close": "lastPrice",
        "high": "high",
        "low": "low",
    },
    "tencent": {
        "now": "now",
        "open": "open",
        "close": "close",
        "high": "high",
        "low": "low",
    },
}


def python_parse(source, raw_path):
    """用 Python 版 easyquotation 解析原始响应文本。"""
    import easyquotation

    with open(raw_path, "r", encoding="utf-8") as f:
        text = f.read()

    engine = easyquotation.use("hkquote" if source == "hk" else source)
    rows = engine.format_response_data([text])
    out = {}
    for key, d in rows.items():
        code = key if source == "hk" else key[-6:]
        mapping = FIELD_MAP[source]
        vals = {unified: _to_f(d.get(orig)) for unified, orig in mapping.items()}
        if vals["now"] is None:
            continue
        out[code] = {"code": code, "name": d.get("name", ""), **vals}
    return out


def rust_parse(source, raw_path):
    """调用 Rust 示例 parse_raw 解析同一个文件。"""
    cmd = [
        CARGO,
        "run",
        "--release",
        "--quiet",
        "--example",
        "parse_raw",
        "--",
        "--source",
        source,
        "--file",
        raw_path,
    ]
    proc = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    if proc.returncode != 0:
        print("Rust parse_raw 失败：")
        print(proc.stderr)
        sys.exit(2)
    out = {}
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        rec = json.loads(line)
        out[rec["code"]] = rec
    return out


def _to_f(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", choices=["sina", "hk", "tencent"], default="sina")
    parser.add_argument("--raw", help="原始响应文件路径（默认 out/raw_<source>.txt）")
    parser.add_argument("--tol", type=float, default=1e-9, help="价格容差（同一份数据，应严格相等）")
    args = parser.parse_args()

    raw = args.raw or os.path.join("out", f"raw_{args.source}.txt")
    if not os.path.exists(raw):
        print(f"找不到原始响应文件 {raw}，请先运行 scripts/capture_raw.py")
        sys.exit(2)

    py = python_parse(args.source, raw)
    rs = rust_parse(args.source, raw)

    codes = sorted(set(py) | set(rs))
    failures = 0
    for code in codes:
        p, r = py.get(code), rs.get(code)
        if p is None or r is None:
            failures += 1
            print(f"[缺失] {code}: python={p is not None} rust={r is not None}")
            continue
        diffs = []
        if p["name"] != r["name"]:
            diffs.append(f"name: py={p['name']!r} rs={r['name']!r}")
        for key in ("now", "open", "close", "high", "low"):
            a, b = p.get(key), r.get(key)
            if a is None or b is None:
                continue
            if abs(a - b) > args.tol:
                diffs.append(f"{key}: py={a} rs={b}")
        if diffs:
            failures += 1
            print(f"[不一致] {code} -> " + "; ".join(diffs))
        else:
            print(f"[一致] {code} {r['name']} now={r['now']}")

    print()
    if failures:
        print(f"离线对拍：{len(codes) - failures}/{len(codes)} 一致，{failures} 个失败")
        sys.exit(1)
    print(f"离线对拍：{len(codes)}/{len(codes)} 全部一致（同一份原始响应）")


if __name__ == "__main__":
    main()
