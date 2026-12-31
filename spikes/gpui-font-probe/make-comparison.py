"""Build human-readable comparison sheets from the raw GPUI screenshots.

Run with the bundled DSH Python (needs Pillow):
  python make-comparison.py
Writes overview-three-modes.png and font-comparison-grayscale-vs-cleartype.png.
The source PNGs are never modified.
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent
BG = (11, 16, 22)
TEXT = (234, 240, 247)
MUTED = (154, 169, 189)
ACCENT = (76, 194, 255)
RULE = (36, 49, 66)


def font(size, bold=False):
    path = "C:/Windows/Fonts/msyhbd.ttc" if bold else "C:/Windows/Fonts/msyh.ttc"
    return ImageFont.truetype(path, size)


def make_zoom_sheet():
    imgs = {
        "grayscale": Image.open(ROOT / "window-grayscale.png").convert("RGB"),
        "subpixel": Image.open(ROOT / "window-subpixel.png").convert("RGB"),
    }
    crops = [
        ("标题「外观」 · 32 px · Bold 700", (350, 112, 480, 180)),
        ("贵州茅台 · 18 px · Regular 400（字重块）", (400, 384, 535, 430)),
        ("1,486.20 · 24 px · Bold 700（大数字）", (1075, 380, 1260, 430)),
    ]
    cols = [
        ("grayscale", "灰度  Grayscale"),
        ("subpixel", "次像素  Subpixel · ClearType"),
    ]
    scale = 3
    pad = 28
    col_gap = 32
    col_w = max((box[2] - box[0]) * scale for _, box in crops) + 4
    width = pad * 2 + col_w * 2 + col_gap
    title_font = font(25, bold=True)
    subtitle_font = font(14)
    header_font = font(20, bold=True)
    label_font = font(16, bold=True)
    note_font = font(13)
    small_font = font(12)
    # measure vertical layout first
    y = 24
    title_y = y
    y += 38
    subtitle_y = y
    y += 30
    header_y = y
    y += 36
    rule_y = y
    y += 18
    row_ys = []
    for _, box in crops:
        row_ys.append(y)
        y += 26 + (box[3] - box[1]) * scale + 24
    footer_y = y + 8
    height = footer_y + 58
    sheet = Image.new("RGB", (width, height), BG)
    draw = ImageDraw.Draw(sheet)
    draw.text((pad, title_y), "GPUI Windows 字体探针 · 抗锯齿对照", font=title_font, fill=TEXT)
    draw.text((pad, subtitle_y), "Microsoft YaHei UI · 相同的窗口布局与字号 · 3× 最近邻放大（保留原始物理像素）", font=subtitle_font, fill=MUTED)
    for idx, (_, label) in enumerate(cols):
        x = pad + idx * (col_w + col_gap)
        draw.text((x, header_y), label, font=header_font, fill=TEXT)
        if idx == 1:
            # small accent underline for the forced ClearType column
            tw = draw.textlength(label, font=header_font)
            draw.rectangle((x, header_y + 29, x + tw, header_y + 31), fill=ACCENT)
    draw.line((pad, rule_y, width - pad, rule_y), fill=RULE, width=1)
    for row_i, ((label, box), ry) in enumerate(zip(crops, row_ys)):
        draw.text((pad, ry), label, font=label_font, fill=MUTED)
        crop_y = ry + 26
        for col_i, (mode, _) in enumerate(cols):
            crop = imgs[mode].crop(box)
            zoomed = crop.resize((crop.width * scale, crop.height * scale), Image.Resampling.NEAREST)
            x = pad + col_i * (col_w + col_gap)
            sheet.paste(zoomed, (x, crop_y))
    draw.line((pad, footer_y - 12, width - pad, footer_y - 12), fill=RULE, width=1)
    draw.text((pad, footer_y), "本机实测：PlatformDefault 与 Subpixel 在内容区逐像素相同（模式标签除外）；Grayscale 与 Subpixel 有 42,374 个像素不同。", font=note_font, fill=MUTED)
    draw.text((pad, footer_y + 24), "原始截图：window-grayscale.png / window-subpixel.png · 1368×939 物理像素 · Windows 显示缩放 150%", font=small_font, fill=MUTED)
    out = ROOT / "font-comparison-grayscale-vs-cleartype.png"
    sheet.save(out, optimize=True)
    print("wrote", out, sheet.size)


def make_overview():
    modes = [
        ("grayscale", "灰度  Grayscale"),
        ("subpixel", "次像素  Subpixel · ClearType"),
        ("default", "平台默认  PlatformDefault · 本机等同 ClearType"),
    ]
    pad = 24
    gap = 16
    top = 22
    title_font = font(24, bold=True)
    subtitle_font = font(14)
    label_font = font(17, bold=True)
    first = Image.open(ROOT / "window-default.png").convert("RGB")
    thumb_w = first.width // 2
    thumb_h = round(first.height / 2)
    width = pad * 2 + 3 * thumb_w + 2 * gap
    title_y = top
    subtitle_y = top + 38
    label_y = top + 88
    image_y = label_y + 32
    height = image_y + thumb_h + pad
    sheet = Image.new("RGB", (width, height), BG)
    draw = ImageDraw.Draw(sheet)
    draw.text((pad, title_y), "GPUI Windows 字体探针 · 三种 TextRenderingMode 全窗概览", font=title_font, fill=TEXT)
    draw.text((pad, subtitle_y), "1368×939 物理像素截图按 50% 缩小 · 三次独立进程同一布局 · Windows 显示缩放 150%（GPUI 逻辑窗口 900×620）", font=subtitle_font, fill=MUTED)
    for i, (mode, label) in enumerate(modes):
        img = Image.open(ROOT / f"window-{mode}.png").convert("RGB")
        thumb = img.resize((thumb_w, thumb_h), Image.Resampling.LANCZOS)
        x = pad + i * (thumb_w + gap)
        draw.text((x, label_y), label, font=label_font, fill=TEXT)
        sheet.paste(thumb, (x, image_y))
        draw.rectangle((x - 1, image_y - 1, x + thumb_w, image_y + thumb_h), outline=RULE, width=1)
    out = ROOT / "overview-three-modes.png"
    sheet.save(out, optimize=True)
    print("wrote", out, sheet.size)


if __name__ == "__main__":
    make_zoom_sheet()
    make_overview()
