#!/usr/bin/env python3
"""从 CHANGELOG.md 提取指定版本（tag）的完整发布说明，供 GitHub Release 使用。

用法：
    python scripts/extract_release_notes.py --tag v1.1.1 --output dist/release-notes.md

规则：
- 去掉 tag 前缀 ``v`` 后匹配 ``## [<version>]`` 标题行（可带 ``- YYYY-MM-DD`` 等后缀）。
- 提取至下一条 ``## [`` 标题行之前（或文件末尾）的全部正文，去除首尾空行。
- 若未找到对应版本段或正文为空，直接非零退出，避免 Release 退回空的 Full Changelog。
- 若能确定仓库与上一个 ``v*`` tag，则在末尾附加完整变更对比链接。
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

SECTION_RE = re.compile(r"^## \[([^\]]+)\](?:\s.*)?$")


def normalize_version(tag: str) -> str:
    t = tag.strip()
    if t.startswith("v"):
        t = t[1:]
    if not t:
        raise ValueError("tag 不能为空")
    return t


def extract_section(changelog_text: str, version: str) -> str:
    lines = changelog_text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    start: int | None = None
    end: int = len(lines)
    for idx, line in enumerate(lines):
        m = SECTION_RE.match(line.strip())
        if not m:
            continue
        if start is None:
            if m.group(1).strip() == version:
                start = idx + 1
        else:
            end = idx
            break
    if start is None:
        raise LookupError(f"CHANGELOG.md 中未找到版本段 ## [{version}]")
    body = "\n".join(lines[start:end]).strip()
    if not body:
        raise ValueError(f"CHANGELOG.md 中版本段 ## [{version}] 正文为空")
    return body


def detect_prev_tag(tag: str, cwd: Path) -> str | None:
    try:
        proc = subprocess.run(
            ["git", "tag", "--list", "v*", "--sort=-v:refname"],
            cwd=str(cwd),
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )
    except OSError:
        return None
    if proc.returncode != 0:
        return None
    tags = [t.strip() for t in proc.stdout.splitlines() if t.strip()]
    if tag in tags:
        idx = tags.index(tag)
        if idx + 1 < len(tags):
            return tags[idx + 1]
    elif tags:
        return tags[0]
    return None


def build_notes(changelog_text: str, tag: str, repo: str | None, prev_tag: str | None) -> str:
    version = normalize_version(tag)
    body = extract_section(changelog_text, version)
    parts = [body]
    if repo and prev_tag and prev_tag != tag:
        parts.append(
            f"---\n**完整变更对比**：https://github.com/{repo}/compare/{prev_tag}...{tag}"
        )
    return "\n\n".join(parts) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="从 CHANGELOG.md 提取指定版本发布说明")
    parser.add_argument("--tag", default=os.environ.get("GITHUB_REF_NAME", ""), help="发布 tag，如 v1.1.1")
    parser.add_argument("--changelog", default="CHANGELOG.md", help="CHANGELOG 文件路径")
    parser.add_argument("--output", default="", help="输出文件路径（留空输出到 stdout）")
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""), help="GitHub 仓库 owner/name")
    parser.add_argument("--prev-tag", default="", help="上一版本 tag（留空自动查找上一个 v* tag）")
    args = parser.parse_args()

    if not args.tag:
        print("错误：缺少 --tag（且环境变量 GITHUB_REF_NAME 为空）", file=sys.stderr)
        return 2

    changelog_path = Path(args.changelog)
    if not changelog_path.is_file():
        print(f"错误：找不到 {changelog_path}", file=sys.stderr)
        return 2

    try:
        text = changelog_path.read_text(encoding="utf-8")
        prev_tag = args.prev_tag.strip() or detect_prev_tag(args.tag.strip(), changelog_path.parent)
        notes = build_notes(text, args.tag.strip(), args.repo.strip() or None, prev_tag)
    except Exception as exc:
        print(f"错误：{exc}", file=sys.stderr)
        return 1

    if args.output:
        out_path = Path(args.output)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(notes, encoding="utf-8", newline="\n")
        print(f"已写入 {out_path}（{len(notes)} 字符，tag={args.tag}）")
    else:
        sys.stdout.write(notes)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
