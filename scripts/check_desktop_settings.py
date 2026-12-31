"""检查实际桌面设置页（Windows 在用的 GPUI 实现），无需启动图形环境。

2026-12-22：Windows 主路径已是 settings_gpui.rs。旧的 settings_slint.rs 只是非 Windows 回退，
不再作为守卫对象。用户确认保留「历史通知」页，IA 为六页：
自选股 → 常规 → 外观 → 提醒 → 历史通知 → 关于。
"""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
source = (ROOT / "stock-app/src/settings_gpui.rs").read_text(encoding="utf-8")
source = re.sub(r"(?m)^\s*//.*$", "", source)

pages = ["自选股", "常规", "外观", "提醒", "历史通知", "关于"]
matcher = re.search(r"let labels = (\[.*?\]);", source, re.S)
if not matcher or json.loads(matcher[1]) != pages:
    raise SystemExit("设置导航顺序与桌面约定不一致（应为 " + " → ".join(pages) + "）")

handlers = ["render_watch", "render_regular", "render_appearance", "render_alert", "render_history", "render_about"]
for name, handler in zip(pages, handlers):
    if not re.search(rf'page_header\(\s*"{name}"', source):
        raise SystemExit(f"缺少页面标题：{name}")
    if f"fn {handler}(" not in source:
        raise SystemExit(f"缺少页面渲染函数：{handler}")
for i, handler in enumerate(handlers[:-1]):
    if not re.search(rf"{i} => self\.{handler}\(cx\)", source):
        raise SystemExit(f"页面 {i} 未指向 {handler}")
if not re.search(r"_ => self\.render_about\(cx\)", source):
    raise SystemExit("默认页面应指向 render_about")

expected_controls = {
    "main_per_page", "main_carousel_interval", "taskbar_quote_enabled",
    "taskbar_per_page", "taskbar_carousel_interval", "autostart",
    "font_size", "transparency", "seal_alert_enabled",
    "seal_alert_open_board", "seal_alert_window", "seal_alert_cooldown",
    "seal_alert_min_seal_duration", "ai_interpret_enabled",
}
keys = re.findall(r'(?:toggle_row|stepper_row)\(\s*cx,\s*"(\w+)"', source)
if set(keys) != expected_controls or len(keys) != len(expected_controls):
    raise SystemExit("设置控件重复或变更：" + repr(set(keys) ^ expected_controls))

for key in sorted(expected_controls):
    if key == "autostart":
        if 'if key == "autostart"' not in source:
            raise SystemExit("开机启动开关缺少处理分支")
        continue
    if not re.search(rf'"{key}"\s*=>', source):
        raise SystemExit(f"控件缺少读取/处理分支：{key}")
    if f"merged.{key} = cfg.{key};" not in source:
        raise SystemExit(f"控件缺少保存映射：{key}")

for handler in ["add_code", "remove_watch", "undo_watch", "move_watch", "set_font_family", "check_update"]:
    if f"fn {handler}(" not in source:
        raise SystemExit(f"交互回调缺失：{handler}")

print(f"GPUI 设置检查通过：{len(pages)} 页，{len(keys)} 个开关或步进控件")
