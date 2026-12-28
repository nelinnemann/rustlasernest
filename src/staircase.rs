//! Staircase-comb candidate for repeated L-profile cut parts.
//!
//! A group of long L-shaped profiles has a packing pattern that local NFP
//! searches rarely find: each L nests into the notch of the previous one at a
//! fixed pitch, forming an interlocked staircase.  Two such staircases side by
//! side fill a sheet evenly and leave a clean full-width end strip; the small
//! remaining parts fit in the rectangular gaps between the staircases.
//!
//! This module detects L profiles from their outer contour (long arm, short
//! foot, one empty bbox corner), assigns each part to the descending or
//! ascending staircase (mirroring flat patterns when that is needed to balance
//! the two roles), places the staircases with an exact gap pitch, packs the
//! remaining parts by their bounding envelopes into the gap rectangles, and
//! returns a normal [`EngineOutput`].  The pipeline validates the candidate
//! with the same exact validator as every other engine; nothing is exported
//! unless it passes.
use geo::{Area, BoundingRect, Contains, Point, Polygon};

use crate::geometry::{transform_polygon, transform_polygon_mirrored};
use crate::model::{EngineOutput, LaserNestError, LayoutConfig, PartSpec, RawPlacement};
use crate::rectpack::{Fitness, MaxRectsBin};

/// Engine name shown in reports.
pub const ENGINE: &str = "true-shape (staircase comb)";

/// Added to the measured arm thickness when deriving the staircase pitch.
const PITCH_SAFETY_MM: f64 = 1.0;
/// Added to gap boundaries so a rounded source corner cannot shave a gap.
const BOUNDARY_SAFETY_MM: f64 = 0.5;
const CORNER_INSET_MAX_MM: f64 = 5.0;
const EDGE_TOL_MM: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Descending,
    Ascending,
}

#[derive(Clone, Debug)]
struct RoleOption {
    rotation_deg: f64,
    mirrored: bool,
    short_len: f64,
    long_len: f64,
    leg_thickness: f64,
    foot_thickness: f64,
    /// Transformed polygon bounding box at origin `(0, 0)`.
    local_bbox: [f64; 4],
}

#[derive(Clone, Debug, Default)]
struct LProfile {
    descending: Option<RoleOption>,
    ascending: Option<RoleOption>,
}

#[derive(Clone, Debug)]
struct LInstance {
    spec_index: usize,
    copy_index: usize,
    descending: Option<RoleOption>,
    ascending: Option<RoleOption>,
}

#[derive(Clone, Debug)]
struct ChainPart {
    spec_index: usize,
    copy_index: usize,
    option: RoleOption,
}

#[derive(Clone, Copy, Debug)]
struct Bin {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[derive(Clone, Copy, Debug)]
struct SmallPlacement {
    spec_index: usize,
    copy_index: usize,
    x: f64,
    y: f64,
    rotation_deg: f64,
}

fn bbox(poly: &Polygon<f64>) -> Option<[f64; 4]> {
    let rect = poly.bounding_rect()?;
    Some([rect.min().x, rect.min().y, rect.max().x, rect.max().y])
}

fn occupied(poly: &Polygon<f64>, x: f64, y: f64) -> bool {
    poly.contains(&Point::new(x, y))
}

/// Recognize a vertical L profile whose long arm is on the left and whose short
/// foot is at the top (descending) or bottom (ascending).  Three occupied bbox
/// corners and one empty notch corner are the characteristic L signature.
/// Returns the arm/foot thicknesses measured from the outer ring.
fn role_from_polygon(poly: &Polygon<f64>) -> Option<(Role, f64, f64)> {
    let [x0, y0, x1, y1] = bbox(poly)?;
    let width = x1 - x0;
    let height = y1 - y0;
    if !(width.is_finite() && height.is_finite()) || width <= 0.0 || height <= 0.0 {
        return None;
    }
    if height <= 2.0 * width {
        return None;
    }
    let area_ratio = poly.unsigned_area() / (width * height);
    if !(0.02..=0.45).contains(&area_ratio) {
        return None;
    }
    let inset = (0.1 * width.min(height)).min(CORNER_INSET_MAX_MM);
    let top_left = occupied(poly, x0 + inset, y1 - inset);
    let top_right = occupied(poly, x1 - inset, y1 - inset);
    let bottom_left = occupied(poly, x0 + inset, y0 + inset);
    let bottom_right = occupied(poly, x1 - inset, y0 + inset);
    if occupied(poly, (x0 + x1) / 2.0, (y0 + y1) / 2.0) {
        return None;
    }
    let role = if top_left && top_right && bottom_left && !bottom_right {
        Role::Descending
    } else if top_left && bottom_left && bottom_right && !top_right {
        Role::Ascending
    } else {
        return None;
    };
    let ring: Vec<(f64, f64)> = poly.exterior().coords().map(|c| (c.x, c.y)).collect();
    let leg_thickness = match role {
        Role::Descending => {
            // Bottom end: only the long left leg is present.
            let edge = ring
                .iter()
                .filter(|(_, y)| y - y0 <= 1.0)
                .map(|(x, _)| *x)
                .fold(f64::NEG_INFINITY, f64::max);
            edge - x0
        }
        Role::Ascending => {
            // Top end: only the long left leg is present.
            let edge = ring
                .iter()
                .filter(|(_, y)| y1 - y <= 1.0)
                .map(|(x, _)| *x)
                .fold(f64::NEG_INFINITY, f64::max);
            edge - x0
        }
    };
    let foot_thickness = match role {
        Role::Descending => {
            // Right end: the foot lies at the top.
            let inner = ring
                .iter()
                .filter(|(x, _)| x1 - x <= 1.0)
                .map(|(_, y)| *y)
                .fold(f64::INFINITY, f64::min);
            y1 - inner
        }
        Role::Ascending => {
            // Right end: the foot lies at the bottom.
            let inner = ring
                .iter()
                .filter(|(x, _)| x1 - x <= 1.0)
                .map(|(_, y)| *y)
                .fold(f64::NEG_INFINITY, f64::max);
            inner - y0
        }
    };
    if !(leg_thickness.is_finite() && foot_thickness.is_finite())
        || leg_thickness <= 0.5
        || foot_thickness <= 0.5
        || leg_thickness >= width * 0.5
        || foot_thickness >= height * 0.5
    {
        return None;
    }
    Some((role, leg_thickness, foot_thickness))
}

fn better_option(candidate: &RoleOption, incumbent: &RoleOption) -> bool {
    if candidate.mirrored != incumbent.mirrored {
        return !candidate.mirrored;
    }
    candidate.rotation_deg < incumbent.rotation_deg
}

fn detect_profile(spec: &PartSpec) -> Option<LProfile> {
    let mut profile = LProfile::default();
    for mirrored in [false, true] {
        for rotation_deg in [0.0, 90.0, 180.0, 270.0] {
            let poly = transform_polygon_mirrored(
                &spec.geometry.material,
                0.0,
                0.0,
                rotation_deg,
                mirrored,
            );
            let Some((role, leg_thickness, foot_thickness)) = role_from_polygon(&poly) else {
                continue;
            };
            let Some([lx0, ly0, lx1, ly1]) = bbox(&poly) else {
                continue;
            };
            let option = RoleOption {
                rotation_deg,
                mirrored,
                short_len: lx1 - lx0,
                long_len: ly1 - ly0,
                leg_thickness,
                foot_thickness,
                local_bbox: [lx0, ly0, lx1, ly1],
            };
            let slot = match role {
                Role::Descending => &mut profile.descending,
                Role::Ascending => &mut profile.ascending,
            };
            if slot
                .as_ref()
                .is_none_or(|existing| better_option(&option, existing))
            {
                *slot = Some(option);
            }
        }
    }
    if profile.descending.is_none() && profile.ascending.is_none() {
        None
    } else {
        Some(profile)
    }
}

fn available(option: &Option<RoleOption>, allow_mirror: bool) -> Option<RoleOption> {
    option
        .as_ref()
        .filter(|option| allow_mirror || !option.mirrored)
        .cloned()
}

fn option_for<'a>(instance: &'a LInstance, role: Role) -> Option<&'a RoleOption> {
    match role {
        Role::Descending => instance.descending.as_ref(),
        Role::Ascending => instance.ascending.as_ref(),
    }
}

fn short_len(instance: &LInstance, role: Role) -> f64 {
    option_for(instance, role).map_or(0.0, |option| option.short_len)
}

fn is_unmirrored(instance: &LInstance, role: Role) -> bool {
    option_for(instance, role).is_some_and(|option| !option.mirrored)
}

/// Assign exactly `target_descending` instances to the descending role and the
/// rest to the ascending role.  Prefer unmirrored options; when the counts have
/// to be balanced, convert parts with the largest short arm first so the
/// resulting chains stay as narrow as possible.
fn assign_roles(instances: &[LInstance], target_descending: usize) -> Option<Vec<Role>> {
    let total = instances.len();
    let target_ascending = total.checked_sub(target_descending)?;
    let mut roles: Vec<Option<Role>> = vec![None; total];
    let mut descending = 0usize;
    let mut ascending = 0usize;

    // First give parts with only one available role that role.
    for (index, instance) in instances.iter().enumerate() {
        match (&instance.descending, &instance.ascending) {
            (Some(_), None) => {
                roles[index] = Some(Role::Descending);
                descending += 1;
            }
            (None, Some(_)) => {
                roles[index] = Some(Role::Ascending);
                ascending += 1;
            }
            _ => {}
        }
    }

    // Parts with both roles: use unmirrored options first, then fill deficits.
    for (index, instance) in instances.iter().enumerate() {
        if roles[index].is_some() {
            continue;
        }
        let can_descending = instance.descending.is_some();
        let can_ascending = instance.ascending.is_some();
        if !can_descending && !can_ascending {
            return None;
        }
        if can_descending && can_ascending {
            let prefer_descending = is_unmirrored(instance, Role::Descending);
            let prefer_ascending = is_unmirrored(instance, Role::Ascending);
            let choose = if prefer_descending != prefer_ascending {
                if prefer_descending {
                    Role::Descending
                } else {
                    Role::Ascending
                }
            } else if descending <= ascending {
                Role::Descending
            } else {
                Role::Ascending
            };
            roles[index] = Some(choose);
            match choose {
                Role::Descending => descending += 1,
                Role::Ascending => ascending += 1,
            }
        } else if can_descending {
            roles[index] = Some(Role::Descending);
            descending += 1;
        } else {
            roles[index] = Some(Role::Ascending);
            ascending += 1;
        }
    }

    // Move parts from an over-subscribed role until the split matches the
    // target.  Only parts with an option for the other role can move.
    loop {
        let (from, to) = if descending > target_descending {
            (Role::Descending, Role::Ascending)
        } else if ascending > target_ascending {
            (Role::Ascending, Role::Descending)
        } else {
            break;
        };
        let mut best: Option<(usize, f64, bool)> = None;
        for (index, instance) in instances.iter().enumerate() {
            if roles[index] != Some(from) || option_for(instance, to).is_none() {
                continue;
            }
            let score = short_len(instance, from);
            let unmoved_is_unmirrored = is_unmirrored(instance, to);
            let candidate = (index, score, unmoved_is_unmirrored);
            if best.is_none_or(|(_, best_score, best_unmirrored)| {
                score > best_score + 1e-9
                    || ((score - best_score).abs() <= 1e-9
                        && unmoved_is_unmirrored
                        && !best_unmirrored)
            }) {
                best = Some(candidate);
            }
        }
        let (index, _, _) = best?;
        roles[index] = Some(to);
        match from {
            Role::Descending => descending -= 1,
            Role::Ascending => ascending -= 1,
        }
        match to {
            Role::Descending => descending += 1,
            Role::Ascending => ascending += 1,
        }
    }
    if descending != target_descending || ascending != target_ascending {
        return None;
    }
    roles.into_iter().collect()
}

#[derive(Clone, Copy, Debug)]
enum SmallSort {
    Area,
    LongSide,
    Height,
    Width,
}

/// Pack all small parts of one sheet into its free gap rectangles.  Each bin is
/// a MaxRects container; parts are placed by their bounding envelopes with the
/// required gap included.  Several fitness values, sort orders and bin orders
/// are tried; the first complete packing wins.
fn pack_small_parts(
    specs: &[PartSpec],
    parts: &[(usize, usize)],
    bins: &[Bin],
    gap_mm: f64,
) -> Option<Vec<SmallPlacement>> {
    if parts.is_empty() {
        return Some(Vec::new());
    }
    if bins.is_empty() {
        return None;
    }
    let fitnesses = [Fitness::Bssf, Fitness::Baf, Fitness::Bl, Fitness::Blsf];
    let sorts = [
        SmallSort::Area,
        SmallSort::LongSide,
        SmallSort::Height,
        SmallSort::Width,
    ];
    for fitness in fitnesses {
        for sort in sorts {
            for reverse_bins in [false, true] {
                let mut order: Vec<usize> = (0..parts.len()).collect();
                order.sort_by(|&a, &b| {
                    let key = |index: usize| {
                        let (spec_index, _) = parts[index];
                        let geometry = &specs[spec_index].geometry;
                        match sort {
                            SmallSort::Area => geometry.width * geometry.height,
                            SmallSort::LongSide => geometry.width.max(geometry.height),
                            SmallSort::Height => geometry.height,
                            SmallSort::Width => geometry.width,
                        }
                    };
                    let ka = key(a);
                    let kb = key(b);
                    kb.partial_cmp(&ka)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.cmp(&b))
                });
                let mut states: Vec<MaxRectsBin> = bins
                    .iter()
                    .map(|bin| MaxRectsBin::new(bin.width, bin.height, fitness, true))
                    .collect();
                let mut placements = Vec::with_capacity(parts.len());
                let mut complete = true;
                for index in order {
                    let (spec_index, copy_index) = parts[index];
                    let geometry = &specs[spec_index].geometry;
                    let input_w = geometry.width + gap_mm;
                    let input_h = geometry.height + gap_mm;
                    let bin_order: Vec<usize> = if reverse_bins {
                        (0..bins.len()).rev().collect()
                    } else {
                        (0..bins.len()).collect()
                    };
                    let mut placed = None;
                    for bin_index in bin_order {
                        if let Some((x, y, placed_w, placed_h)) =
                            states[bin_index].add_rect(input_w, input_h)
                        {
                            let rotation_deg = if (placed_w - input_w).abs() <= 1e-6
                                && (placed_h - input_h).abs() <= 1e-6
                            {
                                0.0
                            } else if (placed_w - input_h).abs() <= 1e-6
                                && (placed_h - input_w).abs() <= 1e-6
                            {
                                90.0
                            } else {
                                0.0
                            };
                            placed = Some((bin_index, x, y, rotation_deg));
                            break;
                        }
                    }
                    let Some((bin_index, local_x, local_y, rotation_deg)) = placed else {
                        complete = false;
                        break;
                    };
                    let local = transform_polygon(&geometry.material, 0.0, 0.0, rotation_deg);
                    let local_bbox = bbox(&local)?;
                    let bin = &bins[bin_index];
                    let desired_x = bin.x + local_x;
                    let desired_y = bin.y + local_y;
                    placements.push(SmallPlacement {
                        spec_index,
                        copy_index,
                        x: desired_x - local_bbox[0],
                        y: desired_y - local_bbox[1],
                        rotation_deg,
                    });
                }
                if complete {
                    return Some(placements);
                }
            }
        }
    }
    None
}

fn split_even(total: usize, parts: usize) -> Vec<usize> {
    if parts == 0 {
        return Vec::new();
    }
    let base = total / parts;
    let remainder = total % parts;
    (0..parts)
        .map(|index| base + usize::from(index < remainder))
        .collect()
}

fn round_robin<T: Clone>(items: &[T], sheets: usize) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = vec![Vec::new(); sheets];
    for (index, item) in items.iter().enumerate() {
        out[index % sheets].push(item.clone());
    }
    out
}

/// Try to build a staircase-comb layout for one material/thickness group.
///
/// Returns `Ok(None)` when the group is not eligible (no repeated L profiles,
/// too few copies, a chain longer than the sheet, or the small parts do not fit
/// in the gap rectangles).  The caller keeps its normal engines and falls back
/// to them in that case.
pub fn run_staircase_comb(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
    gap_mm: f64,
) -> Result<Option<EngineOutput>, LaserNestError> {
    if gap_mm < 0.0 || !gap_mm.is_finite() {
        return Ok(None);
    }
    let edge = config.edge_clearance;
    let stock_w = config.stock_width;
    let stock_h = config.stock_length;
    let usable_w = stock_w - 2.0 * edge;
    let usable_h = stock_h - 2.0 * edge;
    if usable_w <= 0.0 || usable_h <= 0.0 {
        return Ok(None);
    }

    let mut profiles: Vec<(usize, LProfile)> = Vec::new();
    let mut small_specs: Vec<usize> = Vec::new();
    for &spec_index in group {
        match detect_profile(&specs[spec_index]) {
            Some(profile) => profiles.push((spec_index, profile)),
            None => small_specs.push(spec_index),
        }
    }

    let mut instances: Vec<LInstance> = Vec::new();
    for (spec_index, profile) in &profiles {
        let descending = available(&profile.descending, config.allow_mirror);
        let ascending = available(&profile.ascending, config.allow_mirror);
        if descending.is_none() && ascending.is_none() {
            return Ok(None);
        }
        for copy_index in 0..specs[*spec_index].quantity {
            instances.push(LInstance {
                spec_index: *spec_index,
                copy_index,
                descending: descending.clone(),
                ascending: ascending.clone(),
            });
        }
    }
    let total_l = instances.len();
    if total_l < 4 {
        return Ok(None);
    }

    let mut max_short = 0.0_f64;
    let mut max_long = 0.0_f64;
    let mut max_leg = 0.0_f64;
    for instance in &instances {
        for option in [&instance.descending, &instance.ascending] {
            if let Some(option) = option {
                max_short = max_short.max(option.short_len);
                max_long = max_long.max(option.long_len);
                max_leg = max_leg.max(option.leg_thickness);
            }
        }
    }
    if max_short <= 0.0 || max_long <= 0.0 || max_leg <= 0.0 {
        return Ok(None);
    }
    let pitch = gap_mm + max_leg + PITCH_SAFETY_MM;
    let mut max_chain = 0usize;
    for n in 1..=total_l {
        let chain_w = (n as f64 - 1.0) * pitch + max_short;
        let chain_h = max_long + (n as f64 - 1.0) * pitch;
        if 2.0 * chain_w + gap_mm <= usable_w + EDGE_TOL_MM && chain_h <= usable_h + EDGE_TOL_MM {
            max_chain = n;
        } else {
            break;
        }
    }
    if max_chain < 2 {
        return Ok(None);
    }

    let target_descending = total_l / 2;
    if target_descending == 0 {
        return Ok(None);
    }
    let Some(roles) = assign_roles(&instances, target_descending) else {
        return Ok(None);
    };
    let target_ascending = total_l - target_descending;
    let sheets = target_descending
        .div_ceil(max_chain)
        .max(target_ascending.div_ceil(max_chain));
    if sheets == 0 || sheets > total_l {
        return Ok(None);
    }

    let mut descending_instances: Vec<usize> = Vec::new();
    let mut ascending_instances: Vec<usize> = Vec::new();
    for (index, role) in roles.iter().enumerate() {
        match role {
            Role::Descending => descending_instances.push(index),
            Role::Ascending => ascending_instances.push(index),
        }
    }
    // Spread the widest/short-armed parts across the sheets so both chains on
    // both sheets have comparable widths.
    descending_instances.sort_by(|&a, &b| {
        short_len(&instances[b], Role::Descending)
            .partial_cmp(&short_len(&instances[a], Role::Descending))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });
    ascending_instances.sort_by(|&a, &b| {
        short_len(&instances[b], Role::Ascending)
            .partial_cmp(&short_len(&instances[a], Role::Ascending))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });
    let per_sheet_descending = round_robin(&descending_instances, sheets);
    let per_sheet_ascending = round_robin(&ascending_instances, sheets);
    if per_sheet_descending.iter().any(Vec::is_empty)
        || per_sheet_ascending.iter().any(Vec::is_empty)
    {
        return Ok(None);
    }

    // Distribute the remaining (small) parts evenly across the sheets.  Each
    // copy keeps its index, so the exact validator still sees every source copy
    // exactly once.
    let mut small_per_sheet: Vec<Vec<(usize, usize)>> = vec![Vec::new(); sheets];
    for &spec_index in &small_specs {
        let quantity = specs[spec_index].quantity;
        let mut copy = 0usize;
        for (sheet, count) in split_even(quantity, sheets).into_iter().enumerate() {
            for _ in 0..count {
                small_per_sheet[sheet].push((spec_index, copy));
                copy += 1;
            }
        }
    }

    let mut placements: Vec<RawPlacement> = Vec::new();
    let mut sheet_details: Vec<serde_json::Value> = Vec::new();
    let mut mirrored_count = 0usize;
    let mut top_strip_min = f64::INFINITY;
    for sheet in 0..sheets {
        // Sort each chain by short arm descending: the widest feet sit at the
        // low-index end and the narrowest foot is last, minimising chain width.
        let mut descending: Vec<ChainPart> = per_sheet_descending[sheet]
            .iter()
            .map(|&index| ChainPart {
                spec_index: instances[index].spec_index,
                copy_index: instances[index].copy_index,
                option: instances[index]
                    .descending
                    .clone()
                    .expect("assigned descending role has an option"),
            })
            .collect();
        let mut ascending: Vec<ChainPart> = per_sheet_ascending[sheet]
            .iter()
            .map(|&index| ChainPart {
                spec_index: instances[index].spec_index,
                copy_index: instances[index].copy_index,
                option: instances[index]
                    .ascending
                    .clone()
                    .expect("assigned ascending role has an option"),
            })
            .collect();
        descending.sort_by(|a, b| {
            b.option
                .short_len
                .partial_cmp(&a.option.short_len)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.spec_index.cmp(&b.spec_index))
                .then_with(|| a.copy_index.cmp(&b.copy_index))
        });
        ascending.sort_by(|a, b| {
            b.option
                .short_len
                .partial_cmp(&a.option.short_len)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.spec_index.cmp(&b.spec_index))
                .then_with(|| a.copy_index.cmp(&b.copy_index))
        });

        let mut chain_top = edge;
        for (index, part) in descending.iter().enumerate() {
            chain_top = chain_top.max(edge + part.option.long_len + index as f64 * pitch);
        }
        for (index, part) in ascending.iter().enumerate() {
            chain_top = chain_top.max(edge + part.option.long_len + index as f64 * pitch);
        }
        if chain_top > stock_h - edge + EDGE_TOL_MM {
            return Ok(None);
        }
        let top_strip = stock_h - edge - chain_top;
        if top_strip < 0.0 {
            return Ok(None);
        }
        top_strip_min = top_strip_min.min(top_strip);

        let descending_width = descending
            .iter()
            .enumerate()
            .map(|(index, part)| index as f64 * pitch + part.option.short_len)
            .fold(0.0_f64, f64::max);
        let ascending_width = ascending
            .iter()
            .enumerate()
            .map(|(index, part)| index as f64 * pitch + part.option.short_len)
            .fold(0.0_f64, f64::max);
        let descending_x = edge;
        let ascending_x = edge + descending_width + gap_mm;
        if ascending_x + ascending_width > stock_w - edge + EDGE_TOL_MM {
            return Ok(None);
        }

        // Place the descending chain: part i's top edge is at chain_top - i*pitch.
        let mut d_leg_right = f64::NEG_INFINITY;
        let mut d_foot_bottom = f64::INFINITY;
        for (index, part) in descending.iter().enumerate() {
            let bx = descending_x + index as f64 * pitch;
            let top = chain_top - index as f64 * pitch;
            let by = top - part.option.long_len;
            let origin_x = bx - part.option.local_bbox[0];
            let origin_y = by - part.option.local_bbox[1];
            d_leg_right = d_leg_right.max(bx + part.option.leg_thickness);
            d_foot_bottom = d_foot_bottom.min(top - part.option.foot_thickness);
            placements.push(RawPlacement {
                spec_index: part.spec_index,
                copy_index: part.copy_index,
                x: origin_x,
                y: origin_y,
                rotation_deg: part.option.rotation_deg,
                mirrored: part.option.mirrored,
                sheet,
            });
            mirrored_count += usize::from(part.option.mirrored);
        }

        // Place the ascending chain: part k's bottom edge is at edge + k*pitch.
        let mut u_leg_right = f64::NEG_INFINITY;
        let mut u_foot_top = f64::NEG_INFINITY;
        for (index, part) in ascending.iter().enumerate() {
            let bx = ascending_x + index as f64 * pitch;
            let by = edge + index as f64 * pitch;
            let origin_x = bx - part.option.local_bbox[0];
            let origin_y = by - part.option.local_bbox[1];
            u_leg_right = u_leg_right.max(bx + part.option.leg_thickness);
            u_foot_top = u_foot_top.max(by + part.option.foot_thickness);
            placements.push(RawPlacement {
                spec_index: part.spec_index,
                copy_index: part.copy_index,
                x: origin_x,
                y: origin_y,
                rotation_deg: part.option.rotation_deg,
                mirrored: part.option.mirrored,
                sheet,
            });
            mirrored_count += usize::from(part.option.mirrored);
        }

        // Two free rectangles below the chain tops:
        //  * the gap between the descending chain and the ascending chain,
        //    below the lowest descending foot;
        //  * the region right of the ascending chain, above its highest foot.
        let mut bins: Vec<Bin> = Vec::new();
        let gap = gap_mm + BOUNDARY_SAFETY_MM;
        let rd_left = d_leg_right + gap;
        let rd_right = ascending_x - gap;
        let rd_top = d_foot_bottom - gap;
        if rd_right - rd_left > 0.0 && rd_top - edge > 0.0 {
            bins.push(Bin {
                x: rd_left,
                y: edge,
                width: rd_right - rd_left,
                height: rd_top - edge,
            });
        }
        let ru_left = u_leg_right + gap;
        let ru_bottom = u_foot_top + gap;
        if stock_w - edge - ru_left > 0.0 && chain_top - ru_bottom > 0.0 {
            bins.push(Bin {
                x: ru_left,
                y: ru_bottom,
                width: stock_w - edge - ru_left,
                height: chain_top - ru_bottom,
            });
        }

        // Pack this sheet's small parts into the two gap rectangles.
        if !small_per_sheet[sheet].is_empty() {
            let Some(placed) = pack_small_parts(specs, &small_per_sheet[sheet], &bins, gap_mm)
            else {
                return Ok(None);
            };
            for small in placed {
                placements.push(RawPlacement {
                    spec_index: small.spec_index,
                    copy_index: small.copy_index,
                    x: small.x,
                    y: small.y,
                    rotation_deg: small.rotation_deg,
                    mirrored: false,
                    sheet,
                });
            }
        }

        sheet_details.push(serde_json::json!({
            "sheet": sheet + 1,
            "descending_chain": descending.len(),
            "ascending_chain": ascending.len(),
            "mirrored": descending.iter().chain(ascending.iter()).filter(|p| p.option.mirrored).count(),
            "top_strip_depth_mm": top_strip,
            "gap_bins": bins.iter().map(|bin| serde_json::json!({
                "x_mm": bin.x, "y_mm": bin.y, "width_mm": bin.width, "height_mm": bin.height
            })).collect::<Vec<_>>(),
        }));
    }

    let expected: usize = group.iter().map(|&index| specs[index].quantity).sum();
    if placements.len() != expected {
        return Ok(None);
    }

    let notes = vec![format!(
        "Staircase comb layout: {} L-profile part(s) arranged as two interlocked staircases per sheet ({} mirrored flat pattern(s)); clean top strip {:.0} × {:.0} mm on every sheet.",
        total_l,
        mirrored_count,
        stock_w,
        top_strip_min.max(0.0)
    )];
    let details = serde_json::json!({
        "engine": "Staircase comb",
        "algorithm": "staircase-comb-v1",
        "nestbolt_version": null,
        "validation_backend": "LaserNest exact validator (pipeline)",
        "sheets_budget": null,
        "sheets": sheets,
        "pieces": placements.len(),
        "mirrored_pieces": mirrored_count,
        "mirroring_allowed": config.allow_mirror,
        "l_profile_parts": total_l,
        "chain_pitch_mm": pitch,
        "max_chain_parts": max_chain,
        "top_strip_depth_mm": top_strip_min,
        "stock_mm": [stock_w, stock_h],
        "edge_clearance_mm": edge,
        "spacing_mm": gap_mm,
        "rotations_deg": config.rotation_angles(),
        "sheets_detail": sheet_details,
    });

    Ok(Some(EngineOutput {
        engine: ENGINE.to_string(),
        placements,
        sheet_count: sheets,
        nested_parts: 0,
        details,
        notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartGeometry, PartSpec};
    use geo::LineString;
    use std::path::PathBuf;

    fn rectangle_ring(x0: f64, y0: f64, x1: f64, y1: f64) -> LineString<f64> {
        LineString::new(vec![
            (x0, y0).into(),
            (x1, y0).into(),
            (x1, y1).into(),
            (x0, y1).into(),
            (x0, y0).into(),
        ])
    }

    /// Simple orthogonal L with a long vertical leg on the left and a foot at
    /// the top (a descending-role shape).
    fn synthetic_l_spec(index: usize, quantity: usize) -> PartSpec {
        let long = 220.0;
        let short = 60.0;
        let leg = 8.0;
        let foot = 8.0;
        let ring = LineString::new(vec![
            (0.0, 0.0).into(),
            (leg, 0.0).into(),
            (leg, long - foot).into(),
            (short, long - foot).into(),
            (short, long).into(),
            (0.0, long).into(),
            (0.0, 0.0).into(),
        ]);
        let poly = Polygon::new(ring, vec![]);
        PartSpec {
            source: PathBuf::from(format!("l-{index}.dxf")),
            item: format!("L{index}"),
            description: "synthetic L".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 1.0,
            quantity,
            geometry: PartGeometry {
                material: poly.clone(),
                silhouette: poly,
                net_area: long * leg + short * foot - leg * foot,
                width: short,
                height: long,
                primitives: Vec::new(),
                has_nested_islands: false,
            },
            source_sha256: String::new(),
            index,
            orientation_correction_deg: 0.0,
        }
    }

    #[test]
    fn detects_descending_and_ascending_roles_for_a_long_l() {
        let spec = synthetic_l_spec(0, 1);
        let profile = detect_profile(&spec).expect("synthetic L must be detected");
        let descending = profile.descending.expect("descending role");
        assert!(!descending.mirrored);
        assert_eq!(descending.rotation_deg, 0.0);
        assert!((descending.leg_thickness - 8.0).abs() < 0.01);
        assert!((descending.foot_thickness - 8.0).abs() < 0.01);
        assert!((descending.short_len - 60.0).abs() < 1e-6);
        assert!((descending.long_len - 220.0).abs() < 1e-6);
        let ascending = profile.ascending.expect("ascending role needs a mirror");
        assert!(ascending.mirrored);
    }

    #[test]
    fn rejects_plain_rectangles_and_short_non_l_parts() {
        let mut spec = synthetic_l_spec(0, 1);
        let rect = Polygon::new(rectangle_ring(0.0, 0.0, 60.0, 220.0), vec![]);
        spec.geometry.material = rect.clone();
        spec.geometry.silhouette = rect;
        assert!(detect_profile(&spec).is_none());

        let short = Polygon::new(
            LineString::new(vec![
                (0.0, 0.0).into(),
                (30.0, 0.0).into(),
                (30.0, 20.0).into(),
                (10.0, 20.0).into(),
                (10.0, 40.0).into(),
                (0.0, 40.0).into(),
                (0.0, 0.0).into(),
            ]),
            vec![],
        );
        spec.geometry.material = short.clone();
        spec.geometry.silhouette = short;
        assert!(detect_profile(&spec).is_none(), "aspect ratio must be long");
    }

    #[test]
    fn assigns_balanced_roles_mirroring_only_the_required_parts() {
        // Four descending-role parts and four ascending-role parts.
        let instances: Vec<LInstance> = (0..8)
            .map(|index| {
                let spec = synthetic_l_spec(index, 1);
                let profile = detect_profile(&spec).unwrap();
                LInstance {
                    spec_index: index,
                    copy_index: 0,
                    descending: profile.descending,
                    ascending: profile.ascending,
                }
            })
            .collect();
        let roles = assign_roles(&instances, 4).expect("balanced roles");
        assert_eq!(
            roles
                .iter()
                .filter(|role| **role == Role::Descending)
                .count(),
            4
        );
        assert_eq!(
            roles
                .iter()
                .filter(|role| **role == Role::Ascending)
                .count(),
            4
        );
        // Each synthetic part is a descending-role L unmirrored; its ascending
        // option is the mirrored copy.  To get 4 descending + 4 ascending, the
        // assignment must mirror exactly the four ascending parts.
        let mut unmirrored = 0usize;
        for (instance, role) in instances.iter().zip(roles.iter()) {
            let option = option_for(instance, *role).expect("assigned option");
            unmirrored += usize::from(!option.mirrored);
        }
        assert_eq!(
            unmirrored, 4,
            "only the four converted parts need mirroring"
        );
    }

    #[test]
    fn split_and_round_robin_keep_counts_balanced() {
        assert_eq!(split_even(10, 2), vec![5, 5]);
        assert_eq!(split_even(11, 3), vec![4, 4, 3]);
        let sheets = round_robin(&[1, 2, 3, 4], 2);
        assert_eq!(sheets, vec![vec![1, 3], vec![2, 4]]);
    }

    #[test]
    fn synthetic_l_group_produces_a_complete_comb_candidate() {
        // 8 identical L parts plus two small rectangular parts.  The small
        // rectangles only exercise the envelope gap packer; they are not
        // expected to be mirrored.
        let mut specs = Vec::new();
        specs.push(synthetic_l_spec(0, 4));
        specs.push(synthetic_l_spec(1, 4));
        let ring = rectangle_ring(0.0, 0.0, 20.0, 20.0);
        let poly = Polygon::new(ring, vec![]);
        specs.push(PartSpec {
            source: PathBuf::from("small.dxf"),
            item: "S1".into(),
            description: "small".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 1.0,
            quantity: 2,
            geometry: PartGeometry {
                material: poly.clone(),
                silhouette: poly.clone(),
                net_area: 400.0,
                width: 20.0,
                height: 20.0,
                primitives: Vec::new(),
                has_nested_islands: false,
            },
            source_sha256: String::new(),
            index: 2,
            orientation_correction_deg: 0.0,
        });
        let config = LayoutConfig {
            stock_width: 500.0,
            stock_length: 800.0,
            edge_clearance: 5.0,
            gap_multiplier: 1.0,
            allow_hole_nesting: false,
            allow_mirror: true,
            rotations: 4,
            effort: crate::model::Effort::Balanced,
        };
        let group = vec![0usize, 1, 2];
        let output = run_staircase_comb(&specs, &group, &config, 1.0)
            .expect("comb candidate")
            .expect("synthetic group should be eligible");
        assert_eq!(output.placements.len(), 10);
        assert_eq!(output.sheet_count, 1);
        assert_eq!(
            output.engine, ENGINE,
            "engine name must mark the layout as true-shape"
        );
        let validated = crate::validate::validate_output(&specs, &group, &output, &config, 1.0);
        assert!(
            validated.is_ok(),
            "comb output must pass exact validation: {validated:?}"
        );
    }

    #[test]
    fn groups_without_long_l_profiles_are_not_eligible() {
        let mut specs = Vec::new();
        for index in 0..3 {
            let ring = rectangle_ring(0.0, 0.0, 60.0, 220.0);
            let poly = Polygon::new(ring, vec![]);
            specs.push(PartSpec {
                source: PathBuf::from(format!("bar-{index}.dxf")),
                item: format!("B{index}"),
                description: "long rectangle".into(),
                material: "S235JR".into(),
                source_material: "S235JR".into(),
                thickness_mm: 1.0,
                quantity: 4,
                geometry: PartGeometry {
                    material: poly.clone(),
                    silhouette: poly,
                    net_area: 60.0 * 220.0,
                    width: 60.0,
                    height: 220.0,
                    primitives: Vec::new(),
                    has_nested_islands: false,
                },
                source_sha256: String::new(),
                index,
                orientation_correction_deg: 0.0,
            });
        }
        let config = LayoutConfig::default();
        let group = vec![0usize, 1, 2];
        let output =
            run_staircase_comb(&specs, &group, &config, 1.0).expect("non-L group must not error");
        assert!(
            output.is_none(),
            "the staircase candidate must decline groups without L profiles"
        );
    }
}
