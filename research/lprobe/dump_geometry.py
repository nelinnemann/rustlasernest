"""Dump the 8 mm S235JR part outlines from the Python reference to JSON.

The probe crate (research/lprobe) must not depend on the evolving Rust
LaserNest APIs, so geometry comes from the reference implementation:

    python research/lprobe/dump_geometry.py

Writes research/lprobe/parts_8mm.json with the same fields the current
src/nestbolt.rs adapter feeds NestBolt: one outer ring (CCW) and zero or more
hole rings (CW) per part, in the part's local coordinates (origin at the
outer bounding-box minimum, mm).
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

SOURCE = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
OUT = Path(__file__).resolve().parent / "parts_8mm.json"
sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")

from lasernest.layout import load_specs  # noqa: E402


def ring(points, ccw: bool):
    pts = [[float(x), float(y)] for x, y in points]
    if len(pts) > 1 and pts[0] == pts[-1]:
        pts.pop()
    area2 = 0.0
    for i in range(len(pts)):
        a = pts[i]
        b = pts[(i + 1) % len(pts)]
        area2 += a[0] * b[1] - b[0] * a[1]
    if (area2 > 0.0) != ccw:
        pts[1:] = reversed(pts[1:])
    return pts


specs = load_specs(SOURCE)
parts = []
for s in specs:
    if not (abs(s.thickness_mm - 8.0) < 1e-9 and s.material == "S235JR"):
        continue
    shape = s.geometry.material_shape
    outer = ring(shape.exterior.coords, True)
    holes = []
    if not s.geometry.has_nested_islands:
        for interior in shape.interiors:
            h = ring(interior.coords, False)
            if len(h) >= 3:
                holes.append(h)
    parts.append(
        {
            "id": f"spec-{len(parts)}",
            "item": s.item,
            "dxf": s.source.name,
            "quantity": int(s.quantity),
            "width": float(s.geometry.width),
            "height": float(s.geometry.height),
            "net_area_mm2": float(s.geometry.net_area),
            "has_nested_islands": bool(s.geometry.has_nested_islands),
            "outer": outer,
            "holes": holes,
        }
    )

OUT.write_text(json.dumps({"source": str(SOURCE), "parts": parts}, indent=1), encoding="utf-8")
print(f"wrote {OUT} with {len(parts)} parts, {sum(p['quantity'] for p in parts)} pieces")
for p in parts:
    print(f"  {p['item']} qty={p['quantity']} {p['width']:.1f}x{p['height']:.1f} "
          f"outer={len(p['outer'])} holes={len(p['holes'])} area={p['net_area_mm2']:.1f}")
