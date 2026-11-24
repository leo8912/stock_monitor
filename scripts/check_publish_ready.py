#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""发布就绪静态检查（纯静态 / 零网络 / 零凭据 / 仅标准库）。

固定解释器：``D:\\code\\stock\\.venv\\Scripts\\python.exe``（3.13.17）。
本脚本只使用标准库（``argparse`` / ``json`` / ``re`` / ``sys`` / ``tomllib`` /
``pathlib``），不 import 任何项目模块、不发起网络请求、不读取任何凭据、不启动
子进程、不修改任何文件。

用法（在 ``D:\\code\\easyquotation-rs`` 下）::

    "D:\\code\\stock\\.venv\\Scripts\\python.exe" scripts\\check_publish_ready.py
    "D:\\code\\stock\\.venv\\Scripts\\python.exe" scripts\\check_publish_ready.py --json

门禁口径沿用 ``scripts/check_contract.py:56``：``check()`` 的失败会写入
``FAILURES``，``main()`` 在存在失败时 ``sys.exit(1)``；**绝不**把断言失败
降级成 ``[WARN]`` 后继续返回 0。

``path`` 依赖未声明 ``version`` 属于「发布前待用户补齐」的阻塞点，按主理人
裁决本轮不修，以 ``[BLOCKED-BY-USER]`` 如实列出，不计入 ``FAILURES``，
不影响退出码。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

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
CANONICAL_PYTHON: str = r"D:\code\stock\.venv\Scripts\python.exe (3.13.17)"

# 阶段 5 PRD §2.5 / Q11 / R12 引用的阻塞点位置。仅用于输出对照与文档同步提示，
# 实际清单始终由 scan_path_dependencies() 逐行扫描得出，不做硬编码断言。
DOCUMENTED_BLOCKERS: tuple[tuple[str, int, str], ...] = (
    ("stock-core/Cargo.toml", 10, "easyquotation"),
    ("stock-app/Cargo.toml", 13, "easyquotation"),
    ("stock-app/Cargo.toml", 14, "stock-core"),
    ("pyeasyquotation/Cargo.toml", 13, "easyquotation"),
)

BLOCKER_NOTE: str = (
    "cargo package / cargo publish 要求 path 依赖同时声明 version；"
    "这是发布其余 crate 的前置条件，本轮按主理人裁决不修。"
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


SECTION_RE = re.compile(r"^\s*\[(?P<name>[^\]]+)\]\s*(?:#.*)?$")
INLINE_DEP_RE = re.compile(
    r"^\s*(?P<name>[A-Za-z0-9_-]+)\s*=\s*\{(?P<body>[^}]*)\}\s*(?:#.*)?$"
)
DEP_SECTIONS: frozenset[str] = frozenset(
    {"dependencies", "dev-dependencies", "build-dependencies"}
)


def scan_path_dependencies() -> list[dict[str, object]]:
    """逐行扫描 4 份 Cargo.toml，返回**无 version** 的 ``path`` 依赖清单。

    只识别内联表写法 ``dep = { path = "..." }``（本仓库 4 处阻塞点均为该写法），
    并把上下文限定在 ``[dependencies]`` / ``[dev-dependencies]`` /
    ``[build-dependencies]`` 段内，避免把 ``[package]`` 字段误判为依赖。
    行号由 ``enumerate(..., start=1)`` 实读得出，不硬编码。
    """
    found: list[dict[str, object]] = []
    for crate in CRATES:
        path: Path = ROOT / crate / "Cargo.toml"
        if not path.is_file():
            continue
        try:
            lines: list[str] = path.read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeDecodeError):
            continue
        current_section: str = ""
        for lineno, raw_line in enumerate(lines, start=1):
            header = SECTION_RE.match(raw_line)
            if header:
                current_section = header.group("name").strip()
                continue
            if current_section not in DEP_SECTIONS:
                continue
            match = INLINE_DEP_RE.match(raw_line)
            if not match:
                continue
            body: str = match.group("body")
            has_path: bool = re.search(r"\bpath\s*=", body) is not None
            has_version: bool = re.search(r"\bversion\s*=", body) is not None
            if not has_path or has_version:
                continue
            path_match = re.search(r'\bpath\s*=\s*"([^"]+)"', body)
            path_value: str = path_match.group(1) if path_match else ""
            found.append(
                {
                    "crate": crate,
                    "file": f"{crate}/Cargo.toml",
                    "line": lineno,
                    "dependency": match.group("name"),
                    "path": path_value,
                    "source": raw_line.strip(),
                }
            )
    return found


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


def report_blockers(found: list[dict[str, object]]) -> None:
    """以 ``[BLOCKED-BY-USER]`` 如实列出，不计入 ``FAILURES``、不改变退出码。"""
    global BLOCKERS
    BLOCKERS = []
    section("=== 发布阻塞点（[BLOCKED-BY-USER]，本轮不修，不计 FAIL）===")
    for item in found:
        entry: dict[str, object] = dict(item)
        entry["reason"] = BLOCKER_NOTE
        BLOCKERS.append(entry)
        if not JSON_MODE:
            print(
                f"  [BLOCKED-BY-USER] {item['file']}:{item['line']} "
                f"{item['dependency']} = {{ path = \"{item['path']}\" }} 无 version"
            )
    if not JSON_MODE:
        print(f"  [BLOCKED-BY-USER] 共 {len(found)} 处。{BLOCKER_NOTE}")
        print(
            "  [BLOCKED-BY-USER] 说明：上述阻塞点是发布 stock-core / stock-app / "
            "pyeasyquotation 的前置条件；easyquotation 本身无 path 依赖，"
            "因此 cargo package -p easyquotation --list 可独立 dry-run。"
        )
        print(
            "  [BLOCKED-BY-USER] 阶段 5 PRD 引用位置："
            + "、".join(f"{file}:{line}" for file, line, _ in DOCUMENTED_BLOCKERS)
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
            + " 标记为 [BLOCKED-BY-USER] 而非 FAIL，不计入 FAILURES，不改变退出码。"
        ),
        "documented_blocker_locations": [
            {"file": file, "line": line, "dependency": dependency}
            for file, line, dependency in DOCUMENTED_BLOCKERS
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
    report_blockers(found)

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
