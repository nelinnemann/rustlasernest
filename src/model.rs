//! Shared data types for LaserNest's pure-Rust implementation.
use std::path::PathBuf;

use geo::{Area, Polygon};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LaserNestError {
    #[error("{0}")]
    Input(String),
    #[error("{0}")]
    Geometry(String),
    #[error("{0}")]
    Engine(String),
    #[error("{0}")]
    Output(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("DXF error: {0}")]
    Dxf(String),
}

impl LaserNestError {
    pub fn input(message: impl Into<String>) -> Self {
        Self::Input(message.into())
    }
    pub fn geometry(message: impl Into<String>) -> Self {
        Self::Geometry(message.into())
    }
    pub fn engine(message: impl Into<String>) -> Self {
        Self::Engine(message.into())
    }
    pub fn output(message: impl Into<String>) -> Self {
        Self::Output(message.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn rotate(self, angle_deg: f64) -> Self {
        // Keep quarter turns exact: downstream containment and gap checks
        // compare coordinates at the micron level, and cos(90 deg) = 6e-17
        // would otherwise make exact bounding-box fits fail by that amount.
        let normalized = angle_deg.rem_euclid(360.0);
        let (s, c) = if normalized < 1e-12 || (360.0 - normalized) < 1e-12 {
            (0.0, 1.0)
        } else if (normalized - 90.0).abs() < 1e-12 {
            (1.0, 0.0)
        } else if (normalized - 180.0).abs() < 1e-12 {
            (0.0, -1.0)
        } else if (normalized - 270.0).abs() < 1e-12 {
            (-1.0, 0.0)
        } else {
            normalized.to_radians().sin_cos()
        };
        Self {
            x: self.x * c - self.y * s,
            y: self.x * s + self.y * c,
        }
    }
    pub fn dist(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
    pub fn tuple(self) -> (f64, f64) {
        (self.x, self.y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effort {
    Quick,
    Balanced,
    Thorough,
}

impl Effort {
    pub fn from_str(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "quick" => Some(Self::Quick),
            "balanced" => Some(Self::Balanced),
            "thorough" => Some(Self::Thorough),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Balanced => "balanced",
            Self::Thorough => "thorough",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Quick => "Quick",
            Self::Balanced => "Balanced",
            Self::Thorough => "Thorough",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LayoutConfig {
    pub stock_width: f64,
    pub stock_length: f64,
    pub edge_clearance: f64,
    pub gap_multiplier: f64,
    pub allow_hole_nesting: bool,
    /// Let the general true-shape engine mirror flat-pattern parts when that
    /// gives a tighter layout.  Mirrored pieces are cut as the reflected
    /// outline; the flag is recorded per placement and in the packing report.
    pub allow_mirror: bool,
    pub rotations: u32,
    pub effort: Effort,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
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
}

impl LayoutConfig {
    pub fn usable_width(&self) -> f64 {
        self.stock_width - 2.0 * self.edge_clearance
    }
    pub fn usable_length(&self) -> f64 {
        self.stock_length - 2.0 * self.edge_clearance
    }
    pub fn gap_mm(&self, thickness_mm: f64) -> f64 {
        thickness_mm * self.gap_multiplier
    }
    pub fn validate(&self) -> Result<(), LaserNestError> {
        if self.stock_width <= 0.0 || self.stock_length <= 0.0 {
            return Err(LaserNestError::input(
                "Stock dimensions must be greater than zero.",
            ));
        }
        if self.edge_clearance < 0.0 {
            return Err(LaserNestError::input("Edge clearance cannot be negative."));
        }
        if 2.0 * self.edge_clearance >= self.stock_width.min(self.stock_length) {
            return Err(LaserNestError::input(
                "Edge clearance leaves no usable stock area.",
            ));
        }
        if !(0.5..=2.0).contains(&self.gap_multiplier) {
            return Err(LaserNestError::input(
                "Part spacing multiplier must be between 0.5 and 2.0 x thickness.",
            ));
        }
        if self.rotations != 4 && self.rotations != 8 {
            return Err(LaserNestError::input(
                "Rotations must be 4 (90 degree steps) or 8 (45 degree steps).",
            ));
        }
        Ok(())
    }
    pub fn rotation_angles(&self) -> Vec<f64> {
        (0..self.rotations)
            .map(|i| i as f64 * 360.0 / self.rotations as f64)
            .collect()
    }
}

/// Where (if anywhere) the stock-sheet outline is written in each cut DXF.
///
/// * `Cut` — a closed rectangle on layer `0` together with the parts, so a cutter that
///   cuts layer `0` also cuts the nominal 1500 × 3000 mm plate outline.
/// * `Reference` — the same closed rectangle on layer `STOCK`, for CAM software that
///   defines the stock from a reference layer.
/// * `None` — parts only, no stock outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StockBorderMode {
    #[default]
    Cut,
    Reference,
    None,
}

impl StockBorderMode {
    pub const ALL: [Self; 3] = [Self::Cut, Self::Reference, Self::None];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cut => "cut",
            Self::Reference => "reference",
            Self::None => "none",
        }
    }

    pub fn from_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "cut" => Some(Self::Cut),
            "reference" | "stock" => Some(Self::Reference),
            "none" | "off" => Some(Self::None),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut on layer 0",
            Self::Reference => "Reference layer STOCK",
            Self::None => "No stock outline",
        }
    }

    /// Layer that receives the stock rectangle, or `None` when it is omitted.
    pub fn layer(self) -> Option<&'static str> {
        match self {
            Self::Cut => Some("0"),
            Self::Reference => Some("STOCK"),
            Self::None => None,
        }
    }

    pub fn description(self, width: f64, height: f64) -> String {
        match self {
            Self::Cut => format!(
                "closed {:.0} x {:.0} mm stock outline on layer 0 (cut with the parts)",
                width, height
            ),
            Self::Reference => format!(
                "closed {:.0} x {:.0} mm stock outline on reference layer STOCK",
                width, height
            ),
            Self::None => "no stock outline in the DXF".to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CutPrimitive {
    Line { start: Pt, end: Pt },
    Circle { center: Pt, radius: f64 },
    Polyline { points: Vec<Pt>, closed: bool },
}

impl CutPrimitive {
    pub fn transform(&self, x: f64, y: f64, rotation_deg: f64) -> Self {
        self.transform_mirrored(x, y, rotation_deg, false)
    }

    /// Transform a cut primitive with the placement contract used by NestBolt:
    /// optional mirror about the local Y axis (x -> -x), then rotation about the
    /// local origin, then translation.
    pub fn transform_mirrored(&self, x: f64, y: f64, rotation_deg: f64, mirrored: bool) -> Self {
        let map = |p: Pt| {
            let p = if mirrored { Pt::new(-p.x, p.y) } else { p };
            let r = p.rotate(rotation_deg);
            Pt::new(r.x + x, r.y + y)
        };
        match self {
            CutPrimitive::Line { start, end } => CutPrimitive::Line {
                start: map(*start),
                end: map(*end),
            },
            CutPrimitive::Circle { center, radius } => CutPrimitive::Circle {
                center: map(*center),
                radius: *radius,
            },
            CutPrimitive::Polyline { points, closed } => CutPrimitive::Polyline {
                points: points.iter().map(|p| map(*p)).collect(),
                closed: *closed,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct PartGeometry {
    /// Exact outer boundary with top-level cutouts preserved.
    pub material: Polygon<f64>,
    /// Filled outer envelope used for collision and conservative checks.
    pub silhouette: Polygon<f64>,
    /// Material area excluding top-level cutouts (islands inside cutouts are not part area).
    pub net_area: f64,
    pub width: f64,
    pub height: f64,
    pub primitives: Vec<CutPrimitive>,
    /// Source contains contours nested inside a cutout (loose cut islands/scrap).
    pub has_nested_islands: bool,
}

impl PartGeometry {
    pub fn envelope_area(&self) -> f64 {
        self.silhouette.unsigned_area()
    }
}

#[derive(Clone, Debug)]
pub struct PartSpec {
    pub source: PathBuf,
    pub item: String,
    pub description: String,
    pub material: String,
    /// Raw material token parsed from the source filename before any alias
    /// correction (for example `Steel`, which is grouped as S235JR).
    pub source_material: String,
    pub thickness_mm: f64,
    pub quantity: usize,
    pub geometry: PartGeometry,
    pub source_sha256: String,
    pub index: usize,
    /// Counter-clockwise rotation (degrees) applied to the source geometry to
    /// align a skewed source outline with its minimum-area bounding rectangle.
    /// Placement rotation angles are relative to this aligned frame.  Zero for
    /// parts whose source outline is already aligned.
    pub orientation_correction_deg: f64,
}

impl PartSpec {
    pub fn label(&self) -> String {
        format!("{} {}", self.item, self.description)
    }
    pub fn group_key(&self) -> (String, f64) {
        (self.material.clone(), self.thickness_mm)
    }
    pub fn group_label(&self) -> String {
        group_label(&self.material, self.thickness_mm)
    }
}

pub fn group_label(material: &str, thickness_mm: f64) -> String {
    let safe: String = material
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "._+-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let th = if (thickness_mm.fract()).abs() < 1e-9 {
        format!("{:.0}", thickness_mm)
    } else {
        let s = format!("{:.3}", thickness_mm);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    format!("{}mm_{}", th, safe)
}

#[derive(Clone, Debug)]
pub struct SheetPlacement {
    pub spec_index: usize,
    pub copy_index: usize,
    pub x: f64,
    pub y: f64,
    pub rotation_deg: f64,
    /// The part is mirrored about its local Y axis before rotation/translation.
    pub mirrored: bool,
    pub polygon: Polygon<f64>,
    pub bbox: [f64; 4],
    pub inside_hole: bool,
    pub part_no: usize,
}

/// A placement as produced by a nesting engine, before exact validation.
///
/// Coordinates are in final stock-sheet millimetres (the origin is the
/// lower-left corner of the sheet), rotation is counter-clockwise degrees about
/// the part's local origin (its bounding-box minimum), and `sheet` is the
/// zero-based sheet index within the material/thickness group.
#[derive(Clone, Debug)]
pub struct RawPlacement {
    pub spec_index: usize,
    pub copy_index: usize,
    pub x: f64,
    pub y: f64,
    pub rotation_deg: f64,
    /// Mirror the source part about its local Y axis before rotating/translating.
    pub mirrored: bool,
    pub sheet: usize,
}

/// Result of one nesting engine for one material/thickness group.
#[derive(Clone, Debug)]
pub struct EngineOutput {
    pub engine: String,
    pub placements: Vec<RawPlacement>,
    pub sheet_count: usize,
    pub nested_parts: usize,
    pub details: serde_json::Value,
    pub notes: Vec<String>,
}

/// Exact validation measurements for one group.
#[derive(Clone, Debug, Default)]
pub struct ValidationMetrics {
    pub min_clearance_mm: Option<f64>,
    pub min_edge_margin_mm: Option<f64>,
    pub nested_parts: usize,
}

#[derive(Clone, Debug)]
pub struct SheetPlan {
    pub material: String,
    pub thickness_mm: f64,
    pub sheet_index: usize,
    pub sheet_count: usize,
    pub width: f64,
    pub height: f64,
    pub edge_clearance: f64,
    pub gap_mm: f64,
    pub engine: String,
    pub placements: Vec<SheetPlacement>,
}

impl SheetPlan {
    pub fn group_label(&self) -> String {
        group_label(&self.material, self.thickness_mm)
    }
    pub fn filename(&self) -> String {
        format!(
            "LaserNest_{}_Sheet_{:02}_of_{:02}.dxf",
            self.group_label(),
            self.sheet_index,
            self.sheet_count
        )
    }
    pub fn parts_area(&self) -> f64 {
        let mut total = 0.0;
        for p in &self.placements {
            total += p.polygon.unsigned_area();
        }
        total
    }
    pub fn sheet_area(&self) -> f64 {
        self.width * self.height
    }
    pub fn utilization(&self) -> f64 {
        if self.sheet_area() > 0.0 {
            self.parts_area() / self.sheet_area()
        } else {
            0.0
        }
    }
}

#[derive(Clone, Debug)]
pub struct GroupSummary {
    pub material: String,
    pub thickness_mm: f64,
    pub pieces: usize,
    pub sheets: usize,
    pub net_area: f64,
    pub stock_area: f64,
    pub engine: String,
    pub elapsed_s: f64,
    pub nested_parts: usize,
    pub notes: String,
}

#[derive(Clone, Debug)]
pub struct LayoutMetrics {
    pub min_clearance_mm: Option<f64>,
    pub min_edge_margin_mm: Option<f64>,
    pub nested_parts: usize,
    pub nested_island_files: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LayoutResult {
    pub config: LayoutConfig,
    pub source_folder: PathBuf,
    pub output_folder: PathBuf,
    pub specs: Vec<PartSpec>,
    pub sheets: Vec<SheetPlan>,
    pub groups: Vec<GroupSummary>,
    pub metrics: LayoutMetrics,
    pub elapsed_s: f64,
}

impl LayoutResult {
    pub fn total_pieces(&self) -> usize {
        self.sheets.iter().map(|s| s.placements.len()).sum()
    }
    pub fn total_sheets(&self) -> usize {
        self.sheets.len()
    }
    pub fn net_area(&self) -> f64 {
        self.sheets.iter().map(|s| s.parts_area()).sum()
    }
    pub fn stock_area(&self) -> f64 {
        self.sheets.iter().map(|s| s.sheet_area()).sum()
    }
    pub fn scrap_area(&self) -> f64 {
        self.stock_area() - self.net_area()
    }
    pub fn utilization(&self) -> f64 {
        if self.stock_area() > 0.0 {
            self.net_area() / self.stock_area()
        } else {
            0.0
        }
    }
    pub fn material(&self, p: &SheetPlacement) -> &PartSpec {
        &self.specs[p.spec_index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_border_modes_round_trip_and_describe() {
        for mode in StockBorderMode::ALL {
            assert_eq!(StockBorderMode::from_str(mode.as_str()), Some(mode));
            assert!(mode.label().len() > 4);
        }
        assert_eq!(StockBorderMode::default(), StockBorderMode::Cut);
        assert_eq!(
            StockBorderMode::from_str(" STOCK "),
            Some(StockBorderMode::Reference)
        );
        assert_eq!(
            StockBorderMode::from_str("off"),
            Some(StockBorderMode::None)
        );
        assert_eq!(StockBorderMode::from_str("unknown"), None);
        assert_eq!(StockBorderMode::Cut.layer(), Some("0"));
        assert_eq!(StockBorderMode::Reference.layer(), Some("STOCK"));
        assert_eq!(StockBorderMode::None.layer(), None);
        assert_eq!(
            StockBorderMode::Cut.description(1500.0, 3000.0),
            "closed 1500 x 3000 mm stock outline on layer 0 (cut with the parts)"
        );
        assert_eq!(
            StockBorderMode::Reference.description(1500.0, 3000.0),
            "closed 1500 x 3000 mm stock outline on reference layer STOCK"
        );
        assert_eq!(
            StockBorderMode::None.description(1500.0, 3000.0),
            "no stock outline in the DXF"
        );
    }

    #[test]
    fn mirrored_primitive_transform_matches_nestbolt_contract() {
        // NestBolt mirrors local Y (x -> -x), rotates CCW, then translates.
        let line = CutPrimitive::Line {
            start: Pt::new(2.0, 1.0),
            end: Pt::new(0.0, 0.0),
        };
        let CutPrimitive::Line { start, end } = line.transform_mirrored(10.0, 10.0, 90.0, true)
        else {
            panic!("line must stay a line");
        };
        assert!((start.x - 9.0).abs() < 1e-9 && (start.y - 8.0).abs() < 1e-9);
        assert!((end.x - 10.0).abs() < 1e-9 && (end.y - 10.0).abs() < 1e-9);

        let circle = CutPrimitive::Circle {
            center: Pt::new(2.0, 1.0),
            radius: 5.0,
        };
        let CutPrimitive::Circle { center, radius } =
            circle.transform_mirrored(10.0, 10.0, 90.0, true)
        else {
            panic!("circle must stay a circle");
        };
        assert!((center.x - 9.0).abs() < 1e-9 && (center.y - 8.0).abs() < 1e-9);
        assert!((radius - 5.0).abs() < 1e-9);

        let polyline = CutPrimitive::Polyline {
            points: vec![Pt::new(0.0, 0.0), Pt::new(2.0, 1.0)],
            closed: true,
        };
        let CutPrimitive::Polyline { points, closed } =
            polyline.transform_mirrored(10.0, 10.0, 90.0, true)
        else {
            panic!("polyline must stay a polyline");
        };
        assert!(closed);
        assert!((points[0].x - 10.0).abs() < 1e-9 && (points[0].y - 10.0).abs() < 1e-9);
        assert!((points[1].x - 9.0).abs() < 1e-9 && (points[1].y - 8.0).abs() < 1e-9);

        // Unmirrored transforms keep their previous behaviour.
        let normal = line.transform(10.0, 10.0, 90.0);
        let CutPrimitive::Line { start, .. } = normal else {
            panic!("line must stay a line");
        };
        assert!((start.x - 9.0).abs() < 1e-9 && (start.y - 12.0).abs() < 1e-9);
    }
}
