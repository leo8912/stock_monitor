#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""发布就绪静态检查（纯静态 / 零网络 / 零凭据 / 仅标准库）。

解释器要求：Python 3.11+（标准库 tomllib）；低于 3.11 会给出友好报错并以 2 退出。
本脚本只使用标准库（argparse / json / re / sys / tomllib / pathlib），不 import 项目模块、
不发起网络请求、不读取任何凭据、不启动子进程、不修改任何文件。

用法（在仓库根目录下）::

    py -3.11 scripts/check_publish_ready.py
    py -3.11 scripts/check_publish_ready.py --json

门禁口径沿用 ``scripts/check_contract.py:56``：``check()`` 的失败会写入
``FAILURES``，``main()`` 在存在失败时 ``sys.exit(1)``；**绝不**把断言失败
降级成 ``[WARN]`` 后继续返回 0。

path 依赖未声明 version 属于「发布前待用户补齐」的阻塞点。**仅精确豁免
DOCUMENTED_BLOCKERS 列出的 6 处**（4 处 crate 间 path 依赖 + 2 处仅本地打包用的
GPUI 源码 fork），以 [BLOCKED-BY-USER] 如实列出，不计入 FAILURES；任何**新增**
无 version 的 path 依赖一律 FAIL / exit 1。豁免按 **(文件, 依赖名)** 匹配，
行号只用于展示、不参与判定，Cargo.toml 增删注释不会让门禁误报。
扫描用 tomllib 覆盖 [dependencies] / [dependencies.foo] /
[target.*.dependencies]（含 dev/build 变体）全部形式。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError as _tomllib_exc:
    sys.stderr.write(
        "本脚本需要 Python 3.11+（标准库 tomllib）；当前解释器为 "
        + sys.version.split()[0]
        + "。请用 py -3.11 scripts/check_publish_ready.py 运行（无 py 时改用 python）。\n"
    )
    raise SystemExit(2) from _tomllib_exc

ROOT: Path = Path(__file__).resolve().parent.parent
CRATES: tuple[str, ...] = (
    "easyquotation",
    "stock-core",
    "stock-app",
    "pyeasyquotation",
)
REQUIRED_FIELDS: tuple[str, ...] = (
    "name",
    "version",
    "description",
    "license",
    "readme",
)
# 必须存在的 eol=lf 规则（逐条断言，顺序不限、不允许重复）：
# 1) 契约文件：纯 LF 是阶段 5 的既有硬约束。
# 2) 三个 Cargo 文件：被 stock-core/tests/stage5_longtail.rs 与
#    parity_stage4_signals.py 的 SHA-256 整文件基线断言；Windows 默认
#    core.autocrlf=true 检出时会转 CRLF，使哈希与基线不符、干净克隆必红。
EXPECTED_GITATTRIBUTES: str = "docs/endpoint-contract.md text eol=lf"
REQUIRED_GITATTRIBUTES: tuple[str, ...] = (
    EXPECTED_GITATTRIBUTES,
    "Cargo.toml text eol=lf",
    "Cargo.lock text eol=lf",
    "*/Cargo.toml text eol=lf",
)
GITATTRIBUTES_REL: str = ".gitattributes"
CONTRACT_REL: str = "docs/endpoint-contract.md"
CHANGELOG_REL: str = "CHANGELOG.md"
VERSIONING_REL: str = "docs/VERSIONING.md"
CANONICAL_PYTHON: str = "py -3.11 (Python 3.11+)"

# 已登记的阻塞点，按 (相对仓库根的 Cargo.toml, 依赖名) 精确匹配；实际行号由
# scan_path_dependencies() 每次扫描得出，只用于输出，不参与豁免判定。
DOCUMENTED_BLOCKERS: tuple[tuple[str, str], ...] = (
    ("stock-core/Cargo.toml", "easyquotation"),
    ("stock-app/Cargo.toml", "easyquotation"),
    ("stock-app/Cargo.toml", "stock-core"),
    ("stock-app/Cargo.toml", "gpui"),
    ("stock-app/Cargo.toml", "gpui_platform"),
    ("pyeasyquotation/Cargo.toml", "easyquotation"),
)

# 仅本地打包使用、不发布到 crates.io 的 GPUI 源码 fork（third_party/gpui）。
LOCAL_FORK_BLOCKERS: frozenset[tuple[str, str]] = frozenset(
    {
        ("stock-app/Cargo.toml", "gpui"),
        ("stock-app/Cargo.toml", "gpui_platform"),
    }
)

# 精确豁免集合：只有登记过的 (文件, 依赖名) 允许 [BLOCKED-BY-USER]；多一处即 FAIL。
EXEMPT_BLOCKERS: frozenset[tuple[str, str]] = frozenset(DOCUMENTED_BLOCKERS)

BLOCKER_NOTE: str = (
    "cargo package / cargo publish 要求 path 依赖同时声明 version；"
    "这是发布其余 crate 的前置条件，本轮按主理人裁决不修。"
)

LOCAL_FORK_NOTE: str = (
    "GPUI 是 third_party/gpui 本地源码 fork，仅用于本地 Windows 打包，不计划发布到 crates.io；"
    "若将来发布需改为带 version 的依赖或移除。"
)

# 与 check_contract.py 保持同样的 FAILURES 语义：全局累积，末尾致命。
FAILURES: list[str] = []
RECORDS: list[dict[str, object]] = []
BLOCKERS: list[dict[str, object]] = []
JSON_MODE: bool = False


def check(ok: bool, message: str) -> None:
    """记录一条断言；失败进入 ``FAILURES``，末尾强制 ``exit 1``。

    对齐 ``scripts/check_contract.py:56`` 的 ``check()`` 口径：失败打印
    ``[FAIL]`` 并累积，绝不降级为 ``[WARN]``、绝不提前吞掉。
    """
    status: str = "OK" if ok else "FAIL"
    if not JSON_MODE:
        print(f"  [{status}] {message}")
    RECORDS.append({"status": status, "message": message})
    if not ok:
        FAILURES.append(message)


def section(title: str) -> None:
    """文本模式打印分节标题；``--json`` 模式保持 stdout 只有 JSON。"""
    if not JSON_MODE:
        print()
        print(title)


def rel(path: Path) -> str:
    """返回相对仓库根目录的 POSIX 风格路径（仅用于展示）。"""
    try:
        return path.relative_to(ROOT).as_posix()
    except ValueError:
        return path.as_posix()


def load_toml(path: Path) -> dict[str, object]:
    """用标准库 ``tomllib`` 读取 Cargo.toml；失败时记 ``[FAIL]`` 并返回空 dict。"""
    if not path.is_file():
        check(False, f"{rel(path)} 不存在")
        return {}
    try:
        with path.open("rb") as handle:
            data: dict[str, object] = tomllib.load(handle)
        return data
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        check(False, f"{rel(path)} 无法解析：{exc}")
        return {}


def check_package_fields(crate: str) -> dict[str, object]:
    """检查单个 crate 的 ``[package]`` 必填字段与 A28 订正项。"""
    path: Path = ROOT / crate / "Cargo.toml"
    data: dict[str, object] = load_toml(path)
    raw_package: object = data.get("package", {})
    package: dict[str, object] = (
        raw_package if isinstance(raw_package, dict) else {}
    )
    if not package:
        check(False, f"{crate}: Cargo.toml 缺少非空 [package] 段")
        return {}

    section(f"=== {crate}/Cargo.toml ===")
    for field in REQUIRED_FIELDS:
        value: object = package.get(field)
        ok: bool = isinstance(value, str) and value.strip() != ""
        check(ok, f"{crate}: [package].{field} = {value!r}")

    documentation: object = package.get("documentation")
    if documentation is not None:
        check(
            "shidenggui/easyquotation" not in str(documentation),
            f"{crate}: documentation 未错指上游 Python 项目（当前 {documentation!r}）",
        )
    if crate == "easyquotation":
        check(
            documentation == "https://docs.rs/easyquotation",
            "easyquotation: documentation 已订正为 https://docs.rs/easyquotation"
            f"（当前 {documentation!r}）",
        )
    return package


def check_readmes() -> None:
    """4 份 per-crate README 必须存在且非空。"""
    section("=== per-crate README ===")
    for crate in CRATES:
        path: Path = ROOT / crate / "README.md"
        exists: bool = path.is_file()
        size: int = path.stat().st_size if exists else 0
        check(
            exists and size > 0,
            f"{crate}/README.md 存在且非空（{size} bytes）",
        )


def check_docs() -> None:
    """``CHANGELOG.md`` / ``docs/VERSIONING.md`` 必须存在且含关键内容。"""
    section("=== 发布文档 ===")
    for name in (CHANGELOG_REL, VERSIONING_REL):
        path: Path = ROOT / name
        exists: bool = path.is_file()
        text: str = ""
        if exists:
            try:
                text = path.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError) as exc:
                check(False, f"{name} 无法读取：{exc}")
                continue
        check(
            exists and bool(text.strip()),
            f"{name} 存在且非空（{len(text)} chars）",
        )
        if name == CHANGELOG_REL:
            check(
                "Unreleased" in text and "0.1.0" in text,
                f"{name} 含 [Unreleased] 与 [0.1.0] 两段",
            )
        if name == VERSIONING_REL:
            check(
                'env!("CARGO_PKG_VERSION")' in text,
                f'{name} 说明 env!("CARGO_PKG_VERSION") 的影响',
            )


def check_gitattributes() -> None:
    """``.gitattributes`` 必须精确等于单行规则，且无 BOM / 裸 CR / 通配。"""
    section("=== .gitattributes ===")
    path: Path = ROOT / GITATTRIBUTES_REL
    if not path.is_file():
        check(False, f"{GITATTRIBUTES_REL} 不存在")
        return
    raw: bytes = path.read_bytes()
    check(not raw.startswith(b"\xef\xbb\xbf"), f"{GITATTRIBUTES_REL} 无 UTF-8 BOM")
    bare_cr: int = raw.count(b"\r") - raw.count(b"\r\n")
    check(bare_cr == 0, f"{GITATTRIBUTES_REL} 无裸 CR（bare_cr={bare_cr}）")
    # 允许行尾为 LF 或 CRLF（core.autocrlf=true 检出时可能出现）。
    text: str = raw.decode("utf-8").replace("\r\n", "\n")
    lines: list[str] = [ln.strip() for ln in text.splitlines() if ln.strip()]
    rules: list[str] = [ln for ln in lines if not ln.startswith("#")]
    missing: list[str] = [r for r in REQUIRED_GITATTRIBUTES if r not in rules]
    duplicated: list[str] = [r for r in REQUIRED_GITATTRIBUTES if rules.count(r) > 1]
    check(
        not missing,
        f"{GITATTRIBUTES_REL} 含全部必需的 eol=lf 规则（缺失：{missing}）",
    )
    check(
        not duplicated,
        f"{GITATTRIBUTES_REL} 无重复规则（重复：{duplicated}）",
    )
    check(
        "* text=auto" not in text and not text.lstrip().startswith("*"),
        f"{GITATTRIBUTES_REL} 未使用 * 通配 / text=auto（不触发全仓 renormalize）",
    )


def check_contract_lf() -> None:
    """契约文件字节级仍是纯 LF（CRLF=0 / 裸 CR=0），本轮一个字节都不改。"""
    section(f"=== {CONTRACT_REL} 行尾 ===")
    path: Path = ROOT / CONTRACT_REL
    if not path.is_file():
        check(False, f"{CONTRACT_REL} 不存在")
        return
    raw: bytes = path.read_bytes()
    crlf: int = raw.count(b"\r\n")
    bare_cr: int = raw.count(b"\r") - crlf
    check(
        crlf == 0 and bare_cr == 0,
        f"{CONTRACT_REL} 纯 LF：bytes={len(raw)} / CRLF={crlf} / 裸CR={bare_cr}",
    )


def check_version_consistency(
    packages: dict[str, dict[str, object]],
) -> None:
    """4 个 crate 的 ``version`` 必须一致（Q12：本轮不 bump）。"""
    section("=== 4 crate 版本一致性（Q12：本轮不 bump）===")
    versions: dict[str, str] = {
        crate: str(package.get("version", ""))
        for crate, package in packages.items()
    }
    distinct: list[str] = sorted(set(versions.values()))
    check(
        all(value != "" for value in versions.values()),
        f"4 份 Cargo.toml 均有非空 version：{versions}",
    )
    check(len(distinct) == 1, f"4 crate version 完全一致：{distinct}")


DEP_KINDS: tuple[str, ...] = ("dependencies", "dev-dependencies", "build-dependencies")


def _dependency_tables(data: dict[str, object]) -> list[tuple[str, dict[str, object]]]:
    """从 tomllib 结果收集所有依赖表（内联 / [dependencies.foo] / [target.*.*] 全覆盖）。"""
    tables: list[tuple[str, dict[str, object]]] = []
    for kind in DEP_KINDS:
        raw = data.get(kind)
        if isinstance(raw, dict):
            tables.append((kind, raw))
    targets = data.get("target")
    if isinstance(targets, dict):
        for target_name, target_value in targets.items():
            if not isinstance(target_value, dict):
                continue
            for kind in DEP_KINDS:
                raw = target_value.get(kind)
                if isinstance(raw, dict):
                    tables.append((f"target.{target_name}.{kind}", raw))
    return tables


def _locate_line(lines: list[str], dep: str, path_value: str) -> int:
    """tomllib 不返回行号：在原文中定位该 path 依赖所在行（仅用于展示 / 豁免比对）。"""
    needle = 'path = "' + path_value + '"'
    for i, line in enumerate(lines, start=1):
        if dep + " =" in line and needle in line:
            return i  # dep = { path = "..." } 内联表
    for i, line in enumerate(lines, start=1):
        if "dependencies." + dep + "]" in line:
            for j in range(i, min(i + 10, len(lines) + 1)):
                if needle in lines[j - 1]:
                    return j  # [dependencies.dep] 子表里的 path 行
    return 0


def scan_path_dependencies() -> list[dict[str, object]]:
    """用 tomllib 遍历 4 份 Cargo.toml 的全部依赖形式，返回无 version 的 path 依赖。

    覆盖 [dependencies] / [dependencies.foo] / [target.*.dependencies] 以及 dev/build 变体。
    tomllib 会把 [dependencies.foo] 合并进 data["dependencies"]["foo"]，
    因此内联表与子表共用同一套遍历。
    """
    found: list[dict[str, object]] = []
    for crate in CRATES:
        path: Path = ROOT / crate / "Cargo.toml"
        if not path.is_file():
            continue
        data: dict[str, object] = load_toml(path)
        if not data:
            continue
        try:
            lines: list[str] = path.read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeDecodeError):
            continue
        for section_name, table in _dependency_tables(data):
            for dep_name, spec in table.items():
                if not isinstance(spec, dict):
                    continue  # 普通字符串版本依赖，不是 path 依赖
                if "path" not in spec or "version" in spec:
                    continue
                path_value = str(spec["path"])
                lineno = _locate_line(lines, dep_name, path_value)
                found.append(
                    {
                        "crate": crate,
                        "file": f"{crate}/Cargo.toml",
                        "line": lineno,
                        "dependency": dep_name,
                        "path": path_value,
                        "section": section_name,
                        "source": lines[lineno - 1].strip() if 0 < lineno <= len(lines) else "",
                    }
                )
    return found


def check_path_dependencies(found: list[dict[str, object]]) -> None:
    """仅精确豁免已登记的 (文件, 依赖名)；任何新增无 version 的 path 依赖都写入 FAILURES。"""
    global BLOCKERS
    BLOCKERS = []
    section(
        "=== path 依赖门禁（已登记 (文件, 依赖名) 豁免，新增即 FAIL）==="
    )
    for item in found:
        key = (str(item["file"]), str(item["dependency"]))
        if key in EXEMPT_BLOCKERS:
            entry: dict[str, object] = dict(item)
            entry["reason"] = (
                LOCAL_FORK_NOTE if key in LOCAL_FORK_BLOCKERS else BLOCKER_NOTE
            )
            BLOCKERS.append(entry)
        else:
            check(
                False,
                f"新增无 version 的 path 依赖（必须补 version 或经主理人裁决）："
                f"{item['file']}:{item['line']} {item['dependency']} "
                f"= {{ path = \"{item['path']}\" }}",
            )


def check_easyquotation_packagable(found: list[dict[str, object]]) -> None:
    """``easyquotation`` 无 path 依赖，可独立执行 ``cargo package --list``。"""
    section("=== easyquotation 可独立 dry-run ===")
    own: list[dict[str, object]] = [
        item for item in found if item["crate"] == "easyquotation"
    ]
    check(
        not own,
        "easyquotation 无 path 依赖（cargo package -p easyquotation --list 可独立执行）",
    )


def report_blockers() -> None:
    """只列出 check_path_dependencies 精确豁免的已登记项；新增阻塞已记 FAIL。"""
    section("=== 发布阻塞点（[BLOCKED-BY-USER]，已登记项，不计 FAIL）===")
    for item in BLOCKERS:
        if not JSON_MODE:
            print(
                f"  [BLOCKED-BY-USER] {item['file']}:{item['line']} "
                f"{item['dependency']} = {{ path = \"{item['path']}\" }} 无 version"
            )
            print(f"      {item['reason']}")
    if not JSON_MODE:
        print(f"  [BLOCKED-BY-USER] 共 {len(BLOCKERS)} 处。{BLOCKER_NOTE}")
        print(
            "  [BLOCKED-BY-USER] 说明：其中 4 处是发布 stock-core / stock-app / "
            "pyeasyquotation 的前置条件；gpui / gpui_platform 是本地 fork，仅本地打包；"
            "easyquotation 本身无 path 依赖，因此 cargo package -p easyquotation --list "
            "可独立 dry-run。"
        )
        print(
            "  [BLOCKED-BY-USER] 登记清单："
            + "、".join(f"{file} → {dependency}" for file, dependency in DOCUMENTED_BLOCKERS)
        )


def build_json(exit_code: int) -> dict[str, object]:
    """构造 ``--json`` 模式下的完整结果对象。"""
    return {
        "tool": "check_publish_ready",
        "mode": "static-offline",
        "root": str(ROOT),
        "python": {
            "executable": sys.executable,
            "version": sys.version.split()[0],
            "canonical": CANONICAL_PYTHON,
        },
        "network": False,
        "credentials": False,
        "stdlib_only": True,
        "summary": {
            "checks": len(RECORDS),
            "passed": sum(1 for item in RECORDS if item["status"] == "OK"),
            "failed": len(FAILURES),
            "blocked_by_user": len(BLOCKERS),
        },
        "checks": RECORDS,
        "failures": FAILURES,
        "blocked_by_user": BLOCKERS,
        "blocked_by_user_note": (
            BLOCKER_NOTE
            + " 仅豁免 DOCUMENTED_BLOCKERS 登记的 (文件, 依赖名) 对；"
            "行号仅展示；新增无 version 的 path 依赖计入 FAILURES 并 exit 1。"
        ),
        "documented_blocker_locations": [
            {
                "file": item["file"],
                "line": item["line"],
                "dependency": item["dependency"],
                "reason": item["reason"],
            }
            for item in BLOCKERS
        ],
        "exit_code": exit_code,
    }


def main() -> int:
    """执行全部静态检查并返回进程退出码。"""
    global JSON_MODE
    parser = argparse.ArgumentParser(
        description="发布就绪静态检查（纯离线 / 零网络 / 零凭据 / 仅标准库）"
    )
    parser.add_argument(
        "--json", action="store_true", help="以 JSON 输出检查结果（stdout 仅 JSON）"
    )
    args: argparse.Namespace = parser.parse_args()
    JSON_MODE = bool(args.json)

    if not JSON_MODE:
        print("发布就绪静态检查：纯离线 / 零网络 / 零凭据 / 仅标准库")
        print(f"仓库根目录：{ROOT}")
        print(f"Python：{sys.executable} ({sys.version.split()[0]})")

    packages: dict[str, dict[str, object]] = {}
    for crate in CRATES:
        packages[crate] = check_package_fields(crate)

    check_readmes()
    check_docs()
    check_gitattributes()
    check_contract_lf()
    check_version_consistency(packages)

    found: list[dict[str, object]] = scan_path_dependencies()
    check_easyquotation_packagable(found)
    check_path_dependencies(found)
    report_blockers()

    exit_code: int = 1 if FAILURES else 0
    if JSON_MODE:
        print(json.dumps(build_json(exit_code), ensure_ascii=False, indent=2))
    else:
        print()
        if FAILURES:
            print(f"发布就绪检查失败：{len(FAILURES)} 项（exit 1）")
            for item in FAILURES:
                print("  -", item)
        else:
            print(
                f"发布就绪检查通过：{len(RECORDS)} 项断言 / 0 FAIL；"
                f"[BLOCKED-BY-USER] {len(BLOCKERS)} 处"
                "（如实列出，不降级、不影响 exit 0）"
            )
        print(
            "说明：本脚本不联网、不读凭据、不修改任何文件；"
            "path 依赖无 version 按主理人裁决本轮不修。"
        )
    return exit_code


if __name__ == "__main__":
    sys.exit(main())
