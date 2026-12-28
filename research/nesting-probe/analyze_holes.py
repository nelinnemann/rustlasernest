"""Analyse exported hole sizes to decide which parts get part-in-part enabled."""
from __future__ import annotations

import json
from pathlib import Path

from shapely.geometry import Polygon

DATA = Path(__file__).resolve().parent / "data"
idx = json.loads((DATA / "groups_index.json").read_text(encoding="utf-8"))

for g in idx["groups"]:
    doc = json.loads(Path(g["path"]).read_text(encoding="utf-8"))
    parts = doc["parts"]
    thickness = doc["thickness_mm"]
    spacing = doc["spacing_mm"]
    # smallest part bbox (min dimension) as a rough lower bound on guest size
    min_part_dim = min(min(p["width"], p["height"]) for p in parts)
    print(f"\n=== {doc['group']} t={thickness} spacing={spacing} parts={len(parts)} smallest_part_dim={min_part_dim:.1f} ===")
    for p in parts:
        if not p["holes"]:
            continue
        boxes = []
        for h in p["holes"]:
            poly = Polygon(h)
            if not poly.is_valid:
                continue
            x0, y0, x1, y1 = poly.bounds
            boxes.append((poly.area, x1 - x0, y1 - y0))
        boxes.sort(reverse=True)
        big = [b for b in boxes if min(b[1], b[2]) >= min_part_dim + 2 * spacing]
        print(f"  {p['spec']['item']:12s} {p['spec']['description'][:34]:34s} qty={p['quantity']:3d} "
              f"holes={len(boxes):3d} largest_area={boxes[0][0]:10.0f} largest_wh={boxes[0][1]:7.1f}x{boxes[0][2]:7.1f} "
              f"bbox_candidates={len(big)}")
        if big:
            for a, w, h in big[:4]:
                print(f"        candidate hole {w:.1f}x{h:.1f} area={a:.0f}")
