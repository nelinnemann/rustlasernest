"""Re-run the prototype's envelope engine (read-only) to confirm reference sheet counts."""
from __future__ import annotations

import json
import time
from collections import defaultdict
from pathlib import Path

from lasernest.envelope_engine import run_envelope
from lasernest.layout import load_specs
from lasernest.model import LayoutConfig, group_label

DATASET = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
specs = load_specs(DATASET)
groups: dict[tuple[str, float], list] = defaultdict(list)
for spec in specs:
    groups[spec.group_key].append(spec)

cfg = LayoutConfig()  # 1500x3000, margin 10, spacing 1.0 x thickness, hole nesting on
out = []
for (material, thickness), gspecs in sorted(groups.items(), key=lambda kv: (kv[0][1], kv[0][0].lower())):
    label = group_label(material, thickness)
    t0 = time.perf_counter()
    res = run_envelope(gspecs, cfg, thickness)
    elapsed = time.perf_counter() - t0
    meta = res.metadata or {}
    row = {
        "group": label,
        "sheet_count": res.sheet_count,
        "pieces": sum(s.quantity for s in gspecs),
        "engine": res.engine,
        "elapsed_s": round(elapsed, 3),
        "prenest_nested": meta.get("prenest_nested"),
        "prenest_top_units": meta.get("prenest_top_units"),
        "initial_sheets": meta.get("initial_sheets"),
        "pair_merges": meta.get("pair_merges"),
        "triple_to_two_merges": meta.get("triple_to_two_merges"),
    }
    out.append(row)
    print(json.dumps(row, ensure_ascii=False))
Path(__file__).resolve().parent.joinpath("results", "envelope_reference_check.json").write_text(
    json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
print(f"total sheets = {sum(r['sheet_count'] for r in out)}")
