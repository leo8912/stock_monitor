# -*- coding: utf-8 -*-
"""阶段 3 离线对拍：固定输入 → Python 真源 golden。

设计 §8.2(1)。本脚本：
  - 顶部 FIXTURE 为**唯一输入**，不联网、不读系统时钟（真源 exporter 内部
    `stats.get("date", datetime.now()...)` 的默认参数会被求值但结果被丢弃，
    因 FIXTURE["stats"]["date"] 恒存在，输出文件名确定）。
  - 消息 / CSV / 产物 B xlsx 优先调用 Python 真源纯函数；真源不可导入时
    回退到「逐字转录自真源」的本地纯实现（两者输出一致）。
  - payload 不实发，只构造 `dispatch_custom_message` 的 webhook 请求体。
  - 生成物写入 `out/stage3_golden/`：message_golden.txt / dark_trade_golden.csv /
    stats_b_golden.xlsx / payload_golden.json / fixture.json。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\gen_stage3_golden.py
"""

from __future__ import annotations

import csv
import json
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent          # D:\code\easyquotation-rs
STOCK_ROOT = Path(r"D:\code\stock")                     # Python 真源根
OUT = ROOT / "out" / "stage3_golden"
sys.path.insert(0, str(STOCK_ROOT))

PUSH_TITLE = "📊 暗盘资金统计"

# ── 固定构造输入（不得读网络、不得读系统时钟）───────────────────────────
FIXTURE = {
    "date": "20261106",
    "stats": {
        "market_summary": {
            "inflow_3day_count": 3,
            "inflow_5day_gt3_count": 2,
            "total_inflow_wan": 12345.678,
        },
        "watchlist_details": [
            {"code": "600519", "name": "贵州茅台酒股份", "inflow_3day_wan": 123.456,
             "inflow_5day_count": 4, "total_inflow_wan": 234.5},
            {"code": "000001", "name": "平安银行", "inflow_3day_wan": -50.0,
             "inflow_5day_count": 2, "total_inflow_wan": -80.25},
            {"code": "600036", "name": "招商银行股份有限公司", "inflow_3day_wan": 0.0,
             "inflow_5day_count": 0, "total_inflow_wan": 0.0},
        ],
        "date": "20261106",
    },
    "records": [
        {"3": 1, "4": "600519", "6": 1234567.0, "7": 200000.0, "8": 1434567.0,
         "11": 0.34567, "14": 0.0123, "16": "贵州茅台", "17": "白酒,消费", "18": "食品饮料"},
        {"3": 0, "4": "000001", "6": -500000.0, "7": -300000.0, "8": -800000.0,
         "11": 0.5, "14": 0.0234, "16": "平安银行", "17": "银行", "18": "金融"},
        # 无明盘行情：验证名称回退 extra["16"]、收盘价/涨跌幅/成交量/成交额留空
        {"3": 1, "4": "600036", "6": 0.0, "7": 0.0, "8": 0.0,
         "11": 0.0, "14": 0.0, "16": "招商银行", "17": "银行", "18": "金融"},
    ],
    "quote_map": {
        "600519": {"name": "贵州茅台", "close": 1688.88, "pct_chg": 1.23,
                   "volume": 123456.0, "amount": 2080000000.0},
        "000001": {"name": "平安银行", "close": 10.55, "pct_chg": -0.87,
                   "volume": 98765.0, "amount": 123456789.0},
    },
    "recent_dates": ["20261106", "20261105", "20261104"],
    "history_records": {
        "20261106": [
            {"4": "600519", "6": 10000.0},
            {"4": "000001", "6": -5000.0},
            {"4": "600036", "6": 0.0},
        ],
        "20261105": [
            {"4": "600519", "6": 20000.0},
            {"4": "000001", "6": -6000.0},
        ],
        "20261104": [
            {"4": "600519", "6": 30000.0},
        ],
    },
    # 产物 A：`KlineBar` 固定序列（旧 → 新），OHLCV 全量给出，避免任何隐式推导
    "bars": {
        "600519": [
            {"date": "2026-11-04", "open": 9.0, "close": 10.0, "high": 11.0, "low": 8.0, "volume": 100.0},
            {"date": "2026-11-05", "open": 10.0, "close": 11.0, "high": 12.0, "low": 9.0, "volume": 110.0},
            {"date": "2026-11-06", "open": 11.0, "close": 12.0, "high": 13.0, "low": 10.0, "volume": 120.0},
        ],
        "000001": [
            {"date": "2026-11-04", "open": 19.0, "close": 20.0, "high": 21.0, "low": 18.0, "volume": 200.0},
            {"date": "2026-11-05", "open": 18.0, "close": 19.0, "high": 20.0, "low": 17.0, "volume": 190.0},
            {"date": "2026-11-06", "open": 17.0, "close": 18.0, "high": 19.0, "low": 16.0, "volume": 180.0},
        ],
        "000002": [
            {"date": "2026-11-04", "open": 4.0, "close": 5.0, "high": 6.0, "low": 3.0, "volume": 50.0},
            {"date": "2026-11-05", "open": 5.0, "close": 6.0, "high": 7.0, "low": 4.0, "volume": 60.0},
            {"date": "2026-11-06", "open": 6.0, "close": 7.0, "high": 8.0, "low": 5.0, "volume": 70.0},
        ],
    },
    "names": {
        "600519": "贵州茅台",
        "000001": "平安银行",
        "000002": "一二三四五六七八九十甲乙丙丁戊己庚辛壬癸子丑寅卯辰巳午未申酉戌亥",
    },
    # 覆盖 clean_dispatch_text：HTML 标签 / &nbsp; / ** / 行首 #+
    "dispatch_content": "<b>**股价**</b>&nbsp;上涨\n## 小结\n#无空格标题\n正文",
}


# ── 真源纯函数的本地等价实现（仅在真源不可导入时回退；逐字转录）────────
def _safe_float(value, default=0.0):
    """转录 stock_monitor/utils/helpers.py::safe_float 的语义。"""
    try:
        if value is None or value == "":
            return default
        return float(value)
    except (TypeError, ValueError):
        return default


def _local_build_history_net(history_records):
    """转录 dark_trade_exporter.py:118-128。"""
    history_net = {}
    for d, recs in history_records.items():
        idx = {}
        for r in recs:
            code = r.get("4", "")
            if code:
                idx[code] = _safe_float(r.get("6", 0)) / 10000
        history_net[d] = idx
    return history_net


def _local_calc_consecutive(hist_nets):
    """转录 dark_trade_exporter.py:131-148。"""
    if not hist_nets or hist_nets[0] is None:
        return 0
    consecutive = 0
    if hist_nets[0] > 0:
        for v in hist_nets:
            if v is not None and v > 0:
                consecutive += 1
            else:
                break
    elif hist_nets[0] < 0:
        for v in hist_nets:
            if v is not None and v < 0:
                consecutive -= 1
            else:
                break
    return consecutive


def _local_build_row(r, quote_map, recent_dates, history_net):
    """转录 dark_trade_exporter.py:151-191。"""
    code = r.get("4", "")
    market_pfx = "SH" if r.get("3", 0) == 1 else "SZ"
    q = quote_map.get(code, {})
    volume_raw = _safe_float(q.get("volume"), 0.0)
    amount_raw = _safe_float(q.get("amount"), 0.0)
    hist_nets = [history_net.get(d, {}).get(code, None) for d in recent_dates]
    return {
        "code": code,
        "market": market_pfx,
        "name": q.get("name", r.get("16", "")),
        "close": q.get("close", ""),
        "pct_chg": q.get("pct_chg", ""),
        "volume_wan": volume_raw / 100 if volume_raw else "",
        "amount_yi": amount_raw / 1e8 if amount_raw else "",
        "dark_net": _safe_float(r.get("6", 0)) / 10000,
        "regular_net": _safe_float(r.get("7", 0)) / 10000,
        "total_net": _safe_float(r.get("8", 0)) / 10000,
        "activity": _safe_float(r.get("11", 0)),
        "turnover": _safe_float(r.get("14", 0)),
        "sector1": r.get("17", ""),
        "sector2": r.get("18", ""),
        "hist_nets": hist_nets,
        "consecutive": _local_calc_consecutive(hist_nets),
    }


def _local_row_values(row):
    """转录 dark_trade_exporter.py:203-226。"""
    vol = row["volume_wan"]
    amt = row["amount_yi"]
    turnover = row["turnover"]
    values = [
        row["code"], row["market"], row["name"],
        row["close"] if row["close"] != "" else "",
        row["pct_chg"] if row["pct_chg"] != "" else "",
        round(float(vol), 2) if vol != "" else "",
        round(float(amt), 4) if amt != "" else "",
        round(row["dark_net"], 2),
        round(row["regular_net"], 2),
        round(row["total_net"], 2),
        round(row["activity"], 4),
        round(turnover * 100, 2) if turnover is not None else "",
        row["sector1"], row["sector2"], row["consecutive"],
    ]
    values.extend(round(v, 2) if v is not None else "" for v in row["hist_nets"])
    return values


def _local_build_headers(recent_dates):
    """转录 dark_trade_exporter.py:194-200。"""
    from datetime import datetime
    headers = list(_LOCAL_BASE_HEADERS)
    for d in recent_dates:
        dt = datetime.strptime(d, "%Y%m%d")
        headers.append(f"{dt.month}/{dt.day}净流入(万)")
    return headers


_LOCAL_BASE_HEADERS = [
    "代码", "市场", "名称", "收盘价", "涨跌幅%", "成交量(万股)", "成交额(亿)",
    "暗盘净流入(万)", "明盘净流入(万)", "主力净流入合计(万)", "暗盘活跃度",
    "换手率%", "板块1", "板块2", "连续流入天数",
]


def _local_format_message(stats):
    """转录 dark_trade/formatter.py::format_dark_trade_stats_message。"""
    from datetime import datetime
    market = stats.get("market_summary", {})
    watchlist = stats.get("watchlist_details", [])
    date_str = stats.get("date", "")
    try:
        dt = datetime.strptime(date_str, "%Y%m%d")
        date_display = f"{dt.year}-{dt.month:02d}-{dt.day:02d}"
    except Exception:
        date_display = date_str
    total_inflow_yi = market.get("total_inflow_wan", 0) / 10000
    lines = [
        f"📊 暗盘资金统计 ({date_display})",
        "",
        "【全市场概览】",
        f"• 近3日净流入股票数：{market.get('inflow_3day_count', 0)} 只",
        f"• 近5日流入天数>3天：{market.get('inflow_5day_gt3_count', 0)} 只",
        f"• 合计净流入金额：{total_inflow_yi:.2f} 亿元",
    ]
    if watchlist:
        lines += ["", "【自选股暗盘明细】", "代码    名称    3日净流入(万)  5日流入天数  合计流入(万)"]
        for item in watchlist:
            name = item["name"][:6] + ".." if len(item["name"]) > 6 else item["name"]
            sign_3day = "+" if item["inflow_3day_wan"] >= 0 else ""
            sign_total = "+" if item["total_inflow_wan"] >= 0 else ""
            lines.append(
                f"{item['code']}  {name:<8}  {sign_3day}{item['inflow_3day_wan']:.2f}      "
                f"{item['inflow_5day_count']}天        {sign_total}{item['total_inflow_wan']:.2f}"
            )
    else:
        lines += ["", "【自选股暗盘明细】", "（无自选股）"]
    return "\n".join(lines)


# ── 各 golden 生成函数 ────────────────────────────────────────────────
def gen_message():
    try:
        from stock_monitor.services.dark_trade.formatter import (
            format_dark_trade_stats_message,
        )
        text = format_dark_trade_stats_message(FIXTURE["stats"])
        src = "真源 formatter.py"
    except Exception as e:  # noqa: BLE001
        text = _local_format_message(FIXTURE["stats"])
        src = f"本地转录（真源不可导入：{type(e).__name__}）"
    (OUT / "message_golden.txt").write_text(text, encoding="utf-8")
    print(f"  message_golden.txt  <- {src}（{len(text)} 字符，末尾无换行）")


def gen_csv():
    try:
        from stock_monitor.services import dark_trade_exporter as c
        headers = c._build_headers(FIXTURE["recent_dates"])
        history_net = c._build_history_net(FIXTURE["history_records"])
        rows = [
            c._build_row(r, FIXTURE["quote_map"], FIXTURE["recent_dates"], history_net)
            for r in FIXTURE["records"]
        ]
        values = [c._row_values(r) for r in rows]
        src = "真源 dark_trade_exporter.py"
    except Exception as e:  # noqa: BLE001
        headers = _local_build_headers(FIXTURE["recent_dates"])
        history_net = _local_build_history_net(FIXTURE["history_records"])
        rows = [
            _local_build_row(r, FIXTURE["quote_map"], FIXTURE["recent_dates"], history_net)
            for r in FIXTURE["records"]
        ]
        values = [_local_row_values(r) for r in rows]
        src = f"本地转录（真源不可导入：{type(e).__name__}）"
    path = OUT / "dark_trade_golden.csv"
    with open(path, "w", newline="", encoding="utf-8-sig") as f:
        writer = csv.writer(f)
        writer.writerow(headers)
        for v in values:
            writer.writerow(v)
    print(f"  dark_trade_golden.csv <- {src}（{len(headers)} 列 / {len(values)} 行）")


def _direct_stats_xlsx(path):
    """按 exporter.py:41-115 的逻辑用 openpyxl 直写（真源不可导入时回退）。"""
    from openpyxl import Workbook

    stats = FIXTURE["stats"]
    watchlist = stats.get("watchlist_details", [])
    filtered = [
        i for i in watchlist
        if i["inflow_3day_wan"] > 0 and i["inflow_5day_count"] > 3
    ]
    filtered.sort(key=lambda i: -i["inflow_3day_wan"])
    wb = Workbook()
    ws1 = wb.active
    ws1.title = "暗盘统计(3日净流入>0且5日>3天)"
    ws2 = wb.create_sheet("全部自选股")
    ws3 = wb.create_sheet("全市场概览")
    headers = ["代码", "名称", "3日净流入(万)", "5日流入天数", "合计流入(万)"]
    for ws in (ws1, ws2):
        ws.append(headers)
    for ws, data in ((ws1, filtered), (ws2, watchlist)):
        for i in data:
            ws.append([i["code"], i["name"], i["inflow_3day_wan"],
                       i["inflow_5day_count"], i["total_inflow_wan"]])
    m = stats["market_summary"]
    ws3.append(["日期", "近3日净流入股票数", "近5日流入天数>3天",
                "合计净流入(万)", "合计净流入(亿)"])
    ws3.append([stats["date"], m["inflow_3day_count"], m["inflow_5day_gt3_count"],
                m["total_inflow_wan"], m["total_inflow_wan"] / 10000])
    wb.save(path)


def gen_stats_xlsx():
    target = OUT / "stats_b_golden.xlsx"
    try:
        from stock_monitor.services.dark_trade import exporter as b
        b.calculate_dark_trade_stats = lambda *a, **k: FIXTURE["stats"]
        produced = b.export_dark_trade_stats_excel(
            watchlist_codes=[], output_dir=str(OUT)
        )
        if not produced or not Path(produced).exists():
            raise RuntimeError("export_dark_trade_stats_excel 未产出文件")
        shutil.copyfile(produced, target)
        Path(produced).unlink()
        src = "真源 exporter.py（monkeypatch calculate_dark_trade_stats）"
    except Exception as e:  # noqa: BLE001
        _direct_stats_xlsx(target)
        src = f"本地转录（真源不可导入/失败：{type(e).__name__}）"
    print(f"  stats_b_golden.xlsx <- {src}")


def gen_payload():
    """构造 dispatch_custom_message 的 webhook 请求体（**不实发**）。"""
    text = FIXTURE["dispatch_content"]
    if "<" in text and ">" in text:
        text = re.sub(r"<[^>]+>", "", text)
        text = text.replace("&nbsp;", " ").strip()
    text = text.replace("**", "")
    text = re.sub(r"^#+\s+", "", text, flags=re.MULTILINE)
    payload = {
        "msgtype": "text",
        "text": {"content": f"【{PUSH_TITLE}】\n\n{text}"},
    }
    (OUT / "payload_golden.json").write_text(
        json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print("  payload_golden.json <- notifier.py:455-468 正文清洗 + webhook 请求体")


def gen_fixture_json():
    (OUT / "fixture.json").write_text(
        json.dumps(FIXTURE, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print("  fixture.json <- 固定输入（供 Rust 侧复用同一输入）")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    print(f"阶段 3 离线 golden 生成 -> {OUT}")
    gen_message()
    gen_csv()
    gen_stats_xlsx()
    gen_payload()
    gen_fixture_json()
    print("完成：5 个 golden 文件全部生成（未联网、未实发）。")


if __name__ == "__main__":
    main()
