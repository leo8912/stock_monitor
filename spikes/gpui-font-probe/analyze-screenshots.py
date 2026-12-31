"""Pixel-level checks for the three GPUI text-rendering screenshots.

Run with the bundled DSH Python (needs Pillow + numpy):
  python analyze-screenshots.py
Reads window-{default,grayscale,subpixel}.png and writes pixel-diff.json.
"""
from pathlib import Path
import json
import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent
MODES = ("default", "grayscale", "subpixel")
PAIRS = (("default", "grayscale"), ("default", "subpixel"), ("grayscale", "subpixel"))
# Outer window pixels include DWM/GPUI rounded-corner transparency. What shows
# through those transparent margins depends on which probe window happens to be
# underneath, so it is desktop background, not text rendering. Restrict pixel
# checks to the same interior content rectangle that contains the whole UI.
CONTENT_ROI = (32, 56, 1336, 912)  # x0, y0, x1, y1 in the 1368x939 screenshot
CX0, CY0, CX1, CY1 = CONTENT_ROI
# The sidebar mode label is SUPPOSED to differ (different words in each run).
# Exclude it to test whether the identical UI glyphs are rendered differently.
MODE_LABEL_MASK_FULL = (slice(752, 800), slice(40, 235))  # y, x
ROIS = {
    "header_title_waiguan": (350, 112, 480, 180),          # “外观” 32px Bold
    "tile_name_guizhou": (400, 384, 535, 430),              # “贵州茅台” 18px in weight tiles
    "tile_number_1486": (1075, 380, 1260, 430),             # “1,486.20” 24px Bold
    "market_row_guizhou": (400, 610, 1120, 670),           # row 1: name + price, red
    "market_row_ningde": (400, 700, 1120, 760),            # row 2: name + price, green
    "market_row_zhongguo": (400, 790, 1120, 850),          # row 3: name + price, neutral
}


def load(mode):
    path = ROOT / f"window-{mode}.png"
    img = Image.open(path).convert("RGB")
    full = np.asarray(img, dtype=np.int16)
    return img, full[CY0:CY1, CX0:CX1]


def diff_stats(a, b, roi=None, mask_mode_label=False):
    """a, b are already cropped to the content ROI."""
    if roi is not None:
        x0, y0, x1, y1 = roi
        a = a[y0:y1, x0:x1]
        b = b[y0:y1, x0:x1]
    d = np.abs(a - b)
    mask = d.max(axis=2) > 0
    if mask_mode_label:
        local = np.ones(mask.shape, dtype=bool)
        local[MODE_LABEL_MASK_FULL] = False  # content ROI offset is zero in y here
        # arrays are content-local; convert full-image label coords
        local = np.ones(mask.shape, dtype=bool)
        local[MODE_LABEL_MASK_FULL[0].start - CY0:MODE_LABEL_MASK_FULL[0].stop - CY0, MODE_LABEL_MASK_FULL[1].start - CX0:MODE_LABEL_MASK_FULL[1].stop - CX0] = False
        mask &= local
    result = {
        "pixels_considered": int(mask.size),
        "different_pixels": int(mask.sum()),
        "max_channel_delta": int(d[mask].max()) if mask.any() else 0,
        "mean_abs_delta_over_different_pixels": round(float(d[mask].mean()), 4) if mask.any() else 0.0,
    }
    ys, xs = np.nonzero(mask)
    if len(xs):
        result["diff_bbox_xyxy_content_local"] = [int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1]
        dm = d[mask]
        result["different_pixels_with_channel_delta_spread_gt_2"] = int((dm.max(axis=1) - dm.min(axis=1) > 2).sum())
        result["different_pixels_with_channel_delta_spread_gt_8"] = int((dm.max(axis=1) - dm.min(axis=1) > 8).sum())
    else:
        result["diff_bbox_xyxy_content_local"] = None
        result["different_pixels_with_channel_delta_spread_gt_2"] = 0
        result["different_pixels_with_channel_delta_spread_gt_8"] = 0
    return result


def main():
    imgs, arrays = {}, {}
    for mode in MODES:
        imgs[mode], arrays[mode] = load(mode)
    sizes = {m: list(imgs[m].size) for m in MODES}
    assert len({tuple(s) for s in sizes.values()}) == 1, sizes
    out = {"sizes": sizes, "content_roi_xyxy": CONTENT_ROI, "pairs": {}, "rois": {}, "notes": {}}
    for am, bm in PAIRS:
        key = f"{am}_vs_{bm}"
        out["pairs"][key] = diff_stats(arrays[am], arrays[bm], mask_mode_label=True)
    for roi_name, roi in ROIS.items():
        local_roi = (roi[0] - CX0, roi[1] - CY0, roi[2] - CX0, roi[3] - CY0)
        out["rois"][roi_name] = {}
        for am, bm in PAIRS:
            out["rois"][roi_name][f"{am}_vs_{bm}"] = diff_stats(arrays[am], arrays[bm], roi=local_roi)
    # Sanity check: outside the mode label, PlatformDefault should equal either Subpixel or Grayscale.
    default_sub = out["pairs"]["default_vs_subpixel"]["different_pixels"]
    default_gray = out["pairs"]["default_vs_grayscale"]["different_pixels"]
    gray_sub = out["pairs"]["grayscale_vs_subpixel"]["different_pixels"]
    if default_sub == 0 and gray_sub > 0:
        out["notes"]["platform_default_equals"] = "subpixel (system ClearType active at startup)"
    elif default_gray == 0 and gray_sub > 0:
        out["notes"]["platform_default_equals"] = "grayscale (system ClearType inactive at startup)"
    elif default_sub == 0 and gray_sub == 0:
        out["notes"]["platform_default_equals"] = "both (all three modes rendered identically outside the label)"
    else:
        out["notes"]["platform_default_equals"] = "neither exactly; inspect diff stats"
    out["notes"]["mode_label_exclusion_xyxy_full_screenshot"] = [40, 752, 235, 800]
    out["notes"]["excluded_border"] = "Pixels outside CONTENT_ROI are window chrome/transparent rounded-corner margins showing desktop background behind each probe window; they are not used for text rendering verdicts."
    out["notes"]["method"] = "Exact RGB pixel comparison after screenshot capture; screenshots are of the same logical layout in three processes. ROIS are full-screenshot xyxy coordinates; diff bboxes are content-local."
    text = json.dumps(out, ensure_ascii=False, indent=2)
    (ROOT / "pixel-diff.json").write_text(text + "\n", encoding="utf-8")
    # concise stdout summary
    for k, v in out["pairs"].items():
        print(k, "different_pixels =", v["different_pixels"], "max_delta =", v["max_channel_delta"], "bbox =", v["diff_bbox_xyxy_content_local"])
    print("platform_default_equals:", out["notes"]["platform_default_equals"])


if __name__ == "__main__":
    main()
