//! Benchmark probe for u-nesting 0.31.0 on PDMFABEXPORT material groups.
//!
//! One invocation = one group x strategy x time budget x seed. It loads the
//! exported group JSON, builds `Geometry2D` values (outer ring + holes +
//! quantity + 90-degree rotations), runs `Nester2D::solve_multi_strip` on a
//! 1500 x 3000 sheet, and writes placements + measurements + a
//! `u_nesting_d2::check::check_layout` verdict to JSON.

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use u_nesting::d2::check::{check_layout, LayoutRules};
use u_nesting::d2::{Boundary2D, Geometry, Geometry2D, Nester2D};
use u_nesting::{Config, Placement, Strategy};

// ---------------------------------------------------------------------------
// Input (data/<group>.json written by export_groups.py)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stock {
    width: f64,
    height: f64,
}

#[derive(Debug, Deserialize)]
struct GroupFile {
    group: String,
    material: String,
    thickness_mm: f64,
    stock: Stock,
    margin_mm: f64,
    spacing_mm: f64,
    outline_count: usize,
    piece_count: usize,
    net_area_mm2: f64,
    envelope_area_mm2: f64,
    parts: Vec<PartFile>,
}

#[derive(Debug, Deserialize)]
struct PartFile {
    id: String,
    spec: SpecFile,
    quantity: usize,
    width: f64,
    height: f64,
    net_area_mm2: f64,
    has_nested_islands: bool,
    allow_part_in_part: bool,
    outer: Vec<[f64; 2]>,
    holes: Vec<Vec<[f64; 2]>>,
}

#[derive(Debug, Deserialize)]
struct SpecFile {
    item: String,
    description: String,
    #[serde(default)]
    label: String,
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct PlacementOut {
    geometry_id: String,
    instance: usize,
    boundary_index: usize,
    /// Sheet-local x (what the target app renders on sheet `boundary_index`).
    x: f64,
    y: f64,
    /// Multi-strip frame x before `to_boundary_local`.
    x_global: f64,
    y_global: f64,
    rotation_rad: f64,
    rotation_deg: f64,
    mirrored: bool,
}

#[derive(Debug, Serialize)]
struct UnplacedOut {
    id: String,
    reason: String,
}

#[derive(Debug, Serialize)]
struct SheetOut {
    sheet_index: usize,
    pieces: usize,
    piece_area_mm2: f64,
    min_x_mm: f64,
    min_y_mm: f64,
    max_x_mm: f64,
    max_y_mm: f64,
    used_width_x_mm: f64,
    used_length_y_mm: f64,
    min_edge_clearance_mm: f64,
}

#[derive(Debug, Serialize)]
struct StripStatOut {
    strip_index: usize,
    used_length: f64,
    piece_area: f64,
    piece_count: usize,
    strip_width: f64,
    strip_height: f64,
}

#[derive(Debug, Serialize)]
struct EdgeOut {
    min_edge_clearance_mm: Option<f64>,
    min_x_mm: Option<f64>,
    min_y_mm: Option<f64>,
    min_right_gap_mm: Option<f64>,
    min_top_gap_mm: Option<f64>,
    max_x_mm: Option<f64>,
    max_y_mm: Option<f64>,
    all_within_margin: bool,
    required_margin_mm: f64,
    max_sheet_used_length_y_mm: Option<f64>,
}

#[derive(Debug, Serialize)]
struct CheckOut {
    ran: bool,
    checker: String,
    passed: Option<bool>,
    violations: usize,
    details: Vec<String>,
    elapsed_ms: u64,
}

#[derive(Debug, Serialize)]
struct RunOutput {
    ok: bool,
    group: String,
    material: String,
    thickness_mm: f64,
    strategy: String,
    result_strategy: Option<String>,
    u_nesting_version: String,
    time_limit_ms: u64,
    seed: Option<u64>,
    threads: usize,
    sort_mode: String,
    part_order: Vec<String>,
    pip_requested: String,
    pip_supported: bool,
    pip_effective_outlines: usize,
    pip_outline_ids: Vec<String>,
    spacing_mm: f64,
    margin_mm: f64,
    stock: Stock,
    rotations_deg: [f64; 4],
    coordinate_frame: &'static str,
    requested_outlines: usize,
    requested_pieces: usize,
    placed_pieces: usize,
    unplaced_pieces: usize,
    unplaced_ids: Vec<String>,
    unplaced_reasons: Vec<UnplacedOut>,
    sheets: usize,
    placement_sheet_count: usize,
    utilization: f64,
    utilization_recomputed: f64,
    total_piece_area_mm2: f64,
    u_nesting_total_material_used_mm2: f64,
    sheet_area_mm2: f64,
    computation_time_ms: u64,
    wall_time_ms: u64,
    stop_reason: String,
    generations: Option<u32>,
    iterations: Option<u64>,
    best_fitness: Option<f64>,
    edge: EdgeOut,
    check: CheckOut,
    per_sheet: Vec<SheetOut>,
    strip_stats: Vec<StripStatOut>,
    placements: Vec<PlacementOut>,
}

#[derive(Debug, Serialize)]
struct ErrorOutput {
    ok: bool,
    error: String,
    group: String,
    strategy: String,
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Args {
    group: String,
    data_dir: PathBuf,
    strategy: String,
    time_ms: u64,
    seed: Option<u64>,
    pip: String,
    threads: usize,
    sort: String,
    check: bool,
    out: Option<PathBuf>,
    population: Option<usize>,
    generations: Option<u32>,
    iterations: Option<u64>,
    stagnation: Option<u32>,
    target: Option<f64>,
}

fn next_value(args: &[String], i: &mut usize, name: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("missing value for {name}"))
}

fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = env::args().skip(1).collect();
    if raw.iter().any(|a| a == "--help" || a == "-h") {
        return Err("usage".to_string());
    }
    let mut group: Option<String> = None;
    let mut data_dir = PathBuf::from("data");
    let mut strategy = "nfp".to_string();
    let mut time_ms: u64 = 5_000;
    let mut seed: Option<u64> = None;
    let mut pip = "auto".to_string();
    let mut threads: usize = 0;
    let mut sort = "none".to_string();
    let mut check = true;
    let mut out: Option<PathBuf> = None;
    let mut population: Option<usize> = None;
    let mut generations: Option<u32> = None;
    let mut iterations: Option<u64> = None;
    let mut stagnation: Option<u32> = None;
    let mut target: Option<f64> = None;

    let mut i = 0;
    while i < raw.len() {
        let a = raw[i].as_str();
        match a {
            "--group" => group = Some(next_value(&raw, &mut i, a)?),
            "--data-dir" => data_dir = PathBuf::from(next_value(&raw, &mut i, a)?),
            "--strategy" => strategy = next_value(&raw, &mut i, a)?,
            "--time-ms" => {
                time_ms = next_value(&raw, &mut i, a)?
                    .parse()
                    .map_err(|_| format!("bad --time-ms value: {}", raw[i]))?
            }
            "--seed" => {
                let v = next_value(&raw, &mut i, a)?;
                seed = Some(v.parse().map_err(|_| format!("bad --seed value: {v}"))?);
            }
            "--pip" => pip = next_value(&raw, &mut i, a)?,
            "--threads" => {
                threads = next_value(&raw, &mut i, a)?
                    .parse()
                    .map_err(|_| format!("bad --threads value: {}", raw[i]))?
            }
            "--sort" => sort = next_value(&raw, &mut i, a)?,
            "--out" => out = Some(PathBuf::from(next_value(&raw, &mut i, a)?)),
            "--no-check" => check = false,
            "--check" => check = true,
            "--population" => {
                population = Some(
                    next_value(&raw, &mut i, a)?
                        .parse()
                        .map_err(|_| format!("bad --population value: {}", raw[i]))?,
                )
            }
            "--generations" => {
                generations = Some(
                    next_value(&raw, &mut i, a)?
                        .parse()
                        .map_err(|_| format!("bad --generations value: {}", raw[i]))?,
                )
            }
            "--iterations" => {
                iterations = Some(
                    next_value(&raw, &mut i, a)?
                        .parse()
                        .map_err(|_| format!("bad --iterations value: {}", raw[i]))?,
                )
            }
            "--stagnation" => {
                stagnation = Some(
                    next_value(&raw, &mut i, a)?
                        .parse()
                        .map_err(|_| format!("bad --stagnation value: {}", raw[i]))?,
                )
            }
            "--target-utilization" => {
                target = Some(
                    next_value(&raw, &mut i, a)?
                        .parse()
                        .map_err(|_| format!("bad --target-utilization value: {}", raw[i]))?,
                )
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    let group = group.ok_or_else(|| "missing required --group <label>".to_string())?;
    if !matches!(pip.as_str(), "auto" | "on" | "off") {
        return Err(format!("--pip must be auto, on or off (got {pip})"));
    }
    if !matches!(
        sort.as_str(),
        "none" | "area-desc" | "area-asc" | "bbox-desc" | "bbox-asc"
    ) {
        return Err(format!(
            "--sort must be none, area-desc, area-asc, bbox-desc or bbox-asc (got {sort})"
        ));
    }
    Ok(Args {
        group,
        data_dir,
        strategy,
        time_ms,
        seed,
        pip,
        threads,
        sort,
        check,
        out,
        population,
        generations,
        iterations,
        stagnation,
        target,
    })
}

fn help_text() -> &'static str {
    "nest-probe --group <label> [--strategy blf|nfp|ga|brkga|sa|gdrr|alns] [--time-ms N]\n\
     \x20         [--seed N] [--pip auto|on|off] [--threads N] [--no-check]\n\
     \x20         [--out results/file.json] [--data-dir data]\n\
     \x20         [--sort none|area-desc|area-asc|bbox-desc|bbox-asc]\n\
     \x20         [--population N] [--generations N] [--iterations N] [--stagnation N]\n\
     \x20         [--target-utilization F]\n"
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

/// Axis-aligned bbox of a placement's exterior ring in sheet-local coordinates.
/// Rotation is about the part origin (0,0) then translation, mirroring x first
/// (mirroring is never enabled by this probe, but handled for completeness).
fn transformed_extent(geom: &Geometry2D, p: &Placement<f64>) -> (f64, f64, f64, f64) {
    let x = p.x();
    let y = p.y();
    let (sin, cos) = p.angle().sin_cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(mut vx, vy) in geom.exterior() {
        if p.mirrored {
            vx = -vx;
        }
        let px = x + vx * cos - vy * sin;
        let py = y + vx * sin + vy * cos;
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    (min_x, min_y, max_x, max_y)
}

#[derive(Debug, Default, Clone)]
struct SheetAcc {
    pieces: usize,
    piece_area: f64,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl SheetAcc {
    fn new() -> Self {
        Self {
            pieces: 0,
            piece_area: 0.0,
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }
}

fn write_json<T: Serialize>(path: &PathBuf, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let json = serde_json::to_string_pretty(value).map_err(|e| format!("serialize: {e}"))?;
    fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
}

fn fail(args: &Args, msg: &str) -> ! {
    eprintln!("ERROR: {msg}");
    if let Some(out) = &args.out {
        let e = ErrorOutput {
            ok: false,
            error: msg.to_string(),
            group: args.group.clone(),
            strategy: args.strategy.clone(),
        };
        let _ = write_json(out, &e);
    }
    std::process::exit(1);
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if e == "usage" {
                print!("{}", help_text());
                std::process::exit(0);
            }
            eprintln!("ERROR: {e}\n\n{}", help_text());
            std::process::exit(2);
        }
    };

    let group_path = args.data_dir.join(format!("{}.json", args.group));
    let doc: GroupFile = match fs::read_to_string(&group_path)
        .map_err(|e| format!("read {}: {e}", group_path.display()))
        .and_then(|s| serde_json::from_str(&s).map_err(|e| format!("parse {}: {e}", group_path.display())))
    {
        Ok(d) => d,
        Err(e) => fail(&args, &e),
    };

    let strategy = match Strategy::parse(&args.strategy) {
        Some(s) => s,
        None => fail(&args, &format!("unknown strategy '{}'", args.strategy)),
    };

    let pip_supported = strategy.places_in_holes();
    let effective_pip = match args.pip.as_str() {
        "off" => false,
        "on" => {
            if !pip_supported {
                fail(
                    &args,
                    &format!(
                        "strategy '{}' does not place in holes; --pip on is refused by u-nesting",
                        strategy.name()
                    ),
                );
            }
            true
        }
        _ => pip_supported,
    };

    // Build geometries. `effective_pip` only opens holes whose exported flag is
    // true (fit-capable cutouts, never the nested-island plate).
    let mut pip_ids: Vec<String> = Vec::new();
    let mut geometries: Vec<Geometry2D> = Vec::with_capacity(doc.parts.len());
    for part in &doc.parts {
        let mut g = Geometry2D::new(part.id.clone())
            .with_polygon(part.outer.iter().map(|c| (c[0], c[1])).collect())
            .with_quantity(part.quantity)
            .with_rotations_deg(vec![0.0, 90.0, 180.0, 270.0]);
        for h in &part.holes {
            g = g.with_hole(h.iter().map(|c| (c[0], c[1])).collect());
        }
        if effective_pip && part.allow_part_in_part {
            g = g.with_part_in_part(true);
            pip_ids.push(part.id.clone());
        }
        geometries.push(g);
    }

    // Optional input ordering. The 2D nester processes geometries in input
    // order (priority is not read by the 2D strategies), so putting large parts
    // first lets a greedy fill use the small parts in the gaps.
    let part_area: HashMap<&str, f64> = doc
        .parts
        .iter()
        .map(|p| (p.id.as_str(), p.net_area_mm2))
        .collect();
    let part_bbox: HashMap<&str, f64> = doc
        .parts
        .iter()
        .map(|p| (p.id.as_str(), p.width * p.height))
        .collect();
    let sort_key = |g: &Geometry2D| -> (f64, String) {
        match args.sort.as_str() {
            "area-desc" => (-*part_area.get(g.id().as_str()).unwrap_or(&0.0), g.id().clone()),
            "area-asc" => (*part_area.get(g.id().as_str()).unwrap_or(&0.0), g.id().clone()),
            "bbox-desc" => (-*part_bbox.get(g.id().as_str()).unwrap_or(&0.0), g.id().clone()),
            "bbox-asc" => (*part_bbox.get(g.id().as_str()).unwrap_or(&0.0), g.id().clone()),
            _ => (0.0, g.id().clone()),
        }
    };
    geometries.sort_by(|a, b| {
        let (ka, ia) = sort_key(a);
        let (kb, ib) = sort_key(b);
        ka.total_cmp(&kb).then_with(|| ia.cmp(&ib))
    });
    let part_order: Vec<String> = geometries.iter().map(|g| g.id().clone()).collect();
    let geom_by_id: HashMap<&str, &Geometry2D> =
        geometries.iter().map(|g| (g.id().as_str(), g)).collect();

    let boundary = Boundary2D::rectangle(doc.stock.width, doc.stock.height);

    let mut config = Config::new()
        .with_strategy(strategy)
        .with_spacing(doc.spacing_mm)
        .with_margin(doc.margin_mm)
        .with_time_limit(args.time_ms);
    if let Some(seed) = args.seed {
        config = config.with_seed(seed);
    }
    if let Some(p) = args.population {
        config = config.with_population_size(p);
    }
    if let Some(g) = args.generations {
        config = config.with_max_generations(g);
    }
    if let Some(it) = args.iterations {
        config = config.with_max_iterations(it);
    }
    if let Some(st) = args.stagnation {
        config = config.with_stagnation_limit(st);
    }
    if let Some(t) = args.target {
        config = config.with_target_utilization(t);
    }

    let nester = Nester2D::new(config);
    let started = Instant::now();
    let result = if args.threads == 0 {
        nester.solve_multi_strip(&geometries, &boundary)
    } else {
        let pool = match rayon::ThreadPoolBuilder::new()
            .num_threads(args.threads)
            .build()
        {
            Ok(p) => p,
            Err(e) => fail(&args, &format!("build rayon pool: {e}")),
        };
        pool.install(|| nester.solve_multi_strip(&geometries, &boundary))
    };
    let wall_ms = started.elapsed().as_millis() as u64;

    let result = match result {
        Ok(r) => r,
        Err(e) => fail(&args, &format!("solve failed: {e}")),
    };

    // Multi-strip emits global x offsets (sheet i at x + i*width). Convert to
    // sheet-local coordinates for rendering and for check_layout.
    let mut local = result.clone();
    local.to_boundary_local(doc.stock.width);

    // Per-sheet bbox / area from the actual transformed exterior rings.
    let mut sheets: BTreeMap<usize, SheetAcc> = BTreeMap::new();
    let mut placements_out: Vec<PlacementOut> = Vec::with_capacity(local.placements.len());
    for p in &local.placements {
        let geom = match geom_by_id.get(p.geometry_id.as_str()) {
            Some(&g) => g,
            None => fail(&args, &format!("placement references unknown geometry {}", p.geometry_id)),
        };
        let (min_x, min_y, max_x, max_y) = transformed_extent(geom, p);
        let acc = sheets.entry(p.boundary_index).or_insert_with(SheetAcc::new);
        acc.pieces += 1;
        acc.piece_area += *part_area.get(p.geometry_id.as_str()).unwrap_or(&0.0);
        acc.min_x = acc.min_x.min(min_x);
        acc.min_y = acc.min_y.min(min_y);
        acc.max_x = acc.max_x.max(max_x);
        acc.max_y = acc.max_y.max(max_y);
        placements_out.push(PlacementOut {
            geometry_id: p.geometry_id.clone(),
            instance: p.instance,
            boundary_index: p.boundary_index,
            x: p.x(),
            y: p.y(),
            x_global: p.x() + p.boundary_index as f64 * doc.stock.width,
            y_global: p.y(),
            rotation_rad: p.angle(),
            rotation_deg: p.angle().to_degrees(),
            mirrored: p.mirrored,
        });
    }

    let per_sheet: Vec<SheetOut> = sheets
        .iter()
        .map(|(idx, acc)| SheetOut {
            sheet_index: *idx,
            pieces: acc.pieces,
            piece_area_mm2: acc.piece_area,
            min_x_mm: acc.min_x,
            min_y_mm: acc.min_y,
            max_x_mm: acc.max_x,
            max_y_mm: acc.max_y,
            used_width_x_mm: acc.max_x - acc.min_x,
            used_length_y_mm: acc.max_y - acc.min_y,
            min_edge_clearance_mm: (acc.min_x)
                .min(acc.min_y)
                .min(doc.stock.width - acc.max_x)
                .min(doc.stock.height - acc.max_y),
        })
        .collect();

    let edge = if sheets.is_empty() {
        EdgeOut {
            min_edge_clearance_mm: None,
            min_x_mm: None,
            min_y_mm: None,
            min_right_gap_mm: None,
            min_top_gap_mm: None,
            max_x_mm: None,
            max_y_mm: None,
            all_within_margin: false,
            required_margin_mm: doc.margin_mm,
            max_sheet_used_length_y_mm: None,
        }
    } else {
        let min_x = sheets.values().map(|s| s.min_x).fold(f64::INFINITY, f64::min);
        let min_y = sheets.values().map(|s| s.min_y).fold(f64::INFINITY, f64::min);
        let max_x = sheets.values().map(|s| s.max_x).fold(f64::NEG_INFINITY, f64::max);
        let max_y = sheets.values().map(|s| s.max_y).fold(f64::NEG_INFINITY, f64::max);
        let right = doc.stock.width - max_x;
        let top = doc.stock.height - max_y;
        let clearance = min_x.min(min_y).min(right).min(top);
        let max_len = sheets
            .values()
            .map(|s| s.max_y - s.min_y)
            .fold(0.0_f64, f64::max);
        EdgeOut {
            min_edge_clearance_mm: Some(clearance),
            min_x_mm: Some(min_x),
            min_y_mm: Some(min_y),
            min_right_gap_mm: Some(right),
            min_top_gap_mm: Some(top),
            max_x_mm: Some(max_x),
            max_y_mm: Some(max_y),
            all_within_margin: clearance + 1e-6 >= doc.margin_mm,
            required_margin_mm: doc.margin_mm,
            max_sheet_used_length_y_mm: Some(max_len),
        }
    };

    // Independent layout checker (shares only boundary containment with the nester).
    let check = if args.check {
        let rules = LayoutRules {
            spacing: doc.spacing_mm,
            margin: doc.margin_mm,
            multi_sheet: true,
        };
        let t = Instant::now();
        let violations = check_layout(
            &geometries,
            &boundary,
            &rules,
            &local.placements,
            &local.unplaced,
        );
        let elapsed_ms = t.elapsed().as_millis() as u64;
        let mut details: Vec<String> = violations.iter().take(50).map(|v| format!("{v:?}")).collect();
        if violations.len() > 50 {
            details.push(format!("... {} more", violations.len() - 50));
        }
        CheckOut {
            ran: true,
            checker: "u_nesting_d2::check::check_layout".to_string(),
            passed: Some(violations.is_empty()),
            violations: violations.len(),
            details,
            elapsed_ms,
        }
    } else {
        CheckOut {
            ran: false,
            checker: "u_nesting_d2::check::check_layout".to_string(),
            passed: None,
            violations: 0,
            details: Vec::new(),
            elapsed_ms: 0,
        }
    };

    let total_piece_area = result.total_piece_area;
    let sheets_used = result.boundaries_used;
    let sheet_area = doc.stock.width * doc.stock.height;
    let utilization_recomputed = if sheets_used > 0 {
        total_piece_area / (sheets_used as f64 * sheet_area)
    } else {
        0.0
    };
    let unplaced_reasons: Vec<UnplacedOut> = result
        .unplaced_reasons
        .iter()
        .map(|(id, reason)| UnplacedOut {
            id: id.clone(),
            reason: reason.name().to_string(),
        })
        .collect();
    let strip_stats: Vec<StripStatOut> = result
        .strip_stats
        .iter()
        .map(|s| StripStatOut {
            strip_index: s.strip_index,
            used_length: s.used_length,
            piece_area: s.piece_area,
            piece_count: s.piece_count,
            strip_width: s.strip_width,
            strip_height: s.strip_height,
        })
        .collect();

    let out = RunOutput {
        ok: true,
        group: doc.group.clone(),
        material: doc.material.clone(),
        thickness_mm: doc.thickness_mm,
        strategy: strategy.name().to_string(),
        result_strategy: result.strategy.clone(),
        u_nesting_version: u_nesting::VERSION.to_string(),
        time_limit_ms: args.time_ms,
        seed: args.seed,
        threads: args.threads,
        pip_requested: args.pip.clone(),
        pip_supported,
        pip_effective_outlines: pip_ids.len(),
        pip_outline_ids: pip_ids,
        sort_mode: args.sort.clone(),
        part_order,
        spacing_mm: doc.spacing_mm,
        margin_mm: doc.margin_mm,
        stock: doc.stock.clone(),
        rotations_deg: [0.0, 90.0, 180.0, 270.0],
        coordinate_frame: "placements x/y are sheet-local (to_boundary_local); x_global is the multi-strip frame",
        requested_outlines: doc.outline_count,
        requested_pieces: doc.piece_count,
        placed_pieces: local.placements.len(),
        unplaced_pieces: result.total_requested.saturating_sub(local.placements.len()),
        unplaced_ids: result.unplaced.clone(),
        unplaced_reasons,
        sheets: sheets_used,
        placement_sheet_count: sheets.len(),
        utilization: result.utilization,
        utilization_recomputed,
        total_piece_area_mm2: total_piece_area,
        u_nesting_total_material_used_mm2: result.total_material_used,
        sheet_area_mm2: sheet_area,
        computation_time_ms: result.computation_time_ms,
        wall_time_ms: wall_ms,
        stop_reason: result.stop_reason.name().to_string(),
        generations: result.generations,
        iterations: result.iterations,
        best_fitness: result.best_fitness,
        edge,
        check,
        per_sheet,
        strip_stats,
        placements: placements_out,
    };

    if let Some(path) = &args.out {
        if let Err(e) = write_json(path, &out) {
            fail(&args, &e);
        }
    }

    let check_str = if out.check.ran {
        format!(
            "{} violation(s) in {} ms",
            out.check.violations, out.check.elapsed_ms
        )
    } else {
        "not run".to_string()
    };
    println!(
        "group={} strategy={} time_ms={} seed={:?} threads={} pip={} sheets={} placed={}/{} unplaced={} util={:.4} wall_ms={} stop={} check={}",
        out.group,
        out.strategy,
        out.time_limit_ms,
        out.seed,
        out.threads,
        if out.pip_effective_outlines > 0 {
            format!("on({} outlines)", out.pip_effective_outlines)
        } else {
            "off".to_string()
        },
        out.sheets,
        out.placed_pieces,
        out.requested_pieces,
        out.unplaced_pieces,
        out.utilization,
        out.wall_time_ms,
        out.stop_reason,
        check_str
    );
    if out.check.ran && out.check.violations > 0 {
        for d in out.check.details.iter().take(10) {
            eprintln!("  violation: {d}");
        }
        std::process::exit(3);
    }
}
