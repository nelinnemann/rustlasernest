"""Merge the comb reference L placements with the small-part placements that
NestBolt found in the residual space (defects run), producing one layout JSON
for rendering and verification.

Usage: python research/lprobe/merge_layouts.py
"""
from __future__ import annotations

import json
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent / "lprobe_out"

comb = json.loads((OUT / "comb_proto_reference.json").read_text(encoding="utf-8"))
smalls = json.loads((OUT / "defects_comb_smalls.json").read_text(encoding="utf-8"))
py_parts = {p["item"]: p for p in json.loads((HERE / "parts_8mm_python.json").read_text(encoding="utf-8"))["parts"]}
rust_parts = {p["item"]: p for p in json.loads((HERE / "parts_8mm_rust.json").read_text(encoding="utf-8"))["parts"]}

placements = []
for p in comb["placements"]:
    q = dict(p)
    q["source"] = "comb"
    placements.append(q)
for p in smalls["placements"]:
    q = dict(p)
    q["source"] = "nestbolt_defects"
    placements.append(q)

W, H = comb["stock_mm"]
sheets = []
for si in range(2):
    ps = [p for p in placements if p["sheet_index"] == si]
    area = sum((py_parts if p["item"] in ("10284", "10285", "10286", "10287") else rust_parts)[p["item"]]["net_area_mm2"] for p in ps)
    l = sum(1 for p in ps if p["item"] in ("10284", "10285", "10286", "10287"))
    sheets.append(
        {
            "id": f"sheet-{si}",
            "stock_id": "stock",
            "sheet_index": si,
            "pieces": len(ps),
            "l_pieces": l,
            "small_pieces": len(ps) - l,
            "utilization_pct": area / (W * H) * 100.0,
            "mirrored_pieces": sum(1 for p in ps if p["mirrored"]),
            "net_area_mm2": area,
        }
    )

combined = {
    "tag": "comb_with_smalls",
    "config": {
        "parts_file": str(HERE / "parts_8mm_python.json"),
        "mirror": True,
        "seed": 0,
        "rotations_deg": [0, 90, 180, 270],
        "seconds": 45,
        "quick_start": False,
        "warm_fraction": 0.1,
        "compress_fraction": 0.25,
        "window": 0,
        "margin_mm": 10.0,
        "gap_mm": 8.0,
        "note": "comb L placements from research/comb_proto.py + 44 small parts found by NestBolt in defects job",
    },
    "stock_mm": [W, H],
    "sheets": sheets,
    "placements": placements,
}
out = OUT / "comb_with_smalls.json"
out.write_text(json.dumps(combined, indent=1), encoding="utf-8")
print(f"wrote {out}: {len(placements)} placements on {len(sheets)} sheets")
for s in sheets:
    print(f"  sheet {s['sheet_index'] + 1}: {s['pieces']} pcs ({s['l_pieces']} L, {s['small_pieces']} small), "
          f"{s['utilization_pct']:.1f}% util")
