#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""pyeasyquotation 的**静态**键名契约门禁。

比对两个纯文本来源，不联网、不编译、不 import easyquotation / pyeasyquotation：

1. ``py_keys.txt``——由 ``scripts/dump_py_keys.py`` 从 Python 真源 AST 导出的
   各数据源字典键名（单一真源）。
2. ``pyeasyquotation/src/lib.rs``——PyO3 桥里 ``*_quote_to_dict`` 的
   ``d.set_item("键", ...)`` 字面量。

另外校验「真源恒为 float、不允许 Rust 侧 Option 化」的字段：
Python 版 tencent.py 对索引 41/42/43/46/47/48 是无条件 ``float()``，
Rust 侧若建模为 ``Option<f64>``，桥会产出 Python ``None`` 而真源恒为
``float``，``verify_bridge.py`` 的严格类型检查在脏数据下必然失败。

用法：
  python scripts/check_contract.py           # 门禁模式，失败返回 1
  python scripts/check_contract.py --verbose # 额外打印每个源的键清单
"""

from __future__ import annotations

import argparse
import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONTRACT_FILE = ROOT / "py_keys.txt"
BRIDGE_FILE = ROOT / "pyeasyquotation" / "src" / "lib.rs"
MODEL_FILE = ROOT / "easyquotation" / "src" / "model.rs"

# 契约段名 → PyO3 桥里生成该字典的函数
SECTIONS = {
    "SINA": "sina_quote_to_dict",
    "TENCENT": "tencent_quote_to_dict",
    "HKQUOTE": "hk_quote_to_dict",
}

# Python 真源 tencent.py 中无条件 float() 的键 → 期望的 Rust 字段名。
# 这些字段必须是 f64，不能是 Option<f64>。
NON_OPTIONAL_FIELDS = {
    "high_2": "high_2",
    "low_2": "low_2",
    "振幅": "amplitude",
    "PB": "pb",
    "涨停价": "limit_up",
    "跌停价": "limit_down",
}

FAILURES: list[str] = []


def check(ok: bool, message: str) -> None:
    """记录一条检查结果。"""
    print(("  [OK] " if ok else "  [FAIL] ") + message)
    if not ok:
        FAILURES.append(message)


def read_contract(path: Path) -> dict[str, list[str]]:
    """从 py_keys.txt 读取 ``== SECTION ==`` 段的键名（保持出现顺序）。"""
    sections: dict[str, list[str]] = {}
    current: str | None = None
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        header = re.fullmatch(r"==\s*([A-Z]+)\s*==", line)
        if header:
            current = header.group(1)
            sections.setdefault(current, [])
            continue
        if line.startswith("=="):
            # 例如 `== 公共方法 ==`，不是键契约段
            current = None
            continue
        if current is None or not line or line.startswith("#"):
            continue
        item = re.match(r"^(\S+)\s*=", line)
        if item:
            sections[current].append(item.group(1))
    return sections


def extract_rust_fn(source: str, name: str) -> str:
    """用花括号计数截取一个 Rust 函数的函数体（顶层 `}` 在第 0 列）。"""
    marker = f"fn {name}("
    start = source.find(marker)
    if start < 0:
        raise ValueError(f"桥源码里找不到函数 {name}")
    brace = source.find("{", start)
    if brace < 0:
        raise ValueError(f"{name} 没有函数体")
    depth = 0
    for index in range(brace, len(source)):
        if source[index] == "{":
            depth += 1
        elif source[index] == "}":
            depth -= 1
            if depth == 0:
                return source[brace + 1 : index]
    raise ValueError(f"{name} 函数体未闭合")


def bridge_keys(fn_body: str) -> list[str]:
    """抽取函数体里所有 ``set_item("字面量", ...)`` 的键名。"""
    return re.findall(r'\.set_item\(\s*"((?:[^"\\]|\\.)*)"', fn_body)


def struct_fields(source: str, struct_name: str) -> dict[str, str]:
    """抽取 ``pub struct X { pub field: Type, ... }`` 的字段类型。"""
    match = re.search(
        rf"pub struct {struct_name}\s*\{{(.*?)\n\}}", source, re.S
    )
    if not match:
        raise ValueError(f"model.rs 里找不到 struct {struct_name}")
    return {
        name: type_.strip()
        for name, type_ in re.findall(
            r"pub\s+(\w+)\s*:\s*([^,\n]+),", match.group(1)
        )
    }


def main() -> int:
    """执行全部检查并返回进程退出码。"""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verbose", action="store_true", help="打印每个源的键清单")
    args = parser.parse_args()

    for path in (CONTRACT_FILE, BRIDGE_FILE, MODEL_FILE):
        if not path.is_file():
            print(f"缺少契约文件：{path}")
            return 2

    contract = read_contract(CONTRACT_FILE)
    bridge = BRIDGE_FILE.read_text(encoding="utf-8")
    model = MODEL_FILE.read_text(encoding="utf-8")

    print(f"契约快照：{CONTRACT_FILE.name}")
    print(f"桥源码　：{BRIDGE_FILE.relative_to(ROOT)}")
    print()

    total_keys = 0
    for section, fn_name in SECTIONS.items():
        print(f"=== {section} ({fn_name}) ===")
        expected = contract.get(section, [])
        if not expected:
            check(False, f"{section} 契约段为空，请重跑 scripts/dump_py_keys.py")
            continue
        try:
            body = extract_rust_fn(bridge, fn_name)
        except ValueError as exc:
            check(False, str(exc))
            continue
        actual = bridge_keys(body)
        only_py = sorted(set(expected) - set(actual))
        only_rs = sorted(set(actual) - set(expected))
        duplicates = sorted(k for k, count in Counter(actual).items() if count > 1)

        check(not only_py, f"真源有而桥缺失的键：{only_py or '无'}")
        check(not only_rs, f"桥多出的键：{only_rs or '无'}")
        check(not duplicates, f"桥里重复 set_item 的键：{duplicates or '无'}")
        check(
            len(actual) == len(expected),
            f"键数量 {len(actual)} / 真源 {len(expected)}",
        )
        total_keys += len(expected)
        if args.verbose:
            print("    真源：", ", ".join(expected))
            print("    桥　：", ", ".join(actual))
        print()

    print("=== 恒 float 字段类型约束（防止 Option 化） ===")
    try:
        tencent_body = extract_rust_fn(bridge, SECTIONS["TENCENT"])
        fields = struct_fields(model, "TencentQuote")
    except ValueError as exc:
        check(False, str(exc))
        fields = {}
        tencent_body = ""

    for key, expected_field in NON_OPTIONAL_FIELDS.items():
        mapping = re.search(
            r'\.set_item\(\s*"'
            + re.escape(key)
            + r'"\s*,\s*(?:&)?q\.(\w+)',
            tencent_body,
        )
        if not mapping:
            check(False, f"{key}: 桥里找不到对应的 q.<字段> 映射")
            continue
        field = mapping.group(1)
        type_ = fields.get(field)
        if type_ is None:
            check(False, f"{key}: TencentQuote 里找不到字段 {field}")
            continue
        check(
            field == expected_field and "Option" not in type_,
            f"{key} → {field}: {type_}（要求 f64，且字段名 {expected_field}）",
        )
    print()

    if FAILURES:
        print(f"契约门禁失败：{len(FAILURES)} 项")
        for item in FAILURES:
            print("  -", item)
        return 1
    print(
        f"契约门禁通过：3 个源 / {total_keys} 个键 / "
        f"{len(NON_OPTIONAL_FIELDS)} 条类型约束"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
