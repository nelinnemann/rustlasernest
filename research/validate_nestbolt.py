"""Independently measure a Nestbolt job/layout with Shapely (research only)."""
from __future__ import annotations

import json
import math
import sys
from collections import defaultdict
from pathlib import Path

from shapely.affinity import rotate, translate
from shapely.geometry import LineString, Polygon
from shapely.ops import unary_union


def shape(poly):
    outer = Polygon(poly["outer"])
    if not outer.is_valid:
        outer = outer.buffer(0)
    holes = []
    for ring in poly.get("holes", []):
        h = Polygon(ring)
        if not h.is_valid:
            h = h.buffer(0)
        if not h.is_empty:
            holes.append(h)
    return Polygon(outer.exterior.coords, [h.exterior.coords for h in holes])


def main():
    folder = Path(sys.argv[1])
    job = json.loads((folder / "job.json").read_text(encoding="utf-8"))
    layout = json.loads((folder / "layout.json").read_text(encoding="utf-8"))
    stocks = {s["id"]: s for s in job["stocks"]}
    parts = {p["id"]: p for p in job["parts"]}
    print("job clearance", job["clearance"], "edge_clearance", job["edge_clearance"])
    # First part geometry structure.
    first = job["parts"][0]
    print("part geometry type", type(first["geometry"]).__name__, "len", len(first["geometry"]))
    if first["geometry"]:
        print("component keys", list(first["geometry"][0].keys()))
    sheet_polys = defaultdict(list)
    for pl in layout["placements"]:
        part = parts[pl["part_id"]]
        geom = part["geometry"]
        polys = [shape(comp) for comp in geom]
        # One rigid transform for all components.
        ang = pl["transform"].get("rotation_radians", 0.0)
        tx, ty = pl["transform"]["translation"]
        if pl["transform"].get("mirrored"):
            polys = [p.scale(-1, 1, origin=(0, 0)) for p in polys]
        transformed = []
        for p in polys:
            p = rotate(p, math.degrees(ang), origin=(0, 0), use_radians=False)
            p = translate(p, tx, ty)
            transformed.append(p)
        sheet_polys[pl["sheet_id"]].extend(transformed)
    total_net = 0.0
    min_edge = float("inf")
    overlaps = 0
    for sid, polys in sorted(sheet_polys.items()):
        sheet = next(s for s in layout["sheets"] if s["id"] == sid)
        stock = stocks[sheet["stock_id"]]
        # Measure against the real 1500 x 3000 sheet even if the solve used a
        # slightly expanded guard stock.
        W, H = 1500.0, 3000.0
        xs = [p.bounds for p in polys]
        mnx = min(b[0] for b in xs)
        mny = min(b[1] for b in xs)
        mxx = max(b[2] for b in xs)
        mxy = max(b[3] for b in xs)
        edge = min(mnx, mny, W - mxx, H - mxy)
        min_edge = min(min_edge, edge)
        area = sum(p.area for p in polys)
        total_net += area
        # adjacent polygons in either x or y direction only.
        gaps = float("inf")
        for i in range(len(polys)):
            for j in range(i + 1, len(polys)):
                bi, bj = polys[i].bounds, polys[j].bounds
                if bi[2] + 40 < bj[0] or bj[2] + 40 < bi[0]:
                    continue
                if bi[3] + 40 < bj[1] or bj[3] + 40 < bi[1]:
                    continue
                d = polys[i].distance(polys[j])
                if polys[i].intersects(polys[j]) and not polys[i].touches(polys[j]):
                    overlaps += 1
                elif d < gaps:
                    gaps = d
        print(
            f"sheet {sid}: pieces={len(polys)} net={area/1e6:.3f}m2 util={area/(W*H)*100:.2f}% "
            f"edge_min={edge:.3f}mm gap_min={gaps:.3f}mm bounds=({mnx:.2f},{mny:.2f})-({mxx:.2f},{mxy:.2f})"
        )
    print(
        f"TOTAL sheets={len(sheet_polys)} pieces={sum(len(v) for v in sheet_polys.values())} "
        f"net={total_net/1e6:.3f}m2 edge_min={min_edge:.3f}mm overlaps={overlaps}"
    )


if __name__ == "__main__":
    main()
