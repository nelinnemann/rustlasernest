"""Check whether the 8 mm group already contains left/right mirror pairs.

Compares 10284 vs mirrored 10285 and 10286 vs mirrored 10287 after aligning
bounding boxes, using the geometry NestBolt was given (parts_8mm_rust.json).
"""
from __future__ import annotations

import json
from pathlib import Path

from shapely.geometry import Polygon
from shapely.ops import unary_union
from shapely.affinity import translate, scale

HERE = Path(__file__).resolve().parent
PARTS = {p["item"]: p for p in json.loads((HERE / "parts_8mm_rust.json").read_text(encoding="utf-8"))["parts"]}


def shape(item):
    p = PARTS[item]
    return Polygon(p["outer"], p["holes"])


def normalize(poly):
    x0, y0, x1, y1 = poly.bounds
    return translate(poly, -x0, -y0)


for a, b in [("10284", "10285"), ("10286", "10287")]:
    pa = normalize(shape(a))
    pb = normalize(shape(b))
    # mirror b about vertical axis and re-align to origin
    pbm = normalize(scale(pb, xfact=-1.0, yfact=1.0, origin=(0, 0)))
    sym = pa.symmetric_difference(pbm)
    inter = pa.intersection(pbm)
    print(f"{a} vs mirrored {b}: area {pa.area:.1f} / {pb.area:.1f} mm2, "
          f"intersection {inter.area:.1f} ({inter.area / pa.area * 100:.2f}% of {a}), "
          f"symmetric difference {sym.area:.1f} mm2, bounds {tuple(round(v, 1) for v in pa.bounds)} / "
          f"{tuple(round(v, 1) for v in pb.bounds)}")
    print(f"  {a} area {PARTS[a]['net_area_mm2']:.1f}, {b} area {PARTS[b]['net_area_mm2']:.1f}, "
          f"difference {PARTS[a]['net_area_mm2'] - PARTS[b]['net_area_mm2']:+.1f} mm2")
