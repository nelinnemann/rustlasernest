"""Summarise every lprobe layout JSON into one markdown table + staircase score.

Usage: python research/lprobe/summarize_runs.py [glob-dir]
"""
from __future__ import annotations

import json
import math
import sys
from pathlib import Path

from shapely.geometry import LineString, Polygon

HERE = Path(__file__).resolve().parent
PARTS = {p["item"]: p for p in json.loads((HERE / "parts_8mm_rust.json").read_text(encoding="utf-8"))["parts"]}
L_ITEMS = {"10284", "10285", "10286", "10287"}


def transform(points, p):
    mir, rot = p["mirrored"], p["rotation_radians"]
    c, s = math.cos(rot), math.sin(rot)
    tx, ty = p["x"], p["y"]
    return [(((-x if mir else x) * c - y * s + tx), ((-x if mir else x) * s + y * c + ty)) for x, y in points]


def lane_of(poly, bb, vertical):
    if vertical:
        y = (bb[1] + bb[3]) / 2
        inter = poly.intersection(LineString([(bb[0] - 5, y), (bb[2] + 5, y)]))
    else:
        x = (bb[0] + bb[2]) / 2
        inter = poly.intersection(LineString([(x, bb[1] - 5), (x, bb[3] + 5)]))
    geoms = getattr(inter, "geoms", [inter])
    spans = []
    for g in geoms:
        if g.is_empty:
            continue
        cs = list(g.coords)
        lo, hi = (0, 1) if vertical else (1, 0)
        spans.append((min(c[lo] for c in cs), max(c[lo] for c in cs)))
    # The centreline can pass through the bolt holes in the long arm, splitting
    # it into several spans.  The arm is the union of all of them, not just the
    # widest single span (which would shrink to the web between two holes).
    return (min(s[0] for s in spans), max(s[1] for s in spans)) if spans else None


def staircase_stats(lay):
    out = {}
    per_sheet = []
    for si in range(len(lay["sheets"])):
        rows = []
        for p in lay["placements"]:
            if p["sheet_index"] != si or p["item"] not in L_ITEMS:
                continue
            part = PARTS[p["item"]]
            outer = transform(part["outer"], p)
            poly = Polygon(outer, [transform(h, p) for h in part["holes"]])
            xs = [q[0] for q in outer]
            ys = [q[1] for q in outer]
            bb = (min(xs), min(ys), max(xs), max(ys))
            vertical = (bb[3] - bb[1]) > 1500
            lane = lane_of(poly, bb, vertical)
            if lane is None:
                continue
            rows.append((lane[0], bb[1] if vertical else bb[0], p["item"], p["mirrored"], vertical))
        stair = 0
        longest = 0
        for vertical in (True, False):
            vs = sorted([r for r in rows if r[4] == vertical], key=lambda r: r[0])
            run = 1
            for a, b in zip(vs, vs[1:]):
                pitch = b[0] - a[0]
                shift = b[1] - a[1]
                if 37 <= pitch <= 41 and 25 <= abs(shift) <= 100:
                    stair += 1
                    run += 1
                    longest = max(longest, run)
                else:
                    run = 1
        per_sheet.append({"sheet": si + 1, "l": sum(1 for r in rows if r[4]), "stair_pairs": stair,
                          "longest_staircase": longest})
        out[si] = (stair, longest)
    total_stair = sum(v[0] for v in out.values())
    max_run = max([v[1] for v in out.values()] + [0])
    return total_stair, max_run, per_sheet


def offcut_stats(lay):
    """Largest clean full-width/full-length end strip per sheet, >= 100 mm deep."""
    W, H = lay["stock_mm"]
    margin = lay["config"].get("margin_mm", 10.0)
    best = {"edge": "", "depth": 0.0, "area": 0.0, "span": 0.0}
    per_sheet = []
    for si in range(len(lay["sheets"])):
        xs, ys = [], []
        for p in lay["placements"]:
            if p["sheet_index"] != si:
                continue
            outer = transform(PARTS[p["item"]]["outer"], p)
            xs += [q[0] for q in outer]
            ys += [q[1] for q in outer]
        if not xs:
            continue
        cands = [
            ("top", (H - margin) - max(ys), W),
            ("bottom", min(ys) - margin, W),
            ("left", min(xs) - margin, H),
            ("right", (W - margin) - max(xs), H),
        ]
        b = {"edge": "", "depth": 0.0, "area": 0.0, "span": 0.0}
        for edge, depth, span in cands:
            if depth >= 100.0:
                area = depth * span / 1_000_000.0
                if area > b["area"]:
                    b = {"edge": edge, "depth": round(depth, 1), "area": round(area, 2), "span": span}
        per_sheet.append(b)
        if b["area"] > best["area"]:
            best = b
    return best


def summarize(folder):
    files = sorted(Path(folder).glob("*.json"))
    rows = []
    for f in files:
        try:
            lay = json.loads(f.read_text(encoding="utf-8"))
        except Exception:
            continue
        if "config" not in lay or "sheets" not in lay or "placements" not in lay:
            continue
        if lay.get("tag") == "comb_proto_reference":
            continue
        cfg = lay["config"]
        stair, max_run, per_sheet = staircase_stats(lay)
        off = offcut_stats(lay)
        pieces = [s["pieces"] for s in lay["sheets"]]
        utils = [round(s["utilization_pct"], 1) for s in lay["sheets"]]
        rows.append(
            {
                "file": f.name,
                "tag": lay["tag"],
                "mirror": cfg["mirror"],
                "seed": cfg["seed"],
                "rot": len(cfg["rotations_deg"]),
                "sec": cfg["seconds"],
                "quick": cfg["quick_start"],
                "warm": cfg["warm_fraction"],
                "comp": cfg["compress_fraction"],
                "window": cfg.get("window", 12),
                "sheets": len(pieces),
                "pieces": "+".join(str(p) for p in pieces),
                "util": "+".join(str(u) for u in utils),
                "mirrored": sum(1 for p in lay["placements"] if p["mirrored"]),
                "mirrored_L": sum(1 for p in lay["placements"] if p["mirrored"] and p["item"] in L_ITEMS),
                "stair_pairs": stair,
                "longest_run": max_run,
                "max_l": max((s["l_pieces"] for s in lay["sheets"]), default=0),
                "min_l": min((s["l_pieces"] for s in lay["sheets"]), default=0),
                "offcut_area_m2": off["area"],
                "offcut_edge": off["edge"],
                "offcut_depth_mm": off["depth"],
                "offcut_span": off["span"],
                "items": "/".join(cfg.get("items", [])) or "all",
                "elapsed": round(lay.get("elapsed_seconds", 0.0), 1),
                "valid": lay.get("validation_valid"),
                "parts_file": "python" if "python" in cfg.get("parts_file", "") else "rust",
            }
        )
    return rows


def main():
    folder = sys.argv[1] if len(sys.argv) > 1 else str(HERE.parent / "lprobe_out")
    rows = summarize(folder)
    rows.sort(key=lambda r: (r["mirror"], r["parts_file"], r["tag"]))
    hdr = "| tag | parts | items | mirror | seed | rot | s | quick | warm | comp | win | sheets | pieces/sheet | L/sheet | util%/sheet | mirrored (L) | stair pairs | longest run | best clean offcut | wall s | valid |"
    print(hdr)
    print("|" + "---|" * 21)
    for r in rows:
        print(
            f"| {r['tag']} | {r['parts_file']} | {r['items']} | {r['mirror']} | {r['seed']} | {r['rot']} | {r['sec']:g} | "
            f"{r['quick']} | {r['warm']:g} | {r['comp']:g} | {r['window']} | {r['sheets']} | {r['pieces']} | "
            f"{r['max_l']}/{r['min_l']} | {r['util']} | {r['mirrored']} ({r['mirrored_L']}) | {r['stair_pairs']} | {r['longest_run']} | "
            f"{r['offcut_edge']} {r['offcut_span']:.0f}x{r['offcut_depth_mm']:.1f}mm {r['offcut_area_m2']}m2 | "
            f"{r['elapsed']} | {r['valid']} |"
        )
    out = HERE.parent / "lprobe_out" / "summary.json"
    out.write_text(json.dumps(rows, indent=1), encoding="utf-8")
    print(f"\nwrote {out}")


main()
