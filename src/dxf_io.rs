//! DXF reading and writing through `acadrust` (pure Rust).
use std::path::Path;

use acadrust::entities::Ellipse;
use acadrust::{
    Circle, DxfReader, DxfVersion, DxfWriter, EntityType, Line, LwPolyline, Vector2, Vector3,
};

use crate::geometry::{build_part_geometry, ocs_to_wcs, RawEntity, RawPath, RawPrimitive3D};
use crate::model::{
    CutPrimitive, LaserNestError, PartGeometry, PartSpec, SheetPlan, StockBorderMode,
};

const FLATTEN_TOLERANCE_MM: f64 = 0.02;
const LAYER: &str = "0";
const STOCK_LAYER: &str = "STOCK";

fn v2a(v: Vector3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn entity_name(entity: &EntityType) -> &'static str {
    // Let the entity report its own DXF type name. The previous hand-written
    // subset fell back to "unsupported" for entities it did not list (e.g.
    // POINT, INSERT, HATCH, RAY), hiding which cut entity was rejected.
    entity.as_entity().entity_type()
}

fn closed_chain(mut pts: Vec<[f64; 3]>, closed: bool) -> (Vec<[f64; 3]>, bool) {
    if !closed || pts.len() < 2 {
        return (pts, closed);
    }
    let first = pts[0];
    let last = *pts.last().unwrap();
    let d = ((first[0] - last[0]).powi(2)
        + (first[1] - last[1]).powi(2)
        + (first[2] - last[2]).powi(2))
    .sqrt();
    if d > 1e-7 {
        pts.push(first);
    }
    (pts, true)
}

/// Number of chord segments used to approximate an arc/circle of `radius`
/// spanning `angle_span` radians.
///
/// The reference PDMFABEXPORT processing flattened curves through ezdxf's path
/// converter, which splits them into cubic Bezier pieces of at most a quarter
/// turn and adaptively subdivides each piece from four segments upward by
/// powers of two.  Matching that vertex density matters for no-fit-polygon
/// nesting quality: the same physical outline with 10 versus 16 segments per
/// quarter arc can change which candidate placements the NFP search evaluates.
fn arc_segments(radius: f64, angle_span: f64, tolerance: f64) -> usize {
    let r = radius.abs();
    let span = angle_span.abs();
    if r <= 1e-12 || span <= 1e-12 {
        return 1;
    }
    let tol = tolerance.clamp(1e-6, r * 0.999_999);
    let chord = 2.0 * (2.0 * r * tol - tol * tol).max(0.0).sqrt();
    let alpha = 2.0 * (chord / (2.0 * r)).clamp(-1.0, 1.0).asin();
    let alpha = alpha.max(1e-9);
    let pieces = (span / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let piece_span = span / pieces as f64;
    let needed = ((piece_span / alpha).ceil() as usize).max(4);
    let per_piece = needed.next_power_of_two().max(4);
    (per_piece * pieces).clamp(4, 4096)
}

fn sample_circle(center: Vector3, radius: f64, normal: Vector3) -> Vec<[f64; 3]> {
    let circle = Circle::from_center_radius(center, radius);
    let mut c = circle;
    c.normal = normal;
    let center = c.center_wcs();
    let (ax, ay) = c.axes_wcs();
    let n = arc_segments(radius, std::f64::consts::TAU, FLATTEN_TOLERANCE_MM);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        let p = center + ax * (radius * a.cos()) + ay * (radius * a.sin());
        pts.push(v2a(p));
    }
    pts
}

fn sample_arc(arc: &acadrust::Arc) -> Vec<[f64; 3]> {
    // acadrust's DXF reader stores ARC start/end angles in radians (DXF group
    // codes 50/51 are converted on read), so do not convert again here.
    let sweep = {
        let mut s = arc.end_angle - arc.start_angle;
        while s <= 0.0 {
            s += std::f64::consts::TAU;
        }
        s
    };
    let n = arc_segments(arc.radius, sweep, FLATTEN_TOLERANCE_MM).clamp(2, 4096);
    let start = arc.start_angle;
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let a = start + sweep * i as f64 / n as f64;
        pts.push(v2a(arc.point_at_angle_wcs(a)));
    }
    pts
}

/// Evaluate a (possibly rational) B-spline by homogeneous De Boor.
fn eval_bspline(
    cp: &[[f64; 3]],
    weights: &[f64],
    knots: &[f64],
    degree: usize,
    t: f64,
) -> Option<[f64; 4]> {
    let n = cp.len();
    let p = degree;
    if p == 0 || n < p + 1 || knots.len() < n + p + 1 {
        return None;
    }
    let lo = knots[p];
    let hi = knots[n];
    if !(lo.is_finite() && hi.is_finite()) {
        return None;
    }
    let mut t = t.clamp(lo, hi);
    let mut k = p;
    if t >= hi {
        k = n - 1;
        t = hi;
    } else {
        while k < n - 1 && t >= knots[k + 1] {
            k += 1;
        }
    }
    let w = |i: usize| -> f64 {
        if weights.is_empty() {
            1.0
        } else {
            weights.get(i).copied().unwrap_or(1.0)
        }
    };
    let mut d: Vec<[f64; 4]> = Vec::with_capacity(p + 1);
    for j in 0..=p {
        let idx = k + j - p;
        let wi = w(idx);
        d.push([cp[idx][0] * wi, cp[idx][1] * wi, cp[idx][2] * wi, wi]);
    }
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = k + j - p;
            let denom = knots[i + p + 1 - r] - knots[i];
            let alpha = if denom.abs() < 1e-15 {
                0.0
            } else {
                (t - knots[i]) / denom
            };
            for c in 0..4 {
                d[j][c] = d[j - 1][c] * (1.0 - alpha) + d[j][c] * alpha;
            }
        }
    }
    let result = d[p];
    if result[3].abs() < 1e-15 {
        None
    } else {
        Some(result)
    }
}

fn sample_spline(spline: &acadrust::Spline) -> Result<Vec<[f64; 3]>, LaserNestError> {
    let mut degree = spline.degree.max(0) as usize;
    let mut cp: Vec<[f64; 3]> = spline.control_points.iter().map(|p| v2a(*p)).collect();
    let mut knots = spline.knots.clone();
    let mut weights = spline.weights.clone();
    if cp.len() < 2 {
        if spline.fit_points.len() >= 2 {
            return Ok(spline.fit_points.iter().map(|p| v2a(*p)).collect());
        }
        return Err(LaserNestError::geometry(
            "SPLINE has no usable control points.",
        ));
    }
    if spline.flags.periodic {
        if let Some((p_cp, p_knots)) = spline.periodic_to_clamped_cubic() {
            cp = p_cp.iter().map(|p| v2a(*p)).collect();
            knots = p_knots;
            degree = 3;
            weights.clear();
        }
    }
    if degree == 0 {
        degree = 3.min(cp.len().saturating_sub(1));
    }
    if knots.len() < cp.len() + degree + 1 {
        knots = acadrust::Spline::generate_clamped_knots(degree, cp.len());
    }
    if weights.len() != cp.len() {
        weights.clear();
    }
    let lo = knots[degree];
    let hi = knots[cp.len()];
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
        if spline.fit_points.len() >= 2 {
            return Ok(spline.fit_points.iter().map(|p| v2a(*p)).collect());
        }
        return Err(LaserNestError::geometry(
            "SPLINE has an invalid knot vector.",
        ));
    }
    let mut breaks = vec![lo];
    for k in knots
        .iter()
        .skip(degree + 1)
        .take(cp.len().saturating_sub(degree).saturating_sub(1))
    {
        if *k > lo + 1e-12 && *k < hi - 1e-12 && (k - breaks.last().unwrap()).abs() > 1e-12 {
            breaks.push(*k);
        }
    }
    breaks.push(hi);

    fn eval(cp: &[[f64; 3]], weights: &[f64], knots: &[f64], degree: usize, t: f64) -> [f64; 3] {
        let h = eval_bspline(cp, weights, knots, degree, t).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        [h[0] / h[3], h[1] / h[3], h[2] / h[3]]
    }
    fn segment_dist(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
        let denom = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        if denom < 1e-18 {
            return (ap[0] * ap[0] + ap[1] * ap[1] + ap[2] * ap[2]).sqrt();
        }
        let t = ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / denom).clamp(0.0, 1.0);
        let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
        ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    }
    fn flatten_span(
        cp: &[[f64; 3]],
        weights: &[f64],
        knots: &[f64],
        degree: usize,
        a: f64,
        b: f64,
        pa: [f64; 3],
        pb: [f64; 3],
        depth: usize,
        out: &mut Vec<[f64; 3]>,
    ) {
        let mid_t = 0.5 * (a + b);
        let pm = eval(cp, weights, knots, degree, mid_t);
        if depth < 12 && segment_dist(pm, pa, pb) > FLATTEN_TOLERANCE_MM {
            flatten_span(cp, weights, knots, degree, a, mid_t, pa, pm, depth + 1, out);
            flatten_span(cp, weights, knots, degree, mid_t, b, pm, pb, depth + 3, out);
        } else {
            out.push(pb);
        }
    }

    let mut pts = Vec::new();
    let mut prev_t = breaks[0];
    let mut prev_p = eval(&cp, &weights, &knots, degree, prev_t);
    pts.push(prev_p);
    for b in breaks.iter().skip(1) {
        let mut span_out = Vec::new();
        let pb = eval(&cp, &weights, &knots, degree, *b);
        flatten_span(
            &cp,
            &weights,
            &knots,
            degree,
            prev_t,
            *b,
            prev_p,
            pb,
            0,
            &mut span_out,
        );
        pts.extend(span_out);
        prev_t = *b;
        prev_p = pb;
    }
    Ok(pts)
}

fn sample_ellipse(e: &Ellipse) -> (Vec<[f64; 3]>, bool) {
    let center = e.center;
    let major = e.major_axis;
    let r = (major.x * major.x + major.y * major.y + major.z * major.z).sqrt();
    if r < 1e-12 {
        return (vec![v2a(center)], false);
    }
    let x = major / r;
    let n = if (e.normal.x * e.normal.x + e.normal.y * e.normal.y + e.normal.z * e.normal.z).sqrt()
        < 1e-12
    {
        Vector3::new(0.0, 0.0, 1.0)
    } else {
        e.normal
    };
    let mut y = n.cross(&x);
    let yn = (y.x * y.x + y.y * y.y + y.z * y.z).sqrt();
    if yn < 1e-12 {
        y = Vector3::new(0.0, 0.0, 1.0);
    } else {
        y = y / yn;
    }
    let minor = y * (r * e.minor_axis_ratio);
    let mut sweep = e.end_parameter - e.start_parameter;
    let full = e.is_full();
    if sweep <= 0.0 {
        sweep += std::f64::consts::TAU;
    }
    let nsteps = arc_segments(r, sweep, FLATTEN_TOLERANCE_MM).clamp(8, 4096);
    let mut pts = Vec::with_capacity(nsteps + 1);
    for i in 0..=nsteps {
        let t = e.start_parameter + sweep * i as f64 / nsteps as f64;
        let p = center + major * t.cos() + minor * t.sin();
        pts.push(v2a(p));
    }
    let closed =
        full || (e.end_parameter - e.start_parameter).abs() >= std::f64::consts::TAU - 1e-6;
    (pts, closed)
}

fn flatten_lwpolyline(lw: &LwPolyline) -> (Vec<[f64; 3]>, bool) {
    let normal =
        if (lw.normal.x * lw.normal.x + lw.normal.y * lw.normal.y + lw.normal.z * lw.normal.z)
            .sqrt()
            < 1e-12
        {
            Vector3::new(0.0, 0.0, 1.0)
        } else {
            lw.normal
        };
    let vertices = &lw.vertices;
    if vertices.is_empty() {
        return (Vec::new(), lw.is_closed);
    }
    let to_wcs = |x: f64, y: f64| ocs_to_wcs([x, y, lw.elevation], [normal.x, normal.y, normal.z]);
    let mut pts: Vec<[f64; 3]> = Vec::new();
    let add = |p: [f64; 3], pts: &mut Vec<[f64; 3]>| {
        if pts
            .last()
            .map(|q| {
                ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
                    > 1e-9
            })
            .unwrap_or(true)
        {
            pts.push(p);
        }
    };
    let count = vertices.len();
    let segment_count = if lw.is_closed {
        count
    } else {
        count.saturating_sub(1)
    };
    for i in 0..segment_count {
        let a = &vertices[i];
        let b = &vertices[(i + 1) % count];
        let p0 = [a.location.x, a.location.y];
        let p1 = [b.location.x, b.location.y];
        add(to_wcs(p0[0], p0[1]), &mut pts);
        let bulge = a.bulge;
        let chord = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
        if bulge.abs() < 1e-12 || chord < 1e-12 {
            add(to_wcs(p1[0], p1[1]), &mut pts);
            continue;
        }
        let theta = 4.0 * bulge.atan();
        let half = theta / 2.0;
        let sin_half = half.sin().abs().max(1e-15);
        let r = chord / (2.0 * sin_half);
        let mid = [(p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0];
        let perp = [-(p1[1] - p0[1]) / chord, (p1[0] - p0[0]) / chord];
        let tan_half = half.tan();
        let off = if tan_half.abs() < 1e-12 {
            0.0
        } else {
            (chord / 2.0) / tan_half
        };
        let center = [mid[0] + perp[0] * off, mid[1] + perp[1] * off];
        let a0 = (p0[1] - center[1]).atan2(p0[0] - center[0]);
        let n = arc_segments(r, theta.abs(), FLATTEN_TOLERANCE_MM).clamp(2, 2048);
        for k in 1..=n {
            let ang = a0 + theta * k as f64 / n as f64;
            let x = center[0] + r * ang.cos();
            let y = center[1] + r * ang.sin();
            add(to_wcs(x, y), &mut pts);
        }
    }
    if lw.is_closed {
        if let Some(first) = pts.first().copied() {
            add(first, &mut pts);
        }
    }
    (pts, lw.is_closed)
}

fn raw_entity_from_acad(entity: &EntityType) -> Result<RawEntity, LaserNestError> {
    match entity {
        EntityType::Line(line) => {
            let s = v2a(line.start);
            let e = v2a(line.end);
            let mut path = vec![s, e];
            let _ = &mut path;
            Ok(RawEntity {
                primitive: RawPrimitive3D::Line { start: s, end: e },
                path: RawPath { points3d: path, closed: false },
                normal: Some(v2a(line.normal)),
            })
        }
        EntityType::Circle(circle) => {
            let center = circle.center_wcs();
            let pts = sample_circle(circle.center, circle.radius, circle.normal);
            let (pts, closed) = closed_chain(pts, true);
            Ok(RawEntity {
                primitive: RawPrimitive3D::Circle {
                    center: v2a(center),
                    radius: circle.radius,
                },
                path: RawPath { points3d: pts, closed },
                normal: Some(v2a(circle.normal)),
            })
        }
        EntityType::Arc(arc) => {
            let pts = sample_arc(arc);
            let (pts, closed) = closed_chain(pts, false);
            let primitive_points = pts.clone();
            Ok(RawEntity {
                primitive: RawPrimitive3D::Polyline {
                    points: primitive_points,
                    closed,
                },
                path: RawPath { points3d: pts, closed },
                normal: Some(v2a(arc.normal)),
            })
        }
        EntityType::Spline(spline) => {
            let mut pts = sample_spline(spline)?;
            let mut closed = spline.flags.closed || spline.flags.periodic;
            if pts.len() >= 2 {
                let a = pts[0];
                let b = *pts.last().unwrap();
                if ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() < 0.01 {
                    closed = true;
                }
            }
            if closed && pts.len() >= 2 {
                (pts, _) = closed_chain(pts, true);
            }
            let primitive_points = pts.clone();
            Ok(RawEntity {
                primitive: RawPrimitive3D::Polyline { points: primitive_points, closed },
                path: RawPath { points3d: pts, closed },
                normal: Some(v2a(spline.normal)),
            })
        }
        EntityType::Ellipse(ellipse) => {
            let (pts, closed) = sample_ellipse(ellipse);
            let (pts, closed) = closed_chain(pts, closed);
            let primitive_points = pts.clone();
            Ok(RawEntity {
                primitive: RawPrimitive3D::Polyline { points: primitive_points, closed },
                path: RawPath { points3d: pts, closed },
                normal: Some(v2a(ellipse.normal)),
            })
        }
        EntityType::LwPolyline(lw) => {
            let (pts, closed) = flatten_lwpolyline(lw);
            if pts.len() < 2 {
                return Err(LaserNestError::geometry("LWPOLYLINE has fewer than two vertices."));
            }
            let primitive_points = pts.clone();
            Ok(RawEntity {
                primitive: RawPrimitive3D::Polyline { points: primitive_points, closed },
                path: RawPath { points3d: pts, closed },
                normal: Some(v2a(lw.normal)),
            })
        }
        _ => Err(LaserNestError::geometry(format!(
            "Unsupported cut entity {} on layer 0. Supported cut geometry: LINE, CIRCLE, ARC, SPLINE, ELLIPSE, LWPOLYLINE.",
            entity_name(entity)
        ))),
    }
}

/// Read one PDMFABEXPORT DXF and extract its cut geometry.
pub fn read_part_geometry(path: &Path) -> Result<PartGeometry, LaserNestError> {
    let doc = DxfReader::from_file(path)
        .map_err(|e| LaserNestError::Dxf(format!("{}: {e}", path.display())))?
        .read()
        .map_err(|e| LaserNestError::Dxf(format!("{}: {e}", path.display())))?;
    if doc.header.insertion_units != 4 {
        return Err(LaserNestError::input(format!(
            "{}: DXF units must be millimetres ($INSUNITS=4), found {}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
            doc.header.insertion_units
        )));
    }
    let mut raw = Vec::new();
    for entity in doc.model_space_entities() {
        if entity.common().layer != LAYER {
            continue;
        }
        match entity {
            // Structural entities are not geometry.
            EntityType::Seqend(_) => continue,
            _ => raw.push(raw_entity_from_acad(entity).map_err(|e| match e {
                LaserNestError::Geometry(msg) => LaserNestError::geometry(format!(
                    "{}: {msg}",
                    path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                )),
                other => other,
            })?),
        }
    }
    if raw.is_empty() {
        return Err(LaserNestError::geometry(format!(
            "{}: no cut geometry found on layer 0.",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
        )));
    }
    build_part_geometry(raw).map_err(|e| match e {
        LaserNestError::Geometry(msg) => LaserNestError::geometry(format!(
            "{}: {msg}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
        )),
        other => other,
    })
}

/// Write one clean sheet DXF using acadrust and verify it by reading it back.
fn polyline_world_points(lw: &LwPolyline) -> Vec<[f64; 2]> {
    let normal = v2a(lw.normal);
    lw.vertices
        .iter()
        .map(|v| {
            let p = ocs_to_wcs([v.location.x, v.location.y, lw.elevation], normal);
            [p[0], p[1]]
        })
        .collect()
}

fn is_stock_rectangle(points: &[[f64; 2]], width: f64, height: f64) -> bool {
    if points.len() != 4 {
        return false;
    }
    let corners = [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)];
    let mut matched = [false; 4];
    for point in points {
        let Some(index) = corners
            .iter()
            .position(|(x, y)| (point[0] - x).abs() <= 1e-6 && (point[1] - y).abs() <= 1e-6)
        else {
            return false;
        };
        if matched[index] {
            return false;
        }
        matched[index] = true;
    }
    matched.iter().all(|value| *value)
}

pub fn write_sheet_dxf(
    sheet: &SheetPlan,
    specs: &[PartSpec],
    path: &Path,
    stock_border: StockBorderMode,
) -> Result<usize, LaserNestError> {
    let mut doc = acadrust::CadDocument::with_version(DxfVersion::AC1024);
    doc.header.insertion_units = 4;
    doc.header.measurement = 1;

    let mut expected = 0usize;
    for placement in &sheet.placements {
        let spec = &specs[placement.spec_index];
        for primitive in &spec.geometry.primitives {
            let prim = primitive.transform_mirrored(
                placement.x,
                placement.y,
                placement.rotation_deg,
                placement.mirrored,
            );
            match prim {
                CutPrimitive::Line { start, end } => {
                    let mut line = Line::from_coords(start.x, start.y, 0.0, end.x, end.y, 0.0);
                    line.common.layer = LAYER.to_string();
                    doc.add_entity(EntityType::Line(line)).map_err(|e| {
                        LaserNestError::Dxf(format!("writing {}: {e}", path.display()))
                    })?;
                }
                CutPrimitive::Circle { center, radius } => {
                    let mut circle = Circle::from_coords(center.x, center.y, 0.0, radius);
                    circle.common.layer = LAYER.to_string();
                    doc.add_entity(EntityType::Circle(circle)).map_err(|e| {
                        LaserNestError::Dxf(format!("writing {}: {e}", path.display()))
                    })?;
                }
                CutPrimitive::Polyline { points, closed } => {
                    if points.len() < 2 {
                        return Err(LaserNestError::output(
                            "Internal error: invalid polyline primitive.",
                        ));
                    }
                    let mut lw = LwPolyline::from_points(
                        points.iter().map(|p| Vector2::new(p.x, p.y)).collect(),
                    );
                    lw.is_closed = closed;
                    lw.common.layer = LAYER.to_string();
                    doc.add_entity(EntityType::LwPolyline(lw)).map_err(|e| {
                        LaserNestError::Dxf(format!("writing {}: {e}", path.display()))
                    })?;
                }
            }
            expected += 1;
        }
    }
    if expected == 0 {
        return Err(LaserNestError::output(format!(
            "Sheet {} {} mm has no cut geometry.",
            sheet.sheet_index,
            sheet.group_label()
        )));
    }
    let cut_parts = expected;
    if let Some(layer) = stock_border.layer() {
        let mut outline = LwPolyline::from_points(vec![
            Vector2::new(0.0, 0.0),
            Vector2::new(sheet.width, 0.0),
            Vector2::new(sheet.width, sheet.height),
            Vector2::new(0.0, sheet.height),
        ]);
        outline.is_closed = true;
        outline.common.layer = layer.to_string();
        doc.add_entity(EntityType::LwPolyline(outline))
            .map_err(|e| LaserNestError::Dxf(format!("writing {}: {e}", path.display())))?;
    }
    DxfWriter::new(&doc)
        .write_to_file(path)
        .map_err(|e| LaserNestError::Dxf(format!("writing {}: {e}", path.display())))?;

    // Independent read-back verification of the written DXF.
    let check = DxfReader::from_file(path)
        .map_err(|e| LaserNestError::output(format!("Re-reading {}: {e}", path.display())))?
        .read()
        .map_err(|e| LaserNestError::output(format!("Re-reading {}: {e}", path.display())))?;
    if check.header.insertion_units != 4 {
        return Err(LaserNestError::output(format!(
            "Read-back units mismatch in {}: {}",
            path.display(),
            check.header.insertion_units
        )));
    }
    let mut actual_cut = 0usize;
    let mut actual_reference = 0usize;
    let mut stock_on_cut = 0usize;
    let mut stock_on_reference = 0usize;
    let (mut minx, mut miny, mut maxx, mut maxy) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut update = |x: f64, y: f64| {
        minx = minx.min(x);
        miny = miny.min(y);
        maxx = maxx.max(x);
        maxy = maxy.max(y);
    };
    for entity in check.model_space_entities() {
        match entity.common().layer.as_str() {
            LAYER => {
                actual_cut += 1;
                match entity {
                    EntityType::Line(line) => {
                        update(line.start.x, line.start.y);
                        update(line.end.x, line.end.y);
                    }
                    EntityType::Circle(circle) => {
                        let c = circle.center_wcs();
                        update(c.x - circle.radius, c.y - circle.radius);
                        update(c.x + circle.radius, c.y + circle.radius);
                    }
                    EntityType::LwPolyline(lw) => {
                        let points = polyline_world_points(lw);
                        if is_stock_rectangle(&points, sheet.width, sheet.height) {
                            if !lw.is_closed {
                                return Err(LaserNestError::output(format!(
                                    "Stock outline on layer 0 is not closed in {}.",
                                    path.display()
                                )));
                            }
                            stock_on_cut += 1;
                        }
                        for point in &points {
                            update(point[0], point[1]);
                        }
                    }
                    other => {
                        return Err(LaserNestError::output(format!(
                            "Unexpected entity {} on layer 0 in {}.",
                            entity_name(other),
                            path.display()
                        )));
                    }
                }
            }
            STOCK_LAYER => {
                actual_reference += 1;
                match entity {
                    EntityType::LwPolyline(lw)
                        if lw.is_closed
                            && is_stock_rectangle(
                                &polyline_world_points(lw),
                                sheet.width,
                                sheet.height,
                            ) =>
                    {
                        stock_on_reference += 1;
                    }
                    other => {
                        return Err(LaserNestError::output(format!(
                            "Unexpected entity {} on reference layer STOCK in {}.",
                            entity_name(other),
                            path.display()
                        )));
                    }
                }
            }
            other_layer => {
                return Err(LaserNestError::output(format!(
                    "Unexpected entity layer '{other_layer}' in {}.",
                    path.display()
                )));
            }
        }
    }
    let expected_cut = cut_parts + usize::from(stock_border == StockBorderMode::Cut);
    let expected_reference = usize::from(stock_border == StockBorderMode::Reference);
    if actual_cut != expected_cut || actual_reference != expected_reference {
        return Err(LaserNestError::output(format!(
            "DXF read-back mismatch for {}: wrote {expected_cut} layer-0 and {expected_reference} STOCK entity(ies), read {actual_cut} layer-0 and {actual_reference} STOCK.",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
        )));
    }
    if stock_on_cut != usize::from(stock_border == StockBorderMode::Cut)
        || stock_on_reference != usize::from(stock_border == StockBorderMode::Reference)
    {
        return Err(LaserNestError::output(format!(
            "Stock outline read-back mismatch for {}: expected {}, read {stock_on_cut} on layer 0 and {stock_on_reference} on STOCK.",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
            stock_border.description(sheet.width, sheet.height)
        )));
    }
    let tol = 0.05;
    if minx < -tol || miny < -tol || maxx > sheet.width + tol || maxy > sheet.height + tol {
        return Err(LaserNestError::output(format!(
            "DXF extents of {} leave the {:.0} x {:.0} mm stock: ({:.3}, {:.3}) - ({:.3}, {:.3}).",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
            sheet.width,
            sheet.height,
            minx,
            miny,
            maxx,
            maxy
        )));
    }
    Ok(actual_cut + actual_reference)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_step_is_bounded() {
        // Large radii get many segments; tiny radii keep a sensible minimum.
        let big = arc_segments(1000.0, std::f64::consts::FRAC_PI_2, 0.02);
        assert!(big >= 64, "large-radius quarter arc got {big} segments");
        let small = arc_segments(0.05, std::f64::consts::TAU, 0.02);
        assert_eq!(small, 16);
    }
}
