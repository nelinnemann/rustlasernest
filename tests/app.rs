//! Logic tests for the LaserNest GUI form validation (`lasernest::app::validate_form`).
//!
//! These do not open a window: they check the numeric validation (edge clearance, 0.5–2.0
//! spacing multiplier), the source-folder checks and the settings → `LayoutConfig` mapping.
//! Page Prev/Next/picker logic is tested in `src/app.rs` unit tests.

use std::fs;
use std::path::{Path, PathBuf};

use lasernest::app::{validate_form, EffortChoice, RotationChoice};
use lasernest::model::Effort;

fn scratch_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("app-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// A source folder containing one top-level `.dxf` file (only presence matters for validation).
fn dxf_folder(name: &str) -> PathBuf {
    let dir = scratch_dir(name);
    fs::write(dir.join("10019_Sideplade_2mm_S235JR_1stk.dxf"), b"0\nEOF\n")
        .expect("write dummy dxf");
    dir
}

#[test]
fn defaults_build_the_expected_config() {
    let dir = dxf_folder("defaults");
    let config = validate_form(
        &dir.display().to_string(),
        "10",
        "1.0",
        true,
        RotationChoice::Steps90,
        EffortChoice::Balanced,
    )
    .expect("defaults must validate");
    assert_eq!(config.stock_width, 1500.0);
    assert_eq!(config.stock_length, 3000.0);
    assert_eq!(config.edge_clearance, 10.0);
    assert_eq!(config.gap_multiplier, 1.0);
    assert!(config.allow_hole_nesting);
    assert_eq!(config.rotations, 4);
    assert_eq!(config.effort, Effort::Balanced);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn spacing_multiplier_must_be_between_half_and_two() {
    let dir = dxf_folder("spacing");
    let source = dir.display().to_string();
    let check = |gap: &str| {
        validate_form(
            &source,
            "10",
            gap,
            true,
            RotationChoice::Steps90,
            EffortChoice::Balanced,
        )
    };

    // Bounds are inclusive.
    assert_eq!(check("0.5").expect("0.5 is allowed").gap_multiplier, 0.5);
    assert_eq!(check("2.0").expect("2.0 is allowed").gap_multiplier, 2.0);
    assert_eq!(check("1.25").expect("1.25 is allowed").gap_multiplier, 1.25);

    for bad in ["0.49", "2.01", "0", "-1", "abc", ""] {
        let error = check(bad).expect_err(&format!("{bad:?} must be rejected"));
        assert!(
            error.to_lowercase().contains("spacing") || error.to_lowercase().contains("between"),
            "unexpected message for {bad:?}: {error}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn edge_clearance_must_be_a_non_negative_number_that_leaves_usable_stock() {
    let dir = dxf_folder("edge");
    let source = dir.display().to_string();
    let check = |edge: &str| {
        validate_form(
            &source,
            edge,
            "1.0",
            true,
            RotationChoice::Steps90,
            EffortChoice::Balanced,
        )
    };

    assert_eq!(
        check("0")
            .expect("0 mm clearance is allowed")
            .edge_clearance,
        0.0
    );
    assert_eq!(check("10").expect("10 mm").edge_clearance, 10.0);
    assert_eq!(
        check("749")
            .expect("749 mm leaves usable stock")
            .edge_clearance,
        749.0
    );

    for bad in ["750", "751", "abc", "", "-5", "NaN", "inf"] {
        let error = check(bad).expect_err(&format!("{bad:?} must be rejected"));
        assert!(
            error.to_lowercase().contains("edge clearance"),
            "unexpected message for {bad:?}: {error}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn source_folder_must_exist_and_contain_a_top_level_dxf() {
    let missing = scratch_dir("missing-holder").join("does-not-exist");
    let error = validate_form(
        &missing.display().to_string(),
        "10",
        "1.0",
        true,
        RotationChoice::Steps90,
        EffortChoice::Balanced,
    )
    .expect_err("missing folder must fail");
    assert!(error.contains("not found"), "unexpected: {error}");

    let empty = scratch_dir("empty");
    let error = validate_form(
        &empty.display().to_string(),
        "10",
        "1.0",
        true,
        RotationChoice::Steps90,
        EffortChoice::Balanced,
    )
    .expect_err("folder without DXF files must fail");
    assert!(error.contains("No .dxf files"), "unexpected: {error}");

    // A DXF in a subfolder is not enough (the pipeline only reads the folder itself).
    let nested = scratch_dir("nested-only");
    fs::create_dir_all(nested.join("dxf")).unwrap();
    fs::write(nested.join("dxf").join("part.dxf"), b"0\nEOF\n").unwrap();
    assert!(
        validate_form(
            &nested.display().to_string(),
            "10",
            "1.0",
            true,
            RotationChoice::Steps90,
            EffortChoice::Balanced,
        )
        .is_err(),
        "subfolder DXFs must not count"
    );

    let blank = validate_form(
        "   ",
        "10",
        "1.0",
        true,
        RotationChoice::Steps90,
        EffortChoice::Balanced,
    )
    .expect_err("blank source must fail");
    assert!(
        blank.contains("Choose a DXF source folder"),
        "unexpected: {blank}"
    );

    let _ = fs::remove_dir_all(&empty);
    let _ = fs::remove_dir_all(&nested);
}

#[test]
fn choices_map_to_layout_config() {
    let dir = dxf_folder("choices");
    let source = dir.display().to_string();

    let config = validate_form(
        &source,
        "12.5",
        "1.5",
        false,
        RotationChoice::Steps45,
        EffortChoice::Thorough,
    )
    .expect("valid form");
    assert_eq!(config.rotations, 8);
    assert_eq!(config.effort, Effort::Thorough);
    assert!(!config.allow_hole_nesting);
    assert_eq!(config.edge_clearance, 12.5);
    assert_eq!(config.gap_multiplier, 1.5);

    let config = validate_form(
        &source,
        "0",
        "0.5",
        true,
        RotationChoice::Steps90,
        EffortChoice::Quick,
    )
    .expect("valid form");
    assert_eq!(config.rotations, 4);
    assert_eq!(config.effort, Effort::Quick);
    assert!(config.allow_hole_nesting);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn picker_labels_are_stable() {
    assert_eq!(
        RotationChoice::Steps90.to_string(),
        "90° steps (4 rotations)"
    );
    assert_eq!(
        RotationChoice::Steps45.to_string(),
        "45° steps (8 rotations)"
    );
    assert_eq!(RotationChoice::Steps90.angles(), 4);
    assert_eq!(RotationChoice::Steps45.angles(), 8);
    assert_eq!(EffortChoice::Quick.to_string(), "Quick");
    assert_eq!(EffortChoice::Balanced.to_string(), "Balanced");
    assert_eq!(EffortChoice::Thorough.to_string(), "Thorough");
}
