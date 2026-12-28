//! Geometry extraction: plane projection, contour polygonisation and transforms.
//!
//! Flat patterns can be exported in XY, XZ, YZ or an oblique plane.  Canonical
//! planes use the same rigid mappings as the Python reference prototype.
//! Oblique planes are detected by PCA; their orientation is aligned with the
//! source entities' extrusion normals and mapped through the AutoCAD arbitrary
//! axis rule, which preserves the source flat-pattern handedness.
use geo::{
    Area, BooleanOps, BoundingRect, Contains, Coord, Covers, LineString, MinimumRotatedRect,
    MultiPolygon, Point, Polygon, Validation,
};
use geo_polygonize_core::{polygonize_line_strings, PolygonizerOptions};

use crate::model::{CutPrimitive, LaserNestError, PartGeometry, Pt};

const PLANE_TOLERANCE_MM: f64 = 0.05;
const SNAP_TOLERANCE_MM: f64 = 0.01;

#[derive(Clone, Debug)]
pub struct RawPath {
    pub points3d: Vec<[f64; 3]>,
    pub closed: bool,
}

#[derive(Clone, Debug)]
pub enum RawPrimitive3D {
    Line { start: [f64; 3], end: [f64; 3] },
    Circle { center: [f64; 3], radius: f64 },
    Polyline { points: Vec<[f64; 3]>, closed: bool },
}

#[derive(Clone, Debug)]
pub struct RawEntity {
    pub primitive: RawPrimitive3D,
    pub path: RawPath,
    pub normal: Option<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub struct PlaneProjection {
    pub kind: &'static str,
    pub origin: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
}

impl PlaneProjection {
    pub fn map_point(&self, p: [f64; 3]) -> Pt {
        let d = [
            p[0] - self.origin[0],
            p[1] - self.origin[1],
            p[2] - self.origin[2],
        ];
        Pt::new(dot(d, self.u), dot(d, self.v))
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn normalize(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm(a);
    if n > 1e-12 {
        Some([a[0] / n, a[1] / n, a[2] / n])
    } else {
        None
    }
}
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// AutoCAD arbitrary axis algorithm.  Returns (Ax, Ay, Az) with Az = n.
pub(crate) fn arbitrary_axis(n: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let n = normalize(n).unwrap_or([0.0, 0.0, 1.0]);
    let mut ax = if n[0].abs() < 1.0 / 64.0 && n[1].abs() < 1.0 / 64.0 {
        normalize(cross([0.0, 1.0, 0.0], n))
    } else {
        normalize(cross([0.0, 0.0, 1.0], n))
    }
    .unwrap_or([1.0, 0.0, 0.0]);
    let ay = normalize(cross(n, ax)).unwrap_or([0.0, 1.0, 0.0]);
    // Re-orthogonalise Ax against the final Ay to minimise accumulated error.
    ax = normalize(cross(ay, n)).unwrap_or(ax);
    (ax, ay, n)
}

/// Convert an OCS point to WCS using the AutoCAD arbitrary-axis basis.
pub(crate) fn ocs_to_wcs(ocs: [f64; 3], normal: [f64; 3]) -> [f64; 3] {
    let (ax, ay, az) = arbitrary_axis(normal);
    add(add(scale(ax, ocs[0]), scale(ay, ocs[1])), scale(az, ocs[2]))
}

/// Jacobi eigen-decomposition of a symmetric 3Ãƒâ€”3 matrix.
/// Returns eigenvalues sorted descending and eigenvectors as columns.
fn symmetric_eigen_3x3(mut a: [[f64; 3]; 3]) -> ([f64; 3], [[f64; 3]; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..40 {
        let (mut p, mut q, mut max_off) = (0usize, 1usize, 0.0f64);
        for i in 0..3 {
            for j in (i + 1)..3 {
                if a[i][j].abs() > max_off {
                    max_off = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        if max_off < 1e-14 {
            break;
        }
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        let tau = (aqq - app) / (2.0 * apq);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        // Rotate A <- J^T A J.
        a[p][p] = c * c * app - 2.0 * s * c * apq + s * s * aqq;
        a[q][q] = s * s * app + 2.0 * s * c * apq + c * c * aqq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for k in 0..3 {
            if k == p || k == q {
                continue;
            }
            let akp = a[k][p];
            let akq = a[k][q];
            let new_kp = c * akp - s * akq;
            let new_kq = s * akp + c * akq;
            a[k][p] = new_kp;
            a[p][k] = new_kp;
            a[k][q] = new_kq;
            a[q][k] = new_kq;
        }
        for k in 0..3 {
            let vkp = v[k][p];
            let vkq = v[k][q];
            v[k][p] = c * vkp - s * vkq;
            v[k][q] = s * vkp + c * vkq;
        }
    }
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&i, &j| {
        a[j][j]
            .partial_cmp(&a[i][i])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let evals = [a[idx[0]][idx[0]], a[idx[1]][idx[1]], a[idx[2]][idx[2]]];
    let mut evecs = [[0.0; 3]; 3];
    for (new_col, &old_col) in idx.iter().enumerate() {
        evecs[0][new_col] = v[0][old_col];
        evecs[1][new_col] = v[1][old_col];
        evecs[2][new_col] = v[2][old_col];
    }
    (evals, evecs)
}

fn mean_point(paths: &[RawPath]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut count = 0usize;
    for p in paths {
        for q in &p.points3d {
            sum[0] += q[0];
            sum[1] += q[1];
            sum[2] += q[2];
            count += 1;
        }
    }
    if count == 0 {
        [0.0; 3]
    } else {
        [
            sum[0] / count as f64,
            sum[1] / count as f64,
            sum[2] / count as f64,
        ]
    }
}

pub fn detect_plane(
    paths: &[RawPath],
    normals: &[[f64; 3]],
) -> Result<PlaneProjection, LaserNestError> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut count = 0usize;
    for p in paths {
        for q in &p.points3d {
            for k in 0..3 {
                min[k] = min[k].min(q[k]);
                max[k] = max[k].max(q[k]);
            }
            count += 1;
        }
    }
    if count == 0 {
        return Err(LaserNestError::geometry("No cut geometry found."));
    }
    let spans = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let origin = mean_point(paths);
    let mut axis = 0usize;
    if spans[1] < spans[axis] {
        axis = 1;
    }
    if spans[2] < spans[axis] {
        axis = 2;
    }
    if spans[axis] <= PLANE_TOLERANCE_MM {
        // Canonical cutting planes keep the same rigid mapping as the reference
        // implementation, independent of inconsistent entity extrusion signs.
        return Ok(match axis {
            2 => PlaneProjection {
                kind: "Z",
                origin,
                u: [1.0, 0.0, 0.0],
                v: [0.0, 1.0, 0.0],
            },
            1 => PlaneProjection {
                kind: "Y",
                origin,
                u: [1.0, 0.0, 0.0],
                v: [0.0, 0.0, 1.0],
            },
            _ => PlaneProjection {
                kind: "X",
                origin,
                u: [0.0, 1.0, 0.0],
                v: [0.0, 0.0, 1.0],
            },
        });
    }

    // General planar orientation: covariance eigen-decomposition.
    let mut cov = [[0.0f64; 3]; 3];
    for p in paths {
        for q in &p.points3d {
            let d = sub(*q, origin);
            for i in 0..3 {
                for j in 0..3 {
                    cov[i][j] += d[i] * d[j];
                }
            }
        }
    }
    for row in cov.iter_mut() {
        for value in row.iter_mut() {
            *value /= count as f64;
        }
    }
    let (evals, evecs) = symmetric_eigen_3x3(cov);
    let deviation = evals[2].max(0.0).sqrt();
    if deviation > PLANE_TOLERANCE_MM {
        return Err(LaserNestError::geometry(format!(
            "Cut geometry is not planar within 0.05 mm (WCS spans X={:.3}, Y={:.3}, Z={:.3}, plane deviation {:.3} mm).",
            spans[0], spans[1], spans[2], deviation
        )));
    }
    let mut n0 = normalize([evecs[0][2], evecs[1][2], evecs[2][2]]).unwrap_or([0.0, 0.0, 1.0]);
    // Align the plane normal with the source entities' extrusion normals.
    let mut align_sum = 0.0;
    for raw in normals {
        if let Some(n) = normalize(*raw) {
            let d = dot(n, n0);
            if d.abs() > 0.9 {
                align_sum += d.signum();
            }
        }
    }
    if align_sum < 0.0 {
        n0 = scale(n0, -1.0);
    } else if align_sum == 0.0 {
        // Deterministic fallback: make the largest component positive.
        let mut idx = 0usize;
        if n0[1].abs() > n0[idx].abs() {
            idx = 1;
        }
        if n0[2].abs() > n0[idx].abs() {
            idx = 2;
        }
        if n0[idx] < 0.0 {
            n0 = scale(n0, -1.0);
        }
    }
    let (u, v, _n) = arbitrary_axis(n0);
    Ok(PlaneProjection {
        kind: "oblique",
        origin,
        u,
        v,
    })
}

fn snap_ring(points: &[Pt], tolerance: f64) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(points.len());
    for p in points {
        let q = Pt::new(
            (p.x / tolerance).round() * tolerance,
            (p.y / tolerance).round() * tolerance,
        );
        if out.last().map(|l| l.dist(q) > 1e-9).unwrap_or(true) {
            out.push(q);
        }
    }
    out
}

fn ring_to_polygon(ring: &LineString<f64>) -> Polygon<f64> {
    Polygon::new(ring.clone(), vec![])
}

fn polygonize(
    paths: &[Vec<Pt>],
    tolerance: f64,
    node_input: bool,
) -> Result<Vec<Polygon<f64>>, LaserNestError> {
    let mut lines: Vec<LineString<f64>> = Vec::with_capacity(paths.len());
    for path in paths {
        let mut snapped = snap_ring(path, tolerance);
        if snapped.len() < 2 {
            continue;
        }
        if snapped[0] != *snapped.last().unwrap()
            && snapped[0].dist(*snapped.last().unwrap()) <= tolerance * 1.5
        {
            snapped.push(snapped[0]);
        }
        let coords: Vec<Coord<f64>> = snapped.iter().map(|p| Coord { x: p.x, y: p.y }).collect();
        lines.push(LineString::new(coords));
    }
    if lines.is_empty() {
        return Err(LaserNestError::geometry(
            "Cut geometry does not form a closed contour.",
        ));
    }
    let mut options = PolygonizerOptions::default();
    options.node_input = node_input;
    if node_input {
        options.pre_snap_tolerance = tolerance;
    }
    let result = polygonize_line_strings(lines.iter(), &options).map_err(|e| {
        LaserNestError::geometry(format!("Could not reconstruct closed contours: {e}"))
    })?;
    let mp = result.into_multi_polygon();
    let mut polys: Vec<Polygon<f64>> = mp.0;
    polys.sort_by(|a, b| {
        ring_to_polygon(b.exterior())
            .unsigned_area()
            .partial_cmp(&ring_to_polygon(a.exterior()).unsigned_area())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(polys)
}

/// Polygonise cut linework.  Returns the main material shape (outer + top-level
/// cutouts) and a flag when the source contains islands nested inside a cutout.
fn extract_material_shape(paths: &[Vec<Pt>]) -> Result<(Polygon<f64>, bool), LaserNestError> {
    // Same staged snapping strategy as the Python reference: snap to 0.01 mm
    // first, and retry at 0.05 mm only when the fine linework does not close.
    let mut polys = polygonize(paths, SNAP_TOLERANCE_MM, false)?;
    if polys.is_empty() {
        polys = polygonize(paths, SNAP_TOLERANCE_MM, true)?;
    }
    if polys.is_empty() {
        polys = polygonize(paths, 0.05, false)?;
    }
    if polys.is_empty() {
        polys = polygonize(paths, 0.05, true)?;
    }
    if polys.is_empty() {
        return Err(LaserNestError::geometry(
            "Cut geometry does not form a closed outer contour.",
        ));
    }

    // Sort largest outer ring first.
    polys.sort_by(|a, b| {
        ring_to_polygon(b.exterior())
            .unsigned_area()
            .partial_cmp(&ring_to_polygon(a.exterior()).unsigned_area())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let debug = std::env::var_os("LASERNEST_DEBUG").is_some();
    if debug {
        eprintln!("DEBUG polygonize: {} polygons", polys.len());
        for (i, p) in polys.iter().enumerate().take(40) {
            let b = p.bounding_rect().unwrap();
            eprintln!(
                "  poly[{i}] ext_area={:.4} holes={} bbox=({:.3},{:.3})-({:.3},{:.3}) first={:?}",
                ring_to_polygon(p.exterior()).unsigned_area(),
                p.interiors().len(),
                b.min().x,
                b.min().y,
                b.max().x,
                b.max().y,
                p.exterior().0.first()
            );
        }
    }
    let outer = polys[0].clone();
    let outer_ring = Polygon::new(outer.exterior().clone(), vec![]);
    if outer_ring.unsigned_area() <= 0.0 {
        return Err(LaserNestError::geometry("Outer contour has zero area."));
    }
    let mut hole_rings: Vec<LineString<f64>> = outer.interiors().to_vec();
    let mut known_holes: Vec<Polygon<f64>> = hole_rings
        .iter()
        .map(|ring| Polygon::new(ring.clone(), vec![]))
        .collect();
    let mut has_islands = false;
    for poly in &polys[1..] {
        let candidate = Polygon::new(poly.exterior().clone(), vec![]);
        // A separate polygon can duplicate a hole already carried by the outer
        // polygon (GEOS/geo polygonizers both do this for some entity mixes).
        let duplicate = known_holes.iter().any(|existing| {
            let sym = existing.xor(&candidate);
            let sym_area: f64 = sym.0.iter().map(|p| p.unsigned_area()).sum();
            sym_area <= 1e-4_f64.max(1e-6 * existing.unsigned_area().max(1.0))
        });
        if duplicate {
            if debug {
                eprintln!(
                    "  candidate ext_area={:.4}: duplicate hole",
                    candidate.unsigned_area()
                );
            }
            if !poly.interiors().is_empty() {
                // A separate polygon covering a known hole and carrying its own
                // interior is an island inside that hole (loose cut scrap).
                has_islands = true;
            }
            continue;
        }
        if known_holes.iter().any(|hole| hole.covers(&candidate)) {
            if debug {
                eprintln!(
                    "  candidate ext_area={:.4}: inside known hole -> island",
                    candidate.unsigned_area()
                );
            }
            // An island (or a hole inside an island) inside a cutout.
            has_islands = true;
            continue;
        }
        if !outer_ring.covers(&candidate) {
            if debug {
                eprintln!(
                    "  candidate ext_area={:.4}: NOT covered by outer; bbox={:?}",
                    candidate.unsigned_area(),
                    candidate.bounding_rect()
                );
            }
            return Err(LaserNestError::geometry(
                "Cut geometry contains multiple separate outer contours; one DXF must contain one connected part.",
            ));
        }
        // A top-level cutout not already attached to the outer polygon.
        if debug {
            eprintln!(
                "  candidate ext_area={:.4}: adding as hole",
                candidate.unsigned_area()
            );
        }
        hole_rings.push(poly.exterior().clone());
        known_holes.push(candidate);
        if !poly.interiors().is_empty() {
            has_islands = true;
        }
    }
    let mut material = Polygon::new(outer.exterior().clone(), hole_rings);
    if !material.is_valid() {
        let repaired = material.union(&MultiPolygon::<f64>::new(vec![]));
        let mut polys: Vec<Polygon<f64>> = repaired.0;
        polys.sort_by(|a, b| {
            b.unsigned_area()
                .partial_cmp(&a.unsigned_area())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        material = polys.into_iter().next().ok_or_else(|| {
            LaserNestError::geometry("Outer contour is invalid and could not be repaired.")
        })?;
        if !material.is_valid() {
            return Err(LaserNestError::geometry(
                "Outer contour is invalid and could not be repaired.",
            ));
        }
    }
    Ok((material, has_islands))
}

fn shift_polygon(poly: &Polygon<f64>, dx: f64, dy: f64) -> Polygon<f64> {
    let shift_ring = |ring: &LineString<f64>| {
        LineString::new(
            ring.0
                .iter()
                .map(|c| Coord {
                    x: c.x + dx,
                    y: c.y + dy,
                })
                .collect(),
        )
    };
    Polygon::new(
        shift_ring(poly.exterior()),
        poly.interiors().iter().map(shift_ring).collect(),
    )
}

pub fn transform_polygon(poly: &Polygon<f64>, x: f64, y: f64, angle_deg: f64) -> Polygon<f64> {
    transform_polygon_mirrored(poly, x, y, angle_deg, false)
}

/// Transform a polygon with the same placement contract as NestBolt: optional
/// mirror about the local Y axis (x -> -x), then rotation about the local
/// origin, then translation.  Mirrored rings are reversed so the polygon keeps
/// its original winding.
pub fn transform_polygon_mirrored(
    poly: &Polygon<f64>,
    x: f64,
    y: f64,
    angle_deg: f64,
    mirrored: bool,
) -> Polygon<f64> {
    let map_ring = |ring: &LineString<f64>| {
        let mut coords: Vec<Coord> = ring
            .0
            .iter()
            .map(|c| {
                let local = Pt::new(c.x, c.y);
                let local = if mirrored {
                    Pt::new(-local.x, local.y)
                } else {
                    local
                };
                let p = local.rotate(angle_deg);
                Coord {
                    x: p.x + x,
                    y: p.y + y,
                }
            })
            .collect();
        if mirrored {
            coords.reverse();
        }
        LineString::new(coords)
    };
    Polygon::new(
        map_ring(poly.exterior()),
        poly.interiors().iter().map(map_ring).collect(),
    )
}

fn shift_pt(p: Pt, dx: f64, dy: f64) -> Pt {
    Pt::new(p.x + dx, p.y + dy)
}

pub fn build_part_geometry(raw: Vec<RawEntity>) -> Result<PartGeometry, LaserNestError> {
    if raw.is_empty() {
        return Err(LaserNestError::geometry(
            "No cut geometry found on layer 0.",
        ));
    }
    let paths: Vec<RawPath> = raw.iter().map(|e| e.path.clone()).collect();
    let normals: Vec<[f64; 3]> = raw.iter().filter_map(|e| e.normal).collect();
    let plane = detect_plane(&paths, &normals)?;
    if std::env::var_os("LASERNEST_DEBUG").is_some() {
        eprintln!(
            "DEBUG plane kind={} origin={:?} u={:?} v={:?} raw={}",
            plane.kind,
            plane.origin,
            plane.u,
            plane.v,
            raw.len()
        );
        for (i, r) in raw.iter().enumerate() {
            let p0 = r.path.points3d.first().copied().unwrap_or([0.0; 3]);
            let p1 = r.path.points3d.last().copied().unwrap_or([0.0; 3]);
            let a = plane.map_point(p0);
            let b = plane.map_point(p1);
            eprintln!(
                "  raw[{i}] n={} first=({:.4},{:.4}) last=({:.4},{:.4}) closed={}",
                r.path.points3d.len(),
                a.x,
                a.y,
                b.x,
                b.y,
                r.path.closed
            );
        }
    }

    // Project raw paths for polygonisation and primitive extraction.
    let mut projected_paths: Vec<Vec<Pt>> = Vec::with_capacity(raw.len());
    for entity in &raw {
        let pts: Vec<Pt> = entity
            .path
            .points3d
            .iter()
            .map(|p| plane.map_point(*p))
            .collect();
        projected_paths.push(pts);
    }
    let (main, has_islands) = extract_material_shape(&projected_paths)?;
    let bounds = main
        .bounding_rect()
        .ok_or_else(|| LaserNestError::geometry("Outer contour has no bounds."))?;
    let minx = bounds.min().x;
    let miny = bounds.min().y;
    let maxx = bounds.max().x;
    let maxy = bounds.max().y;
    let material = shift_polygon(&main, -minx, -miny);
    let silhouette = Polygon::new(material.exterior().clone(), vec![]);
    let net_area = material.unsigned_area();
    let width = maxx - minx;
    let height = maxy - miny;

    let mut primitives: Vec<CutPrimitive> = Vec::with_capacity(raw.len());
    for entity in &raw {
        match &entity.primitive {
            RawPrimitive3D::Line { start, end } => {
                let s = plane.map_point(*start);
                let e = plane.map_point(*end);
                primitives.push(CutPrimitive::Line {
                    start: shift_pt(s, -minx, -miny),
                    end: shift_pt(e, -minx, -miny),
                });
            }
            RawPrimitive3D::Circle { center, radius } => {
                let c = plane.map_point(*center);
                primitives.push(CutPrimitive::Circle {
                    center: shift_pt(c, -minx, -miny),
                    radius: *radius,
                });
            }
            RawPrimitive3D::Polyline { points, closed } => {
                let mut pts: Vec<Pt> = points
                    .iter()
                    .map(|p| shift_pt(plane.map_point(*p), -minx, -miny))
                    .collect();
                let mut is_closed = *closed;
                if pts.len() > 1 && pts[0].dist(*pts.last().unwrap()) <= 1e-7 {
                    is_closed = true;
                    pts.pop();
                }
                if pts.len() >= 2 {
                    primitives.push(CutPrimitive::Polyline {
                        points: pts,
                        closed: is_closed,
                    });
                }
            }
        }
    }

    Ok(PartGeometry {
        material,
        silhouette,
        net_area,
        width,
        height,
        primitives,
        has_nested_islands: has_islands,
    })
}

/// Helpers for validation and inspection.
pub fn polygon_coords(poly: &Polygon<f64>) -> Vec<Pt> {
    poly.exterior()
        .0
        .iter()
        .map(|c| Pt::new(c.x, c.y))
        .collect()
}

pub fn ring_coords(ring: &LineString<f64>) -> Vec<Pt> {
    ring.0.iter().map(|c| Pt::new(c.x, c.y)).collect()
}

pub fn point_in_polygon_material(poly: &Polygon<f64>, p: Pt) -> bool {
    if !geo::Polygon::new(poly.exterior().clone(), vec![])
        .contains(&Point::from(Coord { x: p.x, y: p.y }))
    {
        return false;
    }
    for hole in poly.interiors() {
        if geo::Polygon::new(hole.clone(), vec![]).contains(&Point::from(Coord { x: p.x, y: p.y }))
        {
            return false;
        }
    }
    true
}

/// Offset a ring by a small amount and compute outer polygon extents.
pub fn bbox_of(poly: &Polygon<f64>) -> [f64; 4] {
    let b = poly.bounding_rect().expect("polygon has bounds");
    [b.min().x, b.min().y, b.max().x, b.max().y]
}

/// Result of the source-orientation normalisation for one part.
#[derive(Clone, Copy, Debug, Default)]
pub struct OrientationNormalization {
    /// Counter-clockwise rotation applied to the source geometry, in degrees.
    pub applied_deg: f64,
    pub aabb_before_mm2: f64,
    pub aabb_after_mm2: f64,
    pub oriented_bbox_area_mm2: f64,
}

/// Align a skewed source outline with its natural axes before nesting.
///
/// PDMFABEXPORT drawings are not always drawn with a part's natural axes
/// parallel to the DXF axes.  A large plate can be exported a few degrees
/// rotated; its axis-aligned bounding box is then much larger than the real
/// part, and a 0/90/180/270 packing rotation cannot remove that skew.  The
/// real dataset contains a 2000 x 750 mm plate drawn 8.29 degrees off-axis:
/// its tilted envelope is 1030.5 x 2087.2 mm, while the true minimum-area
/// rectangle is about 752 x 2000 mm.
///
/// The minimum-area oriented bounding rectangle of the outer silhouette is
/// computed.  When its longest edge is at least 0.5 degrees off-axis and
/// aligning it would reduce the bounding-box area by at least 1 %, the
/// material polygon, silhouette and cut primitives are rigidly rotated and
/// re-shifted to (0, 0) so that the natural long axis is parallel to a sheet
/// axis.  No
/// mirroring is performed, and the cut geometry is unchanged apart from the
/// rigid rotation.  The applied angle is recorded on the part spec and in the
/// reports so every placement remains auditable.
pub fn normalize_source_orientation(
    geom: &mut PartGeometry,
) -> Result<OrientationNormalization, LaserNestError> {
    let before_area = geom.width * geom.height;
    let mut report = OrientationNormalization {
        applied_deg: 0.0,
        aabb_before_mm2: before_area,
        aabb_after_mm2: before_area,
        oriented_bbox_area_mm2: before_area,
    };
    let Some(obb) = MinimumRotatedRect::minimum_rotated_rect(&geom.silhouette) else {
        return Ok(report);
    };
    let coords = &obb.exterior().0;
    if coords.len() < 5 {
        return Ok(report);
    }
    let vertex_count = coords.len() - 1;
    let mut best_len = 0.0_f64;
    let mut best_angle = 0.0_f64;
    for i in 0..vertex_count {
        let a = coords[i];
        let b = coords[(i + 1) % vertex_count];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = dx.hypot(dy);
        if len > best_len {
            best_len = len;
            best_angle = dy.atan2(dx).to_degrees();
        }
    }
    let obb_area = obb.unsigned_area();
    report.oriented_bbox_area_mm2 = obb_area;
    if best_len <= 0.0 || before_area <= 0.0 || obb_area <= 0.0 {
        return Ok(report);
    }
    // Smallest rotation that makes the longest OBB edge parallel to an axis.
    let mut tilt = best_angle.rem_euclid(90.0);
    if tilt > 45.0 {
        tilt -= 90.0;
    }
    // Only correct a clear source skew; nearly aligned parts keep their exact
    // source frame so their NFP candidate ordering is not perturbed.
    if tilt.abs() < 0.5 || before_area / obb_area < 1.01 {
        return Ok(report);
    }
    let correction = -tilt;
    let rotated_material = transform_polygon(&geom.material, 0.0, 0.0, correction);
    let rotated_silhouette = transform_polygon(&geom.silhouette, 0.0, 0.0, correction);
    let rotated_primitives: Vec<CutPrimitive> = geom
        .primitives
        .iter()
        .map(|p| p.transform(0.0, 0.0, correction))
        .collect();
    let bounds = rotated_silhouette
        .bounding_rect()
        .ok_or_else(|| LaserNestError::geometry("Normalised silhouette has no bounds."))?;
    let (min_x, min_y) = (bounds.min().x, bounds.min().y);
    let (max_x, max_y) = (bounds.max().x, bounds.max().y);
    let width = max_x - min_x;
    let height = max_y - min_y;
    let after_area = width * height;
    // Safety net: never replace the source frame unless the aligned envelope
    // is measurably smaller.
    if width <= 0.0 || height <= 0.0 || after_area > before_area * 0.995 {
        return Ok(report);
    }
    geom.material = shift_polygon(&rotated_material, -min_x, -min_y);
    geom.silhouette = shift_polygon(&rotated_silhouette, -min_x, -min_y);
    geom.primitives = rotated_primitives
        .iter()
        .map(|p| p.transform(-min_x, -min_y, 0.0))
        .collect();
    geom.width = width;
    geom.height = height;
    geom.net_area = geom.material.unsigned_area();
    report.applied_deg = correction;
    report.aabb_after_mm2 = after_area;
    Ok(report)
}

#[cfg(test)]
mod orientation_tests {
    use super::*;

    fn rect_polygon(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon<f64> {
        Polygon::new(
            LineString::new(vec![
                Coord { x: x0, y: y0 },
                Coord { x: x1, y: y0 },
                Coord { x: x1, y: y1 },
                Coord { x: x0, y: y1 },
                Coord { x: x0, y: y0 },
            ]),
            vec![],
        )
    }

    fn rotated_part(tilt_deg: f64) -> PartGeometry {
        // A 200 x 50 plate with a square hole, one line primitive along its
        // long edge and a circle primitive, rotated as a whole about the origin.
        let base_rect = rect_polygon(0.0, 0.0, 200.0, 50.0);
        let base_hole = rect_polygon(20.0, 20.0, 30.0, 30.0);
        let hole_ring = base_hole.exterior().0[..4].to_vec();
        let material = Polygon::new(
            base_rect.exterior().clone(),
            vec![LineString::new(hole_ring)],
        );
        let primitives = vec![
            CutPrimitive::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(200.0, 0.0),
            },
            CutPrimitive::Circle {
                center: Pt::new(100.0, 25.0),
                radius: 5.0,
            },
        ];
        let rotated_material = transform_polygon(&material, 0.0, 0.0, tilt_deg);
        let rotated_silhouette = transform_polygon(&base_rect, 0.0, 0.0, tilt_deg);
        let b = rotated_silhouette.bounding_rect().unwrap();
        let (dx, dy) = (-b.min().x, -b.min().y);
        let material = shift_polygon(&rotated_material, dx, dy);
        let silhouette = shift_polygon(&rotated_silhouette, dx, dy);
        let primitives = primitives
            .iter()
            .map(|p| p.transform(0.0, 0.0, tilt_deg).transform(dx, dy, 0.0))
            .collect();
        PartGeometry {
            material,
            silhouette,
            net_area: 200.0 * 50.0 - 100.0,
            width: b.max().x - b.min().x,
            height: b.max().y - b.min().y,
            primitives,
            has_nested_islands: false,
        }
    }

    #[test]
    fn skewed_plate_is_aligned_to_its_minimum_area_rectangle() {
        let mut g = rotated_part(8.29);
        let before = g.width * g.height;
        let net_before = g.net_area;
        let r = normalize_source_orientation(&mut g).unwrap();
        assert!(
            (r.applied_deg + 8.29).abs() < 0.01,
            "applied {}",
            r.applied_deg
        );
        assert!((g.width - 200.0).abs() < 0.05, "width {}", g.width);
        assert!((g.height - 50.0).abs() < 0.05, "height {}", g.height);
        assert!(g.width * g.height < before * 0.75);
        assert!((g.net_area - net_before).abs() < 1e-6);

        // The line primitive that followed the long edge is horizontal again.
        match &g.primitives[0] {
            CutPrimitive::Line { start, end } => {
                assert!((start.y - end.y).abs() < 0.05, "line {start:?} -> {end:?}");
                assert!(((end.x - start.x) - 200.0).abs() < 0.05);
            }
            other => panic!("unexpected primitive {other:?}"),
        }
        match &g.primitives[1] {
            CutPrimitive::Circle { center, radius } => {
                assert!((center.x - 100.0).abs() < 0.05);
                assert!((center.y - 25.0).abs() < 0.05);
                assert!((radius - 5.0).abs() < 1e-9);
            }
            other => panic!("unexpected primitive {other:?}"),
        }
        // The hole rotated back with the material: it is at (20..30, 20..30).
        let hb = Polygon::new(g.material.interiors()[0].clone(), vec![])
            .bounding_rect()
            .unwrap();
        assert!((hb.min().x - 20.0).abs() < 0.05);
        assert!((hb.min().y - 20.0).abs() < 0.05);
        assert!((hb.max().x - 30.0).abs() < 0.05);
        assert!((hb.max().y - 30.0).abs() < 0.05);
    }

    #[test]
    fn axis_aligned_part_is_left_untouched() {
        let mut g = rotated_part(0.0);
        let before = (g.width, g.height, g.net_area);
        let r = normalize_source_orientation(&mut g).unwrap();
        assert_eq!(r.applied_deg, 0.0);
        assert_eq!((g.width, g.height, g.net_area), before);
    }

    #[test]
    fn negligible_tilt_is_left_untouched() {
        let mut g = rotated_part(0.2);
        let before = (g.width, g.height);
        let r = normalize_source_orientation(&mut g).unwrap();
        assert_eq!(r.applied_deg, 0.0);
        assert_eq!((g.width, g.height), before);
    }

    #[test]
    fn mirrored_transform_matches_the_nestbolt_contract() {
        // Mirror about local Y, then rotate, then translate.  The NestBolt
        // validator test uses the same 2 x 1 rectangle and expects [9, 8, 10, 10].
        let shape = rect_polygon(0.0, 0.0, 2.0, 1.0);
        let mirrored = transform_polygon_mirrored(&shape, 10.0, 10.0, 90.0, true);
        let bounds = bbox_of(&mirrored);
        for (actual, expected) in bounds.iter().zip([9.0, 8.0, 10.0, 10.0]) {
            assert!((actual - expected).abs() < 1e-9, "{bounds:?}");
        }
        assert!((mirrored.unsigned_area() - 2.0).abs() < 1e-9);
        assert!(
            (mirrored.signed_area() - shape.signed_area()).abs() < 1e-9,
            "mirroring reverses ring order so the winding must be preserved"
        );
        let unmirrored = transform_polygon(&shape, 10.0, 10.0, 90.0);
        let bounds = bbox_of(&unmirrored);
        for (actual, expected) in bounds.iter().zip([9.0, 10.0, 10.0, 12.0]) {
            assert!((actual - expected).abs() < 1e-9, "{bounds:?}");
        }
    }
}
