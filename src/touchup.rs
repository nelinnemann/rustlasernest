//! Interactive single-part touch-up logic.
//!
//! This module is the pure geometry behind the GUI sheet editor: picking a
//! part, moving it (with any nested contents) as one rigid group, rotating it,
//! snapping to exact edge and part spacing, and measuring the resulting exact
//! clearances.  It deliberately shares the validator's tolerance constants and
//! collision conventions so an accepted edit means what the exported package
//! validates.
use std::collections::HashSet;

use geo::{BoundingRect, Contains, Coord, Covers, Distance, Euclidean, LineString, Point, Polygon};

use crate::geometry::transform_polygon_mirrored;
use crate::model::{PartSpec, SheetPlacement, SheetPlan};

/// Edge-bounds tolerance used by the exact validator (mm).
pub const BOUNDS_TOL_MM: f64 = 0.005;
/// Gap tolerance used by the exact validator (mm).
pub const GAP_TOL_MM: f64 = 0.01;
/// How close (in sheet millimetres) the pointer must be to a snap target.
pub const SNAP_DISTANCE_MM: f64 = 24.0;
/// Search radius used when a rotation around the part centre lands outside the
/// usable area or on another part.  A 1200 mm strip rotated on a 1500 mm sheet
/// typically needs a shift of a few hundred millimetres to fit.
pub const ROTATE_SEARCH_MM: f64 = 900.0;
/// How far from the pointer an auto-rotated orientation may shift to find a
/// valid snapped position during a drag.
pub const AUTO_ROTATE_SEARCH_MM: f64 = 64.0;
/// Millimetre penalty for switching away from the previously chosen
/// auto-rotation, to stop orientations flickering while dragging.
const AUTO_ROTATE_SWITCH_PENALTY_MM: f64 = 25.0;

#[derive(Clone, Debug, Default)]
pub struct EditCheck {
    pub valid: bool,
    pub message: Option<String>,
    /// Smallest distance from a moved part (or any part for a full check) to a stock edge.
    pub min_edge_mm: Option<f64>,
    /// Smallest material-to-material distance for a moved part (or all parts for a full check).
    pub min_gap_mm: Option<f64>,
    /// Part number of the nearest other part, when one exists.
    pub nearest_part: Option<usize>,
}

#[derive(Clone)]
struct Placed {
    index: usize,
    collision: Polygon<f64>,
    collision_bbox: [f64; 4],
}

fn bbox(poly: &Polygon<f64>) -> [f64; 4] {
    let b = poly.bounding_rect().expect("polygon has bounds");
    [b.min().x, b.min().y, b.max().x, b.max().y]
}

fn bbox_distance(a: [f64; 4], b: [f64; 4]) -> f64 {
    let dx = (a[0] - b[2]).max(b[0] - a[2]).max(0.0);
    let dy = (a[1] - b[3]).max(b[1] - a[3]).max(0.0);
    dx.hypot(dy)
}

fn collision_polygon(placement: &SheetPlacement, spec: &PartSpec) -> Polygon<f64> {
    if spec.geometry.has_nested_islands {
        transform_polygon_mirrored(
            &spec.geometry.silhouette,
            placement.x,
            placement.y,
            placement.rotation_deg,
            placement.mirrored,
        )
    } else {
        placement.polygon.clone()
    }
}

fn translate_polygon(poly: &Polygon<f64>, dx: f64, dy: f64) -> Polygon<f64> {
    let map = |ring: &LineString<f64>| {
        LineString::new(
            ring.0
                .iter()
                .map(|coord| Coord {
                    x: coord.x + dx,
                    y: coord.y + dy,
                })
                .collect(),
        )
    };
    Polygon::new(
        map(poly.exterior()),
        poly.interiors().iter().map(map).collect(),
    )
}

/// Cached exact collision geometry for every placement on one sheet.
///
/// Building this once per drag/rotation avoids re-transforming every part for
/// every snap candidate.  Only the moved selection is transformed and measured
/// against these fixed polygons.
#[derive(Clone)]
pub struct CollisionIndex {
    polygons: Vec<Polygon<f64>>,
    bboxes: Vec<[f64; 4]>,
    part_nos: Vec<usize>,
}

impl CollisionIndex {
    pub fn new(sheet: &SheetPlan, specs: &[PartSpec]) -> Self {
        let mut polygons = Vec::with_capacity(sheet.placements.len());
        let mut bboxes = Vec::with_capacity(sheet.placements.len());
        let mut part_nos = Vec::with_capacity(sheet.placements.len());
        for placement in &sheet.placements {
            let spec = &specs[placement.spec_index];
            let collision = collision_polygon(placement, spec);
            bboxes.push(bbox(&collision));
            polygons.push(collision);
            part_nos.push(placement.part_no);
        }
        Self {
            polygons,
            bboxes,
            part_nos,
        }
    }

    fn len(&self) -> usize {
        self.polygons.len()
    }
}

fn rotate_vec(v: [f64; 2], degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

fn part_name(sheet: &SheetPlan, index: usize) -> String {
    format!("#{}", sheet.placements[index].part_no)
}

/// Pick the topmost part under a sheet-space point.
///
/// A part nested in another part's cutout is visually on top of its host, so
/// the deepest containing part wins regardless of placement order.
pub fn hit_test(sheet: &SheetPlan, point: [f64; 2]) -> Option<usize> {
    let p = Point::new(point[0], point[1]);
    let mut best: Option<(usize, usize)> = None;
    for (index, placement) in sheet.placements.iter().enumerate() {
        if !placement.polygon.contains(&p) {
            continue;
        }
        let depth = sheet
            .placements
            .iter()
            .enumerate()
            .filter(|(host_index, host)| {
                *host_index != index
                    && host.polygon.interiors().iter().any(|ring| {
                        Polygon::new(ring.clone(), Vec::new()).covers(&placement.polygon)
                    })
            })
            .count();
        if best.is_none_or(|(best_depth, _)| depth >= best_depth) {
            best = Some((depth, index));
        }
    }
    best.map(|(_, index)| index)
}

/// The selected part and every part nested inside any of its cutouts.  Moving
/// or rotating this group keeps child parts rigidly attached to their host.
pub fn selection_indices(sheet: &SheetPlan, selected: usize) -> Vec<usize> {
    if selected >= sheet.placements.len() {
        return Vec::new();
    }
    let host = &sheet.placements[selected];
    let holes: Vec<Polygon<f64>> = host
        .polygon
        .interiors()
        .iter()
        .map(|ring| Polygon::new(ring.clone(), Vec::new()))
        .collect();
    let mut indices = vec![selected];
    if !holes.is_empty() {
        for (index, placement) in sheet.placements.iter().enumerate() {
            if index == selected {
                continue;
            }
            if holes.iter().any(|hole| hole.covers(&placement.polygon)) {
                indices.push(index);
            }
        }
    }
    indices.sort_unstable();
    indices
}

/// Order in which parts should be painted so a part nested in a cutout is drawn
/// on top of its host.  Hosts come before their nested contents; unrelated
/// parts keep their placement order.
pub fn drawing_order(sheet: &SheetPlan) -> Vec<usize> {
    let depths: Vec<usize> = (0..sheet.placements.len())
        .map(|index| {
            let placement = &sheet.placements[index];
            sheet
                .placements
                .iter()
                .enumerate()
                .filter(|(host_index, host)| {
                    *host_index != index
                        && host.polygon.interiors().iter().any(|ring| {
                            Polygon::new(ring.clone(), Vec::new()).covers(&placement.polygon)
                        })
                })
                .count()
        })
        .collect();
    let mut order: Vec<usize> = (0..sheet.placements.len()).collect();
    order.sort_by_key(|&index| (depths[index], index));
    order
}

/// Parts that must be painted in the dynamic layer: the selected group plus any
/// other part currently sitting inside one of its cutouts.  This keeps a host
/// that is dragged over a smaller part visually on top of that part even when
/// the host is cached in the static layer's complement.
pub fn dynamic_placements(sheet: &SheetPlan, selected: &[usize]) -> Vec<usize> {
    let mut set: HashSet<usize> = selected.iter().copied().collect();
    let mut out: Vec<usize> = selected.to_vec();
    for &host in selected {
        let Some(placement) = sheet.placements.get(host) else {
            continue;
        };
        for ring in placement.polygon.interiors() {
            let hole = Polygon::new(ring.clone(), Vec::new());
            for (index, other) in sheet.placements.iter().enumerate() {
                if !set.contains(&index) && hole.covers(&other.polygon) {
                    set.insert(index);
                    out.push(index);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Recompute one placement's derived polygon and bounding box after a rigid
/// transform of its raw placement (origin + rotation).
fn recompute_placement(sheet: &mut SheetPlan, index: usize, specs: &[PartSpec]) {
    let spec = &specs[sheet.placements[index].spec_index];
    let p = &sheet.placements[index];
    let polygon = transform_polygon_mirrored(
        &spec.geometry.material,
        p.x,
        p.y,
        p.rotation_deg,
        p.mirrored,
    );
    let bounds = bbox(&polygon);
    let placement = &mut sheet.placements[index];
    placement.polygon = polygon;
    placement.bbox = bounds;
}

/// Rigidly transform a selection group.  A zero `rotation_delta` with a
/// translation implements dragging; a rotation delta around `pivot` implements
/// rotation.  Both can be combined.
pub fn transform_selection(
    sheet: &SheetPlan,
    indices: &[usize],
    pivot: [f64; 2],
    rotation_delta_deg: f64,
    translation: [f64; 2],
    specs: &[PartSpec],
) -> SheetPlan {
    let mut out = sheet.clone();
    for &index in indices {
        let old = &sheet.placements[index];
        let relative = [old.x - pivot[0], old.y - pivot[1]];
        let rotated = rotate_vec(relative, rotation_delta_deg);
        let new_x = pivot[0] + rotated[0] + translation[0];
        let new_y = pivot[1] + rotated[1] + translation[1];
        let new_rotation = (old.rotation_deg + rotation_delta_deg).rem_euclid(360.0);
        let placement = &mut out.placements[index];
        placement.x = new_x;
        placement.y = new_y;
        placement.rotation_deg = new_rotation;
        recompute_placement(&mut out, index, specs);
    }
    out
}

/// Exact clearance and edge check.  With `moved = Some(indices)` it checks only
/// the moved group against all other parts (and the sheet edge), which is what
/// the editor needs for live drag feedback.  `None` checks the whole sheet.
pub fn check_sheet(sheet: &SheetPlan, specs: &[PartSpec], moved: Option<&[usize]>) -> EditCheck {
    let moved_set: Option<HashSet<usize>> = moved.map(|indices| indices.iter().copied().collect());
    let group_check = moved_set.is_some();
    let selected = |index: usize| moved_set.as_ref().is_none_or(|set| set.contains(&index));
    let edge = sheet.edge_clearance;
    let gap = sheet.gap_mm;
    let mut out = EditCheck {
        valid: true,
        ..Default::default()
    };
    let mut placed = Vec::with_capacity(sheet.placements.len());
    let w = sheet.width;
    let h = sheet.height;
    let usable_lo = edge - BOUNDS_TOL_MM;
    let max_x = w - edge + BOUNDS_TOL_MM;
    let max_y = h - edge + BOUNDS_TOL_MM;

    for (index, placement) in sheet.placements.iter().enumerate() {
        let spec = &specs[placement.spec_index];
        let collision = collision_polygon(placement, spec);
        let collision_bbox = bbox(&collision);
        if selected(index) {
            let margin = collision_bbox[0]
                .min(collision_bbox[1])
                .min(w - collision_bbox[2])
                .min(h - collision_bbox[3]);
            out.min_edge_mm = Some(
                out.min_edge_mm
                    .map_or(margin, |current: f64| current.min(margin)),
            );
            if collision_bbox[0] < usable_lo
                || collision_bbox[1] < usable_lo
                || collision_bbox[2] > max_x
                || collision_bbox[3] > max_y
            {
                if out.valid {
                    out.valid = false;
                    out.message = Some(format!(
                        "{} is {margin:.2} mm from the sheet edge; required {edge:.2} mm.",
                        part_name(sheet, index)
                    ));
                }
            }
        }
        placed.push(Placed {
            index,
            collision,
            collision_bbox,
        });
    }

    for i in 0..placed.len() {
        for j in (i + 1)..placed.len() {
            let i_selected = selected(placed[i].index);
            let j_selected = selected(placed[j].index);
            if !i_selected && !j_selected {
                continue;
            }
            // A selection group moves rigidly, so distances inside the group
            // cannot change.  Only move-vs-other pairs matter for the check and
            // for naming the nearest *other* part.
            if group_check && i_selected && j_selected {
                continue;
            }
            let lower = bbox_distance(placed[i].collision_bbox, placed[j].collision_bbox);
            if out.min_gap_mm.is_some_and(|current| lower >= current) {
                continue;
            }
            let d: f64 = Euclidean.distance(&placed[i].collision, &placed[j].collision);
            if out.min_gap_mm.map_or(true, |current| d < current) {
                out.min_gap_mm = Some(d);
                let other = if i_selected && !j_selected {
                    placed[j].index
                } else if j_selected && !i_selected {
                    placed[i].index
                } else {
                    placed[j].index
                };
                out.nearest_part = Some(sheet.placements[other].part_no);
            }
            if d < gap - GAP_TOL_MM && out.valid {
                out.valid = false;
                out.message = Some(format!(
                    "{} and {} are {d:.2} mm apart; required {gap:.2} mm.",
                    part_name(sheet, placed[i].index),
                    part_name(sheet, placed[j].index)
                ));
            }
        }
    }
    out
}

/// Distance from one selection group's protected bounding box to each stock
/// edge, in millimetres.  The minimum of the four values is the group's edge
/// clearance (`EditCheck::min_edge_mm`).
#[derive(Clone, Copy, Debug, Default)]
pub struct EdgeDistances {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// Per-side edge distances for a selection group, using the same collision
/// geometry (silhouette for parts with nested cut islands) as the exact check.
pub fn selection_edge_distances(
    sheet: &SheetPlan,
    specs: &[PartSpec],
    indices: &[usize],
) -> Option<EdgeDistances> {
    let mut out: Option<EdgeDistances> = None;
    for &index in indices {
        let placement = sheet.placements.get(index)?;
        let spec = specs.get(placement.spec_index)?;
        let bounds = bbox(&collision_polygon(placement, spec));
        let current = EdgeDistances {
            left: bounds[0],
            bottom: bounds[1],
            right: sheet.width - bounds[2],
            top: sheet.height - bounds[3],
        };
        out = Some(match out {
            None => current,
            Some(acc) => EdgeDistances {
                left: acc.left.min(current.left),
                bottom: acc.bottom.min(current.bottom),
                right: acc.right.min(current.right),
                top: acc.top.min(current.top),
            },
        });
    }
    out
}

/// Closest points between a selection group and one other part, in sheet
/// coordinates.  Used by the editor to draw the exact clearance line.
#[derive(Clone, Copy, Debug)]
pub struct ClosestPoints {
    pub selected: [f64; 2],
    pub other: [f64; 2],
    pub distance_mm: f64,
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn closest_segment_points(
    p1: [f64; 2],
    q1: [f64; 2],
    p2: [f64; 2],
    q2: [f64; 2],
) -> (f64, [f64; 2], [f64; 2]) {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    const EPS: f64 = 1e-12;
    let (s, t) = if a <= EPS && e <= EPS {
        (0.0, 0.0)
    } else if a <= EPS {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= EPS {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > EPS {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    let a_point = [p1[0] + d1[0] * s, p1[1] + d1[1] * s];
    let b_point = [p2[0] + d2[0] * t, p2[1] + d2[1] * t];
    let distance = (a_point[0] - b_point[0]).hypot(a_point[1] - b_point[1]);
    (distance, a_point, b_point)
}

fn polygon_edges(poly: &Polygon<f64>) -> Vec<([f64; 2], [f64; 2])> {
    let mut edges = Vec::new();
    let mut add_ring = |ring: &geo::LineString<f64>| {
        let points: Vec<[f64; 2]> = ring.0.iter().map(|c| [c.x, c.y]).collect();
        if points.len() < 2 {
            return;
        }
        for pair in points.windows(2) {
            edges.push((pair[0], pair[1]));
        }
        let first = points[0];
        let last = points[points.len() - 1];
        if (first[0] - last[0]).abs() > 1e-9 || (first[1] - last[1]).abs() > 1e-9 {
            edges.push((last, first));
        }
    };
    add_ring(poly.exterior());
    for ring in poly.interiors() {
        add_ring(ring);
    }
    edges
}

/// Exact closest points between a selection group and another part, using the
/// same collision polygons as [`check_sheet`].  Returns `None` when either
/// index is out of range or a ring has no edges.
pub fn closest_points_to_part(
    sheet: &SheetPlan,
    specs: &[PartSpec],
    selected_indices: &[usize],
    other: usize,
) -> Option<ClosestPoints> {
    let other_placement = sheet.placements.get(other)?;
    let other_spec = specs.get(other_placement.spec_index)?;
    let other_edges = polygon_edges(&collision_polygon(other_placement, other_spec));
    if other_edges.is_empty() {
        return None;
    }
    let mut best: Option<ClosestPoints> = None;
    for &index in selected_indices {
        let placement = sheet.placements.get(index)?;
        let spec = specs.get(placement.spec_index)?;
        let edges = polygon_edges(&collision_polygon(placement, spec));
        for &(p1, q1) in &edges {
            for &(p2, q2) in &other_edges {
                let (distance, a, b) = closest_segment_points(p1, q1, p2, q2);
                if best.is_none_or(|current| distance < current.distance_mm) {
                    best = Some(ClosestPoints {
                        selected: a,
                        other: b,
                        distance_mm: distance,
                    });
                    if distance <= 1e-9 {
                        return best;
                    }
                }
            }
        }
    }
    best
}

#[derive(Clone, Debug)]
struct SnapOption {
    translation: f64,
    label: Option<String>,
}

fn snap_options(
    raw: f64,
    base_min: f64,
    base_max: f64,
    stock: f64,
    edge: f64,
    gap: f64,
    others: &[(f64, f64, usize)],
    max_distance: f64,
    limit: usize,
) -> Vec<SnapOption> {
    let width = base_max - base_min;
    let mut targets: Vec<(f64, String)> = vec![
        (edge, "sheet edge".to_string()),
        (stock - edge - width, "sheet edge".to_string()),
        ((stock - width) / 2.0, "sheet centre".to_string()),
    ];
    for &(other_min, other_max, part_no) in others {
        targets.push((other_min, format!("left edge aligned with part #{part_no}")));
        targets.push((
            other_max - width,
            format!("right edge aligned with part #{part_no}"),
        ));
        targets.push((
            (other_min + other_max) / 2.0 - width / 2.0,
            format!("centred on part #{part_no}"),
        ));
        targets.push((
            other_max + gap,
            format!("{gap:.1} mm gap to part #{}", part_no),
        ));
        targets.push((
            other_min - gap - width,
            format!("{gap:.1} mm gap left of part #{part_no}"),
        ));
    }
    let mut options = Vec::new();
    for (target, label) in targets {
        let translation = target - base_min;
        // A target the part already sits on is not a snap opportunity; treating
        // it as one would mask a real snap on the other axis.
        if (translation - raw).abs() > 0.05 && (translation - raw).abs() <= max_distance {
            options.push(SnapOption {
                translation,
                label: Some(label),
            });
        }
    }
    options.sort_by(|a, b| {
        (a.translation - raw)
            .abs()
            .total_cmp(&(b.translation - raw).abs())
    });
    options.dedup_by(|a, b| (a.translation - b.translation).abs() < 0.01);
    options.truncate(limit);
    options
}

/// Result of trying to place a dragged group near its raw pointer position.
#[derive(Clone)]
pub struct SnapResult {
    pub sheet: SheetPlan,
    pub check: EditCheck,
    pub label: Option<String>,
}

/// Move a selection by the raw pointer delta, snapping to exact sheet-edge and
/// part-spacing positions when a valid snap is nearby.  The returned sheet may
/// still be invalid if no valid position exists; the caller decides whether to
/// keep or revert it on release.
pub fn snap_translation(
    base: &SheetPlan,
    selected: usize,
    indices: &[usize],
    raw_translation: [f64; 2],
    specs: &[PartSpec],
) -> SnapResult {
    let index = CollisionIndex::new(base, specs);
    let Some(frame) = frame_from_drag(&index, indices, selected, base.placements[selected].bbox)
    else {
        let bbox = base.placements[selected].bbox;
        let pivot = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
        let sheet = transform_selection(base, indices, pivot, 0.0, raw_translation, specs);
        let check = check_sheet(&sheet, specs, Some(indices));
        return SnapResult {
            sheet,
            check,
            label: None,
        };
    };
    let moved: HashSet<usize> = indices.iter().copied().collect();
    let static_indices: Vec<usize> = (0..index.len())
        .filter(|index| !moved.contains(index))
        .collect();
    let (x_others, y_others) = sheet_others(base, &moved);
    let candidates = frame_candidates(
        &frame,
        &index,
        &static_indices,
        base,
        raw_translation,
        SNAP_DISTANCE_MM,
        5,
        &x_others,
        &y_others,
    );
    let fallback = raw_candidate(&candidates).clone();
    let chosen = choose_base_candidate(&candidates).unwrap_or(fallback);
    let bbox = base.placements[selected].bbox;
    let pivot = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
    let sheet = transform_selection(base, indices, pivot, 0.0, chosen.translation, specs);
    SnapResult {
        sheet,
        check: chosen.check,
        label: chosen.label,
    }
}

fn combine_labels(x: &Option<String>, y: &Option<String>) -> Option<String> {
    match (x, y) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (None, None) => None,
    }
}

/// Rotate a selection around the selected part's bounding-box centre, then try
/// a nearby valid snap if the pure rotation would collide.  If the rotated part
/// is outside the usable area or overlaps a neighbour, the nearest valid
/// snapped position within [`ROTATE_SEARCH_MM`] is used instead.  A caller
/// should revert to the old sheet when the returned check is not valid.
pub fn rotate_selection(
    sheet: &SheetPlan,
    selected: usize,
    delta_deg: f64,
    specs: &[PartSpec],
) -> SnapResult {
    let indices = selection_indices(sheet, selected);
    let selected_bbox = sheet.placements[selected].bbox;
    let pivot = [
        (selected_bbox[0] + selected_bbox[2]) / 2.0,
        (selected_bbox[1] + selected_bbox[3]) / 2.0,
    ];
    let index = CollisionIndex::new(sheet, specs);
    let Some(frame) = frame_from_rotation(sheet, &indices, selected, delta_deg, specs) else {
        let rotated = transform_selection(sheet, &indices, pivot, delta_deg, [0.0, 0.0], specs);
        let check = check_sheet(&rotated, specs, Some(&indices));
        return SnapResult {
            sheet: rotated,
            check,
            label: None,
        };
    };
    let moved: HashSet<usize> = indices.iter().copied().collect();
    let static_indices: Vec<usize> = (0..index.len())
        .filter(|index| !moved.contains(index))
        .collect();
    let (x_others, y_others) = sheet_others(sheet, &moved);
    let finalize = |candidate: &FrameCandidate| {
        let transformed = transform_selection(
            sheet,
            &indices,
            pivot,
            delta_deg,
            candidate.translation,
            specs,
        );
        SnapResult {
            sheet: transformed,
            check: candidate.check.clone(),
            label: candidate.label.clone(),
        }
    };

    // First try the rotated position and nearby snaps within 24 mm.
    let near = frame_candidates(
        &frame,
        &index,
        &static_indices,
        sheet,
        [0.0, 0.0],
        SNAP_DISTANCE_MM,
        5,
        &x_others,
        &y_others,
    );
    if let Some(candidate) = choose_base_candidate(&near) {
        return finalize(&candidate);
    }
    // Then search a wider radius for the nearest valid snapped position.
    let wide = frame_candidates(
        &frame,
        &index,
        &static_indices,
        sheet,
        [0.0, 0.0],
        ROTATE_SEARCH_MM,
        14,
        &x_others,
        &y_others,
    );
    if let Some(candidate) = wide.iter().find(|candidate| candidate.check.valid) {
        return finalize(candidate);
    }
    finalize(raw_candidate(&wide))
}

// ---------------------------------------------------------------------------------------------
// Indexed drag/rotation evaluation (hot path)
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct SelectionFrame {
    base_polys: Vec<Polygon<f64>>,
    base_bboxes: Vec<[f64; 4]>,
    part_nos: Vec<usize>,
    /// Material bounding box of the main selected part after rotation, used for
    /// snapping and pointer-relative placement.
    snap_bbox: [f64; 4],
    /// Collision bounding box of the main selected part, used for stock clamping.
    collision_bbox: [f64; 4],
}

fn frame_from_drag(
    index: &CollisionIndex,
    indices: &[usize],
    selected: usize,
    snap_bbox: [f64; 4],
) -> Option<SelectionFrame> {
    let selected_pos = indices.iter().position(|&i| i == selected)?;
    let base_polys: Vec<Polygon<f64>> = indices
        .iter()
        .map(|&i| index.polygons.get(i).cloned())
        .collect::<Option<Vec<_>>>()?;
    let base_bboxes: Vec<[f64; 4]> = indices
        .iter()
        .map(|&i| index.bboxes.get(i).copied())
        .collect::<Option<Vec<_>>>()?;
    let part_nos: Vec<usize> = indices
        .iter()
        .map(|&i| index.part_nos.get(i).copied())
        .collect::<Option<Vec<_>>>()?;
    Some(SelectionFrame {
        base_polys,
        base_bboxes,
        part_nos,
        snap_bbox,
        collision_bbox: index.bboxes[indices[selected_pos]],
    })
}

fn frame_from_rotation(
    sheet: &SheetPlan,
    indices: &[usize],
    selected: usize,
    delta_deg: f64,
    specs: &[PartSpec],
) -> Option<SelectionFrame> {
    if !indices.contains(&selected) {
        return None;
    }
    let selected_bbox = sheet.placements[selected].bbox;
    let pivot = [
        (selected_bbox[0] + selected_bbox[2]) / 2.0,
        (selected_bbox[1] + selected_bbox[3]) / 2.0,
    ];
    let mut base_polys = Vec::with_capacity(indices.len());
    let mut base_bboxes = Vec::with_capacity(indices.len());
    let mut part_nos = Vec::with_capacity(indices.len());
    let mut snap_bbox = selected_bbox;
    let mut collision_bbox = selected_bbox;
    for &index in indices {
        let placement = sheet.placements.get(index)?;
        let spec = specs.get(placement.spec_index)?;
        let relative = [placement.x - pivot[0], placement.y - pivot[1]];
        let rotated = rotate_vec(relative, delta_deg);
        let new_x = pivot[0] + rotated[0];
        let new_y = pivot[1] + rotated[1];
        let new_rotation = (placement.rotation_deg + delta_deg).rem_euclid(360.0);
        let material = transform_polygon_mirrored(
            &spec.geometry.material,
            new_x,
            new_y,
            new_rotation,
            placement.mirrored,
        );
        let material_bbox = bbox(&material);
        let (collision, collision_bounds) = if spec.geometry.has_nested_islands {
            let collision = transform_polygon_mirrored(
                &spec.geometry.silhouette,
                new_x,
                new_y,
                new_rotation,
                placement.mirrored,
            );
            let bounds = bbox(&collision);
            (collision, bounds)
        } else {
            (material, material_bbox)
        };
        if index == selected {
            snap_bbox = material_bbox;
            collision_bbox = collision_bounds;
        }
        base_bboxes.push(collision_bounds);
        base_polys.push(collision);
        part_nos.push(placement.part_no);
    }
    Some(SelectionFrame {
        base_polys,
        base_bboxes,
        part_nos,
        snap_bbox,
        collision_bbox,
    })
}

fn sheet_others(
    sheet: &SheetPlan,
    moved: &HashSet<usize>,
) -> (Vec<(f64, f64, usize)>, Vec<(f64, f64, usize)>) {
    let mut x = Vec::new();
    let mut y = Vec::new();
    for (index, placement) in sheet.placements.iter().enumerate() {
        if moved.contains(&index) {
            continue;
        }
        x.push((placement.bbox[0], placement.bbox[2], placement.part_no));
        y.push((placement.bbox[1], placement.bbox[3], placement.part_no));
    }
    (x, y)
}

fn clamp_frame_translation(frame: &SelectionFrame, sheet: &SheetPlan, raw: [f64; 2]) -> [f64; 2] {
    let bbox = frame.collision_bbox;
    let clamp_one = |value: f64, low: f64, high: f64| {
        if low <= high {
            value.clamp(low, high)
        } else {
            (low + high) / 2.0
        }
    };
    [
        clamp_one(raw[0], -bbox[0], sheet.width - bbox[2]),
        clamp_one(raw[1], -bbox[1], sheet.height - bbox[3]),
    ]
}

fn check_frame(
    frame: &SelectionFrame,
    index: &CollisionIndex,
    static_indices: &[usize],
    sheet: &SheetPlan,
    translation: [f64; 2],
) -> EditCheck {
    let width = sheet.width;
    let height = sheet.height;
    let edge = sheet.edge_clearance;
    let gap = sheet.gap_mm;
    let lo = edge - BOUNDS_TOL_MM;
    let max_x = width - edge + BOUNDS_TOL_MM;
    let max_y = height - edge + BOUNDS_TOL_MM;
    let mut out = EditCheck {
        valid: true,
        ..Default::default()
    };
    let mut moved_polys: Vec<Polygon<f64>> = Vec::with_capacity(frame.base_polys.len());
    let mut moved_bboxes: Vec<[f64; 4]> = Vec::with_capacity(frame.base_bboxes.len());
    for (slot, base_bbox) in frame.base_bboxes.iter().enumerate() {
        let bounds = [
            base_bbox[0] + translation[0],
            base_bbox[1] + translation[1],
            base_bbox[2] + translation[0],
            base_bbox[3] + translation[1],
        ];
        let raw_margin = bounds[0]
            .min(bounds[1])
            .min(width - bounds[2])
            .min(height - bounds[3]);
        let margin = raw_margin.max(0.0);
        out.min_edge_mm = Some(
            out.min_edge_mm
                .map_or(margin, |current: f64| current.min(margin)),
        );
        if out.valid && (bounds[0] < lo || bounds[1] < lo || bounds[2] > max_x || bounds[3] > max_y)
        {
            out.valid = false;
            out.message = Some(if raw_margin < 0.0 {
                format!(
                    "#{} extends {:.2} mm outside the stock; required {edge:.2} mm edge clearance.",
                    frame.part_nos[slot], -raw_margin
                )
            } else {
                format!(
                    "#{} is {margin:.2} mm from the sheet edge; required {edge:.2} mm.",
                    frame.part_nos[slot]
                )
            });
        }
        let base_poly = &frame.base_polys[slot];
        moved_polys.push(if translation[0] == 0.0 && translation[1] == 0.0 {
            base_poly.clone()
        } else {
            translate_polygon(base_poly, translation[0], translation[1])
        });
        moved_bboxes.push(bounds);
    }
    for (slot, moved_poly) in moved_polys.iter().enumerate() {
        let moved_bbox = moved_bboxes[slot];
        for &other in static_indices {
            let lower = bbox_distance(moved_bbox, index.bboxes[other]);
            if out.min_gap_mm.is_some_and(|current| lower >= current) {
                continue;
            }
            let distance: f64 = Euclidean.distance(moved_poly, &index.polygons[other]);
            if out.min_gap_mm.map_or(true, |current| distance < current) {
                out.min_gap_mm = Some(distance);
                out.nearest_part = Some(index.part_nos[other]);
            }
            if distance < gap - GAP_TOL_MM && out.valid {
                out.valid = false;
                out.message = Some(format!(
                    "#{} and #{} are {distance:.2} mm apart; required {gap:.2} mm.",
                    frame.part_nos[slot], index.part_nos[other]
                ));
            }
        }
    }
    out
}

#[derive(Clone)]
struct FrameCandidate {
    translation: [f64; 2],
    adjustment: f64,
    label: Option<String>,
    check: EditCheck,
}

fn frame_candidates(
    frame: &SelectionFrame,
    index: &CollisionIndex,
    static_indices: &[usize],
    sheet: &SheetPlan,
    raw: [f64; 2],
    max_distance: f64,
    limit: usize,
    x_others: &[(f64, f64, usize)],
    y_others: &[(f64, f64, usize)],
) -> Vec<FrameCandidate> {
    let raw_clamped = clamp_frame_translation(frame, sheet, raw);
    let adjustment_of = |delta: [f64; 2]| (delta[0] - raw[0]).abs() + (delta[1] - raw[1]).abs();
    let x_options = snap_options(
        raw_clamped[0],
        frame.snap_bbox[0],
        frame.snap_bbox[2],
        sheet.width,
        sheet.edge_clearance,
        sheet.gap_mm,
        x_others,
        max_distance,
        limit,
    );
    let y_options = snap_options(
        raw_clamped[1],
        frame.snap_bbox[1],
        frame.snap_bbox[3],
        sheet.height,
        sheet.edge_clearance,
        sheet.gap_mm,
        y_others,
        max_distance,
        limit,
    );
    let mut x_candidates = vec![SnapOption {
        translation: raw_clamped[0],
        label: None,
    }];
    x_candidates.extend(x_options);
    let mut y_candidates = vec![SnapOption {
        translation: raw_clamped[1],
        label: None,
    }];
    y_candidates.extend(y_options);

    let mut candidates = Vec::new();
    let raw_check = check_frame(frame, index, static_indices, sheet, raw_clamped);
    candidates.push(FrameCandidate {
        translation: raw_clamped,
        adjustment: adjustment_of(raw_clamped),
        label: None,
        check: raw_check,
    });
    for x in &x_candidates {
        for y in &y_candidates {
            if x.label.is_none() && y.label.is_none() {
                continue;
            }
            let translation = [x.translation, y.translation];
            let check = check_frame(frame, index, static_indices, sheet, translation);
            candidates.push(FrameCandidate {
                translation,
                adjustment: adjustment_of(translation),
                label: combine_labels(&x.label, &y.label),
                check,
            });
        }
    }
    candidates.sort_by(|a, b| a.adjustment.total_cmp(&b.adjustment));
    candidates
}

fn raw_candidate(candidates: &[FrameCandidate]) -> &FrameCandidate {
    candidates
        .iter()
        .find(|candidate| candidate.label.is_none())
        .expect("raw candidate always exists")
}

/// The editor's snap preference: if a valid snapped position is nearby, use the
/// nearest one even when the raw position is already valid; otherwise keep the
/// raw position if it is valid.
fn choose_base_candidate(candidates: &[FrameCandidate]) -> Option<FrameCandidate> {
    let snapped = candidates
        .iter()
        .filter(|candidate| candidate.check.valid && candidate.label.is_some())
        .min_by(|a, b| a.adjustment.total_cmp(&b.adjustment));
    if let Some(candidate) = snapped {
        return Some(candidate.clone());
    }
    candidates
        .iter()
        .find(|candidate| candidate.check.valid && candidate.label.is_none())
        .cloned()
}

fn rotation_deltas(step_deg: f64) -> Vec<f64> {
    let mut deltas = Vec::new();
    if step_deg <= 0.0 {
        return deltas;
    }
    let mut k = 1;
    loop {
        let delta = k as f64 * step_deg;
        if delta > 180.0 + 1e-9 {
            break;
        }
        deltas.push(delta);
        if (delta - 180.0).abs() > 1e-9 {
            deltas.push(-delta);
        }
        k += 1;
    }
    deltas
}

fn auto_rotation_label(delta_deg: f64) -> String {
    if (delta_deg - 180.0).abs() < 1e-9 || (delta_deg + 180.0).abs() < 1e-9 {
        "auto-rotated 180°".to_owned()
    } else if delta_deg > 0.0 {
        format!("auto-rotated {:.0}° left", delta_deg)
    } else {
        format!("auto-rotated {:.0}° right", delta_deg.abs())
    }
}

fn rings_close(a: &LineString<f64>, b: &LineString<f64>) -> bool {
    a.0.len() == b.0.len()
        && a.0.iter().all(|left| {
            b.0.iter()
                .any(|right| (left.x - right.x).abs() < 1e-6 && (left.y - right.y).abs() < 1e-6)
        })
}

fn polygons_close(a: &Polygon<f64>, b: &Polygon<f64>) -> bool {
    rings_close(a.exterior(), b.exterior())
        && a.interiors().len() == b.interiors().len()
        && a.interiors()
            .iter()
            .zip(b.interiors().iter())
            .all(|(left, right)| rings_close(left, right))
}

/// True when every selected collision polygon is unchanged by the rotation
/// (for example a square or a round part at 90 degree steps).  Such a frame
/// must not trigger auto-rotation.
fn frames_equivalent(a: &SelectionFrame, b: &SelectionFrame) -> bool {
    a.base_polys.len() == b.base_polys.len()
        && a.base_bboxes.len() == b.base_bboxes.len()
        && a.base_bboxes
            .iter()
            .zip(b.base_bboxes.iter())
            .all(|(l, r)| {
                (l[0] - r[0]).abs() < 1e-6
                    && (l[1] - r[1]).abs() < 1e-6
                    && (l[2] - r[2]).abs() < 1e-6
                    && (l[3] - r[3]).abs() < 1e-6
            })
        && a.base_polys
            .iter()
            .zip(b.base_polys.iter())
            .all(|(left, right)| polygons_close(left, right))
}

/// Outcome of dragging: the chosen rotation (relative to the drag start) and
/// translation to apply to the original selection.
#[derive(Clone)]
pub struct DragSolution {
    pub rotation_delta_deg: f64,
    pub translation: [f64; 2],
    pub check: EditCheck,
    pub label: Option<String>,
}

/// Reusable drag solver.  The collision index and rotated frames are built once
/// at drag start; each pointer move only evaluates snap candidates against the
/// cached static geometry instead of rebuilding the whole sheet.
pub struct DragSolver {
    pub base: SheetPlan,
    pub selected: usize,
    pub indices: Vec<usize>,
    pub pivot: [f64; 2],
    index: CollisionIndex,
    static_indices: Vec<usize>,
    x_others: Vec<(f64, f64, usize)>,
    y_others: Vec<(f64, f64, usize)>,
    frames: Vec<(f64, SelectionFrame)>,
    auto_rotate: bool,
    previous_delta: f64,
}

impl DragSolver {
    pub fn new(
        base: &SheetPlan,
        selected: usize,
        specs: &[PartSpec],
        step_deg: f64,
        auto_rotate: bool,
    ) -> Option<Self> {
        if selected >= base.placements.len() {
            return None;
        }
        let indices = selection_indices(base, selected);
        let index = CollisionIndex::new(base, specs);
        let moved: HashSet<usize> = indices.iter().copied().collect();
        let static_indices: Vec<usize> = (0..index.len())
            .filter(|index| !moved.contains(index))
            .collect();
        let (x_others, y_others) = sheet_others(base, &moved);
        let bbox = base.placements[selected].bbox;
        let pivot = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
        let mut frames = vec![(0.0, frame_from_drag(&index, &indices, selected, bbox)?)];
        if auto_rotate {
            for delta in rotation_deltas(step_deg) {
                if let Some(frame) = frame_from_rotation(base, &indices, selected, delta, specs) {
                    if !frames_equivalent(&frames[0].1, &frame) {
                        frames.push((delta, frame));
                    }
                }
            }
        }
        Some(Self {
            base: base.clone(),
            selected,
            indices,
            pivot,
            index,
            static_indices,
            x_others,
            y_others,
            frames,
            auto_rotate,
            previous_delta: 0.0,
        })
    }

    pub fn solve(&mut self, raw_translation: [f64; 2]) -> DragSolution {
        let base_frame = &self.frames[0].1;
        let base_candidates = frame_candidates(
            base_frame,
            &self.index,
            &self.static_indices,
            &self.base,
            raw_translation,
            SNAP_DISTANCE_MM,
            5,
            &self.x_others,
            &self.y_others,
        );
        if let Some(candidate) = choose_base_candidate(&base_candidates) {
            self.previous_delta = 0.0;
            return DragSolution {
                rotation_delta_deg: 0.0,
                translation: candidate.translation,
                check: candidate.check,
                label: candidate.label,
            };
        }
        let raw = raw_candidate(&base_candidates).clone();
        if !self.auto_rotate || self.frames.len() <= 1 {
            self.previous_delta = 0.0;
            return DragSolution {
                rotation_delta_deg: 0.0,
                translation: raw.translation,
                check: raw.check,
                label: raw.label,
            };
        }

        // Base orientation cannot be placed validly: try the rotated frames and
        // pick the nearest valid snapped position, preferring the previous
        // orientation to avoid flicker.
        let previous = self.previous_delta;
        let mut frame_order: Vec<usize> = (1..self.frames.len()).collect();
        frame_order.sort_by_key(|&index| {
            if (self.frames[index].0 - previous).abs() < 1e-6 {
                0
            } else {
                1
            }
        });
        let mut best: Option<(f64, f64, DragSolution)> = None;
        for frame_index in frame_order {
            let (delta, frame) = &self.frames[frame_index];
            let candidates = frame_candidates(
                frame,
                &self.index,
                &self.static_indices,
                &self.base,
                raw_translation,
                AUTO_ROTATE_SEARCH_MM,
                4,
                &self.x_others,
                &self.y_others,
            );
            let Some(candidate) = candidates.iter().find(|candidate| candidate.check.valid) else {
                continue;
            };
            let penalty = if previous.abs() > 1e-9 && (*delta - previous).abs() > 1e-6 {
                AUTO_ROTATE_SWITCH_PENALTY_MM
            } else {
                0.0
            };
            let score = candidate.adjustment + penalty + delta.abs() * 0.0001;
            let label = match candidate.label.as_deref() {
                Some(snap) => Some(format!("{}; {snap}", auto_rotation_label(*delta))),
                None => Some(auto_rotation_label(*delta)),
            };
            let solution = DragSolution {
                rotation_delta_deg: *delta,
                translation: candidate.translation,
                check: candidate.check.clone(),
                label,
            };
            // A raw-valid position in the preferred orientation is the best
            // possible result; stop evaluating the other orientations.
            if candidate.adjustment <= 1e-6
                && (previous.abs() < 1e-9 || (*delta - previous).abs() < 1e-6)
            {
                self.previous_delta = *delta;
                return solution;
            }
            if best
                .as_ref()
                .is_none_or(|(best_score, _, _)| score < *best_score)
            {
                best = Some((score, *delta, solution));
            }
        }
        if let Some((_, delta, solution)) = best {
            self.previous_delta = delta;
            solution
        } else {
            self.previous_delta = 0.0;
            DragSolution {
                rotation_delta_deg: 0.0,
                translation: raw.translation,
                check: raw.check,
                label: raw.label,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartGeometry, PartSpec};
    use geo::{Coord, LineString};
    use std::path::PathBuf;

    fn rect_part(side: f64, quantity: usize, index: usize) -> PartSpec {
        let ring = LineString::new(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: side, y: 0.0 },
            Coord { x: side, y: side },
            Coord { x: 0.0, y: side },
            Coord { x: 0.0, y: 0.0 },
        ]);
        let poly = Polygon::new(ring, vec![]);
        PartSpec {
            source: PathBuf::from(format!("part-{index}.dxf")),
            item: format!("P{index}"),
            description: "test".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 1.0,
            quantity,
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

    fn placement(spec_index: usize, part_no: usize, x: f64, y: f64, side: f64) -> SheetPlacement {
        let ring = LineString::new(vec![
            Coord { x, y },
            Coord { x: x + side, y },
            Coord {
                x: x + side,
                y: y + side,
            },
            Coord { x, y: y + side },
            Coord { x, y },
        ]);
        SheetPlacement {
            spec_index,
            copy_index: part_no - 1,
            x,
            y,
            rotation_deg: 0.0,
            mirrored: false,
            polygon: Polygon::new(ring, vec![]),
            bbox: [x, y, x + side, y + side],
            inside_hole: false,
            part_no,
        }
    }

    fn sheet(placements: Vec<SheetPlacement>) -> SheetPlan {
        SheetPlan {
            material: "S235JR".into(),
            thickness_mm: 1.0,
            sheet_index: 1,
            sheet_count: 1,
            width: 200.0,
            height: 200.0,
            edge_clearance: 10.0,
            gap_mm: 1.0,
            engine: "test".into(),
            placements,
        }
    }

    #[test]
    fn check_rejects_edge_and_clearance_violations() {
        let specs = vec![rect_part(20.0, 3, 0)];
        let good = sheet(vec![
            placement(0, 1, 10.0, 10.0, 20.0),
            placement(0, 2, 31.0, 10.0, 20.0),
            placement(0, 3, 10.0, 31.0, 20.0),
        ]);
        let result = check_sheet(&good, &specs, None);
        assert!(result.valid, "{:?}", result.message);
        assert!((result.min_edge_mm.unwrap() - 10.0).abs() < 1e-9);
        assert!((result.min_gap_mm.unwrap() - 1.0).abs() < 1e-9);

        let tight = sheet(vec![
            placement(0, 1, 10.0, 10.0, 20.0),
            placement(0, 2, 30.5, 10.0, 20.0),
        ]);
        let result = check_sheet(&tight, &specs, None);
        assert!(!result.valid);
        assert!(
            result.message.as_deref().unwrap().contains("1.00 mm"),
            "{result:?}"
        );

        let edge = sheet(vec![placement(0, 1, 5.0, 10.0, 20.0)]);
        let result = check_sheet(&edge, &specs, None);
        assert!(!result.valid);
        assert!(
            result.message.as_deref().unwrap().contains("sheet edge"),
            "{result:?}"
        );
    }

    #[test]
    fn snap_places_a_dragged_part_at_the_exact_gap() {
        let specs = vec![rect_part(20.0, 2, 0)];
        let base = sheet(vec![
            placement(0, 1, 10.0, 10.0, 20.0),
            placement(0, 2, 120.0, 10.0, 20.0),
        ]);
        // Raw x = 31.5 is 0.5 mm off; the 1 mm gap snap at x=31 is chosen.
        let result = snap_translation(&base, 1, &[1], [-88.5, 0.0], &specs);
        assert!(result.check.valid, "{:?}", result.check.message);
        assert_eq!(result.sheet.placements[1].x, 31.0);
        assert!(result
            .label
            .as_deref()
            .is_some_and(|label| label.contains("gap to part #1")));
    }

    #[test]
    fn rotating_and_moving_keeps_children_attached() {
        let specs = vec![rect_part(20.0, 1, 0)];
        let parent_poly = Polygon::new(
            LineString::new(vec![
                Coord { x: 10.0, y: 10.0 },
                Coord { x: 60.0, y: 10.0 },
                Coord { x: 60.0, y: 60.0 },
                Coord { x: 10.0, y: 60.0 },
                Coord { x: 10.0, y: 10.0 },
            ]),
            vec![LineString::new(vec![
                Coord { x: 20.0, y: 20.0 },
                Coord { x: 50.0, y: 20.0 },
                Coord { x: 50.0, y: 50.0 },
                Coord { x: 20.0, y: 50.0 },
                Coord { x: 20.0, y: 20.0 },
            ])],
        );
        let parent = SheetPlacement {
            spec_index: 0,
            copy_index: 0,
            x: 10.0,
            y: 10.0,
            rotation_deg: 0.0,
            mirrored: false,
            polygon: parent_poly,
            bbox: [10.0, 10.0, 60.0, 60.0],
            inside_hole: false,
            part_no: 1,
        };
        let child = placement(0, 2, 25.0, 25.0, 20.0);
        let base = sheet(vec![parent, child]);
        assert_eq!(selection_indices(&base, 0), vec![0, 1]);
        assert_eq!(hit_test(&base, [30.0, 30.0]), Some(1), "child is on top");
        assert!(check_sheet(&base, &specs, None).valid);
        let moved = transform_selection(&base, &[0, 1], [35.0, 35.0], 0.0, [50.0, 0.0], &specs);
        assert_eq!(moved.placements[0].x, 60.0);
        assert_eq!(moved.placements[1].x, 75.0);
    }

    #[test]
    fn mirrored_placement_keeps_its_reflection_through_drag_and_rotation() {
        // Asymmetric L profile so a lost reflection would change the polygon.
        let ring = LineString::new(vec![
            Coord { x: 0.0, y: 0.0 },
            Coord { x: 40.0, y: 0.0 },
            Coord { x: 40.0, y: 10.0 },
            Coord { x: 10.0, y: 10.0 },
            Coord { x: 10.0, y: 30.0 },
            Coord { x: 0.0, y: 30.0 },
            Coord { x: 0.0, y: 0.0 },
        ]);
        let poly = Polygon::new(ring, vec![]);
        let spec = PartSpec {
            source: PathBuf::from("l.dxf"),
            item: "L".into(),
            description: "mirror test".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 1.0,
            quantity: 1,
            geometry: PartGeometry {
                material: poly.clone(),
                silhouette: poly.clone(),
                net_area: 400.0,
                width: 40.0,
                height: 30.0,
                primitives: Vec::new(),
                has_nested_islands: false,
            },
            source_sha256: String::new(),
            index: 0,
            orientation_correction_deg: 0.0,
        };
        let specs = vec![spec];
        let mut p = placement(0, 1, 20.0, 20.0, 10.0);
        p.mirrored = true;
        p.rotation_deg = 90.0;
        p.polygon = transform_polygon_mirrored(&specs[0].geometry.material, p.x, p.y, 90.0, true);
        p.bbox = bbox(&p.polygon);
        let base = sheet(vec![p]);

        let moved = transform_selection(&base, &[0], [25.0, 25.0], 0.0, [5.0, 7.0], &specs);
        assert!(moved.placements[0].mirrored);
        let expected =
            transform_polygon_mirrored(&specs[0].geometry.material, 25.0, 27.0, 90.0, true);
        assert_eq!(moved.placements[0].polygon, expected);
        assert_eq!(moved.placements[0].bbox, bbox(&expected));

        let rotated = transform_selection(&base, &[0], [25.0, 25.0], 90.0, [0.0, 0.0], &specs);
        assert!(rotated.placements[0].mirrored);
        assert!((rotated.placements[0].rotation_deg - 180.0).abs() < 1e-9);
        let expected = transform_polygon_mirrored(
            &specs[0].geometry.material,
            rotated.placements[0].x,
            rotated.placements[0].y,
            rotated.placements[0].rotation_deg,
            true,
        );
        assert_eq!(rotated.placements[0].polygon, expected);
    }
}
