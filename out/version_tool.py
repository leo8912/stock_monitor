#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Local delivery tool for stock-app: version.json, SHA-256, backup, install, rollback.

Design notes
------------
* Zero rebuild, zero network, zero credentials, zero registry writes.
* Works only on the delivery folder (``out/``); the shipped binary stays a single exe.
* The version string is read from ``stock-app/Cargo.toml`` (single source of truth,
  see docs/VERSIONING.md). A monotonically increasing local build number is kept in
  ``out/build.seq`` because there is no git tag / remote / release channel yet.
* Every release is archived under ``out/releases/build-NNNN/`` so rollback never
  depends on a single ``.bak`` that a second update would overwrite.

Usage (usually via the matching .bat double-click entry points)::

    python out/version_tool.py release
    python out/version_tool.py update <new.exe> [--sha256 <hex>]
    python out/version_tool.py rollback
    python out/version_tool.py verify
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from datetime import datetime
from pathlib import Path

OUT = Path(__file__).resolve().parent
REPO = OUT.parent
DIST = OUT / "dist"
EXE = DIST / "stock-app.exe"
VERSION_JSON = DIST / "version.json"
RELEASES = OUT / "releases"
SEQ = OUT / "build.seq"
BACKUP = DIST / "stock-app.exe.bak"
BACKUP_JSON = DIST / "version.json.bak"
PINYIN_DB = DIST / "resources" / "stocks_base.db"
LEGACY_PINYIN_DB = Path(r"D:\code\stock\stock_monitor\resources\stocks_base.db")


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest().upper()


def cargo_version() -> str:
    try:
        text = (REPO / "stock-app" / "Cargo.toml").read_text(encoding="utf-8")
    except OSError:
        return "0.0.0"
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', text)
    return m.group(1) if m else "0.0.0"


def git_commit() -> str:
    try:
        r = subprocess.run(
            ["git", "log", "--oneline", "-1"],
            cwd=str(REPO), capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=10,
        )
        if r.returncode == 0 and r.stdout.strip():
            return r.stdout.split()[0]
    except (OSError, subprocess.SubprocessError):
        pass
    return "unknown"


def next_build() -> int:
    try:
        n = int(SEQ.read_text(encoding="ascii").strip() or "0")
    except (OSError, ValueError):
        n = 0
    n += 1
    SEQ.write_text(str(n) + "\n", encoding="ascii")
    return n


def smoke(path: Path) -> bool:
    """A shipped exe must at least answer --help with exit 0."""
    try:
        r = subprocess.run(
            [str(path), "--help"], capture_output=True, timeout=30,
        )
        return r.returncode == 0
    except (OSError, subprocess.SubprocessError):
        return False


def write_version_json(
    build: int, size: int, digest: str, dest: Path, pinyin_digest: str = ""
) -> dict:
    data = {
        "product": "stock-app",
        "version": cargo_version(),
        "build": build,
        "build_tag": f"build-{build:04d}",
        "built_at": datetime.now().isoformat(timespec="seconds"),
        "commit": git_commit(),
        "exe": "stock-app.exe",
        "size_bytes": size,
        "sha256": digest,
        "pinyin_db": {
            "file": "resources/stocks_base.db",
            "sha256": pinyin_digest,
            "optional": True,
        } if pinyin_digest else None,
    }
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return data


def cmd_release(_args: argparse.Namespace) -> int:
    if not EXE.is_file():
        print(f"ERROR: {EXE} not found. Run rebuild_and_commit.bat first.")
        return 1
    if not smoke(EXE):
        print(f"ERROR: {EXE} failed the --help smoke test; nothing was released.")
        return 1
    size = EXE.stat().st_size
    digest = sha256(EXE)

    # Optional self-contained resource: the pinyin DB is ~4.3 MB. Missing it is
    # safe (search degrades to code/name only), but shipping it makes the folder
    # fully functional with no dependency on the developer's D:\code\stock.
    if not PINYIN_DB.is_file() and LEGACY_PINYIN_DB.is_file():
        PINYIN_DB.parent.mkdir(parents=True, exist_ok=True)
        try:
            shutil.copy2(LEGACY_PINYIN_DB, PINYIN_DB)
            print(f"pinyin db    : staged {PINYIN_DB.name}")
        except OSError as exc:
            print(f"pinyin db    : WARN staging skipped ({exc})")
    pinyin_digest = sha256(PINYIN_DB) if PINYIN_DB.is_file() else ""

    build = next_build()
    data = write_version_json(build, size, digest, VERSION_JSON, pinyin_digest)

    dest = RELEASES / data["build_tag"]
    dest.mkdir(parents=True, exist_ok=True)
    shutil.copy2(EXE, dest / "stock-app.exe")
    shutil.copy2(VERSION_JSON, dest / "version.json")
    if pinyin_digest:
        (dest / "resources").mkdir(exist_ok=True)
        shutil.copy2(PINYIN_DB, dest / "resources" / PINYIN_DB.name)

    print("=== RELEASE OK ===")
    print(f"version.json : {VERSION_JSON}")
    print(f"archive      : {dest}")
    print(f"version      : {data['version']}  build {data['build_tag']}")
    print(f"commit       : {data['commit']}")
    print(f"size_bytes   : {size}")
    print(f"sha256       : {digest}")
    print(f"pinyin db    : {'included' if pinyin_digest else 'absent (optional)'}")
    print("")
    print("Ship the whole folder: stock-app.exe + version.json + resources/ (optional)")
    print("A bare stock-app.exe still runs; pinyin search degrades silently.")
    return 0


def cmd_update(args: argparse.Namespace) -> int:
    new = Path(args.exe).expanduser().resolve()
    if not new.is_file():
        print(f"ERROR: new exe not found: {new}")
        return 1
    digest = sha256(new)
    print(f"candidate    : {new}")
    print(f"sha256       : {digest}")
    if args.sha256:
        if digest.lower() != args.sha256.strip().lower():
            print("ERROR: SHA-256 mismatch. Nothing was changed.")
            return 1
        print("sha256 check : PASS")
    else:
        print("sha256 check : SKIP (pass --sha256 <hex> to enforce)")

    DIST.mkdir(parents=True, exist_ok=True)
    had_old = EXE.is_file()
    if had_old:
        shutil.copy2(EXE, BACKUP)
        if VERSION_JSON.is_file():
            shutil.copy2(VERSION_JSON, BACKUP_JSON)
        print(f"backup       : {BACKUP}")

    # 同目录暂存 → 校验 → 原子替换：任何失败都恢复备份，绝不留下半成品 exe。
    staged = DIST / ".stock-app.exe.staging"
    try:
        shutil.copy2(new, staged)
        if sha256(staged).upper() != digest.upper():
            raise OSError("staged exe SHA-256 mismatch")
        if not smoke(staged):
            raise OSError("staged exe failed --help smoke test")
        os.replace(staged, EXE)
    except (OSError, shutil.Error) as exc:
        print(f"ERROR: install failed: {exc}; rolling back automatically.")
        try:
            staged.unlink()
        except OSError:
            pass
        _restore_backup(had_old)
        return 1

    print("smoke test   : PASS")
    rc = cmd_release(argparse.Namespace())
    if rc != 0:
        print("ERROR: release archiving failed. Rolling back automatically.")
        _restore_backup(had_old)
        return 1
    print("=== UPDATE OK ===  (rollback.bat restores the previous exe)")
    return 0


def _restore_backup(had_old: bool) -> bool:
    try:
        if had_old and BACKUP.is_file():
            shutil.copy2(BACKUP, EXE)
            if BACKUP_JSON.is_file():
                shutil.copy2(BACKUP_JSON, VERSION_JSON)
            return smoke(EXE)
        if not had_old and EXE.is_file():
            EXE.unlink()
            return True
    except OSError as exc:
        print(f"ERROR: rollback failed: {exc}")
        return False
    return False


def cmd_rollback(_args: argparse.Namespace) -> int:
    if not BACKUP.is_file():
        print(f"ERROR: no backup at {BACKUP}")
        print("       Use a copy from out/releases/build-NNNN/stock-app.exe instead.")
        return 1
    if not _restore_backup(True):
        print("ERROR: restored exe failed --help smoke test.")
        return 1
    print("=== ROLLBACK OK ===")
    print(f"exe          : {EXE}")
    print(f"size_bytes   : {EXE.stat().st_size}")
    print(f"sha256       : {sha256(EXE)}")
    if VERSION_JSON.is_file():
        print(f"NOTE: {VERSION_JSON} describes the previous build again;")
        print("      run release.bat if you want a fresh build number.")
    return 0


def cmd_verify(_args: argparse.Namespace) -> int:
    if not EXE.is_file():
        print(f"ERROR: {EXE} not found")
        return 1
    if not VERSION_JSON.is_file():
        print(f"ERROR: {VERSION_JSON} not found. Run release.bat first.")
        return 1
    try:
        meta = json.loads(VERSION_JSON.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        print(f"ERROR: bad version.json: {exc}")
        return 1
    actual = sha256(EXE)
    expected = str(meta.get("sha256", "")).upper()
    size_ok = meta.get("size_bytes") == EXE.stat().st_size
    smoke_ok = smoke(EXE)
    print(f"version      : {meta.get('version')} {meta.get('build_tag')}")
    print(f"commit       : {meta.get('commit')}")
    print(f"expected     : {expected}")
    print(f"actual       : {actual}")
    print(f"size match   : {'PASS' if size_ok else 'FAIL'}")
    print(f"smoke test   : {'PASS' if smoke_ok else 'FAIL'}")
    py = meta.get("pinyin_db")
    py_ok = True
    if isinstance(py, dict) and py.get("sha256"):
        expected_py = str(py["sha256"]).upper()
        if PINYIN_DB.is_file():
            py_ok = sha256(PINYIN_DB).upper() == expected_py
            print(f"pinyin db    : {'PASS' if py_ok else 'FAIL'} (declared resource)")
        else:
            py_ok = False
            print("pinyin db    : FAIL (declared resource missing)")
    ok = bool(expected) and actual == expected and size_ok and smoke_ok and py_ok
    print("=== VERIFY " + ("OK" if ok else "FAILED") + " ===")
    return 0 if ok else 1


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("release", help="archive current dist exe + write version.json")
    u = sub.add_parser("update", help="install a new exe with backup + smoke + auto rollback")
    u.add_argument("exe", help="path to the new stock-app.exe")
    u.add_argument("--sha256", default="", help="expected SHA-256 (hex, any case)")
    sub.add_parser("rollback", help="restore out/dist/stock-app.exe.bak")
    sub.add_parser("verify", help="check dist exe against version.json")
    args = p.parse_args()
    return {
        "release": cmd_release,
        "update": cmd_update,
        "rollback": cmd_rollback,
        "verify": cmd_verify,
    }[args.cmd](args)


if __name__ == "__main__":
    sys.exit(main())
