"""Render lprobe layout JSON to PNG (one image per sheet + combined) and SVG.

Usage:
    python research/lprobe/render_layout.py <layout.json> [--scale 0.36]

Reads the parts file named in the layout's config (parts_8mm_rust.json or
parts_8mm_python.json) and applies the NestBolt transform exactly as the
validator does: reflect local x when mirrored, rotate, translate.
Mirrored placements get a red outline; all others get a black outline.
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

COLORS = {
    "10284": (76, 114, 176),
    "10285": (221, 132, 82),
    "10286": (85, 168, 104),
    "10287": (196, 78, 82),
    "10218": (129, 114, 179),
    "10227": (147, 120, 96),
}
LABELS = {
    "10284": "10284",
    "10285": "10285",
    "10286": "10286",
    "10287": "10287",
    "10218": "MomentArm",
    "10227": "Bracket",
}
BG = (247, 247, 245)
SHEET_FILL = (255, 255, 255)
OUTLINE = (30, 30, 30)
MIRROR_OUTLINE = (214, 39, 40)
MARGIN_COLOR = (170, 170, 170)


def font(size: int):
    for name in ("arial.ttf", "DejaVuSans.ttf", "segoeui.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default()


def transform(points, placement):
    mir = placement["mirrored"]
    rot = placement["rotation_radians"]
    c, s = math.cos(rot), math.sin(rot)
    tx, ty = placement["x"], placement["y"]
    out = []
    for x, y in points:
        if mir:
            x = -x
        out.append((x * c - y * s + tx, x * s + y * c + ty))
    return out


def bbox(points):
    xs = [p[0] for p in points]
    ys = [p[1] for p in points]
    return min(xs), min(ys), max(xs), max(ys)


def draw_sheet(layout, parts, sheet, scale, show_labels=True):
    W, H = layout["stock_mm"]
    m = layout["config"]["margin_mm"]
    img = Image.new("RGB", (int(W * scale) + 1, int(H * scale) + 1), BG)
    d = ImageDraw.Draw(img)

    def X(x):
        return x * scale

    def Y(y):
        return (H - y) * scale  # y up -> image y down

    # sheet and margin rectangle
    d.rectangle([X(0), Y(H), X(W), Y(0)], fill=SHEET_FILL, outline=(90, 90, 90))
    d.rectangle([X(m), Y(H - m), X(W - m), Y(m)], outline=MARGIN_COLOR, width=1)

    for p in layout["placements"]:
        if p["sheet_index"] != sheet["sheet_index"]:
            continue
        item = p["item"]
        part = parts[item]
        col = COLORS.get(item, (150, 150, 150))
        outer = transform(part["outer"], p)
        fill = tuple(int(c * 0.75 + 255 * 0.25) for c in col)
        d.polygon([(X(x), Y(y)) for x, y in outer], fill=fill)
        for h in part["holes"]:
            hole = transform(h, p)
            # erase hole to sheet background, then outline lightly
            d.polygon([(X(x), Y(y)) for x, y in hole], fill=SHEET_FILL)
            d.line([(X(x), Y(y)) for x, y in hole] + [(X(hole[0][0]), Y(hole[0][1]))],
                   fill=(160, 160, 160), width=1)
        edge = MIRROR_OUTLINE if p["mirrored"] else OUTLINE
        d.line([(X(x), Y(y)) for x, y in outer] + [(X(outer[0][0]), Y(outer[0][1]))],
               fill=edge, width=2 if p["mirrored"] else 1)
        if show_labels and item.startswith("1028"):
            x0, y0, x1, y1 = bbox(outer)
            cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
            text = LABELS.get(item, item) + (" M" if p["mirrored"] else "")
            d.text((X(cx) - 12, Y(cy) - 6), text, fill=(20, 20, 20), font=font(11))
    return img


def draw_combined(layout, parts, scale, show_labels=True, gap=26):
    W, H = layout["stock_mm"]
    imgs = []
    for i, sheet in enumerate(layout["sheets"]):
        imgs.append(draw_sheet(layout, parts, dict(sheet, sheet_index=i), scale, show_labels))
    title_h = 46
    w = sum(im.width for im in imgs) + gap * (len(imgs) + 1)
    h = max(im.height for im in imgs) + title_h + gap
    canvas = Image.new("RGB", (w, h), BG)
    d = ImageDraw.Draw(canvas)
    cfg = layout["config"]
    title = (
        f"{layout['tag']}  |  mirror={cfg['mirror']}  seed={cfg['seed']}  "
        f"rotations={len(cfg['rotations_deg'])}  budget={cfg['seconds']}s  "
        f"quick_start={cfg['quick_start']}  warm={cfg['warm_fraction']}  "
        f"compress={cfg['compress_fraction']}  |  {len(layout['sheets'])} sheets, "
        f"{len(layout['placements'])} pieces, mirrored={sum(1 for p in layout['placements'] if p['mirrored'])}"
    )
    d.text((gap, 10), title, fill=(20, 20, 20), font=font(15))
    x = gap
    for i, (im, sheet) in enumerate(zip(imgs, layout["sheets"])):
        canvas.paste(im, (x, title_h + gap))
        cap = (f"sheet {i + 1} ({sheet['id']}): {sheet['pieces']} pcs, "
               f"{sheet['l_pieces']} L + {sheet['small_pieces']} small, "
               f"{sheet['utilization_pct']:.1f}% util, {sheet['mirrored_pieces']} mirrored")
        d.text((x, title_h + gap + im.height + 4), cap, fill=(30, 30, 30), font=font(12))
        x += im.width + gap
    return canvas


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("layout")
    ap.add_argument("--scale", type=float, default=0.36)
    ap.add_argument("--outdir", default=None)
    ap.add_argument("--no-labels", action="store_true")
    ap.add_argument("--hires", action="store_true", help="also write 0.62 px/mm per-sheet PNGs")
    args = ap.parse_args()

    layout_path = Path(args.layout).resolve()
    layout = json.loads(layout_path.read_text(encoding="utf-8"))
    outdir = Path(args.outdir) if args.outdir else layout_path.parent
    outdir.mkdir(parents=True, exist_ok=True)
    parts_path = Path(layout["config"]["parts_file"])
    parts_doc = json.loads(parts_path.read_text(encoding="utf-8"))
    parts = {p["item"]: p for p in parts_doc["parts"]}
    tag = layout["tag"]
    combined = draw_combined(layout, parts, args.scale, not args.no_labels)
    combined_path = outdir / f"{tag}_combined.png"
    combined.save(combined_path)
    for i, sheet in enumerate(layout["sheets"]):
        im = draw_sheet(layout, parts, dict(sheet, sheet_index=i), args.scale, not args.no_labels)
        im.save(outdir / f"{tag}_sheet{i + 1}.png")
        if args.hires:
            im2 = draw_sheet(layout, parts, dict(sheet, sheet_index=i), 0.62, not args.no_labels)
            im2.save(outdir / f"{tag}_sheet{i + 1}_hires.png")
    print(f"wrote {combined_path}")


if __name__ == "__main__":
    main()
