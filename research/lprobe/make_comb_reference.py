"""Write a renderable layout JSON for the hand comb/staircase prototype.

Mirrors the placements of research/comb_proto.py (16 x 10284 descending plus
8 x 10285 + 3 x 10286 ascending on sheet 1; 8 x 10285 + 5 x 10286 + 8 x 10287
ascending on sheet 2) so it can be rendered by render_layout.py and compared
with the NestBolt candidate images.  Long parts only, as in the prototype.
"""
from __future__ import annotations

import json
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent
PARTS = {p["item"]: p for p in json.loads((HERE / "parts_8mm_python.json").read_text(encoding="utf-8"))["parts"]}
STOCK_W, STOCK_H, EDGE, GAP = 1500.0, 3000.0, 10.0, 8.0
USABLE_H = STOCK_H - 2 * EDGE
LENGTH = 2068.0
PITCH = 39.0
SLACK = USABLE_H - LENGTH
CFG = {"10284": (90.0, 289.0), "10285": (90.0, 290.0), "10286": (270.0, 189.0), "10287": (270.0, 189.0)}


def local_bbox(item, rot):
    part = PARTS[item]
    c, s = math.cos(math.radians(rot)), math.sin(math.radians(rot))
    pts = [(x * c - y * s, x * s + y * c) for x, y in part["outer"]]
    xs = [p[0] for p in pts]
    ys = [p[1] for p in pts]
    return min(xs), min(ys), max(xs), max(ys)


placements = []


def add(sheet, item, copy, bx, by, rot):
    dx0, dy0, _, _ = local_bbox(item, rot)
    ox, oy = bx - dx0, by - dy0
    placements.append(
        {
            "part_id": f"spec-{list(PARTS).index(item)}",
            "item": item,
            "copy_index": copy,
            "sheet_id": f"sheet-{sheet}",
            "sheet_index": sheet,
            "x": ox + EDGE,
            "y": oy + EDGE,
            "rotation_deg": rot % 360.0,
            "rotation_radians": math.radians(rot % 360.0),
            "mirrored": False,
        }
    )


def build():
    # Sheet 0: A16 descending + ascending block (B8, C3)
    for i in range(16):
        add(0, "10284", i, i * PITCH, SLACK - i * PITCH, 90.0)
    asc_x = 874.0 + GAP
    col = 0
    for k in range(8):
        add(0, "10285", k, asc_x + col * PITCH, col * PITCH, 90.0)
        col += 1
    for k in range(3):
        add(0, "10286", k, asc_x + col * PITCH, col * PITCH, 270.0)
        col += 1
    # Sheet 1: ascending block (B8, C5, D8)
    col = 0
    for k in range(8, 16):
        add(1, "10285", k, col * PITCH, col * PITCH, 90.0)
        col += 1
    for k in range(3, 8):
        add(1, "10286", k, col * PITCH, col * PITCH, 270.0)
        col += 1
    for k in range(8):
        add(1, "10287", k, col * PITCH, col * PITCH, 270.0)
        col += 1


build()
sheets = []
for si in range(2):
    ps = [p for p in placements if p["sheet_index"] == si]
    area = sum(PARTS[p["item"]]["net_area_mm2"] for p in ps)
    sheets.append(
        {
            "id": f"sheet-{si}",
            "stock_id": "stock",
            "sheet_index": si,
            "pieces": len(ps),
            "l_pieces": len(ps),
            "small_pieces": 0,
            "utilization_pct": area / (STOCK_W * STOCK_H) * 100.0,
            "mirrored_pieces": 0,
            "net_area_mm2": area,
        }
    )
layout = {
    "tag": "comb_proto_reference",
    "config": {
        "parts_file": str(HERE / "parts_8mm_python.json"),
        "mirror": False,
        "seed": 0,
        "rotations_deg": [0, 90, 180, 270],
        "seconds": 0,
        "quick_start": False,
        "warm_fraction": 0,
        "compress_fraction": 0,
        "window": 0,
        "margin_mm": EDGE,
        "gap_mm": GAP,
    },
    "stock_mm": [STOCK_W, STOCK_H],
    "sheets": sheets,
    "placements": placements,
}
out = HERE.parent / "lprobe_out" / "comb_proto_reference.json"
out.write_text(json.dumps(layout, indent=1), encoding="utf-8")
print(f"wrote {out} with {len(placements)} placements")
