"""Measure clean full-width / full-length end remnants in an output package."""
from __future__ import annotations

import csv
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(
    r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-174742"
)
STOCK_W, STOCK_H, EDGE = 1500.0, 3000.0, 10.0
rows = list(csv.DictReader((out / "packing_report.csv").open(encoding="utf-8-sig")))
sheets = defaultdict(list)
for row in rows:
    sheets[(row["Group"], int(row["Sheet"]))].append(row)
print("group sheet pieces util   top_end bottom_end left_end right_end  (clean strip depth after 10 mm cut allowance)")
for (group, sheet), rs in sorted(sheets.items()):
    tops = [float(r["Y_mm"]) + float(r["Height_mm"]) for r in rs]
    bots = [float(r["Y_mm"]) for r in rs]
    lefts = [float(r["X_mm"]) for r in rs]
    rights = [float(r["X_mm"]) + float(r["Width_mm"]) for r in rs]
    top = STOCK_H - max(tops) - EDGE
    bottom = min(bots) - EDGE
    left = min(lefts) - EDGE
    right = STOCK_W - max(rights) - EDGE
    util = sum(float(r["Net_Area_mm2"]) for r in rs) / (STOCK_W * STOCK_H) * 100
    print(f"{group:14} {sheet:2d} {len(rs):4d} {util:5.1f}% {top:8.1f} {bottom:9.1f} {left:8.1f} {right:9.1f}")
