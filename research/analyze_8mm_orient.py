"""Print bounding boxes and foot extents for each 8 mm L-part at 0/90/180/270."""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.geometry import transform_shape

specs = load_specs(Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
for s in specs:
    if not (abs(s.thickness_mm - 8.0) < 1e-9 and s.source.name[:5] in {"10284", "10285", "10286", "10287"}):
        continue
    g = s.geometry.material_shape
    print("=" * 90)
    print(s.source.name, "qty", s.quantity)
    for rot in (0, 90, 180, 270):
        p = transform_shape(g, 0.0, 0.0, rot)
        x0, y0, x1, y1 = p.bounds
        w, h = x1 - x0, y1 - y0
        # Keep long leg vertical: h > w.  Measure the foot end and its horizontal reach.
        print(f" rot={rot:3d} bbox=({x0:.1f},{y0:.1f})-({x1:.1f},{y1:.1f}) w={w:.1f} h={h:.1f}")
        if h > w:
            # sample x-slices at the ends and interior to see foot reach
            from shapely.geometry import LineString
            for label, yy in (("bottom+5", y0 + 5), ("bottom+100", y0 + 100), ("mid", (y0 + y1) / 2), ("top-100", y1 - 100), ("top-5", y1 - 5)):
                line = LineString([(x0 - 5, yy), (x1 + 5, yy)])
                inter = p.intersection(line)
                geoms = getattr(inter, "geoms", [inter])
                xs = []
                for gg in geoms:
                    if not gg.is_empty:
                        xs.append((round(min(c[0] for c in gg.coords) - x0, 1), round(max(c[0] for c in gg.coords) - x0, 1)))
                print(f"      {label:<10} y={yy - y0:7.1f}: x-from-0 {xs}")
