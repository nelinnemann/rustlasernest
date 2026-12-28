//! Advisory layout-quality review.
//!
//! The optimiser minimises sheet count first.  A sheet can then be underfilled
//! in two very different ways:
//!
//! * a clean full-width strip at the top or bottom (or a full-length strip at a
//!   side) is a removable offcut that can be kept for the next customer; and
//! * empty space left inside the layout without a clean end strip is fragmented
//!   material that is much harder to reuse.
//!
//! This module measures both.  A low-utilisation sheet with a clean removable
//! end strip is reported as a reusable offcut and is **not** flagged.  Only
//! low-utilisation sheets in multi-sheet groups without such a strip are
//! flagged.  The review is advisory: it never changes placements or overrides
//! exact validation.
use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::model::{LayoutResult, SheetPlan};

/// Sheets below this net material utilisation are considered low-use.
pub const LOW_UTILISATION_THRESHOLD_PCT: f64 = 60.0;
/// Below this utilisation a low-use sheet without a reusable end strip is critical.
pub const CRITICAL_UTILISATION_PCT: f64 = 50.0;
/// A clean end strip must be at least this deep/wide to count as usable offcut
/// stock in the review.  This is an advisory threshold, not a cutting limit.
pub const MIN_REUSABLE_REMNANT_MM: f64 = 100.0;

#[derive(Clone, Debug, Serialize)]
pub struct QualityFlag {
    pub group: String,
    /// Human-readable group name for text reports.
    pub group_display: String,
    pub sheet: usize,
    pub sheet_count: usize,
    pub pieces: usize,
    pub utilisation_pct: f64,
    pub group_average_utilisation_pct: f64,
    pub empty_area_m2: f64,
    /// `critical` below 50 %, otherwise `review`.
    pub severity: String,
}

/// A clean strip at one end of a sheet that can be cut off and kept.
#[derive(Clone, Debug, Serialize)]
pub struct QualityRemnant {
    pub group: String,
    pub group_display: String,
    pub sheet: usize,
    pub sheet_count: usize,
    pub pieces: usize,
    pub utilisation_pct: f64,
    /// `top`, `bottom`, `left` or `right`.
    pub edge: String,
    /// Length along the stock edge: stock width for top/bottom, stock length for sides.
    pub edge_length_mm: f64,
    /// Inward depth of the clean strip after the edge cut allowance.
    pub depth_mm: f64,
    /// Gross offcut rectangle area, in m².
    pub area_m2: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct QualityReview {
    pub low_utilisation_threshold_pct: f64,
    pub critical_utilisation_threshold_pct: f64,
    pub min_reusable_remnant_mm: f64,
    pub reviewed_sheets: usize,
    pub flagged_sheets: usize,
    pub reusable_remnant_sheets: usize,
    pub reusable_remnant_area_m2: f64,
    pub flags: Vec<QualityFlag>,
    pub remnants: Vec<QualityRemnant>,
}

#[derive(Clone, Copy, Debug)]
struct CleanStrip {
    edge: &'static str,
    edge_length_mm: f64,
    depth_mm: f64,
    area_mm2: f64,
}

fn utilisation_pct(sheet: &SheetPlan) -> f64 {
    if sheet.sheet_area() > 0.0 {
        sheet.parts_area() / sheet.sheet_area() * 100.0
    } else {
        0.0
    }
}

fn severity(pct: f64) -> &'static str {
    if pct < CRITICAL_UTILISATION_PCT {
        "critical"
    } else {
        "review"
    }
}

fn fmt_dim(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract().abs() < 1e-9 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

/// Largest clean end strip that can be cut off without touching a part.  The
/// edge clearance is reserved between the outermost part and the cut line.
fn clean_end_strip(sheet: &SheetPlan) -> Option<CleanStrip> {
    if sheet.placements.is_empty() {
        return None;
    }
    let min_x = sheet
        .placements
        .iter()
        .map(|p| p.bbox[0])
        .fold(f64::INFINITY, f64::min);
    let min_y = sheet
        .placements
        .iter()
        .map(|p| p.bbox[1])
        .fold(f64::INFINITY, f64::min);
    let max_x = sheet
        .placements
        .iter()
        .map(|p| p.bbox[2])
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y = sheet
        .placements
        .iter()
        .map(|p| p.bbox[3])
        .fold(f64::NEG_INFINITY, f64::max);
    let edge = sheet.edge_clearance;
    let mut best: Option<CleanStrip> = None;
    let candidates = [
        ("top", sheet.width, sheet.height - max_y - edge),
        ("bottom", sheet.width, min_y - edge),
        ("left", sheet.height, min_x - edge),
        ("right", sheet.height, sheet.width - max_x - edge),
    ];
    for (name, edge_length_mm, depth_mm) in candidates {
        if depth_mm + 1e-9 < MIN_REUSABLE_REMNANT_MM {
            continue;
        }
        let strip = CleanStrip {
            edge: name,
            edge_length_mm,
            depth_mm,
            area_mm2: edge_length_mm * depth_mm,
        };
        if best.map(|b| strip.area_mm2 > b.area_mm2).unwrap_or(true) {
            best = Some(strip);
        }
    }
    best
}

fn remnant(sheet: &SheetPlan, strip: CleanStrip) -> QualityRemnant {
    QualityRemnant {
        group: sheet.group_label(),
        group_display: format!("{} {} mm", sheet.material, sheet.thickness_mm),
        sheet: sheet.sheet_index,
        sheet_count: sheet.sheet_count,
        pieces: sheet.placements.len(),
        utilisation_pct: utilisation_pct(sheet),
        edge: strip.edge.to_string(),
        edge_length_mm: strip.edge_length_mm,
        depth_mm: strip.depth_mm,
        area_m2: strip.area_mm2 / 1_000_000.0,
    }
}

/// The clean removable end offcut for one sheet, if it is at least
/// [`MIN_REUSABLE_REMNANT_MM`] deep/wide.
///
/// This is the same measurement the advisory quality review reports; the
/// manual touch-up editor shows it live while a part is being repositioned.
pub fn clean_end_offcut(sheet: &SheetPlan) -> Option<QualityRemnant> {
    clean_end_strip(sheet).map(|strip| remnant(sheet, strip))
}

/// An axis-aligned empty scrap rectangle measured in stock-sheet millimetres.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct EmptyRectangle {
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub area_m2: f64,
}

/// Largest clean empty rectangle and largest clean square on a sheet.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ScrapMeasure {
    pub rectangle: EmptyRectangle,
    pub square: EmptyRectangle,
}

fn sorted_unique(values: &mut Vec<f64>) {
    values.sort_by(|a, b| a.total_cmp(b));
    values.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
}

fn coordinate_index(values: &[f64], value: f64) -> usize {
    match values.binary_search_by(|candidate| candidate.total_cmp(&value)) {
        Ok(index) => index,
        Err(index) => index.saturating_sub(1).min(values.len().saturating_sub(1)),
    }
}

/// Measures the largest axis-aligned rectangle and square that can be cut out of
/// one sheet as clean reusable scrap.
///
/// Every part bounding box is expanded by the configured edge clearance, so a
/// clean end strip has exactly the same depth as [`clean_end_offcut`]: the
/// rectangle does not encroach on the protected margin around any part.  The
/// search uses the compressed x/y coordinates of those protected boxes and a
/// largest-rectangle-in-histogram sweep, so it is exact for the box model.
pub fn largest_empty_rectangles(sheet: &SheetPlan) -> Option<ScrapMeasure> {
    let width = sheet.width;
    let height = sheet.height;
    if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let margin = sheet.edge_clearance.max(0.0);
    let mut boxes: Vec<[f64; 4]> = Vec::with_capacity(sheet.placements.len());
    for placement in &sheet.placements {
        let x0 = (placement.bbox[0] - margin).clamp(0.0, width);
        let y0 = (placement.bbox[1] - margin).clamp(0.0, height);
        let x1 = (placement.bbox[2] + margin).clamp(0.0, width);
        let y1 = (placement.bbox[3] + margin).clamp(0.0, height);
        if x1 - x0 > 1e-9 && y1 - y0 > 1e-9 {
            boxes.push([x0, y0, x1, y1]);
        }
    }

    let mut xs = vec![0.0, width];
    let mut ys = vec![0.0, height];
    for b in &boxes {
        xs.push(b[0]);
        xs.push(b[2]);
        ys.push(b[1]);
        ys.push(b[3]);
    }
    sorted_unique(&mut xs);
    sorted_unique(&mut ys);
    let cols = xs.len().checked_sub(1)?;
    if cols == 0 || ys.len() < 2 {
        return None;
    }

    let mut heights = vec![0.0_f64; cols];
    let mut blocked = vec![false; cols];
    let mut best_rect: Option<(f64, EmptyRectangle)> = None;
    let mut best_square: Option<(f64, EmptyRectangle)> = None;

    for row in 0..ys.len() - 1 {
        let y_lo = ys[row];
        let y_hi = ys[row + 1];
        let row_height = y_hi - y_lo;
        if row_height <= 1e-9 {
            continue;
        }
        blocked.fill(false);
        for b in &boxes {
            if b[1] < y_hi - 1e-9 && b[3] > y_lo + 1e-9 {
                let start = coordinate_index(&xs, b[0]);
                let end = coordinate_index(&xs, b[2]);
                for cell in blocked.iter_mut().take(end).skip(start) {
                    *cell = true;
                }
            }
        }
        for (cell, value) in blocked.iter().zip(heights.iter_mut()) {
            if *cell {
                *value = 0.0;
            } else {
                *value += row_height;
            }
        }

        // Largest rectangle in a histogram with variable column widths.
        let mut stack: Vec<(usize, f64)> = Vec::new();
        for column in 0..=cols {
            let current = if column < cols { heights[column] } else { 0.0 };
            let mut start = column;
            while let Some(&(left, popped_height)) = stack.last() {
                if popped_height <= current + 1e-12 {
                    break;
                }
                stack.pop();
                let x0 = xs[left];
                let x1 = xs[column];
                let rect_width = x1 - x0;
                let y0 = y_hi - popped_height;
                if rect_width > 1e-9 && popped_height > 1e-9 {
                    let area = rect_width * popped_height;
                    if best_rect
                        .as_ref()
                        .is_none_or(|(best, _)| area > *best + 1e-9)
                    {
                        best_rect = Some((
                            area,
                            EmptyRectangle {
                                x_mm: x0,
                                y_mm: y0,
                                width_mm: rect_width,
                                height_mm: popped_height,
                                area_m2: area / 1_000_000.0,
                            },
                        ));
                    }
                    let side = rect_width.min(popped_height);
                    if best_square
                        .as_ref()
                        .is_none_or(|(best, _)| side > *best + 1e-9)
                    {
                        best_square = Some((
                            side,
                            EmptyRectangle {
                                x_mm: x0,
                                y_mm: y0,
                                width_mm: side,
                                height_mm: side,
                                area_m2: side * side / 1_000_000.0,
                            },
                        ));
                    }
                }
                start = left;
            }
            if current > 1e-9
                && stack
                    .last()
                    .is_none_or(|&(_, top_height)| top_height < current - 1e-12)
            {
                stack.push((start, current));
            }
        }
    }

    let (_, rectangle) = best_rect?;
    let (_, square) = best_square.unwrap_or((0.0, rectangle));
    Some(ScrapMeasure { rectangle, square })
}

/// Review low-utilisation sheets and clean end offcuts.
pub fn review(layout: &LayoutResult) -> QualityReview {
    let mut by_group: BTreeMap<String, Vec<&SheetPlan>> = BTreeMap::new();
    for sheet in &layout.sheets {
        by_group.entry(sheet.group_label()).or_default().push(sheet);
    }

    let mut remnants = Vec::new();
    let mut remnant_keys: HashSet<(String, usize)> = HashSet::new();
    for sheet in &layout.sheets {
        if let Some(strip) = clean_end_strip(sheet) {
            let key = (sheet.group_label(), sheet.sheet_index);
            remnant_keys.insert(key);
            remnants.push(remnant(sheet, strip));
        }
    }

    let mut reviewed_sheets = 0usize;
    let mut flags = Vec::new();
    for (group, sheets) in &by_group {
        if sheets.len() <= 1 {
            continue;
        }
        reviewed_sheets += sheets.len();
        let stock: f64 = sheets.iter().map(|s| s.sheet_area()).sum();
        let parts: f64 = sheets.iter().map(|s| s.parts_area()).sum();
        let average = if stock > 0.0 {
            parts / stock * 100.0
        } else {
            0.0
        };
        for sheet in sheets {
            let pct = utilisation_pct(sheet);
            let has_remnant = remnant_keys.contains(&(group.clone(), sheet.sheet_index));
            if pct + 1e-9 < LOW_UTILISATION_THRESHOLD_PCT && !has_remnant {
                flags.push(QualityFlag {
                    group: group.clone(),
                    group_display: format!("{} {} mm", sheet.material, sheet.thickness_mm),
                    sheet: sheet.sheet_index,
                    sheet_count: sheet.sheet_count,
                    pieces: sheet.placements.len(),
                    utilisation_pct: pct,
                    group_average_utilisation_pct: average,
                    empty_area_m2: (sheet.sheet_area() - sheet.parts_area()) / 1_000_000.0,
                    severity: severity(pct).to_string(),
                });
            }
        }
    }
    let reusable_remnant_area_m2: f64 = remnants.iter().map(|r| r.area_m2).sum();
    QualityReview {
        low_utilisation_threshold_pct: LOW_UTILISATION_THRESHOLD_PCT,
        critical_utilisation_threshold_pct: CRITICAL_UTILISATION_PCT,
        min_reusable_remnant_mm: MIN_REUSABLE_REMNANT_MM,
        reviewed_sheets,
        flagged_sheets: flags.len(),
        reusable_remnant_sheets: remnants.len(),
        reusable_remnant_area_m2,
        flags,
        remnants,
    }
}

/// Compact group note for the summary table / GUI notes column.
pub fn group_note(sheets: &[SheetPlan]) -> Option<String> {
    if sheets.is_empty() {
        return None;
    }
    let strips: Vec<Option<CleanStrip>> = sheets.iter().map(clean_end_strip).collect();
    if sheets.len() == 1 {
        return strips[0].map(|s| {
            format!(
                "Clean end offcut: {} × {} mm ({:.2} m²).",
                fmt_dim(s.edge_length_mm),
                fmt_dim(s.depth_mm),
                s.area_mm2 / 1_000_000.0
            )
        });
    }

    let low: Vec<(&SheetPlan, Option<CleanStrip>)> = sheets
        .iter()
        .zip(strips.iter())
        .filter(|(sheet, _)| utilisation_pct(sheet) + 1e-9 < LOW_UTILISATION_THRESHOLD_PCT)
        .map(|(sheet, strip)| (sheet, *strip))
        .collect();
    if low.is_empty() {
        return None;
    }
    let with: Vec<(&SheetPlan, CleanStrip)> = low
        .iter()
        .filter_map(|(sheet, strip)| strip.map(|s| (*sheet, s)))
        .collect();
    let without: Vec<&SheetPlan> = low
        .iter()
        .filter_map(|(sheet, strip)| strip.is_none().then_some(*sheet))
        .collect();

    if !without.is_empty() {
        let worst = without
            .iter()
            .min_by(|a, b| utilisation_pct(a).total_cmp(&utilisation_pct(b)))
            .expect("without is non-empty");
        let mut note = format!(
            "Quality flag: {} of {} sheet(s) below {:.1}% net utilisation with no reusable end offcut (lowest {:.1}% on sheet {}).",
            without.len(),
            sheets.len(),
            LOW_UTILISATION_THRESHOLD_PCT,
            utilisation_pct(worst),
            worst.sheet_index
        );
        if let Some((sheet, strip)) = with
            .iter()
            .max_by(|a, b| a.1.area_mm2.total_cmp(&b.1.area_mm2))
        {
            note.push_str(&format!(
                " Clean end offcut: {} × {} mm on sheet {}.",
                fmt_dim(strip.edge_length_mm),
                fmt_dim(strip.depth_mm),
                sheet.sheet_index
            ));
        }
        return Some(note);
    }

    let (sheet, strip) = with
        .iter()
        .max_by(|a, b| a.1.area_mm2.total_cmp(&b.1.area_mm2))
        .expect("with is non-empty");
    Some(format!(
        "Reusable end offcuts: {} of {} low-utilisation sheet(s) (largest {} × {} mm on sheet {}).",
        with.len(),
        sheets.len(),
        fmt_dim(strip.edge_length_mm),
        fmt_dim(strip.depth_mm),
        sheet.sheet_index
    ))
}

/// Format flagged sheets for `summary.txt`.
pub fn summary_lines(review: &QualityReview) -> Vec<String> {
    if review.reviewed_sheets == 0 {
        return vec!["  No multi-sheet group was present to review.".to_string()];
    }
    if review.flags.is_empty() {
        return vec![format!(
            "  No sheet in a multi-sheet group is below {:.1}% net utilisation without a reusable end offcut ({} sheet(s) reviewed).",
            review.low_utilisation_threshold_pct, review.reviewed_sheets
        )];
    }
    let mut lines = vec![format!(
        "  {} of {} multi-sheet sheet(s) are below {:.1}% net utilisation with no reusable end offcut:",
        review.flagged_sheets, review.reviewed_sheets, review.low_utilisation_threshold_pct
    )];
    for flag in &review.flags {
        lines.push(format!(
            "    - {}: Sheet {:02}/{:02} — {:.1}% (group average {:.1}%, {:.2} m² empty) [{}]",
            flag.group_display,
            flag.sheet,
            flag.sheet_count,
            flag.utilisation_pct,
            flag.group_average_utilisation_pct,
            flag.empty_area_m2,
            flag.severity
        ));
    }
    lines.push(
        "  Sheets below 60.0% that leave a clean end offcut are counted as reusable offcut, not flagged."
            .to_string(),
    );
    lines
}

/// Format removable end offcuts for `summary.txt`.
pub fn remnant_lines(review: &QualityReview) -> Vec<String> {
    if review.remnants.is_empty() {
        return vec![format!(
            "  No clean end offcut at least {:.1} mm deep/wide was found.",
            review.min_reusable_remnant_mm
        )];
    }
    let mut lines = vec![format!(
        "  Clean end offcuts (after edge cut allowance; at least {:.1} mm deep/wide): {} sheet(s), {:.2} m² gross.",
        review.min_reusable_remnant_mm,
        review.reusable_remnant_sheets,
        review.reusable_remnant_area_m2
    )];
    for rem in &review.remnants {
        lines.push(format!(
            "    - {}: Sheet {:02}/{:02} — {} strip {} × {} mm ({:.2} m²)",
            rem.group_display,
            rem.sheet,
            rem.sheet_count,
            rem.edge,
            fmt_dim(rem.edge_length_mm),
            fmt_dim(rem.depth_mm),
            rem.area_m2
        ));
    }
    lines.push(
        "  These are removable full-width top/bottom or full-length left/right strips; trim their edges for the next customer as usual."
            .to_string(),
    );
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LayoutConfig, LayoutMetrics, SheetPlacement, SheetPlan};
    use geo::{Coord, LineString, Polygon};
    use std::path::PathBuf;

    fn rect_polygon(x: f64, y: f64, w: f64, h: f64) -> Polygon<f64> {
        Polygon::new(
            LineString::new(vec![
                Coord { x, y },
                Coord { x: x + w, y },
                Coord { x: x + w, y: y + h },
                Coord { x, y: y + h },
                Coord { x, y },
            ]),
            vec![],
        )
    }

    fn sheet_with_rects(
        material: &str,
        thickness: f64,
        index: usize,
        count: usize,
        rects: &[(f64, f64, f64, f64)],
    ) -> SheetPlan {
        let placements = rects
            .iter()
            .enumerate()
            .map(|(i, &(x, y, w, h))| SheetPlacement {
                spec_index: 0,
                copy_index: i,
                x,
                y,
                rotation_deg: 0.0,
                mirrored: false,
                polygon: rect_polygon(x, y, w, h),
                bbox: [x, y, x + w, y + h],
                inside_hole: false,
                part_no: i + 1,
            })
            .collect();
        SheetPlan {
            material: material.to_string(),
            thickness_mm: thickness,
            sheet_index: index,
            sheet_count: count,
            width: 1500.0,
            height: 3000.0,
            edge_clearance: 10.0,
            gap_mm: 8.0,
            engine: "test".to_string(),
            placements,
        }
    }

    /// Bottom-left packed sheet leaving a clean top end offcut.
    fn bottom_sheet(
        material: &str,
        thickness: f64,
        index: usize,
        count: usize,
        frac: f64,
    ) -> SheetPlan {
        let target = 1500.0 * 3000.0 * frac;
        let width = 1450.0;
        let height = target / width;
        sheet_with_rects(
            material,
            thickness,
            index,
            count,
            &[(10.0, 10.0, width, height)],
        )
    }

    /// Sheet whose parts reach all four edges, so no clean end strip exists.
    fn spanning_sheet(
        material: &str,
        thickness: f64,
        index: usize,
        count: usize,
        frac: f64,
    ) -> SheetPlan {
        let target = 1500.0 * 3000.0 * frac;
        let bar_area = 2.0 * 80.0 * 2980.0;
        let central_height = (target - bar_area) / 1320.0;
        sheet_with_rects(
            material,
            thickness,
            index,
            count,
            &[
                (10.0, 10.0, 80.0, 2980.0),
                (1410.0, 10.0, 80.0, 2980.0),
                (90.0, 10.0, 1320.0, central_height),
            ],
        )
    }

    fn layout(sheets: Vec<SheetPlan>) -> LayoutResult {
        LayoutResult {
            config: LayoutConfig::default(),
            source_folder: PathBuf::from("source"),
            output_folder: PathBuf::from("output"),
            specs: Vec::new(),
            sheets,
            groups: Vec::new(),
            metrics: LayoutMetrics {
                min_clearance_mm: Some(8.0),
                min_edge_margin_mm: Some(10.0),
                nested_parts: 0,
                nested_island_files: Vec::new(),
            },
            elapsed_s: 0.0,
        }
    }

    #[test]
    fn low_utilisation_without_remnant_is_flagged() {
        let sheets = vec![
            spanning_sheet("S235JR", 8.0, 1, 2, 0.443),
            spanning_sheet("S235JR", 8.0, 2, 2, 0.550),
        ];
        let review = review(&layout(sheets));
        assert_eq!(review.reviewed_sheets, 2);
        assert_eq!(review.remnants.len(), 0);
        assert_eq!(review.flagged_sheets, 2);
        assert_eq!(review.flags[0].severity, "critical");
        assert_eq!(review.flags[1].severity, "review");
        let note = group_note(&review_flags_sheets()).expect("flag note");
        assert!(note.contains("Quality flag: 2 of 2"), "{note}");
        assert!(note.contains("no reusable end offcut"), "{note}");
    }

    fn review_flags_sheets() -> Vec<SheetPlan> {
        vec![
            spanning_sheet("S235JR", 8.0, 1, 2, 0.443),
            spanning_sheet("S235JR", 8.0, 2, 2, 0.550),
        ]
    }

    #[test]
    fn clean_end_remnant_suppresses_low_utilisation_flag() {
        let sheets = vec![
            bottom_sheet("S235JR", 8.0, 1, 2, 0.443),
            bottom_sheet("S235JR", 8.0, 2, 2, 0.443),
        ];
        let review = review(&layout(sheets.clone()));
        assert_eq!(review.reviewed_sheets, 2);
        assert_eq!(review.remnants.len(), 2);
        assert_eq!(review.flagged_sheets, 0);
        assert_eq!(review.remnants[0].edge, "top");
        assert!(review.remnants[0].depth_mm > 900.0);
        let note = group_note(&sheets).expect("remnant note");
        assert!(note.contains("Reusable end offcuts: 2 of 2"), "{note}");
        assert!(!note.contains("Quality flag"), "{note}");
    }

    #[test]
    fn single_sheet_group_is_not_flagged_but_reports_offcut() {
        let sheets = vec![bottom_sheet("S235JR", 10.0, 1, 1, 0.018)];
        let review = review(&layout(sheets.clone()));
        assert_eq!(review.reviewed_sheets, 0);
        assert_eq!(review.flagged_sheets, 0);
        assert_eq!(review.remnants.len(), 1);
        let note = group_note(&sheets).expect("offcut note");
        assert!(note.starts_with("Clean end offcut:"), "{note}");
        assert!(note.contains("m²"), "{note}");
    }

    #[test]
    fn mixed_group_flags_only_the_sheet_without_an_offcut() {
        let sheets = vec![
            spanning_sheet("S235JR", 8.0, 1, 2, 0.527),
            bottom_sheet("S235JR", 8.0, 2, 2, 0.359),
        ];
        let review = review(&layout(sheets.clone()));
        assert_eq!(review.flagged_sheets, 1);
        assert_eq!(review.flags[0].sheet, 1);
        assert_eq!(review.remnants.len(), 1);
        assert_eq!(review.remnants[0].sheet, 2);
        let note = group_note(&sheets).expect("mixed note");
        assert!(note.contains("Quality flag: 1 of 2"), "{note}");
        assert!(note.contains("Clean end offcut:"), "{note}");
        assert!(note.contains("on sheet 2"), "{note}");
    }

    #[test]
    fn largest_empty_rectangle_matches_the_clean_end_offcut() {
        let sheet = sheet_with_rects("S235JR", 1.0, 11, 11, &[(10.0, 10.0, 1200.0, 1793.0)]);
        let scrap = largest_empty_rectangles(&sheet).expect("scrap measurement");
        assert!((scrap.rectangle.width_mm - 1500.0).abs() < 1e-6);
        assert!((scrap.rectangle.height_mm - 1187.0).abs() < 1e-6);
        assert!((scrap.square.width_mm - 1187.0).abs() < 1e-6);
        let offcut = clean_end_offcut(&sheet).expect("clean end offcut");
        assert_eq!(offcut.edge, "top");
        assert!((offcut.depth_mm - scrap.rectangle.height_mm).abs() < 1e-6);
    }

    #[test]
    fn moving_the_side_strip_above_the_rows_increases_the_clean_rectangle() {
        // The 1 mm S235JR sheet 11 layout: 1200 x 77 mm rows from y=10 to
        // y=1803 and a 77 x 1200 mm vertical strip at x=1211, y=1211.
        let before = sheet_with_rects(
            "S235JR",
            1.0,
            11,
            11,
            &[(10.0, 10.0, 1200.0, 1793.0), (1211.0, 1211.0, 77.0, 1200.0)],
        );
        let before_scrap = largest_empty_rectangles(&before).expect("before measurement");
        assert!((before_scrap.rectangle.width_mm - 1201.0).abs() < 1e-6);
        assert!((before_scrap.rectangle.height_mm - 1187.0).abs() < 1e-6);
        assert!((before_scrap.square.width_mm - 1187.0).abs() < 1e-6);
        assert!((before_scrap.rectangle.area_m2 - 1.425587).abs() < 1e-5);
        let before_offcut = clean_end_offcut(&before).expect("before offcut");
        assert!((before_offcut.depth_mm - 579.0).abs() < 1e-6);

        // Move/rotate the strip to sit horizontally above the last row
        // (y=1804..1881), exactly as the manual touch-up editor allows.
        let after = sheet_with_rects(
            "S235JR",
            1.0,
            11,
            11,
            &[(10.0, 10.0, 1200.0, 1793.0), (10.0, 1804.0, 1200.0, 77.0)],
        );
        let after_scrap = largest_empty_rectangles(&after).expect("after measurement");
        assert!((after_scrap.rectangle.width_mm - 1500.0).abs() < 1e-6);
        assert!((after_scrap.rectangle.height_mm - 1109.0).abs() < 1e-6);
        assert!((after_scrap.square.width_mm - 1109.0).abs() < 1e-6);
        assert!((after_scrap.rectangle.area_m2 - 1.6635).abs() < 1e-5);
        let after_offcut = clean_end_offcut(&after).expect("after offcut");
        assert!((after_offcut.depth_mm - 1109.0).abs() < 1e-6);
        assert!(after_scrap.rectangle.area_m2 > before_scrap.rectangle.area_m2);
        assert!(after_offcut.area_m2 > before_offcut.area_m2);
    }
}
