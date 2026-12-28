"""Export the PDMFABEXPORT DXF folder to per-material-group JSON for the Rust probe.

Uses the LaserNest prototype's extraction (flatten arcs/splines at 0.02 mm chord
error, snap to 0.01 mm, polygonize, local origin at outer bbox min) so polygon
coordinates are exact material rings relative to (0, 0).

Usage (PYTHONPATH points at the LaserNest project root):
    set PYTHONPATH=C:\\Users\\NielsLinnemann\\Documents\\Laser\\LaserNest
    python export_groups.py

Outputs:
    data/<group>.json        one file per material/thickness group
    data/groups_index.json   metadata for all groups
"""
from __future__ import annotations

import json
import math
import sys
import time
from collections import defaultdict
from pathlib import Path

from lasernest.filenames import parse_dxf_filename
from lasernest.layout import load_specs
from lasernest.model import group_label
from lasernest.prenest import build_prenest

DATASET = Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
HERE = Path(__file__).resolve().parent
OUT = HERE / "data"

STOCK_W = 1500.0
STOCK_H = 3000.0
MARGIN = 10.0
SPACING_MULT = 1.0


def cleanup_ring(coords) -> list[list[float]]:
    pts = [[round(float(x), 6), round(float(y), 6)] for x, y in coords]
    if len(pts) > 1 and pts[0] == pts[-1]:
        pts.pop()
    return pts


def area_of_ring(ring) -> float:
    s = 0.0
    for i in range(len(ring)):
        x1, y1 = ring[i]
        x2, y2 = ring[(i + 1) % len(ring)]
        s += x1 * y2 - x2 * y1
    return abs(s) * 0.5


def main() -> int:
    t0 = time.perf_counter()
    specs = load_specs(DATASET)
    OUT.mkdir(exist_ok=True)
    groups: dict[tuple[str, float], list] = defaultdict(list)
    for spec in specs:
        groups[spec.group_key].append(spec)

    index = {"dataset": str(DATASET), "stock": {"width": STOCK_W, "height": STOCK_H},
             "margin_mm": MARGIN, "spacing_multiplier": SPACING_MULT,
             "generated_by": "export_groups.py", "groups": []}

    for (material, thickness), gspecs in sorted(groups.items(), key=lambda kv: (kv[0][1], kv[0][0].lower())):
        label = group_label(material, thickness)
        gspecs = sorted(gspecs, key=lambda s: s.index)
        spacing = thickness * SPACING_MULT
        # A cutout is worth opening for part-in-part only when some other part's
        # bounding box (plus spacing on both sides) could fit in it. Bolt holes
        # never qualify; enabling the flag on them would only add NFP pockets.
        bbox_options = [(s.geometry.width, s.geometry.height, s.quantity, s.source.name) for s in gspecs]
        fit_holes_for: dict[str, list[str]] = {}
        for spec in gspecs:
            if spec.geometry.has_nested_islands:
                continue
            guests: list[str] = []
            for ring in spec.geometry.material_shape.interiors:
                h = cleanup_ring(ring.coords)
                if len(h) < 3:
                    continue
                xs = [p[0] for p in h]
                ys = [p[1] for p in h]
                hw, hh = max(xs) - min(xs), max(ys) - min(ys)
                for gw, gh, gqty, gname in bbox_options:
                    if gqty < 1:
                        continue
                    if gname == spec.source.name and gqty < 2:
                        continue
                    if ((gw + 2 * spacing <= hw + 1e-6 and gh + 2 * spacing <= hh + 1e-6)
                            or (gh + 2 * spacing <= hw + 1e-6 and gw + 2 * spacing <= hh + 1e-6)):
                        if gname not in guests:
                            guests.append(gname)
            if guests:
                fit_holes_for[spec.source.name] = guests
        parts = []
        total_qty = 0
        total_net = 0.0
        total_env = 0.0
        total_verts = 0
        total_holes = 0
        for spec in gspecs:
            geom = spec.geometry
            outer = cleanup_ring(geom.material_shape.exterior.coords)
            holes = []
            for ring in geom.material_shape.interiors:
                h = cleanup_ring(ring.coords)
                if len(h) >= 3 and area_of_ring(h) > 1e-6:
                    holes.append(h)
            # Only fit-capable cutouts get part-in-part; the nested-island plate
            # keeps its cutouts blocked for this probe.
            allow_pip = spec.source.name in fit_holes_for
            total_qty += spec.quantity
            total_net += geom.net_area * spec.quantity
            total_env += geom.envelope_area * spec.quantity
            total_verts += len(outer) + sum(len(h) for h in holes)
            total_holes += len(holes)
            parts.append({
                "id": spec.source.name,
                "spec": {
                    "source": spec.source.name,
                    "item": spec.item,
                    "description": spec.description,
                    "material": spec.material,
                    "thickness_mm": spec.thickness_mm,
                    "quantity": spec.quantity,
                    "label": spec.label,
                    "source_sha256": spec.source_sha256,
                    "index": spec.index,
                },
                "quantity": spec.quantity,
                "thickness_mm": spec.thickness_mm,
                "width": round(geom.width, 6),
                "height": round(geom.height, 6),
                "net_area_mm2": round(float(geom.net_area), 6),
                "envelope_area_mm2": round(float(geom.envelope_area), 6),
                "has_nested_islands": bool(geom.has_nested_islands),
                "allow_part_in_part": allow_pip,
                "outer": outer,
                "holes": holes,
            })

        doc = {
            "group": label,
            "material": material,
            "thickness_mm": thickness,
            "stock": {"width": STOCK_W, "height": STOCK_H},
            "margin_mm": MARGIN,
            "spacing_mm": round(thickness * SPACING_MULT, 6),
            "outline_count": len(parts),
            "piece_count": total_qty,
            "net_area_mm2": round(total_net, 3),
            "envelope_area_mm2": round(total_env, 3),
            "parts": parts,
        }
        path = OUT / f"{label}.json"
        with path.open("w", encoding="utf-8") as fh:
            json.dump(doc, fh, ensure_ascii=False, indent=1)
        island_parts = [p["spec"]["source"] for p in parts if p["has_nested_islands"]]
        pip_parts = [p for p in parts if p["allow_part_in_part"]]
        pip_details = [{"id": p["spec"]["source"], "item": p["spec"]["item"],
                        "description": p["spec"]["description"], "quantity": p["quantity"],
                        "holes": len(p["holes"]),
                        "fit_guest_count": len(fit_holes_for[p["spec"]["source"]]),
                        "fit_guests": fit_holes_for[p["spec"]["source"]][:20]}
                       for p in pip_parts]
        entry = {
            "group": label, "material": material, "thickness_mm": thickness,
            "path": str(path), "outline_count": len(parts), "piece_count": total_qty,
            "net_area_mm2": round(total_net, 3), "envelope_area_mm2": round(total_env, 3),
            "sheet_area_mm2": STOCK_W * STOCK_H,
            "area_lower_bound_sheets": math.ceil(total_net / (STOCK_W * STOCK_H)) if total_net else 0,
            "island_outlines": island_parts,
            "part_in_part_outlines": len(pip_parts),
            "part_in_part_details": pip_details,
            "holes_total": total_holes,
            "vertices_total": total_verts,
            "max_vertices_one_part": max((len(p["outer"]) + sum(len(h) for h in p["holes"])) for p in parts),
            "parts": [{"id": p["id"], "quantity": p["quantity"], "allow_part_in_part": p["allow_part_in_part"],
                       "has_nested_islands": p["has_nested_islands"], "width": p["width"], "height": p["height"],
                       "net_area_mm2": p["net_area_mm2"], "holes": len(p["holes"]),
                       "vertices": len(p["outer"]) + sum(len(h) for h in p["holes"])} for p in parts],
        }
        index["groups"].append(entry)
        print(f"{label:22s} outlines={len(parts):2d} pieces={total_qty:4d} net={total_net/1e6:7.3f} m2 "
              f"lower_bound={entry['area_lower_bound_sheets']:2d} holes={total_holes:3d} verts={total_verts:6d} "
              f"maxverts={entry['max_vertices_one_part']:5d} pip={len(pip_parts):2d} islands={len(island_parts)}")
        for p in parts:
            if p["has_nested_islands"]:
                print(f"    ISLAND: {p['spec']['source']} qty={p['quantity']} holes={len(p['holes'])}")

    with (OUT / "groups_index.json").open("w", encoding="utf-8") as fh:
        json.dump(index, fh, ensure_ascii=False, indent=1)

    # Sanity: the prototype's own pre-nest hierarchy for 4mm, to know what it
    # achieved with one-part-per-hole and how many pieces it removed from top level.
    print("\n--- prenest (prototype, 1 part per hole) ---")
    for (material, thickness), gspecs in sorted(groups.items(), key=lambda kv: (kv[0][1], kv[0][0].lower())):
        label = group_label(material, thickness)
        cfg = type("Cfg", (), {"allow_hole_nesting": True})()
        res = build_prenest(gspecs, thickness * SPACING_MULT, cfg)
        print(f"{label:22s} nested={res.nested_count:3d} top_level={len(res.top_level):3d} max_depth={res.max_depth}")

    print(f"\nExport done in {time.perf_counter()-t0:.1f}s -> {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
