"""Build best-per-group tables from results/summary.json."""
from __future__ import annotations

import json
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
REFERENCE = {
    "1mm_DX51D+Z275": (1, "envelope/Deepnest run (DX51D1mm)"),
    "1mm_S235JR": (11, "reference run"),
    "1.5mm_S235JR": (3, "reference run (envelope)"),
    "2mm_S235JR": (3, "reference run"),
    "3mm_S235JR": (5, "reference run (envelope)"),
    "4mm_S235JR": (28, "envelope+hole nesting"),
    "4mm_Steel": (1, "reference run (Steel4mm)"),
    "6mm_S235JR": (1, "reference run"),
    "8mm_S235JR": (5, "Deepnest"),
    "10mm_S235JR": (1, "reference run"),
    "12mm_S235JR": (1, "reference run"),
}
GROUP_ORDER = list(REFERENCE.keys())


def main() -> int:
    summary = json.loads((RESULTS / "summary.json").read_text(encoding="utf-8"))
    runs = summary["runs"]
    by_group = defaultdict(list)
    for r in runs:
        if r.get("ok") and r.get("check_ran") and r.get("check_violations") == 0 \
                and r.get("placed") == r.get("requested"):
            by_group[r["group"]].append(r)

    best = {}
    for group in GROUP_ORDER:
        cand = by_group.get(group, [])
        if not cand:
            best[group] = None
            continue
        # Lowest sheets; then highest utilization; then prefer the plain input
        # order and BLF (cheapest to explain), then lowest wall time.
        cand.sort(key=lambda r: (
            r["sheets"],
            -(r.get("utilization") or 0.0),
            0 if r.get("sort_mode") in (None, "none") else 1,
            0 if r.get("strategy") == "blf" else 1,
            r.get("wall_ms") or 0,
            r["run_id"],
        ))
        b = cand[0]
        best[group] = b

    total_best = sum(b["sheets"] for b in best.values() if b)
    total_ref = sum(v[0] for v in REFERENCE.values())
    out = {"reference_total": total_ref, "best_total": total_best, "groups": {}}
    lines = []
    lines.append("| Group | Pieces | Outlines | Area LB | Reference | Best u-nesting | Strategy / order / pip | Budget -> wall | Util | Verdict |")
    lines.append("|---|---:|---:|---:|---:|---:|---|---|---:|---|")
    for group in GROUP_ORDER:
        b = best[group]
        g = json.loads((HERE / "data" / f"{group}.json").read_text(encoding="utf-8"))
        ref, ref_note = REFERENCE[group]
        area_lb = -(-g["net_area_mm2"] // (1500.0 * 3000.0))
        if b is None:
            lines.append(f"| {group} | {g['piece_count']} | {g['outline_count']} | {int(area_lb)} | {ref} | — | — | — | — | — |")
            continue
        order = "original" if b.get("sort_mode") in (None, "none") else b["sort_mode"]
        pip = "on" if (b.get("pip_effective_outlines") or 0) > 0 else "off"
        verdict = "beats" if b["sheets"] < ref else ("matches" if b["sheets"] == ref else f"behind +{b['sheets'] - ref}")
        b["reference_sheets"] = ref
        b["verdict"] = verdict
        out["groups"][group] = b
        lines.append(
            f"| {group} | {b['requested']} | {g['outline_count']} | {int(area_lb)} | {ref} | **{b['sheets']}** | "
            f"{b['strategy']} / {order} / {pip} | {b['time_ms'] // 1000}s -> {b['wall_ms'] / 1000:.1f}s | "
            f"{b['utilization'] * 100:.1f}% | {verdict} |"
        )
    lines.append("")
    lines.append(f"Total best = **{total_best}** sheets vs reference **{total_ref}** (area lower bound "
                 f"{sum(int(-(-json.loads((HERE / 'data' / f'{g}.json').read_text(encoding='utf-8'))['net_area_mm2'] // 4500000)) for g in GROUP_ORDER)}).")
    (RESULTS / "best_per_group.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    (RESULTS / "best_per_group.json").write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
    print("\n".join(lines))
    print("\nBest runs saved to results/best_per_group.json")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
