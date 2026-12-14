# -*- coding: utf-8 -*-
"""阶段 4 信号闭环离线 parity：Python 真源 golden ↔ Rust 重新发射产物逐字段对拍。

设计依据：`DESIGN_STAGE4.md` §8.2 / §8.3 / §8.5 / §8.6 / §8.8，G07～G10。

硬约束：
  - **默认强制重新发射 Rust 产物**：先删除旧产物，再跑
    `STAGE4_EMIT=1 cargo test -p stock-core --test stage4_signals -- --nocapture`，
    产物写到 `out/stage4_rust/stage4_signals.json`；**不读预置旧文件**
    （沿用阶段 3 QA 重点 2）。
  - `--no-emit`：删除实验专用开关，不发射、只读现有产物；产物缺失时
    `check(False, ...)` **致命**（不得降级为 skip），`exit 1` 且失败项 > 0。
  - 逐字段比对：遍历 golden 每条 `output` 的每个字段，与 Rust 产物同名
    case 的同名字段比对；**不做整体对象相等**，便于定位差异字段。
  - 容差：**纯算术 `abs(a-b) <= 1e-9`**；文本 / 枚举 / int / 信号名 / bool
    **逐字符零容差**；**不放宽容差**（K10）。
  - `check()` 失败即计入 FAILURES 并致命（`sys.exit(1)`）；`warn_skip()`
    **仅在 `except Exception` 分支**调用并计入 SKIPS，绝不把 `check(False)`
    降级为 skip（阶段 3 QA 重点 4）。
  - 来源校验：每条 golden 顶层与 case 均须 `source == "python_truth"`，
    否则 `check(False, ...)` 致命（防止「自己对自己」）。
  - Q-23 Round 1：显式锁定 6 个新增 case 的逐字段比对与「今日轨迹 / 历史复盘」
    语义反向守卫，补齐原先 `history_list=None` 造成的覆盖缺口。
  - 零网络：脚本只调本地 cargo、读本地 JSON，不发起任何网络请求。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_stage4_signals.py
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_stage4_signals.py --no-emit
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "out" / "stage4_golden"
RUST_DIR = ROOT / "out" / "stage4_rust"
RUST_ARTIFACT = RUST_DIR / "stage4_signals.json"
REPORT_PATH = ROOT / "out" / "stage4_parity_report.txt"

CATEGORIES = [
    "signal_names", "macd_bottom", "macd_top", "macd_none", "divergence_text",
    "volume_pulse", "intensity_score", "signal_records", "push_decisions",
    "cache_parse", "merge_signals", "report_triggers",
]

# Q-23 Round 1：新增 6 个 parity case（真源「今日轨迹」/「历史复盘」语义拆分 +
# `merge_signals_text` 的 history 非空分支）。原先 611 PASS 的 merge golden 全传
# `history_list=None`，未覆盖该分支；此处逐条显式锁定，防止「没有就不比」蒙混。
Q23_REQUIRED_CASES = (
    "today_track_nonempty",
    "today_track_empty",
    "merge_with_history",
    "backtest_stats_icon_bolt",
    "backtest_stats_icon_warn",
    "backtest_stats_below_threshold",
)

# Q-B / G16：开局实读记录的 SHA-256 基线（Cargo.toml / Cargo.lock 零改动）。
# 基线于阶段 5 A28 合法补 `readme = "README.md"`（[package] 空行替换、净增 0 行）后
# 重新取值：仅 stock-core / stock-app 两份整文件哈希随已裁决的元数据变更更新，
# 根 Cargo.toml 与 Cargo.lock 仍为阶段 4 原值；断言条数与强度不变。
# 2026-12-14 方案B M4：stock-app 移除 eframe/egui、整栈 Slint 化（用户已裁决），
# Cargo.lock 与 stock-app/Cargo.toml 整文件哈希随之更新；根 Cargo.toml 未变。
CARGO_BASELINE = {
    "Cargo.toml": "5fd2ac6207d43338c4937c185c7575da9db7af51a5aaf2abe936711ea2c40ca8",
    # 2026-12-01 方案B M1：用户拍板新增 slint（Slint 设置窗独立进程），
    # Cargo.lock 与 stock-app/Cargo.toml 整文件哈希随之更新；根 Cargo.toml 未变。
    "Cargo.lock": "799f5d13de31d3c90410bff5e1d96bfa60d2de5530ff523dc79132726e0751f9",
    "stock-core/Cargo.toml": "39412f433c533bfefb7adb67c49467fb661865c192935fb5c1f8f5f0086f8e8a",
    "stock-app/Cargo.toml": "be9df7777548ef35cff106e5ed1cc1c2fbbdbfc6edaf485b11966c9c0bd95b80",
}

TOLERANCE = 1e-9
PASSES: list[str] = []
FAILURES: list[str] = []
SKIPS: list[str] = []


def check(cond: bool, msg: str) -> None:
    """沿用 `parity_stage3_exports.py:53-59`：失败计入 FAILURES 并最终致命。"""
    if cond:
        PASSES.append(msg)
        print(f"  [PASS] {msg}")
    else:
        FAILURES.append(msg)
        print(f"  [FAIL] {msg}")


def warn_skip(msg: str) -> None:
    """仅在 `except Exception`（第三方 / 数据缺失）分支调用，计入 SKIPS。"""
    SKIPS.append(msg)
    print(f"  [SKIP] {msg}")


def load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def emit_rust_artifacts() -> bool:
    """强制重新发射 Rust 产物：先删旧产物，再 `STAGE4_EMIT=1 cargo test`。"""
    cargo = shutil.which("cargo")
    if not cargo:
        check(False, "cargo 可用（默认强制重新发射 Rust 产物）")
        return False
    # 不读预置旧文件：发射前删除产物，发射失败必然导致产物缺失 → 致命。
    if RUST_ARTIFACT.exists():
        RUST_ARTIFACT.unlink()
    env = dict(os.environ)
    env["STAGE4_EMIT"] = "1"
    cmd = [
        cargo, "test", "-p", "stock-core", "--test", "stage4_signals", "--", "--nocapture",
    ]
    proc = subprocess.run(
        cmd, cwd=str(ROOT), env=env, capture_output=True, text=True,
    )
    tail = ((proc.stdout or "") + (proc.stderr or "")).strip()[-1800:]
    if tail:
        print("  ---- cargo emit ----")
        print(tail)
        print("  --------------------")
    check(proc.returncode == 0, f"cargo test --test stage4_signals 退出码 0（实得 {proc.returncode}）")
    regenerated = RUST_ARTIFACT.exists()
    check(regenerated, "Rust 产物重新生成（不读预置旧文件）")
    return proc.returncode == 0 and regenerated


def verify_cargo_zero_diff() -> None:
    """G16：Cargo.toml / Cargo.lock 零改动（哈希基线核对，本地 stdlib，不联网）。"""
    try:
        import hashlib

        for rel, expected in CARGO_BASELINE.items():
            path = ROOT / rel
            actual = hashlib.sha256(path.read_bytes()).hexdigest()
            check(actual == expected, f"{rel} SHA-256 零改动（Q-B）")
    except Exception as exc:  # 第三方 / 数据缺失分支才可 skip
        warn_skip(f"Cargo 零 diff 可选哈希核对不可用：{exc!r}")


def compare_value(path: str, golden: object, rust: object) -> tuple[bool, str]:
    """递归逐值比对；返回 (是否相等, 定位信息)。容差按 §8.3 分层，不放宽。"""
    if golden is None or rust is None:
        ok = golden is None and rust is None
        return ok, f"{path}: null 一致（golden={golden!r}, rust={rust!r}）"
    if isinstance(golden, bool) or isinstance(rust, bool):
        ok = type(golden) is bool and type(rust) is bool and golden == rust
        return ok, f"{path}: bool 零容差（golden={golden!r}, rust={rust!r}）"
    if isinstance(golden, int) and isinstance(rust, int):
        return golden == rust, f"{path}: int 逐值相等（golden={golden}, rust={rust}）"
    if isinstance(golden, float) and isinstance(rust, (int, float)):
        ok = isinstance(rust, (int, float)) and abs(golden - float(rust)) <= TOLERANCE
        return ok, f"{path}: 纯算术 1e-9（golden={golden!r}, rust={rust!r}）"
    if isinstance(golden, str) and isinstance(rust, str):
        return golden == rust, f"{path}: 文本逐字符零容差（golden={golden!r}, rust={rust!r}）"
    if isinstance(golden, str) or isinstance(rust, str):
        return False, f"{path}: 类型不一致（golden={type(golden).__name__}, rust={type(rust).__name__}）"
    if isinstance(golden, list) and isinstance(rust, list):
        if len(golden) != len(rust):
            return False, f"{path}: 数组长度不等（{len(golden)} vs {len(rust)}）"
        for i, (gv, rv) in enumerate(zip(golden, rust)):
            ok, detail = compare_value(f"{path}[{i}]", gv, rv)
            if not ok:
                return False, detail
        return True, f"{path}: 数组 {len(golden)} 项逐项一致"
    if isinstance(golden, dict) and isinstance(rust, dict):
        if set(golden) != set(rust):
            return False, f"{path}: 字段集合不等（{sorted(golden)} vs {sorted(rust)}）"
        for key in sorted(golden):
            ok, detail = compare_value(f"{path}.{key}", golden[key], rust[key])
            if not ok:
                return False, detail
        return True, f"{path}: 对象 {len(golden)} 字段逐项一致"
    if isinstance(golden, (int, float)) and isinstance(rust, (int, float)):
        # golden 为 int、rust 为 float（或反之）：仍按纯算术 1e-9，但要求数值相等。
        ok = abs(float(golden) - float(rust)) <= TOLERANCE
        return ok, f"{path}: 混合数值 1e-9（golden={golden!r}, rust={rust!r}）"
    return False, f"{path}: 类型不一致（golden={type(golden).__name__}, rust={type(rust).__name__}）"


def load_goldens() -> list[tuple[str, dict]]:
    """读 12 类 golden；缺失 / 来源不符一律 `check(False)` 致命，不 skip。"""
    payloads: list[tuple[str, dict]] = []
    for category in CATEGORIES:
        path = GOLDEN / f"{category}.json"
        if not path.exists():
            check(False, f"golden 文件存在：{path.name}（须先跑 gen_stage4_golden.py）")
            continue
        try:
            payload = load_json(path)
        except Exception as exc:
            check(False, f"{path.name} 可读且为合法 JSON：{exc!r}")
            continue
        check(payload.get("source") == "python_truth",
              f"{category}.json 顶层 source == python_truth（防自己对自己）")
        cases = payload.get("cases")
        if not isinstance(cases, list) or not cases:
            check(False, f"{category}.json 含非空 cases 数组")
            continue
        for entry in cases:
            name = entry.get("case", "<无名>")
            check(entry.get("source") == "python_truth",
                  f"{category}.{name} source == python_truth（防自己对自己）")
            check(bool(entry.get("truth_ref")), f"{category}.{name} 带 truth_ref（真源行号）")
            check(entry.get("no_swallowed_exception") is True,
                  f"{category}.{name} no_swallowed_exception（防假 golden）")
            if category == "intensity_score":
                check(entry.get("neutral_ta") is True,
                      f"{category}.{name} neutral_ta（中性 TA 列注入，§8.5）")
                check(entry.get("excluded_section") == "quant_engine.py:435-486",
                      f"{category}.{name} excluded_section（范围收缩，16-09/16-10）")
        payloads.append((category, payload))
    # Q-23 Round 1：6 个新增 case 必须在 golden 中真实存在（补齐 history 非空覆盖缺口）。
    merge_cases = {
        e.get("case")
        for category, payload in payloads
        if category == "merge_signals"
        for e in payload.get("cases", [])
    }
    for name in Q23_REQUIRED_CASES:
        check(name in merge_cases,
              f"merge_signals.{name}: Q-23 新增 golden case 必须存在（真源真实调用）")
    check(len(payloads) == len(CATEGORIES),
          f"12 类 golden 全部加载（实得 {len(payloads)}）")
    return payloads


def compare_goldens(payloads: list[tuple[str, dict]], rust_cases: dict | None) -> None:
    """逐字段比对；`rust_cases is None` 表示产物缺失（删除实验预期失败）。"""
    if rust_cases is None:
        for category, _ in payloads:
            check(False,
                  f"{category}: Rust 产物 {RUST_ARTIFACT.name} 缺失（--no-emit 删除实验预期失败）")
        for name in Q23_REQUIRED_CASES:
            check(False,
                  f"merge_signals.{name}: Q-23 新增 case 无法逐字段比对（删除实验预期失败）")
        return
    total_fields = 0
    compared: set[str] = set()
    for category, payload in payloads:
        print(f"\n=== {category}.json ===")
        for entry in payload["cases"]:
            name = entry["case"]
            compared.add(f"{category}.{name}")
            has_case = name in rust_cases
            check(has_case, f"{category}.{name}: Rust 产物含同名 case")
            if not has_case:
                continue
            golden_out = entry["output"]
            rust_out = rust_cases[name]
            if golden_out is None:
                check(rust_out is None, f"{category}.{name}: output 为 null 一致")
                total_fields += 1
                continue
            if isinstance(golden_out, dict):
                check(isinstance(rust_out, dict),
                      f"{category}.{name}: Rust output 为对象")
                if not isinstance(rust_out, dict):
                    continue
                for key in sorted(golden_out):
                    has_key = key in rust_out
                    check(has_key, f"{category}.{name}.{key}: Rust 含同名字段")
                    if not has_key:
                        continue
                    ok, detail = compare_value(
                        f"{category}.{name}.{key}", golden_out[key], rust_out[key]
                    )
                    check(ok, detail)
                    total_fields += 1
                # 字段集合相等（仍属逐字段定位，不做整体对象相等）
                check(set(golden_out) == set(rust_out),
                      f"{category}.{name}: 字段集合一致（{sorted(golden_out)}）")
            else:
                ok, detail = compare_value(f"{category}.{name}", golden_out, rust_out)
                check(ok, detail)
                total_fields += 1
    # Q-23 Round 1：锁定 6 个新增 case 确实走完了逐字段比对（不是「没有就不比」）。
    for name in Q23_REQUIRED_CASES:
        check(f"merge_signals.{name}" in compared,
              f"merge_signals.{name}: Q-23 新增 case 已完成逐字段比对")
    # Q-23 语义反向守卫：防止「两侧都错但一致」的假对拍（真源 :14-20 / :104-115）。
    for category, payload in payloads:
        if category != "merge_signals":
            continue
        for entry in payload["cases"]:
            if entry["case"] == "merge_with_history":
                cycle_info = entry["output"]["merged"]["cycle_info"]
                check("今日轨迹" in cycle_info and "历史复盘" not in cycle_info,
                      "merge_with_history.cycle_info 追加「今日轨迹」且不含「历史复盘」（真源 :104-115）")
            if entry["case"] == "today_track_nonempty":
                text = entry["output"]["text"]
                check(text.startswith("\n今日轨迹：") and " → " in text,
                      "today_track_nonempty.text 为真源「今日轨迹」文案（:14-20）")
    print(f"\n逐字段比对共 {total_fields} 项")


def write_report() -> None:
    report = [
        "阶段 4 信号闭环 parity 报告",
        f"golden：{GOLDEN}",
        f"Rust 产物：{RUST_ARTIFACT}",
        f"容差：纯算术 {TOLERANCE:g}；文本/枚举/int/信号名/bool 零容差",
        "",
        f"通过 {len(PASSES)} / 跳过 {len(SKIPS)} / 失败 {len(FAILURES)}",
        "",
        "[SKIP]",
        *[f"  - {m}" for m in SKIPS],
        "",
        "[FAIL]",
        *[f"  - {m}" for m in FAILURES],
        "",
        "说明：golden 由 Python 真源真实 import 生成（无 fallback、captured_warnings=0）；",
        "说明：Rust 产物默认强制重新发射（STAGE4_EMIT=1），--no-emit 仅用于删除实验。",
        "说明：评分 golden 注入中性 TA 列并标注 excluded_section=quant_engine.py:435-486。",
    ]
    REPORT_PATH.parent.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text("\n".join(report), encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="阶段 4 信号闭环离线 parity")
    parser.add_argument(
        "--no-emit", action="store_true",
        help="删除实验：不重新发射 Rust 产物，仅读现有产物（产物缺失应 exit 1）",
    )
    args = parser.parse_args()

    print(f"golden 目录：{GOLDEN}")
    print(f"Rust 产物：{RUST_ARTIFACT}")

    if not args.no_emit:
        print("\n=== 强制重新发射 Rust 产物（STAGE4_EMIT=1）===")
        ok = emit_rust_artifacts()
        if not ok:
            print("[FATAL] Rust 产物发射失败，终止比对（不读预置旧文件）", file=sys.stderr)
    else:
        print("\n=== --no-emit：不发射，仅读现有 Rust 产物 ===")

    payloads = load_goldens()
    verify_cargo_zero_diff()

    rust_cases: dict | None = None
    if RUST_ARTIFACT.exists():
        try:
            artifact = load_json(RUST_ARTIFACT)
            check(artifact.get("source") == "rust_emit",
                  "Rust 产物 source == rust_emit（来源校验）")
            maybe_cases = artifact.get("cases")
            if isinstance(maybe_cases, dict):
                rust_cases = maybe_cases
                check(len(rust_cases) >= 58,
                      f"Rust 产物覆盖 ≥58 个 case（Q-23 后，实得 {len(rust_cases)}）")
            else:
                check(False, "Rust 产物 cases 为对象")
        except Exception as exc:
            check(False, f"Rust 产物可读且为合法 JSON：{exc!r}")
    else:
        check(False, f"Rust 产物存在：{RUST_ARTIFACT}（默认须重新发射）")

    compare_goldens(payloads, rust_cases)
    write_report()

    print("\n" + "=" * 68)
    print(f"通过 {len(PASSES)} / 跳过 {len(SKIPS)} / 失败 {len(FAILURES)}")
    print(f"报告：{REPORT_PATH}")
    if FAILURES:
        print("[FATAL] parity 存在失败项（不放宽容差，须修 Rust 实现或 golden 构造）",
              file=sys.stderr)
        return 1
    print("阶段 4 信号闭环 parity：全部通过")
    return 0


if __name__ == "__main__":
    sys.exit(main())
