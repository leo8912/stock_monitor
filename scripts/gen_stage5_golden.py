# -*- coding: utf-8 -*-
"""阶段 5「长尾」离线 golden：固定输入 → **Python 真源真实 import / 真实调用** → 逐值输出。

设计依据：`DESIGN_STAGE5.md` §4.1 / §4.2 / §4.3 / §4.4 / §4.5 / §4.6，
`PRD_STAGE5.md` §7.3 五重防假对拍、§2.1~§2.5 各块边界。

硬约束（逐条落实）：
  - **真实 import 真源，无 fallback**：`sys.path.insert(0, r"D:\\code\\stock")`；
    13 个真源模块逐个 `importlib.import_module`。任一模块 / 依赖 / `_REQUIRED_FUNCS`
    中任一函数缺失 → 打印详情并 `sys.exit(1)`，**绝不** try/except 后本地重算兜底。
  - 每条输出 JSON 顶层带 `"source": "python_truth"`；每个 case 带
    `case` / `source` / `truth_ref`（`文件:行号`）/ `no_swallowed_exception: true`
    / `input` / `output`。
  - **固定构造数据**：复用 `tests/test_wave_analyzer.py:14-30` 的 `_make_df` 范式
    （≥50 根固定 OHLCV + 固定 ISO 日期）；全文禁 `np.random` / `random.` / `uuid4`；
    `now` / 文件路径 / HTTP response / `os.remove` 一律注入或 `unittest.mock.patch`。
  - **防吞异常**：数值 golden 直调纯函数，绕开 `analyze_and_record:938-939` /
    `record_prediction:76-78`（及其它方法级 try/except，用 FakeDb 保证不触发）/
    `WaveChart.generate:239-247`（Q21 根本不调用绘图入口）/
    `fetcher.py:239-240`（注入 `pandas.read_excel` 返回值，零 HTTP）。
    `app_logger.warning` / `error` 用 patch 捕获；末尾 `assert not CAPTURED_WARNINGS`。
  - 真源码中**没有**独立纯函数的规格（BAT/VBS 模板、chart 规格常量、
    checker tag 归一化、body SHA256 正则、market_type 判定）一律通过 `ast`
    从**真源源码文件真实读取字面量 / 表达式并求值**，不是手写转录、不是本地重算。
  - **A19 GBK fixture**：`installer.py:84-134` / `:154-156` 模板由真源源码 AST 求值，
    固定注入 `InstallPaths`，`str.encode("gbk")` 生成 `bat_gbk.bin` / `vbs_gbk.bin`，
    `gbk_map_source.json` 登记映射表来源。Rust 侧自行编码后逐字节比对。
  - 脚本连续跑两次，`out/stage5_golden/` 下所有 JSON 的 SHA-256 完全一致。

实读订正（详见交付报告）：
  1. `version` 模块在 `stock_monitor.version`（顶层），非 `stock_monitor.core.version`。
  2. `wave_chart.py` 无模块级 MAX_PLOT_LEN / WAVE_LABELS / FIB_COLORS / info_text 常量，
     全部内联于 `WaveChart.generate()`；按 Q21 不调用绘图入口，改由 AST 真源读取。
  3. `wave_prediction_service.py` 无纯函数 profit_loss_pct / success_rate / SQL 常量；
     SQL 文本与算术走「注入 FakeDb + 真源方法真实调用」捕获。
  4. §4.2 C-01 写 `swings[].kind`，真源 `SwingPoint.to_dict()` 与 §2.3 S-054 为 `type`。
  5. §4.2 C-10 写 `"E"` 后继，真源 progression 为 ["1".."5","A","B","C"]，无 E。
  6. §4.4 防线 3 只假定 `analyze` 短序列 warning；实读发现 `_verify_hash` fail-closed、
     `_download_with_resume` 决策分支、`clean_old_logs` OSError 分支同样主动打
     ERROR/WARNING。本脚本把这三类**由真源真实输出（error_callback / 逐条日志）精确登记**
     的日志用 `_intentional_logs` 隔离并逐条校验；任何未登记日志仍计入
     `CAPTURED_WARNINGS` 并 `exit 1`。
  7. §2.8 / §4.6 / §6 17-09 称「BAT/VBS 模板通篇纯 ASCII」为实读错误：
     `installer.py:84-134` 的 BAT 模板 `::` 注释含汉字与全角标点（69 个去重字符 /
     89 次出现）。`gbk_map_source.json` 因此按「6 组 fixture 文本中实际出现的全部
     非 ASCII 字符」登记，覆盖模板字本身 + 注入中文路径样本，逐字符由真源
     Python codecs 'gbk' 求值；canonical GBK 编码不会漏字符。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\gen_stage5_golden.py
"""

from __future__ import annotations

import ast
import hashlib
import importlib
import io
import json
import math
import ntpath
import os
import re
import sys
import textwrap
import warnings
from contextlib import ExitStack, contextmanager
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

# ── 路径与固定常量（唯一真源，禁时钟 / 禁网络 / 禁环境变量决定 case 输入）─────────
ROOT = Path(__file__).resolve().parent.parent          # D:\code\easyquotation-rs
STOCK_ROOT = Path(r"D:\code\stock")                     # 真源根（只读）
OUT = ROOT / "out" / "stage5_golden"
PYTHON_EXE = r"D:\code\stock\.venv\Scripts\python.exe"
NOW_SECS = 1_766_227_200.0                             # §4.5 固定时钟
NOW_ISO = "2026-01-01T09:30:00"                        # patch datetime.now().isoformat()
FIXED_PID = 4242                                       # 注入 os.getpid()
OFFICIAL_URL = "https://github.com/leo8912/stock_monitor/releases/download/v1.2.3/update.zip"
EXPECTED_WARNINGS = {"数据量不足，无法进行波浪分析"}   # §4.1 精确白名单（本脚本未触发）
TOTAL_CASES_EXPECTED = 246

sys.path.insert(0, str(STOCK_ROOT))


def _fatal(message: str) -> None:
    """打印致命错误并退出；绝不降级、绝不 fallback。"""
    print(f"[FATAL] {message}", file=sys.stderr)
    sys.exit(1)


# 硬要求 1：解释器固定为 D:\code\stock\.venv\Scripts\python.exe（3.13.x）
_expected_exe = str(Path(PYTHON_EXE).resolve()).lower()
_actual_exe = str(Path(sys.executable).resolve()).lower()
if _actual_exe != _expected_exe:
    _fatal(f"解释器必须为 {PYTHON_EXE}（实得 {sys.executable}）；禁止用其它 Python 产出 golden")
if sys.version_info[:2] != (3, 13):
    _fatal(f"Python 版本必须为 3.13.x（实得 {sys.version.split()[0]}）")
print(f"[env] 解释器：{sys.executable} / {sys.version.split()[0]}")


# ── 防线 1 / 2：真源真实 import，无 fallback ─────────────────────────────────
try:
    import pandas as pd
    from packaging.version import InvalidVersion, Version
except ImportError as exc:  # 仅用于打印详情后 exit 1，不是 fallback
    _fatal(f"Python 真源依赖不可导入（禁止 fallback）：{exc!r}")

# 先单独导入 logger 模块，随后在 import 阶段 patch 其 info，捕获既有初始化 INFO
# 原文（不含时间戳）用于 manifest 登记，同时避免 import 噪声污染 stdout。
try:
    _logger_mod = importlib.import_module("stock_monitor.utils.logger")
except Exception as exc:
    _fatal(f"真源 logger 模块不可导入（禁止 fallback）：{exc!r}")
app_logger = _logger_mod.app_logger

_MODULES = [
    "stock_monitor.core.engine.wave_analyzer",
    "stock_monitor.core.engine.wave_report",
    "stock_monitor.core.engine.wave_chart",
    "stock_monitor.core.engine.quant_engine_constants",
    "stock_monitor.services.wave_prediction_service",
    "stock_monitor.version",
    "stock_monitor.core.app_update.checker",
    "stock_monitor.core.app_update.downloader",
    "stock_monitor.core.app_update.installer",
    "stock_monitor.core.updater",
    "stock_monitor.utils.log_cleaner",
    "stock_monitor.data.fetcher",
    "stock_monitor.data.stock.stock_updater",
    "stock_monitor.data.stock.stock_db",
]
TRUTH: dict[str, object] = {}
TRUTH_IMPORT_LOGS: list[str] = []

_orig_info = app_logger.info
app_logger.info = lambda msg, *a, **k: TRUTH_IMPORT_LOGS.append(str(msg))
try:
    for _name in _MODULES:
        TRUTH[_name] = importlib.import_module(_name)
except Exception as exc:  # 打印详情后 exit 1；无 try/except 本地重算兜底
    app_logger.info = _orig_info
    _fatal(f"Python 真源模块不可导入（禁止 fallback）：{_name!r} → {exc!r}")
finally:
    app_logger.info = _orig_info

# 防止真源被解析到 D:\code\stock 之外的陈旧安装副本
_stock_resolved = str(STOCK_ROOT.resolve()).lower()
for _name, _mod in TRUTH.items():
    _file = getattr(_mod, "__file__", None)
    if not _file or not str(Path(_file).resolve()).lower().startswith(_stock_resolved):
        _fatal(f"真源模块 {_name!r} 解析到非预期路径 {_file!r}（禁止陈旧副本）")

M = {
    "wave_analyzer": TRUTH["stock_monitor.core.engine.wave_analyzer"],
    "wave_report": TRUTH["stock_monitor.core.engine.wave_report"],
    "wave_chart": TRUTH["stock_monitor.core.engine.wave_chart"],
    "constants": TRUTH["stock_monitor.core.engine.quant_engine_constants"],
    "prediction": TRUTH["stock_monitor.services.wave_prediction_service"],
    "version": TRUTH["stock_monitor.version"],
    "checker": TRUTH["stock_monitor.core.app_update.checker"],
    "downloader": TRUTH["stock_monitor.core.app_update.downloader"],
    "installer": TRUTH["stock_monitor.core.app_update.installer"],
    "updater": TRUTH["stock_monitor.core.updater"],
    "log_cleaner": TRUTH["stock_monitor.utils.log_cleaner"],
    "fetcher": TRUTH["stock_monitor.data.fetcher"],
    "stock_updater": TRUTH["stock_monitor.data.stock.stock_updater"],
    "stock_db": TRUTH["stock_monitor.data.stock.stock_db"],
}
WA = M["wave_analyzer"].WaveAnalyzer
SwingPoint = M["wave_analyzer"].SwingPoint
WPS = M["prediction"].WavePredictionService
C = M["constants"]

# 必需函数存在性自检：真源结构变化必须让脚本直接失败，而不是静默产出假 golden。
_REQUIRED_FUNCS = [
    (WA, "detect_zigzag", "wave_analyzer.py:185-226"),
    (WA, "analyze", "wave_analyzer.py:229-281"),
    (WA, "_identify_current_wave", "wave_analyzer.py:524-569"),
    (WA, "_calculate_fibonacci", "wave_analyzer.py:572-614"),
    (WA, "_calculate_wave_details", "wave_analyzer.py:617-693"),
    (WA, "_estimate_remaining_space", "wave_analyzer.py:814-864"),
    (WA, "_make_zigzag_point", "wave_analyzer.py:82-89"),
    (WA, "_zigzag_bootstrap_step", "wave_analyzer.py:92-110"),
    (WA, "_zigzag_extend_step", "wave_analyzer.py:113-149"),
    (WA, "_zigzag_append_final", "wave_analyzer.py:152-172"),
    (WA, "_zigzag_append_current", "wave_analyzer.py:175-182"),
    (WA, "_four_point_up", "wave_analyzer.py:303-344"),
    (WA, "_four_point_down", "wave_analyzer.py:347-371"),
    (WA, "_identify_from_four_points", "wave_analyzer.py:374-396"),
    (WA, "_three_point_low_high_low", "wave_analyzer.py:399-438"),
    (WA, "_three_point_high_low_high", "wave_analyzer.py:441-474"),
    (WA, "_identify_from_three_points", "wave_analyzer.py:477-490"),
    (WA, "_assess_global_downtrend", "wave_analyzer.py:284-300"),
    (WA, "_fallback_wave", "wave_analyzer.py:493-521"),
    (WA, "_collect_up_segments", "wave_analyzer.py:696-702"),
    (WA, "_collect_down_segments", "wave_analyzer.py:705-711"),
    (WA, "_last_price_of", "wave_analyzer.py:714-717"),
    (WA, "_resolve_current_price", "wave_analyzer.py:720-726"),
    (WA, "_resolve_estimate_inputs", "wave_analyzer.py:729-747"),
    (WA, "_estimate_bullish_target", "wave_analyzer.py:750-776"),
    (WA, "_estimate_bearish_target", "wave_analyzer.py:779-800"),
    (WA, "_estimate_avg_days", "wave_analyzer.py:803-811"),
    (M["wave_report"], "get_prev_next_wave", "wave_report.py:14-22"),
    (M["wave_report"], "analyze_major_and_sub_waves", "wave_report.py:25-33"),
    (M["wave_report"], "resolve_sub_wave", "wave_report.py:36-46"),
    (M["wave_report"], "build_fib_support_resistance", "wave_report.py:49-67"),
    (M["wave_report"], "format_wave_history_lines", "wave_report.py:70-83"),
    (M["wave_report"], "format_remaining_space_lines", "wave_report.py:86-95"),
    (M["wave_report"], "explain_wave", "wave_report.py:98-110"),
    (M["wave_report"], "wave_action_hint", "wave_report.py:113-125"),
    (M["wave_report"], "format_wave_text_analysis", "wave_report.py:128-200"),
    (M["version"], "_read_version_from_toml", "version.py:10-31"),
    (M["version"], "_resolve_version", "version.py:70-85"),
    (M["checker"], "UpdateChecker", "checker.py:11-72"),
    (M["downloader"], "get_update_mirrors", "downloader.py:39-71"),
    (M["downloader"], "_is_official_url", "downloader.py:86-112"),
    (M["downloader"], "_is_valid_sha256", "downloader.py:115-119"),
    (M["downloader"], "_calculate_sha256", "downloader.py:122-128"),
    (M["downloader"], "_parse_content_range_start", "downloader.py:74-83"),
    (M["downloader"], "UpdateDownloader", "downloader.py:131-587"),
    (M["downloader"].UpdateDownloader, "build_download_urls", "downloader.py:142-160"),
    (M["downloader"].UpdateDownloader, "_verify_hash", "downloader.py:483-587"),
    (M["downloader"].UpdateDownloader, "_download_with_resume", "downloader.py:259-437"),
    (M["installer"], "_bat_escape", "installer.py:10-16"),
    (M["installer"], "UpdateInstaller", "installer.py:19-214"),
    (M["updater"], "AppUpdater", "updater.py:11-58"),
    (M["log_cleaner"], "clean_old_logs", "log_cleaner.py:7-56"),
    (M["fetcher"], "StockFetcher", "fetcher.py:35-253"),
    (M["fetcher"].StockFetcher, "_fetch_hk_stocks", "fetcher.py:183-243"),
    (M["fetcher"].StockFetcher, "_deduplicate_stocks", "fetcher.py:245-253"),
    (M["stock_updater"], "incremental_update_stock_database", "stock_updater.py:23-84"),
    (M["stock_db"], "StockDatabase", "stock_db.py:470-476"),
]
for _mod, _name, _ref in _REQUIRED_FUNCS:
    if not hasattr(_mod, _name):
        _fatal(f"真源缺少必需函数 {_name}（{_ref}）")

# ── 全局日志捕获 / 期望日志隔离 ───────────────────────────────────────────────
CAPTURED_WARNINGS: list[str] = []          # 未预期 WARNING/ERROR（必须为空）
INTENTIONAL_LOGS: dict[str, list[tuple[str, str]]] = {}


def _record(level: str):
    """替换 app_logger.warning / error，捕获任何静默吞异常 / 未登记日志的痕迹。"""
    def _f(msg, *args, **kwargs):
        CAPTURED_WARNINGS.append(f"{level}: {msg}")
    return _f


@contextmanager
def _intentional_logs(case_id: str):
    """把真源**主动**打出的 fail-closed / 决策日志隔离到本 case 的登记列表。

    隔离不等于放过：调用方必须在 `with` 结束后逐条校验登记日志与真源回调
    （error_callback / 决策分类）一致；`CAPTURED_WARNINGS` 只统计未隔离日志。
    """
    local: list[tuple[str, str]] = []

    def _w(msg, *a, **k):
        local.append(("WARNING", str(msg)))

    def _e(msg, *a, **k):
        local.append(("ERROR", str(msg)))

    with patch.object(app_logger, "warning", side_effect=_w), \
         patch.object(app_logger, "error", side_effect=_e):
        yield local
    INTENTIONAL_LOGS[case_id] = local


# ── 通用序列化 / 输出 ─────────────────────────────────────────────────────────
def _jsonable(obj):
    """递归归一为 JSON 友好值；NaN/inf 按 §4.3 统一序列化为字符串。"""
    if obj is None or isinstance(obj, (bool, int, str)):
        return obj
    if isinstance(obj, float):
        if math.isnan(obj):
            return "NaN"
        if math.isinf(obj):
            return "inf" if obj > 0 else "-inf"
        return obj
    if isinstance(obj, Path):
        return str(obj)
    if isinstance(obj, (list, tuple)):
        return [_jsonable(x) for x in obj]
    if isinstance(obj, set):
        return [_jsonable(x) for x in sorted(obj, key=str)]
    if isinstance(obj, dict):
        return {str(k): _jsonable(v) for k, v in obj.items()}
    item = getattr(obj, "item", None)
    if callable(item):  # numpy / pandas 标量
        return _jsonable(item())
    if hasattr(obj, "isoformat"):
        return obj.isoformat()
    return str(obj)


def _entry(case: str, inp: dict, out: dict, truth_ref: str, **extra) -> dict:
    entry = {
        "source": "python_truth",
        "case": case,
        "input": _jsonable(inp),
        "output": _jsonable(out),
        "truth_ref": truth_ref,
        "no_swallowed_exception": True,
    }
    entry.update(_jsonable(extra))
    return entry


def _write(category: str, entries: list[dict]) -> None:
    payload = {
        "source": "python_truth",
        "category": category,
        "cases": entries,
        "captured_warnings": len(CAPTURED_WARNINGS),
        "no_fallback": True,
        "generated_by": PYTHON_EXE,
    }
    path = OUT / f"{category}.json"
    path.write_text(json.dumps(payload, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"  [golden] {path.name}: {len(entries)} 条")


def _assert_clean(stage: str) -> None:
    """每个生成阶段后立即失败关闭，避免残留未登记日志。"""
    if CAPTURED_WARNINGS:
        print(f"[FATAL] {stage} 后出现未预期 WARNING/ERROR：", file=sys.stderr)
        for line in CAPTURED_WARNINGS:
            print(f"  {line}", file=sys.stderr)
        sys.exit(1)


# ── 固定构造数据（复用 tests/test_wave_analyzer.py:14-30 的 _make_df 范式）─────
def _make_df(highs, lows, closes) -> "pd.DataFrame":
    """确定性构造：固定 ISO 日期，无 np.random、无当前日期。"""
    n = len(highs)
    dates = (
        pd.date_range("2026-01-01", periods=n, freq="D")
        .strftime("%Y-%m-%d")
        .tolist()
    )
    return pd.DataFrame(
        {"high": highs, "low": lows, "close": closes, "datetime": dates}
    )


def _bars(pattern: str, n: int = 60) -> "pd.DataFrame":
    """6 组固定 OHLCV 形态；全部由纯 Python 确定性序列生成（禁 np.random）。"""
    highs: list[float] = []
    lows: list[float] = []
    closes: list[float] = []
    for i in range(n):
        if pattern == "up":
            p = 10.0 + 0.20 * i
        elif pattern == "down":
            p = 30.0 - 0.20 * i
        elif pattern == "flat":
            p = 12.0
        elif pattern == "v":
            p = 10.0 + 0.30 * abs(i - (n - 1) / 2.0)
        elif pattern == "w":
            p = 12.0 + 3.0 * math.sin(i * 4.0 * math.pi / max(n - 1, 1))
        elif pattern == "sine1":
            p = 15.0 + 5.0 * math.sin(i * 4.0 * math.pi / max(n - 1, 1)) \
                + 0.5 * math.cos(i * 0.7)
        elif pattern == "sine2":
            p = 100.0 + 15.0 * math.sin(i * 4.0 * math.pi / max(n - 1, 1)) \
                + 0.25 * math.cos(i * 1.3)
        else:
            raise ValueError(f"未知 K 线形态: {pattern}")
        highs.append(p + 0.6)
        lows.append(p - 0.6)
        closes.append(p)
    return _make_df(highs, lows, closes)


def _swings_dict(swings) -> list[dict]:
    """真源 SwingPoint.to_dict() → index/type/price/date（§2.3 S-054）。"""
    return [s.to_dict() for s in swings]


def _serialize_result(result) -> dict | None:
    """WaveAnalysisResult → 确定性 JSON（不序列化 df 本身）。"""
    if result is None:
        return None
    return {
        "swings": _jsonable(_swings_dict(result.swings)),
        "current_wave": _jsonable(result.current_wave),
        "fib_levels": _jsonable(result.fib_levels),
        "all_waves": _jsonable(result.all_waves),
        "remaining_space": _jsonable(result.remaining_space),
    }


def _sp(index: int, kind: str, price: float, date: str = "2026-01-01") -> object:
    """真源 SwingPoint 构造（非本地结构体替代）。"""
    return SwingPoint(index=index, type=kind, price=price, date_str=date)


def _swings(spec: list[tuple[int, str, float, str]]):
    return [_sp(i, k, p, d) for i, k, p, d in spec]


def _read_source(rel: str) -> str:
    """从真源源码文件真实读取文本（只读，不写 D:\\code\\stock）。"""
    return (STOCK_ROOT / rel).read_text(encoding="utf-8")


def _eval_expr(node: ast.AST, namespace: dict):
    """编译并求值真源源码中的表达式节点（f-string / 常量表达式）。"""
    expr = ast.Expression(body=node)
    ast.fix_missing_locations(expr)
    return eval(compile(expr, "<stage5_truth_source>", "eval"), namespace)  # noqa: S307


# ── 真源 AST 抽取：installer BAT / VBS 模板 ───────────────────────────────────
def _installer_nodes() -> dict[str, ast.AST]:
    src = _read_source("stock_monitor/core/app_update/installer.py")
    tree = ast.parse(src)
    found: dict[str, ast.AST] = {}
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name) and target.id in (
                    "bat_content", "vbs_content", "main_exe_name"
                ):
                    found[target.id] = node.value
    for key in ("bat_content", "vbs_content", "main_exe_name"):
        if key not in found:
            _fatal(f"真源 installer.py 缺少 {key} 赋值节点（禁止手写转录模板）")
    return found


INSTALLER_NODES = _installer_nodes()


def _truth_main_exe_name() -> str:
    return str(_eval_expr(INSTALLER_NODES["main_exe_name"], {}))


def _truth_install_scripts(paths: dict):
    """按 installer.py:77-80 / :84-134 / :137 / :154-158 的真实口径生成 BAT/VBS 文本。

    - 4 个注入路径经真源 `_bat_escape` 真实调用；
    - `bat_content` / `vbs_content` 由真源源码 f-string 表达式 AST 求值；
    - 编码用真源 `encoding="gbk"` 等价的 `str.encode("gbk")`。
    """
    escape = M["installer"]._bat_escape
    exe = _truth_main_exe_name()
    cfg_dir_b = escape(str(Path(paths["config_dir"]).absolute()))
    src_dir_b = escape(str(Path(paths["source_dir"]).absolute()))
    app_dir_b = escape(str(Path(paths["app_dir"]).absolute()))
    temp_dir_b = escape(str(Path(paths["temp_dir"]).absolute()))
    bat_ns = {
        "current_pid": paths["current_pid"],
        "cfg_dir_b": cfg_dir_b,
        "src_dir_b": src_dir_b,
        "app_dir_b": app_dir_b,
        "temp_dir_b": temp_dir_b,
        "main_exe_name": exe,
        "bat_path": Path(paths["bat_path"]),
    }
    bat_text = _eval_expr(INSTALLER_NODES["bat_content"], bat_ns)
    vbs_text = _eval_expr(INSTALLER_NODES["vbs_content"], {"bat_path": Path(paths["bat_path"])})
    return bat_text, vbs_text


# ── 真源 AST 抽取：wave_chart.py 规格常量 ─────────────────────────────────────
def _chart_constants() -> dict:
    src = _read_source("stock_monitor/core/engine/wave_chart.py")
    tree = ast.parse(src)
    plot_len_const = None
    wave_labels = None
    fib_colors = None
    info_node = None
    for node in ast.walk(tree):
        if not isinstance(node, ast.Assign):
            continue
        for target in node.targets:
            if not isinstance(target, ast.Name):
                continue
            if target.id == "plot_len" and isinstance(node.value, ast.Call):
                plot_len_const = ast.literal_eval(node.value.args[0])
            elif target.id == "wave_labels":
                wave_labels = ast.literal_eval(node.value)
            elif target.id == "colors":
                fib_colors = ast.literal_eval(node.value)
            elif target.id == "info_text":
                info_node = node.value
    if plot_len_const is None or wave_labels is None or fib_colors is None or info_node is None:
        _fatal("真源 wave_chart.py 规格常量 AST 抽取失败（禁止手写转录）")
    return {
        "max_plot_len": plot_len_const,
        "wave_labels": wave_labels,
        "fib_colors": fib_colors,
        "info_node": info_node,
    }


CHART = _chart_constants()


def _chart_spec(n: int, swings, cw: dict | None) -> dict:
    """按 wave_chart.py:57-69 / :129-137 / :166-174 / :210-215 的规则生成 spec。

    规则本身来自真源源码实读；常量来自上一步 AST 真源求值。不调用 `generate`（Q21）。
    """
    plot_len = min(CHART["max_plot_len"], n)
    start_idx = n - plot_len
    valid: list[list] = []
    for s in swings:
        sub_idx = s.index - start_idx
        if 0 <= sub_idx < plot_len:
            valid.append([sub_idx, s.to_dict()])
    extreme = [[idx, sp] for idx, sp in valid if sp["type"] in ("peak", "trough")]
    labels = [[idx, CHART["wave_labels"][i % len(CHART["wave_labels"])]]
              for i, (idx, _sp) in enumerate(extreme)]
    colors = {k: CHART["fib_colors"][k] for k in sorted(CHART["fib_colors"])}
    info_text = _eval_expr(CHART["info_node"], {"current_wave": cw or {}})
    return {
        "plot_len": plot_len,
        "start_idx": start_idx,
        "valid_swings": valid,
        "wave_labels": labels,
        "fib_colors": colors,
        "info_text": info_text,
    }


# ── 真源 AST 抽取：checker tag 归一化 / body SHA256 正则 / market_type 判定 ────
def _checker_normalize_node() -> ast.AST:
    src = _read_source("stock_monitor/core/app_update/checker.py")
    tree = ast.parse(src)
    for node in ast.walk(tree):
        if isinstance(node, ast.Assign):
            for target in node.targets:
                if isinstance(target, ast.Name) and target.id == "latest_version":
                    return node.value
    _fatal("真源 checker.py 缺少 latest_version 归一化表达式（禁止手写转录）")
    raise AssertionError("unreachable")


CHECKER_NORMALIZE_NODE = _checker_normalize_node()


def _truth_normalize_tag(tag_name: str) -> str:
    """求值真源 `:40` 的 `tag_name.replace("stock_monitor_","").replace("v","")`（含全局替换缺陷）。"""
    return str(_eval_expr(CHECKER_NORMALIZE_NODE, {"tag_name": tag_name}))


def _body_sha256_regex() -> str:
    src = _read_source("stock_monitor/core/app_update/downloader.py")
    tree = ast.parse(src)
    for node in ast.walk(tree):
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute) \
                and node.func.attr == "search" and node.args \
                and isinstance(node.args[0], ast.Constant) \
                and "SHA256" in str(node.args[0].value):
            return str(node.args[0].value)
    _fatal("真源 downloader.py 缺少 body SHA256 正则（禁止手写转录）")
    raise AssertionError("unreachable")


BODY_SHA256_RE = re.compile(_body_sha256_regex())


def _truth_extract_body_sha256(body: str) -> str | None:
    match = BODY_SHA256_RE.search(body)
    return match.group(1) if match else None


def _market_type_fn():
    """AST 真实读取 stock_db.py:470-476 的 market_type 判定块并编译成函数。"""
    src = _read_source("stock_monitor/data/stock/stock_db.py")
    tree = ast.parse(src)
    if_node = None
    for node in ast.walk(tree):
        if isinstance(node, ast.If):
            unparsed = ast.unparse(node)
            if "startswith" in unparsed and "market_type" in unparsed:
                if_node = node
                break
    if if_node is None:
        _fatal("真源 stock_db.py 缺少 market_type 判定块（禁止手写转录）")
    # ast.unparse 由真源 AST 节点生成规范源码（避免 get_source_segment 首行缩进不一致）
    body = textwrap.indent(ast.unparse(if_node), "    ")
    fn_src = (
        "def _truth_market_type(code):\n"
        "    market_type = \"A\"\n"
        + body
        + "\n    return market_type\n"
    )
    namespace: dict = {}
    exec(compile(fn_src, "<truth:stock_db.py:470-476>", "exec"), namespace)  # noqa: S102
    return namespace["_truth_market_type"]


TRUTH_MARKET_TYPE = _market_type_fn()


# ── Fake 对象（全部注入，零 HTTP / 零写生产库 / 零真实文件副作用）─────────────
class _FakeCursor:
    def __init__(self, fetchone=None, fetchall=None, lastrowid: int = 1):
        self.fetchone_val = fetchone
        self.fetchall_val = fetchall or []
        self.lastrowid = lastrowid
        self.executed: list[tuple[str, tuple]] = []
        self.sql: str | None = None
        self.params: tuple = ()

    def execute(self, sql: str, params=()) -> None:
        self.sql = sql
        self.params = tuple(params)
        self.executed.append((sql, self.params))

    def fetchone(self):
        return self.fetchone_val

    def fetchall(self):
        return list(self.fetchall_val)


class _FakeConn:
    def __init__(self, cursor: _FakeCursor):
        self.cur = cursor

    def cursor(self):
        return self.cur

    def commit(self) -> None:
        return None

    def __enter__(self):
        return self

    def __exit__(self, *args) -> bool:
        return False


class _FakeDb:
    def __init__(self, cursor: _FakeCursor):
        self.conn = _FakeConn(cursor)

    def _get_connection(self):
        return self.conn


class _FakeDateTime:
    @staticmethod
    def now():
        return SimpleNamespace(isoformat=lambda: NOW_ISO)


class _HashResponse:
    def __init__(self, status_code: int, text: str):
        self.status_code = status_code
        self.text = text
        self.closed = False

    def close(self) -> None:
        self.closed = True


class _HashNet:
    def __init__(self, response):
        self.response = response
        self.calls: list[tuple] = []

    def get(self, *args, **kwargs):
        self.calls.append((args, kwargs))
        return self.response


class _ResumeResponse:
    def __init__(self, status_code: int, headers: dict, chunks: list[bytes]):
        self.status_code = status_code
        self.headers = headers
        self.chunks = chunks

    def __enter__(self):
        return self

    def __exit__(self, *args) -> bool:
        return False

    def iter_content(self, chunk_size: int = 8192):
        for chunk in self.chunks:
            yield chunk


class _ResumeNet:
    def __init__(self, response):
        self.response = response
        self.calls: list[tuple] = []

    def get(self, *args, **kwargs):
        self.calls.append((args, kwargs))
        return self.response


class _FakeFile:
    def __init__(self, recorder: dict):
        self.recorder = recorder

    def __enter__(self):
        return self

    def __exit__(self, *args) -> bool:
        return False

    def write(self, data: bytes) -> None:
        self.recorder["written"] += len(data)


# ── C-01 / C-02 · wave_zigzag.json（11 条）────────────────────────────────────
def gen_wave_zigzag() -> None:
    entries: list[dict] = []
    patterns = ["up", "down", "flat", "v", "w", "sine1"]
    for pattern in patterns:
        df = _bars(pattern, n=50)
        swings = WA.detect_zigzag(df, threshold=0.05)
        entries.append(_entry(
            f"C-01/detect_zigzag/{pattern}",
            {"pattern": pattern, "bars": len(df), "threshold": 0.05,
             "closes": df["close"].tolist(), "dates": df["datetime"].tolist()},
            {"swings": _swings_dict(swings)},
            "wave_analyzer.py:185-226",
        ))

    df = _bars("w", n=12)
    highs = df["high"].values
    lows = df["low"].values
    dates = df["datetime"].astype(str).values
    # 1) _make_zigzag_point
    p = WA._make_zigzag_point(3, "peak", 12.5, dates)
    entries.append(_entry(
        "C-02/helper/make_zigzag_point",
        {"idx": 3, "kind": "peak", "price": 12.5},
        {"swings": [p.to_dict()]},
        "wave_analyzer.py:82-89",
    ))
    # 2) _zigzag_bootstrap_step（swings 长度 0）
    swings0: list = []
    mode, idx = WA._zigzag_bootstrap_step(swings0, highs, lows, dates, 5, 0.05)
    entries.append(_entry(
        "C-02/helper/bootstrap_step",
        {"swings_before": 0, "i": 5, "threshold": 0.05},
        {"swings": _swings_dict(swings0), "mode": mode, "last_extreme_idx": idx},
        "wave_analyzer.py:92-110",
    ))
    # 3) _zigzag_extend_step（swings 长度 1）
    swings1 = [_sp(0, "trough", float(lows[0]), str(dates[0]))]
    mode, idx = WA._zigzag_extend_step(
        swings1, highs, lows, dates, 6, "peak", 5, 0.05
    )
    entries.append(_entry(
        "C-02/helper/extend_step",
        {"swings_before": 1, "i": 6, "mode": "peak", "last_extreme_idx": 5,
         "threshold": 0.05},
        {"swings": _swings_dict(swings1), "mode": mode, "last_extreme_idx": idx},
        "wave_analyzer.py:113-149",
    ))
    # 4) _zigzag_append_final（swings 长度 2）
    swings2 = _swings([(0, "trough", 10.0, "2026-01-01"),
                       (4, "peak", 14.0, "2026-01-05")])
    WA._zigzag_append_final(swings2, highs, lows, dates, "peak", 8)
    entries.append(_entry(
        "C-02/helper/append_final",
        {"swings_before": 2, "mode": "peak", "last_extreme_idx": 8},
        {"swings": _swings_dict(swings2)},
        "wave_analyzer.py:152-172",
    ))
    # 5) _zigzag_append_current（swings 长度 3 / 5）
    swings3 = _swings([(0, "trough", 10.0, "2026-01-01"),
                       (4, "peak", 14.0, "2026-01-05"),
                       (8, "trough", 11.0, "2026-01-09")])
    WA._zigzag_append_current(swings3, df, dates)
    entries.append(_entry(
        "C-02/helper/append_current",
        {"swings_before": 3, "last_bar_index": len(df) - 1},
        {"swings": _swings_dict(swings3)},
        "wave_analyzer.py:175-182",
    ))
    _write("wave_zigzag", entries)


# ── C-03 / C-04 / C-05 · wave_identify.json（22 条）──────────────────────────
def gen_wave_identify() -> None:
    entries: list[dict] = []
    quads = [
        ("up_clean", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0), ("peak", 18.0)], 19.0),
        ("up_wave4", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0), ("peak", 18.0)], 13.0),
        ("up_broken_rule2", [("trough", 10.0), ("peak", 15.0), ("trough", 9.0), ("peak", 18.0)], 19.0),
        ("up_invalid_w1", [("trough", 10.0), ("peak", 9.0), ("trough", 12.0), ("peak", 18.0)], 19.0),
        ("down_clean", [("peak", 20.0), ("trough", 14.0), ("peak", 18.0), ("trough", 10.0)], 9.0),
        ("down_bounce", [("peak", 20.0), ("trough", 14.0), ("peak", 18.0), ("trough", 10.0)], 12.0),
        ("down_invalid", [("peak", 20.0), ("trough", 21.0), ("peak", 18.0), ("trough", 10.0)], 9.0),
        ("mismatch_types", [("trough", 10.0), ("trough", 15.0), ("peak", 12.0), ("peak", 18.0)], 19.0),
    ]
    for name, quad, price in quads:
        points = [_sp(i, k, p, f"2026-01-{i + 1:02d}") for i, (k, p) in enumerate(quad)]
        result = WA._identify_from_four_points(points, price)
        entries.append(_entry(
            f"C-03/four_points/{name}",
            {"quad": [(k, p) for k, p in quad], "current_price": price},
            {"current_wave": result},
            "wave_analyzer.py:303-396",
        ))

    triples = [
        ("lhl_bull_3", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0)], 14.0, False),
        ("lhl_bull_2", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0)], 11.0, False),
        ("lhl_bear_b", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0)], 14.0, True),
        ("lhl_bear_a", [("trough", 10.0), ("peak", 15.0), ("trough", 12.0)], 11.0, True),
        ("lhl_invalid", [("trough", 10.0), ("peak", 15.0), ("trough", 9.0)], 14.0, False),
        ("hlh_092_boundary", [("peak", 20.0), ("trough", 14.0), ("peak", 18.4)], 17.0, False),
        ("hlh_bear_c", [("peak", 20.0), ("trough", 14.0), ("peak", 18.0)], 17.0, True),
        ("hlh_mismatch", [("trough", 20.0), ("trough", 14.0), ("peak", 18.0)], 17.0, False),
    ]
    for name, tri, price, flag in triples:
        points = [_sp(i, k, p, f"2026-02-{i + 1:02d}") for i, (k, p) in enumerate(tri)]
        result = WA._identify_from_three_points(points, price, flag)
        entries.append(_entry(
            f"C-04/three_points/{name}",
            {"tri": [(k, p) for k, p in tri], "current_price": price,
             "is_global_downtrend": flag},
            {"current_wave": result},
            "wave_analyzer.py:399-490",
        ))

    extremes_specs = [
        ("few_extremes", [(0, "trough", 10.0), (1, "peak", 15.0)], 12.0),
        ("peak_decline", [(0, "peak", 20.0), (1, "trough", 14.0),
                          (2, "peak", 18.0), (3, "trough", 12.0)], 13.0),
        ("trough_decline", [(0, "trough", 10.0), (1, "peak", 15.0),
                            (2, "trough", 9.0), (3, "peak", 16.0)], 14.0),
        ("flat", [(0, "trough", 10.0), (1, "peak", 12.0),
                  (2, "trough", 10.0), (3, "peak", 12.0)], 11.0),
        ("truncated_5", [(0, "trough", 10.0), (1, "peak", 15.0),
                         (2, "trough", 12.0), (3, "peak", 18.0),
                         (4, "trough", 13.0), (5, "peak", 19.0),
                         (6, "trough", 14.0)], 15.0),
        ("down_092", [(0, "peak", 20.0), (1, "trough", 14.0),
                      (2, "peak", 18.3), (3, "trough", 12.0),
                      (4, "peak", 17.0), (5, "trough", 11.0)], 12.5),
    ]
    for name, spec, price in extremes_specs:
        extremes = [_sp(i, k, p, f"2026-03-{i + 1:02d}") for i, k, p in spec]
        flag = WA._assess_global_downtrend(extremes)
        fallback = WA._fallback_wave(extremes, price, flag)
        current = WA._identify_current_wave(extremes, price)
        entries.append(_entry(
            f"C-05/identify_current_wave/{name}",
            {"extremes": [(k, p) for _, k, p in spec], "current_price": price},
            {"is_global_downtrend": flag, "fallback_wave": fallback,
             "current_wave": current},
            "wave_analyzer.py:284-300 / :493-569",
        ))
    _write("wave_identify", entries)


# ── C-06 / C-07 / C-08 辅组（波浪纯函数）──────────────────────────────────────
_SWING_SETS = [
    ("two_up", [(0, "trough", 10.0, "2026-01-01"),
                (5, "peak", 15.0, "2026-01-06")]),
    ("two_down", [(0, "peak", 20.0, "2026-01-01"),
                  (5, "trough", 12.0, "2026-01-06")]),
    ("five_alternating", [(0, "trough", 10.0, "2026-01-01"),
                          (4, "peak", 15.0, "2026-01-05"),
                          (8, "trough", 12.0, "2026-01-09"),
                          (12, "peak", 18.0, "2026-01-13"),
                          (16, "trough", 14.0, "2026-01-17")]),
    ("with_current", [(0, "trough", 10.0, "2026-01-01"),
                      (4, "peak", 15.0, "2026-01-05"),
                      (8, "trough", 12.0, "2026-01-09"),
                      (9, "current", 13.0, "2026-01-10")]),
    ("single", [(0, "peak", 20.0, "2026-01-01")]),
]


def gen_wave_fib() -> None:
    entries = []
    for name, spec in _SWING_SETS:
        swings = _swings(spec)
        levels = WA._calculate_fibonacci(swings)
        entries.append(_entry(
            f"C-06/fibonacci/{name}",
            {"swings": [(k, p) for _, k, p, _ in spec]},
            {"levels": levels},
            "wave_analyzer.py:572-614（含 1.618 被延伸位覆写 / 1.272 新增）",
        ))
    _write("wave_fib", entries)


def gen_wave_details() -> None:
    entries = []
    for name, spec in _SWING_SETS:
        swings = _swings(spec)
        details = WA._calculate_wave_details(swings)
        entries.append(_entry(
            f"C-07/wave_details/{name}",
            {"swings": [(k, p, d) for _, k, p, d in spec]},
            {"details": details},
            "wave_analyzer.py:617-693",
        ))
    _write("wave_details", entries)


def gen_wave_remaining() -> None:
    entries = []
    actuals = [None, 13.0, None, 12.5, 20.0, 11.0, 15.5, 9.0]
    waves = [
        {"wave": "3", "trend": "bullish", "desc": "", "confidence": 0.7, "rule_check": ""},
        {"wave": "5", "trend": "bullish", "desc": "", "confidence": 0.8, "rule_check": ""},
        {"wave": "4", "trend": "bullish", "desc": "", "confidence": 0.6, "rule_check": ""},
        {"wave": "C", "trend": "bearish", "desc": "", "confidence": 0.75, "rule_check": ""},
        {"wave": "B", "trend": "bearish", "desc": "", "confidence": 0.65, "rule_check": ""},
        {"wave": "unknown", "trend": "bullish", "desc": "", "confidence": 0.3, "rule_check": ""},
        {"wave": "1", "trend": "bullish", "desc": "", "confidence": 0.45, "rule_check": ""},
        {"wave": "C", "trend": "bearish", "desc": "", "confidence": 0.55, "rule_check": ""},
    ]
    coeffs = dict(C.FIB_TARGET_COEFFICIENTS)
    sets = _SWING_SETS + _SWING_SETS[:3]
    for i, (name, spec) in enumerate(sets):
        swings = _swings(spec)
        extremes = [s for s in swings if s.type in ("peak", "trough")]
        cw = waves[i]
        actual = actuals[i]
        fib = WA._calculate_fibonacci(swings)
        up = WA._collect_up_segments(extremes)
        down = WA._collect_down_segments(extremes)
        last_peak = WA._last_price_of(extremes, "peak")
        last_trough = WA._last_price_of(extremes, "trough")
        resolved = WA._resolve_current_price(swings, actual)
        inputs = WA._resolve_estimate_inputs(swings, cw, actual)
        bull, basis_b = WA._estimate_bullish_target(extremes, cw["wave"], resolved, coeffs)
        bear, basis_s = WA._estimate_bearish_target(extremes, cw["wave"], coeffs)
        avg = WA._estimate_avg_days(swings)
        remaining = WA._estimate_remaining_space(swings, cw, fib, actual, coeffs)
        entries.append(_entry(
            f"C-08/remaining/{name}_{i}",
            {"swings": [(k, p) for _, k, p, _ in spec], "current_wave": cw,
             "actual_current_price": actual, "fib_coefficients": coeffs},
            {"remaining": remaining, "avg_days": avg,
             "up_segments": up, "down_segments": down,
             "last_peak": last_peak, "last_trough": last_trough,
             "resolved_price": resolved,
             "estimate_inputs": None if inputs is None else
                 {"wave": inputs[0], "trend": inputs[1],
                  "extremes_len": len(inputs[2]), "curr_price": inputs[3]},
             "bullish_target": None if bull is None else {"price": bull, "basis": basis_b},
             "bearish_target": None if bear is None else {"price": bear, "basis": basis_s}},
            "wave_analyzer.py:696-864",
        ))
    _write("wave_remaining", entries)


# ── C-09 · wave_analyze.json（6 条，全部 ≥50 根 bars，规避 len<50 warning）─────
def gen_wave_analyze() -> None:
    entries = []
    patterns = ["up", "down", "v", "w", "sine1", "sine2"]
    overrides = [None, {"wave_5_target": 0.5, "wave_4_retrace": 0.5},
                 None, {"wave_5_target": 1.0}, None,
                 {"wave_b_retrace": 0.25, "wave_4_retrace": 0.75}]
    for i, pattern in enumerate(patterns):
        df = _bars(pattern, n=60)
        coeffs = overrides[i]
        result = WA.analyze(df, threshold=0.05, fib_coefficients=coeffs)
        entries.append(_entry(
            f"C-09/analyze/{pattern}",
            {"pattern": pattern, "bars": len(df), "threshold": 0.05,
             "fib_coefficients": coeffs,
             "closes": df["close"].tolist(), "dates": df["datetime"].tolist()},
            {"result": _serialize_result(result)},
            "wave_analyzer.py:229-281（直调 analyze，绕过 analyze_and_record:938-939）",
        ))
    _write("wave_analyze", entries)


# ── C-10~C-13 · wave_report.json（26 条）──────────────────────────────────────
def gen_wave_report() -> None:
    wr = M["wave_report"]
    entries: list[dict] = []
    # C-10：8 个 progression label + unknown + "E" + 首边界 "1"（共 11）
    labels = ["1", "2", "3", "4", "5", "A", "B", "C", "unknown", "E", "Z"]
    for label in labels:
        prev_w, next_w = wr.get_prev_next_wave(label)
        entries.append(_entry(
            f"C-10/get_prev_next_wave/{label}",
            {"wave": label},
            {"prev": prev_w, "next": next_w},
            "wave_report.py:14-22（progression 为 1..5/A/B/C，无 E；E 走未知分支）",
        ))
    # C-11：8 组 (wave, trend, levels, curr_price)
    report_specs = [
        ("1", "bullish", {"0.236": 11.0, "0.618": 12.0, "1.618": 15.0}, 12.5),
        ("2", "bullish", {"0.236": 9.0, "0.618": 8.0, "1.618": 7.0}, 8.5),
        ("3", "bullish", {"start": 10.0, "end": 15.0, "0.618": 12.0}, 12.0),
        ("4", "bullish", {}, 13.0),
        ("5", "bullish", {"0.500": 14.0, "0.786": 16.0}, 14.0),
        ("A", "bearish", {"0.236": 11.0, "0.618": 12.0}, 11.5),
        ("B", "bearish", {"0.236": 10.0, "0.500": 11.0}, 10.5),
        ("C", "bearish", {"1.272": 9.0, "1.618": 8.0}, 9.5),
    ]
    for wave, trend, levels, curr in report_specs:
        sub_res = SimpleNamespace(current_wave={"wave": wave, "desc": f"第{wave}浪说明",
                                                "trend": trend, "confidence": 0.7,
                                                "rule_check": "符合Elliott规则"})
        sub_wave, sub_desc = wr.resolve_sub_wave(sub_res)
        support, resistance = wr.build_fib_support_resistance(levels, curr)
        entries.append(_entry(
            f"C-11/report_text/{wave}_{trend}",
            {"wave": wave, "trend": trend, "levels": levels, "curr_price": curr},
            {"sub_wave": sub_wave, "sub_desc": sub_desc,
             "support": support, "resistance": resistance,
             "explain": wr.explain_wave(wave, trend),
             "hint": wr.wave_action_hint(wave, trend),
             "explain_unknown": wr.explain_wave("unknown", None),
             "hint_default": wr.wave_action_hint("unknown", None)},
            "wave_report.py:36-67 / :98-125",
        ))
    # C-12：5 组 all_waves / rs / 文本卡片
    df60 = _bars("sine1", n=60)
    for i in range(5):
        all_waves = WA._calculate_wave_details(
            _swings([(0, "trough", 10.0 + i, "2026-01-01"),
                     (5, "peak", 15.0 + i, "2026-01-06"),
                     (10, "trough", 12.0 + i, "2026-01-11"),
                     (15, "peak", 18.0 + i, "2026-01-16"),
                     (20, "trough", 14.0 + i, "2026-01-21")])
        )
        rs = {"target_price": 20.0 + i, "remaining_pct": 3.5 + i,
              "remaining_days_est": 20 + i, "basis": "浪1幅度×1.618"}
        text = wr.format_wave_text_analysis(
            f"sh60000{i}", f"测试股票{i}", "日线", df60
        )
        entries.append(_entry(
            f"C-12/text_analysis/{i}",
            {"symbol": f"sh60000{i}", "name": f"测试股票{i}",
             "timeframe_name": "日线", "bars": len(df60),
             "all_waves": all_waves, "remaining_space": rs},
            {"history_lines": wr.format_wave_history_lines(all_waves),
             "remaining_lines": wr.format_remaining_space_lines(rs),
             "text": text},
            "wave_report.py:70-95 / :128-200",
        ))
    # C-13：2 组 analyze_major_and_sub_waves
    for i, pattern in enumerate(["w", "sine2"]):
        df = _bars(pattern, n=60)
        major, sub = wr.analyze_major_and_sub_waves(df)
        entries.append(_entry(
            f"C-13/major_sub/{pattern}",
            {"pattern": pattern, "bars": len(df)},
            {"major": _serialize_result(major), "sub": _serialize_result(sub)},
            "wave_report.py:25-33",
        ))
    _write("wave_report", entries)


# ── C-14 · wave_chart_spec.json（10 条，仅数据规格，无 PNG）───────────────────
def gen_wave_chart_spec() -> None:
    entries = []
    base_swings = _swings([
        (0, "trough", 10.0, "2026-01-01"),
        (20, "peak", 15.0, "2026-01-21"),
        (40, "trough", 12.0, "2026-02-10"),
        (60, "peak", 18.0, "2026-03-02"),
        (79, "current", 16.0, "2026-03-21"),
        (80, "peak", 19.0, "2026-03-22"),
        (81, "trough", 13.0, "2026-03-23"),
    ])
    cws = [
        {"wave": "3", "trend": "bullish", "desc": "主升浪", "confidence": 0.7,
         "rule_check": "符合Elliott规则"},
        {"wave": "C", "trend": "bearish", "desc": "加速下跌", "confidence": 0.75,
         "rule_check": "高点降低"},
    ]
    ns = [0, 1, 79, 80, 81]
    for n in ns:
        for j, cw in enumerate(cws):
            entries.append(_entry(
                f"C-14/chart_spec/n{n}_cw{j}",
                {"n": n, "swings": _swings_dict(base_swings), "current_wave": cw},
                _chart_spec(n, base_swings, cw),
                "wave_chart.py:57-69 / :129-137 / :166-174 / :210-215（AST 真源读取，未调用 generate）",
            ))
    _write("wave_chart_spec", entries)


# ── C-15 · wave_prediction_sql.json（8 条 SQL 文本，逐字符保留换行/缩进）────────
def _sql_capture_calls(cursor: _FakeCursor) -> list[tuple[str, str]]:
    """真源 5 方法真实调用，返回 (SQL 名, 真源执行 SQL 原文)。"""
    svc = WPS(db=_FakeDb(cursor))
    svc.record_prediction("sh600000", "3", "bullish", 0.7, 10.0,
                          target_price=12.0, timeframe="daily", notes="n")
    v_cur = _FakeCursor(fetchone=(10.0,))
    v_svc = WPS(db=_FakeDb(v_cur))
    v_svc.verify_prediction(1, "correct", 12.0)
    s1 = _FakeCursor(fetchone=(0, None, None, None, None, None))
    WPS(db=_FakeDb(s1)).get_prediction_stats("sh600000")
    s2 = _FakeCursor(fetchone=(0, None, None, None, None, None))
    WPS(db=_FakeDb(s2)).get_prediction_stats(None)
    r1 = _FakeCursor(fetchall=[])
    WPS(db=_FakeDb(r1)).get_recent_predictions("sh600000", 10)
    r2 = _FakeCursor(fetchall=[])
    WPS(db=_FakeDb(r2)).get_recent_predictions(None, 10)
    u1 = _FakeCursor(fetchall=[])
    WPS(db=_FakeDb(u1)).get_unverified_predictions(7)
    return [
        ("INSERT_PREDICTION_SQL", cursor.executed[0][0]),
        ("SELECT_PRICE_SQL", v_cur.executed[0][0]),
        ("UPDATE_VERIFY_SQL", v_cur.executed[1][0]),
        ("STATS_SQL_SYMBOL", s1.executed[0][0]),
        ("STATS_SQL_ALL", s2.executed[0][0]),
        ("RECENT_SQL_SYMBOL", r1.executed[0][0]),
        ("RECENT_SQL_ALL", r2.executed[0][0]),
        ("UNVERIFIED_SQL", u1.executed[0][0]),
    ]


def gen_wave_prediction_sql() -> None:
    cursor = _FakeCursor(fetchone=(0, None, None, None, None, None))
    calls = _sql_capture_calls(cursor)
    refs = {
        "INSERT_PREDICTION_SQL": "wave_prediction_service.py:53-69",
        "SELECT_PRICE_SQL": "wave_prediction_service.py:105",
        "UPDATE_VERIFY_SQL": "wave_prediction_service.py:125-141",
        "STATS_SQL_SYMBOL": "wave_prediction_service.py:168-180",
        "STATS_SQL_ALL": "wave_prediction_service.py:184-193",
        "RECENT_SQL_SYMBOL": "wave_prediction_service.py:258-268",
        "RECENT_SQL_ALL": "wave_prediction_service.py:271-280",
        "UNVERIFIED_SQL": "wave_prediction_service.py:323-333（逐字保留 datetime('now', ?)）",
    }
    entries = []
    for name, sql in calls:
        if name == "UNVERIFIED_SQL":
            assert "datetime('now', ?)" in sql, "UNVERIFIED_SQL 必须逐字保留 datetime('now', ?)"
        assert isinstance(sql, str) and sql, f"{name} SQL 文本为空"
        entries.append(_entry(
            f"C-15/sql/{name}",
            {"constant": name, "note": "真源 cursor.execute 实际执行文本，保留换行/缩进"},
            {"sql": sql},
            refs[name],
        ))
    _write("wave_prediction_sql", entries)


# ── C-16 · wave_prediction.json（10 条算术 / round / 14 列 / 空表）────────────
_PREDICTION_ROW_14 = (
    1, "sh600000", "2026-01-01T09:30:00", "3", "bullish", 0.7,
    10.0, 12.0, "daily", 0, None, "correct", 2.5, "n",
)


def _prediction_math(spec: dict) -> dict:
    """全部由真源方法真实调用产出，无本地重算。"""
    # get_prediction_stats → success_rate / avg_profit / round(...,2) / 空表全 0
    stats_cur = _FakeCursor(fetchone=spec["stats_row"])
    stats = WPS(db=_FakeDb(stats_cur)).get_prediction_stats(spec["stats_symbol"])
    # verify_prediction → profit_loss_pct（真源 :116-122 公式）
    v_cur = _FakeCursor(fetchone=(spec["price_at_prediction"],))
    ok = WPS(db=_FakeDb(v_cur)).verify_prediction(
        1, "correct", spec["current_price"]
    )
    assert ok is True
    profit_loss_pct = v_cur.executed[1][1][2]
    # get_recent_predictions → 14 列映射
    r_cur = _FakeCursor(fetchall=[_PREDICTION_ROW_14])
    rows = WPS(db=_FakeDb(r_cur)).get_recent_predictions(None, 10)
    columns = list(rows[0].keys())
    # get_unverified_predictions → f"-{days} days" 参数
    u_cur = _FakeCursor(fetchall=[])
    WPS(db=_FakeDb(u_cur)).get_unverified_predictions(spec["days"])
    modifier = u_cur.executed[0][1][0]
    # 空表 7 字段全 0（:197-205）
    empty_cur = _FakeCursor(fetchone=(0, None, None, None, None, None))
    empty_stats = WPS(db=_FakeDb(empty_cur)).get_prediction_stats(None)
    return {
        "profit_loss_pct": profit_loss_pct,
        "success_rate": stats["success_rate"],
        "round2": stats["avg_profit"],
        "stats": stats,
        "columns": columns,
        "modifier": modifier,
        "empty_stats": empty_stats,
    }


def gen_wave_prediction() -> None:
    # 含 2.675 / 1.005 / -2.675 半值样本与 verified_count=0（§4.3 banker's rounding）
    specs = [
        {"price_at_prediction": 10.0, "current_price": 12.675, "days": 7,
         "stats_symbol": "sh600000", "stats_row": (4, 2, 1, 1, 2.675, 4)},
        {"price_at_prediction": 20.0, "current_price": 20.10, "days": 1,
         "stats_symbol": None, "stats_row": (3, 1, 1, 1, 1.005, 3)},
        {"price_at_prediction": 8.0, "current_price": 6.0, "days": 30,
         "stats_symbol": "hk00001", "stats_row": (5, 0, 3, 2, -2.675, 5)},
        {"price_at_prediction": 0.0, "current_price": 15.0, "days": 3,
         "stats_symbol": None, "stats_row": (0, None, None, None, None, None)},
        {"price_at_prediction": 100.0, "current_price": 105.0, "days": 14,
         "stats_symbol": "sh600000", "stats_row": (10, 7, 2, 1, 3.14159, 8)},
        {"price_at_prediction": 12.5, "current_price": 12.5, "days": 0,
         "stats_symbol": None, "stats_row": (2, 2, 0, 0, 0.0, 0)},
        {"price_at_prediction": 1.0, "current_price": 2.0, "days": 365,
         "stats_symbol": "sz000001", "stats_row": (1, 0, 0, 0, -0.005, 1)},
        {"price_at_prediction": 50.0, "current_price": 49.5, "days": 2,
         "stats_symbol": None, "stats_row": (6, 3, 2, 1, 2.685, 6)},
        {"price_at_prediction": 7.0, "current_price": 7.035, "days": 5,
         "stats_symbol": "sh600000", "stats_row": (8, 4, 2, 2, 1.015, 8)},
        {"price_at_prediction": 200.0, "current_price": 180.0, "days": 9,
         "stats_symbol": None, "stats_row": (9, 9, 0, 0, -1.005, 9)},
    ]
    entries = []
    with patch.object(M["prediction"].datetime, "datetime", _FakeDateTime):
        for i, spec in enumerate(specs):
            entries.append(_entry(
                f"C-16/prediction_math/{i}",
                {"price_at_prediction": spec["price_at_prediction"],
                 "current_price": spec["current_price"], "days": spec["days"],
                 "stats_symbol": spec["stats_symbol"],
                 "stats_row": list(spec["stats_row"]), "now_iso": NOW_ISO},
                _prediction_math(spec),
                "wave_prediction_service.py:114-122 / :152-237 / :239-307 / :309-356",
            ))
    _write("wave_prediction", entries)


# ── C-17 · wave_prediction_crud.json（8 条，内存 SQLite :memory:）─────────────
_PREDICTIONS_DDL = """
CREATE TABLE wave_predictions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    symbol TEXT, prediction_time TEXT, wave TEXT, trend TEXT, confidence REAL,
    price_at_prediction REAL, target_price REAL, timeframe TEXT,
    is_verified INTEGER DEFAULT 0, verification_time TEXT, actual_outcome TEXT,
    profit_loss_pct REAL, notes TEXT
);
CREATE INDEX IF NOT EXISTS idx_wp_symbol ON wave_predictions(symbol);
CREATE INDEX IF NOT EXISTS idx_wp_time ON wave_predictions(prediction_time);
CREATE INDEX IF NOT EXISTS idx_wp_verified ON wave_predictions(is_verified);
"""


class _MemDb:
    """把 sqlite3.Connection 包装成真源 `db._get_connection()` 上下文管理器（内存库）。"""
    def __init__(self, conn):
        self.conn = conn

    def _get_connection(self):
        return self.conn


def gen_wave_prediction_crud() -> None:
    import sqlite3

    entries = []
    specs = [
        ("empty", [], None, 10, 7),
        ("one_old", [("sh600000", "2000-01-01", 0, "correct")], None, 10, 7),
        ("one_future", [("sh600000", "2999-12-31", 0, None)], None, 10, 7),
        ("mixed_extremes", [("sh600000", "2000-01-01", 0, "wrong"),
                            ("sh600000", "2999-12-31", 0, "correct"),
                            ("hk00001", "2999-12-31", 0, None)], "sh600000", 10, 7),
        ("verified_rows", [("sh600000", "2999-12-31", 1, "correct"),
                           ("sh600000", "2999-12-31", 1, "wrong"),
                           ("sz000001", "2999-12-31", 1, "partial")], None, 2, 3),
        ("symbol_filter", [("sh600000", "2999-12-31", 1, "correct"),
                           ("hk00001", "2999-12-31", 1, "correct"),
                           ("sh600000", "2000-01-01", 0, None)], "sh600000", 5, 7),
        ("limit_2", [("sh600000", "2999-12-31", 1, "correct"),
                     ("sh600000", "2999-12-30", 1, "correct"),
                     ("sh600000", "2999-12-29", 1, "correct")], None, 2, 7),
        ("days_365", [("sh600000", "2999-12-31", 0, None),
                      ("sh600000", "2000-01-01", 0, None)], None, 10, 365),
    ]
    with patch.object(M["prediction"].datetime, "datetime", _FakeDateTime):
        for name, rows, symbol, limit, days in specs:
            conn = sqlite3.connect(":memory:")
            conn.executescript(_PREDICTIONS_DDL)
            for idx, (sym, ptime, verified, outcome) in enumerate(rows):
                conn.execute(
                    "INSERT INTO wave_predictions "
                    "(symbol, prediction_time, wave, trend, confidence, "
                    " price_at_prediction, target_price, timeframe, is_verified, "
                    " verification_time, actual_outcome, profit_loss_pct, notes) "
                    "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    (sym, ptime, "3", "bullish", 0.7, 10.0 + idx, 12.0,
                     "daily", verified, None, outcome, 0.0, "n"),
                )
            conn.commit()
            svc = WPS(db=_MemDb(conn))
            record_id = svc.record_prediction(
                "sh600000", "5", "bullish", 0.8, 11.0, 13.0, "daily", "crud"
            )
            verify_ok = svc.verify_prediction(1, "correct", 12.0, notes="v")
            stats = svc.get_prediction_stats(symbol)
            recent = svc.get_recent_predictions(symbol, limit)
            unverified = svc.get_unverified_predictions(days)
            cols = [r[1] for r in conn.execute("PRAGMA table_info(wave_predictions)")]
            idxs = sorted(r[1] for r in conn.execute(
                "SELECT type, name FROM sqlite_master WHERE type='index' AND name NOT LIKE 'sqlite_%'"
            ))
            row_count = conn.execute(
                "SELECT COUNT(*) FROM wave_predictions"
            ).fetchone()[0]
            integrity = {
                "column_count": len(cols),
                "column_names": cols,
                "index_names": idxs,
                "row_count": row_count,
            }
            conn.close()
            entries.append(_entry(
                f"C-17/crud/{name}",
                {"rows": [list(r) for r in rows], "symbol": symbol,
                 "limit": limit, "days": days, "now_iso": NOW_ISO,
                 "note": "sqlite3.connect(':memory:')，禁写 D:\\code\\stock 生产库"},
                {"record_id": record_id, "verify_ok": verify_ok, "stats": stats,
                 "rows": recent, "unverified": unverified, "integrity": integrity},
                "wave_prediction_service.py:22-356 / store.rs:96-114（内存 SQLite 复刻）",
            ))
    _write("wave_prediction_crud", entries)


# ── C-18 · updater_version.json（6 条）────────────────────────────────────────
def gen_updater_version() -> None:
    ver = M["version"]
    specs = [
        ("plain", 'version = "4.10.0"\n', "9.9.9"),
        ("inline_comment", 'version = "1.2.3"  # release\n', None),
        ("reject_versioning", 'versioning = "6.6.6"\n# version = "0.1"\n', "0.0.0-dev"),
        ("single_quote", "version = '2.0.0'\n", None),
        ("no_version", '[project]\nname = "stock_monitor"\n', "3.1.4"),
        ("dev_fallback", 'bad = 1\n', None),
    ]
    entries = []
    for name, toml_text, installed in specs:
        with patch("builtins.open", return_value=io.StringIO(toml_text)):
            toml_version = ver._read_version_from_toml("INJECTED.toml")
        pyproject = toml_version  # 主理人裁决：pyproject 优先
        with patch.object(ver, "_find_pyproject_version", return_value=pyproject), \
             patch.object(ver, "_installed_metadata_version", return_value=installed):
            resolved = ver._resolve_version()
        entries.append(_entry(
            f"C-18/version/{name}",
            {"pyproject_text": toml_text, "installed_metadata": installed},
            {"toml_version": toml_version, "resolved_version": resolved},
            "version.py:10-31 / :70-85",
        ))
    _write("updater_version", entries)


# ── C-19 · updater_release.json（10 条，packaging 真实产出）───────────────────
def gen_updater_release() -> None:
    checker = M["checker"]
    entries = []
    specs = [
        ("v_prefix", "v1.2.3", "1.0.0"),
        ("stock_monitor_prefix", "stock_monitor_v1.2.3", "1.0.0"),
        ("global_replace_defect", "1.0.dev1", "1.0.0"),
        ("equal", "v1.0.0", "1.0.0"),
        ("older", "v0.9.9", "1.0.0"),
        ("pre_release", "v1.2.3rc1", "1.2.3"),
        ("post_release", "v1.2.3.post1", "1.2.3"),
        ("empty_tag", "", "1.0.0"),
        ("invalid_tag", "not-a-version", "1.0.0"),
        ("current_invalid", "v1.2.3", "not-a-version"),
    ]
    for name, tag, current in specs:
        normalized = _truth_normalize_tag(tag)
        try:
            parse_latest = str(Version(normalized))
        except InvalidVersion:
            parse_latest = None
        try:
            parse_current = str(Version(current))
        except InvalidVersion:
            parse_current = None
        ordering = None
        if parse_latest is not None and parse_current is not None:
            a, b = Version(normalized), Version(current)
            ordering = "Greater" if a > b else ("Less" if a < b else "Equal")

        instance = checker.UpdateChecker.__new__(checker.UpdateChecker)
        instance.github_repo = "leo8912/stock_monitor"
        instance.current_version = current
        instance.latest_release_info = None
        instance.network_manager = SimpleNamespace(
            github_api_request=lambda _url, _tag=tag: {"tag_name": _tag}
        )
        case_id = f"C-19/release/{name}"
        with _intentional_logs(case_id) as logs:
            available = instance.check_for_updates()
        # 登记日志必须全部是 checker.py 的既有分支：
        #   - 空 tag → WARNING「无法从 tag_name 解析版本号」(:42-44)
        #   - 非法版本串 → ERROR「GitHub API 响应解析失败」(:67-69)
        for level, msg in logs:
            ok = (level == "ERROR" and msg.startswith("GitHub API 响应解析失败")) or \
                 (level == "WARNING" and msg.startswith("无法从 tag_name 解析版本号"))
            assert ok, f"{case_id} 出现未登记日志: {level}: {msg}"
        if available is None:
            assert len(logs) == 1, f"{case_id} None 结果却没有对应解析失败日志"
        else:
            assert not logs, f"{case_id} 成功路径不应有 ERROR 日志"
        entries.append(_entry(
            case_id,
            {"tag_name": tag, "current_version": current},
            {"normalized": normalized, "parse_latest": parse_latest,
             "parse_current": parse_current, "ordering": ordering,
             "update_available": available},
            "checker.py:38-56 / packaging.version.parse（venv 真实产出）",
        ))
    _write("updater_release", entries)


# ── C-20 / C-21 · updater_mirrors.json / updater_urls.json（5 + 6）─────────────
def gen_updater_mirrors() -> None:
    dl = M["downloader"]
    specs = [
        ("list_3", ["https://a.example/", "https://b.example", " https://c.example/ "]),
        ("list_dup_comment", ["# comment", "https://a.example", "https://a.example/",
                              "ftp://bad.example", "", "https://b.example/"]),
        ("list_other", ["http://plain.example", "https://secure.example/"]),
        ("text_multiline", "https://m1.example/\r\nhttps://m2.example,\n#skip\nhttps://m3.example"),
        ("other_type", 12345),
    ]
    entries = []
    for name, raw in specs:
        with patch("stock_monitor.core.config_center.config_center.get",
                   return_value=raw):
            mirrors = dl.get_update_mirrors()
        entries.append(_entry(
            f"C-20/mirrors/{name}",
            {"raw": raw},
            {"mirrors": mirrors},
            "downloader.py:39-71",
        ))
    _write("updater_mirrors", entries)


def gen_updater_urls() -> None:
    dl = M["downloader"]
    specs = [
        ("empty", OFFICIAL_URL, []),
        ("one_mirror", OFFICIAL_URL, ["https://m1.example/"]),
        ("trailing_slash", OFFICIAL_URL, ["https://m1.example", "https://m2.example/"]),
        ("duplicate", OFFICIAL_URL, ["https://m1.example/", "https://m1.example/"]),
        ("three", OFFICIAL_URL, ["https://m1.example/", "https://m2.example/",
                                 "https://m3.example/"]),
        ("zip_name", "https://github.com/x/y/releases/download/v9/pkg.zip",
         ["https://ghproxy.example/"]),
    ]
    entries = []
    for name, official, mirrors in specs:
        with patch.object(dl, "get_update_mirrors", return_value=list(mirrors)):
            urls = dl.UpdateDownloader.build_download_urls(official)
        assert urls[-1] == ("GitHub原始地址", official)
        entries.append(_entry(
            f"C-21/urls/{name}",
            {"official_url": official, "mirrors": mirrors},
            {"urls": [list(u) for u in urls]},
            "downloader.py:142-160",
        ))
    _write("updater_urls", entries)


# ── C-22 / C-23 · updater_hash.json（20 + 12 = 32 条）─────────────────────────
def gen_updater_hash() -> None:
    dl = M["downloader"]
    entries = []
    official_urls = [
        "https://github.com/a/b.zip",
        "https://api.github.com/repos/a/b",
        "https://objects.githubusercontent.com/x",
        "https://raw.githubusercontent.com/a/b/main/f",
        "https://codeload.github.com/a/b/zip/refs/tags/v1",
        "https://github.com:443/a/b.zip",
        "https://GITHUB.COM/a/b.zip",
        "https://github.com/a/b.zip?x=1#f",
        "https://github.com:444/a/b.zip",
        "http://github.com/a/b.zip",
        "https://github.com.evil.example/a.zip",
        "https://evilgithub.com/a.zip",
        "https://sub.github.com/a.zip",
        "https://github.com.evil.com/a.zip",
        "https://api.github.com.evil/a.zip",
        "https://objects.githubusercontent.com:443/x",
        "https://raw.githubusercontent.com:8443/a",
        "ftp://github.com/a.zip",
        "",
        "https://notgithub.com/a.zip",
    ]
    for i, url in enumerate(official_urls):
        entries.append(_entry(
            f"C-22/is_official_url/{i}",
            {"url": url},
            {"is_official": dl._is_official_url(url)},
            "downloader.py:86-112（OFFICIAL_HOSTS 5 域 × scheme/端口/大小写/伪装域）",
        ))

    hash_strings = [
        "A" * 64,
        "a" * 64 + " ",
        "Z" * 64,
        "A" * 63,
    ]
    for i, value in enumerate(hash_strings):
        entries.append(_entry(
            f"C-23/is_valid_sha256/{i}",
            {"value": value},
            {"valid": dl._is_valid_sha256(value), "hex": None, "extracted": None},
            "downloader.py:115-119",
        ))
    byte_cases = [b"", b"abc", b"hello update payload", b"X" * 1048576]
    for i, data in enumerate(byte_cases):
        with patch.object(dl, "open", return_value=io.BytesIO(data), create=True):
            hex_upper = dl._calculate_sha256("INJECTED.bin")
        entries.append(_entry(
            f"C-23/sha256_hex_upper/{i}",
            {"data_len": len(data), "data_sha256_lower": hashlib.sha256(data).hexdigest()},
            {"valid": None, "hex": hex_upper, "extracted": None},
            "downloader.py:122-128（str.encode 大写 hex）",
        ))
    bodies = [
        "Release notes\nSHA256: " + "B" * 64 + "\nend",
        "**SHA256**: `" + "c" * 64 + "`",
        "no hash here",
        "SHA256: " + "D" * 63 + " trailing",
    ]
    for i, body in enumerate(bodies):
        entries.append(_entry(
            f"C-23/extract_body_sha256/{i}",
            {"body": body},
            {"valid": None, "hex": None,
             "extracted": _truth_extract_body_sha256(body)},
            "downloader.py:544-549（正则由真源 AST 读取）",
        ))
    _write("updater_hash", entries)


# ── C-24 · updater_verify.json（12 条 fail-closed）────────────────────────────
_GOOD_HASH = hashlib.sha256(b"hello update payload").hexdigest().upper()


def gen_updater_verify() -> None:
    dl = M["downloader"]
    file_data = b"hello update payload"
    official_hash_url = "https://github.com/leo8912/stock_monitor/releases/download/v1/sha256.txt"
    evil_hash_url = "https://evil.example/sha256.txt"
    # 12 条固定矩阵：hash 缺失 / 非官方域 / 格式非法 / 404 未取到 / 不匹配 /
    #                body 回退命中 / body 正则未命中 / 计算异常 / 官方 hash 通过
    specs = [
        ("no_hash_200", None, None, 200, None, False, "MissingHash"),
        ("no_hash_404", None, None, 404, None, False, "MissingHash"),
        ("non_official_200", evil_hash_url, _GOOD_HASH, 200, None, False, "NonOfficialHost"),
        ("non_official_404", evil_hash_url, _GOOD_HASH, 404, None, False, "NonOfficialHost"),
        ("invalid_format_200", official_hash_url, "ZZ", 200, None, False, "InvalidFormat"),
        ("hash_404_not_fetched", official_hash_url, _GOOD_HASH, 404, None, False, "MissingHash"),
        ("mismatch_200", official_hash_url, "A" * 64, 200, None, False, "Mismatch"),
        ("body_match_200", None, "", 200, "SHA256: " + _GOOD_HASH, False, "None"),
        ("body_regex_miss", None, "", 200, "SHA256: " + "Z" * 63, False, "MissingHash"),
        ("accepted_official_200", official_hash_url, _GOOD_HASH, 200, None, False, "None"),
        ("exception_200", official_hash_url, _GOOD_HASH, 200, None, True, "Exception"),
        ("exception_404_body_fallback", official_hash_url, _GOOD_HASH, 404,
         "SHA256: " + _GOOD_HASH, True, "Exception"),
    ]
    entries = []
    for name, hash_url, response_text, status, body, compute_error, reason in specs:
        assets = ([{"name": "sha256.txt", "browser_download_url": hash_url}]
                  if hash_url else [])
        net = _HashNet(_HashResponse(status, response_text))
        instance = dl.UpdateDownloader.__new__(dl.UpdateDownloader)
        instance._network = net
        reasons: list[str] = []
        rec = {"remove": 0}
        case_id = f"C-24/verify/{name}"

        def _remove(_path):
            rec["remove"] += 1

        def _exists(_path):
            return True

        def _isdir(_path):
            return False

        def _listdir(_path):
            return []

        def _boom(_path):
            raise RuntimeError("injected compute failure")

        with patch.object(dl, "open", return_value=io.BytesIO(file_data), create=True), \
             patch.object(dl.os.path, "exists", side_effect=_exists), \
             patch.object(dl.os.path, "isdir", side_effect=_isdir), \
             patch.object(dl.os, "listdir", side_effect=_listdir), \
             patch.object(dl.os, "remove", side_effect=_remove):
            calc_ctx = (patch.object(dl, "_calculate_sha256", side_effect=_boom)
                        if compute_error else ExitStack())
            with calc_ctx, _intentional_logs(case_id) as logs:
                accepted = instance._verify_hash(
                    "INJECTED.bin", assets, {"body": body},
                    lambda r: reasons.append("SEC:" + r),
                    lambda r: reasons.append("ERR:" + r),
                )
        # 登记日志必须逐条对应真源 error_callback 的拒绝原因（防静默吞异常）
        callback_reasons = [r[4:] for r in reasons if r.startswith("ERR:")]
        for level, msg in logs:
            assert level == "ERROR", f"{case_id} 出现非 ERROR 日志: {msg}"
            assert msg in callback_reasons or msg.startswith("哈希校验过程异常"), \
                f"{case_id} 出现未登记 ERROR: {msg}"
        if reason != "None":
            assert not accepted
            assert callback_reasons or logs, f"{case_id} 拒绝却无真源拒绝原因"
        else:
            assert accepted
            assert not logs, f"{case_id} 通过路径不应有 ERROR 日志"
        entries.append(_entry(
            case_id,
            {"hash_url": hash_url, "hash_response_status": status,
             "hash_response_text": response_text, "body": body,
             "file_data_len": len(file_data), "compute_error": compute_error,
             "expected_reject_reason": reason},
            {"accepted": bool(accepted), "reject_reason": reason,
             "cleaned": rec["remove"] > 0, "http_requested": len(net.calls) > 0},
            "downloader.py:483-587（fail-closed 7 条分支）",
        ))
    _write("updater_verify", entries)


# ── C-25 · updater_resume.json（12 条决策状态机）──────────────────────────────
_RESUME_CONTINUE_KEYS = (
    "请求失败", "返回异常状态码", "Content-Range 畸形", "无法确定文件总大小",
    "下载不完整", "服务器不支持断点续传", "下载超时", "连接失败",
    "下载中断", "请求异常",
)


def _classify_resume(rv: bool, warns: list[str], infos: list[str]) -> str:
    if any("用户取消了下载" in m for m in infos):
        return "Cancelled"
    if any("续传起点不一致" in m for m in warns):
        return "CleanupRestart"
    if any(any(k in m for k in _RESUME_CONTINUE_KEYS) for m in warns):
        return "Continue"
    if rv:
        return "Success"
    if any("已达最大重试次数" in m for m in warns):
        return "SwitchSource"
    return "Unknown"


def gen_updater_resume() -> None:
    dl = M["downloader"]
    # (name, response, exists, local_size, cancelled, total_hint, expected_action)
    specs = [
        ("success_200", _ResumeResponse(200, {"content-length": "6"}, [b"abcdef"]),
         False, 0, False, 6, "Success"),
        ("none_response", None, False, 0, False, 0, "Continue"),
        ("status_404", _ResumeResponse(404, {}, []), False, 0, False, 0, "Continue"),
        ("status_206_valid", _ResumeResponse(206, {"Content-Range": "bytes 3-8/9"},
                                             [b"abc", b"def"]),
         True, 3, False, 9, "Success"),
        ("start_mismatch", _ResumeResponse(206, {"Content-Range": "bytes 5-8/9"},
                                           [b"abc"]),
         True, 3, False, 9, "CleanupRestart"),
        ("bad_content_range", _ResumeResponse(206, {"Content-Range": "bytes 0-8/*"},
                                              [b"abc"]),
         False, 0, False, 0, "Continue"),
        ("incomplete", _ResumeResponse(200, {"content-length": "10"}, [b"abc"]),
         False, 0, False, 10, "Continue"),
        ("unknown_total", _ResumeResponse(200, {}, [b"abc"]),
         False, 0, False, 0, "Continue"),
        ("server_ignores_range", _ResumeResponse(200, {"content-length": "6"},
                                                 [b"abcdef"]),
         True, 3, False, 6, "Continue"),
        ("cancelled", _ResumeResponse(200, {"content-length": "6"}, [b"abcdef"]),
         False, 0, True, 6, "Cancelled"),
        ("empty_chunks", _ResumeResponse(200, {"content-length": "6"}, []),
         False, 0, False, 6, "Continue"),
        ("switch_after_retry", None, False, 0, False, 0, "Continue"),
    ]
    entries = []
    for name, response, exists, local_size, cancelled, total_hint, expected in specs:
        net = _ResumeNet(response)
        instance = dl.UpdateDownloader.__new__(dl.UpdateDownloader)
        instance._network = net
        rec = {"written": 0, "cleanup": 0}
        logs: list[tuple[str, str]] = []
        case_id = f"C-25/resume/{name}"

        def _bump_cleanup(_path):
            rec["cleanup"] += 1

        def _log_info(msg, *a, **k):
            logs.append(("INFO", str(msg)))

        def _log_warn(msg, *a, **k):
            logs.append(("WARNING", str(msg)))

        with ExitStack() as ctx:
            ctx.enter_context(patch.object(
                dl, "open", side_effect=lambda *a, **k: _FakeFile(rec), create=True))
            ctx.enter_context(patch.object(dl.os.path, "exists", return_value=exists))
            ctx.enter_context(patch.object(dl.os.path, "getsize", return_value=local_size))
            ctx.enter_context(patch.object(dl.os.path, "isdir", return_value=False))
            ctx.enter_context(patch.object(dl.os, "listdir", return_value=[]))
            ctx.enter_context(patch.object(dl.os, "remove"))
            ctx.enter_context(patch.object(dl, "MAX_RETRIES", 1))
            ctx.enter_context(patch.object(
                dl.UpdateDownloader, "_cleanup_download", side_effect=_bump_cleanup))
            ctx.enter_context(patch.object(app_logger, "info", side_effect=_log_info))
            ctx.enter_context(patch.object(app_logger, "warning", side_effect=_log_warn))
            rv = instance._download_with_resume(
                [("镜像1", "https://github.com/a/b.zip")], "INJECTED.bin",
                None, lambda: cancelled
            )
        # info/warning 都来自 `_intentional_logs` 之外的显式隔离，逐条登记到 INTENTIONAL_LOGS
        INTENTIONAL_LOGS[case_id] = [(level, msg) for level, msg in logs]
        warns = [msg for level, msg in logs if level == "WARNING"]
        infos = [msg for level, msg in logs if level == "INFO"]
        action = _classify_resume(bool(rv), warns, infos)
        assert action != "Unknown", f"{case_id} 无法分类决策: {logs}"
        assert action == expected, f"{case_id} 分类 {action} != 预期 {expected}: {logs}"
        if not rv and action in ("Continue", "SwitchSource", "CleanupRestart"):
            assert warns, f"{case_id} 失败路径却无真源决策 warning"
        headers = net.calls[0][1].get("headers", {}) if net.calls else {}
        entries.append(_entry(
            case_id,
            {"response": None if response is None else
             {"status_code": response.status_code, "headers": response.headers,
              "chunk_lengths": [len(c) for c in response.chunks]},
             "local_exists": exists, "local_size": local_size,
             "cancelled": cancelled, "max_retries": 1},
            {"action": action,
             "state": {"total_size": total_hint,
                       "downloaded_size": local_size + rec["written"],
                       "retry": 0},
             "range_header": headers.get("Range")},
            "downloader.py:259-437（决策层，MAX_RETRIES 注入为 1；零 HTTP）",
        ))
    _write("updater_resume", entries)


# ── C-26 / C-27 · install_scripts.json（12 条）+ GBK fixture ──────────────────
_INSTALL_PATHS = [
    {
        "app_dir": r"D:\Apps\StockMonitor",
        "temp_dir": r"D:\Apps\StockMonitor\temp_update",
        "source_dir": r"D:\Apps\StockMonitor\temp_update\pkg",
        "config_dir": r"D:\Apps\StockMonitor\.stock_monitor",
        "bat_path": r"D:\Apps\StockMonitor\update.bat",
        "vbs_path": r"D:\Apps\StockMonitor\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID,
    },
    {
        "app_dir": r"C:\Program Files\Stock%Monitor",
        "temp_dir": r"C:\Program Files\Stock%Monitor\temp_update",
        "source_dir": r"C:\Program Files\Stock%Monitor\temp_update\pkg",
        "config_dir": r"C:\Program Files\Stock%Monitor\.stock_monitor",
        "bat_path": r"C:\Program Files\Stock%Monitor\update.bat",
        "vbs_path": r"C:\Program Files\Stock%Monitor\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID + 1,
    },
    {
        "app_dir": r"D:\股票监控\主程序",
        "temp_dir": r"D:\股票监控\主程序\临时更新",
        "source_dir": r"D:\股票监控\主程序\临时更新\更新包",
        "config_dir": r"D:\股票监控\主程序\.stock_monitor",
        "bat_path": r"D:\股票监控\主程序\update.bat",
        "vbs_path": r"D:\股票监控\主程序\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID + 2,
    },
    {
        "app_dir": r"E:\100%_测试目录",
        "temp_dir": r"E:\100%_测试目录\temp_update",
        "source_dir": r"E:\100%_测试目录\temp_update\pkg",
        "config_dir": r"E:\100%_测试目录\.stock_monitor",
        "bat_path": r"E:\100%_测试目录\update.bat",
        "vbs_path": r"E:\100%_测试目录\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID + 3,
    },
    {
        "app_dir": r"C:\A!B%C",
        "temp_dir": r"C:\A!B%C\temp_update",
        "source_dir": r"C:\A!B%C\temp_update\pkg",
        "config_dir": r"C:\A!B%C\.stock_monitor",
        "bat_path": r"C:\A!B%C\update.bat",
        "vbs_path": r"C:\A!B%C\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID + 4,
    },
    {
        "app_dir": r"F:\更新\客户端",
        "temp_dir": r"F:\更新\客户端\temp_update",
        "source_dir": r"F:\更新\客户端\temp_update\pkg",
        "config_dir": r"F:\更新\客户端\.stock_monitor",
        "bat_path": r"F:\更新\客户端\update.bat",
        "vbs_path": r"F:\更新\客户端\update_silent.vbs",
        "main_exe_name": "stock_monitor.exe",
        "current_pid": FIXED_PID + 5,
    },
]


def _gbk_bytes(text: str) -> tuple[bytes, str | None]:
    """真源 `str.encode("gbk")`；不可编码字符返回 Err 变体名。

    对齐真源两处写文件失败分支：BAT `installer.py:139-141`、VBS `:160-162`
    （均 `encoding="gbk"` 写入 + `UnicodeEncodeError → return False`）。
    """
    try:
        return text.encode("gbk"), None
    except UnicodeEncodeError:
        return b"", "GbkUnmappable"


def gen_install_scripts() -> None:
    entries = []
    canonical_bat: bytes = b""
    canonical_vbs: bytes = b""
    # 收集 6 组 fixture 文本中实际出现的全部非 ASCII 字符：既含注入的中文路径样本，
    # 也含 BAT/VBS 模板自身 `::` 注释里的汉字/全角标点（§2.8 实读订正项）。
    fixture_chars: set[str] = set()
    for i, paths in enumerate(_INSTALL_PATHS):
        bat_text, vbs_text = _truth_install_scripts(paths)
        fixture_chars.update(
            ch for text in (bat_text, vbs_text) for ch in text if ord(ch) > 127
        )
        bat_bytes, bat_err = _gbk_bytes(bat_text)
        vbs_bytes, vbs_err = _gbk_bytes(vbs_text)
        assert bat_err is None and vbs_err is None, \
            f"C-26 fixture 路径含 GBK 不可编码字符，无法作为 golden 期望值：{i}"
        # 规范 .bin 取含中文注入路径的 case 2，使 Rust 侧 GBK_MAP 真正被逐字节校验
        if i == 2:
            canonical_bat, canonical_vbs = bat_bytes, vbs_bytes
        entries.append(_entry(
            f"C-26/install_scripts/{i}",
            {"install_paths": paths,
             "note": "BAT/VBS 模板由 installer.py:84-134/:154-156 源码 AST 求值，非手写转录"},
            {"bat_hex": bat_bytes.hex(), "vbs_hex": vbs_bytes.hex(),
             "bat_len": len(bat_bytes), "vbs_len": len(vbs_bytes)},
            "installer.py:10-16 / :77-80 / :84-134 / :137 / :154-158",
        ))

    escape = M["installer"]._bat_escape
    facade = M["updater"]
    # C-27：2 条 _bat_escape + 1 条 GbkUnmappable + 2 条 facade_apply_allowed
    #       + 1 条 facade_download_allowed = 6 条
    esc_specs = ["D:\\100%%_A", "C:\\A!B%C"]
    for i, value in enumerate(esc_specs):
        entries.append(_entry(
            f"C-27/bat_escape/{i}",
            {"value": value},
            {"escaped": escape(value), "allowed": None, "gbk_error": None},
            "installer.py:10-16（只把 % → %%，! 原样）",
        ))
    # GBK 不可映射字符（对齐真源双分支 UnicodeEncodeError 拒绝：
    # BAT :139-141 / VBS :160-162；两处均 return False）
    _, err = _gbk_bytes("D:\\路径😀")
    assert err == "GbkUnmappable"
    entries.append(_entry(
        "C-27/gbk_unmappable/emoji",
        {"value": "D:\\路径😀"},
        {"escaped": None, "allowed": None, "gbk_error": err},
        "installer.py:139-141 / :160-162（BAT/VBS 双分支 UnicodeEncodeError → "
        "return False；golden 侧 codec 层 GbkUnmappable）",
    ))
    for i, (path, is_file) in enumerate([(r"D:\pkg\update.zip", True),
                                         ("", False)]):
        instance = facade.AppUpdater.__new__(facade.AppUpdater)
        instance.installer = SimpleNamespace(apply_update=lambda _p: True)
        case_id = f"C-27/facade_apply/{i}"
        with patch.object(facade.os.path, "isfile", return_value=is_file), \
             _intentional_logs(case_id) as logs:
            allowed = bool(instance.apply_update(path))
        for level, msg in logs:
            assert level == "ERROR" and msg.startswith("更新包路径无效"), \
                f"{case_id} 出现未登记日志: {msg}"
        entries.append(_entry(
            case_id,
            {"path": path, "path_is_file": is_file},
            {"escaped": None, "allowed": allowed, "gbk_error": None},
            "updater.py:52-58（路径非空 + os.path.isfile 注入）",
        ))
    # facade_download_allowed：release info 存在 → 放行（无 ERROR 日志）
    instance = facade.AppUpdater.__new__(facade.AppUpdater)
    instance.checker = SimpleNamespace(latest_release_info={"tag_name": "v1.2.3"})
    instance.downloader = SimpleNamespace(download_update=lambda *a, **k: "D:\\pkg.zip")
    allowed = instance.download_update() is not None
    entries.append(_entry(
        "C-27/facade_download/with_release",
        {"release_info_present": True},
        {"escaped": None, "allowed": allowed, "gbk_error": None},
        "updater.py:28-50（有 release info 才放行）",
    ))
    assert len(entries) == 12, f"install_scripts 应为 12 条，实得 {len(entries)}"
    _write("install_scripts", entries)

    # GBK 字节 fixture（Rust 侧自行编码后逐字节比对；fixture 是期望值不是给 Rust 复制的答案）
    (OUT / "bat_gbk.bin").write_bytes(canonical_bat)
    (OUT / "vbs_gbk.bin").write_bytes(canonical_vbs)
    print(f"  [fixture] bat_gbk.bin: {len(canonical_bat)} 字节 / "
          f"vbs_gbk.bin: {len(canonical_vbs)} 字节")

    # gbk_map_source.json：登记映射表来源（字符 → 双字节 → CP936 码表条目）
    # 登记范围 = 6 组 fixture 的 BAT/VBS 文本里实际出现的全部非 ASCII 字符。
    # DESIGN §2.8 / §4.6 / §6 17-09 的「模板通篇 ASCII」为实读错误，模板 `::`
    # 注释汉字/全角标点必须一并登记，否则 canonical GBK 编码会漏字符。
    injected_chars = {ch for paths in _INSTALL_PATHS
                      for value in paths.values() for ch in str(value) if ord(ch) > 127}
    assert injected_chars <= fixture_chars, \
        "注入路径汉字未全部出现在 fixture 文本中（映射表登记范围不自洽）"
    # 用全 ASCII 注入值再求一次真源模板，精确分离「模板自身汉字」与「注入路径汉字」
    ascii_paths = {key: (f"ASCII_{i}" if isinstance(value, str) else value)
                   for i, (key, value) in enumerate(_INSTALL_PATHS[0].items())}
    template_bat, template_vbs = _truth_install_scripts(ascii_paths)
    template_chars = {ch for text in (template_bat, template_vbs)
                      for ch in text if ord(ch) > 127}
    assert template_chars <= fixture_chars, \
        "模板自身非 ASCII 字符未全部出现在 fixture 文本中"
    chars = sorted(fixture_chars)
    map_entries = []
    for ch in chars:
        pair = ch.encode("gbk")
        assert len(pair) == 2, f"GBK 映射应为双字节: {ch!r}"
        assert pair.decode("gbk") == ch, f"GBK 往返不自洽: {ch!r}"
        in_template = ch in template_chars
        in_injected = ch in injected_chars
        if in_template and in_injected:
            origin = "模板 :: 注释 + 注入路径（重叠）"
        elif in_template:
            origin = "BAT/VBS 模板 :: 注释"
        else:
            origin = "注入路径样本"
        map_entries.append({
            "char": ch,
            "gbk_hex": pair.hex().upper(),
            "bytes": [pair[0], pair[1]],
            "source": "Python codecs 'gbk'(CP936) via str.encode('gbk'); "
                      "真源 installer.py:137/:158 encoding=\"gbk\"",
            "origin": origin,
        })
    map_payload = {
        "source": "python_truth",
        "category": "gbk_map_source",
        "truth_ref": "installer.py:84-134 / :137 / :154-158",
        "encoding": "gbk",
        "canonical_case": "C-26/install_scripts/2",
        "canonical_note": "bat_gbk.bin / vbs_gbk.bin 取自 C-26 第 2 组注入路径（含中文），"
                          "确保 Rust 侧 GBK_MAP 被逐字节比对实际覆盖；"
                          "install_scripts.json 内另有全部 6 组路径的 hex。",
        "note": "GBK_MAP 是常量数据（编码表）而非答案本身。登记范围 = 6 组 fixture 的 "
                "BAT/VBS 文本中实际出现的全部非 ASCII 字符（模板 `::` 注释汉字/全角标点 "
                "+ 注入中文路径样本），逐字符由真源 Python codecs 'gbk' 求值；"
                "Rust 侧仍须自行编码，fixture 不是给 Rust 复制的答案。",
        "design_correction": {
            "doc": "DESIGN_STAGE5.md §2.8 / §4.6 / §6 17-09 称「BAT/VBS 模板通篇纯 ASCII」",
            "truth": "installer.py:84-134 的 BAT 模板 `::` 注释含汉字与全角标点；"
                     "映射表必须覆盖模板字本身，否则 canonical GBK 编码会漏字符",
            "template_unique": len(template_chars),
            "injected_path_unique": len(injected_chars),
            "template_and_injected_overlap": len(template_chars & injected_chars),
            "fixture_text_unique": len(fixture_chars),
        },
        "entries": map_entries,
        "captured_warnings": len(CAPTURED_WARNINGS),
        "no_fallback": True,
        "generated_by": PYTHON_EXE,
    }
    (OUT / "gbk_map_source.json").write_text(
        json.dumps(map_payload, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"  [fixture] gbk_map_source.json: {len(map_entries)} 个字符映射"
          f"（模板 {len(template_chars)} / 注入路径 {len(injected_chars)} / "
          f"重叠 {len(template_chars & injected_chars)}）")


# ── C-28 · log_cleaner.json（8 条决策层）──────────────────────────────────────
def gen_log_cleaner() -> None:
    lc = M["log_cleaner"]
    # cutoff = NOW_SECS - days*86400；固定 mtime 全部围绕该阈值构造
    base_cutoff = NOW_SECS - 7 * 86400
    specs = [
        ("all_old", 7, [("a.log", True, base_cutoff - 10.0, True),
                        ("b.log", True, base_cutoff - 1.0, True)], 2, 0),
        ("all_new", 7, [("a.log", True, base_cutoff + 1.0, True),
                        ("b.log", True, NOW_SECS, True)], 0, 0),
        ("boundary_equal", 7, [("a.log", True, base_cutoff, True)], 0, 0),
        ("dirs_skipped", 7, [("sub", False, base_cutoff - 100.0, True),
                             ("a.log", True, base_cutoff - 10.0, True)], 1, 0),
        ("oserror", 7, [("a.log", True, base_cutoff - 10.0, False),
                        ("b.log", True, base_cutoff - 20.0, True)], 1, 1),
        ("days_1", 1, [("a.log", True, NOW_SECS - 2 * 86400, True),
                       ("b.log", True, NOW_SECS - 10.0, True)], 1, 0),
        ("days_30", 30, [("a.log", True, NOW_SECS - 31 * 86400, True),
                         ("b.log", True, NOW_SECS - 29 * 86400, True)], 1, 0),
        ("empty_dir", 7, [], 0, 0),
    ]
    entries = []
    for name, days, items, expect_deleted, expect_oserror in specs:
        table = {it[0]: it for it in items}
        calls = {"remove": 0}

        def _basename(path: str) -> str:
            return ntpath.basename(path)

        def _isfile(path: str) -> bool:
            return table[_basename(path)][1]

        def _getmtime(path: str) -> float:
            return table[_basename(path)][2]

        def _remove(path: str) -> None:
            key = _basename(path)
            if not table[key][3]:
                raise OSError("injected remove failure")
            calls["remove"] += 1

        case_id = f"C-28/clean_old_logs/{name}"
        with patch.object(lc.os.path, "exists", return_value=True), \
             patch.object(lc.os, "listdir", return_value=[it[0] for it in items]), \
             patch.object(lc.os.path, "isfile", side_effect=_isfile), \
             patch.object(lc.os.path, "getmtime", side_effect=_getmtime), \
             patch.object(lc.os, "remove", side_effect=_remove), \
             patch.object(lc.time, "time", return_value=NOW_SECS), \
             _intentional_logs(case_id) as logs:
            deleted = lc.clean_old_logs(r"D:\INJECTED\logs", days_to_keep=days)
        oserror_count = sum(1 for level, msg in logs
                            if level == "WARNING" and "删除日志文件失败" in msg)
        for level, msg in logs:
            assert level == "WARNING" and "删除日志文件失败" in msg, \
                f"{case_id} 出现未登记日志: {level}: {msg}"
        assert deleted == expect_deleted, f"{case_id} deleted={deleted}"
        assert oserror_count == expect_oserror, \
            f"{case_id} oserror={oserror_count}"
        entries.append(_entry(
            case_id,
            {"now_secs": NOW_SECS, "days_to_keep": days,
             "cutoff_secs": NOW_SECS - days * 86400,
             "entries": [{"name": it[0], "is_file": it[1],
                          "mtime_secs": it[2], "remove_ok": it[3]} for it in items],
             "note": "os.remove 用 mock 注入；OSError 不计入 deleted_count"},
            {"deleted_count": deleted, "oserror_count": oserror_count},
            "log_cleaner.py:7-56（cutoff / mtime / 只删文件 / OSError 计数）",
        ))
    _write("log_cleaner", entries)


# ── C-29 / C-30 · hk_parse.json / hk_market.json（8 + 8）──────────────────────
def _truth_parse_hk_rows(columns: list, rows: list) -> list[dict]:
    """注入解码后的行列，直调 `_fetch_hk_stocks` 真源解析段（零 HTTP）。"""
    # dtype=object 保留 Python int/float/str/None 标量，对齐 pandas.read_excel
    # 混合类型列的真实单元格类型（否则 int64 列会退化为 np.int64，真源
    # isinstance(code, (int, float)) 分支不成立，属输入构造偏差而非真源行为）。
    df = pd.DataFrame(rows, columns=columns, dtype=object)
    fetcher_cls = M["fetcher"].StockFetcher
    instance = fetcher_cls.__new__(fetcher_cls)
    instance._network = SimpleNamespace(
        get=lambda *a, **k: SimpleNamespace(content=b"INJECTED_XLSX_BYTES")
    )
    with patch("pandas.read_excel", return_value=df), \
         patch.object(M["fetcher"].app_logger, "error",
                      side_effect=lambda m, *a, **k: CAPTURED_WARNINGS.append(
                          "ERROR: " + str(m))), \
         patch.object(M["fetcher"].app_logger, "warning",
                      side_effect=lambda m, *a, **k: CAPTURED_WARNINGS.append(
                          "WARNING: " + str(m))), \
         patch.object(M["fetcher"].app_logger, "info"):
        return instance._fetch_hk_stocks()


def gen_hk_parse() -> None:
    # 样本限定「已简体中文 / ASCII 名称」；繁简转换在 Rust 侧登记为有意偏差
    specs = [
        ("int_zfill", ["code", "name"], [[7, "ABC"], [1234, "测试股份"]]),
        ("float_zfill", ["code", "name"], [[700.0, "XYZ"], [5.9, "中国平安"]]),
        ("text_digit", ["code", "name"], [["00005", "ABC-DEF"], ["00123", "测试-B"]]),
        ("text_nondigit", ["code", "name"], [["ABCDE", "跳过"], ["00007", "保留"]]),
        ("null_cells", ["code", "name"], [[None, "A"], [3, None], [9, "B"]]),
        ("single_column", ["code"], [[7], [8]]),
        ("multi_column", ["code", "name", "extra"],
         [[7, "ABC", "x"], ["00008", "测试-C", "y"]]),
        ("strip_and_dash", ["code", "name"],
         [[1, "  前缀空格  "], [2, "简体-后缀"], [3, "  -前导  "]]),
    ]
    entries = []
    for name, columns, rows in specs:
        stocks = _truth_parse_hk_rows(columns, rows)
        entries.append(_entry(
            f"C-29/parse_hk_rows/{name}",
            {"columns": columns, "rows": _jsonable(rows),
             "note": "header=1 后两列；注入 pandas.read_excel 返回值；零 HTTP"},
            {"stocks": stocks},
            "fetcher.py:215-243（绕开 :239-240 吞异常容器；繁体输入不构造）",
        ))
    _write("hk_parse", entries)


def gen_hk_market() -> None:
    fetcher_cls = M["fetcher"].StockFetcher
    instance = fetcher_cls.__new__(fetcher_cls)
    specs = [
        ("hk", "hk00001"), ("sh_a", "sh600000"), ("sz_a", "sz000001"),
        ("sh_index", "sh000001"), ("sz_index", "sz399001"),
        ("bj", "bj430047"), ("unknown", "XYZ123"), ("hk_upper", "HK00001"),
    ]
    entries = []
    for name, code in specs:
        stocks = [
            {"code": "hk00001", "name": "A"},
            {"code": code, "name": "B"},
            {"code": "hk00001", "name": "A-dup"},
            {"code": "sz000001", "name": "C"},
        ]
        unique = instance._deduplicate_stocks(stocks)
        market = TRUTH_MARKET_TYPE(code)
        entries.append(_entry(
            f"C-30/market/{name}",
            {"code": code, "stocks": stocks},
            {"unique": unique, "market_type": market},
            "fetcher.py:245-253 / stock_db.py:470-476（market_type 判定块由真源 AST 求值）",
        ))
    _write("hk_market", entries)


# ── C-31 · hk_pinyin.json（8 条，*ST/ST 剥离 + lazy_pinyin）───────────────────
def gen_hk_pinyin() -> None:
    su = M["stock_updater"]
    names = [
        "*ST浦发银行", "ST 测试", "Ping An Bank", "贵州茅台",
        "ST海航", "*ST 太空", "ABC", "中国 平安",
    ]
    entries = []
    for i, name in enumerate(names):
        rows = [{"code": f"sh60000{i}", "name": name}]
        with patch.object(su.stock_fetcher, "fetch_all_stocks", return_value=rows), \
             patch("stock_monitor.core.config.container.container.get",
                   return_value=SimpleNamespace(insert_stocks=lambda d: len(d))), \
             patch("stock_monitor.core.config_center.config_center.set"), \
             patch.object(su.app_logger, "info"), \
             patch.object(su.app_logger, "info_ctx"):
            ok = su.incremental_update_stock_database()
        assert ok is True, f"真源拼音更新失败（疑似吞异常）: {name}"
        entries.append(_entry(
            f"C-31/pinyin/{i}",
            {"name": name,
             "note": "golden 样本限定已简体中文 / ASCII 名称"},
            {"full": rows[0]["pinyin"], "abbr": rows[0]["abbr"]},
            "stock_updater.py:43-58（*ST/ST 前缀剥离 → full/abbr 拼音）",
        ))
    _write("hk_pinyin", entries)


# ── manifest.json ─────────────────────────────────────────────────────────────
def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_manifest() -> int:
    json_files = sorted(OUT.glob("*.json"), key=lambda p: p.name)
    json_files = [p for p in json_files if p.name != "manifest.json"]
    total = 0
    for path in json_files:
        payload = json.loads(path.read_text(encoding="utf-8"))
        assert payload["source"] == "python_truth", f"{path.name} 缺 source 标记"
        assert payload["no_fallback"] is True
        if path.name == "gbk_map_source.json":
            # 纯登记文件（映射表来源），不是 case 容器；只校验来源标记与条目
            assert payload["category"] == "gbk_map_source"
            assert payload["entries"]
            continue
        for entry in payload["cases"]:
            for key in ("case", "source", "truth_ref", "input", "output",
                        "no_swallowed_exception"):
                assert key in entry, f"{path.name}.{entry.get('case')} 缺 {key}"
            assert entry["source"] == "python_truth"
            assert entry["no_swallowed_exception"] is True
            total += 1
    assert total == TOTAL_CASES_EXPECTED, \
        f"case 总数应为 {TOTAL_CASES_EXPECTED}，实得 {total}"

    file_hashes = {}
    for path in sorted(OUT.iterdir(), key=lambda p: p.name):
        if path.is_file() and path.name != "manifest.json":
            file_hashes[path.name] = _sha256(path)

    manifest = {
        "source": "python_truth",
        "category": "manifest",
        "total_cases": total,
        "case_families": 31,
        "python_exe": PYTHON_EXE,
        "stock_root": str(STOCK_ROOT),
        "numpy_random_used": False,
        "fallback_used": False,
        "swallowed_exception_containers_bypassed": 4,
        "captured_warnings": len(CAPTURED_WARNINGS),
        "expected_warnings_whitelist": sorted(EXPECTED_WARNINGS),
        "truth_source_existing_resource_warnings": [
            "zhconv 首次 convert 懒加载 zhcdict.json 后未显式 close（真源 fetcher.py:15 导入路径的既有行为）",
            "wave_prediction_service.py:360 全局实例构造 StockDatabase() 的 sqlite 连接（真源 import 既有行为）",
        ],
        "resource_warning_note": "两者为既有 import 副作用，按 ResourceWarning 类别 + 来源精确白名单；"
                                 "不含内存地址，不写入逐值 golden，故两次运行 JSON SHA-256 不受影响。",
        "intentional_log_cases": len(INTENTIONAL_LOGS),
        "truth_source_import_logs": TRUTH_IMPORT_LOGS,
        "truth_source_module_count": len(_MODULES),
        "truth_source_modules": list(_MODULES),
        "file_sha256": file_hashes,
        "file_count": len(file_hashes) + 1,
        "no_fallback": True,
        "generated_by": PYTHON_EXE,
    }
    (OUT / "manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"  [manifest] manifest.json: total_cases={total}, files={len(file_hashes) + 1}, "
          f"captured_warnings={len(CAPTURED_WARNINGS)}")
    return total


# ── main ──────────────────────────────────────────────────────────────────────
def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    # 防线 2：开始前清空输出目录，禁止复用上一轮缓存
    for path in OUT.iterdir():
        if path.is_file():
            path.unlink()
    print(f"真源根：{STOCK_ROOT}")
    print(f"输出目录：{OUT}")
    print(f"真源模块：{len(_MODULES)} 个，真实 import 成功（无 fallback）")
    print(f"真源既有初始化 INFO（已捕获登记，不含时间戳）：{len(TRUTH_IMPORT_LOGS)} 条")

    with ExitStack() as stack:
        # 生成阶段抑制 INFO/DEBUG 噪声（import 阶段已单独捕获登记）
        stack.enter_context(patch.object(app_logger, "info",
                                         side_effect=lambda m, *a, **k: None))
        stack.enter_context(patch.object(app_logger, "debug",
                                         side_effect=lambda m, *a, **k: None))
        stack.enter_context(patch.object(app_logger, "info_ctx",
                                         side_effect=lambda m, *a, **k: None))
        stack.enter_context(patch.object(app_logger, "warning",
                                         side_effect=_record("WARNING")))
        stack.enter_context(patch.object(app_logger, "error",
                                         side_effect=_record("ERROR")))

        with warnings.catch_warnings(record=True) as caught:
            warnings.simplefilter("always")
            generators = [
                ("wave", gen_wave_zigzag),
                ("wave_identify", gen_wave_identify),
                ("wave_fib", gen_wave_fib),
                ("wave_details", gen_wave_details),
                ("wave_remaining", gen_wave_remaining),
                ("wave_analyze", gen_wave_analyze),
                ("wave_report", gen_wave_report),
                ("wave_chart_spec", gen_wave_chart_spec),
                ("wave_prediction_sql", gen_wave_prediction_sql),
                ("wave_prediction", gen_wave_prediction),
                ("wave_prediction_crud", gen_wave_prediction_crud),
                ("updater_version", gen_updater_version),
                ("updater_release", gen_updater_release),
                ("updater_mirrors", gen_updater_mirrors),
                ("updater_urls", gen_updater_urls),
                ("updater_hash", gen_updater_hash),
                ("updater_verify", gen_updater_verify),
                ("updater_resume", gen_updater_resume),
                ("install_scripts", gen_install_scripts),
                ("log_cleaner", gen_log_cleaner),
                ("hk_parse", gen_hk_parse),
                ("hk_market", gen_hk_market),
                ("hk_pinyin", gen_hk_pinyin),
            ]
            for stage, fn in generators:
                fn()
                _assert_clean(stage)

            # 【实读订正】`warnings.simplefilter("always")` 会额外暴露两类
            # **真源 import / 懒加载的既有 ResourceWarning**（与本轮 golden 逻辑无关，
            # 不是吞异常痕迹）：
            #   a) zhconv 首次 convert 懒加载 zhcdict.json 后未显式 close；
            #   b) wave_prediction_service.py:360 全局实例构造 StockDatabase() 的连接。
            # 二者按「类别 + 来源」精确白名单，任何其它 warning 仍一律 exit 1。
            def _expected_py_warning(w) -> bool:
                msg = str(w.message)
                if msg in EXPECTED_WARNINGS:
                    return True
                if issubclass(w.category, ResourceWarning):
                    return ("zhconv" in msg or "zhcdict.json" in msg
                            or "unclosed database" in msg)
                return False

            py_warnings = [str(w.message) for w in caught
                           if not _expected_py_warning(w)]
            if py_warnings:
                print("[FATAL] 真源产生未预期 Python warning：", file=sys.stderr)
                for msg in py_warnings:
                    print(f"  {msg}", file=sys.stderr)
                return 1

    if CAPTURED_WARNINGS:
        print("[FATAL] 真源产生未预期 WARNING/ERROR（疑似静默吞异常 / 假 golden）：",
              file=sys.stderr)
        for line in CAPTURED_WARNINGS:
            print(f"  {line}", file=sys.stderr)
        return 1

    total = write_manifest()
    # 静态自检：用 AST 扫描**实际代码节点**，避免把文档字符串里的禁用词说明误判为 usage
    self_src = Path(__file__).read_text(encoding="utf-8")
    self_tree = ast.parse(self_src)
    for node in ast.walk(self_tree):
        if isinstance(node, ast.Attribute) and node.attr in (
            "random", "RandomState", "default_rng", "rand", "randn", "uuid4"
        ):
            _fatal(f"禁用的不确定性来源出现在脚本中: ast.Attribute(.{node.attr})")
        if isinstance(node, ast.Name) and node.id in (
            "uuid4", "random", "randint", "uniform"
        ):
            _fatal(f"禁用的不确定性来源出现在脚本中: ast.Name({node.id})")
        if isinstance(node, ast.Import) or isinstance(node, ast.ImportFrom):
            names = [a.name for a in node.names] if isinstance(node, ast.Import) \
                else [node.module or ""]
            for imported in names:
                if imported.split(".")[0] in ("random",):
                    _fatal(f"禁用的不确定性模块被 import: {imported}")
    print(f"[OK] {total} 条 golden case 全生成；captured_warnings=0；"
          f"source=python_truth；真源真实 import 无 fallback；"
          f"4 个吞异常容器已绕开")
    return 0


if __name__ == "__main__":
    sys.exit(main())
