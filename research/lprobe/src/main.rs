//! Standalone probe: build the same NestBolt `Job` as LaserNest's
//! `src/nestbolt.rs` adapter for the 8 mm S235JR group and run
//! `nestbolt_core::sheets::optimize` with configurable search options.
//!
//! It writes a JSON file with the full layout, per-sheet statistics and a
//! render-ready placement list (from which `render_layout.py` draws PNGs).
//! Nothing here touches the LaserNest crate or its evolving APIs.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use nestbolt_core::clock::Timing;
use nestbolt_core::sheets::{optimize, Options};
use nestbolt_validator::job::{Job, Margins, Mode, Part, Rotations, Stock};
use nestbolt_validator::{Polygon, Units};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct PartInput {
    id: String,
    item: String,
    #[serde(default)]
    dxf: String,
    quantity: u32,
    width: f64,
    height: f64,
    net_area_mm2: f64,
    outer: Vec<[f64; 2]>,
    holes: Vec<Vec<[f64; 2]>>,
}

#[derive(Deserialize)]
struct PartsFile {
    parts: Vec<PartInput>,
}

#[derive(Serialize)]
struct PlacementOut {
    part_id: String,
    item: String,
    copy_index: u32,
    sheet_id: String,
    sheet_index: usize,
    x: f64,
    y: f64,
    rotation_deg: f64,
    rotation_radians: f64,
    mirrored: bool,
}

#[derive(Serialize)]
struct SheetOut {
    id: String,
    stock_id: String,
    pieces: usize,
    net_area_mm2: f64,
    utilization_pct: f64,
    mirrored_pieces: usize,
    l_pieces: usize,
    small_pieces: usize,
    clean_offcut_edge: String,
    clean_offcut_depth_mm: f64,
    clean_offcut_area_m2: f64,
    by_item: BTreeMap<String, usize>,
    mirrored_rotations: BTreeMap<String, usize>,
    bbox_mm: [f64; 4],
}

#[derive(Serialize)]
struct Output {
    tag: String,
    config: serde_json::Value,
    algorithm: String,
    seed: u64,
    seconds_budget: f64,
    elapsed_seconds: f64,
    accepted_at_seconds: f64,
    unsupported: Option<String>,
    riders: u32,
    validation_valid: bool,
    validation_summary: serde_json::Value,
    stats: serde_json::Value,
    work: f64,
    repeatable: bool,
    warm_start: serde_json::Value,
    history: Vec<serde_json::Value>,
    stock_mm: [f64; 2],
    sheets: Vec<SheetOut>,
    placements: Vec<PlacementOut>,
    parts: Vec<serde_json::Value>,
}

fn ring(points: &[[f64; 2]], ccw: bool) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = points.to_vec();
    if pts.len() > 1 && pts[0] == pts[pts.len() - 1] {
        pts.pop();
    }
    let mut area2 = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        area2 += a[0] * b[1] - b[0] * a[1];
    }
    if (area2 > 0.0) != ccw {
        pts[1..].reverse();
    }
    pts
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn arg(args: &[String], name: &str, default: &str) -> String {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| default.to_string())
}

fn parse_f64(args: &[String], name: &str, default: f64) -> f64 {
    arg(args, name, &default.to_string())
        .parse()
        .unwrap_or_else(|_| panic!("bad number for {name}"))
}

fn parse_u64(args: &[String], name: &str, default: u64) -> u64 {
    arg(args, name, &default.to_string())
        .parse()
        .unwrap_or_else(|_| panic!("bad integer for {name}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if flag(&args, "--help") || args.is_empty() {
        eprintln!(
            "usage: lprobe --parts <parts.json> --out <out.json> [--tag name] \
             [--mirror] [--seconds 45] [--seed 0] [--rotations 4] [--quick-start] \
             [--warm-fraction 0.1] [--compress-fraction 0.25] [--window 12] \
             [--first-look] [--first-layout-seconds 5] [--clearance-extra 0.01] \
             [--edge-clearance-arg 0.005] [--stock-width 1500] [--stock-length 3000] \
             [--margin 10] [--gap 8] [--timing wall|work] [--time-limit N]"
        );
        return;
    }
    let parts_path = PathBuf::from(arg(
        &args,
        "--parts",
        r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\lprobe\parts_8mm_rust.json",
    ));
    let out_path = PathBuf::from(arg(
        &args,
        "--out",
        r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\lprobe_out\layout.json",
    ));
    let tag = arg(&args, "--tag", "run");

    let mirror = flag(&args, "--mirror");
    let seconds = parse_f64(&args, "--seconds", 45.0);
    let seed = parse_u64(&args, "--seed", 0);
    let rotations_n = parse_u64(&args, "--rotations", 4);
    let rot_list_arg = arg(&args, "--rot-list", "");
    let rotations_deg: Vec<f64> = if rot_list_arg.trim().is_empty() {
        (0..rotations_n)
            .map(|i| i as f64 * 360.0 / rotations_n as f64)
            .collect()
    } else {
        rot_list_arg
            .split(',')
            .map(|v| v.trim().parse::<f64>().expect("bad --rot-list degree"))
            .collect()
    };
    let items_arg = arg(&args, "--items", "");
    let item_filter: Vec<String> = if items_arg.trim().is_empty() {
        Vec::new()
    } else {
        items_arg.split(',').map(|v| v.trim().to_string()).collect()
    };
    let defects_from = arg(&args, "--defects-from", "");
    let quick_start = flag(&args, "--quick-start");
    let warm_fraction = parse_f64(&args, "--warm-fraction", 0.1);
    let compress_fraction = parse_f64(&args, "--compress-fraction", 0.25);
    let window = parse_u64(&args, "--window", 12) as usize;
    let first_look = flag(&args, "--first-look");
    let first_layout_seconds = parse_f64(&args, "--first-layout-seconds", 5.0);
    let timing = arg(&args, "--timing", "wall");
    let time_limit: Option<f64> = args
        .iter()
        .position(|a| a == "--time-limit")
        .and_then(|i| args.get(i + 1))
        .map(|v| v.parse().expect("--time-limit"));

    // Same job-level constants as src/nestbolt.rs.
    let clearance_extra = parse_f64(&args, "--clearance-extra", 0.01);
    let edge_clearance_arg = parse_f64(&args, "--edge-clearance-arg", 0.005);
    let stock_width = parse_f64(&args, "--stock-width", 1500.0);
    let stock_length = parse_f64(&args, "--stock-length", 3000.0);
    let margin = parse_f64(&args, "--margin", 10.0);
    let gap = parse_f64(&args, "--gap", 8.0);

    let mut data: PartsFile = serde_json::from_str(&fs::read_to_string(&parts_path).expect("read parts"))
        .expect("parse parts");
    if !item_filter.is_empty() {
        data.parts.retain(|p| item_filter.iter().any(|f| f == &p.item));
    }
    let mut parts = Vec::new();
    let mut part_meta = Vec::new();
    for (row, p) in data.parts.iter().enumerate() {
        let id = format!("spec-{row}");
        let rotations = rotations_deg.clone();
        parts.push(Part {
            id: id.clone(),
            quantity: p.quantity,
            geometry: vec![Polygon {
                outer: ring(&p.outer, true),
                holes: p.holes.iter().map(|h| ring(h, false)).collect(),
            }],
            rotations: Rotations::List { degrees: rotations },
            allow_mirror: mirror,
            priority: 1.0,
        });
        part_meta.push(serde_json::json!({
            "id": id,
            "item": p.item,
            "dxf": p.dxf,
            "source_width": p.width,
            "source_height": p.height,
            "net_area_mm2": p.net_area_mm2,
            "outer_points": p.outer.len(),
            "holes": p.holes.len(),
            "quantity": p.quantity,
        }));
    }

    // Optional: one stock per sheet of an existing layout, with that layout's
    // placed parts as defects.  Tests whether small parts fit the residual
    // space of the hand comb / any other reference layout.
    let stocks: Vec<Stock> = if defects_from.trim().is_empty() {
        vec![Stock {
            id: "stock".into(),
            width: stock_width,
            height: stock_length,
            count: None,
            margins: Margins {
                left: margin,
                right: margin,
                bottom: margin,
                top: margin,
            },
            outline: Vec::new(),
            defects: Vec::new(),
        }]
    } else {
        let lay: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&defects_from).expect("read defects layout"))
                .expect("parse defects layout");
        let def_parts_path = lay["config"]["parts_file"].as_str().expect("parts_file");
        let def_parts: PartsFile =
            serde_json::from_str(&fs::read_to_string(def_parts_path).expect("read defect parts"))
                .expect("parse defect parts");
        let mut stocks = Vec::new();
        for (si, _sheet) in lay["sheets"].as_array().expect("sheets").iter().enumerate() {
            let mut defects = Vec::new();
            for p in lay["placements"].as_array().expect("placements") {
                if p["sheet_index"].as_u64() != Some(si as u64) {
                    continue;
                }
                let item = p["item"].as_str().expect("item");
                let part = def_parts
                    .parts
                    .iter()
                    .find(|q| q.item == item)
                    .unwrap_or_else(|| panic!("defect item {item} not in part file"));
                let mir = p["mirrored"].as_bool().unwrap_or(false);
                let rot = p["rotation_radians"].as_f64().expect("rotation");
                let tx = p["x"].as_f64().expect("x");
                let ty = p["y"].as_f64().expect("y");
                let (sin, cos) = rot.sin_cos();
                let outer: Vec<[f64; 2]> = part
                    .outer
                    .iter()
                    .map(|&[x0, y0]| {
                        let x = if mir { -x0 } else { x0 };
                        [x * cos - y0 * sin + tx, x * sin + y0 * cos + ty]
                    })
                    .collect();
                defects.push(Polygon {
                    outer: ring(&outer, true),
                    holes: Vec::new(),
                });
            }
            stocks.push(Stock {
                id: format!("defect-sheet-{si}"),
                width: stock_width,
                height: stock_length,
                count: Some(1),
                margins: Margins {
                    left: margin,
                    right: margin,
                    bottom: margin,
                    top: margin,
                },
                outline: Vec::new(),
                defects,
            });
        }
        eprintln!(
            "loaded {} defect stocks from {} ({} defect polygons)",
            stocks.len(),
            defects_from,
            stocks.iter().map(|s| s.defects.len()).sum::<usize>()
        );
        stocks
    };

    let job = Job {
        version: 1,
        name: format!("LaserNest lprobe {tag}"),
        units: Units::Mm,
        parts,
        stocks,
        clearance: gap + clearance_extra,
        edge_clearance: edge_clearance_arg,
        mode: Mode::All,
    };
    let options = Options {
        seconds,
        seed,
        quick_start,
        warm_fraction,
        compress_fraction,
        window,
        timing: if timing == "work" {
            Timing::Work
        } else {
            Timing::Wall
        },
        time_limit,
        first_look,
        first_layout_seconds,
    };

    let started = Instant::now();
    let mut last_stage = String::new();
    let mut history_seen = 0usize;
    let result = optimize(&job, options.clone(), |progress, _| {
        if progress.stage != last_stage {
            eprintln!(
                "[{:6.1}s] stage={} sheets={} material={:.2}",
                started.elapsed().as_secs_f64(),
                progress.stage,
                progress.sheets,
                progress.material
            );
            last_stage = progress.stage.to_string();
        }
        history_seen += 1;
    });
    let wall = started.elapsed().as_secs_f64();
    let result = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SEARCH FAILED after {wall:.1}s: {e:#}");
            std::process::exit(2);
        }
    };
    let _ = history_seen;

    // Sheet order as NestBolt reports them.
    let sheet_index: BTreeMap<&str, usize> = result
        .layout
        .sheets
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.as_str(), i))
        .collect();

    let item_by_id: BTreeMap<&str, &str> = part_meta
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["item"].as_str().unwrap()))
        .collect();
    let area_by_id: BTreeMap<&str, f64> = part_meta
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["net_area_mm2"].as_f64().unwrap()))
        .collect();
    let is_l = |item: &str| matches!(item, "10284" | "10285" | "10286" | "10287");

    let mut sheets: Vec<SheetOut> = result
        .layout
        .sheets
        .iter()
        .enumerate()
        .map(|(i, s)| SheetOut {
            id: s.id.clone(),
            stock_id: s.stock_id.clone(),
            pieces: 0,
            net_area_mm2: 0.0,
            utilization_pct: 0.0,
            mirrored_pieces: 0,
            l_pieces: 0,
            small_pieces: 0,
            clean_offcut_edge: String::new(),
            clean_offcut_depth_mm: 0.0,
            clean_offcut_area_m2: 0.0,
            by_item: BTreeMap::new(),
            mirrored_rotations: BTreeMap::new(),
            bbox_mm: [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY],
        })
        .collect();

    let mut placements_out = Vec::new();
    for p in &result.layout.placements {
        let si = *sheet_index.get(p.sheet_id.as_str()).expect("known sheet");
        let item = item_by_id[p.part_id.as_str()];
        let t = p.transform;
        let mirrored = t.mirrored;
        let rotation_deg = t.rotation_radians.to_degrees().rem_euclid(360.0);
        // Same transform the validator uses: reflect local x when mirrored,
        // rotate, translate.
        let (sin, cos) = t.rotation_radians.sin_cos();
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let part = data.parts.iter().find(|pp| pp.item == item).unwrap();
        // Transform corners of the source rectangle as a loose bbox guard, but
        // prefer the exact outer ring for the reported piece bounds.
        for &[x0, y0] in &part.outer {
            let x = if mirrored { -x0 } else { x0 };
            let xo = x * cos - y0 * sin + t.translation[0];
            let yo = x * sin + y0 * cos + t.translation[1];
            b[0] = b[0].min(xo);
            b[1] = b[1].min(yo);
            b[2] = b[2].max(xo);
            b[3] = b[3].max(yo);
        }
        let area = area_by_id[p.part_id.as_str()];
        let s = &mut sheets[si];
        s.pieces += 1;
        s.net_area_mm2 += area;
        if mirrored {
            s.mirrored_pieces += 1;
            *s.mirrored_rotations
                .entry(format!("{rotation_deg:.1}"))
                .or_insert(0) += 1;
        }
        if is_l(item) {
            s.l_pieces += 1;
        } else {
            s.small_pieces += 1;
        }
        *s.by_item.entry(item.to_string()).or_insert(0) += 1;
        s.bbox_mm[0] = s.bbox_mm[0].min(b[0]);
        s.bbox_mm[1] = s.bbox_mm[1].min(b[1]);
        s.bbox_mm[2] = s.bbox_mm[2].max(b[2]);
        s.bbox_mm[3] = s.bbox_mm[3].max(b[3]);
        placements_out.push(PlacementOut {
            part_id: p.part_id.clone(),
            item: item.to_string(),
            copy_index: p.copy_index,
            sheet_id: p.sheet_id.clone(),
            sheet_index: si,
            x: t.translation[0],
            y: t.translation[1],
            rotation_deg,
            rotation_radians: t.rotation_radians,
            mirrored,
        });
    }
    let sheet_area = stock_width * stock_length;
    for s in &mut sheets {
        s.utilization_pct = s.net_area_mm2 / sheet_area * 100.0;
        // Clean end offcuts: full-width top/bottom strip or full-length
        // left/right strip after the 10 mm edge allowance, >= 100 mm deep.
        // Same definition as the app summary (e.g. 1500 x 911.9 mm).
        let mut best = (String::new(), 0.0f64, 0.0f64);
        let candidates = [
            ("top", (stock_length - margin) - s.bbox_mm[3], stock_width),
            ("bottom", s.bbox_mm[1] - margin, stock_width),
            ("left", s.bbox_mm[0] - margin, stock_length),
            ("right", (stock_width - margin) - s.bbox_mm[2], stock_length),
        ];
        for (edge, depth, span) in candidates {
            if depth >= 100.0 {
                let area = depth * span / 1_000_000.0;
                if area > best.2 {
                    best = (edge.to_string(), depth, area);
                }
            }
        }
        s.clean_offcut_edge = best.0;
        s.clean_offcut_depth_mm = best.1;
        s.clean_offcut_area_m2 = best.2;
    }
    let total_pieces: usize = sheets.iter().map(|s| s.pieces).sum();
    let total_area: f64 = sheets.iter().map(|s| s.net_area_mm2).sum();
    let total_mirrored: usize = sheets.iter().map(|s| s.mirrored_pieces).sum();
    let total_l: usize = sheets.iter().map(|s| s.l_pieces).sum();

    let out = Output {
        tag: tag.clone(),
        config: serde_json::json!({
            "parts_file": parts_path.display().to_string(),
            "mirror": mirror,
            "seconds": seconds,
            "seed": seed,
            "rotations_deg": rotations_deg,
            "items": item_filter,
            "defects_from": defects_from,
            "quick_start": quick_start,
            "warm_fraction": warm_fraction,
            "compress_fraction": compress_fraction,
            "window": window,
            "first_look": first_look,
            "first_layout_seconds": first_layout_seconds,
            "timing": timing,
            "time_limit": time_limit,
            "stock_mm": [stock_width, stock_length],
            "margin_mm": margin,
            "gap_mm": gap,
            "job_clearance_mm": gap + clearance_extra,
            "job_edge_clearance_mm": edge_clearance_arg,
            "mode": "all",
        }),
        algorithm: result.algorithm.to_string(),
        seed: result.seed,
        seconds_budget: result.seconds,
        elapsed_seconds: result.elapsed_seconds,
        accepted_at_seconds: result.accepted_at_seconds,
        unsupported: result.unsupported.clone(),
        riders: result.riders,
        validation_valid: result.validation.valid,
        validation_summary: serde_json::json!({
            "valid": result.validation.valid,
            "issue_count": result.validation.violation_count,
            "backend": result.validation.backend,
            "violations": result.validation.violations.iter().take(5).map(|v| serde_json::json!({"code": v.code, "message": v.message})).collect::<Vec<_>>(),
        }),
        stats: serde_json::to_value(&result.stats).unwrap(),
        work: result.work,
        repeatable: result.repeatable,
        warm_start: serde_json::to_value(&result.warm_start).unwrap(),
        history: result.history.iter().map(|h| serde_json::json!({
            "elapsed_seconds": h.elapsed_seconds,
            "stage": h.stage,
            "sheets": h.sheets,
            "material": h.material,
        })).collect(),
        stock_mm: [stock_width, stock_length],
        sheets,
        placements: placements_out,
        parts: part_meta,
    };
    let json = serde_json::to_string_pretty(&out).unwrap();
    fs::write(&out_path, json).unwrap_or_else(|e| panic!("write {}: {e}", out_path.display()));

    // One-line summary on stdout for the experiment log.
    let per_sheet: Vec<String> = out
        .sheets
        .iter()
        .map(|s| {
            let span = if s.clean_offcut_edge == "left" || s.clean_offcut_edge == "right" {
                stock_length
            } else {
                stock_width
            };
            format!(
                "{}: {} pcs ({} L, {} small), {:.1}% util, {} mirrored, offcut {} {:.1}x{:.1}mm ({:.2}m2)",
                s.id, s.pieces, s.l_pieces, s.small_pieces, s.utilization_pct, s.mirrored_pieces,
                s.clean_offcut_edge, span, s.clean_offcut_depth_mm, s.clean_offcut_area_m2
            )
        })
        .collect();
    println!(
        "RESULT tag={tag} wall={wall:.1}s cpu_elapsed={:.1}s budget={seconds}s seed={seed} mirror={mirror} rotations={} items={} algorithm={} valid={} sheets={} pieces={} L={total_l} mirrored_total={total_mirrored} max_L_per_sheet={} best_offcut_area={:.2}m2 util_total={:.2}% | {}",
        result.elapsed_seconds,
        rotations_deg
            .iter()
            .map(|r| if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") })
            .collect::<Vec<_>>()
            .join("/"),
        item_filter.join("/"),
        result.algorithm,
        result.validation.valid,
        out.sheets.len(),
        total_pieces,
        out.sheets.iter().map(|s| s.l_pieces).max().unwrap_or(0),
        out.sheets.iter().map(|s| s.clean_offcut_area_m2).fold(0.0, f64::max),
        total_area / (sheet_area * out.sheets.len() as f64) * 100.0,
        per_sheet.join(" | ")
    );
    println!("WROTE {}", out_path.display());
}
