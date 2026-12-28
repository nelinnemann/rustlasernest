//! End-to-end batch pipeline: load PDMFABEXPORT DXFs, nest each material group,
//! validate every placement exactly, and write the supplier output package.
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::Local;
use geo::{Area, Validation};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::dxf_io::{read_part_geometry, write_sheet_dxf};
use crate::envelope::run_envelope;
use crate::filenames::{canonical_material, parse_dxf_filename};
use crate::geometry::normalize_source_orientation;
use crate::model::{
    group_label, Effort, EngineOutput, GroupSummary, LaserNestError, LayoutConfig, LayoutMetrics,
    LayoutResult, PartSpec, RawPlacement, SheetPlan, StockBorderMode, ValidationMetrics,
};
use crate::nestbolt::run_nestbolt;
use crate::nesting::{anchor_lower_bound, run_true_shape, MAX_TRUE_SHAPE_SPECS};
use crate::quality::{
    group_note, remnant_lines as quality_remnant_lines, review as quality_review,
    summary_lines as quality_summary_lines,
};
use crate::render::{render_previews, PreviewPageInfo};
use crate::validate::{check_group_fit, validate_output};

pub const APP_NAME: &str = "LaserNest";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Progress message delivered to the desktop UI / CLI.
#[derive(Clone, Debug)]
pub struct ProgressUpdate {
    pub stage: String,
    pub message: String,
    pub completed: usize,
    pub total: usize,
    pub fraction: f32,
}

impl ProgressUpdate {
    fn ranged(
        stage: &str,
        message: impl Into<String>,
        completed: usize,
        total: usize,
        lo: f32,
        hi: f32,
    ) -> Self {
        let ratio = if total > 0 {
            (completed as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            stage: stage.to_string(),
            message: message.into(),
            completed,
            total,
            fraction: lo + (hi - lo) * ratio,
        }
    }

    fn at(stage: &str, message: impl Into<String>, fraction: f32) -> Self {
        Self {
            stage: stage.to_string(),
            message: message.into(),
            completed: 0,
            total: 0,
            fraction: fraction.clamp(0.0, 1.0),
        }
    }
}

/// Options for a complete CLI/GUI run.
#[derive(Clone, Debug)]
pub struct RunOptions {
    pub source_folder: PathBuf,
    /// Explicit output folder; when `None` a unique timestamped folder is
    /// created inside the source folder.
    pub output_folder: Option<PathBuf>,
    pub config: LayoutConfig,
    /// Stock-sheet outline written into every cut DXF (cut layer, reference layer or omitted).
    pub stock_border: StockBorderMode,
}

#[derive(Clone, Debug)]
pub struct OutputPaths {
    pub output_folder: PathBuf,
    pub dxf_dir: PathBuf,
    pub previews_dir: PathBuf,
    pub packing_report: PathBuf,
    pub sheet_summary: PathBuf,
    pub summary_txt: PathBuf,
    pub run_info_json: PathBuf,
    pub preview_pdf: PathBuf,
}

/// Complete result of a CLI/GUI run: validated layouts, written files, preview
/// pages and the audit data needed to display and re-open the output.
#[derive(Clone)]
pub struct RunOutcome {
    pub layout: LayoutResult,
    pub paths: OutputPaths,
    pub previews: Vec<PreviewPageInfo>,
    pub pages: Value,
    pub summary_text: String,
    pub group_details: Vec<Value>,
    pub warnings: Vec<String>,
    pub generated_at: String,
    pub elapsed_s: f64,
    pub stock_border: StockBorderMode,
}

/// Result of layout generation including audit details used by reports.
pub struct LayoutBuild {
    pub layout: LayoutResult,
    pub group_details: Vec<Value>,
    pub warnings: Vec<String>,
}

struct GroupMembers {
    material: String,
    thickness_mm: f64,
    specs: Vec<usize>,
}

fn is_dxf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("dxf"))
        .unwrap_or(false)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("<unnamed>")
        .to_string()
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Load and validate every top-level DXF in `folder`.
///
/// Fail-closed: any unreadable, wrongly named or non-millimetre DXF aborts the
/// batch so that a cutting order can never silently lose a part.
pub fn load_specs(folder: &Path) -> Result<Vec<PartSpec>, LaserNestError> {
    if !folder.exists() || !folder.is_dir() {
        return Err(LaserNestError::input(format!(
            "Source folder does not exist: {}",
            folder.display()
        )));
    }
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .map_err(|e| {
            LaserNestError::input(format!(
                "Cannot read source folder {}: {e}",
                folder.display()
            ))
        })?
        .filter_map(|entry| match entry {
            Ok(e) => Some(e.path()),
            Err(_) => None,
        })
        .filter(|p| p.is_file() && is_dxf(p))
        .collect();
    paths.sort_by_key(|p| file_name(p).to_lowercase());
    if paths.is_empty() {
        return Err(LaserNestError::input(format!(
            "No .dxf files found directly in {}",
            folder.display()
        )));
    }

    let mut specs: Vec<PartSpec> = Vec::with_capacity(paths.len());
    let mut errors: Vec<String> = Vec::new();
    for path in &paths {
        let name = file_name(path);
        let parsed = match parse_dxf_filename(path) {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let bytes = match fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("{name}: cannot read file: {e}"));
                continue;
            }
        };
        let digest = sha256_hex(&bytes);
        let mut geometry = match read_part_geometry(path) {
            Ok(g) => g,
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        if geometry.material.unsigned_area() <= 0.0 {
            errors.push(format!("{name}: material contour has zero area."));
            continue;
        }
        if !geometry.material.is_valid() || !geometry.silhouette.is_valid() {
            errors.push(format!(
                "{name}: extracted material contour is not a valid polygon; refusing to nest it."
            ));
            continue;
        }
        let orientation = match normalize_source_orientation(&mut geometry) {
            Ok(o) => o,
            Err(e) => {
                errors.push(format!("{name}: source orientation alignment failed: {e}"));
                continue;
            }
        };
        let source_material = parsed.material.trim().to_string();
        let material = canonical_material(&source_material);
        let index = specs.len();
        specs.push(PartSpec {
            source: path.clone(),
            item: parsed.item,
            description: parsed.description,
            material,
            source_material,
            thickness_mm: parsed.thickness_mm,
            quantity: parsed.quantity,
            geometry,
            source_sha256: digest,
            index,
            orientation_correction_deg: orientation.applied_deg,
        });
    }
    if !errors.is_empty() {
        let shown = errors
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  - ");
        let extra = if errors.len() > 20 {
            format!("\n  ... and {} more", errors.len() - 20)
        } else {
            String::new()
        };
        return Err(LaserNestError::input(format!(
            "{} of {} DXF file(s) could not be used; no layout was generated.\n  - {shown}{extra}",
            errors.len(),
            paths.len()
        )));
    }
    Ok(specs)
}

fn group_specs(specs: &[PartSpec]) -> Vec<GroupMembers> {
    let mut buckets: HashMap<(String, u64), Vec<usize>> = HashMap::new();
    for spec in specs {
        buckets
            .entry((spec.material.clone(), spec.thickness_mm.to_bits()))
            .or_default()
            .push(spec.index);
    }
    let mut groups: Vec<GroupMembers> = buckets
        .into_iter()
        .map(|((material, _bits), mut indices)| {
            indices.sort_unstable();
            GroupMembers {
                material,
                thickness_mm: specs[indices[0]].thickness_mm,
                specs: indices,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        a.thickness_mm
            .partial_cmp(&b.thickness_mm)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.material.to_lowercase().cmp(&b.material.to_lowercase()))
            .then_with(|| a.material.cmp(&b.material))
    });
    groups
}

/// Lower bound on sheet count from net material area alone.
pub fn net_lower_bound(specs: &[PartSpec], group: &[usize], config: &LayoutConfig) -> usize {
    let usable = config.usable_width() * config.usable_length();
    if usable <= 0.0 {
        return 1;
    }
    let net: f64 = group
        .iter()
        .map(|&i| specs[i].geometry.net_area * specs[i].quantity as f64)
        .sum();
    (net / usable).ceil().max(1.0) as usize
}

struct Candidate {
    output: crate::model::EngineOutput,
    sheets: Vec<SheetPlan>,
    metrics: ValidationMetrics,
}

struct GroupOutcome {
    sheets: Vec<SheetPlan>,
    summary: GroupSummary,
    detail: Value,
    metrics: ValidationMetrics,
}

fn process_group(
    specs: &[PartSpec],
    group: &[usize],
    config: &LayoutConfig,
    group_pos: usize,
    total_groups: usize,
) -> Result<GroupOutcome, LaserNestError> {
    let material = specs[group[0]].material.clone();
    let thickness = specs[group[0]].thickness_mm;
    let gap = config.gap_mm(thickness);
    let label = group_label(&material, thickness);
    let pieces: usize = group.iter().map(|&i| specs[i].quantity).sum();
    check_group_fit(specs, group, config)?;

    let started = Instant::now();
    let mut notes: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let island_files: Vec<String> = group
        .iter()
        .map(|&i| &specs[i])
        .filter(|s| s.geometry.has_nested_islands)
        .map(|s| file_name(&s.source))
        .collect();
    if !island_files.is_empty() {
        notes.push(format!(
            "{} DXF(s) contain nested cut islands (loose internal scrap); their cutouts were kept free of other parts.",
            island_files.len()
        ));
    }
    let mut alias_labels: Vec<String> = Vec::new();
    let mut alias_count = 0usize;
    for &spec_index in group {
        let spec = &specs[spec_index];
        if !spec.source_material.eq_ignore_ascii_case(&spec.material) {
            alias_count += 1;
            let pair = format!("'{}' -> '{}'", spec.source_material, spec.material);
            if !alias_labels.contains(&pair) {
                alias_labels.push(pair);
            }
        }
        if spec.orientation_correction_deg.abs() > 0.001 {
            notes.push(format!(
                "{}: source outline auto-aligned by {:+.2}° to its minimum-area bounding rectangle before nesting.",
                file_name(&spec.source),
                spec.orientation_correction_deg
            ));
        }
    }
    if !alias_labels.is_empty() {
        notes.push(format!(
            "{} DXF(s) carry a different material label in the filename ({}); grouped under the actual material.",
            alias_count,
            alias_labels.join(", ")
        ));
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut envelope_idx: Option<usize> = None;
    let mut true_idx: Option<usize> = None;
    let mut comb_idx: Option<usize> = None;

    // 1. Fast conservative envelope engine, always attempted first.
    match run_envelope(specs, group, config, gap) {
        Ok(output) => match validate_output(specs, group, &output, config, gap) {
            Ok((sheets, metrics)) => {
                envelope_idx = Some(candidates.len());
                candidates.push(Candidate {
                    output,
                    sheets,
                    metrics,
                });
            }
            Err(e) => errors.push(format!("Envelope validation failed: {e}")),
        },
        Err(e) => errors.push(format!("Envelope engine failed: {e}")),
    }

    // 2. Decide whether the true-shape search can help.
    let net_lb = net_lower_bound(specs, group, config);
    let mut true_attempted = false;
    let mut skip_note: Option<String> = None;
    let mut nestbolt_error: Option<String> = None;
    if config.effort != Effort::Quick {
        let envelope_sheets = envelope_idx.map(|ei| candidates[ei].sheets.len());
        let prenest_nested = envelope_idx
            .map(|ei| candidates[ei].output.nested_parts)
            .unwrap_or(0);
        let want_true = if let Some(env_sheets) = envelope_sheets {
            if env_sheets > 1 {
                let diff = env_sheets as i64 - net_lb as i64;
                match config.effort {
                    Effort::Quick => false,
                    Effort::Balanced => diff >= 2,
                    Effort::Thorough => diff > 0,
                }
            } else {
                false
            }
        } else {
            // The envelope engine failed; try true-shape so the group can still succeed.
            true
        };

        if want_true {
            true_attempted = true;

            // 2a. The general NestBolt search handles holes and part-in-hole
            // natively, so it is tried even when the envelope pre-nested parts.
            match run_nestbolt(specs, group, config, gap) {
                Ok(output) => match validate_output(specs, group, &output, config, gap) {
                    Ok((sheets, metrics)) => {
                        true_idx = Some(candidates.len());
                        candidates.push(Candidate {
                            output,
                            sheets,
                            metrics,
                        });
                    }
                    Err(e) => {
                        nestbolt_error = Some(format!("validation failed: {e}"));
                        errors.push(format!("NestBolt validation failed: {e}"));
                    }
                },
                Err(e) => {
                    nestbolt_error = Some(e.to_string());
                    errors.push(format!("NestBolt engine failed: {e}"));
                }
            }

            // 2b. The staircase-comb candidate explicitly builds interlocked L
            // staircases with mirrored flat parts and packs the remaining parts
            // in the gaps.  It is deterministic and validated like every other
            // candidate; it wins ties with the general true-shape search.
            match crate::staircase::run_staircase_comb(specs, group, config, gap) {
                Ok(Some(output)) => match validate_output(specs, group, &output, config, gap) {
                    Ok((sheets, metrics)) => {
                        comb_idx = Some(candidates.len());
                        candidates.push(Candidate {
                            output,
                            sheets,
                            metrics,
                        });
                    }
                    Err(e) => errors.push(format!("Staircase comb validation failed: {e}")),
                },
                Ok(None) => {}
                Err(e) => errors.push(format!("Staircase comb engine failed: {e}")),
            }

            // 2c. If neither NestBolt nor the staircase comb produced a layout,
            // retain the faster
            // u-nesting fallback under its existing guards.
            if true_idx.is_none() && comb_idx.is_none() {
                let mut run_nfp = group.len() <= MAX_TRUE_SHAPE_SPECS;
                if group.len() > MAX_TRUE_SHAPE_SPECS {
                    if envelope_sheets.unwrap_or(0) > 1 && prenest_nested == 0 {
                        skip_note = Some(format!(
                            "u-nesting fallback skipped for {} distinct outlines (fast envelope layout used).",
                            group.len()
                        ));
                    }
                    run_nfp = false;
                }
                if prenest_nested > 0 {
                    if envelope_sheets.unwrap_or(0) > 1 {
                        skip_note = Some(format!(
                            "{} part(s) nested in cutouts; u-nesting fallback skipped to keep hole nesting.",
                            prenest_nested
                        ));
                    }
                    run_nfp = false;
                }
                if run_nfp {
                    match run_true_shape(specs, group, config, gap) {
                        Ok(output) => match validate_output(specs, group, &output, config, gap) {
                            Ok((sheets, metrics)) => {
                                true_idx = Some(candidates.len());
                                candidates.push(Candidate {
                                    output,
                                    sheets,
                                    metrics,
                                });
                            }
                            Err(e) => errors.push(format!("True-shape validation failed: {e}")),
                        },
                        Err(e) => errors.push(format!("True-shape engine failed: {e}")),
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        let details = if errors.is_empty() {
            "no engine returned a layout".to_string()
        } else {
            errors.join("; ")
        };
        return Err(LaserNestError::engine(format!(
            "{label}: could not create a valid layout ({details})"
        )));
    }

    // Fewest sheets wins; on a tie prefer the true-shape layout.
    let priority = |engine: &str| {
        if engine.starts_with("true-shape") {
            0u8
        } else {
            1u8
        }
    };
    let chosen_idx = candidates
        .iter()
        .enumerate()
        .min_by_key(|(_, c)| (c.sheets.len(), priority(&c.output.engine)))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let chosen_idx = match comb_idx {
        Some(comb) if candidates[comb].sheets.len() <= candidates[chosen_idx].sheets.len() => comb,
        _ => chosen_idx,
    };
    if Some(chosen_idx) == comb_idx {
        true_idx = comb_idx;
    }
    let chosen = &candidates[chosen_idx];

    if true_attempted {
        if Some(chosen_idx) == true_idx {
            if let Some(ei) = envelope_idx {
                if candidates[ei].sheets.len() > chosen.sheets.len() {
                    let method = if chosen.output.engine.contains("NestBolt") {
                        "NestBolt true-shape search"
                    } else if chosen.output.engine.contains("staircase") {
                        "Staircase comb true-shape search"
                    } else {
                        "u-nesting true-shape search"
                    };
                    notes.push(format!(
                        "{method} improved on the envelope layout ({} -> {} sheet(s)).",
                        candidates[ei].sheets.len(),
                        chosen.sheets.len()
                    ));
                }
            }
        } else if let Some(ei) = envelope_idx {
            if let Some(ti) = true_idx {
                notes.push(format!(
                    "Fast envelope layout chosen ({} sheet(s)) over true-shape ({} sheet(s)).",
                    candidates[ei].sheets.len(),
                    candidates[ti].sheets.len()
                ));
            } else if nestbolt_error.is_some() {
                notes.push(
                    "NestBolt true-shape search could not place this group; envelope layout used."
                        .to_string(),
                );
            } else {
                notes.push("True-shape search failed; envelope layout used.".to_string());
            }
        }
    }
    if let Some(note) = skip_note {
        notes.push(note);
    }
    // Engine notes for the chosen candidate.
    for note in &chosen.output.notes {
        if !notes.contains(note) {
            notes.push(note.clone());
        }
    }
    let nested = chosen.metrics.nested_parts;
    if nested > 0 && !notes.iter().any(|n| n.contains("nested inside cutouts")) {
        notes.push(format!("{nested} part(s) nested inside cutouts."));
    }
    if let Some(note) = group_note(&chosen.sheets) {
        notes.push(note);
    }

    let sheet_count = chosen.sheets.len();
    let placed_pieces: usize = chosen.sheets.iter().map(|s| s.placements.len()).sum();
    let net_area: f64 = chosen.sheets.iter().map(|s| s.parts_area()).sum();
    let stock_area: f64 = chosen.sheets.iter().map(|s| s.sheet_area()).sum();
    let elapsed = started.elapsed().as_secs_f64();
    let summary = GroupSummary {
        material: material.clone(),
        thickness_mm: thickness,
        pieces: placed_pieces,
        sheets: sheet_count,
        net_area,
        stock_area,
        engine: chosen.output.engine.clone(),
        elapsed_s: elapsed,
        nested_parts: nested,
        notes: notes.join(" "),
    };

    let candidates_json: Vec<Value> = candidates
        .iter()
        .map(|c| {
            json!({
                "engine": c.output.engine,
                "sheets": c.sheets.len(),
                "nested_parts": c.metrics.nested_parts,
                "min_clearance_mm": c.metrics.min_clearance_mm,
                "min_edge_margin_mm": c.metrics.min_edge_margin_mm,
                "engine_details": c.output.details,
                "notes": c.output.notes,
            })
        })
        .collect();
    let detail = json!({
        "group": label,
        "material": material,
        "thickness_mm": thickness,
        "gap_mm": gap,
        "pieces": pieces,
        "pieces_placed": placed_pieces,
        "sheets": sheet_count,
        "engine": chosen.output.engine,
        "nested_parts": nested,
        "nested_island_files": island_files,
        "notes": notes,
        "errors": errors,
        "elapsed_s": elapsed,
        "net_lower_bound_sheets": net_lb,
        "envelope_lower_bound_sheets": anchor_lower_bound(specs, group, config),
        "true_shape_attempted": true_attempted,
        "min_clearance_mm": chosen.metrics.min_clearance_mm,
        "min_edge_margin_mm": chosen.metrics.min_edge_margin_mm,
        "chosen_candidate": chosen_idx,
        "candidates": candidates_json,
        "group_position": group_pos,
        "total_groups": total_groups,
    });

    Ok(GroupOutcome {
        sheets: chosen.sheets.clone(),
        summary,
        detail,
        metrics: chosen.metrics.clone(),
    })
}

/// Generate validated sheet plans for every material/thickness group.
pub fn build_layouts(
    folder: &Path,
    config: &LayoutConfig,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<LayoutBuild, LaserNestError> {
    config.validate()?;
    let started = Instant::now();
    progress(ProgressUpdate::ranged(
        "loading",
        format!("Loading DXF files from {} ...", folder.display()),
        0,
        0,
        0.0,
        0.02,
    ));
    let specs = load_specs(folder)?;
    let groups = group_specs(&specs);
    let total_groups = groups.len();
    let total_pieces: usize = specs.iter().map(|s| s.quantity).sum();
    progress(ProgressUpdate::ranged(
        "nesting",
        format!(
            "Loaded {} DXF file(s), {} piece(s) in {} material/thickness group(s).",
            specs.len(),
            total_pieces,
            total_groups
        ),
        0,
        total_groups,
        0.02,
        0.72,
    ));

    let mut all_sheets: Vec<SheetPlan> = Vec::new();
    let mut all_summaries: Vec<GroupSummary> = Vec::new();
    let mut group_details: Vec<Value> = Vec::new();
    let mut min_clearance: Option<f64> = None;
    let mut min_edge: Option<f64> = None;
    let mut nested_total = 0usize;

    for (gi, group) in groups.iter().enumerate() {
        let label = group_label(&group.material, group.thickness_mm);
        let pieces: usize = group.specs.iter().map(|&i| specs[i].quantity).sum();
        progress(ProgressUpdate::ranged(
            "nesting",
            format!(
                "Nesting {} mm {} — {} DXF(s), {} piece(s) (group {}/{})...",
                group.thickness_mm,
                group.material,
                group.specs.len(),
                pieces,
                gi + 1,
                total_groups
            ),
            gi,
            total_groups,
            0.02,
            0.72,
        ));
        let outcome = process_group(&specs, &group.specs, config, gi, total_groups)
            .map_err(|e| LaserNestError::engine(format!("{label}: {e}")))?;
        let summary = outcome.summary;
        if let Some(v) = outcome.metrics.min_clearance_mm {
            min_clearance = Some(min_clearance.map_or(v, |m| m.min(v)));
        }
        if let Some(v) = outcome.metrics.min_edge_margin_mm {
            min_edge = Some(min_edge.map_or(v, |m| m.min(v)));
        }
        nested_total += summary.nested_parts;
        all_sheets.extend(outcome.sheets);
        group_details.push(outcome.detail);
        all_summaries.push(summary);
        progress(ProgressUpdate::ranged(
            "nesting",
            format!(
                "Finished {} mm {} — {} sheet(s), {} piece(s), {} nested, engine {}",
                group.thickness_mm,
                group.material,
                all_summaries[gi].sheets,
                all_summaries[gi].pieces,
                all_summaries[gi].nested_parts,
                all_summaries[gi].engine
            ),
            gi + 1,
            total_groups,
            0.02,
            0.72,
        ));
    }

    let nested_island_files: Vec<String> = specs
        .iter()
        .filter(|s| s.geometry.has_nested_islands)
        .map(|s| file_name(&s.source))
        .collect();
    let mut warnings: Vec<String> = Vec::new();
    if !nested_island_files.is_empty() {
        warnings.push(format!(
            "{} source DXF(s) contain contours nested inside a cutout (loose cut islands/scrap). Their cutouts were kept free of other parts; review: {}",
            nested_island_files.len(),
            nested_island_files.join(", ")
        ));
    }
    let elapsed_s = started.elapsed().as_secs_f64();
    let layout = LayoutResult {
        config: config.clone(),
        source_folder: folder.to_path_buf(),
        output_folder: folder.to_path_buf(),
        specs,
        sheets: all_sheets,
        groups: all_summaries,
        metrics: LayoutMetrics {
            min_clearance_mm: min_clearance,
            min_edge_margin_mm: min_edge,
            nested_parts: nested_total,
            nested_island_files,
        },
        elapsed_s,
    };
    Ok(LayoutBuild {
        layout,
        group_details,
        warnings,
    })
}

/// Convenience wrapper returning only the layout.
pub fn generate_layouts(
    folder: &Path,
    config: &LayoutConfig,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<LayoutResult, LaserNestError> {
    Ok(build_layouts(folder, config, progress)?.layout)
}

/// Check the output directory choice before spending time on nesting.  Does not
/// create anything.
pub fn precheck_output_folder(options: &RunOptions) -> Result<(), LaserNestError> {
    let source = &options.source_folder;
    if !source.is_dir() {
        return Err(LaserNestError::input(format!(
            "Source folder does not exist: {}",
            source.display()
        )));
    }
    if let Some(dir) = &options.output_folder {
        if same_path(dir, source) {
            return Err(LaserNestError::input(
                "The output folder must be different from the DXF source folder.",
            ));
        }
        if dir.exists() {
            if !dir.is_dir() {
                return Err(LaserNestError::output(format!(
                    "Output path exists and is not a directory: {}",
                    dir.display()
                )));
            }
            let non_empty = fs::read_dir(dir)
                .map_err(|e| {
                    LaserNestError::output(format!("Cannot inspect {}: {e}", dir.display()))
                })?
                .next()
                .is_some();
            if non_empty {
                return Err(LaserNestError::output(format!(
                    "Output folder is not empty: {}. Existing results are never overwritten; choose a new folder or leave it empty.",
                    dir.display()
                )));
            }
        }
    }
    Ok(())
}

/// Validate the output directory choice and create it.
pub fn resolve_output_folder(options: &RunOptions) -> Result<PathBuf, LaserNestError> {
    precheck_output_folder(options)?;
    let source = &options.source_folder;
    match &options.output_folder {
        Some(dir) => {
            if !dir.exists() {
                fs::create_dir_all(dir).map_err(|e| {
                    LaserNestError::output(format!(
                        "Cannot create output folder {}: {e}",
                        dir.display()
                    ))
                })?;
            }
            Ok(dir.clone())
        }
        None => {
            let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
            let mut candidate = source.join(format!("LaserNest_Output_{stamp}"));
            let mut suffix = 2;
            while candidate.exists() {
                candidate = source.join(format!("LaserNest_Output_{stamp}_{suffix}"));
                suffix += 1;
            }
            fs::create_dir_all(&candidate).map_err(|e| {
                LaserNestError::output(format!(
                    "Cannot create output folder {}: {e}",
                    candidate.display()
                ))
            })?;
            Ok(candidate)
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

pub fn output_paths(output_folder: &Path) -> OutputPaths {
    OutputPaths {
        output_folder: output_folder.to_path_buf(),
        dxf_dir: output_folder.join("dxf"),
        previews_dir: output_folder.join("previews"),
        packing_report: output_folder.join("packing_report.csv"),
        sheet_summary: output_folder.join("sheet_summary.csv"),
        summary_txt: output_folder.join("summary.txt"),
        run_info_json: output_folder.join("run_info.json"),
        preview_pdf: output_folder.join("LaserNest_Preview.pdf"),
    }
}

fn fmt_num(value: f64, digits: usize) -> String {
    let s = format!("{value:.digits$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() || trimmed == "-0" {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        s
    }
}

/// Write every supplier cut DXF and verify it by reading it back.
pub fn write_cut_dxfs(
    layout: &LayoutResult,
    paths: &OutputPaths,
    progress: &mut dyn FnMut(ProgressUpdate),
    stock_border: StockBorderMode,
) -> Result<Vec<PathBuf>, LaserNestError> {
    fs::create_dir_all(&paths.dxf_dir).map_err(|e| {
        LaserNestError::output(format!("Cannot create {}: {e}", paths.dxf_dir.display()))
    })?;
    let total = layout.sheets.len();
    let mut files = Vec::with_capacity(total);
    for (i, sheet) in layout.sheets.iter().enumerate() {
        let path = paths.dxf_dir.join(sheet.filename());
        write_sheet_dxf(sheet, &layout.specs, &path, stock_border)?;
        files.push(path);
        progress(ProgressUpdate::ranged(
            "writing",
            format!(
                "Writing cut DXF {}/{} — {}",
                i + 1,
                total,
                file_name(&files[i])
            ),
            i + 1,
            total,
            0.72,
            0.86,
        ));
    }
    Ok(files)
}

fn write_csv_with_bom<F>(path: &Path, write_rows: F) -> Result<(), LaserNestError>
where
    F: FnOnce(&mut csv::Writer<&mut fs::File>) -> Result<(), LaserNestError>,
{
    let mut file = fs::File::create(path)
        .map_err(|e| LaserNestError::output(format!("Cannot create {}: {e}", path.display())))?;
    file.write_all(&[0xEF, 0xBB, 0xBF])
        .map_err(|e| LaserNestError::output(format!("Cannot write {}: {e}", path.display())))?;
    let mut writer = csv::WriterBuilder::new().from_writer(&mut file);
    write_rows(&mut writer)?;
    writer
        .flush()
        .map_err(|e| LaserNestError::output(format!("Cannot flush {}: {e}", path.display())))?;
    Ok(())
}

/// Packing report: one row per placed piece with coordinates and source file.
pub fn write_packing_report(layout: &LayoutResult, path: &Path) -> Result<(), LaserNestError> {
    write_csv_with_bom(path, |writer| {
        writer
            .write_record([
                "Group",
                "Material",
                "Thickness_mm",
                "Sheet",
                "Sheet_Count",
                "Part_No",
                "Item",
                "Description",
                "Source_File",
                "Source_Copy",
                "Quantity_in_Source",
                "X_mm",
                "Y_mm",
                "Rotation_deg",
                "Mirrored",
                "Width_mm",
                "Height_mm",
                "Net_Area_mm2",
                "In_Hole",
                "Engine",
                "DXF_File",
                "Preview_File",
                "Has_Nested_Islands",
                "Origin_X_mm",
                "Origin_Y_mm",
                "Orientation_Correction_deg",
                "Source_Material",
            ])
            .map_err(|e| LaserNestError::output(format!("CSV write failed: {e}")))?;
        for sheet in &layout.sheets {
            let stem = Path::new(&sheet.filename())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            for p in &sheet.placements {
                let spec = &layout.specs[p.spec_index];
                let x0 = p.bbox[0];
                let y0 = p.bbox[1];
                let x1 = p.bbox[2];
                let y1 = p.bbox[3];
                let source_file = file_name(&spec.source);
                writer
                    .write_record([
                        sheet.group_label().as_str(),
                        sheet.material.as_str(),
                        fmt_num(sheet.thickness_mm, 3).as_str(),
                        &sheet.sheet_index.to_string(),
                        &sheet.sheet_count.to_string(),
                        &p.part_no.to_string(),
                        spec.item.as_str(),
                        spec.description.as_str(),
                        source_file.as_str(),
                        &p.copy_index.to_string(),
                        &spec.quantity.to_string(),
                        fmt_num(x0, 3).as_str(),
                        fmt_num(y0, 3).as_str(),
                        fmt_num(p.rotation_deg, 3).as_str(),
                        if p.mirrored { "yes" } else { "no" },
                        fmt_num(x1 - x0, 3).as_str(),
                        fmt_num(y1 - y0, 3).as_str(),
                        fmt_num(spec.geometry.net_area, 2).as_str(),
                        if p.inside_hole { "yes" } else { "no" },
                        sheet.engine.as_str(),
                        format!("dxf/{}", sheet.filename()).as_str(),
                        format!("previews/{stem}.png").as_str(),
                        if spec.geometry.has_nested_islands {
                            "yes"
                        } else {
                            "no"
                        },
                        fmt_num(p.x, 3).as_str(),
                        fmt_num(p.y, 3).as_str(),
                        fmt_num(spec.orientation_correction_deg, 3).as_str(),
                        spec.source_material.as_str(),
                    ])
                    .map_err(|e| LaserNestError::output(format!("CSV write failed: {e}")))?;
            }
        }
        Ok(())
    })
}

/// Sheet summary: one row per stock sheet with utilisation and linked files.
pub fn write_sheet_summary(layout: &LayoutResult, path: &Path) -> Result<(), LaserNestError> {
    let review = quality_review(layout);
    let flags: HashMap<(String, usize), String> = review
        .flags
        .iter()
        .map(|f| ((f.group.clone(), f.sheet), f.severity.clone()))
        .collect();
    let remnants: HashMap<(String, usize), &crate::quality::QualityRemnant> = review
        .remnants
        .iter()
        .map(|r| ((r.group.clone(), r.sheet), r))
        .collect();
    let group_average: HashMap<String, f64> = layout
        .groups
        .iter()
        .map(|g| {
            let pct = if g.stock_area > 0.0 {
                g.net_area / g.stock_area * 100.0
            } else {
                0.0
            };
            (group_label(&g.material, g.thickness_mm), pct)
        })
        .collect();
    write_csv_with_bom(path, |writer| {
        writer
            .write_record([
                "Group",
                "Material",
                "Thickness_mm",
                "Sheet",
                "Sheet_Count",
                "Pieces",
                "Net_Area_m2",
                "Stock_Area_m2",
                "Scrap_Area_m2",
                "Utilisation_pct",
                "Group_Avg_Utilisation_pct",
                "Quality_Flag",
                "Reusable_Remnant_Edge",
                "Reusable_Remnant_Edge_Length_mm",
                "Reusable_Remnant_Depth_mm",
                "Reusable_Remnant_Area_m2",
                "Nested_In_Cutouts",
                "Engine",
                "DXF_File",
                "Preview_File",
            ])
            .map_err(|e| LaserNestError::output(format!("CSV write failed: {e}")))?;
        for sheet in &layout.sheets {
            let group = sheet.group_label();
            let stem = Path::new(&sheet.filename())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let nested = sheet.placements.iter().filter(|p| p.inside_hole).count();
            let flag = flags
                .get(&(group.clone(), sheet.sheet_index))
                .map(String::as_str)
                .unwrap_or("");
            let average = group_average.get(&group).copied().unwrap_or(0.0);
            let rem = remnants.get(&(group.clone(), sheet.sheet_index));
            let rem_edge = rem.map(|r| r.edge.as_str()).unwrap_or("");
            let rem_length = rem
                .map(|r| fmt_num(r.edge_length_mm, 1))
                .unwrap_or_default();
            let rem_depth = rem.map(|r| fmt_num(r.depth_mm, 1)).unwrap_or_default();
            let rem_area = rem.map(|r| format!("{:.4}", r.area_m2)).unwrap_or_default();
            writer
                .write_record([
                    group.as_str(),
                    sheet.material.as_str(),
                    fmt_num(sheet.thickness_mm, 3).as_str(),
                    &sheet.sheet_index.to_string(),
                    &sheet.sheet_count.to_string(),
                    &sheet.placements.len().to_string(),
                    format!("{:.4}", sheet.parts_area() / 1_000_000.0).as_str(),
                    format!("{:.4}", sheet.sheet_area() / 1_000_000.0).as_str(),
                    format!(
                        "{:.4}",
                        (sheet.sheet_area() - sheet.parts_area()) / 1_000_000.0
                    )
                    .as_str(),
                    format!("{:.2}", sheet.utilization() * 100.0).as_str(),
                    format!("{average:.2}").as_str(),
                    flag,
                    rem_edge,
                    rem_length.as_str(),
                    rem_depth.as_str(),
                    rem_area.as_str(),
                    &nested.to_string(),
                    sheet.engine.as_str(),
                    format!("dxf/{}", sheet.filename()).as_str(),
                    format!("previews/{stem}.png").as_str(),
                ])
                .map_err(|e| LaserNestError::output(format!("CSV write failed: {e}")))?;
        }
        Ok(())
    })
}

fn method_label(engine: &str) -> String {
    if let Some(base) = engine.strip_suffix(" + manual touch-up") {
        return format!("{} + manual touch-up", method_label(base));
    }
    match engine {
        "envelope" => "envelope".to_string(),
        "envelope+holes" => "envelope + hole nesting".to_string(),
        "true-shape (NFP)" => "true-shape (u-nesting NFP)".to_string(),
        "true-shape (BLF)" => "true-shape (u-nesting BLF)".to_string(),
        "true-shape (NestBolt)" => "true-shape (NestBolt)".to_string(),
        other => other.to_string(),
    }
}

/// Human-readable summary text.
pub fn summary_text(
    layout: &LayoutResult,
    generated_at: &str,
    stock_border: StockBorderMode,
) -> String {
    let cfg = &layout.config;
    let mut lines: Vec<String> = Vec::new();
    let mut add = |line: String| lines.push(line);
    add(format!("{APP_NAME} {APP_VERSION} — nesting summary"));
    add(format!("Generated: {generated_at}"));
    add(format!("Source folder: {}", layout.source_folder.display()));
    add(String::new());
    let island_files = &layout.metrics.nested_island_files;
    if !island_files.is_empty() {
        add("ATTENTION — SOURCE FILES WITH NESTED CUT ISLANDS".to_string());
        add(
            "  Some DXFs contain contours inside a cutout (concentric circles, for example)."
                .to_string(),
        );
        add(
            "  Those inner contours are cut as loose islands/rings and treated as scrap; they are"
                .to_string(),
        );
        add(
            "  not counted as requested parts.  Their host cutouts were kept free of other parts."
                .to_string(),
        );
        for name in island_files {
            add(format!("    - {name}"));
        }
        add("  Check with the designer/supplier that both the outer and inner contours should be cut.".to_string());
        add(String::new());
    }
    add("SETTINGS".to_string());
    add(format!(
        "  Stock size:              {} x {} mm",
        fmt_num(cfg.stock_width, 3),
        fmt_num(cfg.stock_length, 3)
    ));
    add(format!(
        "  DXF stock outline:       {}",
        stock_border.description(cfg.stock_width, cfg.stock_length)
    ));
    add(format!(
        "  Edge clearance:          {} mm",
        fmt_num(cfg.edge_clearance, 3)
    ));
    add(format!(
        "  Part spacing:            {} x material thickness",
        fmt_num(cfg.gap_multiplier, 3)
    ));
    add(format!(
        "  Allowed rotations:       {} angles ({}° steps)",
        cfg.rotations,
        fmt_num(360.0 / cfg.rotations as f64, 3)
    ));
    add(format!(
        "  Hole nesting:            {}",
        if cfg.allow_hole_nesting { "on" } else { "off" }
    ));
    add(format!(
        "  Mirror flat patterns:    {}",
        if cfg.allow_mirror { "allowed" } else { "off" }
    ));
    add(format!("  Search effort:           {}", cfg.effort.label()));
    add(
        "  Skewed outline alignment: on (minimum-area rectangle; applied angle per part)"
            .to_string(),
    );
    let mut material_aliases: Vec<String> = Vec::new();
    let mut material_alias_count = 0usize;
    for s in &layout.specs {
        if !s.source_material.eq_ignore_ascii_case(&s.material) {
            material_alias_count += 1;
            let pair = format!("{} -> {}", s.source_material, s.material);
            if !material_aliases.contains(&pair) {
                material_aliases.push(pair);
            }
        }
    }
    if !material_aliases.is_empty() {
        add(format!(
            "  Material label corrections: {} DXF(s): {}",
            material_alias_count,
            material_aliases.join(", ")
        ));
    }
    add("  Engines:                 envelope packer + NestBolt fixed-sheet true-shape + staircase comb for repeated L profiles + u-nesting fallback + exact hole pre-nesting".to_string());
    add(String::new());
    add("TOTALS".to_string());
    add(format!(
        "  Material/thickness groups: {}",
        layout.groups.len()
    ));
    add(format!(
        "  Stock sheets:              {}",
        layout.total_sheets()
    ));
    add(format!(
        "  Pieces placed:             {}",
        layout.total_pieces()
    ));
    let mirrored_pieces = layout
        .sheets
        .iter()
        .flat_map(|sheet| sheet.placements.iter())
        .filter(|placement| placement.mirrored)
        .count();
    add(format!("  Mirrored pieces:           {mirrored_pieces}"));
    add(format!(
        "  Net part area:             {:.2} m²",
        layout.net_area() / 1_000_000.0
    ));
    add(format!(
        "  Stock area:                {:.2} m²",
        layout.stock_area() / 1_000_000.0
    ));
    add(format!(
        "  Scrap area:                {:.2} m²",
        layout.scrap_area() / 1_000_000.0
    ));
    add(format!(
        "  Net material utilisation:  {:.2} %",
        layout.utilization() * 100.0
    ));
    if let Some(v) = layout.metrics.min_clearance_mm {
        add(format!("  Measured minimum part gap: {v:.3} mm"));
    }
    if let Some(v) = layout.metrics.min_edge_margin_mm {
        add(format!(
            "  Minimum part-to-stock-edge distance: {v:.3} mm (required {:.3} mm)",
            cfg.edge_clearance
        ));
    }
    add(format!(
        "  Parts nested in cutouts:   {}",
        layout.metrics.nested_parts
    ));
    let manual_groups = layout
        .groups
        .iter()
        .filter(|group| group.engine.ends_with(" + manual touch-up"))
        .count();
    if manual_groups > 0 {
        add(format!(
            "  Manual touch-up groups:    {manual_groups} (re-validated exactly after editing)"
        ));
    }
    add(String::new());
    add("GROUPS".to_string());
    let header = format!(
        "  {:<24} {:>6} {:>6} {:>8} {:>8} {:>8} {:>7}  Method",
        "Group", "Sheets", "Pieces", "Net m²", "Stock m²", "Scrap m²", "Util"
    );
    add(header.clone());
    add(format!("  {}", "-".repeat(header.len().saturating_sub(2))));
    for g in &layout.groups {
        let name = format!("{} {} mm", g.material, fmt_num(g.thickness_mm, 3));
        let scrap = g.stock_area - g.net_area;
        add(format!(
            "  {:<24} {:>6} {:>6} {:>8.2} {:>8.2} {:>8.2} {:>6.1}%  {}",
            name,
            g.sheets,
            g.pieces,
            g.net_area / 1_000_000.0,
            g.stock_area / 1_000_000.0,
            scrap / 1_000_000.0,
            if g.stock_area > 0.0 {
                g.net_area / g.stock_area * 100.0
            } else {
                0.0
            },
            method_label(&g.engine)
        ));
        if !g.notes.is_empty() {
            add(format!("      note: {}", g.notes));
        }
    }
    add(String::new());
    add("QUALITY REVIEW".to_string());
    for line in quality_summary_lines(&quality_review(layout)) {
        add(line);
    }
    add(String::new());
    add("REUSABLE END OFFCUTS".to_string());
    for line in quality_remnant_lines(&quality_review(layout)) {
        add(line);
    }
    add(String::new());
    add("VALIDATION".to_string());
    add(format!(
        "  PASSED — every piece count was checked, every placed material contour was verified against"
    ));
    add(format!(
        "  the {} mm edge boundary, and all pairwise clearances were measured on exact contours.",
        fmt_num(cfg.edge_clearance, 3)
    ));
    add(
        "  True-shape candidates also passed their engine's independent layout verifier"
            .to_string(),
    );
    add("  (NestBolt's validator or u-nesting's check_layout).".to_string());
    add("  See packing_report.csv and run_info.json for per-piece coordinates and full run details.".to_string());
    add(String::new());
    add("FILES".to_string());
    add(
        "  LaserNest_Preview.pdf         All preview pages (summary first, then every sheet)"
            .to_string(),
    );
    add("  previews/                     Per-page PNGs for inspection".to_string());
    add(match stock_border {
        StockBorderMode::None => {
            "  dxf/                          Cut DXFs, one per stock sheet (no stock outline)"
                .to_string()
        }
        _ => {
            "  dxf/                          Cut DXFs, one per stock sheet, with the stock outline"
                .to_string()
        }
    });
    add(
        "  packing_report.csv            One row per placed piece with coordinates and source file"
            .to_string(),
    );
    add(
        "  sheet_summary.csv             One row per sheet with utilisation and linked files"
            .to_string(),
    );
    add("  run_info.json                 Settings, validation metrics, engine details, input hashes".to_string());
    add(String::new());
    add("IMPORTANT".to_string());
    match stock_border {
        StockBorderMode::None => {
            add("  Each cut DXF contains the part contours on layer 0.  No stock outline is written."
                .to_string());
        }
        mode => {
            add(
                "  Each cut DXF contains every part contour on layer 0, plus the stock outline:"
                    .to_string(),
            );
            add(format!(
                "  {}.",
                mode.description(cfg.stock_width, cfg.stock_length)
            ));
        }
    }
    add(
        "  Part numbers, bend annotations and overall dimensions are not included in the cut DXF files."
            .to_string(),
    );
    add("  Use the preview/PDF (or the original PDMFABEXPORT PDFs) for visual inspection and bending".to_string());
    add("  information.  Source DXF files are never modified.".to_string());
    add("  Part spacing is measured between exact part contours.  Parts in large cutouts are cut as".to_string());
    add(
        "  islands inside the host plate; their cutout contour is part of the host geometry."
            .to_string(),
    );
    lines.join("\n") + "\n"
}

/// Full audit record as JSON.
pub fn run_info_json(
    layout: &LayoutResult,
    build: &LayoutBuild,
    generated_at: &str,
    pages: &Value,
    stock_border: StockBorderMode,
) -> Value {
    let cfg = &layout.config;
    let manual_touchup: Vec<Value> = build
        .group_details
        .iter()
        .filter_map(|detail| detail.get("manual_touchup").and_then(Value::as_array))
        .flatten()
        .cloned()
        .collect();
    let mirrored_pieces = layout
        .sheets
        .iter()
        .flat_map(|sheet| sheet.placements.iter())
        .filter(|placement| placement.mirrored)
        .count();
    json!({
        "application": APP_NAME,
        "version": APP_VERSION,
        "generated_at": generated_at,
        "source_folder": layout.source_folder.display().to_string(),
        "output_folder": layout.output_folder.display().to_string(),
        "settings": {
            "stock_width_mm": cfg.stock_width,
            "stock_length_mm": cfg.stock_length,
            "edge_clearance_mm": cfg.edge_clearance,
            "part_gap_multiplier": cfg.gap_multiplier,
            "allow_hole_nesting": cfg.allow_hole_nesting,
            "allow_mirror": cfg.allow_mirror,
            "rotations": cfg.rotations,
            "effort": cfg.effort.as_str(),
            "auto_align_skewed_outlines": true,
            "material_label_corrections": { "Steel": "S235JR" },
            "engine_mode": "auto: envelope + hole pre-nesting, NestBolt fixed-sheet true-shape where it can reduce sheets, staircase comb for repeated L profiles, u-nesting fallback",
        },
        "totals": {
            "groups": layout.groups.len(),
            "sheets": layout.total_sheets(),
            "pieces": layout.total_pieces(),
            "mirrored_pieces": mirrored_pieces,
            "net_area_mm2": layout.net_area(),
            "stock_area_mm2": layout.stock_area(),
            "scrap_area_mm2": layout.scrap_area(),
            "utilisation_pct": layout.utilization() * 100.0,
            "elapsed_s": layout.elapsed_s,
        },
        "validation": {
            "framework": "LaserNest exact material-contour validation (geo 0.34) + NestBolt validator and u-nesting check_layout for true-shape candidates",
            "all_checks_passed": true,
            "min_clearance_mm": layout.metrics.min_clearance_mm,
            "min_edge_margin_mm": layout.metrics.min_edge_margin_mm,
            "edge_clearance_required_mm": cfg.edge_clearance,
            "gap_multiplier": cfg.gap_multiplier,
            "nested_parts": layout.metrics.nested_parts,
            "nested_island_files": layout.metrics.nested_island_files,
            "warnings": build.warnings,
        },
        "export": {
            "dxf_files": layout.total_sheets(),
            "dxf_folder": "dxf",
            "stock_border": stock_border.as_str(),
            "stock_border_layer": stock_border.layer(),
            "stock_border_size_mm": [cfg.stock_width, cfg.stock_length],
            "stock_border_description": stock_border.description(cfg.stock_width, cfg.stock_length),
            "pdf_graphics": "vector (SVG converted with svg2pdf; embedded Fira Sans subsets, selectable text, no raster images)",
        },
        "manual_touchup": manual_touchup,
        "quality_review": quality_review(layout),
        "groups": build.group_details,
        "source_files": layout.specs.iter().map(|s| json!({
            "file": file_name(&s.source),
            "sha256": s.source_sha256,
            "item": s.item,
            "description": s.description,
            "material": s.material,
            "source_material": s.source_material,
            "thickness_mm": s.thickness_mm,
            "quantity": s.quantity,
            "width_mm": s.geometry.width,
            "height_mm": s.geometry.height,
            "net_area_mm2": s.geometry.net_area,
            "envelope_area_mm2": s.geometry.envelope_area(),
            "cut_primitives": s.geometry.primitives.len(),
            "has_nested_islands": s.geometry.has_nested_islands,
            "orientation_correction_deg": s.orientation_correction_deg,
        })).collect::<Vec<_>>(),
        "pages": pages,
    })
}

/// Write the human-readable summary and the audit JSON.
pub fn write_text_reports(
    layout: &LayoutResult,
    build: &LayoutBuild,
    paths: &OutputPaths,
    generated_at: &str,
    pages: &Value,
    stock_border: StockBorderMode,
) -> Result<String, LaserNestError> {
    let text = summary_text(layout, generated_at, stock_border);
    fs::write(&paths.summary_txt, &text).map_err(|e| {
        LaserNestError::output(format!("Cannot write {}: {e}", paths.summary_txt.display()))
    })?;
    let info = run_info_json(layout, build, generated_at, pages, stock_border);
    let info_text = serde_json::to_string_pretty(&info)
        .map_err(|e| LaserNestError::output(format!("Cannot serialize run info: {e}")))?;
    fs::write(&paths.run_info_json, info_text).map_err(|e| {
        LaserNestError::output(format!(
            "Cannot write {}: {e}",
            paths.run_info_json.display()
        ))
    })?;
    Ok(text)
}

/// Run the complete pipeline: load DXFs, nest, validate, write cut DXFs,
/// render previews and PDF, write reports, and return everything the desktop
/// UI needs to inspect the result.
///
/// The output folder is only created after every group has nested and passed
/// exact validation.  Existing non-empty output folders are never overwritten.
pub fn run_layout(
    options: &RunOptions,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<RunOutcome, LaserNestError> {
    let started = Instant::now();
    options.config.validate()?;
    precheck_output_folder(options)?;

    let mut build = build_layouts(&options.source_folder, &options.config, progress)?;
    let output_folder = resolve_output_folder(options)?;
    build.layout.output_folder = output_folder.clone();
    let paths = output_paths(&output_folder);

    let sheet_count = build.layout.sheets.len();
    write_cut_dxfs(&build.layout, &paths, progress, options.stock_border)?;

    progress(ProgressUpdate::at(
        "rendering",
        format!("Rendering {sheet_count} sheet preview(s), summary page and PDF ..."),
        0.87,
    ));
    fs::create_dir_all(&paths.previews_dir).map_err(|e| {
        LaserNestError::output(format!(
            "Cannot create preview folder {}: {e}",
            paths.previews_dir.display()
        ))
    })?;
    let previews = render_previews(
        &build.layout,
        &paths.previews_dir,
        &paths.preview_pdf,
        options.stock_border,
    )?;
    let index_path = paths.previews_dir.join("index.json");
    let index_text = fs::read_to_string(&index_path).map_err(|e| {
        LaserNestError::output(format!(
            "Preview renderer did not write {}: {e}",
            index_path.display()
        ))
    })?;
    let index: Value = serde_json::from_str(&index_text).map_err(|e| {
        LaserNestError::output(format!("Cannot parse {}: {e}", index_path.display()))
    })?;
    let pages = index
        .get("pages")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));

    progress(ProgressUpdate::at(
        "reports",
        "Writing packing report, sheet summary, summary.txt and run_info.json ...",
        0.97,
    ));
    write_packing_report(&build.layout, &paths.packing_report)?;
    write_sheet_summary(&build.layout, &paths.sheet_summary)?;
    let generated_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let summary_text = write_text_reports(
        &build.layout,
        &build,
        &paths,
        &generated_at,
        &pages,
        options.stock_border,
    )?;
    let elapsed_s = started.elapsed().as_secs_f64();
    progress(ProgressUpdate::at(
        "done",
        format!(
            "Done: {} sheet(s), {} piece(s), {:.1}% net material utilisation.",
            build.layout.total_sheets(),
            build.layout.total_pieces(),
            build.layout.utilization() * 100.0
        ),
        1.0,
    ));

    Ok(RunOutcome {
        layout: build.layout,
        paths,
        previews,
        pages,
        summary_text,
        group_details: build.group_details,
        warnings: build.warnings,
        generated_at,
        elapsed_s,
        stock_border: options.stock_border,
    })
}

fn manual_engine_label(base: &str) -> String {
    let base = base.strip_suffix(" + manual touch-up").unwrap_or(base);
    format!("{base} + manual touch-up")
}

fn detail_notes(detail: &Value) -> Vec<String> {
    detail
        .get("notes")
        .and_then(Value::as_array)
        .map(|notes| {
            notes
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Fail-closed identity check for a manually edited sheet.  A touch-up may move
/// or rotate existing parts, but it must not change the stock, clearances,
/// sheet identity or the set of parts on the sheet.
fn validate_manual_sheet(
    original: &SheetPlan,
    edited: &SheetPlan,
    specs: &[PartSpec],
) -> Result<(), LaserNestError> {
    let reject = |message: &str| {
        Err(LaserNestError::input(format!(
            "Manual touch-up rejected: {message}"
        )))
    };
    if edited.sheet_index != original.sheet_index || edited.sheet_count != original.sheet_count {
        return reject("the edit changed the sheet identity.");
    }
    if edited.material != original.material || edited.thickness_mm != original.thickness_mm {
        return reject("the edit changed the material or thickness.");
    }
    if edited.width != original.width
        || edited.height != original.height
        || edited.edge_clearance != original.edge_clearance
        || edited.gap_mm != original.gap_mm
    {
        return reject("the edit changed the stock size or clearance settings.");
    }
    let mut want: Vec<(usize, usize)> = original
        .placements
        .iter()
        .map(|p| (p.spec_index, p.copy_index))
        .collect();
    let mut got: Vec<(usize, usize)> = edited
        .placements
        .iter()
        .map(|p| (p.spec_index, p.copy_index))
        .collect();
    want.sort_unstable();
    got.sort_unstable();
    if want != got {
        return reject("the edit must preserve exactly the original parts on the sheet.");
    }
    for placement in &edited.placements {
        let Some(spec) = specs.get(placement.spec_index) else {
            return reject("a placement refers to an unknown source part.");
        };
        if spec.material != edited.material || spec.thickness_mm != edited.thickness_mm {
            return reject("a placement belongs to a different material or thickness.");
        }
        if !(placement.x.is_finite()
            && placement.y.is_finite()
            && placement.rotation_deg.is_finite())
        {
            return reject("the edit contains a non-finite placement.");
        }
    }
    Ok(())
}

/// Apply one manual touch-up to a validated layout and regenerate the complete
/// output package in place.
///
/// The edited sheet is checked against the exact part contours first, then
/// **every** group is rebuilt from its placements and passed through the same
/// fail-closed [`validate_output`] used by the automatic pipeline.  Packing
/// reports, sheet summary, `run_info.json`, cut DXFs, preview PNGs and the PDF
/// are all regenerated from the re-validated layout.  Nothing is written until
/// all validation has passed.
pub fn apply_manual_touchup(
    outcome: &RunOutcome,
    sheet_index: usize,
    edited_sheet: SheetPlan,
    progress: &mut dyn FnMut(ProgressUpdate),
) -> Result<RunOutcome, LaserNestError> {
    let started = Instant::now();
    let original = outcome
        .layout
        .sheets
        .get(sheet_index)
        .cloned()
        .ok_or_else(|| {
            LaserNestError::input(format!(
                "Cannot apply touch-up: sheet {} is out of range (the layout has {} sheets).",
                sheet_index + 1,
                outcome.layout.sheets.len()
            ))
        })?;
    validate_manual_sheet(&original, &edited_sheet, &outcome.layout.specs)?;
    let edited_check = crate::touchup::check_sheet(&edited_sheet, &outcome.layout.specs, None);
    if !edited_check.valid {
        return Err(LaserNestError::engine(format!(
            "Manual touch-up rejected: {}",
            edited_check.message.unwrap_or_else(|| {
                "the edited sheet violates an edge or part-spacing limit.".to_owned()
            })
        )));
    }

    progress(ProgressUpdate::at(
        "touch-up",
        "Re-validating the edited sheet against exact part contours ...",
        0.05,
    ));
    let mut layout = outcome.layout.clone();
    let groups = group_specs(&layout.specs);
    if groups.len() != layout.groups.len() {
        return Err(LaserNestError::output(
            "The layout audit groups do not match the material/thickness groups.",
        ));
    }
    for (gi, group) in groups.iter().enumerate() {
        let summary = &layout.groups[gi];
        if summary.material != group.material || summary.thickness_mm != group.thickness_mm {
            return Err(LaserNestError::output(format!(
                "The layout audit groups are out of order at position {}.",
                gi + 1
            )));
        }
    }
    if outcome.group_details.len() != groups.len() {
        return Err(LaserNestError::output(
            "The audit record does not match the layout groups.",
        ));
    }
    let target_group = groups
        .iter()
        .position(|group| {
            group.material == original.material && group.thickness_mm == original.thickness_mm
        })
        .ok_or_else(|| {
            LaserNestError::output("The edited sheet's material/thickness group was not found.")
        })?;

    layout.sheets[sheet_index] = edited_sheet;
    let generated_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut group_details = outcome.group_details.clone();
    let mut new_sheets: Vec<Option<SheetPlan>> = vec![None; layout.sheets.len()];
    let mut new_metrics: Vec<ValidationMetrics> = Vec::with_capacity(groups.len());
    let note = format!(
        "Manual touch-up applied on sheet {}; package re-validated exactly.",
        original.sheet_index
    );

    for (gi, group) in groups.iter().enumerate() {
        let label = group_label(&group.material, group.thickness_mm);
        let is_edited = gi == target_group;
        let existing_engine = layout.groups[gi].engine.clone();
        let base_engine = existing_engine
            .strip_suffix(" + manual touch-up")
            .unwrap_or(&existing_engine)
            .to_owned();
        let engine = if is_edited {
            manual_engine_label(&base_engine)
        } else {
            existing_engine
        };
        let positions: Vec<usize> = layout
            .sheets
            .iter()
            .enumerate()
            .filter(|(_, sheet)| {
                sheet.material == group.material && sheet.thickness_mm == group.thickness_mm
            })
            .map(|(index, _)| index)
            .collect();
        if positions.is_empty() || positions.len() != layout.groups[gi].sheets {
            return Err(LaserNestError::output(format!(
                "Sheet positions for {label} no longer match the group summary."
            )));
        }
        let mut placements: Vec<RawPlacement> = Vec::new();
        for (local, &global) in positions.iter().enumerate() {
            for placement in &layout.sheets[global].placements {
                placements.push(RawPlacement {
                    spec_index: placement.spec_index,
                    copy_index: placement.copy_index,
                    x: placement.x,
                    y: placement.y,
                    rotation_deg: placement.rotation_deg,
                    mirrored: placement.mirrored,
                    sheet: local,
                });
            }
        }
        let gap = layout.config.gap_mm(group.thickness_mm);
        let engine_details = if is_edited {
            json!({
                "manual_touchup": {
                    "sheet": original.sheet_index,
                    "global_sheet": sheet_index + 1,
                    "applied_at": generated_at,
                }
            })
        } else {
            json!({})
        };
        let engine_notes = if is_edited {
            vec![note.clone()]
        } else {
            Vec::new()
        };
        let output = EngineOutput {
            engine: engine.clone(),
            placements,
            sheet_count: positions.len(),
            nested_parts: 0,
            details: engine_details.clone(),
            notes: engine_notes.clone(),
        };
        let (validated, metrics) =
            validate_output(&layout.specs, &group.specs, &output, &layout.config, gap).map_err(
                |error| {
                    LaserNestError::engine(format!(
                        "Re-validation failed for {label} after manual touch-up: {error}"
                    ))
                },
            )?;
        if validated.len() != positions.len() {
            return Err(LaserNestError::output(format!(
                "Re-validation of {label} returned {} sheet(s) for {} position(s).",
                validated.len(),
                positions.len()
            )));
        }
        for (local, sheet) in validated.iter().enumerate() {
            new_sheets[positions[local]] = Some(sheet.clone());
        }

        let placed_pieces: usize = validated.iter().map(|sheet| sheet.placements.len()).sum();
        let net_area: f64 = validated.iter().map(|sheet| sheet.parts_area()).sum();
        let stock_area: f64 = validated.iter().map(|sheet| sheet.sheet_area()).sum();
        let mut notes = detail_notes(&group_details[gi]);
        if is_edited {
            // Replace the old quality summary (for example "largest 1500 x 579
            // mm") with a freshly measured one for the edited sheet.
            notes.retain(|existing| {
                !(existing.starts_with("Reusable end offcuts:")
                    || existing.starts_with("Clean end offcut:")
                    || existing.starts_with("Quality flag:"))
            });
            if let Some(fresh) = crate::quality::group_note(&validated) {
                notes.push(fresh);
            }
            if !notes
                .iter()
                .any(|existing| existing.contains("Manual touch-up applied"))
            {
                notes.push(note.clone());
            }
        }

        if let Some(map) = group_details[gi].as_object_mut() {
            map.insert("engine".to_owned(), json!(engine));
            map.insert("pieces_placed".to_owned(), json!(placed_pieces));
            map.insert("sheets".to_owned(), json!(validated.len()));
            map.insert("nested_parts".to_owned(), json!(metrics.nested_parts));
            map.insert(
                "min_clearance_mm".to_owned(),
                json!(metrics.min_clearance_mm),
            );
            map.insert(
                "min_edge_margin_mm".to_owned(),
                json!(metrics.min_edge_margin_mm),
            );
            map.insert("notes".to_owned(), json!(notes));
            if is_edited {
                let mut manual: Vec<Value> = map
                    .get("manual_touchup")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                manual.push(json!({
                    "sheet": original.sheet_index,
                    "global_sheet": sheet_index + 1,
                    "group": label,
                    "original_engine": base_engine,
                    "applied_at": generated_at,
                    "note": "Manually positioned in the LaserNest sheet editor; the package was re-validated exactly before export.",
                }));
                map.insert("manual_touchup".to_owned(), Value::Array(manual));
                let mut candidates = map
                    .get("candidates")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let candidate_index = candidates.len();
                candidates.push(json!({
                    "engine": engine,
                    "sheets": validated.len(),
                    "nested_parts": metrics.nested_parts,
                    "min_clearance_mm": metrics.min_clearance_mm,
                    "min_edge_margin_mm": metrics.min_edge_margin_mm,
                    "engine_details": engine_details,
                    "notes": engine_notes,
                    "manual_touchup": true,
                }));
                map.insert("candidates".to_owned(), Value::Array(candidates));
                map.insert("chosen_candidate".to_owned(), json!(candidate_index));
            }
        }

        if let Some(summary) = layout.groups.get_mut(gi) {
            summary.engine = engine;
            summary.pieces = placed_pieces;
            summary.sheets = validated.len();
            summary.net_area = net_area;
            summary.stock_area = stock_area;
            summary.nested_parts = metrics.nested_parts;
            summary.notes = notes.join(" ");
        }
        new_metrics.push(metrics);
    }

    let mut sheets: Vec<SheetPlan> = Vec::with_capacity(new_sheets.len());
    for (position, slot) in new_sheets.into_iter().enumerate() {
        sheets.push(slot.ok_or_else(|| {
            LaserNestError::output(format!(
                "Re-validation produced no sheet for layout position {}.",
                position + 1
            ))
        })?);
    }
    layout.sheets = sheets;
    layout.metrics.min_clearance_mm = new_metrics
        .iter()
        .filter_map(|metrics| metrics.min_clearance_mm)
        .reduce(f64::min);
    layout.metrics.min_edge_margin_mm = new_metrics
        .iter()
        .filter_map(|metrics| metrics.min_edge_margin_mm)
        .reduce(f64::min);
    layout.metrics.nested_parts = new_metrics.iter().map(|metrics| metrics.nested_parts).sum();

    let paths = outcome.paths.clone();
    progress(ProgressUpdate::at(
        "touch-up",
        format!(
            "Re-validation passed. Writing {} sheet cut DXF(s) ...",
            layout.sheets.len()
        ),
        0.15,
    ));
    write_cut_dxfs(&layout, &paths, &mut |_| {}, outcome.stock_border)?;
    progress(ProgressUpdate::at(
        "touch-up",
        format!(
            "Rendering {} sheet preview(s), summary page and PDF ...",
            layout.sheets.len()
        ),
        0.72,
    ));
    fs::create_dir_all(&paths.previews_dir).map_err(|e| {
        LaserNestError::output(format!(
            "Cannot create preview folder {}: {e}",
            paths.previews_dir.display()
        ))
    })?;
    let previews = render_previews(
        &layout,
        &paths.previews_dir,
        &paths.preview_pdf,
        outcome.stock_border,
    )?;
    let index_path = paths.previews_dir.join("index.json");
    let index_text = fs::read_to_string(&index_path).map_err(|e| {
        LaserNestError::output(format!(
            "Preview renderer did not write {}: {e}",
            index_path.display()
        ))
    })?;
    let index: Value = serde_json::from_str(&index_text).map_err(|e| {
        LaserNestError::output(format!("Cannot parse {}: {e}", index_path.display()))
    })?;
    let pages = index
        .get("pages")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    progress(ProgressUpdate::at(
        "touch-up",
        "Writing packing report, sheet summary, summary.txt and run_info.json ...",
        0.95,
    ));
    write_packing_report(&layout, &paths.packing_report)?;
    write_sheet_summary(&layout, &paths.sheet_summary)?;
    let build = LayoutBuild {
        layout: layout.clone(),
        group_details: group_details.clone(),
        warnings: outcome.warnings.clone(),
    };
    let summary_text = write_text_reports(
        &layout,
        &build,
        &paths,
        &generated_at,
        &pages,
        outcome.stock_border,
    )?;
    let elapsed_s = started.elapsed().as_secs_f64();
    progress(ProgressUpdate::at(
        "touch-up",
        format!(
            "Manual touch-up applied and re-validated: {} sheet(s), {} piece(s), {:.1}% net material utilisation.",
            layout.total_sheets(),
            layout.total_pieces(),
            layout.utilization() * 100.0
        ),
        1.0,
    ));
    Ok(RunOutcome {
        layout,
        paths,
        previews,
        pages,
        summary_text,
        group_details,
        warnings: outcome.warnings.clone(),
        generated_at,
        elapsed_s,
        stock_border: outcome.stock_border,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_num_trims() {
        assert_eq!(fmt_num(10.0, 3), "10");
        assert_eq!(fmt_num(1.500, 3), "1.5");
        assert_eq!(fmt_num(-0.0001, 3), "0");
    }

    #[test]
    fn missing_source_folder_is_an_error() {
        let dir = std::env::temp_dir().join("lasernest-no-such-folder-9c2f4a");
        let _ = fs::remove_dir_all(&dir);
        let config = LayoutConfig::default();
        let mut noop = |_p: ProgressUpdate| {};
        assert!(build_layouts(&dir, &config, &mut noop).is_err());
    }

    #[test]
    fn output_folder_must_be_empty() {
        let base = std::env::temp_dir().join(format!("lasernest-out-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src")).unwrap();
        fs::create_dir_all(base.join("out")).unwrap();
        fs::write(base.join("out").join("existing.txt"), b"x").unwrap();
        let options = RunOptions {
            source_folder: base.join("src"),
            output_folder: Some(base.join("out")),
            config: LayoutConfig::default(),
            stock_border: StockBorderMode::Cut,
        };
        assert!(resolve_output_folder(&options).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn manual_touchup_revalidates_and_regenerates_the_package() {
        use crate::model::{CutPrimitive, PartGeometry, Pt, SheetPlacement};
        use geo::{Coord, LineString, Polygon};

        fn rect_ring(x: f64, y: f64, width: f64, height: f64) -> LineString<f64> {
            LineString::new(vec![
                Coord { x, y },
                Coord { x: x + width, y },
                Coord {
                    x: x + width,
                    y: y + height,
                },
                Coord { x, y: y + height },
                Coord { x, y },
            ])
        }

        let base =
            std::env::temp_dir().join(format!("lasernest-touchup-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let output = base.join("out");
        let paths = output_paths(&output);
        let material = Polygon::new(rect_ring(0.0, 0.0, 100.0, 50.0), vec![]);
        let spec = PartSpec {
            source: PathBuf::from("10001_Test_2mm_S235JR_2stk.dxf"),
            item: "10001".into(),
            description: "Test".into(),
            material: "S235JR".into(),
            source_material: "S235JR".into(),
            thickness_mm: 2.0,
            quantity: 2,
            geometry: PartGeometry {
                material: material.clone(),
                silhouette: material,
                net_area: 5_000.0,
                width: 100.0,
                height: 50.0,
                primitives: vec![CutPrimitive::Polyline {
                    points: vec![
                        Pt::new(0.0, 0.0),
                        Pt::new(100.0, 0.0),
                        Pt::new(100.0, 50.0),
                        Pt::new(0.0, 50.0),
                    ],
                    closed: true,
                }],
                has_nested_islands: false,
            },
            source_sha256: "0".repeat(64),
            index: 0,
            orientation_correction_deg: 0.0,
        };
        let placement = |part_no: usize, x: f64, y: f64, copy_index: usize| SheetPlacement {
            spec_index: 0,
            copy_index,
            x,
            y,
            rotation_deg: 0.0,
            mirrored: false,
            polygon: Polygon::new(rect_ring(x, y, 100.0, 50.0), vec![]),
            bbox: [x, y, x + 100.0, y + 50.0],
            inside_hole: false,
            part_no,
        };
        let sheet = SheetPlan {
            material: "S235JR".into(),
            thickness_mm: 2.0,
            sheet_index: 1,
            sheet_count: 1,
            width: 1500.0,
            height: 3000.0,
            edge_clearance: 10.0,
            gap_mm: 2.0,
            engine: "envelope".into(),
            placements: vec![placement(1, 10.0, 10.0, 0), placement(2, 10.0, 62.0, 1)],
        };
        let layout = LayoutResult {
            config: LayoutConfig {
                stock_width: 1500.0,
                stock_length: 3000.0,
                edge_clearance: 10.0,
                gap_multiplier: 1.0,
                allow_hole_nesting: true,
                allow_mirror: true,
                rotations: 4,
                effort: Effort::Balanced,
            },
            source_folder: base.join("src"),
            output_folder: output.clone(),
            specs: vec![spec],
            sheets: vec![sheet.clone()],
            groups: vec![GroupSummary {
                material: "S235JR".into(),
                thickness_mm: 2.0,
                pieces: 2,
                sheets: 1,
                net_area: sheet.parts_area(),
                stock_area: sheet.sheet_area(),
                engine: "envelope".into(),
                elapsed_s: 0.1,
                nested_parts: 0,
                notes: String::new(),
            }],
            metrics: LayoutMetrics {
                min_clearance_mm: Some(2.0),
                min_edge_margin_mm: Some(10.0),
                nested_parts: 0,
                nested_island_files: Vec::new(),
            },
            elapsed_s: 0.1,
        };
        let group_detail = json!({
            "group": "2mm_S235JR",
            "material": "S235JR",
            "thickness_mm": 2.0,
            "gap_mm": 2.0,
            "pieces": 2,
            "pieces_placed": 2,
            "sheets": 1,
            "engine": "envelope",
            "nested_parts": 0,
            "nested_island_files": [],
            "notes": [],
            "errors": [],
            "elapsed_s": 0.1,
            "min_clearance_mm": 2.0,
            "min_edge_margin_mm": 10.0,
            "chosen_candidate": 0,
            "candidates": [{
                "engine": "envelope",
                "sheets": 1,
                "nested_parts": 0,
                "min_clearance_mm": 2.0,
                "min_edge_margin_mm": 10.0,
                "engine_details": {},
                "notes": []
            }],
            "group_position": 0,
            "total_groups": 1,
        });
        let outcome = RunOutcome {
            layout,
            paths: paths.clone(),
            previews: Vec::new(),
            pages: json!([]),
            summary_text: String::new(),
            group_details: vec![group_detail],
            warnings: Vec::new(),
            generated_at: "test".into(),
            elapsed_s: 0.1,
            stock_border: StockBorderMode::Cut,
        };

        // Move part #2 to the right of part #1, keeping an exact 2 mm gap.
        let mut edited = sheet.clone();
        edited.placements[1] = placement(2, 112.0, 10.0, 1);
        let mut noop = |_p: ProgressUpdate| {};
        let applied =
            apply_manual_touchup(&outcome, 0, edited.clone(), &mut noop).expect("apply touch-up");

        assert_eq!(applied.layout.sheets.len(), 1);
        assert_eq!(applied.layout.sheets[0].placements[0].part_no, 1);
        assert_eq!(applied.layout.sheets[0].placements[1].part_no, 2);
        assert_eq!(applied.layout.sheets[0].placements[1].x, 112.0);
        assert_eq!(
            applied.layout.groups[0].engine,
            "envelope + manual touch-up"
        );
        assert!((applied.layout.metrics.min_clearance_mm.unwrap() - 2.0).abs() < 1e-9);
        assert!((applied.layout.metrics.min_edge_margin_mm.unwrap() - 10.0).abs() < 1e-9);
        let manual = applied.group_details[0]["manual_touchup"]
            .as_array()
            .expect("manual audit entries");
        assert_eq!(manual.len(), 1);
        assert_eq!(manual[0]["sheet"], 1);
        assert_eq!(manual[0]["group"], "2mm_S235JR");
        assert_eq!(applied.group_details[0]["chosen_candidate"], 1);
        assert_eq!(
            applied.group_details[0]["candidates"]
                .as_array()
                .expect("candidates")
                .len(),
            2
        );
        assert!(applied
            .summary_text
            .contains("Manual touch-up applied on sheet 1"));
        assert!(applied.summary_text.contains("Manual touch-up groups"));
        assert!(applied.group_details[0]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note
                .as_str()
                .is_some_and(|text| text.starts_with("Clean end offcut:"))));
        assert!(applied
            .paths
            .dxf_dir
            .join("LaserNest_2mm_S235JR_Sheet_01_of_01.dxf")
            .is_file());
        assert_eq!(applied.previews.len(), 1);
        assert!(applied.previews[0].path.is_file());
        assert!(applied.paths.preview_pdf.is_file());
        assert!(applied.paths.packing_report.is_file());
        assert!(applied.paths.sheet_summary.is_file());
        let info: Value =
            serde_json::from_str(&fs::read_to_string(&applied.paths.run_info_json).unwrap())
                .expect("run_info.json");
        assert_eq!(info["manual_touchup"].as_array().unwrap().len(), 1);
        assert_eq!(info["groups"][0]["engine"], "envelope + manual touch-up");
        assert_eq!(info["groups"][0]["chosen_candidate"], 1);
        assert!(info["manual_touchup"][0]["note"]
            .as_str()
            .unwrap()
            .contains("re-validated exactly"));

        // An invalid edit is rejected before any output file is rewritten.
        let summary_before = fs::read_to_string(&applied.paths.summary_txt).unwrap();
        let info_before = fs::read_to_string(&applied.paths.run_info_json).unwrap();
        let mut invalid = edited.clone();
        invalid.placements[1] = placement(2, 50.0, 10.0, 1);
        let error = apply_manual_touchup(&applied, 0, invalid, &mut noop)
            .err()
            .expect("overlapping edit must be rejected");
        assert!(
            error.to_string().contains("Manual touch-up rejected"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(&applied.paths.summary_txt).unwrap(),
            summary_before
        );
        assert_eq!(
            fs::read_to_string(&applied.paths.run_info_json).unwrap(),
            info_before
        );

        // Removing or adding a part on the sheet is rejected as an identity change.
        let mut missing = edited;
        missing.placements.pop();
        let error = apply_manual_touchup(&applied, 0, missing, &mut noop)
            .err()
            .expect("part set must be preserved");
        assert!(
            error
                .to_string()
                .contains("preserve exactly the original parts"),
            "{error}"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
