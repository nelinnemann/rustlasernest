"""Print the prototype prenest details for the 4mm group (read-only)."""
from __future__ import annotations

from collections import defaultdict
from pathlib import Path

from lasernest.layout import load_specs
from lasernest.model import LayoutConfig
from lasernest.prenest import build_prenest

DATASET = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
specs = load_specs(DATASET)
groups = defaultdict(list)
for s in specs:
    groups[s.group_key].append(s)
cfg = LayoutConfig()
res = build_prenest(groups[("S235JR", 4.0)], 4.0, cfg)
print(f"nested={res.nested_count} top_level={len(res.top_level)} max_depth={res.max_depth}")
for label, count in sorted(res.nested_specs.items(), key=lambda kv: -kv[1]):
    print(f"  {count:3d}  {label}")
