"""Summarize each material/thickness group and its geometric lower bounds."""
from __future__ import annotations

import math
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs

src = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
specs = load_specs(src)
groups = defaultdict(list)
for s in specs:
    material = "S235JR" if s.material.lower() == "steel" else s.material
    groups[(material, s.thickness_mm)].append(s)

usable_w, usable_l = 1480.0, 2980.0
for (material, thickness), group in sorted(groups.items(), key=lambda kv: (kv[0][0], kv[0][1])):
    net = sum(s.geometry.area * s.quantity for s in group)
    env = sum(s.geometry.width * s.geometry.height * s.quantity for s in group)
    area_lb = math.ceil(net / (usable_w * usable_l))
    env_lb = math.ceil(env / (usable_w * usable_l))
    long_parts = []
    big_hole_parts = []
    for s in group:
        w, h = s.geometry.width, s.geometry.height
        long = max(w, h) > usable_w + 0.5
        if long:
            long_parts.append((s, w, h))
        g = s.geometry.material_shape
        for hole in g.interiors:
            hw = hole.bounds[2] - hole.bounds[0]
            hh = hole.bounds[3] - hole.bounds[1]
            if max(hw, hh) > 80:
                big_hole_parts.append((s, hw, hh, s.quantity))
                break
    print("=" * 100)
    print(f"{material} {thickness:g} mm: specs={len(group)} pieces={sum(s.quantity for s in group)} net={net/1e6:.2f} m2 areaLB={area_lb} envelopeLB={env_lb}")
    print(f"  long parts (max dim > {usable_w:g}): {len(long_parts)} specs, {sum(s.quantity for s,_,_ in long_parts)} pieces")
    for s, w, h in sorted(long_parts, key=lambda r: -max(r[1], r[2]))[:12]:
        print(f"    {s.quantity:>3} x {w:7.1f} x {h:7.1f}  {s.source.name[:62]}")
    print(f"  parts with holes >80mm: {len(big_hole_parts)} specs, {sum(q for *_, q in big_hole_parts)} pieces")
    for s, hw, hh, q in sorted(big_hole_parts, key=lambda r: -max(r[1], r[2]))[:8]:
        print(f"    {q:>3} x hole {hw:7.1f} x {hh:7.1f}  {s.source.name[:62]}")
