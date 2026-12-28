//! Independent DXF contract tests for `lasernest::dxf_io`.
//!
//! These tests use the real 2026-12-22 PDMFABEXPORT corpus where available and
//! synthetic DXFs written with acadrust for the geometry cases the corpus does
//! not contain (LWPOLYLINE with bulges, ELLIPSE, SPLINE, varied OCS/extrusions).
//! They deliberately do not depend on `dxf_io`'s internal helpers: synthetic
//! expectations are analytic, and the written sheet DXF is re-read with
//! acadrust directly to check the actual file contents.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use acadrust::{
    Arc as CadArc, CadDocument, Circle, DxfReader, DxfVersion, DxfWriter, Ellipse, EntityType,
    Line, LwPolyline, Point, Spline, Text, Vector2, Vector3,
};
use geo::{Area, Contains, Point as GeoPoint, Polygon as GeoPolygon};
use lasernest::dxf_io::{read_part_geometry, write_sheet_dxf};
use lasernest::geometry::{bbox_of, transform_polygon};
use lasernest::model::{
    CutPrimitive, LaserNestError, PartGeometry, PartSpec, SheetPlacement, SheetPlan,
    StockBorderMode,
};

/// Maximum accepted difference between the live Rust bbox and the Python
/// reference bbox. The Python reference stores 0.01 mm; flattening uses 0.02 mm
/// and some curved parts differ by up to 0.04 mm in the measured extraction
/// summary. 10251 is separately allowed to be rotated by 90 degrees.
const DIM_TOL_MM: f64 = 0.05;

/// Area is compared relatively: curved contours flattened at 0.02 mm can differ
/// by ~0.07% on small round parts (the measured worst case is 0.0666%).
const AREA_REL_TOL: f64 = 1e-3;

/// Tolerance for the per-primitive "lies inside the part's bounding box" check;
/// 0.01 mm linework snapping can move a sample by at most 0.01 mm.
const BBOX_TOL_MM: f64 = 0.06;

/// Required precision for `write_sheet_dxf` read-back checks.
const COORD_TOL: f64 = 1e-6;

fn corpus_dir() -> PathBuf {
    std::env::var_os("LASERNEST_SAMPLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
}

fn reference_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("research/nesting-probe/data")
}

fn test_tmp_dir(test_name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("lasernest-dxf-contract-tests")
        .join(test_name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test temp directory");
    dir
}

/// Python's `json` wrote the reference parts with UTF-8 filenames decoded as
/// Latin-1 (e.g. `AskeudlÃ¸b`). Recover the actual UTF-8 filename.
fn fix_name(name: &str) -> String {
    if name.chars().any(|c| (c as u32) > 0xFF) {
        return name.to_string();
    }
    let bytes: Vec<u8> = name.chars().map(|c| c as u8).collect();
    String::from_utf8(bytes).unwrap_or_else(|_| name.to_string())
}

struct ReferencePart {
    width: f64,
    height: f64,
    holes: usize,
    net_area: f64,
    has_nested_islands: bool,
}

fn load_reference_parts(dir: &Path) -> BTreeMap<String, ReferencePart> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .expect("reference data directory exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .filter(|p| p.file_name().and_then(|n| n.to_str()) != Some("groups_index.json"))
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "no reference group JSON files in {}",
        dir.display()
    );

    let mut parts = BTreeMap::new();
    for file in files {
        let text =
            fs::read_to_string(&file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
        let doc: serde_json::Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", file.display()));
        for part in doc["parts"].as_array().expect("group has parts array") {
            let raw_id = part["id"].as_str().expect("part id is a string");
            let id = fix_name(raw_id);
            let outer = part["outer"].as_array().expect("part has outer array");
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for point in outer {
                let xy = point.as_array().expect("outer point is [x, y]");
                let x = xy[0].as_f64().expect("outer x");
                let y = xy[1].as_f64().expect("outer y");
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            let reference = ReferencePart {
                width: max_x - min_x,
                height: max_y - min_y,
                holes: part["holes"]
                    .as_array()
                    .expect("part has holes array")
                    .len(),
                net_area: part["net_area_mm2"].as_f64().expect("part net area"),
                has_nested_islands: part["has_nested_islands"]
                    .as_bool()
                    .expect("part has_nested_islands"),
            };
            assert!(
                parts.insert(id.clone(), reference).is_none(),
                "duplicate reference part id {id}"
            );
        }
    }
    parts
}

// ---------------------------------------------------------------------------
// (1) Real corpus contract: all 69 files against the independent Python export.
// ---------------------------------------------------------------------------

#[test]
fn real_corpus_all_parts_match_python_reference() {
    let references = load_reference_parts(&reference_dir());
    assert_eq!(
        references.len(),
        69,
        "Python reference must contain 69 parts"
    );

    let sample_dir = corpus_dir();
    if !sample_dir.is_dir() {
        eprintln!(
            "skipping real-corpus extraction comparison: sample corpus not found at {} (set LASERNEST_SAMPLE_DIR); the DXF reference and synthetic contract tests still run",
            sample_dir.display()
        );
        return;
    }
    let mut sample_files: Vec<String> = fs::read_dir(&sample_dir)
        .expect("read sample directory")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("dxf"))
        })
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    sample_files.sort();
    assert_eq!(sample_files.len(), 69, "sample corpus must contain 69 DXFs");

    for id in references.keys() {
        assert!(
            sample_files.contains(id),
            "reference part has no sample DXF: {id}"
        );
    }
    for file in &sample_files {
        assert!(
            references.contains_key(file),
            "sample DXF has no Python reference entry: {file}"
        );
    }

    let mut failures: Vec<String> = Vec::new();
    let mut max_dim_delta = 0.0_f64;
    let mut max_rel_area_delta = 0.0_f64;
    let mut nested = Vec::new();

    for (id, reference) in &references {
        let path = sample_dir.join(id);
        let geometry = match read_part_geometry(&path) {
            Ok(g) => g,
            Err(e) => {
                failures.push(format!("{id}: read failed: {e}"));
                continue;
            }
        };
        if geometry.has_nested_islands {
            nested.push(id.clone());
        }

        let direct_ok = (geometry.width - reference.width).abs() <= DIM_TOL_MM
            && (geometry.height - reference.height).abs() <= DIM_TOL_MM;
        // The oblique 10251 part is allowed to be rotated by a rigid 90 degrees
        // (width/height swapped); that is the accepted current orientation.
        let rotated_ok = (geometry.width - reference.height).abs() <= DIM_TOL_MM
            && (geometry.height - reference.width).abs() <= DIM_TOL_MM;
        let is_10251 = id.starts_with("10251_");
        let dims_ok = if is_10251 {
            direct_ok || rotated_ok
        } else {
            direct_ok
        };
        let dw = (geometry.width - reference.width).abs();
        let dh = (geometry.height - reference.height).abs();
        if !is_10251 {
            max_dim_delta = max_dim_delta.max(dw).max(dh);
        }
        if !dims_ok {
            failures.push(format!(
                "{id}: bbox rust=({:.4}, {:.4}) reference=({:.4}, {:.4}) |dw|={dw:.4} |dh|={dh:.4}",
                geometry.width, geometry.height, reference.width, reference.height
            ));
        }

        let holes = geometry.material.interiors().len();
        if holes != reference.holes {
            failures.push(format!(
                "{id}: holes rust={holes} reference={}",
                reference.holes
            ));
        }

        let area_delta = (geometry.net_area - reference.net_area).abs();
        let rel_area = area_delta / reference.net_area.max(1.0);
        if !is_10251 {
            max_rel_area_delta = max_rel_area_delta.max(rel_area);
        }
        if area_delta > AREA_REL_TOL * reference.net_area.max(1.0) + 0.01 {
            failures.push(format!(
                "{id}: net area rust={:.3} reference={:.3} delta={:.3} rel={:.3e}",
                geometry.net_area, reference.net_area, area_delta, rel_area
            ));
        }

        if geometry.has_nested_islands != reference.has_nested_islands {
            failures.push(format!(
                "{id}: has_nested_islands rust={} reference={}",
                geometry.has_nested_islands, reference.has_nested_islands
            ));
        }

        if let Err(e) = primitives_inside_bbox(&geometry) {
            failures.push(format!("{id}: {e}"));
        }
        if geometry.primitives.is_empty() {
            failures.push(format!("{id}: no cut primitives extracted"));
        }
        let material_area = geometry.material.unsigned_area();
        if (material_area - geometry.net_area).abs() > 1e-6 * geometry.net_area.max(1.0) + 1e-6 {
            failures.push(format!(
                "{id}: net_area {:.6} does not match material polygon area {:.6}",
                geometry.net_area, material_area
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "{} of 69 real parts failed the Python reference contract:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(
        nested,
        vec!["PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf".to_string()],
        "exactly the reference nested-island part must be flagged"
    );
    // Keep the measured tolerances visible in `cargo test -- --nocapture`.
    println!(
        "69 real parts matched: max |bbox delta| excluding rotated 10251 = {max_dim_delta:.4} mm, max relative area delta = {max_rel_area_delta:.6}"
    );
}

fn primitives_inside_bbox(geometry: &PartGeometry) -> Result<(), String> {
    let w = geometry.width;
    let h = geometry.height;
    let check = |name: &str, index: usize, x: f64, y: f64| -> Result<(), String> {
        if !x.is_finite() || !y.is_finite() {
            return Err(format!(
                "primitive #{index} ({name}) has non-finite coordinates"
            ));
        }
        if x < -BBOX_TOL_MM || y < -BBOX_TOL_MM || x > w + BBOX_TOL_MM || y > h + BBOX_TOL_MM {
            return Err(format!(
                "primitive #{index} ({name}) point ({x:.4}, {y:.4}) outside part bbox 0..{w:.4} x 0..{h:.4}"
            ));
        }
        Ok(())
    };
    for (index, primitive) in geometry.primitives.iter().enumerate() {
        match primitive {
            CutPrimitive::Line { start, end } => {
                check("LINE", index, start.x, start.y)?;
                check("LINE", index, end.x, end.y)?;
            }
            CutPrimitive::Circle { center, radius } => {
                check("CIRCLE", index, center.x, center.y)?;
                check("CIRCLE", index, center.x - radius, center.y)?;
                check("CIRCLE", index, center.x + radius, center.y)?;
                check("CIRCLE", index, center.x, center.y - radius)?;
                check("CIRCLE", index, center.x, center.y + radius)?;
            }
            CutPrimitive::Polyline { points, .. } => {
                for point in points {
                    check("POLYLINE", index, point.x, point.y)?;
                }
            }
        }
    }
    Ok(())
}

#[test]
fn real_corpus_tricky_files_have_expected_geometry() {
    let dir = corpus_dir();
    if !dir.is_dir() {
        eprintln!(
            "skipping real-corpus tricky-file checks: sample corpus not found at {} (set LASERNEST_SAMPLE_DIR); the DXF reference and synthetic contract tests still run",
            dir.display()
        );
        return;
    }

    // 10019: circles with extrusion (0,0,-1) must be converted from OCS to WCS;
    // five of six holes have raw negative X and positive WCS X.
    let g = read_part_geometry(&dir.join("10019_Sideplade_v._Askeudløb_6mm_S235JR_8stk.dxf"))
        .expect("read 10019");
    assert_close("10019 width", g.width, 290.0, DIM_TOL_MM);
    assert_close("10019 height", g.height, 250.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 6, "10019 holes");
    assert!(!g.has_nested_islands, "10019 nested islands");
    assert_eq!(
        count_kinds(&g),
        (6, 6, 1),
        "10019 LINE/CIRCLE/POLYLINE counts"
    );
    let circles = circle_centers(&g);
    let expected_circles = vec![
        (17.0, 17.0, 7.5),
        (100.0, 165.0, 3.4),
        (150.0, 85.0, 3.4),
        (100.0, 85.0, 3.4),
        (150.0, 165.0, 3.4),
        (125.0, 125.0, 18.5),
    ];
    assert_circle_set(&circles, &expected_circles, "10019");
    assert!(
        circles.iter().all(|(x, _, _)| *x >= 0.0),
        "10019 has a circle at negative X after extraction: {circles:?}"
    );

    // 10088: XZ-plane part. WCS endpoints of LINEs are on y = -999.998; the
    // circles/arcs use extrusions (0,-1,0)/(0,1,0). The extracted XY pattern
    // must be the part footprint, 1999.99 x 540, with 4 reconstructed holes.
    let g = read_part_geometry(
        &dir.join("10088_Bukket_Topplade_v._Askeudløb_2000mm_4mm_S235JR_4stk.dxf"),
    )
    .expect("read 10088");
    assert_close("10088 width", g.width, 1999.99, DIM_TOL_MM);
    assert_close("10088 height", g.height, 540.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 4, "10088 holes");
    assert!(!g.has_nested_islands, "10088 nested islands");
    assert_eq!(
        count_kinds(&g),
        (14, 2, 10),
        "10088 LINE/CIRCLE/POLYLINE counts"
    );
    assert!(
        g.primitives
            .iter()
            .filter_map(as_polyline)
            .all(|(_, closed)| !closed),
        "10088 arcs must be open ARC-derived polylines"
    );
    primitives_inside_bbox(&g).expect("10088 primitives inside bbox");

    // 10251: oblique plane. The current extraction is rotated 90 degrees relative
    // to the Python reference (an acceptable rigid rotation); accept either
    // orientation and require the reference hole/area values.
    let g = read_part_geometry(&dir.join("10251_Clamp_f._Tryktank_1mm_DX51D+Z275_20stk.dxf"))
        .expect("read 10251");
    let direct = (g.width - 665.36).abs() <= DIM_TOL_MM && (g.height - 93.42).abs() <= DIM_TOL_MM;
    let rotated = (g.width - 93.42).abs() <= DIM_TOL_MM && (g.height - 665.36).abs() <= DIM_TOL_MM;
    assert!(
        direct || rotated,
        "10251 bbox must be 665.36 x 93.42 up to the accepted 90-degree rotation; got {} x {}",
        g.width,
        g.height
    );
    assert_eq!(g.material.interiors().len(), 4, "10251 holes");
    assert_close(
        "10251 net area",
        g.net_area,
        28669.22075,
        0.001 * 28669.22075 + 0.01,
    );
    assert!(!g.has_nested_islands, "10251 nested islands");
    assert_eq!(
        count_kinds(&g),
        (9, 4, 9),
        "10251 LINE/CIRCLE/POLYLINE counts"
    );

    // PN-010343: 16 degree-2 SPLINEs plus lines/circles; the exposed extractor
    // must flatten the splines and still close the 16 holes.
    let g = read_part_geometry(&dir.join("PN-010343_Bukket_Side_1.5mm_S235JR_4stk.dxf"))
        .expect("read PN-010343");
    assert_close("PN-010343 width", g.width, 1567.99, DIM_TOL_MM);
    assert_close("PN-010343 height", g.height, 191.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 16, "PN-010343 holes");
    assert_close(
        "PN-010343 net area",
        g.net_area,
        293100.0518,
        0.001 * 293100.0518 + 0.01,
    );
    assert!(!g.has_nested_islands, "PN-010343 nested islands");
    assert_eq!(
        count_kinds(&g),
        (28, 16, 16),
        "PN-010343 LINE/CIRCLE/POLYLINE counts"
    );
    assert!(
        g.primitives
            .iter()
            .filter_map(as_polyline)
            .all(|(_, closed)| !closed),
        "PN-010343 splines must be open polylines"
    );

    // PN-010334 Midterplade: many holes / many primitives.
    let g = read_part_geometry(&dir.join("PN-010334_Bukket_Midterplade_4mm_S235JR_2stk.dxf"))
        .expect("read PN-010334 Midterplade");
    assert_close("Midterplade width", g.width, 2431.98, DIM_TOL_MM);
    assert_close("Midterplade height", g.height, 1386.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 80, "Midterplade holes");
    assert_eq!(
        count_kinds(&g),
        (188, 40, 0),
        "Midterplade LINE/CIRCLE/POLYLINE counts"
    );
    assert!(!g.has_nested_islands, "Midterplade nested islands");
    assert_close(
        "Midterplade net area",
        g.net_area,
        3327378.5206,
        0.001 * 3327378.5206 + 0.01,
    );

    // The one real nested-island part (a cut island inside a cutout).
    let g = read_part_geometry(&dir.join("PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf"))
        .expect("read nested-island part");
    assert_close("Chock width", g.width, 2432.0, DIM_TOL_MM);
    assert_close("Chock height", g.height, 706.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 94, "Chock holes");
    assert!(
        g.has_nested_islands,
        "Chock must be flagged has_nested_islands"
    );
    assert_eq!(
        count_kinds(&g),
        (40, 96, 0),
        "Chock LINE/CIRCLE/POLYLINE counts"
    );
}

// ---------------------------------------------------------------------------
// Synthetic DXF helpers.
// ---------------------------------------------------------------------------

fn base_doc() -> CadDocument {
    let mut doc = CadDocument::with_version(DxfVersion::AC1024);
    doc.header.insertion_units = 4; // mm
    doc.header.measurement = 1; // metric
    doc
}

fn add_line(doc: &mut CadDocument, start: [f64; 3], end: [f64; 3]) {
    let mut line = Line::from_coords(start[0], start[1], start[2], end[0], end[1], end[2]);
    line.common.layer = "0".to_string();
    doc.add_entity(EntityType::Line(line)).expect("add LINE");
}

fn add_rect(doc: &mut CadDocument, x0: f64, y0: f64, x1: f64, y1: f64) {
    add_line(doc, [x0, y0, 0.0], [x1, y0, 0.0]);
    add_line(doc, [x1, y0, 0.0], [x1, y1, 0.0]);
    add_line(doc, [x1, y1, 0.0], [x0, y1, 0.0]);
    add_line(doc, [x0, y1, 0.0], [x0, y0, 0.0]);
}

fn add_circle(doc: &mut CadDocument, center: [f64; 3], radius: f64, normal: [f64; 3]) {
    let mut circle =
        Circle::from_center_radius(Vector3::new(center[0], center[1], center[2]), radius);
    circle.normal = Vector3::new(normal[0], normal[1], normal[2]);
    circle.common.layer = "0".to_string();
    doc.add_entity(EntityType::Circle(circle))
        .expect("add CIRCLE");
}

fn add_text(doc: &mut CadDocument, layer: &str, position: [f64; 3]) {
    let mut text = Text::with_value(
        "annotation",
        Vector3::new(position[0], position[1], position[2]),
    );
    text.common.layer = layer.to_string();
    doc.add_entity(EntityType::Text(text)).expect("add TEXT");
}

fn write_doc(doc: &CadDocument, path: &Path) {
    DxfWriter::new(doc)
        .write_to_file(path)
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

fn read_doc(path: &Path) -> CadDocument {
    DxfReader::from_file(path)
        .unwrap_or_else(|e| panic!("open {}: {e}", path.display()))
        .read()
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn write_and_read(dir: &Path, name: &str, doc: &CadDocument) -> (PathBuf, PartGeometry) {
    let path = dir.join(name);
    write_doc(doc, &path);
    let geometry = read_part_geometry(&path)
        .unwrap_or_else(|e| panic!("read_part_geometry({}): {e}", path.display()));
    (path, geometry)
}

fn read_fixture(dir: &Path, name: &str, doc: &CadDocument) -> PartGeometry {
    write_and_read(dir, name, doc).1
}

// ---------------------------------------------------------------------------
// (2) Synthetic geometry: LINE, CIRCLE, ARC, SPLINE, ELLIPSE, LWPOLYLINE.
// ---------------------------------------------------------------------------

#[test]
fn synthetic_line_wcs_and_circle_ocs_extrusions() {
    let dir = test_tmp_dir("synthetic_line_wcs_and_circle_ocs_extrusions");
    let mut doc = base_doc();
    add_rect(&mut doc, 0.0, 0.0, 100.0, 60.0);
    // Target WCS (20,15): extrusion (0,0,-1) means the stored OCS centre X is -20.
    add_circle(&mut doc, [-20.0, 15.0, 0.0], 5.0, [0.0, 0.0, -1.0]);
    // Control with default +Z extrusion at WCS (80,45).
    add_circle(&mut doc, [80.0, 45.0, 0.0], 5.0, [0.0, 0.0, 1.0]);

    let g = read_fixture(&dir, "line-circle-ocs.dxf", &doc);
    assert_close("width", g.width, 100.0, DIM_TOL_MM);
    assert_close("height", g.height, 60.0, DIM_TOL_MM);
    assert_eq!(g.material.interiors().len(), 2, "two circular holes");
    assert_eq!(count_kinds(&g), (4, 2, 0), "4 lines + 2 circles");
    let expected_area = 6000.0 - 2.0 * std::f64::consts::PI * 25.0;
    assert_close("net area", g.net_area, expected_area, 0.001 * expected_area);
    let circles = circle_centers(&g);
    assert_circle_set(
        &circles,
        &[(20.0, 15.0, 5.0), (80.0, 45.0, 5.0)],
        "line-circle-ocs",
    );
    assert!(
        circles.iter().all(|(x, y, _)| *x > 0.0 && *y > 0.0),
        "both circles must be at positive WCS coordinates: {circles:?}"
    );
}

#[test]
fn synthetic_line_endpoints_are_wcs_in_xz_plane() {
    let dir = test_tmp_dir("synthetic_line_endpoints_are_wcs_in_xz_plane");
    let mut doc = base_doc();
    // Same shape as the real 10088 part: XZ plane offset to y = -999.998, and a
    // non-Z line.normal. LINE endpoints are WCS, so they must not be OCS-mapped.
    // A circle hole in the same plane (OCS centre for extrusion (0,-1,0)) makes
    // the test fail if the lines were mistakenly OCS-mapped to a different plane.
    let y = -999.998;
    let corners = [
        [0.0, y, 0.0],
        [100.0, y, 0.0],
        [100.0, y, 40.0],
        [0.0, y, 40.0],
    ];
    for i in 0..4 {
        let mut line = Line::from_coords(
            corners[i][0],
            corners[i][1],
            corners[i][2],
            corners[(i + 1) % 4][0],
            corners[(i + 1) % 4][1],
            corners[(i + 1) % 4][2],
        );
        line.normal = Vector3::new(0.0, 1.0, 0.0);
        line.common.layer = "0".to_string();
        doc.add_entity(EntityType::Line(line)).expect("add XZ LINE");
    }
    // Target WCS (50, -999.998, 20), extrusion (0,-1,0) -> OCS (50, 20, 999.998).
    add_circle(&mut doc, [50.0, 20.0, 999.998], 8.0, [0.0, -1.0, 0.0]);
    let g = read_fixture(&dir, "line-xz.dxf", &doc);
    assert_close("width", g.width, 100.0, DIM_TOL_MM);
    assert_close("height", g.height, 40.0, DIM_TOL_MM);
    let expected_area = 4000.0 - std::f64::consts::PI * 64.0;
    assert_close("net area", g.net_area, expected_area, 0.001 * expected_area);
    assert_eq!(g.material.interiors().len(), 1, "one circular hole");
    assert_eq!(count_kinds(&g), (4, 1, 0), "4 lines + 1 circle");
    primitives_inside_bbox(&g).expect("XZ line primitives inside bbox");
}

#[test]
fn synthetic_arc_uses_ocs_angle_and_xz_plane() {
    let dir = test_tmp_dir("synthetic_arc_uses_ocs_angle_and_xz_plane");
    let mut doc = base_doc();
    // Half-disc in the WCS XZ plane at y=0, offset in Z: diameter
    // (25,0,30)-(75,0,30), arc in +Z. With extrusion (0,-1,0), OCS
    // (x,y,z) -> WCS (x, -z, y); the arc centre OCS (50,30,0) maps to WCS
    // (50,0,30), OCS angle 0..pi maps to +Z and reaches (50,0,55). The OCS
    // centre has a non-zero y (WCS Z), so ignoring the normal would move the
    // arc to a different plane than the WCS closing line and fail here.
    add_line(&mut doc, [25.0, 0.0, 30.0], [75.0, 0.0, 30.0]);
    let mut arc = CadArc::from_center_radius_angles(
        Vector3::new(50.0, 30.0, 0.0),
        25.0,
        0.0,
        std::f64::consts::PI,
    );
    arc.normal = Vector3::new(0.0, -1.0, 0.0);
    arc.common.layer = "0".to_string();
    doc.add_entity(EntityType::Arc(arc)).expect("add ARC");

    let g = read_fixture(&dir, "arc-xz.dxf", &doc);
    assert_close("width", g.width, 50.0, DIM_TOL_MM);
    assert_close("height", g.height, 25.0, DIM_TOL_MM);
    let expected_area = std::f64::consts::FRAC_PI_2 * 25.0 * 25.0;
    assert_close("net area", g.net_area, expected_area, 0.005 * expected_area);
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    assert_eq!(
        count_kinds(&g),
        (1, 0, 1),
        "1 line + 1 arc-derived polyline"
    );
    let (polyline, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("arc primitive");
    assert!(!closed, "an ARC entity is an open polyline");
    assert!(polyline.len() > 8, "arc must be tessellated");
    primitives_inside_bbox(&g).expect("arc primitives inside bbox");
}

#[test]
fn synthetic_lwpolyline_bulges_open_closed_and_ocs() {
    let dir = test_tmp_dir("synthetic_lwpolyline_bulges_open_closed_and_ocs");

    // (a) Closed LWPOLYLINE: rectangle 40x20 with the top segment replaced by
    // bulge 0.5 on a 40 mm chord. bulge = tan(theta/4) -> theta = 4 atan(0.5);
    // radius 25, centre (20,5), circular-segment area 279.56, total 1079.56,
    // height 30 (top of the arc at (20,30)).
    let mut doc = base_doc();
    let mut lw = LwPolyline::new();
    lw.add_point(Vector2::new(0.0, 0.0));
    lw.add_point(Vector2::new(40.0, 0.0));
    lw.add_point_with_bulge(Vector2::new(40.0, 20.0), 0.5);
    lw.add_point(Vector2::new(0.0, 20.0));
    lw.is_closed = true;
    lw.common.layer = "0".to_string();
    doc.add_entity(EntityType::LwPolyline(lw))
        .expect("add closed LWPOLYLINE");
    let g = read_fixture(&dir, "lwpoly-closed-bulge.dxf", &doc);
    let theta = 4.0 * 0.5_f64.atan();
    let segment_area = 25.0 * 25.0 / 2.0 * (theta - theta.sin());
    assert_close("closed bulge width", g.width, 40.0, DIM_TOL_MM);
    assert_close("closed bulge height", g.height, 30.0, DIM_TOL_MM);
    assert_close(
        "closed bulge area",
        g.net_area,
        800.0 + segment_area,
        0.005 * (800.0 + segment_area),
    );
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    let (points, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("LWPOLYLINE primitive");
    assert!(closed, "closed LWPOLYLINE must remain closed");
    assert!(
        points.len() > 4,
        "bulged closing segment must be tessellated, got {} points",
        points.len()
    );

    // (b) Closed asymmetric LWPOLYLINE with extrusion (0,0,-1): stored OCS
    // vertices x=-10..-40 map to WCS x=10..40; after bbox normalisation the
    // first vertex is (0,0), not (30,0). This detects ignoring the normal.
    let mut doc = base_doc();
    let mut lw = LwPolyline::new();
    for (x, y) in [(-10.0, 0.0), (-40.0, 0.0), (-40.0, 30.0), (-10.0, 30.0)] {
        lw.add_point(Vector2::new(x, y));
    }
    lw.is_closed = true;
    lw.normal = Vector3::new(0.0, 0.0, -1.0);
    lw.common.layer = "0".to_string();
    doc.add_entity(EntityType::LwPolyline(lw))
        .expect("add OCS LWPOLYLINE");
    let g = read_fixture(&dir, "lwpoly-ocs.dxf", &doc);
    assert_close("OCS width", g.width, 30.0, DIM_TOL_MM);
    assert_close("OCS height", g.height, 30.0, DIM_TOL_MM);
    assert_close("OCS net area", g.net_area, 900.0, 0.01);
    let (points, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("LWPOLYLINE primitive");
    assert!(closed, "closed LWPOLYLINE must remain closed");
    assert_eq!(points.len(), 4, "straight LWPOLYLINE vertices");
    assert_close("OCS first vertex x", points[0].x, 0.0, 0.01);
    assert_close("OCS first vertex y", points[0].y, 0.0, 0.01);
    assert_close("OCS second vertex x", points[1].x, 30.0, 0.01);
    assert_close("OCS second vertex y", points[1].y, 0.0, 0.01);

    // (c) Open LWPOLYLINE with bulge -0.25 on its first vertex plus a closing
    // LINE. Chord 40, theta = 4 atan(-0.25) -> radius 42.5, sagitta 5; the arc
    // bows above the chord, so the closed lens area is the circular-segment
    // area (~134.95) and the bbox is 40 x 5.
    let mut doc = base_doc();
    let mut lw = LwPolyline::new();
    lw.add_point_with_bulge(Vector2::new(0.0, 0.0), -0.25);
    lw.add_point(Vector2::new(40.0, 0.0));
    lw.common.layer = "0".to_string();
    doc.add_entity(EntityType::LwPolyline(lw))
        .expect("add open LWPOLYLINE");
    add_line(&mut doc, [40.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
    let g = read_fixture(&dir, "lwpoly-open-bulge.dxf", &doc);
    let theta = 4.0 * (-0.25_f64).atan();
    let r = 40.0 / (2.0 * (theta / 2.0).sin().abs());
    let segment_area = r * r / 2.0 * (theta.abs() - theta.abs().sin());
    assert_close("open bulge width", g.width, 40.0, DIM_TOL_MM);
    assert_close("open bulge height", g.height, 5.0, DIM_TOL_MM);
    assert_close(
        "open bulge area",
        g.net_area,
        segment_area,
        0.005 * segment_area,
    );
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    assert_eq!(
        count_kinds(&g),
        (1, 0, 1),
        "1 closing line + 1 open LWPOLYLINE"
    );
    let (_, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("LWPOLYLINE primitive");
    assert!(!closed, "open LWPOLYLINE must remain open");
}

#[test]
fn synthetic_cubic_spline_with_closing_line_has_analytic_area() {
    let dir = test_tmp_dir("synthetic_cubic_spline_with_closing_line_has_analytic_area");
    let mut doc = base_doc();
    // One cubic Bezier in the WCS XZ plane at y=100: P0=(0,100,0),
    // P1=(0,100,50), P2=(100,100,50), P3=(100,100,0), with non-default
    // extrusion (0,-1,0). SPLINE control points are WCS, so the curve must be
    // the same Bezier as x(t)=300t^2-200t^3, z(t)=150t(1-t), closed by the
    // chord z=0. Area = integral z dx = 3000; max z = 37.5 at t=0.5; bbox
    // (X,Z) = 100 x 37.5. If spline points were treated as OCS, the curve
    // would leave the closing line's plane and fail.
    let mut spline = Spline::from_control_points(
        3,
        vec![
            Vector3::new(0.0, 100.0, 0.0),
            Vector3::new(0.0, 100.0, 50.0),
            Vector3::new(100.0, 100.0, 50.0),
            Vector3::new(100.0, 100.0, 0.0),
        ],
    );
    spline.normal = Vector3::new(0.0, -1.0, 0.0);
    spline.common.layer = "0".to_string();
    doc.add_entity(EntityType::Spline(spline))
        .expect("add SPLINE");
    add_line(&mut doc, [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]);

    let g = read_fixture(&dir, "spline-cubic.dxf", &doc);
    assert_close("spline width", g.width, 100.0, DIM_TOL_MM);
    assert_close("spline height", g.height, 37.5, DIM_TOL_MM);
    assert_close("spline net area", g.net_area, 3000.0, 0.01 * 3000.0);
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    assert_eq!(
        count_kinds(&g),
        (1, 0, 1),
        "1 closing line + 1 spline polyline"
    );
    let (points, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("SPLINE primitive");
    assert!(!closed, "open cubic spline must remain open");
    assert!(
        points.len() > 8,
        "cubic spline must be adaptively tessellated"
    );
    // First/last control points are interpolated exactly at the clamped ends.
    assert_close("spline start x", points.first().unwrap().x, 0.0, 0.01);
    assert_close("spline start y", points.first().unwrap().y, 0.0, 0.01);
    assert_close("spline end x", points.last().unwrap().x, 100.0, 0.01);
    assert_close("spline end y", points.last().unwrap().y, 0.0, 0.01);
}

#[test]
fn synthetic_ellipse_in_xz_plane() {
    let dir = test_tmp_dir("synthetic_ellipse_in_xz_plane");
    let mut doc = base_doc();
    // Full ellipse, WCS centre (50,0,0), major axis (40,0,0), ratio 0.5,
    // extrusion (0,-1,0) -> minor axis = normal x major = +Z, so the ellipse
    // lies in the XZ plane: 80 wide (X) and 40 high (Z).
    let mut ellipse = Ellipse::from_center_axes(
        Vector3::new(50.0, 0.0, 0.0),
        Vector3::new(40.0, 0.0, 0.0),
        0.5,
    );
    ellipse.normal = Vector3::new(0.0, -1.0, 0.0);
    ellipse.common.layer = "0".to_string();
    doc.add_entity(EntityType::Ellipse(ellipse))
        .expect("add ELLIPSE");

    let g = read_fixture(&dir, "ellipse-xz.dxf", &doc);
    assert_close("ellipse width", g.width, 80.0, DIM_TOL_MM);
    assert_close("ellipse height", g.height, 40.0, DIM_TOL_MM);
    assert_close(
        "ellipse net area",
        g.net_area,
        std::f64::consts::PI * 40.0 * 20.0,
        0.005 * 2513.2741,
    );
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    let (points, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("ELLIPSE primitive");
    assert!(closed, "a full ELLIPSE must be a closed polyline");
    assert!(
        points.len() > 32,
        "ellipse must be tessellated, got {} points",
        points.len()
    );
    primitives_inside_bbox(&g).expect("ellipse primitives inside bbox");
}

#[test]
fn synthetic_partial_ellipse_wcs_with_non_default_normal() {
    let dir = test_tmp_dir("synthetic_partial_ellipse_wcs_with_non_default_normal");
    let mut doc = base_doc();
    // Half of an ellipse in the WCS XZ plane at y=100. Centre (50,100,0),
    // major (40,0,0), ratio 0.5, extrusion (0,-1,0) -> minor +Z (20).
    // Parameters 0..pi go from (90,100,0) through the +Z apex (50,100,20) to
    // (10,100,0); the chord (10,100,0)-(90,100,0) closes the shape.
    // Area = pi*40*20/2 = 1256.637; bbox 80 x 20.
    let mut ellipse = Ellipse::from_center_axes(
        Vector3::new(50.0, 100.0, 0.0),
        Vector3::new(40.0, 0.0, 0.0),
        0.5,
    );
    ellipse.normal = Vector3::new(0.0, -1.0, 0.0);
    ellipse.start_parameter = 0.0;
    ellipse.end_parameter = std::f64::consts::PI;
    ellipse.common.layer = "0".to_string();
    doc.add_entity(EntityType::Ellipse(ellipse))
        .expect("add half ELLIPSE");
    add_line(&mut doc, [10.0, 100.0, 0.0], [90.0, 100.0, 0.0]);
    // Small circular hole at WCS (50,100,10), inside the half ellipse, also
    // extruded (0,-1,0): stored OCS centre = (50, 10, -100). This makes the
    // test sensitive to the ellipse normal; a flipped minor axis would move
    // the half-ellipse region away from the hole and lose coplanarity.
    add_circle(&mut doc, [50.0, 10.0, -100.0], 3.0, [0.0, -1.0, 0.0]);

    let g = read_fixture(&dir, "half-ellipse-xz.dxf", &doc);
    assert_close("half-ellipse width", g.width, 80.0, DIM_TOL_MM);
    assert_close("half-ellipse height", g.height, 20.0, DIM_TOL_MM);
    let expected_area = std::f64::consts::PI * 40.0 * 20.0 / 2.0 - std::f64::consts::PI * 9.0;
    assert_close(
        "half-ellipse net area",
        g.net_area,
        expected_area,
        0.005 * expected_area,
    );
    assert_eq!(g.material.interiors().len(), 1, "one circular hole");
    assert_eq!(
        count_kinds(&g),
        (1, 1, 1),
        "1 chord line + 1 circle + 1 half-ellipse polyline"
    );
    let (_, closed) = g
        .primitives
        .iter()
        .find_map(as_polyline)
        .expect("ELLIPSE primitive");
    assert!(!closed, "partial ELLIPSE must be an open polyline");
    primitives_inside_bbox(&g).expect("half-ellipse primitives inside bbox");
}

#[test]
fn synthetic_circle_as_outer_contour_with_reversed_extrusion() {
    let dir = test_tmp_dir("synthetic_circle_as_outer_contour_with_reversed_extrusion");
    let mut doc = base_doc();
    // WCS centre (20,20); extrusion (0,0,-1) stores OCS X=-20. A lone CIRCLE
    // must still form the outer contour, not be skipped as a hole.
    add_circle(&mut doc, [-20.0, 20.0, 0.0], 20.0, [0.0, 0.0, -1.0]);
    let g = read_fixture(&dir, "circle-outer.dxf", &doc);
    assert_close("circle width", g.width, 40.0, DIM_TOL_MM);
    assert_close("circle height", g.height, 40.0, DIM_TOL_MM);
    assert_close(
        "circle net area",
        g.net_area,
        std::f64::consts::PI * 400.0,
        0.005 * 1256.637,
    );
    assert_eq!(g.material.interiors().len(), 0, "no holes");
    assert_eq!(count_kinds(&g), (0, 1, 0), "single CIRCLE");
    let circles = circle_centers(&g);
    assert_eq!(circles.len(), 1);
    assert_close("circle centre x", circles[0].0, 20.0, 0.05);
    assert_close("circle centre y", circles[0].1, 20.0, 0.05);
    assert_close("circle radius", circles[0].2, 20.0, 0.01);
}

#[test]
fn synthetic_annotations_off_layer_zero_are_ignored() {
    let dir = test_tmp_dir("synthetic_annotations_off_layer_zero_are_ignored");
    let mut doc = base_doc();
    add_rect(&mut doc, 0.0, 0.0, 100.0, 50.0);
    add_text(&mut doc, "ANNOTATIONS", [10.0, 10.0, 0.0]);
    let g = read_fixture(&dir, "annotations-off-zero.dxf", &doc);
    assert_close("width", g.width, 100.0, DIM_TOL_MM);
    assert_close("height", g.height, 50.0, DIM_TOL_MM);
    assert_close("net area", g.net_area, 5000.0, 0.01);
    assert_eq!(g.material.interiors().len(), 0);
    assert_eq!(
        count_kinds(&g),
        (4, 0, 0),
        "off-layer TEXT must not become a primitive"
    );
}

// ---------------------------------------------------------------------------
// (3) write_sheet_dxf contract: write a SheetPlan and re-read with acadrust.
// ---------------------------------------------------------------------------

fn make_frame_geometry(dir: &Path) -> (PartGeometry, PartGeometry, PartGeometry) {
    // Big frame 200x200 with one circular hole (r=60 at 100,100), a closed
    // LWPOLYLINE bulge part 40x30, and a small 30x30 rectangle.
    let mut frame = base_doc();
    add_rect(&mut frame, 0.0, 0.0, 200.0, 200.0);
    add_circle(&mut frame, [100.0, 100.0, 0.0], 60.0, [0.0, 0.0, 1.0]);
    let frame_g = read_fixture(dir, "frame.dxf", &frame);

    let mut bulge = base_doc();
    let mut lw = LwPolyline::new();
    lw.add_point(Vector2::new(0.0, 0.0));
    lw.add_point(Vector2::new(40.0, 0.0));
    lw.add_point_with_bulge(Vector2::new(40.0, 20.0), 0.5);
    lw.add_point(Vector2::new(0.0, 20.0));
    lw.is_closed = true;
    lw.common.layer = "0".to_string();
    bulge
        .add_entity(EntityType::LwPolyline(lw))
        .expect("add bulge LWPOLYLINE");
    let bulge_g = read_fixture(dir, "bulge.dxf", &bulge);

    let mut small = base_doc();
    add_rect(&mut small, 0.0, 0.0, 30.0, 30.0);
    add_circle(&mut small, [15.0, 15.0, 0.0], 5.0, [0.0, 0.0, 1.0]);
    let small_g = read_fixture(dir, "small.dxf", &small);

    (frame_g, bulge_g, small_g)
}

fn make_part_spec(name: &str, geometry: PartGeometry, index: usize) -> PartSpec {
    PartSpec {
        source: PathBuf::from(name),
        item: "CONTRACT".to_string(),
        description: name.to_string(),
        material: "S235JR".to_string(),
        source_material: "S235JR".to_string(),
        thickness_mm: 2.0,
        quantity: 1,
        geometry,
        source_sha256: String::new(),
        index,
        orientation_correction_deg: 0.0,
    }
}

fn make_placement(
    spec_index: usize,
    copy_index: usize,
    x: f64,
    y: f64,
    rotation_deg: f64,
    geometry: &PartGeometry,
    inside_hole: bool,
    part_no: usize,
) -> SheetPlacement {
    let polygon = transform_polygon(&geometry.material, x, y, rotation_deg);
    let bbox = bbox_of(&polygon);
    SheetPlacement {
        spec_index,
        copy_index,
        x,
        y,
        rotation_deg,
        mirrored: false,
        polygon,
        bbox,
        inside_hole,
        part_no,
    }
}

fn make_sheet(placements: Vec<SheetPlacement>, width: f64, height: f64) -> SheetPlan {
    SheetPlan {
        material: "S235JR".to_string(),
        thickness_mm: 2.0,
        sheet_index: 0,
        sheet_count: 1,
        width,
        height,
        edge_clearance: 10.0,
        gap_mm: 2.0,
        engine: "contract-test".to_string(),
        placements,
    }
}

fn expected_primitives(sheet: &SheetPlan, specs: &[PartSpec]) -> Vec<CutPrimitive> {
    let mut expected = Vec::new();
    for placement in &sheet.placements {
        let spec = &specs[placement.spec_index];
        for primitive in &spec.geometry.primitives {
            expected.push(primitive.transform_mirrored(
                placement.x,
                placement.y,
                placement.rotation_deg,
                placement.mirrored,
            ));
        }
    }
    expected
}

/// Re-open the DXF written by `write_sheet_dxf` with acadrust directly and
/// verify units, layer, entity count, primitive kinds, coordinates/radius and
/// polyline closed flags against the expected transformed primitives.
fn verify_written_sheet(
    path: &Path,
    sheet: &SheetPlan,
    specs: &[PartSpec],
    stock_border: StockBorderMode,
) {
    let expected = expected_primitives(sheet, specs);
    assert!(!expected.is_empty(), "test sheet must have geometry");
    let expected_total = expected.len() + usize::from(stock_border.layer().is_some());
    let doc = read_doc(path);
    assert_eq!(
        doc.header.insertion_units, 4,
        "written sheet must be $INSUNITS=4 mm"
    );
    assert_eq!(doc.header.measurement, 1, "written sheet must be metric");

    let actual: Vec<&EntityType> = doc.model_space_entities().collect();
    assert_eq!(
        actual.len(),
        expected_total,
        "written sheet entity count differs from primitives plus stock outline"
    );
    assert_eq!(
        doc.entities().count(),
        expected_total,
        "flat document entity count differs from primitives plus stock outline"
    );

    for (index, (entity, primitive)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            entity.common().layer,
            "0",
            "entity #{index} must be on layer 0"
        );
        match (entity, primitive) {
            (EntityType::Line(line), CutPrimitive::Line { start, end }) => {
                assert_close(
                    &format!("entity #{index} line start x"),
                    line.start.x,
                    start.x,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} line start y"),
                    line.start.y,
                    start.y,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} line end x"),
                    line.end.x,
                    end.x,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} line end y"),
                    line.end.y,
                    end.y,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} line start z"),
                    line.start.z,
                    0.0,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} line end z"),
                    line.end.z,
                    0.0,
                    COORD_TOL,
                );
            }
            (EntityType::Circle(circle), CutPrimitive::Circle { center, radius }) => {
                assert_close(
                    &format!("entity #{index} circle centre x"),
                    circle.center.x,
                    center.x,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} circle centre y"),
                    circle.center.y,
                    center.y,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} circle centre z"),
                    circle.center.z,
                    0.0,
                    COORD_TOL,
                );
                assert_close(
                    &format!("entity #{index} circle radius"),
                    circle.radius,
                    *radius,
                    COORD_TOL,
                );
            }
            (EntityType::LwPolyline(lw), CutPrimitive::Polyline { points, closed }) => {
                assert_eq!(
                    lw.is_closed, *closed,
                    "entity #{index} closed flag mismatch"
                );
                assert_eq!(
                    lw.vertices.len(),
                    points.len(),
                    "entity #{index} vertex count mismatch"
                );
                for (v, p) in lw.vertices.iter().zip(points.iter()) {
                    assert_close(
                        &format!("entity #{index} polyline x"),
                        v.location.x,
                        p.x,
                        COORD_TOL,
                    );
                    assert_close(
                        &format!("entity #{index} polyline y"),
                        v.location.y,
                        p.y,
                        COORD_TOL,
                    );
                    assert_close(
                        &format!("entity #{index} polyline bulge"),
                        v.bulge,
                        0.0,
                        COORD_TOL,
                    );
                }
                assert_close(
                    &format!("entity #{index} polyline elevation"),
                    lw.elevation,
                    0.0,
                    COORD_TOL,
                );
            }
            (EntityType::LwPolyline(_), CutPrimitive::Line { .. })
            | (EntityType::LwPolyline(_), CutPrimitive::Circle { .. })
            | (EntityType::Line(_), CutPrimitive::Polyline { .. })
            | (EntityType::Line(_), CutPrimitive::Circle { .. })
            | (EntityType::Circle(_), CutPrimitive::Line { .. })
            | (EntityType::Circle(_), CutPrimitive::Polyline { .. }) => {
                panic!("entity #{index}: DXF entity kind does not match expected primitive kind")
            }
            (other, primitive) => {
                panic!(
                    "entity #{index}: unexpected DXF entity {other:?} for primitive {primitive:?}"
                )
            }
        }
    }

    if let Some(layer) = stock_border.layer() {
        let border = actual[expected.len()];
        assert_eq!(
            border.common().layer,
            layer,
            "stock outline must be on layer {layer}"
        );
        let EntityType::LwPolyline(lw) = border else {
            panic!("stock outline must be a closed LWPOLYLINE, got {border:?}");
        };
        assert!(lw.is_closed, "stock outline must be closed");
        assert_eq!(
            lw.vertices.len(),
            4,
            "stock outline must have exactly four corners"
        );
        assert_close("stock outline elevation", lw.elevation, 0.0, COORD_TOL);
        assert_close("stock outline normal x", lw.normal.x, 0.0, COORD_TOL);
        assert_close("stock outline normal y", lw.normal.y, 0.0, COORD_TOL);
        assert_close("stock outline normal z", lw.normal.z, 1.0, COORD_TOL);
        let corners = [
            (0.0, 0.0),
            (sheet.width, 0.0),
            (sheet.width, sheet.height),
            (0.0, sheet.height),
        ];
        for (index, (vertex, (x, y))) in lw.vertices.iter().zip(corners).enumerate() {
            assert_close(
                &format!("stock outline corner #{index} x"),
                vertex.location.x,
                x,
                COORD_TOL,
            );
            assert_close(
                &format!("stock outline corner #{index} y"),
                vertex.location.y,
                y,
                COORD_TOL,
            );
            assert_close(
                &format!("stock outline corner #{index} bulge"),
                vertex.bulge,
                0.0,
                COORD_TOL,
            );
        }
    }
}

#[test]
fn write_sheet_single_part_roundtrip() {
    let dir = test_tmp_dir("write_sheet_single_part_roundtrip");
    let (frame_geom, _, _) = make_frame_geometry(&dir);
    assert_eq!(
        frame_geom.material.interiors().len(),
        1,
        "frame has one hole"
    );
    assert_eq!(
        count_kinds(&frame_geom),
        (4, 1, 0),
        "frame 4 lines + 1 circle"
    );
    let specs = vec![make_part_spec("frame.dxf", frame_geom, 0)];
    let placement = make_placement(0, 0, 20.0, 20.0, 0.0, &specs[0].geometry, false, 1);
    let sheet = make_sheet(vec![placement], 300.0, 300.0);

    let out = dir.join("sheet-single.dxf");
    let written = write_sheet_dxf(&sheet, &specs, &out, StockBorderMode::Cut)
        .expect("write single-part sheet");
    assert_eq!(
        written, 6,
        "frame writes 5 primitives + 1 cut stock outline"
    );
    verify_written_sheet(&out, &sheet, &specs, StockBorderMode::Cut);
}

#[test]
fn write_sheet_multiple_parts_rotated_and_nested_in_hole() {
    let dir = test_tmp_dir("write_sheet_multiple_parts_rotated_and_nested_in_hole");
    let (frame_geom, bulge_geom, small_geom) = make_frame_geometry(&dir);
    assert_eq!(
        count_kinds(&bulge_geom),
        (0, 0, 1),
        "bulge part is one closed polyline"
    );
    assert_eq!(
        count_kinds(&small_geom),
        (4, 1, 0),
        "small part is four lines + one circle"
    );
    let specs = vec![
        make_part_spec("frame.dxf", frame_geom, 0),
        make_part_spec("bulge.dxf", bulge_geom, 1),
        make_part_spec("small.dxf", small_geom, 2),
    ];

    // Frame at (10,10): its circular hole then has centre (110,110), radius 60.
    let frame = make_placement(0, 0, 10.0, 10.0, 0.0, &specs[0].geometry, false, 1);
    // Rotated closed LWPOLYLINE part placed inside that hole. Its 40x30 bbox
    // rotated 30 degrees and translated to (85,85) remains inside r=60.
    let nested = make_placement(1, 0, 85.0, 85.0, 30.0, &specs[1].geometry, true, 2);
    // Separate rotated part, clear of the frame (rotated 90 deg about local origin).
    let rotated = make_placement(2, 0, 245.0, 20.0, 90.0, &specs[2].geometry, false, 3);
    assert!(nested.inside_hole, "nested placement metadata");
    assert!(!frame.inside_hole && !rotated.inside_hole);

    // Prove the nested placement's transformed material polygon really lies
    // inside the frame's transformed hole (not merely in its bbox).
    let hole_ring = specs[0]
        .geometry
        .material
        .interiors()
        .first()
        .expect("frame has a hole")
        .clone();
    let hole = transform_polygon(
        &GeoPolygon::new(hole_ring, vec![]),
        frame.x,
        frame.y,
        frame.rotation_deg,
    );
    for coord in &nested.polygon.exterior().0 {
        assert!(
            hole.contains(&GeoPoint::new(coord.x, coord.y)),
            "nested placement point ({:.3}, {:.3}) is outside the frame hole",
            coord.x,
            coord.y
        );
    }

    let sheet = make_sheet(vec![frame, nested, rotated], 300.0, 300.0);
    let out = dir.join("sheet-multi.dxf");
    let written = write_sheet_dxf(&sheet, &specs, &out, StockBorderMode::Cut)
        .expect("write multi-part sheet");
    // 5 frame primitives + 1 closed LWPOLYLINE + 5 rotated small primitives
    // (4 lines + 1 circle).
    assert_eq!(
        written, 12,
        "multi-part sheet primitives + 1 cut stock outline"
    );
    let expected = expected_primitives(&sheet, &specs);
    assert_eq!(expected.len(), 11);
    assert!(
        expected
            .iter()
            .any(|p| matches!(p, CutPrimitive::Polyline { closed: true, .. })),
        "the closed nested LWPOLYLINE must be written as a closed polyline"
    );
    assert_eq!(
        expected
            .iter()
            .filter(|p| matches!(p, CutPrimitive::Line { .. }))
            .count(),
        8,
        "frame 4 lines + small 4 lines"
    );
    assert_eq!(
        expected
            .iter()
            .filter(|p| matches!(p, CutPrimitive::Circle { .. }))
            .count(),
        2,
        "frame hole circle + rotated small hole circle"
    );
    verify_written_sheet(&out, &sheet, &specs, StockBorderMode::Cut);
}

#[test]
fn stock_outline_modes_reference_and_none() {
    let dir = test_tmp_dir("stock_outline_modes_reference_and_none");
    let (frame_geom, _, _) = make_frame_geometry(&dir);
    let specs = vec![make_part_spec("frame.dxf", frame_geom, 0)];
    let placement = make_placement(0, 0, 20.0, 20.0, 0.0, &specs[0].geometry, false, 1);
    let sheet = make_sheet(vec![placement], 1500.0, 3000.0);

    let reference_path = dir.join("sheet-reference.dxf");
    let written = write_sheet_dxf(&sheet, &specs, &reference_path, StockBorderMode::Reference)
        .expect("write sheet with reference stock outline");
    assert_eq!(
        written, 6,
        "frame 5 primitives + 1 reference stock outline on layer STOCK"
    );
    verify_written_sheet(&reference_path, &sheet, &specs, StockBorderMode::Reference);
    let doc = read_doc(&reference_path);
    let on_stock = doc
        .model_space_entities()
        .filter(|entity| entity.common().layer == "STOCK")
        .count();
    assert_eq!(on_stock, 1, "reference outline is the only STOCK entity");

    let none_path = dir.join("sheet-none.dxf");
    let written = write_sheet_dxf(&sheet, &specs, &none_path, StockBorderMode::None)
        .expect("write sheet without stock outline");
    assert_eq!(written, 5, "frame writes 5 primitives and no stock outline");
    verify_written_sheet(&none_path, &sheet, &specs, StockBorderMode::None);
    let doc = read_doc(&none_path);
    assert!(
        doc.model_space_entities()
            .all(|entity| entity.common().layer == "0"),
        "without a stock outline every entity stays on layer 0"
    );
}

#[test]
fn write_sheet_applies_mirrored_placement_geometry() {
    let dir = test_tmp_dir("write_sheet_applies_mirrored_placement_geometry");
    let (_, bulge_geom, _) = make_frame_geometry(&dir);
    let specs = vec![make_part_spec("bulge.dxf", bulge_geom, 0)];
    let mut placement = make_placement(0, 0, 50.0, 50.0, 90.0, &specs[0].geometry, false, 1);
    placement.mirrored = true;
    let sheet = make_sheet(vec![placement], 300.0, 300.0);
    let expected = expected_primitives(&sheet, &specs);
    let unmirrored = specs[0].geometry.primitives[0].transform(50.0, 50.0, 90.0);
    assert_ne!(expected[0], unmirrored, "mirrored geometry must differ");

    let out = dir.join("sheet-mirrored.dxf");
    let written =
        write_sheet_dxf(&sheet, &specs, &out, StockBorderMode::Cut).expect("write mirrored sheet");
    assert_eq!(
        written, 2,
        "one mirrored bulge primitive plus the cut stock outline"
    );
    verify_written_sheet(&out, &sheet, &specs, StockBorderMode::Cut);
}

// ---------------------------------------------------------------------------
// (4) Failure contracts: malformed/unsupported input must return Err.
// ---------------------------------------------------------------------------

#[test]
fn missing_millimetre_units_returns_input_error() {
    let dir = test_tmp_dir("missing_millimetre_units_returns_input_error");
    let mut doc = base_doc();
    doc.header.insertion_units = 0; // unitless; $INSUNITS=4 is required
    add_rect(&mut doc, 0.0, 0.0, 100.0, 50.0);
    let path = dir.join("unitless.dxf");
    write_doc(&doc, &path);
    let err = read_part_geometry(&path).expect_err("unitless DXF must be rejected");
    assert!(
        matches!(err, LaserNestError::Input(_)),
        "expected Input error, got {err:?}"
    );
    let message = err.to_string();
    assert!(
        message.contains("INSUNITS") && message.contains("millimetres"),
        "unit error message should name $INSUNITS/units: {message}"
    );
}

#[test]
fn unsupported_cut_entity_on_layer_zero_returns_error() {
    let dir = test_tmp_dir("unsupported_cut_entity_on_layer_zero_returns_error");
    let mut doc = base_doc();
    add_rect(&mut doc, 0.0, 0.0, 100.0, 50.0);
    add_text(&mut doc, "0", [10.0, 10.0, 0.0]); // TEXT is not a cut entity
    let path = dir.join("unsupported-text.dxf");
    write_doc(&doc, &path);
    let err = read_part_geometry(&path).expect_err("TEXT on layer 0 must be rejected");
    assert!(
        matches!(err, LaserNestError::Geometry(_)),
        "expected Geometry error, got {err:?}"
    );
    let message = err.to_string();
    assert!(
        message.contains("Unsupported cut entity TEXT"),
        "unsupported-entity error should name TEXT: {message}"
    );
}

#[test]
fn unsupported_point_on_layer_zero_names_the_entity() {
    let dir = test_tmp_dir("unsupported_point_on_layer_zero_names_the_entity");
    let mut doc = base_doc();
    add_rect(&mut doc, 0.0, 0.0, 100.0, 50.0);
    let mut point = Point::at(Vector3::new(10.0, 10.0, 0.0));
    point.common.layer = "0".to_string();
    doc.add_entity(EntityType::Point(point)).expect("add POINT");
    let path = dir.join("unsupported-point.dxf");
    write_doc(&doc, &path);
    let err = read_part_geometry(&path).expect_err("POINT on layer 0 must be rejected");
    assert!(
        matches!(err, LaserNestError::Geometry(_)),
        "expected Geometry error, got {err:?}"
    );
    let message = err.to_string();
    assert!(
        message.contains("Unsupported cut entity POINT"),
        "unsupported-entity error should name POINT, not a generic fallback: {message}"
    );
}

#[test]
fn open_contour_returns_error() {
    let dir = test_tmp_dir("open_contour_returns_error");
    let mut doc = base_doc();
    // Three sides of a 100x50 rectangle: not a closed outer contour.
    add_line(&mut doc, [0.0, 0.0, 0.0], [100.0, 0.0, 0.0]);
    add_line(&mut doc, [100.0, 0.0, 0.0], [100.0, 50.0, 0.0]);
    add_line(&mut doc, [100.0, 50.0, 0.0], [0.0, 50.0, 0.0]);
    let path = dir.join("open.dxf");
    write_doc(&doc, &path);
    let err = read_part_geometry(&path).expect_err("open contour must be rejected");
    assert!(
        matches!(err, LaserNestError::Geometry(_)),
        "expected Geometry error, got {err:?}"
    );
    let message = err.to_string().to_lowercase();
    assert!(
        message.contains("closed") || message.contains("contour"),
        "open-contour error should mention the contour: {message}"
    );
}

#[test]
fn no_cut_geometry_on_layer_zero_returns_error() {
    let dir = test_tmp_dir("no_cut_geometry_on_layer_zero_returns_error");
    let mut doc = base_doc();
    // A valid closed shape, but not on the cut layer.
    let mut line = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
    line.common.layer = "ANNOTATIONS".to_string();
    doc.add_entity(EntityType::Line(line))
        .expect("add off-layer LINE");
    let path = dir.join("no-cut-geometry.dxf");
    write_doc(&doc, &path);
    let err = read_part_geometry(&path).expect_err("no layer-0 geometry must be rejected");
    assert!(
        matches!(err, LaserNestError::Geometry(_)),
        "expected Geometry error, got {err:?}"
    );
    assert!(
        err.to_string().to_lowercase().contains("no cut geometry"),
        "empty-layer error should say no cut geometry: {err}"
    );
}

// ---------------------------------------------------------------------------
// Small assertion helpers.
// ---------------------------------------------------------------------------

#[track_caller]
fn assert_close(context: &str, actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{context}: actual {actual}, expected {expected}, |delta| {} > tolerance {tolerance}",
        (actual - expected).abs()
    );
}

fn count_kinds(geometry: &PartGeometry) -> (usize, usize, usize) {
    let mut lines = 0;
    let mut circles = 0;
    let mut polylines = 0;
    for primitive in &geometry.primitives {
        match primitive {
            CutPrimitive::Line { .. } => lines += 1,
            CutPrimitive::Circle { .. } => circles += 1,
            CutPrimitive::Polyline { .. } => polylines += 1,
        }
    }
    (lines, circles, polylines)
}

fn as_polyline(primitive: &CutPrimitive) -> Option<(&[lasernest::model::Pt], bool)> {
    match primitive {
        CutPrimitive::Polyline { points, closed } => Some((points.as_slice(), *closed)),
        _ => None,
    }
}

fn circle_centers(geometry: &PartGeometry) -> Vec<(f64, f64, f64)> {
    let mut circles: Vec<(f64, f64, f64)> = geometry
        .primitives
        .iter()
        .filter_map(|p| match p {
            CutPrimitive::Circle { center, radius } => Some((center.x, center.y, *radius)),
            _ => None,
        })
        .collect();
    circles.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    circles
}

fn assert_circle_set(actual: &[(f64, f64, f64)], expected: &[(f64, f64, f64)], context: &str) {
    let mut expected_sorted = expected.to_vec();
    expected_sorted.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
    });
    assert_eq!(
        actual.len(),
        expected_sorted.len(),
        "{context}: circle count mismatch; actual {actual:?}"
    );
    for (i, (a, e)) in actual.iter().zip(expected_sorted.iter()).enumerate() {
        assert_close(&format!("{context} circle #{i} x"), a.0, e.0, 0.05);
        assert_close(&format!("{context} circle #{i} y"), a.1, e.1, 0.05);
        assert_close(&format!("{context} circle #{i} radius"), a.2, e.2, 0.05);
    }
}
