"""Largest empty axis-aligned rectangle and square in a packed sheet (bbox view)."""
from __future__ import annotations

import csv
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(
    r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-180247"
)
STOCK_W, STOCK_H = 1500.0, 3000.0
rows = list(csv.DictReader((out / "packing_report.csv").open(encoding="utf-8-sig")))
sheets = defaultdict(list)
for row in rows:
    if row["In_Hole"] == "yes":
        continue
    sheets[(row["Group"], int(row["Sheet"]))].append(row)


def largest(rects, x0, y0, x1, y1):
    xs = sorted({x0, x1, *(min(max(r[0], x0), x1) for r in rects), *(min(max(r[2], x0), x1) for r in rects)})
    ys = sorted({y0, y1, *(min(max(r[1], y0), y1) for r in rects), *(min(max(r[3], y0), y1) for r in rects)})
    best_area = (0.0, None)
    best_square = (0.0, None)
    for i in range(len(xs) - 1):
        for j in range(i + 1, len(xs)):
            xa, xb = xs[i], xs[j]
            w = xb - xa
            if w <= 0:
                continue
            # y intervals free across the whole x stripe
            free = []
            for k in range(len(ys) - 1):
                ya, yb = ys[k], ys[k + 1]
                hit = any(r[0] < xb - 1e-9 and r[2] > xa + 1e-9 and r[1] < yb - 1e-9 and r[3] > ya + 1e-9 for r in rects)
                if not hit:
                    free.append((ya, yb))
            k = 0
            while k < len(free):
                start = k
                ya = free[k][0]
                yb = free[k][1]
                while k + 1 < len(free) and abs(free[k + 1][0] - yb) < 1e-9:
                    k += 1
                    yb = free[k][1]
                h = yb - ya
                area = w * h
                if area > best_area[0]:
                    best_area = (area, (xa, ya, xb, yb))
                side = min(w, h)
                if side > best_square[0]:
                    best_square = (side, (xa, ya, xa + side, ya + side))
                k += 1
    return best_area, best_square


for key, rs in sorted(sheets.items()):
    boxes = [(float(r["X_mm"]), float(r["Y_mm"]), float(r["X_mm"]) + float(r["Width_mm"]), float(r["Y_mm"]) + float(r["Height_mm"])) for r in rs]
    # strip margins and bbox obstacles to usable area
    boxes = [(max(10.0, b[0]), max(10.0, b[1]), min(1490.0, b[2]), min(2990.0, b[3])) for b in boxes]
    area, sq = largest(boxes, 10.0, 10.0, 1490.0, 2990.0)
    print(f"{key[0]:14} sheet {key[1]:2d}: largest empty rect {area[0]/1e6:.3f} m2 {tuple(round(v,1) for v in area[1])}  square {sq[0]:.1f} mm {tuple(round(v,1) for v in sq[1])}")
