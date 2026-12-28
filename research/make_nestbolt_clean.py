"""Write clean one-part DXF files from the Python reference geometry.

Research only: Nestbolt's strict DXF importer rejects several source PDM exports
because of open arc chains on layer 0 that LaserNest polygonises.  These clean
files contain the same outer and hole rings as closed LWPOLYLINEs so the
Nestbolt benchmark measures nesting, not source-file repair.
"""
from __future__ import annotations

import math
import sys
from pathlib import Path

import ezdxf
from ezdxf import units
from shapely import affinity

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs

SRC = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
OUT = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\nestbolt-clean-4mm")


def normalize_source_orientation(shape):
    rect = shape.minimum_rotated_rectangle
    coords = list(rect.exterior.coords)
    edges = []
    for i in range(len(coords) - 1):
        dx = coords[i + 1][0] - coords[i][0]
        dy = coords[i + 1][1] - coords[i][1]
        edges.append((math.hypot(dx, dy), dx, dy))
    length, dx, dy = max(edges)
    angle = math.degrees(math.atan2(dy, dx))
    while angle <= -45.0:
        angle += 90.0
    while angle > 45.0:
        angle -= 90.0
    if abs(angle) < 0.5:
        return shape, 0.0
    aabb = shape.envelope.area
    obb = rect.area
    if obb <= 0 or aabb / obb < 1.01:
        return shape, 0.0
    rotated = affinity.rotate(shape, -angle, origin=(0.0, 0.0))
    minx, miny, _, _ = rotated.bounds
    rotated = affinity.translate(rotated, -minx, -miny)
    return rotated, angle


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    specs = load_specs(SRC)
    n = 0
    for s in specs:
        material = "S235JR" if s.material.lower() == "steel" else s.material
        if abs(s.thickness_mm - 4.0) > 1e-9 or material != "S235JR":
            continue
        shape = s.geometry.material_shape
        shape, angle = normalize_source_orientation(shape)
        doc = ezdxf.new("R2010")
        doc.units = units.MM
        msp = doc.modelspace()
        rings = [shape.exterior] + list(shape.interiors)
        for ring in rings:
            pts = [(x, y) for x, y in ring.coords]
            if len(pts) > 1 and pts[0] == pts[-1]:
                pts.pop()
            msp.add_lwpolyline(pts, close=True, dxfattribs={"layer": "0"})
        doc.saveas(OUT / s.source.name)
        n += 1
        if abs(angle) > 0.5:
            print(f"straightened {s.source.name} by {angle:.2f} deg -> {shape.bounds}")
    print(f"wrote {n} clean DXF files to {OUT}")


if __name__ == "__main__":
    main()
