//! Integration test for the staircase-comb candidate on the real 8 mm group.
use std::path::PathBuf;

use lasernest::model::{LayoutConfig, PartSpec};
use lasernest::pipeline::load_specs;
use lasernest::quality::clean_end_offcut;
use lasernest::staircase::{run_staircase_comb, ENGINE};
use lasernest::validate::validate_output;

fn corpus_dir() -> PathBuf {
    std::env::var_os("LASERNEST_SAMPLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
}

fn item(spec: &PartSpec) -> &str {
    spec.item.as_str()
}

#[test]
fn real_8mm_group_comb_has_two_balanced_staircase_sheets() {
    let corpus = corpus_dir();
    if !corpus.is_dir() {
        eprintln!(
            "skipping real 8 mm staircase integration test: corpus not found at {} (set LASERNEST_SAMPLE_DIR); the synthetic comb unit tests in src/staircase.rs still run",
            corpus.display()
        );
        return;
    }
    let specs = load_specs(&corpus).expect("load real corpus");
    let group: Vec<usize> = specs
        .iter()
        .enumerate()
        .filter(|(_, spec)| spec.material == "S235JR" && (spec.thickness_mm - 8.0).abs() < 1e-9)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(group.len(), 6, "six 8 mm source files");
    let config = LayoutConfig::default();
    let gap = config.gap_mm(8.0);

    let output = run_staircase_comb(&specs, &group, &config, gap)
        .expect("comb candidate must not error")
        .expect("8 mm group must be eligible for the staircase comb");
    assert_eq!(output.engine, ENGINE);
    assert_eq!(output.sheet_count, 2);
    assert_eq!(output.placements.len(), 92, "all 8 mm pieces placed");
    assert_eq!(
        output.placements.iter().filter(|p| p.mirrored).count(),
        8,
        "the eight mirrored 10285 parts join the majority handedness"
    );

    let (sheets, metrics) =
        validate_output(&specs, &group, &output, &config, gap).expect("exact validation");
    assert_eq!(sheets.len(), 2);
    assert_eq!(metrics.min_clearance_mm.is_some(), true);
    assert!(
        metrics.min_clearance_mm.unwrap() >= 8.0 - 0.01,
        "exact gap {:?}",
        metrics.min_clearance_mm
    );
    assert!(metrics.min_edge_margin_mm.unwrap() >= 10.0 - 0.01);

    for sheet in &sheets {
        assert_eq!(sheet.placements.len(), 46, "24 L parts + 22 small parts");
        let l_count = sheet
            .placements
            .iter()
            .filter(|p| {
                matches!(
                    item(&specs[p.spec_index]),
                    "10284" | "10285" | "10286" | "10287"
                )
            })
            .count();
        assert_eq!(l_count, 24, "24 L-flanges per sheet");
        let small_count = sheet.placements.len() - l_count;
        assert_eq!(small_count, 22, "22 small parts per sheet");
        let remnant = clean_end_offcut(sheet).expect("clean full-width top offcut");
        assert_eq!(remnant.edge, "top");
        assert!(
            remnant.depth_mm >= 400.0,
            "top offcut depth {:.1} mm",
            remnant.depth_mm
        );
        assert!((remnant.edge_length_mm - 1500.0).abs() < 1e-6);
        // The 24 L parts are two chains of twelve, and every sheet has the
        // same clean top strip.
        assert!(
            sheet
                .placements
                .iter()
                .all(|p| p.bbox[3] <= 3000.0 - 10.0 - 400.0),
            "no part may intrude into the clean top strip"
        );
    }
    let mirrored_ids: Vec<&str> = output
        .placements
        .iter()
        .filter(|p| p.mirrored)
        .map(|p| item(&specs[p.spec_index]))
        .collect();
    assert!(
        mirrored_ids.iter().all(|name| *name == "10285"),
        "only the opposite-hand 10285 flanges are mirrored: {mirrored_ids:?}"
    );
}
