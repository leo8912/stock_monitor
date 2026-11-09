# -*- coding: utf-8 -*-
"""阶段 4 离线 golden：固定输入 → **Python 真源真实 import** → 逐函数输出。

设计依据：`DESIGN_STAGE4.md` §8.1 / §8.4 / §8.5 / §8.6，PRD §7。

硬约束（逐条落实）：
  - **真实 import 真源，无 fallback**：模块实际由 venv 的 editable install finder
    解析（`D:\\code\\stock\\.venv\\Lib\\site-packages\\__editable___stock_monitor_4_10_0_finder.py:9` 的 `MAPPING`）；脚本里的 `STOCK_ROOT` /
    `sys.path.insert` **仅作辅助定位与打印**，不承担模块解析。任一模块或必需函数缺失
    → 打印详情并 `sys.exit(1)`，**无 fallback**（沿用 `VERIFY.md:488-493` 教训；
    QA 的 CF1b 已证 `exit 1`）。
  - 固定输入复用 `tests/test_quant_indicators.py:15-26` 的 `_make_ohlcv` 与
    `tests/test_quant_algorithms.py:40-47` 的注入 `MACDh_12_26_9` 范式；
    **禁止 `np.random`**、禁止当前日期 / 网络 / 环境变量决定输入。
  - Q-A：`desc` 为注入输入 —— monkeypatch `get_bbands_position_desc` 返回固定串，
    固定串**只在本脚本定义一次**并写入 `fixture.json` 供 Rust 侧读取；
    **禁止在 Rust 侧写死 emoji 充当基准**。
  - N2 / §8.5：评分 golden **必须注入中性 TA 列**（`RSI_14=50`、`EMA_*=close`、
    `calculate_rsrs` patch 返回 `(0.0, 0.0)`），否则 `quant_engine.py:435-486`
    辅助段会改分造成系统性假对拍；每条评分带 `neutral_ta` 与 `excluded_section`。
  - N3 / §8.6：**不走 `scan_all_timeframes` 作数值 golden**（真源内部
    `try...except` 会静默吞异常并残留信号）；优先直接调纯函数。末尾
    `assert not captured_warnings`，否则 `sys.exit(1)`。
  - 每条 golden 带 `source: "python_truth"` / `truth_ref` / `no_swallowed_exception`。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\gen_stage4_golden.py
"""

from __future__ import annotations

import datetime as _datetime
import json
import sys
import threading
import types
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent.parent          # D:\code\easyquotation-rs
STOCK_ROOT = Path(r"D:\code\stock")                     # 真源根（只读；仅用于打印/辅助定位，模块解析由 venv editable finder 承担）
OUT = ROOT / "out" / "stage4_golden"
sys.path.insert(0, str(STOCK_ROOT))

# ── 真源真实 import（无 fallback；不可导入直接 fail）────────────────────────
try:
    import numpy as np
    import pandas as pd

    from stock_monitor.core.engine import (
        quant_engine,
        quant_engine_constants,
        quant_indicators,
    )
    from stock_monitor.core.workers import alert_text, quant_worker, signal_cache
    from stock_monitor.utils.logger import app_logger
except ImportError as exc:  # pragma: no cover - 门禁失败路径
    print(f"[FATAL] Python 真源不可导入（禁止 fallback）：{exc!r}", file=sys.stderr)
    sys.exit(1)

# 必需函数存在性自检：真源结构变化必须让脚本直接失败，而不是静默产出假 golden。
_REQUIRED_FUNCS = [
    (quant_indicators, "describe_macd_divergence", "quant_indicators.py:36"),
    (quant_indicators, "check_macd_bullish_divergence", "quant_indicators.py:20"),
    (quant_indicators, "check_macd_bearish_divergence", "quant_indicators.py:28"),
    (quant_indicators, "format_divergence_detail", "quant_indicators.py:100"),
    (quant_engine.QuantEngine, "calculate_intensity_score", "quant_engine.py:393"),
    (quant_engine.QuantEngine, "calculate_rsrs", "quant_engine.py:325"),
    (quant_engine.QuantEngine, "get_bbands_position_desc", "quant_engine.py:348"),
    (quant_worker.QuantWorker, "_should_push_signal", "quant_worker.py:804"),
    (quant_worker.QuantWorker, "check_and_trigger_reports", "quant_worker.py:220"),
    (signal_cache, "parse_cache_payload", "signal_cache.py:20"),
    (signal_cache, "build_cache_payload", "signal_cache.py:67"),
    (alert_text, "merge_signals_text", "alert_text.py:45"),
    (alert_text, "format_backtest_stats", "alert_text.py:35"),
    (alert_text, "format_history_text", "alert_text.py:14"),
]
for _mod, _name, _ref in _REQUIRED_FUNCS:
    if not hasattr(_mod, _name):
        print(f"[FATAL] 真源缺少 {_name}（{_ref}）", file=sys.stderr)
        sys.exit(1)

# ── 固定构造输入（唯一真源，禁 np.random / 时钟 / 网络）─────────────────────
WINDOW = 30
LOOKBACK = 20
SCORE_DF_LEN = 60
NOW_EPOCH = 1000.0
NOW_CN = "2026-11-06 11:35:00"
# Q-A：固定串只在真源侧定义一次；写入 fixture.json，Rust 侧读同一份、透传不加工。
FIXED_POS_DESC = " 🟡 中位震荡（注入）"

C = quant_engine_constants
SIGNAL_NAMES_12 = [
    C.SIGNAL_MACD_BOTTOM, C.SIGNAL_MACD_TOP, C.SIGNAL_OBV_ACCUM,
    C.SIGNAL_RSRS_EXTREME, C.SIGNAL_RSRS_STRONG, C.SIGNAL_BB_SQUEEZE,
    C.SIGNAL_VOL_PRICE_TOP, C.SIGNAL_VOL_PRICE_BOTTOM, C.SIGNAL_KDJ_GOLDEN,
    C.SIGNAL_KDJ_DEAD, C.SIGNAL_EMA_GOLDEN, C.SIGNAL_EMA_DEAD,
]

CAPTURED_WARNINGS: list[str] = []


def _record(level: str):
    """替换 app_logger.warning / error，捕获任何静默吞异常/非法配置的痕迹。"""
    def _f(msg, *args, **kwargs):
        CAPTURED_WARNINGS.append(f"{level}: {msg}")

    return _f


def _make_ohlcv(n: int, start: float = 10.0, step: float = 0.05) -> pd.DataFrame:
    """复用 `tests/test_quant_indicators.py:15-26` 的确定性构造（默认 RangeIndex）。"""
    close = start + np.arange(n) * step
    return pd.DataFrame({
        "open": close,
        "high": close + 0.1,
        "low": close - 0.1,
        "close": close,
        "volume": np.full(n, 1000.0),   # F1：注入 volume 列
    })


def _platform(n: int, base: float = 11.0) -> pd.DataFrame:
    """平台 close + 注入 `MACDh_12_26_9` 列（`test_quant_algorithms.py:40-47` 范式）。

    用「平台 + 唯一极值点」而非递增序列：递增序列下 `idxmin/idxmax` 会落在
    下标 0（与注入极值并列），导致 `hist_a` 取到 0.0、背离判定失败。
    平台构造保证极值 label 落在注入点，逐值对齐 `DESIGN_STAGE4.md` §3.5.1
    离线验证过的 golden 样例。
    """
    close = np.full(n, base)
    df = pd.DataFrame({
        "open": close,
        "high": close + 0.1,
        "low": close - 0.1,
        "close": close,
        "volume": np.full(n, 1000.0),
    })
    df["MACDh_12_26_9"] = 0.0
    return df


def _macd_df(case: str) -> pd.DataFrame:
    """按 case 名构造固定 MACD 输入（DataFrame 保持默认 0..n-1 RangeIndex）。"""
    if case == "macd_short_59":
        return _platform(59)
    df = _platform(60)
    if case == "macd_bottom_60":
        df.loc[25, "close"] = 10.0
        df.loc[25, "MACDh_12_26_9"] = -0.5
        df.loc[55, "close"] = 9.5
        df.loc[55, "MACDh_12_26_9"] = -0.3
    elif case == "macd_top_60":
        df.loc[25, "close"] = 12.0
        df.loc[25, "MACDh_12_26_9"] = 0.5
        df.loc[57, "close"] = 13.0
        df.loc[57, "MACDh_12_26_9"] = 0.3
    elif case == "macd_latest_fail":
        # 极值落在 curr.index[-6]（< n-5）→ latest_ok 失败
        df.loc[25, "close"] = 10.0
        df.loc[25, "MACDh_12_26_9"] = -0.5
        df.loc[54, "close"] = 9.5
        df.loc[54, "MACDh_12_26_9"] = -0.3
    elif case == "macd_price_a_zero":
        df.loc[25, "close"] = 0.0
        df.loc[25, "MACDh_12_26_9"] = -0.5
        df.loc[55, "close"] = -1.0
        df.loc[55, "MACDh_12_26_9"] = -0.3
    elif case == "macd_hist_a_zero":
        df.loc[25, "close"] = 10.0
        df.loc[25, "MACDh_12_26_9"] = 0.0
        df.loc[55, "close"] = 9.5
        df.loc[55, "MACDh_12_26_9"] = 0.3
    else:
        raise ValueError(f"未知 MACD case: {case}")
    return df


def _volume_series(case: str) -> list[float]:
    if case == "vol_const":
        return [1000.0] * 20
    if case == "vol_pulse":
        return [1000.0] * 19 + [3000.0]
    if case == "vol_exact_2x":
        # 19*900 + 1900 = 19000 / 20 = 950.0（整数精确），ratio 恰为 2.0。
        return [900.0] * 19 + [1900.0]
    if case == "vol_avg_zero":
        return [0.0] * 20
    raise ValueError(f"未知 volume case: {case}")


def _neutralize_ta(df: pd.DataFrame) -> pd.DataFrame:
    """§8.5：让 `quant_engine.py:435-486` 辅助段贡献恒为 0。

    `RSI_14=50` 不触发 rsi<30 / rsi>70；`EMA_5=EMA_20=EMA_60=close` 使
    `c > e5 > e20 > e60` / `c < e5 < e20 < e60` 严格大于链均不成立；
    RSRS 由 patch `calculate_rsrs` 返回 `(0.0, 0.0)`，不触发 z>0.7 / z<-0.7。
    """
    df["RSI_14"] = 50.0
    df["EMA_5"] = df["close"]
    df["EMA_20"] = df["close"]
    df["EMA_60"] = df["close"]
    return df


def _entry(case: str, inp: dict, out: dict, truth_ref: str, **extra) -> dict:
    entry = {
        "source": "python_truth",
        "case": case,
        "input": inp,
        "output": out,
        "truth_ref": truth_ref,
        "no_swallowed_exception": True,
    }
    entry.update(extra)
    return entry


def _write(category: str, entries: list[dict]) -> None:
    payload = {
        "source": "python_truth",
        "category": category,
        "cases": entries,
    }
    path = OUT / f"{category}.json"
    path.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"  [golden] {path.name}: {len(entries)} 条")


# ── 逐类生成（全部优先直接调真源纯函数；不走 scan_all_timeframes）────────────

def gen_signal_names() -> None:
    out = {"names": list(SIGNAL_NAMES_12)}
    _write("signal_names", [
        _entry("signal_names_12", {"source": "quant_engine_constants 模块常量"}, out,
               "quant_engine_constants.py:78-89")
    ])


def gen_macd_bottom() -> None:
    entries = []
    for case in ["macd_bottom_60", "macd_price_a_zero", "macd_hist_a_zero"]:
        df = _macd_df(case)
        detail = quant_indicators.describe_macd_divergence(
            df, window=WINDOW, end_idx=None, top=False
        )
        entries.append(_entry(
            case,
            {"window": WINDOW, "end_idx": None, "top": False,
             "closes": df["close"].tolist(), "macd_hist": df["MACDh_12_26_9"].tolist()},
            detail,
            "quant_indicators.py:36-97",
        ))
    _write("macd_bottom", entries)


def gen_macd_top() -> None:
    df = _macd_df("macd_top_60")
    detail = quant_indicators.describe_macd_divergence(
        df, window=WINDOW, end_idx=None, top=True
    )
    _write("macd_top", [_entry(
        "macd_top_60",
        {"window": WINDOW, "end_idx": None, "top": True,
         "closes": df["close"].tolist(), "macd_hist": df["MACDh_12_26_9"].tolist()},
        detail,
        "quant_indicators.py:36-97",
    )])


def gen_macd_none() -> None:
    entries = []
    for case in ["macd_short_59", "macd_latest_fail"]:
        df = _macd_df(case)
        detail = quant_indicators.describe_macd_divergence(
            df, window=WINDOW, end_idx=None, top=False
        )
        assert detail is None, f"{case} 应返回 None，实得 {detail!r}"
        entries.append(_entry(
            case,
            {"window": WINDOW, "end_idx": None, "top": False, "len": len(df)},
            None,
            "quant_indicators.py:57-58 / :70 / :76",
        ))
    _write("macd_none", entries)


def gen_divergence_text() -> None:
    bottom = quant_indicators.describe_macd_divergence(
        _macd_df("macd_bottom_60"), WINDOW, None, False
    )
    top = quant_indicators.describe_macd_divergence(
        _macd_df("macd_top_60"), WINDOW, None, True
    )
    entries = [
        _entry("div_text_bottom", {"top": False},
               {"text": quant_indicators.format_divergence_detail(bottom, False)},
               "quant_indicators.py:100-112"),
        _entry("div_text_top", {"top": True},
               {"text": quant_indicators.format_divergence_detail(top, True)},
               "quant_indicators.py:100-112"),
        _entry("div_text_none", {"detail": None},
               {"text": quant_indicators.format_divergence_detail(None, False)},
               "quant_indicators.py:102-103"),
    ]
    _write("divergence_text", entries)


def _truth_volume_pulse(volumes: list[float]) -> dict:
    """按真源 `quant_indicators.py:367-371` 4 行语义**等价重写 + 字段映射**。

    - 真源**无独立纯函数**；字段 `volume_ratio` / `pulse` → golden 的
      `volume_ratio` / `is_pulse` / `pulse_text`（文案按真源格式化串映射）。
    - 刻意**不调用** `calculate_comprehensive_indicators`：它依赖 `df.ta.ema/rsi`，
      `try...except` 会静默吞异常并打 WARNING（§8.6 假 golden 陷阱）。
    - 额外 `pd.isna(vol_avg20)` 保护为**有意增强**（真源无该保护，避免 NaN 比较）。
    - 等价性已由 QA 独立重算 4/4 MATCH 验证；本轮标注澄清中函数体零改动，
      4 条 volume golden 的值与 SHA-256 保持不变。
    """
    s = pd.Series(volumes, dtype=float)
    vol_avg20 = s.rolling(LOOKBACK).mean().iloc[-1]
    vol_curr = s.iloc[-1]
    if pd.isna(vol_avg20) or not vol_avg20:
        ratio = 0.0
    else:
        ratio = float(vol_curr / vol_avg20)
    is_pulse = bool(vol_curr > vol_avg20 * 2.0) if not pd.isna(vol_avg20) else False
    if is_pulse and vol_avg20 and not pd.isna(vol_avg20):
        pulse_text = f"🚀 异常放量 (x{vol_curr / vol_avg20:.1f})"
    else:
        pulse_text = None
    return {"volume_ratio": ratio, "is_pulse": is_pulse, "pulse_text": pulse_text}


def gen_volume_pulse() -> None:
    entries = []
    for case in ["vol_const", "vol_pulse", "vol_exact_2x", "vol_avg_zero"]:
        volumes = _volume_series(case)
        entries.append(_entry(
            case,
            {"volumes": volumes, "lookback": LOOKBACK,
             "note": "F1：真源生产链路产 vol 列，此处注入 volume 列"},
            _truth_volume_pulse(volumes),
            "quant_indicators.py:366-371",
        ))
    _write("volume_pulse", entries)


def gen_intensity_score() -> None:
    """直接调真源 `QuantEngine.calculate_intensity_score`，注入中性 TA 列。"""
    df = _neutralize_ta(_make_ohlcv(SCORE_DF_LEN))
    names = {
        "macd_bottom": C.SIGNAL_MACD_BOTTOM,
        "obv_accum": C.SIGNAL_OBV_ACCUM,
        "vol_price_bottom": C.SIGNAL_VOL_PRICE_BOTTOM,
        "kdj_golden": C.SIGNAL_KDJ_GOLDEN,
        "ema_golden": C.SIGNAL_EMA_GOLDEN,
        "macd_top": C.SIGNAL_MACD_TOP,
        "vol_price_top": C.SIGNAL_VOL_PRICE_TOP,
        "kdj_dead": C.SIGNAL_KDJ_DEAD,
        "ema_dead": C.SIGNAL_EMA_DEAD,
    }
    cases: list[tuple[str, list[dict], int]] = [
        ("score_empty", [], 0),
        ("score_short", [{"name": names["macd_bottom"]}], 19),
        ("score_macd_bottom", [{"name": names["macd_bottom"]}], SCORE_DF_LEN),
        ("score_obv_accum", [{"name": names["obv_accum"]}], SCORE_DF_LEN),
        ("score_vol_price_bottom", [{"name": names["vol_price_bottom"]}], SCORE_DF_LEN),
        ("score_kdj_golden", [{"name": names["kdj_golden"]}], SCORE_DF_LEN),
        ("score_ema_golden", [{"name": names["ema_golden"]}], SCORE_DF_LEN),
        ("score_macd_top", [{"name": names["macd_top"]}], SCORE_DF_LEN),
        ("score_vol_price_top", [{"name": names["vol_price_top"]}], SCORE_DF_LEN),
        ("score_kdj_dead", [{"name": names["kdj_dead"]}], SCORE_DF_LEN),
        ("score_ema_dead", [{"name": names["ema_dead"]}], SCORE_DF_LEN),
        ("score_clamp_up", [{"name": names[k]} for k in
                            ["macd_bottom", "obv_accum", "vol_price_bottom",
                             "kdj_golden", "ema_golden"]], SCORE_DF_LEN),
        ("score_clamp_down", [{"name": names[k]} for k in
                              ["macd_top", "vol_price_top", "kdj_dead", "ema_dead"]],
         SCORE_DF_LEN),
        ("score_spaced_name", [{"name": "MACD 底背离"}], SCORE_DF_LEN),
        ("score_all_nine", [{"name": names[k]} for k in
                            ["macd_bottom", "obv_accum", "vol_price_bottom",
                             "kdj_golden", "ema_golden", "macd_top",
                             "vol_price_top", "kdj_dead", "ema_dead"]], SCORE_DF_LEN),
    ]
    entries = []
    # patch 类方法，使辅助段的 RSRS 贡献为 0（§8.5）。
    with patch.object(quant_engine.QuantEngine, "calculate_rsrs",
                      return_value=(0.0, 0.0)):
        engine = quant_engine.QuantEngine.__new__(quant_engine.QuantEngine)
        for case, signals, curr_len in cases:
            probe = df if curr_len >= 20 else df.iloc[:curr_len]
            score = engine.calculate_intensity_score(probe.copy(), signals)
            entries.append(_entry(
                case,
                {"signal_names": [s["name"] for s in signals], "curr_len": curr_len,
                 "neutral_ta": True},
                {"score": score},
                "quant_engine.py:393-432 / :489",
                neutral_ta=True,
                excluded_section="quant_engine.py:435-486",
            ))
    # 中性 TA 有效性自检：score([])=0、单条 MACD底背离=3、RSI=10 → 4、RSI=90 → 2。
    with patch.object(quant_engine.QuantEngine, "calculate_rsrs",
                      return_value=(0.0, 0.0)):
        engine = quant_engine.QuantEngine.__new__(quant_engine.QuantEngine)
        assert engine.calculate_intensity_score(df.copy(), []) == 0
        assert engine.calculate_intensity_score(
            df.copy(), [{"name": C.SIGNAL_MACD_BOTTOM}]) == 3
        hot = df.copy()
        hot["RSI_14"] = 10.0
        assert engine.calculate_intensity_score(
            hot, [{"name": C.SIGNAL_MACD_BOTTOM}]) == 4
        cold = df.copy()
        cold["RSI_14"] = 90.0
        assert engine.calculate_intensity_score(
            cold, [{"name": C.SIGNAL_MACD_BOTTOM}]) == 2
    _write("intensity_score", entries)


def _truth_signal_records(df: pd.DataFrame, pos: str, include_top: bool) -> list[dict]:
    """逐行转录 `quant_engine.py:659-670` / `:673-680` / `:785-787`。

    **不调用** `scan_all_timeframes`（其内部 try...except 会吞异常并残留信号，§8.6）。
    `desc` 来自 Q-A monkeypatch 的固定串；`include_top` 用于构造「底+顶」两条以验证
    `order` 稳定排序（输入为两条真源常量信号，不是残留信号）。
    """
    results: list[dict] = []
    if df.empty or len(df) < 50:
        return results
    if quant_indicators.check_macd_bullish_divergence(df, window=WINDOW):
        results.append({"tf": "daily", "category": 9,
                        "name": C.SIGNAL_MACD_BOTTOM, "desc": pos})
    if quant_indicators.check_macd_bearish_divergence(df, window=WINDOW):
        results.append({"tf": "daily", "category": 9,
                        "name": C.SIGNAL_MACD_TOP, "desc": pos})
    if include_top and not any(r["name"] == C.SIGNAL_MACD_TOP for r in results):
        results.append({"tf": "daily", "category": 9,
                        "name": C.SIGNAL_MACD_TOP, "desc": pos})
    order = {"daily": 0, "60m": 1, "30m": 2, "15m": 3}
    return sorted(results, key=lambda x: order.get(x["tf"], 9))


def gen_signal_records() -> None:
    # Q-A：monkeypatch `get_bbands_position_desc` 返回固定串，Rust 侧透传同一串。
    with patch.object(quant_engine.QuantEngine, "get_bbands_position_desc",
                      return_value=FIXED_POS_DESC):
        engine = quant_engine.QuantEngine.__new__(quant_engine.QuantEngine)
        pos = engine.get_bbands_position_desc(_make_ohlcv(SCORE_DF_LEN))
    assert pos == FIXED_POS_DESC
    entries = [
        _entry("signal_records_bottom", {"pos_desc": pos, "case": "macd_bottom_60"},
               {"signals": _truth_signal_records(_macd_df("macd_bottom_60"), pos, False)},
               "quant_engine.py:659-670 / :785-787"),
        _entry("signal_records_short", {"pos_desc": pos, "case": "macd_short_59"},
               {"signals": _truth_signal_records(_macd_df("macd_short_59"), pos, False)},
               "quant_engine.py:659 / quant_indicators.py:57-58"),
        _entry("signal_records_sorted", {"pos_desc": pos, "case": "macd_bottom_60+top"},
               {"signals": _truth_signal_records(_macd_df("macd_bottom_60"), pos, True)},
               "quant_engine.py:785-787（order 排序；输入为两条真源常量信号）"),
    ]
    _write("signal_records", entries)


def gen_push_decisions() -> None:
    cfg = {"quant_alert_cooldown": 1800, "quant_alert_score_threshold": 2}
    specs = [
        ("push_new_signal", None, 3),
        ("push_cooldown_small_diff", {"last_score": 3, "last_push_ts": 1000.0}, 3),
        ("push_cooldown_score_changed", {"last_score": 3, "last_push_ts": 1000.0}, 5),
        ("push_cooldown_ended", {"last_score": 3, "last_push_ts": -800.0}, 3),
    ]
    entries = []
    fn = quant_worker.QuantWorker._should_push_signal
    for case, state, score in specs:
        worker = types.SimpleNamespace(
            config=dict(cfg),
            _signal_states={} if state is None else {("sh600519", "MACD底背离"): dict(state)},
            _lock=threading.Lock(),
        )
        with patch.object(quant_worker.time, "time", return_value=NOW_EPOCH):
            allow, reason = fn(worker, "sh600519", "MACD底背离", score)
        placeholder = worker._signal_states.get(("sh600519", "MACD底背离")) if allow else None
        entries.append(_entry(
            case,
            {"state": state, "score": score, "now": NOW_EPOCH, "config": cfg},
            {"allow": allow, "reason_text": reason, "placeholder": placeholder},
            "quant_worker.py:804-852",
        ))
    _write("push_decisions", entries)


def _cache_output(data: dict, now: float, expiry: float) -> dict:
    last, states, expired = signal_cache.parse_cache_payload(data, now, expiry)
    skipped = sum(1 for k in data if len(str(k).split(signal_cache.KEY_SEPARATOR)) != 2)
    return {
        "last_signal_time": [[[k[0], k[1]], v] for k, v in sorted(last.items())],
        "signal_states": [[[k[0], k[1]], s] for k, s in sorted(states.items())],
        "expired_count": expired,
        "skipped_bad_keys": skipped,
    }


def gen_cache_parse() -> None:
    expiry = float(quant_worker.SIGNAL_CACHE_EXPIRY_SECONDS)
    specs = [
        ("cache_new_format",
         {"sh600519::MACD底背离": {"last_score": 3, "last_push_ts": 900.0}},
         NOW_EPOCH, expiry,
         {"data_keys": ["sh600519::MACD底背离"], "note": "新格式状态对象"}),
        ("cache_legacy_timestamp",
         {"sh600519::MACD底背离": 900.0},
         NOW_EPOCH, expiry,
         {"data_keys": ["sh600519::MACD底背离"], "note": "旧格式裸时间戳"}),
        ("cache_bad_key",
         {"good": 900.0, "a::b::c": 900.0, "ok::key": 900.0},
         NOW_EPOCH, expiry,
         {"data_keys": ["good", "a::b::c", "ok::key"], "note": "split('::') != 2 段跳过"}),
        ("cache_non_finite",
         {"a::nan": float("nan"), "b::inf": float("inf"),
          "c::str": "oops", "d::ok": 900.0},
         NOW_EPOCH, expiry,
         {"data_keys": ["a::nan", "b::inf", "c::str", "d::ok"],
          "note": "NaN/Inf/字符串为非法时间戳；Rust 侧 JSON 无 NaN 字面量，用非数值类型等价验证"}),
        ("cache_expiry_strictly_greater",
         {"a::exact": 13600.0, "b::over": 13599.0},
         100000.0, expiry,
         {"now": 100000.0, "note": "now-v == 86400 保留、86401 剔除（严格大于）"}),
        ("cache_24h_sliding",
         {"a::cross_day": 1600.0, "b::old": 1599.0},
         88000.0, expiry,
         {"now": 88000.0, "note": "跨自然日但 elapsed < 86400 保留，不按自然日清零（Q-D）"}),
    ]
    entries = []
    for case, data, now, exp, inp in specs:
        entries.append(_entry(
            case, inp, _cache_output(data, now, exp),
            "signal_cache.py:20-64 / quant_worker.py:45",
        ))
    _write("cache_parse", entries)


def gen_merge_signals() -> None:
    """Q-23 Round 1：真源两个同名/近名函数语义已拆开，补齐 history 非空覆盖缺口。

    - `format_history_text`（:14-20）→「今日轨迹」（merge_signals_text 的 :104-115 追加它）；
    - `format_backtest_stats`（:35-42）→「历史复盘」（含 total_signals >= 3 门槛与三档 icon）。
    所有条目均为 Python 真源函数真实调用，不再由 `history_list=None` 掩盖差异。
    """
    p_info = {"price": 1800.5, "pct": 1.2}
    audit = {"label": "🟢 优质 ROE稳定", "reasons": [], "score_offset": 0}
    signals_data = [
        {"sig_name": C.SIGNAL_MACD_BOTTOM, "score": 3, "audit": audit, "p_info": p_info},
        {"sig_name": C.SIGNAL_OBV_ACCUM, "score": 2,
         "audit": {"label": "[财务稳健]", "reasons": [], "score_offset": 0},
         "p_info": p_info},
    ]
    # 6 条固定「今日轨迹」→ 真源 `[-5:]` 截断到后 5 条（无 np.random / 无时钟）。
    history_list = [
        {"time": "09:35", "name": C.SIGNAL_MACD_BOTTOM},
        {"time": "10:02", "name": C.SIGNAL_KDJ_GOLDEN},
        {"time": "10:47", "name": C.SIGNAL_OBV_ACCUM},
        {"time": "11:05", "name": C.SIGNAL_EMA_GOLDEN},
        {"time": "11:20", "name": C.SIGNAL_RSRS_STRONG},
        {"time": "11:31", "name": C.SIGNAL_VOL_PRICE_BOTTOM},
    ]
    stats_ok = {"total_signals": 3, "win_rate": 0.62, "avg_profit": 0.123}
    stats_bolt = {"total_signals": 3, "win_rate": 0.50, "avg_profit": 0.05}
    stats_warn = {"total_signals": 3, "win_rate": 0.30, "avg_profit": -0.02}
    stats_below = {"total_signals": 2, "win_rate": 0.62, "avg_profit": 0.123}

    merged = alert_text.merge_signals_text("sh600519", "贵州茅台", signals_data, None)
    empty = alert_text.merge_signals_text("sh600519", "贵州茅台", [], None)
    merged_with_history = alert_text.merge_signals_text(
        "sh600519", "贵州茅台", signals_data, history_list
    )
    today_track = alert_text.format_history_text(history_list)
    today_track_empty = alert_text.format_history_text([])

    entries = [
        _entry("merge_two_signals", {"signals_data": signals_data, "history_list": None},
               {"merged": merged}, "alert_text.py:45-123"),
        _entry("merge_empty", {"signals_data": [], "history_list": None},
               {"merged": empty}, "alert_text.py:60-61"),
        _entry("history_text_nonempty", {"stats": stats_ok},
               {"text": alert_text.format_backtest_stats(stats_ok)},
               "alert_text.py:35-42"),
        # ↓ Q-23 Round 1 新增 6 条：history 非空分支 + 今日轨迹 + 三档 icon / 门槛
        _entry("today_track_nonempty", {"history_list": history_list},
               {"text": today_track}, "alert_text.py:14-20"),
        _entry("today_track_empty", {"history_list": []},
               {"text": today_track_empty}, "alert_text.py:14-20"),
        _entry("merge_with_history",
               {"signals_data": signals_data, "history_list": history_list},
               {"merged": merged_with_history}, "alert_text.py:45-123 / :104-115"),
        _entry("backtest_stats_icon_bolt", {"stats": stats_bolt},
               {"text": alert_text.format_backtest_stats(stats_bolt)},
               "alert_text.py:35-42"),
        _entry("backtest_stats_icon_warn", {"stats": stats_warn},
               {"text": alert_text.format_backtest_stats(stats_warn)},
               "alert_text.py:35-42"),
        _entry("backtest_stats_below_threshold", {"stats": stats_below},
               {"text": alert_text.format_backtest_stats(stats_below)},
               "alert_text.py:35-42"),
    ]
    _write("merge_signals", entries)


def _infer_skip_reason(now_dt, marker: str, times: list[str], triggered) -> str | None:
    """真源 `check_and_trigger_reports` 未触发时只 return/continue、无返回值；
    `ReportSkipReason` 是 Rust 新增枚举。此处按真源分支逐条转录（truth_ref
    `quant_worker.py:233-270`），并用可观测行为（triggers / marker 未变）交叉校验。
    """
    if triggered is not None:
        return None
    today = now_dt.strftime("%Y-%m-%d")
    if now_dt.weekday() >= 5:                                  # :233-235
        return "weekend"
    if marker and str(marker).split("_", 1)[0] > today:        # :237-241
        return "future_marker"
    for t in times:
        try:
            hh, mm = t.split(":")
            target = now_dt.replace(hour=int(hh), minute=int(mm), second=0, microsecond=0)
        except Exception:
            return "invalid_time_config"                       # :253-255
        if now_dt < target or now_dt > target + _datetime.timedelta(minutes=30):
            continue                                           # :257
        report_type = "morning" if int(hh) < 13 else "afternoon"  # :261
        if marker == f"{today}_{report_type}":                 # :263-264
            return "already_generated"
    return "outside_window"                                    # :257


def gen_report_triggers() -> None:
    class FakeDateTime:
        fixed = _datetime.datetime(2026, 11, 6, 11, 35, 0)

        @classmethod
        def now(cls):
            return cls.fixed

    fn = quant_worker.QuantWorker.check_and_trigger_reports
    times = ["11:35", "15:05"]
    specs = [
        ("report_1135_morning", "2026-11-06 11:35:00", ""),
        ("report_1505_afternoon", "2026-11-06 15:05:00", ""),
        ("report_1535_right_boundary", "2026-11-06 15:35:00", ""),
        ("report_1536_outside", "2026-11-06 15:36:00", ""),
        ("report_weekend", "2026-11-07 11:35:00", ""),
        ("report_already_generated", "2026-11-06 11:35:00", "2026-11-06_morning"),
        ("report_future_marker", "2026-11-06 11:35:00", "2026-11-07_morning"),
    ]
    entries = []
    for case, now_text, marker in specs:
        triggers: list[str] = []
        worker = types.SimpleNamespace(
            config={"report_trigger_window_minutes": 30, "daily_report_times": list(times)},
            _last_report_date=marker,
            _daily_report_times=list(times),
            generate_daily_summary_report=lambda rt: triggers.append(rt),
            daily_report_ready=types.SimpleNamespace(emit=lambda rt: None),
        )
        FakeDateTime.fixed = _datetime.datetime.strptime(now_text, "%Y-%m-%d %H:%M:%S")
        with patch("datetime.datetime", FakeDateTime):
            fn(worker)
        triggered = triggers[0] if triggers else None
        report_key = worker._last_report_date if triggers else None
        # 未触发时真源绝不改 marker（可观测交叉校验）
        if triggered is None:
            assert worker._last_report_date == marker, f"{case} 未触发却改了 marker"
        skip = _infer_skip_reason(FakeDateTime.fixed, marker, times, triggered)
        entries.append(_entry(
            case,
            {"now": now_text, "report_times": times, "window_minutes": 30,
             "last_report_marker": marker or None},
            {
                "triggered": triggered,
                "report_key": report_key,
                "skip_reason": skip,
                "next_marker": report_key,
            },
            "quant_worker.py:220-272",
        ))
    _write("report_triggers", entries)


def write_fixture() -> None:
    """固定输入一次性写入 fixture.json，供 gen 脚本与 Rust 集成测试读同一份。"""
    cases: dict[str, dict] = {}
    for case in ["macd_bottom_60", "macd_top_60", "macd_short_59",
                 "macd_latest_fail", "macd_price_a_zero", "macd_hist_a_zero"]:
        df = _macd_df(case)
        cases[case] = {
            "closes": df["close"].tolist(),
            "hist": df["MACDh_12_26_9"].tolist(),
        }
    for case in ["vol_const", "vol_pulse", "vol_exact_2x", "vol_avg_zero"]:
        cases[case] = {"volumes": _volume_series(case)}
    payload = {
        "source": "python_truth",
        "pos_desc": FIXED_POS_DESC,
        "window": WINDOW,
        "lookback": LOOKBACK,
        "score_df_len": SCORE_DF_LEN,
        "now_epoch": NOW_EPOCH,
        "now_cn": NOW_CN,
        "signal_names": list(SIGNAL_NAMES_12),
        "cases": cases,
    }
    path = OUT / "fixture.json"
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"  [fixture] {path.name}: pos_desc={FIXED_POS_DESC!r}, {len(cases)} 个 case")


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    print(f"真源根：{STOCK_ROOT}")
    print(f"输出目录：{OUT}")
    # 捕获真源 warning/error：任何静默吞异常 / 非法配置都会留痕（§8.6）。
    with patch.object(app_logger, "warning", side_effect=_record("WARNING")), \
         patch.object(app_logger, "error", side_effect=_record("ERROR")):
        gen_signal_names()
        gen_macd_bottom()
        gen_macd_top()
        gen_macd_none()
        gen_divergence_text()
        gen_volume_pulse()
        gen_intensity_score()
        gen_signal_records()
        gen_push_decisions()
        gen_cache_parse()
        gen_merge_signals()
        gen_report_triggers()
        write_fixture()

    if CAPTURED_WARNINGS:
        print("[FATAL] 真源产生 WARNING/ERROR（疑似静默吞异常 / 假 golden）：",
              file=sys.stderr)
        for line in CAPTURED_WARNINGS:
            print(f"  {line}", file=sys.stderr)
        return 1

    # 校验 12 类 golden 全部生成、每条都带 source / truth_ref / no_swallowed_exception。
    expected = [
        "signal_names", "macd_bottom", "macd_top", "macd_none", "divergence_text",
        "volume_pulse", "intensity_score", "signal_records", "push_decisions",
        "cache_parse", "merge_signals", "report_triggers",
    ]
    total = 0
    for category in expected:
        path = OUT / f"{category}.json"
        if not path.exists():
            print(f"[FATAL] 缺少 golden 文件 {path}", file=sys.stderr)
            return 1
        payload = json.loads(path.read_text(encoding="utf-8"))
        assert payload["source"] == "python_truth"
        for entry in payload["cases"]:
            assert entry["source"] == "python_truth", f"{category}.{entry['case']} 来源标记缺失"
            assert entry["truth_ref"], f"{category}.{entry['case']} 缺 truth_ref"
            assert entry["no_swallowed_exception"] is True
            total += 1
    print(f"[OK] 12 类 golden 全生成，共 {total} 条；captured_warnings=0；真源真实 import 无 fallback")
    return 0


if __name__ == "__main__":
    sys.exit(main())
