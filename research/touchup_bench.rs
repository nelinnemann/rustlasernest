//! Temporary benchmark for the manual touch-up hot path (development evidence only).
use std::path::Path;
use std::time::Instant;

use lasernest::editor::EditorSession;
use lasernest::model::LayoutConfig;
use lasernest::pipeline::build_layouts;
use lasernest::touchup;

fn main() {
    let source = Path::new(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22");
    let config = LayoutConfig::default();
    let started = Instant::now();
    let mut noop = |_p: lasernest::pipeline::ProgressUpdate| {};
    let build = build_layouts(source, &config, &mut noop).expect("build layouts");
    println!("layout built in {:.1} s", started.elapsed().as_secs_f64());
    let layout = build.layout;

    let vertex_count = |sheet: &lasernest::model::SheetPlan, index: usize| {
        let p = &sheet.placements[index].polygon;
        p.exterior().0.len() + p.interiors().iter().map(|ring| ring.0.len()).sum::<usize>()
    };
    let four_mm_sheets: Vec<usize> = layout
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, sheet)| sheet.group_label() == "4mm_S235JR")
        .map(|(index, _)| index)
        .collect();
    let worst_four_mm = *four_mm_sheets
        .iter()
        .max_by_key(|&&index| {
            let sheet = &layout.sheets[index];
            (0..sheet.placements.len())
                .map(|p| vertex_count(sheet, p))
                .sum::<usize>()
        })
        .expect("4mm sheets");
    let worst_four_part = {
        let sheet = &layout.sheets[worst_four_mm];
        (0..sheet.placements.len())
            .max_by_key(|&p| vertex_count(sheet, p))
            .unwrap_or(0)
    };
    let targets: Vec<(String, usize, usize)> = vec![
        ("1mm_S235JR".to_owned(), 11, 20),
        (
            layout.sheets[worst_four_mm].group_label(),
            layout.sheets[worst_four_mm].sheet_index,
            layout.sheets[worst_four_mm].placements[worst_four_part].part_no,
        ),
    ];
    for (group, group_sheet, part_no) in targets {
        let Some(sheet_index) = layout
            .sheets
            .iter()
            .position(|sheet| sheet.group_label() == group && sheet.sheet_index == group_sheet)
        else {
            println!("missing {group} sheet {group_sheet}");
            continue;
        };
        let sheet = &layout.sheets[sheet_index];
        let selected = sheet
            .placements
            .iter()
            .position(|p| p.part_no == part_no)
            .or_else(|| {
                sheet
                    .placements
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| {
                        (a.bbox[2] - a.bbox[0]).total_cmp(&(b.bbox[2] - b.bbox[0]))
                    })
                    .map(|(i, _)| i)
            })
            .unwrap();
        println!(
            "\n=== {group} sheet {group_sheet}: {} placements, selected part #{} (index {selected}, {} vertices) ===",
            sheet.placements.len(),
            sheet.placements[selected].part_no,
            vertex_count(sheet, selected)
        );
        let t = Instant::now();
        let mut session = EditorSession::new(sheet_index, sheet.clone(), 90.0, &layout.specs);
        println!(
            "EditorSession::new: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );

        let t = Instant::now();
        let _ = touchup::drawing_order(&session.sheet);
        println!(
            "drawing_order: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        let t = Instant::now();
        let _ = touchup::selection_indices(&session.sheet, selected);
        println!(
            "selection_indices: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        let t = Instant::now();
        let _ = lasernest::quality::largest_empty_rectangles(&session.sheet);
        println!(
            "largest_empty_rectangles: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        if let Some(nearest) = session.info.nearest_part {
            if let Some(other) = session
                .sheet
                .placements
                .iter()
                .position(|p| p.part_no == nearest)
            {
                let indices = touchup::selection_indices(&session.sheet, selected);
                let t = Instant::now();
                let _ =
                    touchup::closest_points_to_part(&session.sheet, &layout.specs, &indices, other);
                println!(
                    "closest_points_to_part: {:.2} ms",
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
        }

        let bbox = session.sheet.placements[selected].bbox;
        let start = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
        let t = Instant::now();
        session.begin_move(selected, start, &layout.specs);
        println!("begin_move: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);

        // 20 drag positions around the starting point.
        let mut total = 0.0;
        let mut worst: f64 = 0.0;
        for step in 0..20 {
            let dx = -60.0 + step as f64 * 3.0;
            let t = Instant::now();
            session.drag_to([start[0] + dx, start[1] + dx * 0.2], &layout.specs);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            total += ms;
            worst = worst.max(ms);
        }
        println!(
            "drag_to x20: total {:.1} ms, avg {:.1} ms, worst {:.1} ms; valid={} snap={:?}",
            total,
            total / 20.0,
            worst,
            session.check.valid,
            session.snap_label
        );
        let t = Instant::now();
        session.end_move(&layout.specs);
        println!("end_move: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0);

        // Select and rotate, timing rotation.
        let index = selected;
        session.select(Some(index), &layout.specs);
        let t = Instant::now();
        let rotated = session.rotate(90.0, &layout.specs);
        println!(
            "rotate 90: {:.1} ms (accepted={rotated}) valid={} message={:?}",
            t.elapsed().as_secs_f64() * 1000.0,
            session.check.valid,
            session.message
        );
        let t = Instant::now();
        let rotated = session.rotate(90.0, &layout.specs);
        println!(
            "rotate 90 again: {:.1} ms (accepted={rotated})",
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
}
