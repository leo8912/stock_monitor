# -*- coding: utf-8 -*-
"""阶段 3 离线对拍：读回 Rust 产物并逐项比对 Python golden（设计 §8.2(2) / §8.3）。

裁决口径（R1）：xlsx 由两套库生成，二进制不可能逐字节一致，**不做哈希比对**；
统一用 Python `openpyxl` 读回 Rust 产物，比对 Sheet 名与顺序 / 单元格值 /
number_format / fill / font / 列宽。CSV 用 `utf-8-sig` 逐字符（并逐字节）比对。
推送消息逐字符、payload JSON 结构断言，均**不涉及任何 HTTP 请求**。

产物 A 只比对结构 / 列名 / 日期格式 / 排序 / 数值格式（R3：真源产物 A
因 `compute_indicators` 读 `df["volume"]` 缺陷，无可逐值对拍基准，见设计 §0.4）。

Rust 产物由 `cargo test -p stock-core --test stage3_artifacts`（设置
`STAGE3_EMIT=1`）用同一 `fixture.json` 发射，保证离线、固定输入、可复现。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_stage3_exports.py --artifact-dir analysis_reports
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "out" / "stage3_golden"

HISTORY_HEADERS_15 = [
    "日期", "股票代码", "股票名称", "开盘价", "收盘价", "最高价", "最低价",
    "成交量", "成交额", "MA5", "MA10", "MA20", "MA60", "成交量_MA5", "成交量_MA20",
]
OVERVIEW_HEADERS_A_7 = [
    "股票代码", "股票名称", "最新日期", "最新价", "今日涨跌幅", "成交量(手)", "成交额(万)",
]
STATS_SHEET_NAMES = [
    "暗盘统计(3日净流入>0且5日>3天)",
    "全部自选股",
    "全市场概览",
]
SHEET_OVERVIEW_A = "自选股技术面概览"
SHEET_COMBINED = "自选股合并历史明细"

PASSES: list[str] = []
FAILURES: list[str] = []
WARNINGS: list[str] = []


def check(cond, msg):
    if cond:
        PASSES.append(msg)
        print(f"  [PASS] {msg}")
    else:
        FAILURES.append(msg)
        print(f"  [FAIL] {msg}")


def warn(msg):
    WARNINGS.append(msg)
    print(f"  [WARN] {msg}")


def cell_equal(a, b):
    """数值容差 1e-9 / 字符串逐字符 / None 对齐空单元格。"""
    if a is None or b is None:
        return a is None and b is None
    if isinstance(a, bool) or isinstance(b, bool):
        return a == b
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(float(a) - float(b)) <= 1e-9
    return str(a) == str(b)


def emit_rust_artifacts():
    """用同一 fixture.json 触发 Rust 侧发射产物（离线、无网络）。"""
    cargo = shutil.which("cargo")
    if not cargo:
        warn("未找到 cargo，跳过自动发射（假定 Rust 产物已存在）")
        return False
    env = dict(os.environ)
    env["STAGE3_EMIT"] = "1"
    proc = subprocess.run(
        [cargo, "test", "-p", "stock-core", "--test", "stage3_artifacts", "--", "--nocapture"],
        cwd=str(ROOT),
        env=env,
        capture_output=True,
        text=True,
    )
    tail = (proc.stdout or "").strip()[-1500:]
    if tail:
        print("  ---- cargo emit ----")
        print(tail)
        print("  --------------------")
    if proc.returncode != 0:
        warn(f"cargo 发射退出码 {proc.returncode}：{(proc.stderr or '').strip()[-600:]}")
        return False
    return True


def compare_workbook_b(rust_path, golden_path):
    """产物 B：逐 Sheet 比对值 / 表头 / 顺序，并断言无样式。"""
    import openpyxl

    print("\n=== 产物 B xlsx（3 Sheet / 无样式）===")
    if not rust_path.exists():
        check(False, f"Rust 产物 B 存在：{rust_path}")
        return
    if not golden_path.exists():
        check(False, f"golden B 存在：{golden_path}")
        return
    rwb = openpyxl.load_workbook(rust_path)
    gwb = openpyxl.load_workbook(golden_path)
    check(list(rwb.sheetnames) == STATS_SHEET_NAMES,
          f"Rust Sheet 名与顺序 == {STATS_SHEET_NAMES}（实际 {list(rwb.sheetnames)}）")
    check(list(gwb.sheetnames) == STATS_SHEET_NAMES,
          f"golden Sheet 名与顺序 == {STATS_SHEET_NAMES}（实际 {list(gwb.sheetnames)}）")
    check(list(rwb.sheetnames) == list(gwb.sheetnames), "两边 Sheet 名与顺序一致")

    for idx, name in enumerate(STATS_SHEET_NAMES):
        if name not in rwb.sheetnames or name not in gwb.sheetnames:
            check(False, f"{name} 可逐单元格比对")
            continue
        rws, gws = rwb[name], gwb[name]
        r_headers = [c.value for c in rws[1]]
        g_headers = [c.value for c in gws[1]]
        check(r_headers == g_headers, f"{name} 表头逐项一致（{len(r_headers)} 列）")
        check(rws.max_row == gws.max_row, f"{name} 行数一致（rust={rws.max_row} golden={gws.max_row}）")
        max_row = max(rws.max_row, gws.max_row)
        max_col = max(rws.max_column, gws.max_column)
        bad = []
        for row in range(1, max_row + 1):
            for col in range(1, max_col + 1):
                rv = rws.cell(row=row, column=col).value
                gv = gws.cell(row=row, column=col).value
                if not cell_equal(rv, gv):
                    bad.append(f"R{row}C{col}: rust={rv!r} golden={gv!r}")
        check(not bad, f"{name} 逐单元格值一致{('；差异: ' + '; '.join(bad[:5])) if bad else ''}")
        # 无样式：number_format == General、fill 为空（对齐 pandas.to_excel 直写）
        styled = []
        for row in range(1, rws.max_row + 1):
            for col in range(1, rws.max_column + 1):
                c = rws.cell(row=row, column=col)
                if c.number_format != "General" or c.fill.fill_type not in (None, ""):
                    styled.append(f"R{row}C{col}: numfmt={c.number_format} fill={c.fill.fill_type}")
        check(not styled, f"{name} 无样式（General / 无填充）{('；' + '; '.join(styled[:5])) if styled else ''}")
    # 概览 亿 = 万 / 10000
    if "全市场概览" in rwb.sheetnames:
        ws = rwb["全市场概览"]
        wan = ws.cell(row=2, column=4).value
        yi = ws.cell(row=2, column=5).value
        check(isinstance(wan, (int, float)) and isinstance(yi, (int, float))
              and abs(float(yi) - float(wan) / 10000) < 1e-9,
              f"合计净流入(亿) == 合计净流入(万)/10000（{yi} vs {wan}）")


def compare_csv(rust_path, golden_path):
    """产物 C：`utf-8-sig` 逐字符 + 逐字节比对（BOM / CRLF / 引号 / 精度 / 单位）。"""
    print("\n=== 产物 C csv（utf-8-sig 逐字符）===")
    if not rust_path.exists():
        check(False, f"Rust 产物 C 存在：{rust_path}")
        return
    if not golden_path.exists():
        check(False, f"golden C 存在：{golden_path}")
        return
    rb = rust_path.read_bytes()
    gb = golden_path.read_bytes()
    check(rb[:3] == b"\xef\xbb\xbf", "Rust CSV 含 utf-8-sig BOM (EF BB BF)")
    check(gb[:3] == b"\xef\xbb\xbf", "golden CSV 含 utf-8-sig BOM (EF BB BF)")
    check(rb == gb, f"CSV 逐字节完全一致（{len(rb)} bytes）")
    rt = rb.decode("utf-8-sig")
    gt = gb.decode("utf-8-sig")
    check(rt == gt, "CSV 逐字符一致（utf-8-sig 解码后）")
    check("\r\n" in rt and "\n" not in rt.replace("\r\n", ""), "行结束符固定 CRLF")
    r_lines = rt.split("\r\n")
    g_lines = gt.split("\r\n")
    check(len(r_lines) == len(g_lines), f"行数一致（{len(r_lines)} 行，含末尾空行）")
    if rt != gt:
        for i, (a, b) in enumerate(zip(r_lines, g_lines), start=1):
            if a != b:
                warn(f"第 {i} 行差异：rust={a!r} / golden={b!r}")
    # 15 基列 + 3 追加列
    if r_lines:
        header_cols = len(r_lines[0].split(","))
        check(header_cols == 18, f"表头 15 基列 + 3 追加列 = 18（实际 {header_cols}）")


def compare_message(rust_path, golden_path):
    """推送消息逐字符（含 emoji / 中文截断 / + / 2 位小数）。"""
    print("\n=== 推送消息（逐字符）===")
    if not rust_path.exists() or not golden_path.exists():
        check(False, "消息文件（Rust / golden）均存在")
        return
    rt = rust_path.read_text(encoding="utf-8")
    gt = golden_path.read_text(encoding="utf-8")
    check(rt == gt, "消息逐字符一致（末尾无换行）")
    check(not rt.endswith("\n"), "消息末尾无换行")
    check("📊 暗盘资金统计 (2026-11-06)" in rt, "标题日期 YYYY-MM-DD 正确")
    check("+123.46" in rt and "-50.00" in rt, "数值 2 位小数与 + 号正确")
    check("贵州茅台酒股.." in rt, "中文名按字符截断到 6 + '..'")


def compare_payload(rust_path, golden_path):
    """payload：JSON 键集合 / 值类型 / content 逐字符（不实发）。"""
    print("\n=== payload JSON（结构 + content 逐字符）===")
    if not rust_path.exists() or not golden_path.exists():
        check(False, "payload 文件（Rust / golden）均存在")
        return
    r = json.loads(rust_path.read_text(encoding="utf-8"))
    g = json.loads(golden_path.read_text(encoding="utf-8"))
    check(set(r) == set(g), f"顶层键集合一致（{sorted(set(r))}）")
    check(r.get("msgtype") == g.get("msgtype") == "text", "msgtype == text")
    check(set(r.get("text", {})) == set(g.get("text", {})), "text 键集合一致")
    rc = r.get("text", {}).get("content", "")
    gc = g.get("text", {}).get("content", "")
    check(isinstance(rc, str) and rc == gc, "content 逐字符一致")
    check("【📊 暗盘资金统计】" in rc, "webhook 标题包裹 【】")
    check("**" not in rc and "<b>" not in rc, "正文已去掉 ** 与 HTML 标签")
    check("http://" not in rc and "https://" not in rc, "payload 不含任何 URL（零外发）")


def compare_history_a(rust_path, fixture):
    """产物 A：只比对结构 / 列名 / 日期格式 / 排序 / 最小样式（R3，无逐值基准）。"""
    import openpyxl

    print("\n=== 产物 A xlsx（结构 / 列名 / 排序 / 最小样式；不与真源逐值对拍）===")
    if not rust_path.exists():
        check(False, f"Rust 产物 A 存在：{rust_path}")
        return
    wb = openpyxl.load_workbook(rust_path)
    bars = fixture["bars"]
    names = fixture["names"]
    codes = sorted(bars)
    expected_titles = [(c, (c + "_" + names.get(c, ""))[:30]) for c in codes]
    check(len(wb.sheetnames) == len(codes) + 2,
          f"Sheet 数 == {len(codes)} 个股 + 概览 + 合并明细（实际 {len(wb.sheetnames)}）")
    for code, title in expected_titles:
        check(title in wb.sheetnames, f"个股 Sheet 名 30 字符截断：{title!r}")
        if title in wb.sheetnames:
            check(len(title) <= 30, f"{code} Sheet 名不超过 30 字符（实际 {len(title)}）")
    check(wb.sheetnames[-2] == SHEET_OVERVIEW_A, f"倒数第 2 个 Sheet 为 {SHEET_OVERVIEW_A}")
    check(wb.sheetnames[-1] == SHEET_COMBINED, f"最后 1 个 Sheet 为 {SHEET_COMBINED}")

    # 个股 Sheet：15 列中文名与顺序 / 日期 %Y-%m-%d / 降序 / 最小样式
    for code, title in expected_titles:
        if title not in wb.sheetnames:
            continue
        ws = wb[title]
        hdr = [c.value for c in ws[1]]
        check(hdr[:15] == HISTORY_HEADERS_15, f"{code} 15 列中文名与顺序一致")
        dates = [ws.cell(row=r, column=1).value for r in range(2, ws.max_row + 1)]
        check(all(isinstance(x, str) and re.fullmatch(r"\d{4}-\d{2}-\d{2}", x) for x in dates),
              f"{code} 日期均为 %Y-%m-%d")
        check(dates == sorted(dates, reverse=True), f"{code} 按日期降序")
        check(ws.cell(row=1, column=1).font.bold is True, f"{code} 表头 font.bold")
        check(ws.cell(row=1, column=1).fill.fill_type == "solid", f"{code} 表头 solid 填充")
        check(ws.cell(row=2, column=4).number_format == "0.00", f"{code} 数值列 number_format=0.00")
        check(ws.column_dimensions["A"].width > 0, f"{code} 列宽已设置")

    # 概览：恰 7 列 / 去 3 列 / 末行缺席说明 / 不填假 0
    if SHEET_OVERVIEW_A in wb.sheetnames:
        ws = wb[SHEET_OVERVIEW_A]
        hdr = [c.value for c in ws[1]]
        non_empty = [h for h in hdr if h is not None]
        check(non_empty == OVERVIEW_HEADERS_A_7, f"概览恰 7 列（实际 {len(non_empty)}：{non_empty}）")
        for absent in ["RSI(14)", "MACD信号", "BOLL位置"]:
            check(absent not in non_empty, f"概览不含缺席列 {absent}（未填假 0）")
        note = str(ws.cell(row=ws.max_row, column=1).value or "")
        check(all(k in note for k in ["RSI(14)", "MACD信号", "BOLL位置"]),
              f"概览数据区末行说明含三个缺席列名：{note!r}")
        check(ws.cell(row=1, column=1).font.bold is True, "概览表头 font.bold")

    # 合并明细：日期降序 / 股票代码升序
    if SHEET_COMBINED in wb.sheetnames:
        ws = wb[SHEET_COMBINED]
        hdr = [c.value for c in ws[1]]
        check(hdr[:15] == HISTORY_HEADERS_15, "合并明细 15 列中文名与顺序一致")
        pairs = [
            (str(ws.cell(row=r, column=1).value), str(ws.cell(row=r, column=2).value))
            for r in range(2, ws.max_row + 1)
        ]
        expected = sorted(pairs, key=lambda p: (p[0], p[1]), reverse=False)
        expected = sorted(expected, key=lambda p: p[0], reverse=True)
        check(pairs == expected, "合并明细按「日期降序 / 股票代码升序」")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--artifact-dir", default="analysis_reports")
    ap.add_argument("--golden-dir", default=str(GOLDEN))
    ap.add_argument("--no-emit", action="store_true", help="不自动调用 cargo 发射 Rust 产物")
    args = ap.parse_args()

    artifact_dir = Path(args.artifact_dir)
    if not artifact_dir.is_absolute():
        artifact_dir = (ROOT / artifact_dir).resolve()
    golden_dir = Path(args.golden_dir)

    print(f"阶段 3 离线对拍：artifacts={artifact_dir}  golden={golden_dir}")
    fixture_path = golden_dir / "fixture.json"
    if not fixture_path.exists():
        print("[FATAL] 未找到 fixture.json，请先运行 gen_stage3_golden.py")
        sys.exit(1)
    fixture = json.loads(fixture_path.read_text(encoding="utf-8"))
    date = fixture["date"]

    if not args.no_emit:
        print("\n=== 发射 Rust 产物（同一 fixture，离线）===")
        emit_rust_artifacts()

    b_rust = artifact_dir / f"dark_trade_stats_{date}.xlsx"
    c_rust = artifact_dir / f"dark_trade_{date}.csv"
    a_rust = artifact_dir / f"stock_export_{date}.xlsx"

    compare_workbook_b(b_rust, golden_dir / "stats_b_golden.xlsx")
    compare_csv(c_rust, golden_dir / "dark_trade_golden.csv")
    compare_message(artifact_dir / "message_stage3.txt", golden_dir / "message_golden.txt")
    compare_payload(artifact_dir / "payload_stage3.json", golden_dir / "payload_golden.json")
    compare_history_a(a_rust, fixture)

    report = [
        "阶段 3 离线对拍报告",
        f"通过 {len(PASSES)} 项 / 跳过 {len(WARNINGS)} 项 / 失败 {len(FAILURES)} 项",
        "",
        "[PASS]",
        *[f"  - {m}" for m in PASSES],
        "",
        "[WARN]",
        *[f"  - {m}" for m in WARNINGS],
        "",
        "[FAIL]",
        *[f"  - {m}" for m in FAILURES],
        "",
        "说明：产物 A 只比对结构/列名/日期格式/排序/数值格式（R3，真源产物 A 无可逐值对拍基准）。",
        "说明：CSV 浮点边界（ties-to-even / ≥1e16）按设计 §10 固定样本避开。",
    ]
    report_path = ROOT / "out" / "stage3_parity_report.txt"
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text("\n".join(report), encoding="utf-8")
    print("\n" + "=" * 64)
    print(f"通过 {len(PASSES)} 项 / 跳过 {len(WARNINGS)} 项 / 失败 {len(FAILURES)} 项")
    print(f"报告：{report_path}")
    if FAILURES:
        for f in FAILURES:
            print("  [FAIL]", f)
        sys.exit(1)
    print("阶段 3 离线对拍：全部通过")


if __name__ == "__main__":
    main()
