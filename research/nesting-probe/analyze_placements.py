"""Post-analyse a nest-probe run with Shapely.

Checks, independently of u-nesting's own checker:
  * which placed parts sit inside a hole of another placed part (part-in-part),
  * the clearance from such a guest to the host cutout edge, and from the guest
    to the host's material (should be >= spacing, not necessarily margin),
  * the minimum piece-to-stock-edge clearance (should be >= margin),
  * per-sheet placement counts and nested counts.

Usage:
    python analyze_placements.py --group 4mm_S235JR \
        --run results/4mm_S235JR__nfp__15000ms__pip-on__t8.json
"""
from __future__ import annotations

import argparse
import json
import math
from collections import Counter, defaultdict
from pathlib import Path

from shapely import affinity
from shapely.geometry import LineString, Polygon
from shapely.strtree import STRtree

HERE = Path(__file__).resolve().parent


def material_polygon(part: dict) -> Polygon:
    return Polygon(
        [tuple(p) for p in part["outer"]],
        [[tuple(p) for p in h] for h in part["holes"]],
    )


def fix_polygon(poly: Polygon) -> Polygon:
    if poly.is_valid:
        return poly
    repaired = poly.buffer(0)
    if repaired.geom_type == "MultiPolygon":
        return max(repaired.geoms, key=lambda g: g.area)
    return repaired


def transformed(shape: Polygon, x: float, y: float, rot_deg: float) -> Polygon:
    rotated = affinity.rotate(shape, rot_deg, origin=(0, 0), use_radians=False)
    return affinity.translate(rotated, xoff=x, yoff=y)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--group", required=True)
    ap.add_argument("--run", required=True)
    ap.add_argument("--skip-pair-check", action="store_true")
    args = ap.parse_args()

    gdoc = json.loads((HERE / "data" / f"{args.group}.json").read_text(encoding="utf-8"))
    rdoc = json.loads(Path(args.run).read_text(encoding="utf-8"))
    parts = {p["id"]: p for p in gdoc["parts"]}
    shapes = {pid: fix_polygon(material_polygon(p)) for pid, p in parts.items()}
    hole_rings = {pid: [LineString([tuple(c) for c in h]) for h in p["holes"]] for pid, p in parts.items()}
    stock_w, stock_h = gdoc["stock"]["width"], gdoc["stock"]["height"]
    margin = gdoc["margin_mm"]
    spacing = gdoc["spacing_mm"]

    # Group placements by sheet and build transformed material shapes.
    sheets: dict[int, list[dict]] = defaultdict(list)
    for pl in rdoc["placements"]:
        sheets[pl["boundary_index"]].append(pl)

    nested = []          # (sheet, host_id, host_instance, guest_id, guest_instance, clearance)
    nested_guest_count = 0
    nested_hosts = set()
    per_sheet = {}
    min_edge = math.inf
    edge_violations = []
    pair_violations = []
    pair_min_distance = math.inf
    pair_count = 0

    for sheet, pls in sorted(sheets.items()):
        placed = []
        for pl in pls:
            shape = transformed(shapes[pl["geometry_id"]], pl["x"], pl["y"], pl["rotation_deg"])
            placed.append((pl, shape))
            bx = shape.bounds
            e = min(bx[0], bx[1], stock_w - bx[2], stock_h - bx[3])
            min_edge = min(min_edge, e)
            if e < margin - 1e-6:
                edge_violations.append((sheet, pl["geometry_id"], pl["instance"], e))

        nested_here = 0
        for hi, (host_pl, host_shape) in enumerate(placed):
            host_id = host_pl["geometry_id"]
            if not parts[host_id]["holes"]:
                continue
            for hring, hline in zip(parts[host_id]["holes"], hole_rings[host_id]):
                hole_poly = Polygon([tuple(c) for c in hring])
                if not hole_poly.is_valid:
                    hole_poly = hole_poly.buffer(0)
                hole_line = affinity.translate(
                    affinity.rotate(hline, host_pl["rotation_deg"], origin=(0, 0), use_radians=False),
                    xoff=host_pl["x"], yoff=host_pl["y"],
                )
                # rotate/translate the hole polygon into sheet coordinates
                hole_sheet = affinity.translate(
                    affinity.rotate(hole_poly, host_pl["rotation_deg"], origin=(0, 0), use_radians=False),
                    xoff=host_pl["x"], yoff=host_pl["y"],
                )
                hb = hole_sheet.bounds
                for gi, (guest_pl, guest_shape) in enumerate(placed):
                    if gi == hi:
                        continue
                    gb = guest_shape.bounds
                    if hb[0] - 1e-6 > gb[0] or hb[1] - 1e-6 > gb[1]:
                        continue
                    if hb[2] + 1e-6 < gb[2] or hb[3] + 1e-6 < gb[3]:
                        continue
                    if hole_sheet.covers(guest_shape):
                        clearance = hole_line.distance(guest_shape)
                        nested.append({
                            "sheet": sheet,
                            "host": host_id,
                            "host_instance": host_pl["instance"],
                            "guest": guest_pl["geometry_id"],
                            "guest_instance": guest_pl["instance"],
                            "clearance_mm": round(float(clearance), 6),
                        })
                        nested_here += 1
                        nested_guest_count += 1
                        nested_hosts.add((sheet, host_id, host_pl["instance"]))
                        break

        # Independent pairwise spacing check (bbox pruning, Shapely distance).
        if not args.skip_pair_check:
            bboxes = [s.bounds for _, s in placed]
            for i in range(len(placed)):
                for j in range(i + 1, len(placed)):
                    a, b = bboxes[i], bboxes[j]
                    if a[2] + spacing < b[0] or b[2] + spacing < a[0] or a[3] + spacing < b[1] or b[3] + spacing < a[1]:
                        continue
                    pi, pj = placed[i][1], placed[j][1]
                    pair_count += 1
                    if pi.intersects(pj) and pi.intersection(pj).area > 1e-6:
                        pair_violations.append({"sheet": sheet, "a": placed[i][0]["geometry_id"],
                                                "b": placed[j][0]["geometry_id"], "issue": "overlap"})
                        continue
                    d = pi.distance(pj)
                    pair_min_distance = min(pair_min_distance, d)
                    if d < spacing - 1e-6:
                        pair_violations.append({"sheet": sheet, "a": placed[i][0]["geometry_id"],
                                                "b": placed[j][0]["geometry_id"], "distance": d})

        per_sheet[sheet] = {"pieces": len(placed), "nested_guests": nested_here}

    by_guest = Counter(n["guest"] for n in nested)
    by_host = Counter(n["host"] for n in nested)
    clearances = [n["clearance_mm"] for n in nested]
    pair_sheets = len(sheets)

    out = {
        "group": args.group,
        "run": str(args.run),
        "sheets": rdoc["sheets"],
        "placed": rdoc["placed_pieces"],
        "spacing_mm": spacing,
        "margin_mm": margin,
        "min_edge_clearance_mm": None if min_edge == math.inf else round(min_edge, 6),
        "edge_violations": edge_violations[:20],
        "edge_violation_count": len(edge_violations),
        "nested_guest_count": nested_guest_count,
        "nested_host_count": len(nested_hosts),
        "nested_by_guest": [
            {"guest": g, "count": c, "description": parts[g]["spec"]["description"]}
            for g, c in by_guest.most_common()
        ],
        "nested_by_host": [
            {"host": h, "count": c, "description": parts[h]["spec"]["description"]}
            for h, c in by_host.most_common()
        ],
        "nested_min_clearance_mm": min(clearances) if clearances else None,
        "nested_max_clearance_mm": max(clearances) if clearances else None,
        "nested_below_margin_but_above_spacing": [
            n for n in nested if n["clearance_mm"] < margin - 1e-6 and n["clearance_mm"] >= spacing - 1e-6
        ][:20],
        "nested_sample": nested[:40],
        "pair_check": None if args.skip_pair_check else {
            "pairs_tested": pair_count,
            "min_material_distance_mm": None if pair_min_distance == math.inf else round(pair_min_distance, 6),
            "violations": pair_violations[:20],
            "violation_count": len(pair_violations),
        },
        "per_sheet_nested": per_sheet,
    }
    out_path = HERE / "results" / f"analysis_{args.group}__{Path(args.run).stem}.json"
    out_path.write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
    print(json.dumps({k: v for k, v in out.items() if k not in ("nested_sample", "per_sheet_nested")},
                     ensure_ascii=False, indent=1))
    print(f"\nanalysis written to {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
