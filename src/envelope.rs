//! Conservative envelope engine with exact part-in-hole pre-nesting.
//!
//! The engine rectangles are the parts' axis-aligned bounding envelopes, so the
//! result is always conservative with respect to the exact material outlines.
//! Large cutouts are filled first with whole smaller parts (using their exact
//! material geometry and the requested clearance); those nested parts are then
//! removed from the rectangle packing problem.  A nested part can itself host
//! further parts in its own cutouts.  Every placement is validated exactly
//! against the source contours before it can be exported.
use std::collections::{BTreeMap, HashMap, VecDeque};

use geo::{Area, BoundingRect, Buffer, Covers, MultiPolygon, Polygon};

use crate::geometry::transform_polygon;
use crate::model::{EngineOutput, LaserNestError, LayoutConfig, PartSpec, RawPlacement};
use crate::rectpack::{self, RectInput};

/// Fractional anchor positions tried inside the shrunken hole region.
const FIT_ANCHORS: [f64; 5] = [0.5, 0.0, 1.0, 0.25, 0.75];

#[derive(Clone, Debug)]
struct Fit {
    guest_spec: usize,
    rotation_deg: f64,
    dx: f64,
    dy: f64,
}

#[derive(Clone, Debug)]
struct UnitNode {
    spec_index: usize,
    copy_index: usize,
    /// Rotation relative to the parent, degrees counter-clockwise.
    rotation_deg: f64,
    /// Local origin offset in the parent's local coordinates.
    dx: f64,
    dy: f64,
    children: Vec<usize>,
    parent: Option<usize>,
}

/// Part-in-hole hierarchy for one group.
#[derive(Clone, Debug)]
struct Prenest {
    pub nodes: Vec<UnitNode>,
    pub top_level: Vec<usize>,
    pub nested_count: usize,
    pub max_depth: usize,
}

fn ring_hole(ring: &geo::LineString<f64>) -> Polygon<f64> {
    Polygon::new(ring.clone(), vec![])
}

/// Shrink a hole by `clearance` and return the usable region components.
fn shrunken_region(hole: &Polygon<f64>, clearance: f64) -> Vec<Polygon<f64>> {
    let buffered: MultiPolygon<f64> = hole.buffer(-clearance);
    let mut parts: Vec<Polygon<f64>> = buffered.0;
    parts.retain(|p| p.unsigned_area() > 1e-6);
    parts.sort_by(|a, b| {
        b.unsigned_area()
            .partial_cmp(&a.unsigned_area())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    parts
}

fn region_bounds(regions: &[Polygon<f64>]) -> Option<(f64, f64, f64, f64)> {
    let mut b: Option<(f64, f64, f64, f64)> = None;
    for r in regions {
        let rb = r.bounding_rect()?;
        let (x0, y0, x1, y1) = (rb.min().x, rb.min().y, rb.max().x, rb.max().y);
        b = Some(match b {
            None => (x0, y0, x1, y1),
            Some((a, c, d, e)) => (a.min(x0), c.min(y0), d.max(x1), e.max(y1)),
        });
    }
    b
}

/// Find a rotation and translation placing the guest material inside `regions`.
fn fit_in_region(
    regions: &[Polygon<f64>],
    region_bbox: (f64, f64, f64, f64),
    guest: &Polygon<f64>,
    rotations: &[f64],
) -> Option<(f64, f64, f64)> {
    let (fx0, fy0, fx1, fy1) = region_bbox;
    for &rot in rotations {
        let rotated = transform_polygon(guest, 0.0, 0.0, rot);
        let gb = rotated.bounding_rect()?;
        let (gx0, gy0, gx1, gy1) = (gb.min().x, gb.min().y, gb.max().x, gb.max().y);
        if gx1 - gx0 > (fx1 - fx0) + 1e-6 || gy1 - gy0 > (fy1 - fy0) + 1e-6 {
            continue;
        }
        let xlo = fx0 - gx0;
        let xhi = fx1 - gx1;
        let ylo = fy0 - gy0;
        let yhi = fy1 - gy1;
        if xlo > xhi + 1e-6 || ylo > yhi + 1e-6 {
            continue;
        }
        for &fx in &FIT_ANCHORS {
            let tx = xlo + (xhi - xlo) * fx;
            for &fy in &FIT_ANCHORS {
                let ty = ylo + (yhi - ylo) * fy;
                let placed = transform_polygon(guest, tx, ty, rot);
                if regions.iter().any(|region| region.covers(&placed)) {
                    return Some((rot, tx, ty));
                }
            }
        }
    }
    None
}

fn ancestors(nodes: &[UnitNode], mut idx: usize) -> Vec<usize> {
    let mut out = Vec::new();
    while let Some(parent) = nodes[idx].parent {
        out.push(parent);
        idx = parent;
    }
    out
}

/// Build the part-in-hole hierarchy.  Only one part is placed directly per
/// host cutout; hierarchy depth is not artificially limited.  Files with
/// nested islands inside a cutout keep their holes closed.
fn build_prenest(
    specs: &[PartSpec],
    group: &[usize],
    gap_mm: f64,
    config: &LayoutConfig,
) -> Prenest {
    let mut nodes: Vec<UnitNode> = Vec::new();
    let mut by_spec: BTreeMap<usize, VecDeque<usize>> = BTreeMap::new();
    for &spec_index in group {
        let spec = &specs[spec_index];
        by_spec.entry(spec_index).or_default();
        for copy_index in 0..spec.quantity {
            let uid = nodes.len();
            nodes.push(UnitNode {
                spec_index,
                copy_index,
                rotation_deg: 0.0,
                dx: 0.0,
                dy: 0.0,
                children: Vec::new(),
                parent: None,
            });
            by_spec.get_mut(&spec_index).unwrap().push_back(uid);
        }
    }
    if !config.allow_hole_nesting {
        let top_level: Vec<usize> = (0..nodes.len()).collect();
        return Prenest {
            nodes,
            top_level,
            nested_count: 0,
            max_depth: 0,
        };
    }

    // Larger envelopes are tried as guests first.
    let mut specs_by_area: Vec<usize> = group.to_vec();
    specs_by_area.sort_by(|&a, &b| {
        let sa = &specs[a];
        let sb = &specs[b];
        let aa = sa.geometry.width * sa.geometry.height;
        let ab = sb.geometry.width * sb.geometry.height;
        ab.partial_cmp(&aa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| sa.index.cmp(&sb.index))
    });

    // Hole list per spec: (area, ring index), excluding nested-island plates.
    let mut hole_info: HashMap<usize, Vec<(f64, usize)>> = HashMap::new();
    for &spec_index in group {
        let spec = &specs[spec_index];
        let mut entries = Vec::new();
        if !spec.geometry.has_nested_islands {
            for (hole_idx, ring) in spec.geometry.material.interiors().iter().enumerate() {
                let hole = ring_hole(ring);
                let area = hole.unsigned_area();
                if area > 0.0 {
                    entries.push((area, hole_idx));
                }
            }
        }
        hole_info.insert(spec_index, entries);
    }

    let rotations = config.rotation_angles();
    let mut fit_cache: HashMap<(usize, usize), Vec<Fit>> = HashMap::new();

    let mut tasks: Vec<(f64, usize, usize, usize)> = Vec::new(); // (hole_area, uid, host node, hole_idx)
    for (uid, node) in nodes.iter().enumerate() {
        if let Some(holes) = hole_info.get(&node.spec_index) {
            for &(area, hole_idx) in holes {
                tasks.push((area, uid, uid, hole_idx));
            }
        }
    }
    tasks.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    // Keep 0.0499 mm extra clearance beyond the required gap.  The 0.0001 mm
    // numerical allowance keeps exact bounding-box fits (for example a round
    // part in a round hole, or a rotated rectangle filling its envelope) from
    // being rejected by floating-point noise in the inward buffer.
    let clearance = gap_mm + 0.0499;
    let mut nested_count = 0usize;
    for (_, _, host_idx, hole_idx) in tasks {
        let host_spec_index = nodes[host_idx].spec_index;
        let host_spec = &specs[host_spec_index];
        let ring = &host_spec.geometry.material.interiors()[hole_idx];
        let key = (host_spec_index, hole_idx);
        if !fit_cache.contains_key(&key) {
            let hole = ring_hole(ring);
            let regions = shrunken_region(&hole, clearance);
            let mut fits = Vec::new();
            if let Some(bbox) = region_bounds(&regions) {
                let (fx0, fy0, fx1, fy1) = bbox;
                let fw = fx1 - fx0;
                let fh = fy1 - fy0;
                for &guest_spec_index in &specs_by_area {
                    let guest = &specs[guest_spec_index];
                    let gw = guest.geometry.width;
                    let gh = guest.geometry.height;
                    if !((gw <= fw + 1e-6 && gh <= fh + 1e-6)
                        || (gh <= fw + 1e-6 && gw <= fh + 1e-6))
                    {
                        continue;
                    }
                    if let Some((rot, dx, dy)) =
                        fit_in_region(&regions, bbox, &guest.geometry.material, &rotations)
                    {
                        fits.push(Fit {
                            guest_spec: guest_spec_index,
                            rotation_deg: rot,
                            dx,
                            dy,
                        });
                    }
                }
            }
            fit_cache.insert(key, fits);
        }
        let fits = fit_cache.get(&key).cloned().unwrap_or_default();
        let host_ancestors = ancestors(&nodes, host_idx);
        for fit in fits {
            let queue = match by_spec.get_mut(&fit.guest_spec) {
                Some(q) => q,
                None => continue,
            };
            let mut guest: Option<usize> = None;
            let mut skipped: Vec<usize> = Vec::new();
            while let Some(candidate) = queue.pop_front() {
                if candidate == host_idx || host_ancestors.contains(&candidate) {
                    skipped.push(candidate);
                    continue;
                }
                guest = Some(candidate);
                break;
            }
            for s in skipped {
                queue.push_back(s);
            }
            if let Some(guest_idx) = guest {
                nodes[guest_idx].parent = Some(host_idx);
                nodes[guest_idx].rotation_deg = fit.rotation_deg;
                nodes[guest_idx].dx = fit.dx;
                nodes[guest_idx].dy = fit.dy;
                nodes[host_idx].children.push(guest_idx);
                nested_count += 1;
                break;
            }
        }
    }

    let top_level: Vec<usize> = (0..nodes.len())
        .filter(|&i| nodes[i].parent.is_none())
        .collect();
    let max_depth = top_level
        .iter()
        .map(|&i| subtree_depth(&nodes, i))
        .max()
        .unwrap_or(0);
    Prenest {
        nodes,
        top_level,
        nested_count,
        max_depth,
    }
}

fn subtree_depth(nodes: &[UnitNode], idx: usize) -> usize {
    if nodes[idx].children.is_empty() {
        0
    } else {
        1 + nodes[idx]
            .children
            .iter()
            .map(|&c| subtree_depth(nodes, c))
            .max()
            .unwrap_or(0)
    }
}

fn rotate_xy(x: f64, y: f64, angle_deg: f64) -> (f64, f64) {
    let (s, c) = angle_deg.to_radians().sin_cos();
    (x * c - y * s, x * s + y * c)
}

#[allow(clippy::too_many_arguments)]
fn emit_node(
    node_idx: usize,
    x: f64,
    y: f64,
    rotation_deg: f64,
    sheet: usize,
    prenest: &Prenest,
    out: &mut Vec<RawPlacement>,
) {
    let node = &prenest.nodes[node_idx];
    out.push(RawPlacement {
        spec_index: node.spec_index,
        copy_index: node.copy_index,
        x,
        y,
        rotation_deg: rotation_deg.rem_euclid(360.0),
        mirrored: false,
        sheet,
    });
    for &child_idx in &node.children {
        let child = &prenest.nodes[child_idx];
        let (cx, cy) = rotate_xy(child.dx, child.dy, rotation_deg);
        emit_node(
            child_idx,
            x + cx,
            y + cy,
            rotation_deg + child.rotation_deg,
            sheet,
            prenest,
            out,
        );
    }
}

/// Names of specs whose cutouts are opened for part-in-part in the true-shape
/// engine: a cutout qualifies only when another part's bounding box plus
/// spacing on both sides fits inside the cutout's bounding box.  Files with
/// nested islands are never opened.
pub fn fit_capable_specs(
    specs: &[PartSpec],
    group: &[usize],
    gap_mm: f64,
) -> std::collections::HashSet<usize> {
    let options: Vec<(usize, f64, f64, usize)> = group
        .iter()
        .map(|&i| {
            let s = &specs[i];
            (i, s.geometry.width, s.geometry.height, s.quantity)
        })
        .collect();
    let mut capable = std::collections::HashSet::new();
    for &spec_index in group {
        let spec = &specs[spec_index];
        if spec.geometry.has_nested_islands {
            continue;
        }
        let mut guests: Vec<usize> = Vec::new();
        for ring in spec.geometry.material.interiors() {
            let hole = ring_hole(ring);
            if hole.unsigned_area() <= 1e-6 {
                continue;
            }
            let hb = match hole.bounding_rect() {
                Some(b) => b,
                None => continue,
            };
            let hw = hb.max().x - hb.min().x;
            let hh = hb.max().y - hb.min().y;
            for &(gname, gw, gh, gqty) in &options {
                if gqty < 1 {
                    continue;
                }
                if gname == spec_index && gqty < 2 {
                    continue;
                }
                if (gw + 2.0 * gap_mm <= hw + 1e-6 && gh + 2.0 * gap_mm <= hh + 1e-6)
                    || (gh + 2.0 * gap_mm <= hw + 1e-6 && gw + 2.0 * gap_mm <= hh + 1e-6)
                {
                    if !guests.contains(&gname) {
                        guests.push(gname);
                    }
                }
            }
        }
        if !guests.is_empty() {
            capable.insert(spec_index);
        }
    }
    capable
}

/// Run the envelope engine with part-in-hole pre-nesting and conservative
/// rectangle packing.  Placements are returned in final stock coordinates.
pub fn run_envelope(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
    gap_mm: f64,
) -> Result<EngineOutput, LaserNestError> {
    let prenest = build_prenest(specs, group, gap_mm, config);
    if prenest.top_level.is_empty() {
        return Err(LaserNestError::engine("No top-level pieces to place."));
    }
    let usable_w = config.usable_width();
    let usable_h = config.usable_length();
    for &node_idx in &prenest.top_level {
        let spec = &specs[prenest.nodes[node_idx].spec_index];
        let w = spec.geometry.width;
        let h = spec.geometry.height;
        if !((w <= usable_w + 1e-6 && h <= usable_h + 1e-6)
            || (h <= usable_w + 1e-6 && w <= usable_h + 1e-6))
        {
            return Err(LaserNestError::engine(format!(
                "{} ({:.1} x {:.1} mm) does not fit inside the {:.0} x {:.0} mm usable area.",
                spec.source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("part"),
                w,
                h,
                usable_w,
                usable_h
            )));
        }
    }

    let container_w = usable_w + gap_mm;
    let container_h = usable_h + gap_mm;
    let top_nodes = &prenest.top_level;
    let inputs: Vec<RectInput> = top_nodes
        .iter()
        .enumerate()
        .map(|(i, &node_idx)| {
            let spec = &specs[prenest.nodes[node_idx].spec_index];
            RectInput {
                width: spec.geometry.width + gap_mm,
                height: spec.geometry.height + gap_mm,
                id: i,
            }
        })
        .collect();
    let placed = rectpack::pack_best(&inputs, container_w, container_h, true, top_nodes.len())
        .ok_or_else(|| {
            LaserNestError::engine("Envelope packer could not place all top-level pieces.")
        })?;
    let sheet_count = rectpack::bin_count(&placed);
    let mut per_top: Vec<Option<rectpack::PlacedRect>> = vec![None; top_nodes.len()];
    for p in placed {
        if p.id < per_top.len() {
            per_top[p.id] = Some(p);
        }
    }

    let edge = config.edge_clearance;
    let mut placements: Vec<RawPlacement> = Vec::new();
    for (top_pos, &node_idx) in top_nodes.iter().enumerate() {
        let p = per_top[top_pos]
            .ok_or_else(|| LaserNestError::engine("Packer omitted a top-level piece."))?;
        let spec = &specs[prenest.nodes[node_idx].spec_index];
        let gap = gap_mm;
        let gw = spec.geometry.width + gap;
        let gh = spec.geometry.height + gap;
        let rotated = (p.width - gh).abs() <= 1e-6
            && (p.height - gw).abs() <= 1e-6
            && (p.width - gw).abs() > 1e-6;
        let (tx, ty, rot) = if rotated {
            (p.x + spec.geometry.height + edge, p.y + edge, 90.0)
        } else {
            (p.x + edge, p.y + edge, 0.0)
        };
        emit_node(node_idx, tx, ty, rot, p.bin, &prenest, &mut placements);
    }

    let engine = if prenest.nested_count > 0 {
        "envelope+holes".to_string()
    } else {
        "envelope".to_string()
    };
    let mut notes = Vec::new();
    if prenest.nested_count > 0 {
        notes.push(format!(
            "{} part(s) nested inside cutouts ({} top-level piece(s)).",
            prenest.nested_count,
            prenest.top_level.len()
        ));
    }
    let details = serde_json::json!({
        "prenest_nested": prenest.nested_count,
        "prenest_top_units": prenest.top_level.len(),
        "prenest_max_depth": prenest.max_depth,
        "packer": "MaxRects BSSF/BAF/BL/BLSF x Area/Perimeter/LongSide, Bin-Best-Fit",
        "gap_mm": gap_mm,
        "container_mm": [container_w, container_h],
    });
    Ok(EngineOutput {
        engine,
        placements,
        sheet_count,
        nested_parts: prenest.nested_count,
        details,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(w: f64, h: f64) -> Polygon<f64> {
        use geo::{Coord, LineString};
        Polygon::new(
            LineString::new(vec![
                Coord { x: 0.0, y: 0.0 },
                Coord { x: w, y: 0.0 },
                Coord { x: w, y: h },
                Coord { x: 0.0, y: h },
                Coord { x: 0.0, y: 0.0 },
            ]),
            vec![],
        )
    }

    #[test]
    fn shrunk_region_of_rectangle() {
        let hole = rect(100.0, 80.0);
        let regions = shrunken_region(&hole, 5.0);
        assert_eq!(regions.len(), 1);
        let b = regions[0].bounding_rect().unwrap();
        assert!((b.min().x - 5.0).abs() < 1e-6);
        assert!((b.max().x - 95.0).abs() < 1e-6);
        assert!((b.min().y - 5.0).abs() < 1e-6);
        assert!((b.max().y - 75.0).abs() < 1e-6);
    }

    #[test]
    fn fit_in_region_centers_smaller_part() {
        let hole = rect(100.0, 80.0);
        let regions = shrunken_region(&hole, 5.0);
        let bbox = region_bounds(&regions).unwrap();
        let guest = rect(40.0, 20.0);
        let fit = fit_in_region(&regions, bbox, &guest, &[0.0, 90.0]).expect("guest fits");
        assert_eq!(fit.0, 0.0);
        let placed = transform_polygon(&guest, fit.1, fit.2, fit.0);
        assert!(regions[0].covers(&placed));
    }

    #[test]
    fn fit_in_region_rotates_guest() {
        let hole = rect(30.0, 60.0);
        let regions = shrunken_region(&hole, 5.0);
        let bbox = region_bounds(&regions).unwrap();
        let guest = rect(50.0, 20.0);
        let fit = fit_in_region(&regions, bbox, &guest, &[0.0, 90.0]).expect("rotated guest fits");
        assert_eq!(fit.0, 90.0);
        let placed = transform_polygon(&guest, fit.1, fit.2, fit.0);
        assert!(regions[0].covers(&placed));
    }

    #[test]
    fn too_large_guest_does_not_fit() {
        let hole = rect(60.0, 60.0);
        let regions = shrunken_region(&hole, 5.0);
        let bbox = region_bounds(&regions).unwrap();
        let guest = rect(58.0, 20.0);
        assert!(fit_in_region(&regions, bbox, &guest, &[0.0, 90.0]).is_none());
    }
}
