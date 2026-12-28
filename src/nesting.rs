//! True-shape nesting through the pure-Rust `u-nesting` engine.
//!
//! Parts are supplied with their exact polygonised material outline and holes,
//! their configured rotation set and their quantity.  `u-nesting` computes
//! no-fit-polygon guided placements across as many sheets as needed; the
//! independent `check_layout` verifier and LaserNest's exact validation then
//! re-check the result before anything is exported.
use std::collections::{HashMap, HashSet};

use geo::LineString;
use u_nesting::d2::check::{check_layout, LayoutRules};
use u_nesting::d2::{Boundary2D, Geometry2D, Nester2D};
use u_nesting::{Config, Strategy};

use crate::envelope::fit_capable_specs;
use crate::model::{Effort, EngineOutput, LaserNestError, LayoutConfig, PartSpec, RawPlacement};

/// Above this number of distinct outlines, NFP precomputation is too heavy for
/// interactive use; the conservative envelope engine handles those groups.
pub const MAX_TRUE_SHAPE_SPECS: usize = 12;

#[derive(Clone, Debug)]
struct Candidate {
    strategy: Strategy,
    placements: Vec<RawPlacement>,
    sheet_count: usize,
    utilization: f64,
    computation_time_ms: u64,
    stop_reason: String,
}

fn engine_label(strategy: Strategy) -> &'static str {
    match strategy {
        Strategy::NfpGuided => "true-shape (NFP)",
        Strategy::BottomLeftFill => "true-shape (BLF)",
        _ => "true-shape",
    }
}

/// Time budget handed to `u-nesting` for the NFP search.
pub fn time_limit_ms(effort: Effort) -> u64 {
    match effort {
        Effort::Quick => 5_000,
        Effort::Balanced => 15_000,
        Effort::Thorough => 40_000,
    }
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

/// Convert a closed `geo` ring into the open, 6-decimal vertex list accepted by
/// `u-nesting`.  The reference export used the same rounding and removed the
/// duplicated closing vertex.
fn signed_area2(pts: &[(f64, f64)]) -> f64 {
    let n = pts.len();
    let mut area2 = 0.0;
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        area2 += x1 * y2 - x2 * y1;
    }
    area2
}

/// Convert a closed `geo` ring into the open, 6-decimal vertex list accepted by
/// `u-nesting`.
///
/// The reference pipeline (Shapely/GEOS polygonise) delivered **clockwise
/// outer rings and counter-clockwise holes**.  `geo-polygonize-core` emits the
/// opposite winding.  `u-nesting`'s NFP placement is very sensitive to ring
/// traversal: on the real 8 mm angle-flange group the same shapes with the
/// opposite winding nested into 6 sheets instead of 4.  So restore the
/// reference winding (outer CW, holes CCW) while keeping the first vertex in
/// place; the first vertex itself also matters to candidate ordering.
fn ring_points(ring: &LineString<f64>, want_ccw: bool) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = ring.0.iter().map(|c| (round6(c.x), round6(c.y))).collect();
    if pts.len() > 1 && pts[0] == *pts.last().unwrap() {
        pts.pop();
    }
    if pts.len() > 2 {
        let is_ccw = signed_area2(&pts) > 0.0;
        if is_ccw != want_ccw {
            // Keep pts[0] as the start vertex, walk the remainder backwards.
            pts[1..].reverse();
        }
    }
    pts
}

fn available_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8)
}

/// Run the true-shape engine for one material/thickness group.
///
/// The fast bottom-left baseline is always produced first; the NFP-guided
/// search then runs with the configured time budget.  The candidate using the
/// fewest sheets wins, with the NFP layout preferred on a tie.  If the NFP
/// search fails (including a `check_layout` violation) the validated bottom-left
/// layout is still available.
pub fn run_true_shape(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
    gap_mm: f64,
) -> Result<EngineOutput, LaserNestError> {
    let total_requested: usize = group.iter().map(|&i| specs[i].quantity).sum();
    if total_requested == 0 {
        return Err(LaserNestError::engine("Group contains no pieces."));
    }
    let rotations = config.rotation_angles();
    let pip_specs: HashSet<usize> = if config.allow_hole_nesting {
        fit_capable_specs(specs, group, gap_mm)
    } else {
        HashSet::new()
    };

    let mut geometries: Vec<Geometry2D> = Vec::with_capacity(group.len());
    let mut id_to_spec: HashMap<String, usize> = HashMap::new();
    for &spec_index in group {
        let spec = &specs[spec_index];
        let id = format!("spec-{}", spec.index);
        let mut g = Geometry2D::new(id.clone())
            .with_polygon(ring_points(spec.geometry.material.exterior(), false))
            .with_quantity(spec.quantity)
            .with_rotations_deg(rotations.clone());
        for hole in spec.geometry.material.interiors() {
            let pts = ring_points(hole, true);
            if pts.len() >= 3 {
                g = g.with_hole(pts);
            }
        }
        if pip_specs.contains(&spec_index) {
            g = g.with_part_in_part(true);
        }
        geometries.push(g);
        id_to_spec.insert(id, spec_index);
    }

    let boundary = Boundary2D::rectangle(config.stock_width, config.stock_length);
    let threads = available_threads();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .map_err(|e| {
            LaserNestError::engine(format!("Could not create nesting thread pool: {e}"))
        })?;

    let rules = LayoutRules {
        spacing: gap_mm,
        margin: config.edge_clearance,
        multi_sheet: true,
    };

    let solve_one = |strategy: Strategy, time_ms: u64| -> Result<Candidate, String> {
        let cfg = Config::new()
            .with_strategy(strategy)
            .with_spacing(gap_mm)
            .with_margin(config.edge_clearance)
            .with_time_limit(time_ms);
        let nester = Nester2D::new(cfg);
        let raw_result = pool
            .install(|| nester.solve_multi_strip(&geometries, &boundary))
            .map_err(|e| format!("u-nesting solve failed: {e}"))?;
        let mut local = raw_result.clone();
        local.to_boundary_local(config.stock_width);

        if !local.unplaced.is_empty() {
            let details: Vec<String> = local
                .unplaced_reasons
                .iter()
                .take(8)
                .map(|(id, reason)| format!("{id}: {}", reason.name()))
                .collect();
            return Err(format!(
                "{} piece(s) could not be placed ({})",
                local.unplaced.len(),
                details.join(", ")
            ));
        }
        if local.placements.len() != total_requested {
            return Err(format!(
                "expected {total_requested} placements, engine returned {}",
                local.placements.len()
            ));
        }
        for p in &local.placements {
            if p.mirrored {
                return Err(format!(
                    "engine mirrored {} although mirroring is disabled",
                    p.geometry_id
                ));
            }
        }

        // u-nesting's independent layout checker (shares no placement code
        // with the solver) must agree before the layout is considered usable.
        let violations = check_layout(
            &geometries,
            &boundary,
            &rules,
            &local.placements,
            &local.unplaced,
        );
        if !violations.is_empty() {
            let sample: Vec<String> = violations
                .iter()
                .take(5)
                .map(|v| format!("{v:?}"))
                .collect();
            return Err(format!(
                "u-nesting check_layout reported {} violation(s): {}",
                violations.len(),
                sample.join("; ")
            ));
        }

        let mut per_sheet: HashSet<usize> = HashSet::new();
        let mut placements = Vec::with_capacity(local.placements.len());
        for p in &local.placements {
            let spec_index = *id_to_spec
                .get(&p.geometry_id)
                .ok_or_else(|| format!("unknown geometry id {}", p.geometry_id))?;
            if p.boundary_index >= local.boundaries_used.max(1) {
                return Err(format!(
                    "placement {} refers to sheet {} but only {} sheet(s) were reported",
                    p.geometry_id, p.boundary_index, local.boundaries_used
                ));
            }
            per_sheet.insert(p.boundary_index);
            placements.push(RawPlacement {
                spec_index,
                copy_index: p.instance,
                x: p.x(),
                y: p.y(),
                rotation_deg: p.angle().to_degrees().rem_euclid(360.0),
                mirrored: false,
                sheet: p.boundary_index,
            });
        }
        if per_sheet.len() != local.boundaries_used {
            return Err(format!(
                "engine reported {} sheets but placements occupy {} sheets",
                local.boundaries_used,
                per_sheet.len()
            ));
        }
        Ok(Candidate {
            strategy,
            placements,
            sheet_count: local.boundaries_used,
            utilization: local.utilization,
            computation_time_ms: local.computation_time_ms,
            stop_reason: local.stop_reason.name().to_string(),
        })
    };

    let blf = solve_one(Strategy::BottomLeftFill, 1_000).map_err(|e| {
        LaserNestError::engine(format!("True-shape bottom-left baseline failed: {e}"))
    })?;
    let nfp_budget = time_limit_ms(config.effort);
    let nfp = solve_one(Strategy::NfpGuided, nfp_budget);
    let blf_sheets = blf.sheet_count;
    let nfp_outcome = match &nfp {
        Ok(c) => format!("ok, {} sheet(s)", c.sheet_count),
        Err(e) => format!("failed: {e}"),
    };

    let mut notes = Vec::new();
    let chosen = match nfp {
        Ok(candidate) if candidate.sheet_count <= blf_sheets => candidate,
        Ok(candidate) => {
            notes.push(format!(
                "True-shape NFP needed {} sheet(s); bottom-left fallback needed {} sheet(s).",
                candidate.sheet_count, blf_sheets
            ));
            blf
        }
        Err(error) => {
            notes.push(format!(
                "True-shape NFP search failed ({error}); bottom-left fallback ({} sheet(s)) used.",
                blf_sheets
            ));
            blf
        }
    };

    let label = engine_label(chosen.strategy).to_string();
    let details = serde_json::json!({
        "engine": "u-nesting",
        "u_nesting_version": u_nesting::VERSION,
        "strategy": chosen.strategy.name(),
        "chosen_sheets": chosen.sheet_count,
        "blf_sheets": blf_sheets,
        "nfp_time_limit_ms": nfp_budget,
        "threads": threads,
        "rotations_deg": rotations,
        "spacing_mm": gap_mm,
        "margin_mm": config.edge_clearance,
        "part_in_part_candidates": pip_specs.len(),
        "computation_time_ms": chosen.computation_time_ms,
        "stop_reason": chosen.stop_reason,
        "utilization_reported": chosen.utilization,
        "check_layout_violations": 0,
        "nfp_outcome": nfp_outcome,
    });

    Ok(EngineOutput {
        engine: label,
        placements: chosen.placements,
        sheet_count: chosen.sheet_count,
        nested_parts: 0,
        details,
        notes,
    })
}

/// Used by the pipeline to decide whether the true-shape search is worth
/// running for an envelope result.  Kept here so tests can exercise the rule.
pub fn anchor_lower_bound(specs: &[PartSpec], group: &[usize], config: &LayoutConfig) -> usize {
    let usable = config.usable_width() * config.usable_length();
    let envelope_area: f64 = group
        .iter()
        .map(|&i| specs[i].geometry.width * specs[i].geometry.height * specs[i].quantity as f64)
        .sum();
    if usable <= 0.0 {
        return 1;
    }
    (envelope_area / usable).ceil().max(1.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartGeometry, PartSpec};
    use geo::{Coord, LineString, Polygon};
    use std::path::PathBuf;

    fn square_part(side: f64, qty: usize, index: usize) -> PartSpec {
        let ring = LineString::new(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: side, y: 0.0 },
            Coord { x: side, y: side },
            Coord { x: 0.0, y: side },
            Coord { x: 0.0, y: 0.0 },
        ]);
        let poly = Polygon::new(ring, vec![]);
        PartSpec {
            source: PathBuf::from(format!("test_{side}_{index}.dxf")),
            item: "T".into(),
            description: "test".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 2.0,
            quantity: qty,
            geometry: PartGeometry {
                material: poly.clone(),
                silhouette: poly.clone(),
                net_area: side * side,
                width: side,
                height: side,
                primitives: Vec::new(),
                has_nested_islands: false,
            },
            source_sha256: String::new(),
            index,
            orientation_correction_deg: 0.0,
        }
    }

    #[test]
    fn true_shape_places_all_pieces_on_minimal_sheet_count() {
        let specs = vec![square_part(100.0, 4, 0), square_part(80.0, 3, 1)];
        let group = vec![0usize, 1];
        let config = LayoutConfig {
            stock_width: 320.0,
            stock_length: 320.0,
            edge_clearance: 10.0,
            gap_multiplier: 1.0,
            allow_hole_nesting: false,
            allow_mirror: true,
            rotations: 4,
            effort: Effort::Quick,
        };
        let out = run_true_shape(&specs, &group, &config, 2.0).expect("true-shape solve");
        assert_eq!(out.placements.len(), 7);
        assert_eq!(out.sheet_count, 1);
    }

    #[test]
    fn oversize_part_is_rejected_by_validation() {
        let specs = vec![square_part(500.0, 1, 0)];
        let group = vec![0usize];
        let config = LayoutConfig {
            stock_width: 300.0,
            stock_length: 300.0,
            edge_clearance: 10.0,
            gap_multiplier: 1.0,
            allow_hole_nesting: false,
            allow_mirror: true,
            rotations: 4,
            effort: Effort::Quick,
        };
        assert!(run_true_shape(&specs, &group, &config, 2.0).is_err());
    }
}
