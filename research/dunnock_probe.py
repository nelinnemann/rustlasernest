"""Benchmark Dunnock (C++/Python wheel) on one real LaserNest group.

Research oracle only.  Uses the Python reference extraction, canonicalises the
Steel label to S235JR and lets Dunnock straighten skewed input.  Does not touch
the Rust product or its output.
"""
from __future__ import annotations

import math
import sys
import time
from collections import defaultdict
from pathlib import Path

import dunnock

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs

SRC = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")


def points(ring):
    pts = [(float(x), float(y)) for x, y in ring.coords]
    if len(pts) > 1 and pts[0] == pts[-1]:
        pts.pop()
    return tuple((x, y) for x, y in pts)


def main():
    thickness = float(sys.argv[1]) if len(sys.argv) > 1 else 4.0
    preset = sys.argv[2] if len(sys.argv) > 2 else "fast"
    rotations = tuple(int(v) for v in sys.argv[3].split(",")) if len(sys.argv) > 3 else (0, 90, 180, 270)
    seed = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    specs = load_specs(SRC)
    group = []
    for s in specs:
        material = "S235JR" if s.material.lower() == "steel" else s.material
        if abs(s.thickness_mm - thickness) < 1e-9 and material == "S235JR":
            group.append(s)
    print(f"group S235JR {thickness:g}mm specs={len(group)} pieces={sum(s.quantity for s in group)} preset={preset} rotations={rotations} seed={seed}", flush=True)

    parts = []
    for s in group:
        g = s.geometry.material_shape
        holes = tuple(points(h) for h in g.interiors if len(h.coords) >= 4)
        parts.append(
            dunnock.Part(
                f"{s.source.name}",
                points(g.exterior),
                quantity=s.quantity,
                holes=holes,
            )
        )
    sheet = dunnock.Sheet(3000.0, 1500.0, id="stock")
    t = time.time()
    result = dunnock.nest(
        parts,
        sheet,
        spacing_mm=thickness,
        edge_mm=10.0,
        rotations=rotations,
        preset=preset,
        seed=seed,
        straighten=True,
    )
    wall = time.time() - t
    plan = result.highest_utilisation
    used_area = sum(p.part.quantity if hasattr(p, "part") else 0 for p in [])
    print(f"result: {len(plan.sheets)} sheets, utilisation={plan.utilisation*100:.2f}%, wall={wall:.2f}s", flush=True)
    # Inspect what the plan exposes, and check every requested copy is placed.
    try:
        placed = sum(len(layout.placements) for layout in plan.sheets)
        print(f"placements={placed} demands={sum(s.quantity for s in group)}")
    except Exception as exc:  # pragma: no cover - diagnostic only
        print("placements unavailable:", exc)
    for layout in plan.sheets[:3]:
        print(f"  sheet: {len(layout.placements)} pieces", end="")
        for attr in ("utilization", "utilisation", "waste_mm2", "used_area_mm2"):
            if hasattr(layout, attr):
                print(f" {attr}={getattr(layout, attr)}", end="")
        print()
    if plan.sheets:
        layout = plan.sheets[0]
        if layout.placements:
            p = layout.placements[0]
            print("first placement fields:", [a for a in dir(p) if not a.startswith("_")])
            print("first placement:", p)
    print("sheets detail:")
    for i, layout in enumerate(plan.sheets, 1):
        print(f"  {i:2d}: {len(layout.placements):3d} pieces")


if __name__ == "__main__":
    main()
