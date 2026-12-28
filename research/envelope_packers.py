"""Measure which rectpack packer/sort combinations the reference envelope engine needs."""
from __future__ import annotations

import math
import sys
import time
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.model import LayoutConfig
from lasernest.prenest import build_prenest
from lasernest import envelope_engine as ee


def main() -> None:
    dataset = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
    config = LayoutConfig()
    specs = load_specs(dataset)
    groups: dict[tuple[str, float], list] = {}
    for s in specs:
        groups.setdefault(s.group_key, []).append(s)
    for key in sorted(groups, key=lambda k: (k[1], k[0])):
        gs = groups[key]
        gap = config.gap_mm(key[1])
        pre = build_prenest(gs, gap, config)
        top = pre.top_level
        usable_w, usable_h = config.usable_width, config.usable_length
        container_w, container_h = usable_w + gap, usable_h + gap
        area_bound = math.ceil(sum((n.spec.geometry.width + gap) * (n.spec.geometry.height + gap) for n in top) / (container_w * container_h))
        nbins = max(4, area_bound * 2 + 4)
        print(f"=== {key} top={len(top)} nested={pre.nested_count} nbins={nbins} ===")
        for p in ee._PACKERS:
            row = []
            for s in ee._SORTS:
                groups_out = ee._try_pack(top, config, gap, p, s, nbins)
                row.append("FAIL" if groups_out is None else str(len(groups_out)))
            print(f"  {p.__name__:20s} " + " ".join(f"{v:>4s}" for v in row))
        print("  sorts: AREA PERI LSIDE")


if __name__ == "__main__":
    t = time.perf_counter()
    main()
    print("elapsed", round(time.perf_counter() - t, 2))
