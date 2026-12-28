//! Integration tests for `lasernest::render::render_previews`.
//!
//! A synthetic `LayoutResult` covers multiple material/thickness groups and sheets, multiple
//! parts, a part nested in a host's cutout (`inside_hole` + orange outline) and a source spec
//! flagged `has_nested_islands` (summary warning). Files are written under
//! `target/render-tests/<case>/` so they can be inspected after a test run.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use geo::{Area, LineString, Polygon};
use lasernest::model::{
    Effort, GroupSummary, LayoutConfig, LayoutMetrics, LayoutResult, PartGeometry, PartSpec,
    SheetPlacement, SheetPlan, StockBorderMode,
};
use lasernest::render::{
    render_previews, PreviewPageInfo, PREVIEW_PAGE_HEIGHT, PREVIEW_PAGE_WIDTH,
};

// ---------------------------------------------------------------------------------------------
// Synthetic data
// ---------------------------------------------------------------------------------------------

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon<f64> {
    Polygon::new(
        LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]),
        Vec::new(),
    )
}

fn rect_with_hole(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    hx0: f64,
    hy0: f64,
    hx1: f64,
    hy1: f64,
) -> Polygon<f64> {
    Polygon::new(
        LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]),
        vec![LineString::from(vec![
            (hx0, hy0),
            (hx1, hy0),
            (hx1, hy1),
            (hx0, hy1),
        ])],
    )
}

fn geometry(
    material: Polygon<f64>,
    silhouette: Polygon<f64>,
    width: f64,
    height: f64,
    nested_islands: bool,
) -> PartGeometry {
    let net_area = material.unsigned_area();
    PartGeometry {
        material,
        silhouette,
        net_area,
        width,
        height,
        primitives: Vec::new(),
        has_nested_islands: nested_islands,
    }
}

#[allow(clippy::too_many_arguments)]
fn part(
    index: usize,
    item: &str,
    description: &str,
    material: &str,
    thickness_mm: f64,
    quantity: usize,
    geometry: PartGeometry,
) -> PartSpec {
    let source = format!("{item}_{description}_2mm_{material}_{quantity}stk.dxf").replace(' ', "_");
    PartSpec {
        source: PathBuf::from(&source),
        item: item.to_owned(),
        description: description.to_owned(),
        material: material.to_owned(),
        source_material: material.to_owned(),
        thickness_mm,
        quantity,
        geometry,
        source_sha256: "a".repeat(64),
        index,
        orientation_correction_deg: 0.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn placement(
    spec_index: usize,
    copy_index: usize,
    x: f64,
    y: f64,
    polygon: Polygon<f64>,
    bbox: [f64; 4],
    inside_hole: bool,
    part_no: usize,
) -> SheetPlacement {
    SheetPlacement {
        spec_index,
        copy_index,
        x,
        y,
        rotation_deg: 0.0,
        mirrored: false,
        polygon,
        bbox,
        inside_hole,
        part_no,
    }
}

fn config() -> LayoutConfig {
    LayoutConfig {
        stock_width: 1500.0,
        stock_length: 3000.0,
        edge_clearance: 10.0,
        gap_multiplier: 1.0,
        allow_hole_nesting: true,
        allow_mirror: true,
        rotations: 4,
        effort: Effort::Balanced,
    }
}

fn group_summary(
    material: &str,
    thickness_mm: f64,
    sheets: &[&SheetPlan],
    engine: &str,
    elapsed_s: f64,
    nested_parts: usize,
    notes: &str,
) -> GroupSummary {
    GroupSummary {
        material: material.to_owned(),
        thickness_mm,
        pieces: sheets.iter().map(|sheet| sheet.placements.len()).sum(),
        sheets: sheets.len(),
        net_area: sheets.iter().map(|sheet| sheet.parts_area()).sum(),
        stock_area: sheets.iter().map(|sheet| sheet.sheet_area()).sum(),
        engine: engine.to_owned(),
        elapsed_s,
        nested_parts,
        notes: notes.to_owned(),
    }
}

/// Three sheets, two material groups, six parts on sheet 1 (including a part in a cutout and a
/// nested-island source), two on sheet 2 and two on sheet 3.
fn synthetic_result() -> LayoutResult {
    let s235 = "S235JR";
    let dx51d = "DX51D+Z275";

    let specs = vec![
        // 0: host plate 600 x 500 with a 220 x 220 cutout at (190, 140).
        part(
            0,
            "10019",
            "Sideplade v. Askeudløb",
            s235,
            2.0,
            1,
            geometry(
                rect_with_hole(0.0, 0.0, 600.0, 500.0, 190.0, 140.0, 410.0, 360.0),
                rect(0.0, 0.0, 600.0, 500.0),
                600.0,
                500.0,
                false,
            ),
        ),
        // 1: small bracket that fits inside the host cutout (part-in-hole nesting).
        part(
            1,
            "10088",
            "Nested bracket",
            s235,
            2.0,
            1,
            geometry(
                rect(0.0, 0.0, 140.0, 140.0),
                rect(0.0, 0.0, 140.0, 140.0),
                140.0,
                140.0,
                false,
            ),
        ),
        // 2: clamp plate, five copies across two sheets.
        part(
            2,
            "10228",
            "Strammebånd f. tryktank",
            s235,
            2.0,
            5,
            geometry(
                rect(0.0, 0.0, 300.0, 200.0),
                rect(0.0, 0.0, 300.0, 200.0),
                300.0,
                200.0,
                false,
            ),
        ),
        // 3: source with nested cut islands (concentric contours inside a cutout); summary warning.
        part(
            3,
            "20001",
            "Island ring",
            s235,
            2.0,
            1,
            geometry(
                rect_with_hole(0.0, 0.0, 120.0, 120.0, 40.0, 40.0, 80.0, 80.0),
                rect(0.0, 0.0, 120.0, 120.0),
                120.0,
                120.0,
                true,
            ),
        ),
        // 4: cover plate for the second material group.
        part(
            4,
            "10300",
            "Cover plate",
            dx51d,
            1.0,
            2,
            geometry(
                rect(0.0, 0.0, 500.0, 300.0),
                rect(0.0, 0.0, 500.0, 300.0),
                500.0,
                300.0,
                false,
            ),
        ),
    ];

    let sheet1 = SheetPlan {
        material: s235.to_owned(),
        thickness_mm: 2.0,
        sheet_index: 1,
        sheet_count: 2,
        width: 1500.0,
        height: 3000.0,
        edge_clearance: 10.0,
        gap_mm: 2.0,
        engine: "true-shape (NFP)".to_owned(),
        placements: vec![
            placement(
                0,
                1,
                150.0,
                150.0,
                rect_with_hole(150.0, 150.0, 750.0, 650.0, 340.0, 290.0, 560.0, 510.0),
                [150.0, 150.0, 750.0, 650.0],
                false,
                1,
            ),
            // 140 x 140 bracket wholly inside the host cutout (40 mm clearance on every side).
            placement(
                1,
                1,
                380.0,
                320.0,
                rect(380.0, 320.0, 520.0, 460.0),
                [380.0, 320.0, 520.0, 460.0],
                true,
                2,
            ),
            placement(
                2,
                1,
                100.0,
                800.0,
                rect(100.0, 800.0, 400.0, 1000.0),
                [100.0, 800.0, 400.0, 1000.0],
                false,
                3,
            ),
            placement(
                2,
                2,
                450.0,
                800.0,
                rect(450.0, 800.0, 750.0, 1000.0),
                [450.0, 800.0, 750.0, 1000.0],
                false,
                4,
            ),
            placement(
                2,
                3,
                800.0,
                800.0,
                rect(800.0, 800.0, 1100.0, 1000.0),
                [800.0, 800.0, 1100.0, 1000.0],
                false,
                5,
            ),
            placement(
                3,
                1,
                1200.0,
                120.0,
                rect_with_hole(1200.0, 120.0, 1320.0, 240.0, 1240.0, 160.0, 1280.0, 200.0),
                [1200.0, 120.0, 1320.0, 240.0],
                false,
                6,
            ),
        ],
    };

    let sheet2 = SheetPlan {
        material: s235.to_owned(),
        thickness_mm: 2.0,
        sheet_index: 2,
        sheet_count: 2,
        width: 1500.0,
        height: 3000.0,
        edge_clearance: 10.0,
        gap_mm: 2.0,
        engine: "true-shape (BLF)".to_owned(),
        placements: vec![
            placement(
                2,
                4,
                100.0,
                100.0,
                rect(100.0, 100.0, 400.0, 300.0),
                [100.0, 100.0, 400.0, 300.0],
                false,
                1,
            ),
            placement(
                2,
                5,
                450.0,
                100.0,
                rect(450.0, 100.0, 750.0, 300.0),
                [450.0, 100.0, 750.0, 300.0],
                false,
                2,
            ),
        ],
    };

    let sheet3 = SheetPlan {
        material: dx51d.to_owned(),
        thickness_mm: 1.0,
        sheet_index: 1,
        sheet_count: 1,
        width: 1500.0,
        height: 3000.0,
        edge_clearance: 10.0,
        gap_mm: 1.0,
        engine: "envelope".to_owned(),
        placements: vec![
            placement(
                4,
                1,
                100.0,
                100.0,
                rect(100.0, 100.0, 600.0, 400.0),
                [100.0, 100.0, 600.0, 400.0],
                false,
                1,
            ),
            placement(
                4,
                2,
                650.0,
                100.0,
                rect(650.0, 100.0, 1150.0, 400.0),
                [650.0, 100.0, 1150.0, 400.0],
                false,
                2,
            ),
        ],
    };

    let groups = vec![
        group_summary(
            s235,
            2.0,
            &[&sheet1, &sheet2],
            "true-shape (NFP)",
            1.92,
            1,
            "True-shape NFP; sheet 02 fell back to bottom-left fill.",
        ),
        group_summary(dx51d, 1.0, &[&sheet3], "envelope", 0.12, 0, ""),
    ];

    let sheets = vec![sheet1, sheet2, sheet3];

    LayoutResult {
        config: config(),
        source_folder: PathBuf::from(r"C:\synthetic\PDMFABEXPORT"),
        output_folder: PathBuf::from(r"C:\synthetic\out"),
        specs,
        sheets,
        groups,
        metrics: LayoutMetrics {
            min_clearance_mm: Some(4.0),
            min_edge_margin_mm: Some(0.5),
            nested_parts: 1,
            nested_island_files: vec!["20001_Island_ring_2mm_S235JR_1stk.dxf".to_owned()],
        },
        elapsed_s: 2.84,
    }
}

/// A tiny layout (one sheet, one part) for byte-determinism checks.
fn tiny_result() -> LayoutResult {
    let spec = part(
        0,
        "10019",
        "Sideplade",
        "S235JR",
        2.0,
        1,
        geometry(
            rect(0.0, 0.0, 300.0, 200.0),
            rect(0.0, 0.0, 300.0, 200.0),
            300.0,
            200.0,
            false,
        ),
    );
    let sheet = SheetPlan {
        material: "S235JR".to_owned(),
        thickness_mm: 2.0,
        sheet_index: 1,
        sheet_count: 1,
        width: 1500.0,
        height: 3000.0,
        edge_clearance: 10.0,
        gap_mm: 2.0,
        engine: "envelope".to_owned(),
        placements: vec![placement(
            0,
            1,
            100.0,
            100.0,
            rect(100.0, 100.0, 400.0, 300.0),
            [100.0, 100.0, 400.0, 300.0],
            false,
            1,
        )],
    };
    let groups = vec![group_summary(
        "S235JR",
        2.0,
        &[&sheet],
        "envelope",
        0.01,
        0,
        "",
    )];
    LayoutResult {
        config: config(),
        source_folder: PathBuf::from(r"C:\synthetic\PDMFABEXPORT"),
        output_folder: PathBuf::from(r"C:\synthetic\out"),
        specs: vec![spec],
        sheets: vec![sheet],
        groups,
        metrics: LayoutMetrics {
            min_clearance_mm: Some(10.0),
            min_edge_margin_mm: Some(5.0),
            nested_parts: 0,
            nested_island_files: Vec::new(),
        },
        elapsed_s: 0.05,
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// Stable evidence directory under `target/render-tests/<name>` (cleared before each test).
fn fresh_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("render-tests")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create test output folder");
    dir
}

fn png_names(previews_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(previews_dir)
        .expect("read previews dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.to_ascii_lowercase().ends_with(".png"))
        .collect();
    names.sort();
    names
}

fn check_png(path: &Path) {
    let image =
        image::open(path).unwrap_or_else(|error| panic!("decode {}: {error}", path.display()));
    assert_eq!(
        (image.width(), image.height()),
        (PREVIEW_PAGE_WIDTH, PREVIEW_PAGE_HEIGHT),
        "{} dimensions",
        path.display()
    );
    assert!(
        matches!(image.color(), image::ColorType::Rgb8),
        "{} is RGB8",
        path.display()
    );

    // The page must actually contain drawn content, not just the background colour.
    let rgb = image.to_rgb8();
    let mut colors: HashSet<[u8; 3]> = HashSet::new();
    for y in (0..rgb.height()).step_by(31) {
        for x in (0..rgb.width()).step_by(37) {
            colors.insert(rgb.get_pixel(x, y).0);
        }
    }
    assert!(
        colors.len() > 12,
        "{} looks blank (only {} sampled colours)",
        path.display(),
        colors.len()
    );
}

/// Structural vector-PDF validation without an external parser: header/EOF, page count, page
/// tree count, media boxes, embedded fonts with ToUnicode maps, no raster image XObjects, and
/// every in-use xref entry pointing at the right `N 0 obj` header.
fn check_pdf(bytes: &[u8], expected_pages: usize) {
    assert!(bytes.starts_with(b"%PDF-"), "missing %PDF header");
    let text = String::from_utf8_lossy(bytes);
    assert!(text.trim_end().ends_with("%%EOF"), "missing %%EOF");
    assert!(
        text.contains(&format!("/Count {expected_pages}")),
        "page tree count should be {expected_pages}"
    );
    let page_nodes = text.matches("/Type /Pages").count();
    let page_objects = text.matches("/Type /Page").count();
    assert_eq!(page_nodes, 1, "exactly one /Type /Pages node");
    assert_eq!(
        page_objects - page_nodes,
        expected_pages,
        "expected {expected_pages} /Type /Page objects"
    );
    assert_eq!(
        text.matches("/Subtype /Image").count(),
        0,
        "vector report must not contain raster image XObjects"
    );
    assert!(
        text.matches("/Subtype /Form").count() >= expected_pages,
        "one vector form XObject per SVG page"
    );
    assert!(
        text.matches("/Type /Font").count() >= expected_pages,
        "embedded fonts are required for real PDF text"
    );
    assert!(
        text.matches("/ToUnicode").count() >= expected_pages,
        "text needs ToUnicode maps for extraction/search"
    );
    assert!(text.contains("/MediaBox [0 0 720 1008]"), "page media box");
    assert!(
        text.contains("/Title (LaserNest report)"),
        "document info title"
    );
    assert!(text.contains("/Root 1 0 R"), "trailer root");

    // Validate the classic xref table: every in-use entry must point at "<id> 0 obj".
    let startxref_at = text.rfind("startxref").expect("startxref");
    let after = text[startxref_at + "startxref".len()..].trim_start();
    let xref_offset: usize = after
        .split_whitespace()
        .next()
        .expect("startxref offset")
        .parse()
        .expect("numeric startxref offset");
    assert!(xref_offset < bytes.len(), "startxref offset out of range");
    assert!(
        bytes[xref_offset..].starts_with(b"xref"),
        "startxref must point at the xref table"
    );
    let xref = std::str::from_utf8(&bytes[xref_offset..]).expect("xref table is ASCII");
    let mut lines = xref.lines();
    assert_eq!(lines.next().expect("xref keyword").trim(), "xref");
    let mut header = lines
        .next()
        .expect("xref subsection header")
        .split_whitespace();
    let first: usize = header
        .next()
        .expect("first object id")
        .parse()
        .expect("first id");
    let count: usize = header
        .next()
        .expect("xref entry count")
        .parse()
        .expect("count");
    assert_eq!(first, 0, "xref subsection starts at object 0");
    assert!(count >= 1 + 3 + 2 * expected_pages, "xref entry count");
    assert!(
        text.contains(&format!("/Size {count}")),
        "trailer size matches xref count"
    );
    for index in 0..count {
        let entry = lines.next().expect("xref entry").trim();
        let mut fields = entry.split_whitespace();
        let offset: usize = fields
            .next()
            .expect("xref offset")
            .parse()
            .expect("numeric offset");
        let generation: usize = fields
            .next()
            .expect("generation")
            .parse()
            .expect("generation");
        let kind = fields.next().expect("in-use flag");
        let object_id = first + index;
        if kind == "f" {
            assert_eq!(object_id, 0, "only object 0 is free");
            assert_eq!(generation, 65535, "free object generation");
            continue;
        }
        assert_eq!(generation, 0, "in-use object generation");
        let expected = format!("{object_id} 0 obj");
        assert!(
            bytes[offset..].starts_with(expected.as_bytes()),
            "xref entry for object {object_id} points at {:?}",
            String::from_utf8_lossy(
                &bytes[offset..offset + expected.len().min(bytes.len() - offset)]
            )
        );
    }
    assert_eq!(
        text.matches("720 0 0 1008 0 0 cm").count(),
        expected_pages,
        "every page must scale its 1 x 1 pt SVG form XObject to the full 720 x 1008 pt page"
    );
}

fn all_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .expect("read dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(&path).expect("read file"))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[test]
fn render_previews_writes_summary_sheet_pngs_pdf_and_index() {
    let result = synthetic_result();
    let out = fresh_dir("synthetic");
    let previews = out.join("previews");
    let pdf_path = out.join("LaserNest_Preview.pdf");

    let infos: Vec<PreviewPageInfo> =
        render_previews(&result, &previews, &pdf_path, StockBorderMode::Cut)
            .expect("render previews");
    assert_eq!(
        infos.len(),
        3,
        "one PreviewPageInfo per sheet, in result.sheets order"
    );

    // ---- files ---------------------------------------------------------------------------
    let expected_pngs = vec![
        "LaserNest_1mm_DX51D+Z275_Sheet_01_of_01.png".to_owned(),
        "LaserNest_2mm_S235JR_Sheet_01_of_02.png".to_owned(),
        "LaserNest_2mm_S235JR_Sheet_02_of_02.png".to_owned(),
        "Summary.png".to_owned(),
    ];
    assert_eq!(
        png_names(&previews),
        expected_pngs,
        "Summary.png + one PNG per sheet"
    );
    assert!(previews.join("index.json").is_file(), "previews/index.json");
    assert!(pdf_path.is_file(), "LaserNest_Preview.pdf");
    assert!(
        previews.join("Summary.png").is_file(),
        "previews/Summary.png"
    );

    // ---- PNG decoding / dimensions / content ---------------------------------------------
    for name in &expected_pngs {
        check_png(&previews.join(name));
    }

    // ---- returned PreviewPageInfo ----------------------------------------------------------
    let sheet1 = &result.sheets[0];
    let sheet2 = &result.sheets[1];
    let sheet3 = &result.sheets[2];

    assert_eq!(
        infos[0],
        PreviewPageInfo {
            path: previews.join("LaserNest_2mm_S235JR_Sheet_01_of_02.png"),
            group_label: "2mm_S235JR".to_owned(),
            sheet_index: 1,
            sheet_count: 2,
            parts: 6,
            utilization: sheet1.utilization(),
            engine: "true-shape (NFP)".to_owned(),
            material: "S235JR".to_owned(),
            thickness_mm: 2.0,
            width: 1500.0,
            height: 3000.0,
            edge_clearance: 10.0,
        }
    );
    assert_eq!(
        infos[1].path,
        previews.join("LaserNest_2mm_S235JR_Sheet_02_of_02.png")
    );
    assert_eq!(infos[1].sheet_index, 2);
    assert_eq!(infos[1].sheet_count, 2);
    assert_eq!(infos[1].parts, 2);
    assert_eq!(infos[1].engine, "true-shape (BLF)");
    assert!((infos[1].utilization - sheet2.utilization()).abs() < 1e-12);
    assert_eq!(
        infos[2].path,
        previews.join("LaserNest_1mm_DX51D+Z275_Sheet_01_of_01.png")
    );
    assert_eq!(infos[2].group_label, "1mm_DX51D+Z275");
    assert_eq!(infos[2].material, "DX51D+Z275");
    assert_eq!(infos[2].thickness_mm, 1.0);
    assert_eq!(infos[2].parts, 2);
    assert_eq!(infos[2].engine, "envelope");
    assert!((infos[2].utilization - sheet3.utilization()).abs() < 1e-12);

    // ---- index.json ------------------------------------------------------------------------
    let index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(previews.join("index.json")).unwrap()).unwrap();
    assert!(
        index.get("generated_at").is_none(),
        "deterministic index has no wall-clock timestamp"
    );
    let pages = index["pages"].as_array().expect("pages array");
    assert_eq!(pages.len(), 4, "summary + 3 sheets");

    assert_eq!(pages[0]["page"], 1);
    assert_eq!(pages[0]["kind"], "summary");
    assert_eq!(pages[0]["label"], "Summary");
    assert_eq!(pages[0]["png"], "previews/Summary.png");
    assert!(pages[0]["sheet"].is_null());

    assert_eq!(pages[1]["page"], 2);
    assert_eq!(pages[1]["kind"], "sheet");
    assert_eq!(pages[1]["label"], "2 mm S235JR — Sheet 01/02");
    assert_eq!(
        pages[1]["png"],
        "previews/LaserNest_2mm_S235JR_Sheet_01_of_02.png"
    );
    let listed = &pages[1]["sheet"];
    assert_eq!(listed["group"], "2mm_S235JR");
    assert_eq!(listed["material"], "S235JR");
    assert_eq!(listed["thickness_mm"], 2.0);
    assert_eq!(listed["index"], 1);
    assert_eq!(listed["count"], 2);
    assert_eq!(listed["pieces"], 6);
    assert_eq!(listed["engine"], "true-shape (NFP)");
    assert_eq!(listed["dxf"], "dxf/LaserNest_2mm_S235JR_Sheet_01_of_02.dxf");
    let util_pct = listed["utilisation_pct"].as_f64().expect("utilisation_pct");
    assert!(
        (util_pct - sheet1.utilization() * 100.0).abs() < 1e-9,
        "utilisation_pct {util_pct} vs {}",
        sheet1.utilization() * 100.0
    );

    assert_eq!(pages[2]["page"], 3);
    assert_eq!(pages[2]["label"], "2 mm S235JR — Sheet 02/02");
    assert_eq!(pages[2]["sheet"]["index"], 2);
    assert_eq!(pages[2]["sheet"]["pieces"], 2);
    assert_eq!(pages[2]["sheet"]["engine"], "true-shape (BLF)");
    assert_eq!(
        pages[2]["sheet"]["dxf"],
        "dxf/LaserNest_2mm_S235JR_Sheet_02_of_02.dxf"
    );

    assert_eq!(pages[3]["page"], 4);
    assert_eq!(pages[3]["label"], "1 mm DX51D+Z275 — Sheet 01/01");
    assert_eq!(
        pages[3]["png"],
        "previews/LaserNest_1mm_DX51D+Z275_Sheet_01_of_01.png"
    );
    assert_eq!(pages[3]["sheet"]["group"], "1mm_DX51D+Z275");
    assert_eq!(pages[3]["sheet"]["material"], "DX51D+Z275");
    assert_eq!(pages[3]["sheet"]["thickness_mm"], 1.0);
    assert_eq!(pages[3]["sheet"]["index"], 1);
    assert_eq!(pages[3]["sheet"]["count"], 1);
    assert_eq!(pages[3]["sheet"]["pieces"], 2);
    assert_eq!(pages[3]["sheet"]["engine"], "envelope");
    assert_eq!(
        pages[3]["sheet"]["dxf"],
        "dxf/LaserNest_1mm_DX51D+Z275_Sheet_01_of_01.dxf"
    );

    // ---- PDF -------------------------------------------------------------------------------
    let pdf = fs::read(&pdf_path).expect("read PDF");
    assert!(
        pdf.len() > 50_000,
        "PDF should contain the four vector pages with fonts and paths ({} bytes)",
        pdf.len()
    );
    check_pdf(&pdf, 4);
}

#[test]
fn rendering_is_deterministic() {
    let result = tiny_result();
    let out_a = fresh_dir("determinism-a");
    let out_b = fresh_dir("determinism-b");
    let pdf_a = out_a.join("LaserNest_Preview.pdf");
    let pdf_b = out_b.join("LaserNest_Preview.pdf");

    let infos_a = render_previews(
        &result,
        &out_a.join("previews"),
        &pdf_a,
        StockBorderMode::Cut,
    )
    .expect("render A");
    let infos_b = render_previews(
        &result,
        &out_b.join("previews"),
        &pdf_b,
        StockBorderMode::Cut,
    )
    .expect("render B");
    assert_eq!(infos_a.len(), 1);
    assert_eq!(infos_b.len(), 1);
    assert_eq!(infos_a[0].path.file_name(), infos_b[0].path.file_name());

    let files_a = all_files(&out_a.join("previews"));
    let files_b = all_files(&out_b.join("previews"));
    assert_eq!(
        files_a
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        files_b
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        "same preview files"
    );
    for ((name_a, bytes_a), (name_b, bytes_b)) in files_a.iter().zip(&files_b) {
        assert_eq!(name_a, name_b);
        assert_eq!(
            bytes_a, bytes_b,
            "{name_a} must be byte-identical across renders"
        );
    }
    assert_eq!(
        fs::read(&pdf_a).unwrap(),
        fs::read(&pdf_b).unwrap(),
        "PDF must be byte-identical"
    );
    assert!(files_a.iter().any(|(name, _)| name == "Summary.png"));
    assert!(files_a.iter().any(|(name, _)| name == "index.json"));
    assert_eq!(
        files_a
            .iter()
            .filter(|(name, _)| name.ends_with(".png"))
            .count(),
        2,
        "Summary.png + one sheet PNG"
    );
}

#[test]
fn empty_layout_still_writes_summary_png_index_and_one_page_pdf() {
    let result = LayoutResult {
        config: config(),
        source_folder: PathBuf::from(r"C:\synthetic\empty"),
        output_folder: PathBuf::from(r"C:\synthetic\empty-out"),
        specs: Vec::new(),
        sheets: Vec::new(),
        groups: Vec::new(),
        metrics: LayoutMetrics {
            min_clearance_mm: None,
            min_edge_margin_mm: None,
            nested_parts: 0,
            nested_island_files: Vec::new(),
        },
        elapsed_s: 0.0,
    };
    let out = fresh_dir("empty");
    let previews = out.join("previews");
    let pdf_path = out.join("LaserNest_Preview.pdf");

    let infos = render_previews(&result, &previews, &pdf_path, StockBorderMode::Cut)
        .expect("render empty layout");
    assert!(infos.is_empty(), "no sheets => no PreviewPageInfo");
    assert_eq!(png_names(&previews), vec!["Summary.png".to_owned()]);
    check_png(&previews.join("Summary.png"));

    let index: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(previews.join("index.json")).unwrap()).unwrap();
    let pages = index["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["kind"], "summary");
    assert_eq!(pages[0]["label"], "Summary");

    let pdf = fs::read(&pdf_path).expect("read PDF");
    check_pdf(&pdf, 1);
}
