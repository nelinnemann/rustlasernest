"""Prototype: 24 L-flanges per sheet in two interlocked staircases (12 + 12).

Uses 16 x 10284 plus 8 x mirrored 10285 as the descending (A) chain, and
8 x 10285 + 8 x 10286 + 8 x 10287 as the ascending (B) chain.  Each sheet gets
12 A descending + 12 B ascending.  This is the pattern the user drew.
"""
from __future__ import annotations

import json
import math
import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.geometry import transform_shape
from shapely import affinity
from shapely.geometry import Polygon

OUT = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\comb24_proto")
OUT.mkdir(parents=True, exist_ok=True)
STOCK_W, STOCK_H, EDGE, GAP, PITCH = 1500.0, 3000.0, 10.0, 8.0, 39.0
LENGTH = 2068.0
CHAIN_TOP = EDGE + LENGTH + 11 * PITCH  # 2507.0; leaves a 483 mm clean top strip

specs = {
    s.source.name[:5]: s
    for s in load_specs(Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
    if abs(s.thickness_mm - 8.0) < 1e-9 and s.material == "S235JR"
}


def mirror(shape):
    return affinity.scale(shape, xfact=-1.0, yfact=1.0, origin=(0.0, 0.0))


def placed_polygon(item: str, x: float, y: float, rot: float, mirrored: bool):
    shape = specs[item].geometry.material_shape
    if mirrored:
        shape = mirror(shape)
    return transform_shape(shape, x, y, rot)


def add(placements, sheet, item, copy, bx, by, rot, mirrored=False):
    """Place the rotated (and optionally mirrored) part's bbox lower-left at bx,by."""
    shape = specs[item].geometry.material_shape
    local = mirror(shape) if mirrored else shape
    x0, y0, _, _ = transform_shape(local, 0.0, 0.0, rot).bounds
    x, y = bx - x0, by - y0
    poly = placed_polygon(item, x, y, rot, mirrored)
    placements.append(
        {
            "sheet": sheet,
            "item": item,
            "copy": copy,
            "x": x,
            "y": y,
            "rotation_deg": rot,
            "mirrored": mirrored,
            "bbox": [round(v, 3) for v in poly.bounds],
            "polygon": poly,
        }
    )


placements = []
for sheet in (0, 1):
    # Descending A chain: 8 x 10284 (i=0..7), 4 x mirrored 10285 (i=8..11)
    for i in range(12):
        if i < 8:
            item, copy, mirrored = "10284", sheet * 8 + i, False
        else:
            item, copy, mirrored = "10285", sheet * 4 + (i - 8), True
        bx = EDGE + i * PITCH
        by = CHAIN_TOP - LENGTH - i * PITCH
        add(placements, sheet, item, copy, bx, by, 90.0, mirrored)
    # Ascending B chain: 4 x 10285, 4 x 10286, 4 x 10287
    x_start = EDGE + 11 * PITCH + 290.0 + GAP  # 10 + 429 + 290 + 8 = 737
    for k in range(12):
        if k < 4:
            item, copy, rot = "10285", 8 + sheet * 4 + k, 90.0
        elif k < 8:
            item, copy, rot = "10286", sheet * 4 + (k - 4), 270.0
        else:
            item, copy, rot = "10287", sheet * 4 + (k - 8), 270.0
        add(placements, sheet, item, copy, x_start + k * PITCH, EDGE + k * PITCH, rot)

# Verify counts against source quantities.
from collections import Counter

# Small parts: 12 x 10218 (rotated 90 deg) + 10 x 10227 per sheet, all in the
# staircase gaps below the 2507 mm L-chain top.  The full-width top strip stays clear.
for sheet in (0, 1):
    big_copy = sheet * 12
    for col, bx in enumerate((477.0, 593.0)):
        for row, by in enumerate((10.0, 308.0, 606.0)):
            add(placements, sheet, "10218", big_copy + col * 3 + row, bx, by, 90.0)
    for col, bx in enumerate((1205.0, 1321.0)):
        for row, by in enumerate((478.0, 776.0, 1074.0)):
            add(placements, sheet, "10218", big_copy + 6 + col * 3 + row, bx, by, 90.0)
    small_copy = sheet * 10
    central = [(477.0, 904.0), (550.5, 904.0), (624.0, 904.0), (477.0, 973.6), (550.5, 973.6)]
    right = [(1205.0, 1372.0), (1278.5, 1372.0), (1352.0, 1372.0), (1205.0, 1441.6), (1278.5, 1441.6)]
    for i, (bx, by) in enumerate(central + right):
        add(placements, sheet, "10227", small_copy + i, bx, by, 0.0)

counts = Counter((p["item"], p["mirrored"]) for p in placements)
print("counts:", dict(counts))
assert sum(1 for p in placements if p["item"] == "10284") == 16
assert sum(1 for p in placements if p["item"] == "10285" and p["mirrored"]) == 8
assert sum(1 for p in placements if p["item"] == "10285" and not p["mirrored"]) == 8
assert sum(1 for p in placements if p["item"] == "10286") == 8
assert sum(1 for p in placements if p["item"] == "10287") == 8
assert sum(1 for p in placements if p["item"] == "10218") == 24
assert sum(1 for p in placements if p["item"] == "10227") == 20

# Validate each sheet.
for sheet in (0, 1):
    ps = [p for p in placements if p["sheet"] == sheet]
    min_gap = math.inf
    min_edge = math.inf
    for i, a in enumerate(ps):
        b = a["bbox"]
        min_edge = min(min_edge, b[0], b[1], STOCK_W - b[2], STOCK_H - b[3])
        assert b[0] >= EDGE - 1e-6 and b[1] >= EDGE - 1e-6 and b[2] <= STOCK_W - EDGE + 1e-6 and b[3] <= STOCK_H - EDGE + 1e-6, (sheet, a["item"], b)
        for c in ps[i + 1 :]:
            d = a["polygon"].distance(c["polygon"])
            min_gap = min(min_gap, d)
            if d < GAP - 1e-6:
                print("COLLISION", sheet, a["item"], a["copy"], c["item"], c["copy"], d)
    union = ps[0]["polygon"]
    for p in ps[1:]:
        union = union.union(p["polygon"])
    print(
        f"sheet {sheet}: {len(ps)} parts, min_gap {min_gap:.3f}, min_edge {min_edge:.3f}, "
        f"x {min(p['bbox'][0] for p in ps):.1f}..{max(p['bbox'][2] for p in ps):.1f}, "
        f"y {min(p['bbox'][1] for p in ps):.1f}..{max(p['bbox'][3] for p in ps):.1f}, "
        f"net area {sum(p['polygon'].area for p in ps)/1e6:.3f} m2"
    )

# Write a JSON for the in-house renderer if wanted.
data = {
    "config": {"stock": [STOCK_W, STOCK_H], "edge": EDGE, "gap": GAP, "pitch": PITCH},
    "placements": [
        {k: v for k, v in p.items() if k != "polygon"} for p in placements
    ],
}
(OUT / "placements.json").write_text(json.dumps(data, indent=1), encoding="utf-8")
print("wrote", OUT / "placements.json")
