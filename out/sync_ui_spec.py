#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Export the UI single-source-of-truth to strict JSON and enforce UI rules.

ui/settings.spec.js  --(this script)-->  ui/settings.spec.json
                                          |
                                          +--> future Rust renderer (include_str!)

Guards (fail loudly, never silently "fix" the design):
  G1  the JS assignment wraps exactly one strict JSON object
  G2  ui/preview.html still references settings.spec.js AND glass.css
  G3  every editable field marked "config-only" lives in a collapsed section
  G4  every field with preview=true is a bool/chipGroup and preview_rows is non-empty
  G5  copy rules: no developer jargon in UI strings, hints stay short
  G6  every control in a NON-collapsed section is effective=live (zero fake controls)

Zero rebuild, zero network, standard library only.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent
UI = OUT.parent / "ui"
SRC = UI / "settings.spec.js"
DST = UI / "settings.spec.json"
HTML = UI / "preview.html"
ASSIGN = "window.STOCK_SETTINGS_SPEC"
EDITABLE = {"bool", "range", "text", "chipGroup"}


def ui_strings(obj: dict) -> list[tuple[str, str]]:
    """Collect only USER-VISIBLE copy, deliberately skipping copy_rules itself."""
    found: list[tuple[str, str]] = []

    def put(path: str, val) -> None:
        if isinstance(val, str):
            found.append((path, val))
        elif isinstance(val, list):
            for i, v in enumerate(val):
                put(f"{path}[{i}]", v)

    for i, t in enumerate(obj.get("tabs", [])):
        put(f"tabs[{i}].label", t.get("label"))
        put(f"tabs[{i}].summary", t.get("summary"))
        for j, s in enumerate(t.get("sections", [])):
            put(f"tabs[{i}].sections[{j}].title", s.get("title"))
            put(f"tabs[{i}].sections[{j}].hint", s.get("hint"))
            for k, f in enumerate(s.get("fields", [])):
                put(f"tabs[{i}].sections[{j}].fields[{k}].label", f.get("label"))
                put(f"tabs[{i}].sections[{j}].fields[{k}].hint", f.get("hint"))
                put(f"tabs[{i}].sections[{j}].fields[{k}].text", f.get("text"))
                for m, it in enumerate(f.get("items", [])):
                    put(f"tabs[{i}].sections[{j}].fields[{k}].items[{m}].label", it.get("label"))
    about = obj.get("about", {})
    put("about.title", about.get("title"))
    put("about.experimental_note", about.get("experimental_note"))
    put("about.version_hint", about.get("version_hint"))
    for i, l in enumerate(about.get("status_lights", [])):
        put(f"about.status_lights[{i}].label", l.get("label"))
        put(f"about.status_lights[{i}].value", l.get("value"))
    for i, c in enumerate(obj.get("proposal", {}).get("changes", [])):
        put(f"proposal.changes[{i}]", c)
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="CI mode: run every guard but write nothing; also fail if the "
             "committed settings.spec.json is stale.",
    )
    args = parser.parse_args()

    if not SRC.is_file():
        print(f"ERROR: missing {SRC}")
        return 1
    src = SRC.read_text(encoding="utf-8")
    try:
        start = src.index("{", src.index(ASSIGN))
        obj, consumed = json.JSONDecoder().raw_decode(src[start:])
    except ValueError as exc:
        print(f"ERROR G1: spec object is not strict JSON: {exc}")
        print("         Remove comments / trailing commas inside the object.")
        return 1
    tail = src[start + consumed:].strip()
    if tail not in (";", ""):
        print(f"ERROR G1: unexpected trailing text after spec object: {tail[:60]!r}")
        return 1

    html = HTML.read_text(encoding="utf-8") if HTML.is_file() else ""
    if "settings.spec.js" not in html:
        print(f"ERROR G2: {HTML} must reference settings.spec.js")
        return 1
    for css in obj.get("tokens", {}).values():
        if css.split("/")[-1] not in html:
            print(f"ERROR G2: {HTML} must reference {css}")
            return 1

    tabs = obj.get("tabs", [])
    sections = [(t, s) for t in tabs for s in t.get("sections", [])]
    fields = [(t, s, f) for t, s in sections for f in s.get("fields", [])]

    bad_wiring = [
        (t["id"], s["id"], f["key"]) for t, s, f in fields
        if f.get("effective") == "config-only" and f.get("kind") in EDITABLE
        and not s.get("collapsed")
    ]
    if bad_wiring:
        print("ERROR G3: config-only editable controls outside a collapsed section:")
        for item in bad_wiring:
            print("      ", item)
        return 1

    if not obj.get("preview_rows"):
        print("ERROR G4: preview_rows is empty")
        return 1
    bad_preview = [
        f.get("key") for _, _, f in fields
        if f.get("preview") and f.get("kind") not in ("bool", "chipGroup")
    ]
    if bad_preview:
        print(f"ERROR G4: preview=true on a non-toggle field: {bad_preview}")
        return 1

    rules = obj.get("copy_rules", {})
    banned = rules.get("banned_terms", [])
    max_hint = int(rules.get("max_hint_chars", 24))
    bad_terms = [
        (path, term, text) for path, text in ui_strings(obj)
        for term in banned if term in text
    ]
    if bad_terms:
        print("ERROR G5: developer jargon leaked into UI copy:")
        for path, term, text in bad_terms:
            print(f"       {path}: '{term}' in \"{text}\"")
        return 1
    long_hints = [
        (t["id"], s["id"], f.get("key"), f["hint"])
        for t, s, f in fields
        if f.get("hint") and len(f["hint"]) > max_hint
    ]
    if long_hints:
        print(f"ERROR G5: hints must be <= {max_hint} chars (move detail to hover):")
        for item in long_hints:
            print("      ", item)
        return 1

    fake_main = [
        (t["id"], s["id"], f.get("key"), f.get("effective"))
        for t, s, f in fields
        if not s.get("collapsed") and f.get("kind") in EDITABLE
        and f.get("effective") != "live"
    ]
    if fake_main:
        print("ERROR G6: unwired control in a visible (non-collapsed) section:")
        for item in fake_main:
            print("      ", item)
        return 1

    canonical = json.dumps(obj, indent=2, ensure_ascii=False) + "\n"
    if args.check:
        if not DST.is_file():
            print(f"ERROR --check: committed {DST.name} is missing; run locally first")
            return 1
        try:
            committed = json.loads(DST.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            print(f"ERROR --check: {DST.name} is not valid JSON: {exc}")
            return 1
        # Semantic comparison: indentation / key ordering must not cause a
        # false positive, but any changed value must fail the build.
        if committed != obj:
            print(f"ERROR --check: {DST.name} is stale vs {SRC.name}.")
            print("       Run: out/sync_ui_spec.bat, then commit the JSON.")
            return 1
    else:
        DST.write_text(canonical, encoding="utf-8")

    live = sum(1 for _, _, f in fields if f.get("effective") == "live")
    cfg = sum(1 for _, _, f in fields if f.get("effective") == "config-only")
    print("=== UI SPEC SYNC OK ===")
    print(f"source    : {SRC}")
    print(f"json      : {DST}")
    print(f"schema    : {obj.get('schema')}  themes: {', '.join(obj.get('themes', []))}")
    print(f"tabs      : {len(tabs)}  sections: {len(sections)}  fields: {len(fields)}")
    print(f"effective : live={live}  config-only={cfg}")
    print("guards    : G1 strict JSON / G2 asset links / G3 collapsed unwired /")
    print("            G4 preview wiring / G5 copy / G6 zero fake controls")
    return 0


if __name__ == "__main__":
    sys.exit(main())
