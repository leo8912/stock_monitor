# -*- coding: utf-8 -*-
"""SQLite 持久化对拍：直接读 stock_monitor 的**生产库文件**，两边比对。

Rust 侧用 `StockStore::open_read_only`（只读、不建表、不写 PRAGMA），
Python 侧用标准库 sqlite3 只读连接，保证对用户数据零副作用。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts/parity_db.py
  ... --db "C:\\path\\to\\stocks.db"
"""

import argparse
import json
import os
import sqlite3
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CARGO = os.path.expanduser(r"~\.cargo\bin\cargo.exe")
DEFAULT_DB = os.path.join(
    os.environ.get("LOCALAPPDATA", os.path.expanduser("~")), "stock_monitor", "stocks.db"
)


def rust_inspect(db, codes):
    proc = subprocess.run(
        [
            CARGO,
            "run",
            "--quiet",
            "--manifest-path",
            os.path.join(REPO, "Cargo.toml"),
            "-p",
            "stock-core",
            "--example",
            "db_inspect",
            "--",
            "--db",
            db,
            "--codes",
            ",".join(codes),
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        cwd=REPO,
    )
    if proc.returncode != 0:
        print("Rust 侧失败：")
        print(proc.stderr[-3000:])
        sys.exit(2)
    return json.loads(proc.stdout)


def py_inspect(db, codes):
    uri = f"file:{db}?mode=ro"
    conn = sqlite3.connect(uri, uri=True)
    try:
        cur = conn.cursor()
        count = cur.execute("SELECT COUNT(*) FROM stocks").fetchone()[0]
        market_counts = {}
        for mt in ("A", "INDEX", "HK"):
            market_counts[mt] = cur.execute(
                "SELECT COUNT(*) FROM stocks WHERE market_type = ?", (mt,)
            ).fetchone()[0]
        records = {}
        for code in codes:
            row = cur.execute(
                "SELECT code, name, pinyin, abbr, market_type FROM stocks WHERE code = ?", (code,)
            ).fetchone()
            records[code] = (
                None
                if row is None
                else {
                    "code": row[0],
                    "name": row[1],
                    "pinyin": row[2],
                    "abbr": row[3],
                    "market_type": row[4],
                }
            )
        return {"count": count, "market_counts": market_counts, "records": records}
    finally:
        conn.close()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--db", default=DEFAULT_DB)
    args = ap.parse_args()

    if not os.path.exists(args.db):
        print(f"找不到数据库：{args.db}")
        sys.exit(2)

    codes = ["sh600000", "sz000001", "sh000001", "sh600519", "hk00700", "sz000559", "不存在的代码"]
    py = py_inspect(args.db, codes)
    rs = rust_inspect(args.db, codes)

    failures = 0

    def check(cond, msg):
        nonlocal failures
        if cond:
            print(f"  [OK] {msg}")
        else:
            failures += 1
            print(f"  [FAIL] {msg}")

    print(f"数据库：{args.db}")
    print(f"  大小：{os.path.getsize(args.db) / 1024 / 1024:.1f} MB")
    check(py["count"] == rs["count"], f"总条数一致（{py['count']}）")
    check(
        py["market_counts"] == {k: v for k, v in rs["market_counts"].items()},
        f"市场分组一致（{rs['market_counts']}）",
    )
    for code in codes:
        p = py["records"][code]
        r = next((x["record"] for x in rs["records"] if x["code"] == code), None)
        check(p == r, f"{code} 记录一致（{r if r else '不存在'}）")

    print()
    if failures:
        print(f"数据库对拍：{failures} 项不一致")
        sys.exit(1)
    print("数据库对拍：全部一致（Rust 只读打开 Python 生产库）")


if __name__ == "__main__":
    main()
