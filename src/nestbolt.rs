//! General true-shape nesting through the pure-Rust Nestbolt fixed-sheet engine.
//!
//! Nestbolt works on a stock of fixed-size sheets, accepts part outlines with
//! holes, and can place smaller parts inside the holes of larger ones.  This
//! module adapts LaserNest's extracted polygons and sheet settings to a
//! Nestbolt `Job`, runs its separator-backed search, converts every placement
//! back to the coordinates LaserNest validates, and leaves the exact geometry,
//! sheet count and clearance checks to the existing validator.
//!
//! Nestbolt is deliberately invoked as one candidate beside the fast envelope
//! and u-nesting engines: its fit guard is slightly stricter than our exact
//! validator at the sheet edge, and some part sets are better served by the
//! envelope packer.  A candidate only wins when the independent LaserNest
//! validation accepts it and it uses no more sheets than the other engines.
use std::collections::HashMap;
use std::time::Instant;

use geo::LineString;
use nestbolt_core::clock::Timing;
use nestbolt_core::sheets::{optimize, Options};
use nestbolt_validator::job::{Job, Margins, Mode, Part, Rotations, Stock};
use nestbolt_validator::{Polygon, Units};

use crate::model::{Effort, EngineOutput, LaserNestError, LayoutConfig, PartSpec, RawPlacement};

/// Version of the vendored NestBolt source archive.
pub const NESTBOLT_VERSION: &str = "0.6.1";

/// Search budget for the NestBolt candidate.  Its fixed-sheet search is a
/// wall-clock search; Quick effort stays on the fast deterministic engines.
pub fn time_limit_s(effort: Effort) -> f64 {
    match effort {
        Effort::Quick => 0.0,
        Effort::Balanced => 45.0,
        Effort::Thorough => 90.0,
    }
}

fn ring_points(ring: &LineString<f64>, want_ccw: bool) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = ring.0.iter().map(|c| [c.x, c.y]).collect();
    if pts.len() > 1 && pts[0] == *pts.last().unwrap() {
        pts.pop();
    }
    let mut area2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a[0] * b[1] - b[0] * a[1];
    }
    if (area2 > 0.0) != want_ccw {
        pts[1..].reverse();
    }
    pts
}

/// Run NestBolt as a general true-shape candidate for one material/thickness
/// group.  Returns an error when NestBolt cannot place the complete job; the
/// caller keeps the envelope/u-nesting layouts as fallback.
pub fn run_nestbolt(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
    gap_mm: f64,
) -> Result<EngineOutput, LaserNestError> {
    let seconds = time_limit_s(config.effort);
    if seconds <= 0.0 {
        return Err(LaserNestError::engine(
            "NestBolt is not used at Quick effort.",
        ));
    }
    let total_requested: usize = group.iter().map(|&i| specs[i].quantity).sum();
    if total_requested == 0 {
        return Err(LaserNestError::engine("Group contains no pieces."));
    }

    let rotations = config.rotation_angles();
    let mut parts = Vec::with_capacity(group.len());
    let mut id_to_spec: HashMap<String, usize> = HashMap::with_capacity(group.len());
    for (row, &spec_index) in group.iter().enumerate() {
        let spec = &specs[spec_index];
        // Parts with nested cut islands have deliberately closed cutouts.
        // Treat the whole host as solid for NestBolt so it cannot place a
        // rider in one of those cutouts; the cut contours themselves are
        // unchanged and still come from the source geometry.
        let mut holes = Vec::new();
        if !spec.geometry.has_nested_islands {
            for ring in spec.geometry.material.interiors() {
                let pts = ring_points(ring, false);
                if pts.len() >= 3 {
                    holes.push(pts);
                }
            }
        }
        let outer = ring_points(spec.geometry.material.exterior(), true);
        let id = format!("spec-{row}");
        id_to_spec.insert(id.clone(), spec_index);
        parts.push(Part {
            id,
            quantity: spec.quantity as u32,
            geometry: vec![Polygon { outer, holes }],
            rotations: Rotations::List {
                degrees: rotations.clone(),
            },
            allow_mirror: config.allow_mirror,
            priority: 1.0,
        });
    }

    let job = Job {
        version: 1,
        name: format!(
            "LaserNest {} {} mm",
            config.effort.label(),
            specs[group[0]].thickness_mm
        ),
        units: Units::Mm,
        parts,
        stocks: vec![Stock {
            id: "stock".into(),
            width: config.stock_width,
            height: config.stock_length,
            count: None,
            margins: Margins {
                left: config.edge_clearance,
                right: config.edge_clearance,
                bottom: config.edge_clearance,
                top: config.edge_clearance,
            },
            outline: Vec::new(),
            defects: Vec::new(),
        }],
        // Nestbolt's clearance is widened by twice its curve tolerance.  Our
        // inputs are already polygonised at 0.02 mm; the extra 0.01 mm makes
        // its guard conservative relative to our exact validator.  The edge
        // guard is likewise kept small and the margins carry the 10 mm target.
        clearance: gap_mm + 0.01,
        edge_clearance: 0.005,
        mode: Mode::All,
    };
    let options = Options {
        seconds,
        seed: 0,
        timing: Timing::Wall,
        ..Default::default()
    };
    let started = Instant::now();
    let result = optimize(&job, options, |_, _| {}).map_err(|e| {
        LaserNestError::engine(format!(
            "NestBolt search did not produce a complete layout: {e:#}"
        ))
    })?;
    if !result.validation.valid {
        return Err(LaserNestError::engine(
            "NestBolt's independent validator rejected its layout.",
        ));
    }
    if result.layout.placements.len() != total_requested {
        return Err(LaserNestError::engine(format!(
            "NestBolt placed {} of {total_requested} piece(s).",
            result.layout.placements.len()
        )));
    }

    let sheet_ids: HashMap<&str, usize> = result
        .layout
        .sheets
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();
    let mut placements = Vec::with_capacity(total_requested);
    let mut seen = std::collections::HashSet::with_capacity(total_requested);
    for p in &result.layout.placements {
        let spec_index = *id_to_spec.get(&p.part_id).ok_or_else(|| {
            LaserNestError::engine(format!("NestBolt returned unknown part id {}", p.part_id))
        })?;
        if p.transform.mirrored && !config.allow_mirror {
            return Err(LaserNestError::engine(format!(
                "NestBolt mirrored part {} although mirroring is disabled.",
                p.part_id
            )));
        }
        if !p.transform.translation[0].is_finite()
            || !p.transform.translation[1].is_finite()
            || !p.transform.rotation_radians.is_finite()
        {
            return Err(LaserNestError::engine(format!(
                "NestBolt returned a non-finite placement for {}.",
                p.part_id
            )));
        }
        if !seen.insert((spec_index, p.copy_index as usize)) {
            return Err(LaserNestError::engine(format!(
                "NestBolt returned duplicate copy {} of part {}.",
                p.copy_index, p.part_id
            )));
        }
        let sheet = *sheet_ids.get(p.sheet_id.as_str()).ok_or_else(|| {
            LaserNestError::engine(format!(
                "NestBolt returned unknown sheet id {}.",
                p.sheet_id
            ))
        })?;
        placements.push(RawPlacement {
            spec_index,
            copy_index: p.copy_index as usize,
            x: p.transform.translation[0],
            y: p.transform.translation[1],
            rotation_deg: p.transform.rotation_radians.to_degrees().rem_euclid(360.0),
            mirrored: p.transform.mirrored,
            sheet,
        });
    }
    // NestBolt reports only used sheets, but be defensive: compress gaps if
    // any appeared, so every placement sheet index is contiguous.
    let mut used: Vec<usize> = placements.iter().map(|p| p.sheet).collect();
    used.sort_unstable();
    used.dedup();
    let remap: HashMap<usize, usize> = used
        .iter()
        .enumerate()
        .map(|(new, &old)| (old, new))
        .collect();
    for p in &mut placements {
        p.sheet = remap[&p.sheet];
    }
    let sheet_count = used.len();
    let elapsed = started.elapsed().as_secs_f64();
    let details = serde_json::json!({
        "engine": "NestBolt",
        "nestbolt_version": NESTBOLT_VERSION,
        "algorithm": result.algorithm,
        "jagua_rs": nestbolt_core::ENGINE_VERSION,
        "validation_backend": result.validation.backend,
        "seconds_budget": seconds,
        "seed": 0,
        "elapsed_s": elapsed,
        "riders_placed_before_search": result.riders,
        "validation_valid": result.validation.valid,
        "sheets": sheet_count,
        "pieces": placements.len(),
        "stock_mm": [config.stock_width, config.stock_length],
        "edge_clearance_mm": config.edge_clearance,
        "spacing_mm": gap_mm,
        "rotations_deg": rotations,
        "mirroring_allowed": config.allow_mirror,
        "mirrored_pieces": placements.iter().filter(|p| p.mirrored).count(),
    });
    Ok(EngineOutput {
        engine: "true-shape (NestBolt)".to_string(),
        placements,
        sheet_count,
        nested_parts: 0,
        details,
        notes: Vec::new(),
    })
}
