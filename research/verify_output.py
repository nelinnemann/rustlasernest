"""Independent verification of a LaserNest Rust output package.

Re-reads the supplier DXFs with ezdxf, reconstructs every placed material
contour with Shapely from the packing report + Python reference geometry, and
re-checks counts, sheet membership, edge clearance, pairwise clearance,
part-in-hole flags, preview files, the per-sheet DXF stock outline (cut on
layer 0, reference on layer STOCK, or omitted), and the vector PDF report
(zero raster images, embedded fonts/ToUnicode, extractable text and a
non-blank rasterisation of sample pages with PyMuPDF).  This shares no
validation code with the Rust implementation.

Usage: python verify_output.py <output_folder> [source_folder]
"""
from __future__ import annotations

import csv
import json
import math
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")

import ezdxf
from ezdxf import bbox as ezbbox
from PIL import Image
from pypdf import PdfReader
from shapely import affinity
from shapely.geometry import Polygon

try:
    import pymupdf
except ImportError:  # optional: the rasterised-ink check is skipped without PyMuPDF
    pymupdf = None

from lasernest.geometry import transform_shape
from lasernest.layout import load_specs

STOCK_W = 1500.0
STOCK_H = 3000.0
BOUNDS_TOL = 0.10
GAP_TOL = 0.08
ROW_BBOX_TOL = 0.10
ALLOWED_TYPES = {"LINE", "CIRCLE", "LWPOLYLINE"}


def is_stock_rectangle(entity, width: float, height: float) -> bool:
    """Return True when an entity is the closed four-corner stock outline."""
    if entity.dxftype() != "LWPOLYLINE":
        return False
    if not entity.closed or abs(float(entity.dxf.get("elevation", 0.0))) > 1e-6:
        return False
    points = [(float(x), float(y)) for x, y in entity.get_points("xy")]
    if len(points) != 4:
        return False
    corners = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
    for px, py in points:
        match = next(
            (
                index
                for index, (cx, cy) in enumerate(corners)
                if abs(px - cx) <= 1e-3 and abs(py - cy) <= 1e-3
            ),
            None,
        )
        if match is None:
            return False
        corners.pop(match)
    return not corners


def mirror_x(shape):
    """Mirror a Shapely shape about the local Y axis (x -> -x), as NestBolt does."""
    return affinity.scale(shape, xfact=-1.0, yfact=1.0, origin=(0.0, 0.0))


def main() -> int:
    out = Path(sys.argv[1])
    source = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22")
    failures: list[str] = []

    def check(cond: bool, msg: str) -> None:
        if not cond:
            failures.append(msg)

    run_info = json.loads((out / "run_info.json").read_text(encoding="utf-8"))
    settings = run_info["settings"]
    edge = float(settings["edge_clearance_mm"])
    gap_mult = float(settings["part_gap_multiplier"])
    stock_w = float(settings["stock_width_mm"])
    stock_h = float(settings["stock_length_mm"])
    check(abs(stock_w - STOCK_W) < 1e-9 and abs(stock_h - STOCK_H) < 1e-9, f"stock size {stock_w}x{stock_h} differs from 1500x3000")

    export_info = run_info.get("export", {})
    stock_border = export_info.get("stock_border", "")
    expected_border_layer = {"cut": "0", "reference": "STOCK", "none": None}.get(stock_border)
    check(stock_border in {"cut", "reference", "none"}, f"run_info export.stock_border is {stock_border!r}")
    check(
        export_info.get("stock_border_layer") == expected_border_layer,
        f"run_info export.stock_border_layer is {export_info.get('stock_border_layer')!r}, expected {expected_border_layer!r}",
    )
    check(
        export_info.get("stock_border_size_mm") == [stock_w, stock_h],
        f"run_info export.stock_border_size_mm is {export_info.get('stock_border_size_mm')!r}",
    )
    check(
        export_info.get("dxf_files") == run_info["totals"]["sheets"],
        f"run_info export.dxf_files {export_info.get('dxf_files')} != sheets {run_info['totals']['sheets']}",
    )
    check("vector" in str(export_info.get("pdf_graphics", "")), "run_info does not describe the PDF as vector")
    border_expected = 0 if stock_border == "none" else 1

    with (out / "packing_report.csv").open(encoding="utf-8-sig", newline="") as fh:
        packing = list(csv.DictReader(fh))
    with (out / "sheet_summary.csv").open(encoding="utf-8-sig", newline="") as fh:
        sheet_summary = list(csv.DictReader(fh))

    specs = load_specs(source)
    specs_by_name = {s.source.name: s for s in specs}
    cut_entities = {s.source.name: len(s.geometry.primitives) for s in specs}
    orientation_correction = {
        s["file"]: float(s.get("orientation_correction_deg", 0.0))
        for s in run_info["source_files"]
    }

    def aligned_shapes(spec):
        """Match the Rust minimum-area-rectangle normalisation of a tilted source."""
        correction = orientation_correction.get(spec.source.name, 0.0)

        def align(shape):
            if abs(correction) < 1e-9:
                return shape
            rotated = affinity.rotate(shape, correction, origin=(0.0, 0.0))
            minx, miny, _, _ = rotated.bounds
            return affinity.translate(rotated, -minx, -miny)

        return align(spec.geometry.material_shape), align(spec.geometry.silhouette)

    expected_pieces = sum(s.quantity for s in specs)
    check(len(packing) == expected_pieces, f"packing rows {len(packing)} != expected {expected_pieces}")
    check(run_info["totals"]["pieces"] == expected_pieces, "run_info pieces mismatch")
    check(
        bool(packing) and "Mirrored" in packing[0],
        "packing_report.csv does not contain the Mirrored column",
    )
    check("allow_mirror" in settings, "run_info settings do not record allow_mirror")
    mirrored_rows = sum(1 for row in packing if row.get("Mirrored") == "yes")
    check(
        mirrored_rows == int(run_info["totals"].get("mirrored_pieces", -1)),
        f"mirrored rows {mirrored_rows} != run_info total {run_info['totals'].get('mirrored_pieces')}",
    )

    by_sheet: dict[tuple[str, int], list[dict]] = defaultdict(list)
    for row in packing:
        by_sheet[(row["Group"], int(row["Sheet"]))].append(row)
    check(len(by_sheet) == run_info["totals"]["sheets"], f"non-empty sheets {len(by_sheet)} != reported {run_info['totals']['sheets']}")
    check(len(sheet_summary) == len(by_sheet), "sheet_summary row count mismatch")

    # Every source copy exactly once.
    copies: dict[str, set[int]] = defaultdict(set)
    for row in packing:
        name = row["Source_File"]
        check(name in specs_by_name, f"unknown source file in report: {name}")
        check(int(row["Source_Copy"]) not in copies[name], f"duplicate copy {row['Source_Copy']} of {name}")
        copies[name].add(int(row["Source_Copy"]))
    for s in specs:
        want = set(range(s.quantity))
        got = copies.get(s.source.name, set())
        check(got == want, f"copy mismatch for {s.source.name}: missing {sorted(want-got)} extra {sorted(got-want)}")

    summary_by_sheet = {(r["Group"], int(r["Sheet"])): r for r in sheet_summary}
    min_gap = math.inf
    min_gap_info = None
    min_edge = math.inf
    min_edge_info = None
    total_in_hole = 0
    total_dxf_entities = 0
    total_dxf_borders = 0
    max_row_bbox_delta = 0.0
    max_extents_violation = 0.0
    nested_island_rows = 0
    checked_groups: dict[str, int] = defaultdict(int)
    group_min_gap: dict[str, float] = defaultdict(lambda: math.inf)
    group_min_edge: dict[str, float] = defaultdict(lambda: math.inf)

    for sheet_key in sorted(by_sheet):
        group_key, sheet_no = sheet_key
        rows = by_sheet[sheet_key]
        summary = summary_by_sheet.get(sheet_key)
        check(summary is not None, f"sheet {sheet_no} missing from sheet_summary.csv")
        if summary is None:
            continue
        group = rows[0]["Group"]
        check(all(r["Group"] == group for r in rows), f"sheet {sheet_no} mixes groups")
        thickness = float(rows[0]["Thickness_mm"])
        gap = thickness * gap_mult
        checked_groups[group] += 1
        check(int(summary["Pieces"]) == len(rows), f"sheet {sheet_no}: summary pieces {summary['Pieces']} != report {len(rows)}")

        placed = []
        expected_entities = 0
        for row in rows:
            name = row["Source_File"]
            spec = specs_by_name[name]
            ox = float(row["Origin_X_mm"])
            oy = float(row["Origin_Y_mm"])
            rot = float(row["Rotation_deg"])
            mirrored = row.get("Mirrored", "no") == "yes"
            check(row.get("Mirrored") in {"yes", "no"}, f"sheet {sheet_no} part {row['Part_No']}: invalid Mirrored value {row.get('Mirrored')!r}")
            material_src, silhouette_src = aligned_shapes(spec)
            if mirrored:
                material_src = mirror_x(material_src)
                silhouette_src = mirror_x(silhouette_src)
            # The oblique-plane clamp 10251 is extracted 90 degrees rotated in
            # the Rust pipeline relative to the Python reference (both are rigid
            # projections).  Compensate for that single orientation difference.
            if name.startswith("10251_"):
                off = spec.geometry.height
                ang = math.radians(rot)
                if mirrored:
                    # Reflect the 90-degree extraction offset as well: the
                    # reflection reverses the local rotation direction.
                    tx = ox - off * math.cos(ang)
                    ty = oy - off * math.sin(ang)
                    r2 = rot - 90.0
                else:
                    tx = ox + off * math.cos(ang)
                    ty = oy + off * math.sin(ang)
                    r2 = rot + 90.0
                display = transform_shape(material_src, tx, ty, r2)
                collision_src = silhouette_src if spec.geometry.has_nested_islands else material_src
                collision = transform_shape(collision_src, tx, ty, r2)
            else:
                display = transform_shape(material_src, ox, oy, rot)
                collision_src = silhouette_src if spec.geometry.has_nested_islands else material_src
                collision = transform_shape(collision_src, ox, oy, rot)
            x0, y0, x1, y1 = display.bounds
            delta = max(
                abs(x0 - float(row["X_mm"])),
                abs(y0 - float(row["Y_mm"])),
                abs((x1 - x0) - float(row["Width_mm"])),
                abs((y1 - y0) - float(row["Height_mm"])),
            )
            max_row_bbox_delta = max(max_row_bbox_delta, delta)
            check(delta <= ROW_BBOX_TOL, f"sheet {sheet_no} part {row['Part_No']} ({name}): report bbox delta {delta:.3f} mm")
            check(not display.is_empty and display.is_valid, f"sheet {sheet_no} part {row['Part_No']}: invalid reconstructed contour")
            expected_entities += cut_entities[name]
            if row["Has_Nested_Islands"] == "yes":
                nested_island_rows += 1
            placed.append(
                {
                    "row": row,
                    "display": display,
                    "collision": collision,
                    "bbox": (x0, y0, x1, y1),
                    "name": name,
                }
            )

        # Bounds and exact pairwise clearance measured with Shapely on reference geometry.
        for item in placed:
            b = item["bbox"]
            margin = min(b[0], b[1], stock_w - b[2], stock_h - b[3])
            group_min_edge[group] = min(group_min_edge[group], margin)
            if margin < min_edge:
                min_edge = margin
                min_edge_info = (group_key, sheet_no, item["row"]["Part_No"], item["name"], margin)
            check(
                b[0] >= edge - BOUNDS_TOL and b[1] >= edge - BOUNDS_TOL and b[2] <= stock_w - edge + BOUNDS_TOL and b[3] <= stock_h - edge + BOUNDS_TOL,
                f"sheet {sheet_no} part {item['row']['Part_No']} leaves edge clearance: bbox {b}",
            )
        for i in range(len(placed)):
            for j in range(i + 1, len(placed)):
                d = placed[i]["collision"].distance(placed[j]["collision"])
                group_min_gap[group] = min(group_min_gap[group], d)
                min_gap = min(min_gap, d)
                if d <= min_gap + 1e-12:
                    min_gap_info = (group_key, sheet_no, placed[i]["name"], placed[j]["name"], d)
                check(
                    d >= gap - GAP_TOL,
                    f"sheet {sheet_no}: {placed[i]['name']} and {placed[j]['name']} only {d:.3f} mm apart (need {gap:g})",
                )

        # In-hole detection from exact material polygons.
        inside = [False] * len(placed)
        holes = [[Polygon(r) for r in item["display"].interiors] for item in placed]
        for i, item in enumerate(placed):
            ib = item["bbox"]
            for j, host in enumerate(placed):
                if i == j or not holes[j]:
                    continue
                ob = host["bbox"]
                if ib[0] < ob[0] - 1e-6 or ib[1] < ob[1] - 1e-6 or ib[2] > ob[2] + 1e-6 or ib[3] > ob[3] + 1e-6:
                    continue
                for hole in holes[j]:
                    hb = hole.bounds
                    if ib[0] >= hb[0] - 1e-6 and ib[1] >= hb[1] - 1e-6 and ib[2] <= hb[2] + 1e-6 and ib[3] <= hb[3] + 1e-6 and hole.covers(item["display"]):
                        inside[i] = True
                        break
                if inside[i]:
                    break
            check(inside[i] == (item["row"]["In_Hole"] == "yes"), f"sheet {sheet_no} part {item['row']['Part_No']}: in-hole flag mismatch")
        sheet_nested = sum(inside)
        total_in_hole += sheet_nested
        check(int(summary["Nested_In_Cutouts"]) == sheet_nested, f"sheet {sheet_no}: summary nested {summary['Nested_In_Cutouts']} != measured {sheet_nested}")

        # Preview and DXF file linkage.
        dxf_rel = rows[0]["DXF_File"]
        png_rel = rows[0]["Preview_File"]
        check(all(r["DXF_File"] == dxf_rel and r["Preview_File"] == png_rel for r in rows), f"sheet {sheet_no}: mixed DXF/preview links")
        dxf_path = out / dxf_rel
        png_path = out / png_rel
        check(dxf_path.is_file(), f"missing DXF {dxf_rel}")
        check(png_path.is_file(), f"missing preview {png_rel}")
        if png_path.is_file():
            with Image.open(png_path) as im:
                check(im.size == (1500, 2100), f"preview {png_rel} has size {im.size}, expected 1500x2100")

        # Re-read the supplier DXF and verify layers, units, entity count and extents.
        if dxf_path.is_file():
            doc = ezdxf.readfile(dxf_path)
            check(doc.header.get("$INSUNITS") == 4, f"{dxf_rel}: $INSUNITS is {doc.header.get('$INSUNITS')}")
            msp = doc.modelspace()
            ents = list(msp)
            total_dxf_entities += len(ents)
            check(
                len(ents) == expected_entities + border_expected,
                f"{dxf_rel}: {len(ents)} entities, expected {expected_entities} part + {border_expected} stock outline",
            )
            allowed_layers = {"0"} | ({"STOCK"} if stock_border == "reference" else set())
            bad_layers = sorted({e.dxf.layer for e in ents if e.dxf.layer not in allowed_layers})
            check(not bad_layers, f"{dxf_rel}: entities on unexpected layers {bad_layers}")
            bad_types = sorted({e.dxftype() for e in ents if e.dxftype() not in ALLOWED_TYPES})
            check(not bad_types, f"{dxf_rel}: unexpected cut entity types {bad_types}")
            border_indices = {i for i, e in enumerate(ents) if is_stock_rectangle(e, stock_w, stock_h)}
            part_entities = [e for i, e in enumerate(ents) if i not in border_indices]
            total_dxf_borders += len(border_indices)
            check(
                len(border_indices) == border_expected,
                f"{dxf_rel}: {len(border_indices)} closed stock outline(s), expected {border_expected} ({stock_border})",
            )
            for i in border_indices:
                check(
                    ents[i].dxf.layer == expected_border_layer,
                    f"{dxf_rel}: stock outline on layer {ents[i].dxf.layer}, expected {expected_border_layer}",
                )
                check(ents[i].closed, f"{dxf_rel}: stock outline is not closed")
            part_layers = sorted({e.dxf.layer for e in part_entities if e.dxf.layer != "0"})
            check(not part_layers, f"{dxf_rel}: part entities on non-zero layers {part_layers}")
            if part_entities:
                ext = ezbbox.extents(part_entities, fast=False)
                check(ext.has_data, f"{dxf_rel}: no part extents")
                if ext.has_data:
                    violation = max(
                        0.0,
                        edge - ext.extmin.x,
                        edge - ext.extmin.y,
                        ext.extmax.x - (stock_w - edge),
                        ext.extmax.y - (stock_h - edge),
                    )
                    max_extents_violation = max(max_extents_violation, violation)
                    check(violation <= BOUNDS_TOL, f"{dxf_rel}: part extents violate edge clearance by {violation:.3f} mm")

        # Summary CSV sanity.
        net = sum(specs_by_name[r["Source_File"]].geometry.net_area for r in rows)
        check(abs(float(summary["Net_Area_m2"]) - net / 1_000_000) < 0.01, f"sheet {sheet_no}: summary net area mismatch")
        util = net / (stock_w * stock_h) * 100.0
        check(abs(float(summary["Utilisation_pct"]) - util) < 0.05, f"sheet {sheet_no}: summary utilisation {summary['Utilisation_pct']} != {util:.2f}")
        check(summary["Engine"] == rows[0]["Engine"], f"sheet {sheet_no}: engine mismatch between summary and packing report")

    check(
        total_in_hole == int(run_info["validation"]["nested_parts"]),
        f"total in-hole {total_in_hole} != run_info {run_info['validation']['nested_parts']}",
    )
    check(nested_island_rows == 1, f"expected exactly 1 nested-island part row, found {nested_island_rows}")
    check(len(run_info["validation"]["nested_island_files"]) == 1, "nested-island warning file list mismatch")

    # Report files and preview index / PDF.
    summary_txt = (out / "summary.txt").read_text(encoding="utf-8")
    check("NESTED CUT ISLANDS" in summary_txt and "Chock" in summary_txt, "summary.txt missing nested-island warning")
    check("DXF stock outline:" in summary_txt, "summary.txt missing DXF stock outline line")
    stock_description = str(export_info.get("stock_border_description", ""))
    check(stock_description in summary_txt, f"summary.txt missing stock outline description {stock_description!r}")
    report_sha = {s["file"]: s["sha256"] for s in run_info["source_files"]}
    check(len(report_sha) == len(specs), "run_info source_files count mismatch")
    index = json.loads((out / "previews" / "index.json").read_text(encoding="utf-8"))
    check(len(index["pages"]) == 1 + len(by_sheet), f"index pages {len(index['pages'])} != 1 + {len(by_sheet)}")
    check((out / "previews" / "Summary.png").is_file(), "missing Summary.png")
    pdf = out / "LaserNest_Preview.pdf"
    check(pdf.is_file(), "missing PDF")
    pdf_images = None
    pdf_ink: dict[int, float] = {}
    if pdf.is_file():
        reader = PdfReader(str(pdf))
        check(len(reader.pages) == 1 + len(by_sheet), f"PDF pages {len(reader.pages)} != 1 + {len(by_sheet)}")
        pdf_text = [page.extract_text() or "" for page in reader.pages]
        pdf_images = sum(len(page.images) for page in reader.pages)
        check(pdf_images == 0, f"PDF contains {pdf_images} raster image(s); expected a pure vector report")
        raw_pdf = pdf.read_bytes()
        check(raw_pdf.count(b"/Subtype /Image") == 0, "PDF contains /Subtype /Image XObjects")
        check(raw_pdf.count(b"/Type /Font") > 0, "PDF has no embedded font dictionaries")
        check(raw_pdf.count(b"/ToUnicode") > 0, "PDF fonts have no ToUnicode maps for text extraction")
        check(b"/FontFile2" in raw_pdf, "PDF fonts have no embedded TrueType font programs")
        all_text = "\n".join(pdf_text)
        check(len(all_text) >= 1000, f"PDF extracted text is only {len(all_text)} characters")
        check("Nesting summary" in pdf_text[0], "PDF summary page lacks selectable 'Nesting summary' text")
        check("LaserNest" in pdf_text[0], "PDF summary page lacks selectable 'LaserNest' text")
        for page_no, page in enumerate(reader.pages, start=1):
            page_content = page.get_contents().get_data()
            check(
                b"720 0 0 1008 0 0 cm" in page_content,
                f"PDF page {page_no} content does not scale the SVG form XObject to the full 720 x 1008 pt page",
            )
        for entry in index["pages"][1:]:
            page_no = int(entry["page"])
            dxf_name = Path(entry["sheet"]["dxf"]).name
            page_text = pdf_text[page_no - 1] if page_no - 1 < len(pdf_text) else ""
            check(dxf_name in page_text, f"PDF page {page_no} lacks selectable DXF filename {dxf_name}")
            check("Sheet" in page_text and "LaserNest" in page_text, f"PDF page {page_no} lacks selectable sheet labels")
        if pymupdf is not None:
            doc = pymupdf.open(str(pdf))
            sample_pages = sorted({1, 2, min(13, len(doc))})
            for page_no in sample_pages:
                pix = doc[page_no - 1].get_pixmap(dpi=48)
                samples = pix.samples
                ink = 0
                total = pix.width * pix.height
                for offset in range(0, total * 3, 3):
                    if (samples[offset] + samples[offset + 1] + samples[offset + 2]) / 3.0 < 190.0:
                        ink += 1
                ratio = ink / max(1, total)
                pdf_ink[page_no] = ratio
                check(
                    ratio > 0.005,
                    f"PDF page {page_no} renders nearly blank with PyMuPDF (dark-pixel ratio {ratio:.4f})",
                )
    else:
        reader = None
    check((out / "dxf").is_dir(), "missing dxf folder")
    dxf_files = sorted(p.name for p in (out / "dxf").glob("*.dxf"))
    check(len(dxf_files) == len(by_sheet), f"dxf file count {len(dxf_files)} != sheets {len(by_sheet)}")

    print("=" * 78)
    print(f"LaserNest independent verification: {out}")
    print(f"source folder: {source}")
    print(f"sheets={len(by_sheet)}  pieces={len(packing)}  source_files={len(specs)}")
    print(f"dxf_files={len(dxf_files)}  dxf_entities={total_dxf_entities}  dxf_stock_outlines={total_dxf_borders}  stock_border={stock_border!r}")
    print(f"previews={len(by_sheet)}+Summary  pdf_pages={len(reader.pages) if reader else 'n/a'}  pdf_raster_images={pdf_images if pdf_images is not None else 'n/a'}")
    if pdf_images is not None:
        print(f"pdf_extracted_text_chars={sum(len(t) for t in pdf_text)}  pdf_embedded_truetype={raw_pdf.count(b'/FontFile2')}  pdf_tounicode_maps={raw_pdf.count(b'/ToUnicode')}")
    if pdf_ink:
        print("pdf_rendered_ink_ratio(pymupdf):", {k: round(v, 4) for k, v in sorted(pdf_ink.items())})
    print(f"nested_in_cutouts(Shapely)={total_in_hole}  nested_island_rows={nested_island_rows}")
    print(f"min_pairwise_gap(Shapely)={min_gap:.4f} mm  min_stock_edge_distance={min_edge:.4f} mm  required edge={edge:g} mm")
    print(f"max_report_bbox_delta={max_row_bbox_delta:.4f} mm  max_dxf_extent_violation={max_extents_violation:.4f} mm")
    if min_gap_info:
        print("tightest pair:", min_gap_info)
    if min_edge_info:
        print("tightest edge:", min_edge_info)
    print("group sheet counts:", dict(sorted(checked_groups.items())))
    print("group min gaps (Shapely):", {k: round(v, 4) for k, v in sorted(group_min_gap.items()) if math.isfinite(v)})
    print("group min edge distances:", {k: round(v, 4) for k, v in sorted(group_min_edge.items())})
    if failures:
        print("-" * 78)
        print(f"FAILED: {len(failures)} check(s)")
        for f in failures[:60]:
            print("  FAIL:", f)
        if len(failures) > 60:
            print(f"  ... and {len(failures) - 60} more")
        return 1
    print("RESULT: PASS — every check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
