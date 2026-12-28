"""Prototype the long-L-profile comb layout for the 8 mm group and validate it."""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.geometry import transform_shape

STOCK_W, STOCK_H, EDGE, GAP = 1500.0, 3000.0, 10.0, 8.0
USABLE_W, USABLE_H = STOCK_W - 2 * EDGE, STOCK_H - 2 * EDGE
LENGTH = 2068.0

specs = load_specs(Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
specs = [s for s in specs if abs(s.thickness_mm - 8.0) < 1e-9 and s.material == "S235JR"]
by_item = {s.source.name[:5]: s for s in specs}

# preferred orientation per family: (rotation, bbox width, descriptor offset observed)
# A=10284: rot90, leg left, foot top-right; raw origin offset (h_orig, 0)
# B=10285: rot90, leg left, foot bottom-right; raw origin offset (h_orig, 0)
# C=10286 / D=10287: rot270, leg left, foot bottom-right; raw origin offset (0, w_orig)
CFG = {
    "10284": (90.0, 289.0, 2068.0, 30.5),
    "10285": (90.0, 290.0, 2068.0, 30.5),
    "10286": (270.0, 189.0, 2068.0, 31.0),
    "10287": (270.0, 189.0, 2068.0, 31.0),
}


def check_shape(s):
    g = s.geometry.material_shape
    for rot in (0.0, 90.0, 180.0, 270.0):
        p = transform_shape(g, 0.0, 0.0, rot)
        x0, y0, x1, y1 = p.bounds
        print(s.source.name[:5], "rot", rot, "bbox", round(x1 - x0, 2), "x", round(y1 - y0, 2), "min", (round(x0, 2), round(y0, 2)))


placements = []  # (sheet, spec, copy, x, y, rot, bbox, poly)


def add(spec, copy, sheet, bx, by, rot, width):
    g = spec.geometry.material_shape
    p0 = transform_shape(g, 0.0, 0.0, rot)
    dx0, dy0, dx1, dy1 = p0.bounds
    ox = bx - dx0
    oy = by - dy0
    poly = transform_shape(g, ox + EDGE, oy + EDGE, rot)
    x0, y0, x1, y1 = poly.bounds
    placements.append((sheet, spec, copy, ox + EDGE, oy + EDGE, rot, (x0, y0, x1, y1), poly))


# --- Sheet 0: A16 descending + ascending block (B8, C3) ---
sheet = 0
pitch = 39.0
step_a = 39.0
step_b = 39.0
slack = USABLE_H - LENGTH
a = by_item["10284"]
for i in range(16):
    bx = i * pitch
    by = slack - i * step_b
    add(a, i, sheet, bx, by, 90.0, 289.0)
asc_x = 874.0 + GAP
col = 0
for k in range(8):  # B8
    add(by_item["10285"], k, sheet, asc_x + col * pitch, col * step_a, 90.0, 290.0)
    col += 1
for k in range(3):  # C3
    add(by_item["10286"], k, sheet, asc_x + col * pitch, col * step_a, 270.0, 189.0)
    col += 1
# --- Sheet 1: ascending block (B8, C5, D8) ---
sheet = 1
col = 0
for k in range(8, 16):  # remaining B8
    add(by_item["10285"], k, sheet, col * pitch, col * step_a, 90.0, 290.0)
    col += 1
for k in range(3, 8):  # remaining C5
    add(by_item["10286"], k, sheet, col * pitch, col * step_a, 270.0, 189.0)
    col += 1
for k in range(8):  # D8
    add(by_item["10287"], k, sheet, col * pitch, col * step_a, 270.0, 189.0)
    col += 1

# Basic geometric validation of the long parts.
min_gap = float("inf")
min_edge = float("inf")
for si in range(2):
    ps = [p for p in placements if p[0] == si]
    print(f"sheet {si}: {len(ps)} long parts")
    for item in ps:
        x0, y0, x1, y1 = item[6]
        min_edge = min(min_edge, x0, y0, STOCK_W - x1, STOCK_H - y1)
        assert x0 >= EDGE - 1e-6 and y0 >= EDGE - 1e-6 and x1 <= STOCK_W - EDGE + 1e-6 and y1 <= STOCK_H - EDGE + 1e-6, item[:6]
    for i in range(len(ps)):
        for j in range(i + 1, len(ps)):
            d = ps[i][7].distance(ps[j][7])
            min_gap = min(min_gap, d)
            if d < GAP - 1e-6:
                print("COLLISION", ps[i][1].source.name[:5], ps[i][2], ps[j][1].source.name[:5], ps[j][2], "d", d)
    print("  x extent", round(min(p[6][0] for p in ps), 2), round(max(p[6][2] for p in ps), 2), "y", round(min(p[6][1] for p in ps), 2), round(max(p[6][3] for p in ps), 2))
print("min long-part gap", min_gap, "min edge", min_edge, "placements", len(placements))
for item in placements[:3]:
    print("sample", item[0], item[1].source.name[:5], item[2], "origin", round(item[3], 2), round(item[4], 2), "rot", item[5], "bbox", tuple(round(v, 2) for v in item[6]))
