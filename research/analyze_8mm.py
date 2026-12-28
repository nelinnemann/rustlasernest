"""Describe the 8mm L-flange shapes: cross-section widths and foot geometry."""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs

specs = load_specs(Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
for s in specs:
    if not (abs(s.thickness_mm - 8.0) < 1e-9 and s.source.name[:5] in {"10284", "10285", "10286", "10287"}):
        continue
    g = s.geometry.material_shape
    minx, miny, maxx, maxy = g.bounds
    print("=" * 100)
    print(s.source.name, "qty", s.quantity, "bbox", round(maxx - minx, 1), "x", round(maxy - miny, 1), "area", round(g.area))
    # y-slices: compute intersection of polygon with horizontal line for a few y values; use largest contiguous x interval
    from shapely.geometry import LineString
    for y in [1, 5, 10, 20, 30, 40, 60, 80, 100, 150, 190, 250, 300, 500, 1000, 1500, 1900, 2000, 2050, 2060]:
        if y > maxy - miny:
            continue
        line = LineString([(minx - 10, miny + y), (maxx + 10, miny + y)])
        inter = g.intersection(line)
        geoms = getattr(inter, "geoms", [inter])
        spans = []
        for part in geoms:
            if part.is_empty:
                continue
            xs = [c[0] for c in part.coords]
            spans.append((round(min(xs), 1), round(max(xs), 1), round(max(xs) - min(xs), 1)))
        print(f"  y={y:4d}: {spans}")
    # x-slices
    for x in [1, 5, 10, 20, 30, 60, 100, 150, 200, 250, 280]:
        if x > maxx - minx:
            continue
        line = LineString([(minx + x, miny - 10), (minx + x, maxy + 10)])
        inter = g.intersection(line)
        geoms = getattr(inter, "geoms", [inter])
        spans = []
        for part in geoms:
            if part.is_empty:
                continue
            ys = [c[1] for c in part.coords]
            spans.append((round(min(ys), 1), round(max(ys), 1), round(max(ys) - min(ys), 1)))
        print(f"  x={x:4d}: {spans}")
