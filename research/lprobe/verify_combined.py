"""Independent exact-geometry check of the combined comb + small-parts layout.

L parts are checked with the Python-reference geometry they were placed with
(research/lprobe/parts_8mm_python.json); the 44 small parts are checked with
the Rust-extracted geometry NestBolt placed them with
(parts_8mm_rust.json).  Checks edge clearance >= 10 mm and pairwise clearance
>= 8 mm on every sheet, like LaserNest's validator.

Usage: python research/lprobe/verify_combined.py
"""
from __future__ import annotations

import json
import math
from itertools import combinations
from pathlib import Path

from shapely.geometry import Polygon

HERE = Path(__file__).resolve().parent
OUT = HERE.parent / "lprobe_out"
L_ITEMS = {"10284", "10285", "10286", "10287"}
W, H, EDGE, GAP = 1500.0, 3000.0, 10.0, 8.0

python_parts = {p["item"]: p for p in json.loads((HERE / "parts_8mm_python.json").read_text(encoding="utf-8"))["parts"]}
rust_parts = {p["item"]: p for p in json.loads((HERE / "parts_8mm_rust.json").read_text(encoding="utf-8"))["parts"]}
lay = json.loads((OUT / "comb_with_smalls.json").read_text(encoding="utf-8"))


def transform(points, p):
    mir, rot = p["mirrored"], p["rotation_radians"]
    c, s = math.cos(rot), math.sin(rot)
    tx, ty = p["x"], p["y"]
    out = []
    for x, y in points:
        if mir:
            x = -x
        out.append((x * c - y * s + tx, x * s + y * c + ty))
    return out


ok = True
min_gap = float("inf")
min_edge = float("inf")
for si in range(len(lay["sheets"])):
    ps = [p for p in lay["placements"] if p["sheet_index"] == si]
    shapes = []
    for p in ps:
        src = python_parts if p["item"] in L_ITEMS else rust_parts
        part = src[p["item"]]
        outer = transform(part["outer"], p)
        poly = Polygon(outer, [transform(h, p) for h in part["holes"]])
        shapes.append((p, poly))
        x0, y0, x1, y1 = poly.bounds
        edge = min(x0, y0, W - x1, H - y1)
        min_edge = min(min_edge, edge)
        if edge < EDGE - 1e-6:
            ok = False
            print(f"EDGE FAIL sheet {si + 1} {p['item']} copy {p['copy_index']}: {edge:.3f} mm")
    worst = (float("inf"), None)
    for (pa, ga), (pb, gb) in combinations(shapes, 2):
        d = ga.distance(gb)
        if d < min_gap:
            min_gap = d
        if d < GAP - 1e-6:
            ok = False
            print(f"GAP FAIL sheet {si + 1}: {pa['item']}/{pb['item']} d={d:.3f} mm")
        if d < worst[0]:
            worst = (d, (pa["item"], pb["item"]))
    print(f"sheet {si + 1}: {len(ps)} pieces, min gap {worst[0]:.3f} mm "
          f"({worst[1][0]}/{worst[1][1]}), L={sum(1 for p in ps if p['item'] in L_ITEMS)}")
print(f"ALL: min pairwise gap {min_gap:.3f} mm (required >= {GAP}), "
      f"min edge {min_edge:.3f} mm (required >= {EDGE}), valid={ok}")
