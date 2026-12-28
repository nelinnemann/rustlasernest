//! Exact, fail-closed validation of engine placements.
//!
//! Engines may work with conservative envelopes or slightly flattened outlines.
//! Every placement is re-checked here against the exact extracted material
//! contours: sheet bounds (including the configured edge clearance), pairwise
//! clearance (including parts nested in cutouts), exact piece counts and sheet
//! consistency.  A layout that fails any check is never exported.
use std::collections::{BTreeMap, BTreeSet};

use geo::{Area, BoundingRect, Covers, Distance, Euclidean, Polygon};

use crate::geometry::{transform_polygon, transform_polygon_mirrored};
use crate::model::{
    EngineOutput, LaserNestError, LayoutConfig, PartSpec, RawPlacement, SheetPlacement, SheetPlan,
    ValidationMetrics,
};

/// Tolerance for sheet-bound checks (mm).
const BOUNDS_TOL_MM: f64 = 0.005;
/// Floating-point / rounded-offset allowance for the clearance check (mm).
const GAP_TOL_MM: f64 = 0.01;

struct Placed {
    raw: RawPlacement,
    display: Polygon<f64>,
    collision: Polygon<f64>,
    bbox: [f64; 4],
    collision_bbox: [f64; 4],
}

fn bbox(poly: &Polygon<f64>) -> [f64; 4] {
    let b = poly.bounding_rect().expect("validated polygon has bounds");
    [b.min().x, b.min().y, b.max().x, b.max().y]
}

fn bbox_distance(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
    dx.hypot(dy)
}

fn poly_holes(poly: &Polygon<f64>) -> Vec<Polygon<f64>> {
    poly.interiors()
        .iter()
        .map(|ring| Polygon::new(ring.clone(), vec![]))
        .collect()
}

fn fail(message: impl Into<String>) -> LaserNestError {
    LaserNestError::engine(message.into())
}

/// Validate an engine result exactly and convert it into final sheet plans.
pub fn validate_output(
    specs: &[PartSpec],
    group: &[usize],
    output: &EngineOutput,
    config: &LayoutConfig,
    gap_mm: f64,
) -> Result<(Vec<SheetPlan>, ValidationMetrics), LaserNestError> {
    let in_group: BTreeSet<usize> = group.iter().copied().collect();
    let mut expected: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &spec_index in group {
        expected.insert(
            spec_index,
            (0..specs[spec_index].quantity).collect::<BTreeSet<usize>>(),
        );
    }
    let mut seen: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut by_sheet: BTreeMap<usize, Vec<RawPlacement>> = BTreeMap::new();

    for raw in &output.placements {
        if !in_group.contains(&raw.spec_index) {
            return Err(fail(format!(
                "Engine placed a part that is not in this group (spec index {}).",
                raw.spec_index
            )));
        }
        let spec = &specs[raw.spec_index];
        let name = spec
            .source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("<unnamed>");
        if !(raw.x.is_finite() && raw.y.is_finite() && raw.rotation_deg.is_finite()) {
            return Err(fail(format!(
                "Engine returned non-finite coordinates for {name}."
            )));
        }
        let copies = seen.entry(raw.spec_index).or_default();
        if !copies.insert(raw.copy_index) {
            return Err(fail(format!(
                "Engine returned duplicate copy {} of {name}.",
                raw.copy_index
            )));
        }
        let sheet = raw.sheet;
        by_sheet.entry(sheet).or_default().push(raw.clone());
    }

    for (&spec_index, want) in &expected {
        let got = seen.get(&spec_index).cloned().unwrap_or_default();
        if &got != want {
            let missing: Vec<usize> = want.difference(&got).copied().collect();
            let extra: Vec<usize> = got.difference(want).copied().collect();
            let name = specs[spec_index]
                .source
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("<unnamed>");
            return Err(fail(format!(
                "Placement count mismatch for {name}: missing copies {missing:?}, unexpected copies {extra:?}."
            )));
        }
    }
    if by_sheet.is_empty() {
        return Err(fail("Engine produced no placements."));
    }
    if by_sheet.len() != output.sheet_count {
        return Err(fail(format!(
            "Engine reported {} sheets but returned {} non-empty sheets.",
            output.sheet_count,
            by_sheet.len()
        )));
    }

    let edge = config.edge_clearance;
    let usable_edge_lo = edge - BOUNDS_TOL_MM;
    let sheet_w = config.stock_width;
    let sheet_h = config.stock_length;
    let max_x = sheet_w - edge + BOUNDS_TOL_MM;
    let max_y = sheet_h - edge + BOUNDS_TOL_MM;
    let engine = &output.engine;

    let mut sheet_plans: Vec<SheetPlan> = Vec::new();
    let mut all_min_clearance = f64::INFINITY;
    let mut all_min_edge_margin = f64::INFINITY;
    let mut total_inside_hole = 0usize;
    let mut any_pair = false;

    for (sheet_no, (_sheet_key, raws)) in by_sheet.iter().enumerate() {
        let sheet_no = sheet_no + 1;
        let mut placed: Vec<Placed> = Vec::with_capacity(raws.len());
        for raw in raws {
            let spec = &specs[raw.spec_index];
            let name = spec
                .source
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("<unnamed>");
            let display = transform_polygon_mirrored(
                &spec.geometry.material,
                raw.x,
                raw.y,
                raw.rotation_deg,
                raw.mirrored,
            );
            let collision = if spec.geometry.has_nested_islands {
                // The loose cut islands occupy the cutouts of this part, so its
                // whole outer envelope stays off limits to every other part.
                transform_polygon_mirrored(
                    &spec.geometry.silhouette,
                    raw.x,
                    raw.y,
                    raw.rotation_deg,
                    raw.mirrored,
                )
            } else {
                display.clone()
            };
            if display.unsigned_area() <= 0.0 || collision.unsigned_area() <= 0.0 {
                return Err(fail(format!(
                    "Placed geometry has zero area for {name} on sheet {sheet_no} ({engine})."
                )));
            }
            let cb = bbox(&collision);
            let edge_margin = cb[0].min(cb[1]).min(sheet_w - cb[2]).min(sheet_h - cb[3]);
            all_min_edge_margin = all_min_edge_margin.min(edge_margin);
            if cb[0] < usable_edge_lo || cb[1] < usable_edge_lo || cb[2] > max_x || cb[3] > max_y {
                return Err(fail(format!(
                    "{name} on sheet {sheet_no} ({engine}) violates the {edge:.3} mm edge clearance \
                     (exact bounds {:.3}, {:.3}, {:.3}, {:.3} on a {:.0} x {:.0} mm sheet).",
                    cb[0], cb[1], cb[2], cb[3], sheet_w, sheet_h
                )));
            }
            placed.push(Placed {
                raw: raw.clone(),
                bbox: bbox(&display),
                collision_bbox: cb,
                display,
                collision,
            });
        }

        // Exact pairwise distances between material regions.  A part inside a
        // cutout is measured against the surrounding material, not against the
        // host's outer envelope, because the collision polygons carry their
        // interiors (cutouts) explicitly.
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                let pi = &placed[i];
                let pj = &placed[j];
                let lower = bbox_distance(pi.collision_bbox, pj.collision_bbox);
                if lower >= all_min_clearance {
                    continue;
                }
                let d: f64 = Euclidean.distance(&pi.collision, &pj.collision);
                any_pair = true;
                all_min_clearance = all_min_clearance.min(d);
                if d < gap_mm - GAP_TOL_MM {
                    let ni = specs[pi.raw.spec_index]
                        .source
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("<unnamed>");
                    let nj = specs[pj.raw.spec_index]
                        .source
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("<unnamed>");
                    return Err(fail(format!(
                        "Clearance violation on sheet {sheet_no} ({engine}): {ni} and {nj} are \
                         {d:.3} mm apart; required {gap_mm:.3} mm ({} x {:.3} mm).",
                        config.gap_multiplier, specs[pi.raw.spec_index].thickness_mm
                    )));
                }
            }
        }

        // Flag parts sitting completely inside a cutout of another part.
        let hole_polys: Vec<Vec<Polygon<f64>>> =
            placed.iter().map(|p| poly_holes(&p.display)).collect();
        let mut inside_flags = vec![false; placed.len()];
        for i in 0..placed.len() {
            let ib = placed[i].bbox;
            for j in 0..placed.len() {
                if i == j || hole_polys[j].is_empty() {
                    continue;
                }
                let ob = placed[j].bbox;
                if ib[0] < ob[0] - 1e-6
                    || ib[1] < ob[1] - 1e-6
                    || ib[2] > ob[2] + 1e-6
                    || ib[3] > ob[3] + 1e-6
                {
                    continue;
                }
                for hole in &hole_polys[j] {
                    let hb = bbox(hole);
                    if ib[0] >= hb[0] - 1e-6
                        && ib[1] >= hb[1] - 1e-6
                        && ib[2] <= hb[2] + 1e-6
                        && ib[3] <= hb[3] + 1e-6
                        && hole.covers(&placed[i].display)
                    {
                        inside_flags[i] = true;
                        break;
                    }
                }
                if inside_flags[i] {
                    break;
                }
            }
        }
        total_inside_hole += inside_flags.iter().filter(|f| **f).count();

        let mut order: Vec<usize> = (0..placed.len()).collect();
        order.sort_by(|&a, &b| {
            let sa = &specs[placed[a].raw.spec_index];
            let sb = &specs[placed[b].raw.spec_index];
            sa.index
                .cmp(&sb.index)
                .then_with(|| placed[a].raw.copy_index.cmp(&placed[b].raw.copy_index))
        });
        let mut sheet_placements: Vec<SheetPlacement> = Vec::with_capacity(placed.len());
        for (part_no, &idx) in order.iter().enumerate() {
            let item = &placed[idx];
            sheet_placements.push(SheetPlacement {
                spec_index: item.raw.spec_index,
                copy_index: item.raw.copy_index,
                x: item.raw.x,
                y: item.raw.y,
                rotation_deg: item.raw.rotation_deg,
                mirrored: item.raw.mirrored,
                polygon: item.display.clone(),
                bbox: item.bbox,
                inside_hole: inside_flags[idx],
                part_no: part_no + 1,
            });
        }
        let first_spec = &specs[sheet_placements[0].spec_index];
        sheet_plans.push(SheetPlan {
            material: first_spec.material.clone(),
            thickness_mm: first_spec.thickness_mm,
            sheet_index: sheet_no,
            sheet_count: by_sheet.len(),
            width: sheet_w,
            height: sheet_h,
            edge_clearance: edge,
            gap_mm,
            engine: engine.clone(),
            placements: sheet_placements,
        });
    }

    let metrics = ValidationMetrics {
        min_clearance_mm: if any_pair {
            Some(all_min_clearance)
        } else {
            None
        },
        min_edge_margin_mm: if all_min_edge_margin.is_finite() {
            Some(all_min_edge_margin)
        } else {
            None
        },
        nested_parts: total_inside_hole,
    };
    Ok((sheet_plans, metrics))
}

/// Quick sanity check of a group's specs against the sheet and spacing rules.
/// Called before any engine runs; returns a clear error naming the culprit.
pub fn check_group_fit(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
) -> Result<(), LaserNestError> {
    let usable_w = config.usable_width();
    let usable_h = config.usable_length();
    let angles = config.rotation_angles();
    for &spec_index in group {
        let spec = &specs[spec_index];
        let mut fits = false;
        for &angle in &angles {
            let shape = transform_polygon(&spec.geometry.silhouette, 0.0, 0.0, angle);
            let b = bbox(&shape);
            if b[2] - b[0] <= usable_w + 0.02 && b[3] - b[1] <= usable_h + 0.02 {
                fits = true;
                break;
            }
        }
        if !fits {
            return Err(LaserNestError::input(format!(
                "{} ({:.1} x {:.1} mm) does not fit inside the {:.0} x {:.0} mm usable area.",
                spec.source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("part"),
                spec.geometry.width,
                spec.geometry.height,
                usable_w,
                usable_h
            )));
        }
    }
    Ok(())
}
