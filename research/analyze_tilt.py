"""Identify parts whose source outline is tilted relative to its axis-aligned bbox."""
from __future__ import annotations

import math
import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.model import LayoutConfig

src = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
specs = load_specs(src)


def rect_long_angle(rect) -> float:
    coords = list(rect.exterior.coords)
    edges = []
    for i in range(len(coords) - 1):
        dx = coords[i + 1][0] - coords[i][0]
        dy = coords[i + 1][1] - coords[i][1]
        edges.append((math.hypot(dx, dy), dx, dy))
    length, dx, dy = max(edges)
    angle = math.degrees(math.atan2(dy, dx))
    # Normalize to [-45, 45] relative to an axis-aligned orientation.
    while angle <= -45.0:
        angle += 90.0
    while angle > 45.0:
        angle -= 90.0
    return angle


rows = []
for s in specs:
    shape = s.geometry.material_shape
    rect = shape.minimum_rotated_rectangle
    if rect.geom_type != "Polygon":
        continue
    obb_area = rect.area
    aabb_area = s.geometry.width * s.geometry.height
    angle = rect_long_angle(rect)
    ratio = aabb_area / obb_area if obb_area > 0 else 1.0
    if abs(angle) >= 0.2 and ratio >= 1.005:
        rows.append((ratio, abs(angle), angle, s, obb_area, aabb_area))

rows.sort(reverse=True, key=lambda r: r[0])
print(f"{'ratio':>6} {'angle':>7} {'group':<16} {'qty':>4} {'AABB mm':>20} {'OBB mm':>20}  file")
for ratio, absang, angle, s, obb_area, aabb_area in rows:
    rb = rect.bounds
    # dimensions of the rotated rectangle
    coords = list(rect.exterior.coords)
    lens = sorted({round(math.hypot(coords[i+1][0]-coords[i][0], coords[i+1][1]-coords[i][1]), 1) for i in range(len(coords)-1)})
    dims = f"{lens[0]:.1f} x {lens[-1]:.1f}"
    print(f"{ratio:6.3f} {angle:7.2f} {s.group_key[0]+' '+format(s.group_key[1],'g')+'mm':<16} {s.quantity:>4} "
          f"{s.geometry.width:7.1f} x {s.geometry.height:<7.1f} {dims:>20}  {s.source.name}")
