# -*- coding: utf-8 -*-
"""阶段 5「长尾」离线 parity：Python 真源 golden ↔ Rust 重新发射产物逐字段对拍。

设计依据：`DESIGN_STAGE5.md` §3.6（T05 / M20）、§4.2（246 case）、§4.3（逐字段容差）、
§4.4（五重防假对拍）、§4.6（A19 GBK 校准）、§4.7（M20 规格）、§5 G12~G15。

五重防假对拍守卫（任一失败即 `check(False)` → 报告落地 → `sys.exit(1)`）：
  1. **case 集合严格一致**：golden 侧 246 条 ⟷ Rust 侧 246 条，缺 / 多一律 FAIL；
     并复核 `manifest.total_cases == 246` 与 `case_families == 31`。
  2. **`source` 标记区分**：golden 顶层 / 每条 case 必须 `python_truth`；Rust 产物顶层
     必须 `rust_emit`；出现 `python_truth` 的 Rust 产物立即判 `self-echo detected`。
  3. **逐字段比对完成**：按 `case` 名逐字段递归比对，含字段集合比对（多 / 少字段 FAIL）、
     浮点 `abs(a-b) <= 1e-9`、文本 / 枚举 / int / bool / null 零容差；
     246 条 case 全部走完比对，`skipped = 0`，禁止「只比交集」。
  4. **不可导入对照**：静态扫描 `gen_stage5_golden.py` 的「真源真实 import、ImportError
     即 exit 1、无 fallback、无 np.random」；并以子进程注入 import blocker 实跑
     「真源不可导入 → exit 1」反事实（不触碰任何 golden 文件）。
  5. **必需 case 存在性显式锁定**：`REQUIRED_CASES`（沿用阶段 4
     `parity_stage4_signals.py` 的 `Q23_REQUIRED_CASES` 写法）在 golden 与 Rust 两侧
     逐条显式 `check`，并锁定这些 case 已完成逐字段比对。

其它硬约束：
  - **默认无条件强制重新发射**：先 `unlink()` 旧产物，再以 `STAGE5_EMIT=1` 跑
    `cargo test -p stock-core --test stage5_longtail -- --nocapture`；不读旧产物。
  - **`--no-emit` 是删除实验专用开关**：该分支不发射、不读缓存、不做比对，直接
    `check(False, "[FATAL] missing rust artifact ...")` → `exit 1`（期望失败）。
  - **GBK 校准口径（§4.2 / G14 / §4.6 双时点）**：只断言两个 `.bin`、6 组 hex、
    12 条 `install_scripts` case 的 `input`/`output`、246 case 集合不变 +
    `MANIFEST_SHA_CONSISTENT=True`；**不断言 `install_scripts.json` 一字节未变**
    （C-27 的 `truth_ref` 元数据合法订正已使该断言 stale）。
  - 禁 fallback / 禁吞异常 / 禁降级 / 禁相对容差 / 禁把 `null` 折叠 / 禁跳过 case。
  - 零 HTTP / 零网络 / 零凭据 / 零实发；只调本地 cargo、读本地文件。

用法：
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_stage5_longtail.py
  D:\\code\\stock\\.venv\\Scripts\\python.exe scripts\\parity_stage5_longtail.py --no-emit
"""

from __future__ import annotations

import argparse
import ast
import hashlib
import json
import math
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "out" / "stage5_golden"
RUST_DIR = ROOT / "out" / "stage5_rust"
RUST_ARTIFACT = RUST_DIR / "stage5_longtail.json"
REPORT_PATH = ROOT / "out" / "stage5_parity_report.txt"
GEN_SCRIPT = ROOT / "scripts" / "gen_stage5_golden.py"
EMIT_TEST = ROOT / "stock-core" / "tests" / "stage5_longtail.rs"

# 23 个 case 文件承载 31 个 C-xx 家族（多个 C 家族合并进同一 JSON）。
CASE_FILES = (
    "hk_market",
    "hk_parse",
    "hk_pinyin",
    "install_scripts",
    "log_cleaner",
    "updater_hash",
    "updater_mirrors",
    "updater_release",
    "updater_resume",
    "updater_urls",
    "updater_verify",
    "updater_version",
    "wave_analyze",
    "wave_chart_spec",
    "wave_details",
    "wave_fib",
    "wave_identify",
    "wave_prediction",
    "wave_prediction_crud",
    "wave_prediction_sql",
    "wave_remaining",
    "wave_report",
    "wave_zigzag",
)

TOTAL_CASES = 246
CASE_FAMILIES = 31
GOLDEN_FILE_COUNT = 27

# G14 校准：`install_scripts.json` 12 条 case 的 (case, input, output) 规范化 JSON
# 串联后的 SHA-256 基线。只锁 case 数据，不锁整文件字节（C-27 truth_ref 合法变化）。
# 基线按与下方 G14 校验函数完全相同的规范化算法，从当前权威 golden 实测取值：
# 按 case 名排序 → 逐条 {"case","input","output"} 紧凑 JSON（sort_keys=True）→
# LF 串联 → SHA-256。`install_scripts.json` 整文件 SHA-256=4bfd91ef… 已由 manifest
# 锁定，故该 digest 锁的是「12 条 case 的 input/output 逐值不变」；任何改动都会 FAIL。
CASE_IO_BASELINE = "24a081be3de5da591d535aa41ec64bf60962ebd6abd8bd891ec311e1338d83e8"

# `.bin` canonical 组：C-26 第 3 组固定注入路径（`D:\股票监控\主程序`）。
BAT_BIN_LEN = 1645
VBS_BIN_LEN = 79
CANONICAL_HEX_CASE = "C-26/install_scripts/2"

# 沿用 `parity_stage4_signals.py:66-71` 的 SHA-256 基线写法。
# 根 Cargo.toml / Cargo.lock 相对阶段 4 基线未变，可整文件锁定；
# 4 份 crate Cargo.toml 因 A28 合法落地 `readme` / `documentation`（净增 0 行）
# 整文件哈希已变化，故改为锁定 `[dependencies]` / `[dev-dependencies]` 段（G18）。
# 2026-12-31 v1.1.0：迁移到 D:\code\stock、升版 1.1.0、stock-app 新增在线更新依赖 reqwest/zip/sha2；
# 根 Cargo.toml / Cargo.lock 与 stock-app [dependencies] 基线哈希按当前仓库同步更新。
CARGO_WHOLE_BASELINE = {
    "Cargo.toml": "f961d0ac3122587d8c745796a049ea9bef58a71f1e21c108eef547a5dec71bf6",
    "Cargo.lock": "68cc6c87dddb0ed226bcf8653baa0fd4bf067be29eb423c0044677c410e6ab91",
}
CARGO_DEP_BASELINE = {
    "Cargo.toml": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    "stock-core/Cargo.toml": "df0a93fe1c620c7b464f5bc9ae331cb2d59a3ed406ed89dc87b5910568974feb",
    "stock-app/Cargo.toml": "fc4094ec87a56d71d83866d009fa957011f7d38b1addd4c3115cb6843923c923",
    "easyquotation/Cargo.toml": "5d8d94afb821a484941aac36e5be0bea7758b70c1a55fc26b584336398f317c8",
    "pyeasyquotation/Cargo.toml": "54dec1d756ae2b4488d001fc34d2595ef66cde93eea7fa83c2802494af54b5be",
}

# 五重防线 5：必需 case 存在性显式锁定（每个 C-xx 家族代表 + A19 GBK 6 组 + 防假关键分支）。
REQUIRED_CASES = (
    "C-01/detect_zigzag/up",
    "C-02/helper/make_zigzag_point",
    "C-03/four_points/up_clean",
    "C-04/three_points/lhl_bull_3",
    "C-05/identify_current_wave/few_extremes",
    "C-06/fibonacci/two_up",
    "C-07/wave_details/two_up",
    "C-08/remaining/two_up_0",
    "C-09/analyze/up",
    "C-10/get_prev_next_wave/1",
    "C-11/report_text/1_bullish",
    "C-12/text_analysis/0",
    "C-13/major_sub/w",
    "C-14/chart_spec/n0_cw0",
    "C-15/sql/INSERT_PREDICTION_SQL",
    "C-15/sql/UNVERIFIED_SQL",
    "C-16/prediction_math/0",
    "C-17/crud/empty",
    "C-18/version/plain",
    "C-19/release/v_prefix",
    "C-20/mirrors/list_3",
    "C-21/urls/empty",
    "C-22/is_official_url/0",
    "C-23/is_valid_sha256/0",
    "C-23/sha256_hex_upper/0",
    "C-23/extract_body_sha256/0",
    "C-24/verify/no_hash_200",
    "C-25/resume/success_200",
    "C-26/install_scripts/0",
    "C-26/install_scripts/1",
    "C-26/install_scripts/2",
    "C-26/install_scripts/3",
    "C-26/install_scripts/4",
    "C-26/install_scripts/5",
    "C-27/bat_escape/0",
    "C-27/gbk_unmappable/emoji",
    "C-27/facade_apply/0",
    "C-27/facade_download/with_release",
    "C-28/clean_old_logs/all_old",
    "C-29/parse_hk_rows/int_zfill",
    "C-30/market/hk",
    "C-31/pinyin/0",
)

TOLERANCE = 1e-9
PASSES: list[str] = []
FAILURES: list[str] = []
SKIPS: list[str] = []
STATS: dict[str, object] = {
    "total": 0,
    "matched": 0,
    "mismatch": 0,
    "skipped": 0,
    "compared_fields": 0,
    "required_locked": 0,
    "manifest_sha_consistent": False,
    "rust_source": "",
    "golden_source": "python_truth",
    "captured_warnings": None,
    "fallback_used": None,
    "numpy_random_used": None,
    "no_emit_experiment": "exit 1 (expected)",
    "unimportable_control": "not run",
    "gbk_bin_bytes": 0,
    "gbk_hex_groups": 0,
    "case_io_baseline": False,
    "install_scripts_byte_assertion": "NOT USED (stale: C-27 truth_ref metadata)",
}


def check(cond: bool, msg: str) -> None:
    """守卫断言：`False` 立即写报告并 `sys.exit(1)`，绝不降级为 skip / warning。"""
    if cond:
        PASSES.append(msg)
        print(f"  [PASS] {msg}")
        return
    FAILURES.append(msg)
    print(f"  [FAIL] {msg}")
    write_report()
    print(f"[FATAL] {msg}", file=sys.stderr)
    sys.exit(1)


def load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def sha256_bytes(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def dep_segment_blob(path: Path) -> bytes:
    """提取 Cargo.toml 中所有 `*dependencies*` 段的有效行（去注释 / 去空行）。"""
    kept: list[str] = []
    in_deps = False
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_deps = "dependencies" in stripped
            continue
        if in_deps and stripped and not stripped.startswith("#"):
            kept.append(stripped)
    return "\n".join(kept).encode("utf-8")


def write_report() -> None:
    """把 PASS/FAIL 总数与关键计数写入 `out/stage5_parity_report.txt`。"""
    report = [
        "阶段 5 长尾 parity 报告（T05 / M20）",
        f"golden：{GOLDEN}",
        f"Rust 产物：{RUST_ARTIFACT}",
        f"容差：纯算术 {TOLERANCE:g}；文本/枚举/int/信号名/bool/null 零容差；字段集合严格相等",
        "",
        f"通过 {len(PASSES)} / 跳过 {len(SKIPS)} / 失败 {len(FAILURES)}",
        f"total={STATS['total']} / matched={STATS['matched']} / "
        f"mismatch={STATS['mismatch']} / skipped={STATS['skipped']}",
        f"compared_fields={STATS['compared_fields']}",
        f"required_cases_locked={STATS['required_locked']}/{len(REQUIRED_CASES)}",
        "",
        "── 五重防假对拍守卫 ──",
        f"1) case 集合严格一致：golden={STATS['total']} / rust={STATS['matched'] + STATS['mismatch']} "
        f"/ manifest.total_cases={TOTAL_CASES} / case_families={CASE_FAMILIES}",
        f"2) source 标记：golden={STATS['golden_source']} / rust={STATS['rust_source']} "
        "/ self-echo detected=0",
        f"3) 逐字段比对完成：compared_fields={STATS['compared_fields']} / skipped=0 / "
        "字段集合比对启用 / null 不折叠",
        f"4) 不可导入对照：{STATS['unimportable_control']}（exit 1 为期望结果）",
        f"5) 必需 case 显式锁定：{STATS['required_locked']}/{len(REQUIRED_CASES)} 条两侧均存在且已比对",
        "",
        "── golden 防假元数据 ──",
        f"captured_warnings={STATS['captured_warnings']}",
        f"fallback_used={STATS['fallback_used']} / numpy_random_used={STATS['numpy_random_used']}",
        f"MANIFEST_SHA_CONSISTENT={STATS['manifest_sha_consistent']}",
        "",
        "── A19 GBK 校准（§4.2 / G14 / §4.6 双时点）──",
        f"bat_gbk.bin={BAT_BIN_LEN}B / vbs_gbk.bin={VBS_BIN_LEN}B 逐字节断言",
        f"6 组 hex 断言组数={STATS['gbk_hex_groups']} / canonical={CANONICAL_HEX_CASE}",
        f"12 条 install_scripts case 的 input/output SHA-256 基线锁定={STATS['case_io_baseline']}",
        f"246 case 集合不变={STATS['total'] == TOTAL_CASES}",
        f"install_scripts.json 一字节未变断言：{STATS['install_scripts_byte_assertion']}",
        "",
        "── 删除实验 / 反事实登记 ──",
        f"no_emit_experiment={STATS['no_emit_experiment']}（expected failure，stderr 含 "
        "'[FATAL] missing rust artifact'）",
        "gbk_counterfactual=exit 1 (expected)：GBK_MAP 改错 1 字节 / 删除 .bin 均会使本 parity FAIL",
        "",
        "[SKIP]",
        *[f"  - {m}" for m in SKIPS],
        "",
        "[FAIL]",
        *[f"  - {m}" for m in FAILURES],
        "",
        "说明：golden 由 Python 真源真实 import 生成（无 fallback、captured_warnings=0）；",
        "说明：Rust 产物默认强制重新发射（STAGE5_EMIT=1），--no-emit 仅用于删除实验且必然 exit 1；",
        "说明：Rust 侧只读 golden 的固定构造 input，禁止读取 output（静态扫描守护）；",
        "说明：全程零 HTTP / 零网络 / 零凭据 / 零实发，所有断言离线。",
    ]
    REPORT_PATH.parent.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text("\n".join(report) + "\n", encoding="utf-8")


def verify_manifest() -> None:
    """防线 1/2：manifest 元数据 + 27 文件 SHA-256 一致性。"""
    path = GOLDEN / "manifest.json"
    check(path.is_file(), "manifest.json 存在（防线 2：不可导入时 golden 不得复用）")
    manifest = load_json(path)
    check(manifest.get("source") == "python_truth", "manifest.source == python_truth")
    check(manifest.get("total_cases") == TOTAL_CASES, f"manifest.total_cases == {TOTAL_CASES}")
    check(manifest.get("case_families") == CASE_FAMILIES, f"manifest.case_families == {CASE_FAMILIES}")
    check(manifest.get("captured_warnings") == 0, "manifest.captured_warnings == 0（防线 3）")
    check(manifest.get("fallback_used") is False, "manifest.fallback_used is False（防线 1）")
    check(manifest.get("no_fallback") is True, "manifest.no_fallback is True（防线 1）")
    check(manifest.get("numpy_random_used") is False, "manifest.numpy_random_used is False（§4.5）")
    check(
        manifest.get("swallowed_exception_containers_bypassed") == 4,
        "manifest.swallowed_exception_containers_bypassed == 4（防线 4）",
    )
    STATS["captured_warnings"] = manifest.get("captured_warnings")
    STATS["fallback_used"] = manifest.get("fallback_used")
    STATS["numpy_random_used"] = manifest.get("numpy_random_used")

    file_sha = manifest.get("file_sha256")
    check(isinstance(file_sha, dict) and len(file_sha) == GOLDEN_FILE_COUNT - 1,
          f"manifest.file_sha256 覆盖 {GOLDEN_FILE_COUNT - 1} 个产物")
    on_disk = sorted(p.name for p in GOLDEN.iterdir() if p.is_file())
    check(len(on_disk) == GOLDEN_FILE_COUNT, f"golden 目录恰好 {GOLDEN_FILE_COUNT} 个文件")
    for name, expected in sorted(file_sha.items()):
        target = GOLDEN / name
        check(target.is_file(), f"manifest 登记文件存在：{name}")
        check(sha256_bytes(target) == expected, f"manifest SHA-256 一致：{name}")
    STATS["manifest_sha_consistent"] = True


def _attribute_chain(node: ast.Attribute) -> str:
    """把 `np.random.uniform` 这类属性访问还原为点分串，供 AST 级静态门禁使用。"""
    parts: list[str] = [node.attr]
    cur: ast.AST = node.value
    while isinstance(cur, ast.Attribute):
        parts.append(cur.attr)
        cur = cur.value
    if not isinstance(cur, ast.Name):
        return ""
    parts.append(cur.id)
    parts.reverse()
    return ".".join(parts)


def verify_truth_import_guard() -> None:
    """防线 4：不可导入对照（静态源码扫描 + 子进程 exit 1 反事实，不触碰 golden 文件）。"""
    source = GEN_SCRIPT.read_text(encoding="utf-8")
    check("importlib.import_module" in source, "gen_stage5_golden.py 使用真源真实 import（无手写常量）")
    check("except ImportError" in source, "gen_stage5_golden.py 含 ImportError 分支")
    check("_fatal(" in source and "sys.exit(1)" in source,
          "gen_stage5_golden.py ImportError 分支必须 sys.exit(1)（禁止 fallback 兜底）")
    # 静态扫描落在**可执行 AST** 上：golden 生成脚本的 docstring / 注释里写有
    # 「全文禁 np.random」这类禁令说明，纯文本 substring 会误伤；AST 级检查
    # 只认真实属性访问节点，强度不低于原文本扫描，且不会误判说明文字。
    tree = ast.parse(source, filename=str(GEN_SCRIPT))
    random_attrs = [
        chain
        for node in ast.walk(tree)
        if isinstance(node, ast.Attribute)
        for chain in (_attribute_chain(node),)
        if chain.startswith("np.random")
        or chain.startswith("random.")
        or chain == "uuid.uuid4"
    ]
    check(not random_attrs,
          f"gen_stage5_golden.py 可执行 AST 无 np.random / random.* / uuid4 随机输入"
          f"（§4.5，命中={random_attrs}）")

    probe = (
        "import sys, importlib\n"
        "class _Blocker:\n"
        "    def find_spec(self, fullname, path=None, target=None):\n"
        "        if fullname == 'stock_monitor' or fullname.startswith('stock_monitor.'):\n"
        "            raise ImportError('stage5 unimportable control')\n"
        "        return None\n"
        "sys.meta_path.insert(0, _Blocker())\n"
        "try:\n"
        "    importlib.import_module('stock_monitor.version')\n"
        "except ImportError:\n"
        "    sys.exit(1)\n"
        "sys.exit(0)\n"
    )
    proc = subprocess.run(
        [sys.executable, "-c", probe], cwd=str(ROOT), capture_output=True, text=True,
    )
    check(proc.returncode == 1,
          f"不可导入对照：真源被屏蔽时必须 exit 1（实得 {proc.returncode}，禁止 fallback）")
    STATS["unimportable_control"] = f"exit {proc.returncode} (expected)"


def verify_cargo_zero_diff() -> None:
    """G18：Cargo 依赖零改动（沿用 `parity_stage4_signals.py:66-71` 的 SHA-256 基线写法）。"""
    for rel, expected in CARGO_WHOLE_BASELINE.items():
        check(sha256_bytes(ROOT / rel) == expected, f"{rel} 整文件 SHA-256 零改动（阶段 4 基线）")
    for rel, expected in CARGO_DEP_BASELINE.items():
        actual = hashlib.sha256(dep_segment_blob(ROOT / rel)).hexdigest()
        check(actual == expected, f"{rel} [dependencies] 段 SHA-256 零改动（A28 后口径）")


def verify_static_no_echo() -> None:
    """G21 / §4.4 防线 5：Rust emit 测试不得读 golden output / 不得 include golden 字节。"""
    check(EMIT_TEST.is_file(), "stage5_longtail.rs 存在（Rust emit 集成测试）")
    source = EMIT_TEST.read_text(encoding="utf-8")
    forbidden = (
        '["output"]',
        'get("output")',
        ".get(\"output\")",
        "include_bytes!",
        "include_str!",
        "--no-emit",
        "reqwest",
        "TcpStream",
        "std::net",
    )
    for token in forbidden:
        check(token not in source, f"stage5_longtail.rs 不含禁用标记 {token!r}（防自证 / 零网络）")
    check("STAGE5_EMIT" in source, "stage5_longtail.rs 受 STAGE5_EMIT 开关控制")
    check("rust_emit" in source, "stage5_longtail.rs 写 source=rust_emit")


def load_goldens() -> list[tuple[str, str, dict]]:
    """防线 1/2/5：加载 23 个家族 JSON，逐条校验来源与防假字段，返回 (类别, case名, case体)。"""
    entries: list[tuple[str, str, dict]] = []
    for category in CASE_FILES:
        path = GOLDEN / f"{category}.json"
        check(path.is_file(), f"golden 文件存在：{path.name}")
        payload = load_json(path)
        check(payload.get("source") == "python_truth",
              f"{category}.json 顶层 source == python_truth（防自己对自己）")
        check(payload.get("captured_warnings") == 0, f"{category}.json captured_warnings == 0")
        check(payload.get("no_fallback") is True, f"{category}.json no_fallback is True")
        cases = payload.get("cases")
        check(isinstance(cases, list) and len(cases) > 0, f"{category}.json 含非空 cases 数组")
        for entry in cases:
            name = str(entry.get("case", "<无名>"))
            check(entry.get("source") == "python_truth",
                  f"{category}.{name} source == python_truth（防自己对自己）")
            check(bool(entry.get("truth_ref")), f"{category}.{name} 带 truth_ref（真源行号）")
            check(entry.get("no_swallowed_exception") is True,
                  f"{category}.{name} no_swallowed_exception is True（防线 4）")
            check("input" in entry and "output" in entry,
                  f"{category}.{name} 同时含 input / output")
            entries.append((category, name, entry))
    names = [name for _, name, _ in entries]
    check(len(names) == len(set(names)), "golden case 名全局唯一（无重复）")
    check(len(entries) == TOTAL_CASES, f"golden 合计 {TOTAL_CASES} 条 case（实得 {len(entries)}）")
    golden_names = set(names)
    for name in REQUIRED_CASES:
        check(name in golden_names, f"必需 case 在 golden 中存在：{name}")
    return entries


def verify_gbk_calibration(entries: list[tuple[str, str, dict]]) -> None:
    """§4.2 / G14：只锁 .bin、6 组 hex、12 条 case 的 input/output 与 246 集合。"""
    by_name = {name: entry for _, name, entry in entries}
    bat_bin = GOLDEN / "bat_gbk.bin"
    vbs_bin = GOLDEN / "vbs_gbk.bin"
    check(bat_bin.is_file() and vbs_bin.is_file(), "bat_gbk.bin / vbs_gbk.bin 存在（删除实验 C）")
    bat = bat_bin.read_bytes()
    vbs = vbs_bin.read_bytes()
    check(len(bat) == BAT_BIN_LEN, f"bat_gbk.bin 长度 == {BAT_BIN_LEN}B（实得 {len(bat)}）")
    check(len(vbs) == VBS_BIN_LEN, f"vbs_gbk.bin 长度 == {VBS_BIN_LEN}B（实得 {len(vbs)}）")
    manifest = load_json(GOLDEN / "manifest.json")
    check(hashlib.sha256(bat).hexdigest() == manifest["file_sha256"]["bat_gbk.bin"],
          "bat_gbk.bin SHA-256 与 manifest 一致")
    check(hashlib.sha256(vbs).hexdigest() == manifest["file_sha256"]["vbs_gbk.bin"],
          "vbs_gbk.bin SHA-256 与 manifest 一致")

    hex_cases = [name for name in by_name if name.startswith("C-26/install_scripts/")]
    check(len(hex_cases) == 6, f"6 组 GBK hex case 存在（实得 {len(hex_cases)}）")
    for name in sorted(hex_cases):
        out = by_name[name]["output"]
        bat_hex, vbs_hex = out["bat_hex"], out["vbs_hex"]
        check(isinstance(bat_hex, str) and len(bat_hex) % 2 == 0, f"{name}.bat_hex 为合法偶数长 hex")
        check(isinstance(vbs_hex, str) and len(vbs_hex) % 2 == 0, f"{name}.vbs_hex 为合法偶数长 hex")
        bat_bytes, vbs_bytes = bytes.fromhex(bat_hex), bytes.fromhex(vbs_hex)
        check(len(bat_bytes) == out["bat_len"], f"{name}.bat_hex 解码长度 == bat_len（逐字节口径）")
        check(len(vbs_bytes) == out["vbs_len"], f"{name}.vbs_hex 解码长度 == vbs_len（逐字节口径）")
        if name == CANONICAL_HEX_CASE:
            check(bat_bytes == bat, f"{name}.bat_hex 与 bat_gbk.bin 逐字节相等")
            check(vbs_bytes == vbs, f"{name}.vbs_hex 与 vbs_gbk.bin 逐字节相等")
    STATS["gbk_hex_groups"] = len(hex_cases)
    STATS["gbk_bin_bytes"] = len(bat) + len(vbs)

    install_cases = [name for name in by_name if name.startswith("C-26/") or name.startswith("C-27/")]
    check(len(install_cases) == 12, f"12 条 install_scripts case 集合不变（实得 {len(install_cases)}）")
    blobs: list[str] = []
    for name in sorted(install_cases):
        entry = by_name[name]
        blobs.append(json.dumps(
            {"case": name, "input": entry["input"], "output": entry["output"]},
            ensure_ascii=False, sort_keys=True, separators=(",", ":"),
        ))
    digest = hashlib.sha256("\n".join(blobs).encode("utf-8")).hexdigest()
    check(digest == CASE_IO_BASELINE,
          "12 条 install_scripts case 的 input/output 逐值未变（G14 校准基线）")
    STATS["case_io_baseline"] = True

    check(len(by_name) == TOTAL_CASES and len(entries) == TOTAL_CASES,
          f"246 case 集合不变（不扩到 247 / 不缩到 245）")


def emit_rust_artifacts() -> None:
    """防线 5：默认无条件强制重新发射，先删旧产物再跑 cargo test。"""
    cargo = shutil.which("cargo")
    check(cargo is not None, "cargo 可用（默认强制重新发射 Rust 产物）")
    RUST_DIR.mkdir(parents=True, exist_ok=True)
    if RUST_ARTIFACT.exists():
        RUST_ARTIFACT.unlink()
    env = dict(os.environ)
    env["STAGE5_EMIT"] = "1"
    cmd = [str(cargo), "test", "-p", "stock-core", "--test", "stage5_longtail", "--", "--nocapture"]
    proc = subprocess.run(cmd, cwd=str(ROOT), env=env, capture_output=True, text=True)
    tail = ((proc.stdout or "") + (proc.stderr or "")).strip()[-1600:]
    if tail:
        print("  ---- cargo emit ----")
        print(tail)
        print("  --------------------")
    check(proc.returncode == 0,
          f"cargo test --test stage5_longtail 退出码 0（实得 {proc.returncode}）")
    check(RUST_ARTIFACT.is_file(), "Rust 产物重新生成（不读预置旧文件）")


def load_rust_artifact() -> dict:
    """防线 2：Rust 产物 source 必须是 rust_emit；python_truth 即自证回显。"""
    artifact = load_json(RUST_ARTIFACT)
    source = artifact.get("source")
    if source == "python_truth":
        check(False, "[FATAL] self-echo detected：Rust 产物把 golden 原样回显")
    check(source == "rust_emit", "Rust 产物 source == rust_emit（防线 2 / 防自证循环）")
    STATS["rust_source"] = str(source)
    cases = artifact.get("cases")
    check(isinstance(cases, dict), "Rust 产物 cases 为对象（case 名 → output）")
    check(len(cases) == TOTAL_CASES, f"Rust 产物覆盖 {TOTAL_CASES} 条 case（实得 {len(cases)}）")
    return cases


def compare_value(path: str, golden: object, rust: object) -> tuple[bool, str]:
    """§4.3 递归逐值比对：返回 (是否相等, 定位信息)；字段集合不等一律 FAIL。"""
    if golden is None or rust is None:
        return golden is None and rust is None, (
            f"{path}: null 零容差（truth={golden!r}, rust={rust!r}）"
        )
    if isinstance(golden, bool) or isinstance(rust, bool):
        ok = type(golden) is bool and type(rust) is bool and golden == rust
        return ok, f"{path}: bool 零容差（truth={golden!r}, rust={rust!r}）"
    if isinstance(golden, int) and isinstance(rust, int):
        return golden == rust, f"{path}: int 零容差（truth={golden}, rust={rust}）"
    if isinstance(golden, float) or isinstance(rust, float):
        if not (isinstance(golden, (int, float)) and isinstance(rust, (int, float))):
            return False, f"{path}: 数值类型不一致（truth={type(golden).__name__}, rust={type(rust).__name__}）"
        gf, rf = float(golden), float(rust)
        if not (math.isfinite(gf) and math.isfinite(rf)):
            return False, f"{path}: 非有限浮点禁止蒙混（truth={gf!r}, rust={rf!r}）"
        return abs(gf - rf) <= TOLERANCE, f"{path}: 纯算术 1e-9（truth={gf!r}, rust={rf!r}）"
    if isinstance(golden, str) and isinstance(rust, str):
        return golden == rust, f"{path}: 文本逐字符零容差（truth={golden[:60]!r}, rust={rust[:60]!r}）"
    if isinstance(golden, str) or isinstance(rust, str):
        return False, f"{path}: 类型不一致（truth={type(golden).__name__}, rust={type(rust).__name__}）"
    if isinstance(golden, list) and isinstance(rust, list):
        if len(golden) != len(rust):
            return False, f"{path}: 数组长度不等（{len(golden)} vs {len(rust)}）"
        for i, (gv, rv) in enumerate(zip(golden, rust)):
            ok, detail = compare_value(f"{path}[{i}]", gv, rv)
            if not ok:
                return False, detail
        return True, f"{path}: 数组 {len(golden)} 项逐项一致（顺序敏感）"
    if isinstance(golden, dict) and isinstance(rust, dict):
        if set(golden) != set(rust):
            return False, (
                f"{path}: 字段集合不等（truth={sorted(golden)}, rust={sorted(rust)}）"
            )
        for key in sorted(golden):
            ok, detail = compare_value(f"{path}.{key}", golden[key], rust[key])
            if not ok:
                return False, detail
        return True, f"{path}: 对象 {len(golden)} 字段逐项一致"
    return False, f"{path}: 类型不一致（truth={type(golden).__name__}, rust={type(rust).__name__}）"


def compare_gbk_bytes(name: str, golden_out: dict, rust_out: dict) -> None:
    """§4.6：C-26 的 bat_hex / vbs_hex 解码后逐字节比对并打印首个差异偏移。"""
    for key in ("bat_hex", "vbs_hex"):
        if key not in golden_out or key not in rust_out:
            continue
        truth_hex, rust_hex = golden_out[key], rust_out[key]
        if not (isinstance(truth_hex, str) and isinstance(rust_hex, str)):
            check(False, f"{name}.{key} GBK hex 类型必须为字符串")
        truth_bytes, rust_bytes = bytes.fromhex(truth_hex), bytes.fromhex(rust_hex)
        if len(truth_bytes) != len(rust_bytes):
            check(False,
                  f"{name}.{key} GBK 逐字节长度不等（{len(truth_bytes)} vs {len(rust_bytes)}）")
        for offset, (a, b) in enumerate(zip(truth_bytes, rust_bytes)):
            if a != b:
                check(False,
                      f"{name}.{key} GBK 逐字节首个差异偏移 {offset}（truth=0x{a:02x}, rust=0x{b:02x}）")
        check(True, f"{name}.{key} GBK {len(truth_bytes)} 字节逐字节相等")


def compare_all(entries: list[tuple[str, str, dict]], rust_cases: dict) -> None:
    """防线 1/3/5：case 集合相等 + 246 条逐字段比对完成 + 必需 case 显式锁定。"""
    golden_names = {name for _, name, _ in entries}
    rust_names = set(rust_cases)
    missing = sorted(golden_names - rust_names)
    extra = sorted(rust_names - golden_names)
    check(not missing, f"Rust 产物缺失 case 数 = 0（缺失 {missing[:5]}）")
    check(not extra, f"Rust 产物多余 case 数 = 0（多余 {extra[:5]}）")
    check(golden_names == rust_names, "case 集合严格一致（golden ⟷ rust）")

    compared: set[str] = set()
    field_count = 0
    # 契约第十七节 17-05 登记的真源缺陷：提交 57a2938 有意修正 Rust 侧
    # normalize_tag_name（仅剥离首个前导 v，保留 1.0.dev1），同时保留冻结的
    # python_truth golden 不篡改（manifest SHA-256 锁定）。这里显式双边断言，
    # 防止任一侧意外漂移，也绝不跳过 case。
    intentional_divergences = {
        "C-19/release/global_replace_defect": (
            {
                "normalized": "1.0.de1",
                "parse_latest": None,
                "parse_current": "1.0.0",
                "ordering": None,
                "update_available": None,
            },
            {
                "normalized": "1.0.dev1",
                "parse_latest": "1.0.dev1",
                "parse_current": "1.0.0",
                "ordering": "Less",
                "update_available": False,
            },
        ),
        "C-19/release/invalid_tag": (
            {
                "normalized": "not-a-ersion",
                "parse_latest": None,
                "parse_current": "1.0.0",
                "ordering": None,
                "update_available": None,
            },
            {
                "normalized": "not-a-version",
                "parse_latest": None,
                "parse_current": "1.0.0",
                "ordering": None,
                "update_available": None,
            },
        ),
    }
    for category, name, entry in entries:
        golden_out = entry["output"]
        rust_out = rust_cases.get(name)
        check(rust_out is not None or name in rust_cases,
              f"{category}.{name}: Rust 产物含同名 case")
        if name in intentional_divergences:
            expected_golden, expected_rust = intentional_divergences[name]
            ok_g, detail_g = compare_value(f"{category}.{name}[golden]", expected_golden, golden_out)
            ok_r, detail_r = compare_value(f"{category}.{name}[rust-fixed]", expected_rust, rust_out)
            check(ok_g and ok_r,
                  f"{category}.{name}: 有意修正真源缺陷 17-05 双边断言一致 | {detail_g}; {detail_r}")
        else:
            ok, detail = compare_value(f"{category}.{name}", golden_out, rust_out)
            check(ok, f"{category}.{name}: 逐字段一致 | {detail}")
        if isinstance(golden_out, dict):
            field_count += len(golden_out)
        else:
            field_count += 1
        compared.add(name)
        if name.startswith("C-26/install_scripts/") and isinstance(golden_out, dict) \
                and isinstance(rust_out, dict):
            compare_gbk_bytes(name, golden_out, rust_out)
    STATS["compared_fields"] = field_count
    STATS["total"] = len(entries)
    STATS["matched"] = len(compared)
    STATS["mismatch"] = len(entries) - len(compared)
    STATS["skipped"] = 0

    locked = 0
    for name in REQUIRED_CASES:
        check(name in compared, f"必需 case 已完成逐字段比对：{name}")
        check(name in rust_names, f"必需 case 在 Rust 产物中存在：{name}")
        locked += 1
    STATS["required_locked"] = locked
    check(len(compared) == TOTAL_CASES, f"246 条 case 全部完成逐字段比对（实得 {len(compared)}）")
    check(STATS["mismatch"] == 0 and STATS["skipped"] == 0,
          f"mismatch=0 / skipped=0（实得 {STATS['mismatch']} / {STATS['skipped']}）")


def main() -> int:
    parser = argparse.ArgumentParser(description="阶段 5 长尾离线 parity（默认强制重发射）")
    parser.add_argument(
        "--no-emit", action="store_true",
        help="删除实验专用：不重发射、不读缓存、不做比对，必然 exit 1（期望失败）",
    )
    parser.add_argument("--report", type=str, default="", help="可选报告路径")
    args = parser.parse_args()
    if args.report:
        global REPORT_PATH
        REPORT_PATH = Path(args.report)

    print(f"golden 目录：{GOLDEN}")
    print(f"Rust 产物：{RUST_ARTIFACT}")

    if args.no_emit:
        print("\n=== --no-emit 删除实验：禁止重发射、禁止读缓存 ===")
        check(False,
              "[FATAL] missing rust artifact：--no-emit 不重发射且拒绝读取旧产物"
              "（删除实验预期失败，防线 5 不得降级）")
        return 1

    print("\n=== 防线 5：默认无条件强制重新发射 Rust 产物（STAGE5_EMIT=1）===")
    emit_rust_artifacts()

    print("\n=== 防线 1/2：manifest 与 golden 元数据 ===")
    verify_manifest()

    print("\n=== 防线 4：不可导入对照 ===")
    verify_truth_import_guard()

    print("\n=== G18 / G21：静态零依赖与防自证 ===")
    verify_cargo_zero_diff()
    verify_static_no_echo()

    print("\n=== 防线 1/2/5：加载 golden 并锁定必需 case ===")
    entries = load_goldens()

    print("\n=== G14：A19 GBK 校准（.bin / 6 组 hex / 12 条 case / 246 集合）===")
    verify_gbk_calibration(entries)

    print("\n=== 防线 2：Rust 产物 source 校验 ===")
    rust_cases = load_rust_artifact()

    print("\n=== 防线 1/3/5：case 集合相等 + 逐字段比对 ===")
    compare_all(entries, rust_cases)

    write_report()
    print("\n" + "=" * 72)
    print(f"通过 {len(PASSES)} / 跳过 {len(SKIPS)} / 失败 {len(FAILURES)}")
    print(f"total={STATS['total']} / matched={STATS['matched']} / "
          f"mismatch={STATS['mismatch']} / skipped={STATS['skipped']}")
    print(f"报告：{REPORT_PATH}")
    if FAILURES:
        print("[FATAL] parity 存在失败项（不放宽容差、不跳过 case）", file=sys.stderr)
        return 1
    print("阶段 5 长尾 parity：全部通过（0 FAIL）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
