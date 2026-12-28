"""Generate the markdown tables used in REPORT.md from results/summary.json."""
from __future__ import annotations

import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
summary = json.loads((RESULTS / "summary.json").read_text(encoding="utf-8"))
runs = {r["run_id"]: r for r in summary["runs"]}
idx = json.loads((HERE / "data" / "groups_index.json").read_text(encoding="utf-8"))
groups = {g["group"]: g for g in idx["groups"]}

out = []


def find(prefix: str) -> dict:
    if prefix in runs:
        return runs[prefix]
    hits = [r for rid, r in runs.items() if rid.startswith(prefix)]
    assert len(hits) == 1, (prefix, [h["run_id"] for h in hits])
    return hits[0]


def fmt_row(r: dict) -> str:
    return (f"| {r['strategy']} | {r['sort_mode'] or 'original'} | "
            f"{'on' if (r.get('pip_effective_outlines') or 0) else 'off'} | "
            f"{r['time_ms'] // 1000}s | {r['wall_ms'] / 1000:.2f}s | {r['sheets']} | "
            f"{r['placed']}/{r['requested']} | {r['utilization'] * 100:.1f}% | "
            f"{r.get('stop_reason', '')} | {r.get('check_violations', '')} |")


# --- dataset -------------------------------------------------------------
out.append("## Group export statistics\n")
out.append("| Group | Outlines | Pieces | Net area m² | Envelope area m² | Holes | Max vertices one part | Fit-capable pip outlines | Area lower bound |")
out.append("|---|---:|---:|---:|---:|---:|---:|---:|---:|")
for g in sorted(idx["groups"], key=lambda x: (x["thickness_mm"], x["material"].lower())):
    out.append(f"| {g['group']} | {g['outline_count']} | {g['piece_count']} | {g['net_area_mm2']/1e6:.3f} | "
               f"{g['envelope_area_mm2']/1e6:.3f} | {g['holes_total']} | {g['max_vertices_one_part']} | "
               f"{g['part_in_part_outlines']} | {g['area_lower_bound_sheets']} |")
out.append(f"\nTotal: {sum(g['outline_count'] for g in groups.values())} outlines, "
           f"{sum(g['piece_count'] for g in groups.values())} pieces, "
           f"{sum(g['net_area_mm2'] for g in groups.values())/1e6:.3f} m² net, "
           f"{sum(g['area_lower_bound_sheets'] for g in groups.values())} sheets area lower bound.\n")

# --- 8mm matrix ----------------------------------------------------------
out.append("## 8mm strategy matrix (original order, seed 1, 8 threads)\n")
out.append("| Strategy | 5 s sheets | 5 s util | 5 s wall | 5 s stop | 15 s sheets | 15 s util | 15 s wall | 15 s stop |")
out.append("|---|---:|---:|---:|---|---:|---:|---:|---|")
for strat in ["blf", "nfp", "ga", "brkga", "sa", "gdrr", "alns"]:
    seed = "" if strat in ("blf", "nfp") else "__seed-1"
    r5 = find(f"8mm_S235JR__{strat}__5000ms__pip-auto{seed}__t8.json")
    r15 = find(f"8mm_S235JR__{strat}__15000ms__pip-auto{seed}__t8.json")
    out.append(f"| {strat} | {r5['sheets']} | {r5['utilization']*100:.1f}% | {r5['wall_ms']/1000:.2f}s | {r5['stop_reason']} | "
               f"{r15['sheets']} | {r15['utilization']*100:.1f}% | {r15['wall_ms']/1000:.2f}s | {r15['stop_reason']} |")
r4 = find("8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json")
out.append(f"| **nfp + area-desc** | **{r4['sheets']}** | **{r4['utilization']*100:.1f}%** | **{r4['wall_ms']/1000:.2f}s** | {r4['stop_reason']} | — | — | — | — |")
out.append("\nAll 8mm runs placed 92/92 pieces with 0 checker violations.\n")

# --- 4mm part-in-hole / ordering ----------------------------------------
out.append("## 4mm part-in-hole and ordering experiments\n")
out.append("| Strategy | Order | Pip | Budget | Wall | Sheets | Util | Nested guests | Min cutout clearance | Check |")
out.append("|---|---|---|---|---:|---:|---:|---:|---:|---|")
rows = [
    ("blf", "original", "off", "blf__15000ms__pip-auto__t8.json"),
    ("blf", "area-desc", "off", "blf__15000ms__pip-auto__t8__sort-area-desc.json"),
    ("nfp", "original", "off", "nfp__15000ms__pip-off__t8.json"),
    ("nfp", "original", "on", "nfp__15000ms__pip-on__t8.json"),
    ("nfp", "area-desc", "off", "nfp__15000ms__pip-off__t8__sort-area-desc.json"),
    ("nfp", "area-desc", "on", "nfp__15000ms__pip-on__t8__sort-area-desc.json"),
    ("ga", "area-desc", "on", "ga__30000ms__pip-on__seed-1__t8__sort-area-desc.json"),
    ("alns", "area-desc", "on", "alns__30000ms__pip-on__seed-1__t8__sort-area-desc.json"),
    ("alns", "original", "on", "alns__60000ms__pip-on__seed-1__t8.json"),
    ("alns", "area-desc", "on", "alns__120000ms__pip-on__seed-1__t8__sort-area-desc.json"),
]
for strat, order, pip, suffix in rows:
    r = find("4mm_S235JR__" + suffix)
    stem = r["run_id"][:-5]
    a_path = RESULTS / f"analysis_4mm_S235JR__{stem}.json"
    nested = "-"
    clr = "-"
    if a_path.exists():
        a = json.loads(a_path.read_text(encoding="utf-8"))
        nested = str(a["nested_guest_count"])
        clr = "-" if a["nested_min_clearance_mm"] is None else f"{a['nested_min_clearance_mm']:.3f} mm"
    out.append(f"| {strat} | {order} | {pip} | {r['time_ms']//1000}s | {r['wall_ms']/1000:.2f}s | {r['sheets']} | "
               f"{r['utilization']*100:.1f}% | {nested} | {clr} | {r['check_violations']} |")
out.append("\nAll 4mm runs placed 417/417 pieces. `blf` cannot enable pip; `nfp`/`ga`/`alns` used the 6 fit-capable "
           "host outlines; nested counts come from the Shapely post-analysis (`results/analysis_4mm_S235JR__*.json`).\n")

# --- time limit adherence ------------------------------------------------
out.append("## Time-limit adherence (selected runs)\n")
out.append("| Group | Strategy | Order | Pip | Requested | Wall | Ratio | Sheets | Stop reason |")
out.append("|---|---|---|---|---:|---:|---:|---:|---|")
selected = [
    ("8mm_S235JR__nfp__15000ms__pip-auto__t8__sort-area-desc.json", "8mm", "nfp", "area-desc", "off"),
    ("8mm_S235JR__nfp__5000ms__pip-auto__t8.json", "8mm", "nfp", "original", "off"),
    ("1mm_S235JR__nfp__15000ms__pip-auto__t8.json", "1mm", "nfp", "original", "off"),
    ("2mm_S235JR__nfp__15000ms__pip-auto__t8__sort-area-desc.json", "2mm", "nfp", "area-desc", "off"),
    ("1.5mm_S235JR__nfp__15000ms__pip-auto__t8.json", "1.5mm", "nfp", "original", "off"),
    ("3mm_S235JR__nfp__15000ms__pip-auto__t8.json", "3mm", "nfp", "original", "off"),
    ("4mm_S235JR__nfp__15000ms__pip-on__t8.json", "4mm", "nfp", "original", "on"),
    ("4mm_S235JR__nfp__15000ms__pip-on__t8__sort-area-desc.json", "4mm", "nfp", "area-desc", "on"),
    ("3mm_S235JR__ga__15000ms__pip-auto__seed-1__t8.json", "3mm", "ga", "original", "off"),
    ("3mm_S235JR__alns__15000ms__pip-auto__seed-1__t8.json", "3mm", "alns", "original", "off"),
    ("1.5mm_S235JR__ga__15000ms__pip-auto__seed-1__t8.json", "1.5mm", "ga", "original", "off"),
    ("1.5mm_S235JR__ga__60000ms__pip-auto__seed-1__t8.json", "1.5mm", "ga", "original", "off"),
    ("3mm_S235JR__alns__60000ms__pip-auto__seed-1__t8.json", "3mm", "alns", "original", "off"),
    ("4mm_S235JR__alns__30000ms__pip-on__seed-1__t8__sort-area-desc.json", "4mm", "alns", "area-desc", "on"),
    ("4mm_S235JR__alns__60000ms__pip-on__seed-1__t8.json", "4mm", "alns", "original", "on"),
]
for rid, g, strat, order, pip in selected:
    r = runs[rid]
    out.append(f"| {g} | {strat} | {order} | {pip} | {r['time_ms']/1000:.0f}s | {r['wall_ms']/1000:.2f}s | "
               f"{r['wall_ms']/r['time_ms']:.2f}x | {r['sheets']} | {r['stop_reason']} |")
# aggregate max ratio for NFP and stochastic
nfp = [r for r in runs.values() if r["strategy"] == "nfp"]
sto = [r for r in runs.values() if r["strategy"] in ("ga", "brkga", "sa", "gdrr", "alns")]
max_nfp = max(nfp, key=lambda r: r["wall_ms"] / r["time_ms"])
max_sto = max(sto, key=lambda r: r["wall_ms"] / r["time_ms"])
out.append(f"\nWorst NFP overshoot: {max_nfp['group']} {max_nfp['time_ms']//1000}s -> {max_nfp['wall_ms']/1000:.2f}s "
           f"({max_nfp['wall_ms']/max_nfp['time_ms']:.2f}x). Worst search overshoot: {max_sto['group']} "
           f"{max_sto['strategy']} {max_sto['time_ms']//1000}s -> {max_sto['wall_ms']/1000:.2f}s "
           f"({max_sto['wall_ms']/max_sto['time_ms']:.2f}x).\n")

(RESULTS / "tables.md").write_text("\n".join(out) + "\n", encoding="utf-8")
print("\n".join(out))
