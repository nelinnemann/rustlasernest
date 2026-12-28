# u-nesting 0.31.0 on the real PDMFABEXPORT dataset

**Research report — LaserNest Rust nesting-engine evaluation**

- Date: 2026-12-28
- Work folder: `C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\nesting-probe`
- Dataset: `C:\Users\NielsLinnemann\Documents\Laser\2026-12-22` (69 DXF, 1326 pieces, 11 material/thickness groups)
- Engine: `u-nesting = "=0.31.0"`, features `d2` + `parallel`, offline release build
- Environment: Windows 10 19045, AMD Ryzen 7 5800H (16 logical cores), 16 GiB, rustc/cargo 1.100.1
- Reference counts from the brief: **60 sheets** total (8mm Deepnest 5; 4mm envelope+hole nesting 28; other groups from the Python prototype).
- **Best u-nesting result: 61 sheets** total — 8 groups match the reference, **8mm beats it (4 vs 5)**, 1.5mm and 3mm are one sheet behind (4 vs 3, 6 vs 5).

All paths in this report are relative to the work folder unless absolute.

---

## TL;DR

1. **u-nesting is production-viable for this problem, but not as a one-strategy engine.** `BottomLeftFill` (BLF) with the original input order is instant (<0.3 s for every group) and matches the envelope reference on 1mm DX51D, 2mm, 4mm, 4mm Steel, 6mm, 10mm and 12mm; NFP matches 1mm S235JR (11). BLF loses on the rectangle-heavy 1.5mm (4 vs 3) and 3mm (6 vs 5) groups.
2. **NFP-guided + big-first input ordering is the standout result:** 8mm goes from reference 5 sheets (Deepnest) and BLF 10 to **4 sheets** (92/92 pieces, 0 checker violations) in **1.84 s** with a 5 s budget. The trick is ordering the 2068 mm L-flanges first so they interlock; original order needs ~5 s and yields 5 sheets. NFP original order is also the best choice for 1mm: **11 sheets** (matches reference) in 11 s.
3. **The built-in metaheuristics are not worth their wall time at these budgets.** At 15 s they all return the BLF layout on 1.5mm/3mm (floored at BLF), and wall time overshoots up to **5.9×** the requested limit on complex groups. On 8mm they are worse than NFP (7–9 sheets). On 4mm, ALNS 30 s big-first equals BLF's 28 sheets; BLF is 0.2 s.
4. **Time limit is soft, not a hard wall-clock.** Worst measured overshoot: NFP 3mm 15 s → **87.9 s**; ALNS 3mm 15 s → **76.5 s**. The multi-sheet loop splits the remaining budget into per-sheet shares and the NFP loop only checks the clock between pieces, while one piece's NFP-vs-everything computation can be expensive. Use `cancel_handle()`/an external watchdog if a real deadline matters.
5. **Part-in-hole works correctly but the multi-sheet heuristic rarely exploits it.** Only NFP-based strategies accept `allow_part_in_part`; BLF refuses it. In the full 4mm group, NFP nested 8 of the 56 parts the prototype pre-nests (all 8 are 110×110 holdplates in the two 180×180 holes of the four 10088 plates), with **4.005 mm clearance** to the cutout edge. Synthetic tests confirmed the 55×55 roundel fits the 71×71 circular hole and two holdplates fit the 180×180 holes. Nesting never reduced 4mm sheet count (best 28 uses BLF, 0 nested).
6. **Margin and spacing semantics are as documented:** `margin = 10 mm` is stock-edge clearance (plus boundary holes, if a boundary had them). Clearance to a **part's cutout** is `spacing` (4 mm at t=4), not `margin`. All checked layouts had stock-edge clearance 10.0 mm and pairwise material distance ≥ thickness.
7. **Two u-nesting 0.31.0 caveats for the app:** (a) `strip_stats.used_length` / `total_material_used` are based on the x-extent (`max_x`), not the longer y-axis, on a 1500×3000 tall sheet; compute per-sheet max-y yourself if you report consumed length. (b) `Geometry2D::with_priority` is not read by the 2D strategies; ordering must be done by input order.
8. **Reference engine confirmed:** re-running the prototype's envelope engine produced exactly 3 / 5 / 28 sheets for 1.5mm / 3mm / 4mm and 9 for 8mm. It is a portfolio of 7 MaxRects/Guillotine packers × 3 sorts with sheet merging; that is why it wins the rectangle-heavy groups. A practical Rust engine should combine a rectpack-style envelope portfolio (or a port of it) with u-nesting's NFP for interlocking shapes.

---

## 1. Environment and commands

```
rustc 1.100.1 (20ddd0171 2026-11-25)
cargo 1.100.1 (3acc79c0c 2026-11-05)
AMD Ryzen 7 5800H with Radeon Graphics (16 logical cores)
Microsoft Windows NT 10.0.19045.0
```

Crate versions resolved offline: `u-nesting 0.31.0`, `u-nesting-d2 0.31.0`, `u-nesting-core 0.31.0`, `rayon 1.12.0`, `serde 1.0.229`, `serde_json 1.0.157`.

The probe sets `CARGO_TARGET_DIR` inside the work folder (also via `.cargo/config.toml` → `target/`).

### Reproduction commands and exit codes (all run from the work folder)

```powershell
# 1. Export geometry (uses the LaserNest Python prototype; read-only)
$env:PYTHONPATH = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest'
python export_groups.py                     # exit 0, 1.9 s

# 2. Build probe (offline release)
$env:CARGO_TARGET_DIR = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\nesting-probe\target'
cargo build --release --offline             # exit 0, 1m27s first build, ~20 s incremental

# 3. Build a synthetic part-in-hole group set (optional)
python make_pip_tests.py                    # exit 0

# 4. Matrix runs (one process per group × strategy × budget × seed)
python run_bench.py --groups 8mm_S235JR --strategies blf,nfp,ga,brkga,sa,gdrr,alns `
    --times 5000,15000 --seeds 1 --threads 8 --pip auto                   # exit 0, ~2.7 min
python run_bench.py --groups 8mm_S235JR --strategies nfp --times 15000 `
    --threads 8 --pip auto --sort area-desc                              # exit 0, 4 sheets

# 5. Aggregate tables and best runs
python summarize.py                         # exit 0 -> results/best_per_group.md/.json
python make_tables.py                       # exit 0 -> results/tables.md

# 6. Independent Shapely verification of selected placements
python analyze_placements.py --group 4mm_S235JR `
    --run results/4mm_S235JR__nfp__15000ms__pip-on__t8.json               # exit 0

# 7. Confirm the prototype reference engine (read-only)
$env:PYTHONPATH = 'C:\Users\NielsLinnemann\Documents\Laser\LaserNest'
python check_reference_engine.py            # exit 0
```

Individual probe invocation example:

```powershell
target\release\nest-probe.exe --group 8mm_S235JR --strategy nfp --time-ms 5000 `
    --threads 8 --pip auto --sort area-desc `
    --out results\8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json
# stdout: group=8mm_S235JR strategy=nfp time_ms=5000 ... sheets=4 placed=92/92
#         unplaced=0 util=0.2215 wall_ms=1840 stop=completed check=0 violation(s) in 642 ms
# exit 0
```

Exit-code conventions of the probe:
- `0`: solved and `check_layout` passed (or check skipped).
- `1`: load/solve error or refused option (error JSON written to `--out`).
- `2`: bad CLI arguments.
- `3`: solved, but `check_layout` reported violations. **No run hit exit 3.**

Refusal tests were run and return exit 1 (evidence in `results/refusal_*.json`):

```
nest-probe --group test_pip_71 --strategy blf --pip on
ERROR: strategy 'blf' does not place in holes; --pip on is refused by u-nesting
nest-probe --group 8mm_S235JR --strategy separation
ERROR: solve failed: multi_sheet: strategy "separation" lays out one sheet and does not read multi_sheet; leave it out
```

100% of indexed runs (85 runs in `results/summary.json`) placed every requested piece and returned 0 `check_layout` violations. Three unindexed manual 8mm runs and two synthetic tests also placed everything with 0 violations.

---

## 2. Dataset export

`export_groups.py` uses `lasernest.layout.load_specs()` → `extract_part_geometry()` from the prototype:
- DXF cut entities on layer 0 are flattened with ≤0.02 mm chord error, snapped to 0.01 mm, polygonized, and the material region is the outer ring minus top-level cutout rings.
- Local origin is the outer **bbox minimum** `(minx, miny)`; coordinates are mm and handedness is preserved.
- Polygons are stored as `outer` and `holes` (each open ring, no repeated closing vertex) in `data/<group>.json`; part metadata (`id`, `spec`, quantity, thickness, widths, net/envelope area, `has_nested_islands`, `allow_part_in_part`) is alongside.
- `groups_index.json` holds group metadata and the fit-capable pip detail.

Group totals (from `data/groups_index.json`; area lower bound = ceil(total net area / 4.5 m²)):

| Group | Outlines | Pieces | Net area m² | Envelope area m² | Holes | Max vertices one part | Fit-capable pip outlines | Area lower bound |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1mm_DX51D+Z275 | 2 | 40 | 1.260 | 1.272 | 6 | 393 | 0 | 1 |
| 1mm_S235JR | 3 | 300 | 42.849 | 43.320 | 60 | 1540 | 0 | 10 |
| 1.5mm_S235JR | 7 | 77 | 9.677 | 9.697 | 100 | 2364 | 0 | 3 |
| 2mm_S235JR | 5 | 64 | 9.316 | 9.330 | 31 | 900 | 0 | 3 |
| 3mm_S235JR | 8 | 144 | 17.969 | 18.852 | 97 | 2584 | 0 | 4 |
| 4mm_S235JR | 30 | 417 | 83.128 | 84.554 | 424 | 5176 | 6 | 19 |
| 4mm_Steel | 1 | 16 | 0.703 | 0.705 | 1 | 102 | 0 | 1 |
| 6mm_S235JR | 5 | 128 | 1.683 | 1.760 | 16 | 342 | 0 | 1 |
| 8mm_S235JR | 6 | 92 | 3.987 | 4.042 | 62 | 950 | 0 | 1 |
| 10mm_S235JR | 1 | 24 | 0.083 | 0.089 | 1 | 103 | 0 | 1 |
| 12mm_S235JR | 1 | 24 | 0.465 | 0.468 | 1 | 132 | 0 | 1 |
| **Total** | **69** | **1326** | **171.120** | **172.894** | — | — | — | **45** |

### Part-in-part flag policy

`allow_part_in_part` is set only where a **necessary bbox test** says some other part (with `spacing` on both sides) could fit in a hole at 0°/90°:

- 4mm only, 6 outlines:
  - `10088 Bukket Topplade v. Askeudløb 2000mm` (2000×540, qty 4): two 180×180 holes; fits `10179` (110×110) and `10234` (55×55).
  - `10179 Holdeplade f. Isolatorrør` (110×110, qty 128): 71×71 centre hole; fits `10234`.
  - `10288 Bukket Plade m. Lem f. Aske 2000mm` (qty 4): two 201.4×201.4 holes; fits `10179`, `10234`.
  - `PN-010334_Bukket_Midterplade` (2432×1386, qty 2): 8 × 71×71 holes; fits `10234`.
  - `PN-010334_Sideplade_Bund_f._5MW` (2760×946, qty 2): 8 × 71×71 holes; fits `10234`.
  - `PN-010334_Sideplade_Top_Gear` (2432×706, qty 1): 16 × 71×71 holes; fits `10234`.
- **`PN-010334_Sideplade_Top_Chock` (2432×706, qty 1) is explicitly kept blocked** (`allow_part_in_part = false`) because it contains concentric nested cut islands (94 holes, 16 × 71×71 among them). Its holes were treated as unavailable, per the brief.
- All other groups' holes are tiny bolt holes (largest 150×150 in 3mm, 71×71 in 1.5mm, 41×6 in 8mm, etc.) and cannot hold any part at the required spacing. They stay normal geometry holes, but the host flag is false, so no pocket computation is done for them.
- If you enable the flag on every outline with any hole, u-nesting computes pockets for all those tiny holes too; gating on fit-capable holes avoids that overhead without changing feasible layouts.

---

## 3. u-nesting 0.31.0 API findings

Crate source read at `C:\Users\NielsLinnemann\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\u-nesting*-0.31.0`. Line references below are to the unmodified registry sources.

### 3.1 Geometry construction (verified)

```rust
let g = Geometry2D::new(id)
    .with_polygon(outer_points)          // open or closed ring accepted
    .with_hole(hole_points)              // call once per hole
    .with_quantity(qty)
    .with_rotations_deg(vec![0.0, 90.0, 180.0, 270.0])
    .with_part_in_part(allowed);         // optional
```

- `with_polygon` / `with_hole`: `u-nesting-d2/src/geometry.rs:78-89`.
- `with_quantity`: `:92`; `with_rotations_deg`: `:98-102` (degrees converted to radians internally).
- `with_part_in_part`: `:124-127` (default false).
- To allow flip you would call `.with_flip(true)`; this probe does **not** mirror material parts.
- `with_priority` exists (`:130`) but the 2D nester does not read it (grep of `nester.rs`, `ga_nesting.rs`, `alns_nesting.rs` found no use); ordering is the input order.

### 3.2 Multi-sheet support and strategy matrix

`Nester2D::solve_multi_strip(geometries, boundary)` is at `u-nesting-d2/src/nester.rs:1370-1376`; the implementation is `solve_multi_strip_reporting` at `:1392-1628`.

- It requires the strategy to read `multi_sheet` (`nester.rs:1399-1411`). `Strategy::reads_setting(TwoD, "multi_sheet")` is true for every 2D strategy **except `Separation`** (`u-nesting-core/src/solver.rs:181`).
- `places_in_holes()` (`solver.rs:141-147`) is true only for `NfpGuided`, `GeneticAlgorithm`, `Brkga`, `SimulatedAnnealing`, `Gdrr`, `Alns`. **`BottomLeftFill` and `Separation` treat holes as blocked and refuse `with_part_in_part(true)`** (`nester.rs:1296-1314`); the refusal exit 1 is measured above.
- `Separation` is single-sheet only (`nesting error: ... does not read multi_sheet`, measured exit 1). `MilpExact`/`HybridExact` need the optional `milp` feature (not built here); `ExtremePoint` is 3D-only.
- Safety cap: `max_strips = 100` (`nester.rs:1425`); our maximum was 32 sheets.
- Measured working multi-sheet strategies: **BLF, NFP-guided, GA, BRKGA, SA, GDRR, ALNS** (all placed every piece).

### 3.3 Result fields and coordinate conventions

`Placement<S>` (`u-nesting-core/src/placement.rs:15-40`):
- `geometry_id: String`, `instance: usize`, `position: Vec<f64>` (`[x, y]`), `rotation: Vec<f64>` (**radians**), `boundary_index: usize`, `mirrored: bool`, `rotation_index: Option<usize>`.
- Methods `.x()`, `.y()`, `.angle()` are conveniences over those vectors.
- In `solve_multi_strip`, placements are **global**: `position[0] += strip_index * strip_width` and `boundary_index = strip_index` (`nester.rs:1504-1518`). `strip_width = b_max[0]-b_min[0]` = 1500 here. To render/export per sheet, call `result.to_boundary_local(1500.0)` (`u-nesting-core/src/result.rs:341-361`), which subtracts `boundary_index * extent` from x.
  - Example from the 4-sheet 8mm run: `10284` instance 9 is `boundary_index=1`, raw global x=1799.0; local x=299.0. The probe JSON stores both (`x` local, `x_global` global) and sets `coordinate_frame`.
- `SolveResult` fields used: `placements`, `boundaries_used`, `utilization`, `unplaced`, `unplaced_reasons`, `total_requested`, `total_piece_area`, `total_material_used`, `strip_stats`, `stop_reason`, `generations`, `iterations`, `best_fitness`, `computation_time_ms` (`result.rs:67-132`).
- `unplaced` is **deduplicated IDs**, not instance-level (`result.rs:118-123`, `409-413`). Instance-level unplaced count = `total_requested - placements.len()`. All our runs had 0.
- `instance` is globally unique per geometry ID across sheets in multi-strip (`nester.rs:1506-1510`), and `check_layout` expects `instance < quantity`; it passed everywhere.

### 3.4 Origin, rotation and placement conventions

- Polygons are local coordinates with origin at the outer bbox min. Rotation is applied **about the local origin (0,0)**, then translation by `(x, y)`; mirroring (if ever enabled) is x→−x first. This matches `u-nesting-d2/src/check.rs:395-410` (`x' = x + vx·cos − vy·sin`, `y' = y + vx·sin + vy·cos`).
- Therefore for 90°/180°/270° placements, `(x, y)` is **not** the placed bbox min and local coordinates can go negative. Example from the best 8mm run: `10284` (local bbox 2068×289), rotation 90°, `x=299.0, y=10.0`; local rotated bbox is x∈[−289,0], y∈[0,2068], so placed bbox min = (10.0, 10.0) and max = (299.0, 2078.0). Consumers must rotate/transform the polygon (as this probe's edge check does), not use `(x, y)` as bbox min.
- Rotation distribution in the 4-sheet 8mm run: 90° × 56, 270° × 16, 0° × 20. Rounded degrees; raw `rotation` is radians. All rotations were within the allowed `{0,90,180,270}` set (checker confirmed).
- Because the stock is 1500×3000 (taller than wide), the nester works on packing axis Y (`PackingAxis::Y`: across = x, along = y), so parts advance along y. Multi-sheet offsets are still along x — hence the `to_boundary_local` conversion above.

### 3.5 Verification

- `check_layout(&geometries, &boundary, &LayoutRules { spacing, margin, multi_sheet: true }, &placements, &unplaced)` is at `u-nesting-d2/src/check.rs:269-387`; rules at `:239-248`. Docs say it expects **sheet-local coordinates** when `multi_sheet` is true (see the crate's own test at `check.rs:590-604`: `multi.to_boundary_local(width)` before `check_layout`). Our probe does exactly that.
- It checks unknown/out-of-range/repeated instances, allowed rotations, disallowed flips, `boundary_index > 0` when multi-sheet is false, boundary containment with margin, pairwise overlap/spacing on the same sheet, and unplaced consistency.
- `check_layout` is independent of the placement code except the shared boundary containment helper. It took **3 ms–2.3 s** on our groups (4mm largest: 0.8–2.3 s; 1mm: 3–8 ms; 8mm: 0.4–0.7 s). Run it off the UI thread if latency matters.
- Pairwise check is O(p²·v²) worst-case but bbox-pruned; 417 pieces over 28 sheets was fine.

### 3.6 Time-limit semantics (measured, not just documented)

README (`u-nesting-0.31.0/README.md:225-228`) says `time_limit_ms` bounds the whole solve plus the time of the bottom-left pass it is compared against. In multi-sheet mode the remaining limit is split by area into per-sheet shares (`nester.rs:1437-1466`):

```rust
let sheets_ahead = (remaining_area / sheet_area).ceil().max(1.0);
let share = (left as f64 / sheets_ahead).ceil() as u64;
```

The NFP constructive loop checks the clock only **before each piece** (`nester.rs:471-487`). One piece's IFP + NFP-vs-every-placed computation (and pocket computation when pip is enabled) can exceed a sheet's share; that overrun repeats per sheet. The same granularity affects GA/ALNS generation/iteration work. Consequences measured:

- Worst NFP overshoot: 3mm 15 s → **87.92 s** (5.86×). 1.5mm 15 s → 30.55 s (2.04×).
- Worst search overshoot: 3mm ALNS 15 s → **76.52 s** (5.10×); GA 3mm 15 s → 76.14 s (5.08×).
- 4mm searches respected the limit well: ALNS 30 s → 30.01 s; 60 s → 59.86 s; 120 s → 120.01 s; GA 30 s → 29.73 s.
- 8mm searches respected the limit: 15 s → 15.0 s.
- NFP 8mm original order at 5 s is **borderline**: one manual run completed at 4.994 s with 5 sheets; a later run hit the limit at 5.041 s and returned 9 sheets. With `area-desc` it completes at 1.84 s.
- There is a `cancel_handle()` (`nester.rs:320`) that the app can use from a watchdog thread; cancellation is also checked at the same per-piece/per-iteration boundaries, so expect up to one expensive item of overrun even then.

---

## 4. Probe implementation

`src/main.rs` (single binary `nest-probe`):

- Loads `data/<group>.json`, builds `Geometry2D` per part with outer ring, holes, quantity, `[0,90,180,270]` rotations, optional `with_part_in_part(true)` for the 6 4mm hosts.
- Boundary `Boundary2D::rectangle(1500.0, 3000.0)`; `Config::new().with_strategy(...).with_spacing(thickness).with_margin(10.0).with_time_limit(ms).with_seed(seed)`; optional population/generation/iteration/stagnation/target overrides.
- Runs `Nester2D::new(config).solve_multi_strip(&geometries, &boundary)` on a bounded rayon pool (`--threads`, default all cores) or the calling thread with `--threads 1`.
- Converts `result` to sheet-local via `to_boundary_local(1500.0)`; computes per-sheet bbox, min stock-edge clearance, used x/y extents, and placement list from the **actual transformed exterior ring** (not from raw position).
- Runs `check_layout` (unless `--no-check`) with `LayoutRules { spacing, margin, multi_sheet: true }` and records violations/time.
- Supports `--sort none|area-desc|area-asc|bbox-desc|bbox-asc` (input-order preprocessing; measured effect in §5.4).
- Writes JSON with `ok`, metrics, `edge`, `check`, `per_sheet`, `strip_stats`, and placements (`geometry_id`, `instance`, `boundary_index`, `x`, `y`, `x_global`, `y_global`, `rotation_rad`, `rotation_deg`, `mirrored`).
- Records `pip_requested`, `pip_supported`, `pip_effective_outlines`, `pip_outline_ids`, `sort_mode`, `part_order`.

`run_bench.py` drives the matrix, writes `results/<run>.json`, and aggregates `results/summary.json`/`.csv`. `summarize.py` picks the best run per group (lowest sheets → highest utilization → original order → BLF → lowest wall). `make_tables.py` regenerates `results/tables.md`. `analyze_placements.py` does the independent Shapely checks (hole containment, cutout clearance, stock-edge clearance, pairwise distance).

---

## 5. Results

### 5.1 8mm first — strategy comparison

Original input order, seed 1 for stochastic strategies, 8 threads, pip off (no 8mm hole can hold a part):

| Strategy | 5 s sheets | 5 s util | 5 s wall | 5 s stop | 15 s sheets | 15 s util | 15 s wall | 15 s stop |
|---|---:|---:|---:|---|---:|---:|---:|---|
| blf | 10 | 8.9% | 0.00 s | completed | 10 | 8.9% | 0.00 s | completed |
| nfp | 9 | 9.8% | 5.04 s | time_limit | 5 | 17.7% | 4.95 s | completed |
| ga | 8 | 11.1% | 5.01 s | time_limit | 7 | 12.7% | 15.01 s | time_limit |
| brkga | 8 | 11.1% | 5.02 s | time_limit | 7 | 12.7% | 15.02 s | time_limit |
| sa | 9 | 9.8% | 5.01 s | time_limit | 9 | 9.8% | 15.01 s | time_limit |
| gdrr | 9 | 9.8% | 5.03 s | time_limit | 8 | 11.1% | 15.02 s | time_limit |
| alns | 9 | 9.8% | 5.01 s | time_limit | 8 | 11.1% | 15.04 s | time_limit |
| **nfp + `area-desc`** | **4** | **22.2%** | **1.84 s** | completed | 4 (15 s run: 1.92 s) | 22.2% | 1.92 s | completed |

- All runs placed **92/92**, 0 `check_layout` violations.
- `area-desc` order (biggest net area first) puts the four 2068 mm L-flange families before the 290×108 arms and the 65×61 weld tabs. NFP then interlocks the L-flanges (sheet 0: 9×`10284` + 2×`10287`; sheet 1: 7×`10284` + 1×`10285` + 3×`10287`; sheet 2: 14×`10285`; sheet 3: 1×`10285` + 8×`10286` + 3×`10287`) and fills the first sheet's gaps with all 24 arms + 20 tabs.
- Per-sheet breakdown of the 4-sheet run (`8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json`):

  | Sheet | Pieces | Net area m² | Used length y (mm) | Min stock-edge clearance |
  |---:|---:|---:|---:|---:|
  | 0 | 55 | 1.4307 | 2980.0 | 10.0 |
  | 1 | 11 | 0.7695 | 2980.0 | 10.0 |
  | 2 | 14 | 0.9706 | 2327.3 | 10.0 |
  | 3 | 12 | 0.8163 | 2220.0 | 10.0 |

- The 4-sheet result is deterministic: `--threads 1` gave the same 4 sheets / 22.15% util in 1.97 s; `--threads 8` gave 1.84 s. (NFP-guided is deterministic; threads only affect internal NFP computation.)
- The 5 s and 15 s `area-desc` runs produced **bit-identical placement lists** (92 placements); the Shapely pair check on the 5 s run reports the same 181 pairs and 8.007384 mm minimum distance as the 15 s run.
- Original order NFP at 5 s is unsafe: it needs ~4.4–5.0 s to finish; one early manual run finished at 4.994 s with 5 sheets, but the indexed run with the same parameters hit the limit at 5.041 s and fell back to 9 sheets. At 15 s it completes in 4.95 s with 5 sheets. **Recommendation: use `area-desc` and a 5 s budget (or 10 s for safety); it completes in ~2 s.**
- Why NFP wins here: the L-flanges interlock (a 2068 mm arm plus a 289/290 mm end flange) so the NFP-guided placement sees the shape, while BLF/GA row and order heuristics cannot exceed the row layout floor. Deepnest's reference was 5; this is **4**, the single biggest win.

### 5.2 Other groups — best per group vs reference

`results/best_per_group.md` / `.json`, all runs with all pieces placed and 0 checker violations:

| Group | Pieces | Outlines | Area LB | Reference | Best u-nesting | Strategy / order / pip | Budget → wall | Util | Verdict |
|---|---:|---:|---:|---:|---:|---|---|---:|---|
| 1mm_DX51D+Z275 | 40 | 2 | 1 | 1 | **1** | blf / original / off | 15 s → 0.0 s | 28.0% | matches |
| 1mm_S235JR | 300 | 3 | 10 | 11 | **11** | nfp / original / off | 15 s → 11.0 s | 86.6% | matches |
| 1.5mm_S235JR | 77 | 7 | 3 | 3 | **4** | blf / original / off | 15 s → 0.2 s | 53.8% | behind +1 |
| 2mm_S235JR | 64 | 5 | 3 | 3 | **3** | blf / original / off | 15 s → 0.0 s | 69.0% | matches |
| 3mm_S235JR | 144 | 8 | 4 | 5 | **6** | blf / original / off | 15 s → 0.1 s | 66.6% | behind +1 |
| 4mm_S235JR | 417 | 30 | 19 | 28 | **28** | blf / area-desc / off | 15 s → 0.2 s | 66.0% | matches |
| 4mm_Steel | 16 | 1 | 1 | 1 | **1** | blf / original / off | 15 s → 0.0 s | 15.6% | matches |
| 6mm_S235JR | 128 | 5 | 1 | 1 | **1** | blf / original / off | 15 s → 0.0 s | 37.4% | matches |
| 8mm_S235JR | 92 | 6 | 1 | 5 | **4** | nfp / area-desc / off | 5 s → 1.8 s | 22.2% | **beats** |
| 10mm_S235JR | 24 | 1 | 1 | 1 | **1** | blf / original / off | 15 s → 0.0 s | 1.8% | matches |
| 12mm_S235JR | 24 | 1 | 1 | 1 | **1** | blf / original / off | 15 s → 0.0 s | 10.3% | matches |
| **Total** | **1326** | **69** | **45** | **60** | **61** | | | | **8 match, 1 beat, 2 behind** |

Best-run JSON paths (relative to work folder; all in `results/`):

| Group | Best run file |
|---|---|
| 1mm_DX51D+Z275 | `1mm_DX51D+Z275__blf__15000ms__pip-auto__t8.json` |
| 1mm_S235JR | `1mm_S235JR__nfp__15000ms__pip-auto__t8.json` |
| 1.5mm_S235JR | `1.5mm_S235JR__blf__15000ms__pip-auto__t8.json` |
| 2mm_S235JR | `2mm_S235JR__blf__15000ms__pip-auto__t8.json` |
| 3mm_S235JR | `3mm_S235JR__blf__15000ms__pip-auto__t8.json` |
| 4mm_S235JR | `4mm_S235JR__blf__15000ms__pip-auto__t8__sort-area-desc.json` |
| 4mm_Steel | `4mm_Steel__blf__15000ms__pip-auto__t8.json` |
| 6mm_S235JR | `6mm_S235JR__blf__15000ms__pip-auto__t8.json` |
| 8mm_S235JR | `8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json` |
| 10mm_S235JR | `10mm_S235JR__blf__15000ms__pip-auto__t8.json` |
| 12mm_S235JR | `12mm_S235JR__blf__15000ms__pip-auto__t8.json` |

Notes:
- **1mm_S235JR:** NFP original 11 sheets (86.6% util, 11.0 s, completed); NFP `area-desc` also 11 (13.7 s); BLF 18. This is the group where NFP's shape-aware placement pays off most in utilization (86.6% of 11 sheets; area lower bound 10). Only one seed/timing was tested; NFP is deterministic.
- **1.5mm/3mm:** all simple rectangle-like parts. BLF original is 4/6; GA/BRKGA/SA/GDRR/ALNS at 15 s all return exactly the BLF layout (floor) and overshoot; GA/ALNS at 60 s still return 4/6 (1.5mm GA 87.4 s, ALNS 66.1 s; 3mm ALNS 86.1 s). `area-desc`/`bbox-desc` BLF: 1.5mm 5, 3mm 6; `area-asc`/`bbox-asc`: 1.5mm 4, 3mm 7; NFP: 1.5mm 5–6, 3mm 8. No tested u-nesting configuration reached 3/5.
- **2mm:** BLF original 3 (69.0%, matches reference); NFP original 4; NFP `area-desc` 3 (10.5 s, completed). BLF is optimal in sheet count and instant.
- **4mm_Steel, 6mm, 10mm, 12mm, 1mm DX51D:** one sheet with BLF (instant); NFP also 1, but slower (44 ms–5.2 s). 4mm_Steel has one outline ×16.
- **8mm:** NFP `area-desc` 4; see §5.1.

### 5.3 Why 1.5mm and 3mm lag — reference envelope engine confirmed

`check_reference_engine.py` re-ran the prototype's `run_envelope` (read-only) with the same stock/margin/gap and hole nesting on. Results (`results/envelope_reference_check.json`):

| Group | Envelope engine sheets | prenest nested | u-nesting best | Delta |
|---|---:|---:|---:|---:|
| 1mm_DX51D+Z275 | 1 | 0 | 1 | 0 |
| 1mm_S235JR | 11 | 0 | 11 | 0 |
| 1.5mm_S235JR | **3** | 0 | 4 | +1 |
| 2mm_S235JR | 3 | 0 | 3 | 0 |
| 3mm_S235JR | **5** | 0 | 6 | +1 |
| 4mm_S235JR | 28 | 56 | 28 | 0 |
| 4mm_Steel | 1 | 0 | 1 | 0 |
| 6mm_S235JR | 1 | 0 | 1 | 0 |
| 8mm_S235JR | 9 | 0 | 4 (NFP) | −5 |
| 10mm_S235JR | 1 | 0 | 1 | 0 |
| 12mm_S235JR | 1 | 0 | 1 | 0 |
| **Total** | **64** | | **61** | |

The prototype's envelope engine is `lasernest/envelope_engine.py`: it tries 7 packers (`MaxRectsBssf/Baf/Bl/Blsf`, `GuillotineBssfSas/BlsfSas/BafSas`) × 3 sorts (`SORT_AREA`, `SORT_PERI`, `SORT_LSIDE`), picks the fewest sheets, then runs pair/triple sheet-merging passes. The reference total 60 = envelope 64 minus the 8mm improvement from Deepnest (9 → 5). So the 1.5mm/3mm gap is **not** an area or margin issue; it is the packer algorithm. u-nesting has no MaxRects/Guillotine portfolio and no sheet-merge pass; BLF fills rows greedily and `solve_multi_strip` just fills each sheet in turn. Within `solve_multi_strip` the only levers are strategy, input order and time; the app can implement its own outer loop with single-sheet `solve()` on chosen subsets if it wants sheet merging.

**Implication for LaserNest:** a hybrid Rust engine is the strongest option: port/implement the rectangular-envelope portfolio (or an equivalent MaxRects/Guillotine packer) and use u-nesting's NFP for interlocking shapes (8mm) and high-density complex parts (1mm). If the engine must be u-nesting-only, the realistic expectation is **61 sheets** on this dataset, not 60.

### 5.4 4mm part-in-hole experiment

All 4mm runs placed 417/417; all had 0 checker violations. "Nested" counts are from the independent Shapely analysis (not from u-nesting): a placement is nested when another placed part's hole polygon fully covers its material shape.

| Strategy | Order | Pip | Budget | Wall | Sheets | Util | Nested guests | Min cutout clearance | Check |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| blf | original | off | 15 s | 0.12 s | 29 | 63.7% | – | – | 0 |
| blf | area-desc | off | 15 s | 0.21 s | **28** | 66.0% | 0 | – | 0 |
| nfp | original | off | 15 s | 11.65 s | 32 | 57.7% | – | – | 0 |
| nfp | original | on | 15 s | 13.86 s | 32 | 57.7% | **8** | 4.005 mm | 0 |
| nfp | area-desc | off | 15 s | 15.02 s | 30 | 61.6% | – | – | 0 |
| nfp | area-desc | on | 15 s | 15.76 s | 31 | 59.6% | 0 | – | 0 |
| ga | area-desc | on | 30 s | 29.73 s | 30 | 61.6% | 0 | – | 0 |
| alns | area-desc | on | 30 s | 30.01 s | **28** | 66.0% | 0 | – | 0 |
| alns | original | on | 60 s | 59.86 s | 29 | 63.7% | 4 | 4.005 mm | 0 |
| alns | area-desc | on | 120 s | 120.01 s | 29 | 63.7% | 0 | – | 0 |

- **Best 4mm result is BLF with `area-desc` (or `bbox-desc`) ordering: 28 sheets, 417/417, 66.0% util, 0.21 s** — matching the reference (which uses 56 prenested parts). No part-in-hole is needed to match 28 here.
- NFP original pip-off = pip-on = 32 sheets; the only nested parts are **8 × `10179` holdplates** placed in the two 180×180 holes of all four `10088` topplates (4 hosts × 2 holes). Both clearances measured 4.004824 mm to the cutout edge.
- Big-first ordering eliminates nesting in NFP/ALNS/GA on this group: the tiny guests prefer free bottom-left positions before holes. Original order gets 8 (NFP) or 4 (ALNS 60 s); none of the runs nested the 40 × 55×55 roundels.
- Synthetic tests (`test_pip_71`, `test_pip_180`; `--pip on`, 10 s) prove the capability itself works:
  - `test_pip_71`: `10179` (110×110, 71×71 circular centre hole) + 3 × `10234` (55×55). **1 roundel nested**, clearance **4.004824 mm**, 0 violations.
  - `test_pip_180`: `10088` (two 180×180 holes) + 2 × `10179` + 3 × `10234`. **2 holdplates nested**, clearance **4.004824 mm**, 0 violations.
- So the 71×71 circular cutout is usable; the full-group heuristic simply did not choose it. Why: the NFP-guided placement picks the "best" bottom-left candidate globally; holes deep inside parts lose to free space at lower y unless the sheet is already full. The multi-sheet loop then opens new sheets rather than filling holes. There is no API to force hole-first or to set a priority that promotes pockets (`with_priority` is unused in 2D).
- The nested clearance is `spacing` (4.0 mm), **not** `margin` (10 mm): `compute_pockets` shrinks the hole by `spacing` (`u-nesting-d2/src/pocket.rs:81-83`, `120-137`). The stock edge still gets 10.0 mm. This directly answers "is margin applied to edges only or also holes?" — for a **part's cutout**, the hole clearance is `spacing`; `margin` applies to the sheet boundary (and boundary holes, if the boundary has any).
- If LaserNest wants guaranteed cutout filling, add an explicit pre-nest phase (the prototype's `prenest.py` placed 56 parts in 4mm: 16 holdplates + 40 roundels, max depth 2) or a host-first/custom placement pass. u-nesting's pockets are correct but not reliably exploited by the multi-sheet heuristic. For the 4mm group, the area saved is at most ~0.22 m² (16 × 7801 + 40 × 2281 mm²) — less than 0.05 sheet, so nesting cannot by itself reduce the sheet count below 28 unless packing of the large plates also improves.

### 5.5 Accuracy summary

- **`check_layout`:** 0 violations on all 85 indexed runs + 3 manual 8mm runs + 2 synthetic tests. Rotations, instances, boundary containment, margin, spacing, overlap and unplaced consistency all pass.
- **Stock-edge clearance:** measured min 10.0 mm on every checked run; `all_within_margin = true`. (Floating point shows 9.99999999999977–10.0; tolerance is 1e-6.)
- **Spacing:** independent Shapely pair checks on selected runs:
  - 8mm 4-sheet: 181 pairs tested, min material distance **8.007384 mm** (spacing 8.0), 0 violations.
  - 4mm 28-sheet: 620 pairs tested, min material distance **4.0 mm** (spacing 4.0), 0 violations.
  - 4mm nested pairs: clearance 4.004824 mm (spacing 4.0), 0 violations.
  - 4mm NFP pip-on original: 78 pairs tested, min distance 4.004275 mm, 0 violations; edge clearance 10.0.
- **Part-in-hole:** verified with Shapely `hole_polygon.covers(guest_material_polygon)`; counts and clearances above. The island plate `PN-010334_Sideplade_Top_Chock` was never a host (flag false, no nesting into it).
- **Full material geometry:** `check_layout` and Shapely operate on the exact outer + hole rings, not just bounding boxes.

---

## 6. Requirement-by-requirement answers

| Requirement | Result |
|---|---|
| Stock 1500×3000 mm, margin 10 mm | Used `Boundary2D::rectangle(1500, 3000)` with `margin=10.0`. All placed parts had ≥10.0 mm stock-edge clearance. |
| Part spacing = 1.0 × thickness (editable 0.5–2.0) | Tested at 1.0× (1, 1.5, 2, 3, 4, 6, 8, 10, 12 mm). All checked layouts passed `check_layout` at spacing = thickness; independent min pair distances ≥ thickness. The probe reads spacing from the exported JSON; multipliers other than 1.0 were not benchmarked. |
| Rotations 90° steps | `with_rotations_deg([0, 90, 180, 270])`; placements used 0/90/270 (and 180 where symmetric); checker accepted all. 180° is available but often equivalent for symmetric parts. |
| Holes in parts | All 424 4mm holes and all holes in other groups are passed to `with_hole`; the full material geometry is used for collision and verification. |
| Allow smaller parts inside cutouts where they fit | Supported only by NFP/GA/BRKGA/SA/GDRR/ALNS; BLF refuses. Verified in full 4mm (8 nested, NFP original order) and synthetic 71×71 / 180×180 tests. Not reliably exploited by the multi-sheet heuristic; did not reduce sheets. |
| Minimize sheets | Best tested total **61** vs reference 60. Beats 8mm (4 vs 5); matches 8 groups; behind 1.5mm (4 vs 3) and 3mm (6 vs 5). |
| Multi-sheet | `solve_multi_strip` supports BLF/NFP/GA/BRKGA/SA/GDRR/ALNS; `Separation` is single-sheet. `boundary_index` maps to sheet; x is global and must be converted. |
| Part-in-part holes treated as blocked for island plate | `PN-010334_Sideplade_Top_Chock` flag false; 0 nested into it; its 94 holes remain material cutouts. |
| No GUI/DXF | Probe only; no DXF export or GUI implemented. |

---

## 7. Recommended strategy and time budgets

### 7.1 Per-group recommendation (u-nesting-only, measured)

| Group | Recommended config | Budget | Expected sheets | Actual wall | Why |
|---|---|---|---:|---:|---|
| 1mm_DX51D+Z275 | BLF, original order | 1 s | 1 | <0.01 s | NFP also 1 at 3.7 s; unnecessary |
| 1mm_S235JR | NFP, original order | 20 s (run in background) | 11 | 11.0 s | Matches reference; NFP area-desc also 11 at 13.7 s; BLF 18 |
| 1.5mm_S235JR | BLF, original order | 1 s | 4 | 0.2 s | Reference envelope 3; consider envelope packer |
| 2mm_S235JR | BLF, original order | 1 s | 3 | <0.01 s | Optimal sheet count (area LB 3); NFP not needed |
| 3mm_S235JR | BLF, original order | 1 s | 6 | 0.1 s | Reference envelope 5; consider envelope packer |
| 4mm_S235JR | BLF, `area-desc` (or `bbox-desc`) | 1 s | 28 | 0.2 s | Matches reference 28; pip not needed (best with 0 nested) |
| 4mm_Steel | BLF, original order | 1 s | 1 | <0.01 s | — |
| 6mm_S235JR | BLF, original order | 1 s | 1 | <0.01 s | NFP also 1 at 5.2 s; unnecessary |
| 8mm_S235JR | **NFP, `area-desc`** | **5–10 s** | **4** | 1.8–1.9 s | Beats Deepnest 5 and BLF 10; original order NFP gives 5 but needs ≥10 s and is borderline at 5 s |
| 10mm_S235JR | BLF, original order | 1 s | 1 | <0.01 s | — |
| 12mm_S235JR | BLF, original order | 1 s | 1 | <0.01 s | — |

A robust cheap portfolio for the app (all groups, <1 s extra except 8mm/1mm NFP):
1. Run BLF with original order; record sheets.
2. Run BLF with `area-desc` and `bbox-desc`; keep the best (this alone turns 4mm 29 → 28 and protects other groups; note it worsens 1.5mm/2mm, hence keep original too).
3. For groups whose parts are long/interlocking (8mm) or where NFP is known to help (1mm), run NFP with original and `area-desc` and keep the best. For 8mm this gives 4; for 1mm both give 11.
4. Optionally run a `bbox-asc`/`area-asc` BLF variant; it ties original for 1.5mm/3mm (4/6) but did not improve anything in our tests.

Time budget rules:
- **BLF is effectively free** (2–206 ms solve on this dataset). Give it a 1 s cap; the cap is irrelevant to its result.
- **NFP needs enough budget to finish its greedy pass.** 8mm `area-desc` completes in ~1.9 s (5 s cap is plenty; 10 s safer). 1mm completes at 11.0 s (use 20 s cap). 2mm completes at 10.5 s (use 15 s if you use NFP at all). 4mm completes at 11.6–13.9 s (use 20–30 s), but BLF beats it. 3mm and 1.5mm NFP do not complete within 15 s and overshoot badly (88 s / 31 s); avoid NFP there or give a large budget and a hard watchdog.
- **Search strategies:** do not use them at 15–60 s for 1.5mm/3mm; they tie BLF and take 5× the budget. On 4mm, ALNS 30 s big-first ties BLF (28) within 30 s; on 8mm they are inferior to NFP. If you want metaheuristics for a hard irregular group, budget minutes, run multiple seeds (the README suggests running seeds in parallel), and enforce a hard external cancellation.
- **Hard deadline:** configure `cancel_handle()` and call `cancel()` from a watchdog after the user-facing budget; treat `time_limit_ms` as a soft target. Even cancellation only takes effect between pieces; a single NFP computation can still overrun.

### 7.2 Engine architecture recommendation

Given the target is LaserNest's Rust nesting engine with a Python prototype that already achieves 60 sheets:

1. **Short term (u-nesting-only):** implement the portfolio in §7.1 in Rust. Expected **61 sheets** on this dataset, with almost all groups solved in <1 s and only 8mm (~2 s) and 1mm (~11 s) needing real budgets. This is a solid engine and significantly faster than the Python prototype for the 8mm/1mm cases.
2. **To reach or beat 60:** add a rectangular-envelope packer portfolio (MaxRects/Guillotine, 7 packers × 3 sorts) with sheet merging, as in the prototype, or port the prototype's `envelope_engine.py`/`prenest.py` logic to Rust. The measured gap is exactly the 1.5mm (3 vs 4) and 3mm (5 vs 6) groups; the 4mm 28-sheet result is matched by BLF; 8mm is already better. A hybrid would give at most **59** sheets if it keeps u-nesting's 8mm 4-sheet result and matches the envelope on the rest (1+11+3+3+5+28+1+1+4+1+1 = 59). *(Reference 60 uses Deepnest's 5 for 8mm; replacing that with u-nesting's 4 gives 59.)*
3. **Part-in-hole:** if reliable cutout filling is required, add a pre-nest phase outside u-nesting (the prototype's `prenest.py` nests one part per hole, 56 parts in 4mm) or write a custom placement pass; do not rely on the built-in multi-sheet heuristic to fill holes. u-nesting's pocket support can still be used for correctness-checked nested layouts, but its default objective rarely chooses holes.
4. **Verification:** keep `check_layout` as an independent post-solver check. It caught nothing in our runs (which is good evidence), is fast, and is easy to call after `to_boundary_local`. Do not rely on `utilization` alone: it is placed net area / (sheets × 4.5 m²) and is correct, but `total_material_used`/`strip_stats.used_length` are x-based on tall sheets.
5. **DXF extraction:** outside the scope of this probe. The Python prototype's extraction (0.02 mm chord error, 0.01 mm snapping, hole/island logic) was used to produce the exact geometry; port it only after the nesting strategy choice is settled.

---

## 8. Limitations and caveats

1. **Time limit is soft and can overshoot badly.** See §3.6: 3mm NFP 15 s → 87.9 s; 3mm GA/ALNS 15 s → 76 s; 1.5mm NFP 15 s → 30.6 s. Multi-sheet per-sheet shares plus per-piece clock checks explain it. The app must not treat `time_limit_ms` as a hard deadline.
2. **No sheet merging / no portfolio in `solve_multi_strip`.** It fills sheets one at a time with whatever the strategy produces, then carries the remaining pieces forward. It cannot merge two under-filled sheets or repack a chosen subset (an external loop over single-sheet `solve()` could). This is the measured reason for 1.5mm/3mm losing to the prototype.
3. **Part-in-hole is heuristic-limited.** Only NFP-based strategies accept it; BLF refuses. In the full 4mm group, at most 8 parts nested (NFP original), 0 with big-first ordering, and never the 55×55 roundels, despite synthetic proof that the 71×71 hole fits one. No API to prioritise holes (`with_priority` unused in 2D). For reliable hole filling, pre-nest.
4. **`strip_stats.used_length` and `total_material_used` are x-extent based on a 1500×3000 tall sheet.** Example 8mm 4-sheet run: `strip_stats` reports `used_length` 1490 for every sheet and `total_material_used = 17.88 m²`; the actual consumed material if using the y extent is 15.76 m² (sum of max-y per sheet × 1500). `boundaries_used` and `utilization` are correct. Use your own per-sheet max-y if you report consumed strip length. Source: `nester.rs:1567-1604`.
5. **`priority` does not order 2D items.** Input order is the only ordering lever; `with_priority` is not read in the 2D nester. Sorting by area/bbox is a free preprocessing step that we measured both ways (helps 8mm NFP and 4mm BLF; hurts 1.5mm/2mm BLF; so run both and keep the best).
6. **One seed per stochastic configuration.** All stochastic runs used seed 1; 4mm ALNS varied 28/29/29 across orders/budgets, so single-run search results are noisy. Treat search comparisons as indicative, not statistically established. NFP and BLF are deterministic.
7. **Parallel feature benefit was not significant on these instances.** 8mm NFP threads 1 vs 8: same 4-sheet result (1.97 s vs 1.84 s). 8mm GA seed 1 at 15 s threads 1 vs 8: same 7 sheets and util (both time-limited at 15 s). The README's recommendation to run several seeds in parallel is likely the better use of cores. The probe uses `rayon::ThreadPoolBuilder` + `pool.install`, so thread count is controllable.
8. **`check_layout` cost** is 0.4–2.3 s on the large groups (worst 4mm ~2.3 s for the 28-sheet result; 8mm 0.4–0.7 s; 1mm 3–8 ms). Run off the UI thread. It is O(p²·v²) worst-case but bbox-pruned.
9. **`Separation`, `MilpExact`, `HybridExact`, `ExtremePoint`** are not usable for this task as built: Separation is single-sheet; MILP/hybrid require the `milp` feature (not enabled); ExtremePoint is 3D-only. 2D offers BLF, NFP, GA, BRKGA, SA, GDRR, ALNS, Separation.
10. **Spacing multiplier range 0.5–2.0 not benchmarked.** The probe uses spacing = thickness (1.0×) from the JSON; changing it requires adjusting `spacing_mm` (or a probe override, not added). The engine supports any positive spacing; the observed overshoot behavior may worsen with larger spacing (more NFP complexity). No margin other than 10 mm was tested; stock boundary holes are not used.
11. **`unplaced` is deduplicated by ID**, not instance-level; the all-placed results here avoid the ambiguity, but production reporting should use `total_requested - placements.len()` and per-cause `unplaced_reasons`.
12. **Scope:** no GUI, DXF export, or Rust DXF extraction. Polygon export relies on the existing Python prototype. The 4mm island plate's holes were deliberately blocked; no other island files were present.

---

## 9. Files

Work folder: `C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\nesting-probe`

| Path | Purpose |
|---|---|
| `REPORT.md` | This report |
| `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`, `src/main.rs` | Rust probe (`nest-probe`) |
| `target/release/nest-probe.exe` | Release binary |
| `export_groups.py` | DXF → per-group JSON export (uses LaserNest prototype) |
| `make_pip_tests.py` | Synthetic 71×71 / 180×180 hole tests |
| `run_bench.py` | Matrix runner / summary aggregator |
| `summarize.py`, `make_tables.py` | Best-per-group and markdown tables |
| `analyze_placements.py` | Shapely independent post-check |
| `analyze_holes.py` | Hole-size analysis used to set pip flags |
| `check_reference_engine.py` | Read-only re-run of prototype envelope engine |
| `prenest_details.py` | Verify the prototype prenest breakdown (40 roundels + 16 holdplates = 56) |
| `data/<group>.json` | 11 group files (outer + holes + quantity + spec + pip flag) |
| `data/groups_index.json` | Group metadata and pip candidates |
| `data/test_pip_71.json`, `data/test_pip_180.json` | Synthetic hole tests |
| `results/summary.json`, `results/summary.csv` | All 85 indexed runs (metrics, check results) |
| `results/best_per_group.md`, `results/best_per_group.json` | Best run per group with paths |
| `results/tables.md` | All tables regenerated from data |
| `results/envelope_reference_check.json` | Prototype envelope engine results (reference confirmation) |
| `results/<group>__<strategy>__<time>ms...json` | Full per-run placements + metrics + check |
| `results/analysis_*.json` | Shapely nested/clearance/pair-check results |
| `results/refusal_*.json` | BLF-pip and Separation-multi-sheet refusal evidence |
| `results/manual/` | Three unindexed manual 8mm NFP 5 s runs (thread scaling / borderline timing) |
| `logs/` | Console logs of the benchmark invocations |

---

## Appendix A — key measurements in one place

- u-nesting version: 0.31.0; features used: `d2`, `parallel`; build: offline release.
- Indexed runs: 85; all solved; all placed every piece; all 0 `check_layout` violations; max wall/limit ratio 5.861×.
- Best total: **61** vs reference **60** (area LB 45).
- 8mm best: **4 sheets**, 92/92, util **22.15%**, wall **1.840 s** (5 s cap), check 0 violations in 642 ms, Shapely min edge 10.0 mm, min pair distance 8.007 mm.
- 4mm best: **28 sheets**, 417/417, util **65.97%**, wall **206 ms** (15 s cap; BLF actually runs in 0.2 s), check 0 violations in 2.313 s, Shapely min pair distance 4.0 mm, edge 10.0 mm, nested 0.
- 4mm NFP pip-on original: 32 sheets, 417/417, util 57.73%, wall 13.857 s, completed, nested **8** (clearance 4.004824 mm), check 0.
- 1mm best: 11 sheets, 300/300, util 86.56%, wall 11.004 s, check 0.
- 4mm reference envelope: 28 sheets with **56 prenested parts**; 4mm u-nesting best matches 28 without nesting.
- 8mm reference: Deepnest 5; envelope engine 9; u-nesting NFP area-desc 4.

## Appendix B — selected raw result paths

```
results/8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json   (best 8mm: 4 sheets)
results/4mm_S235JR__blf__15000ms__pip-auto__t8__sort-area-desc.json  (best 4mm: 28 sheets)
results/4mm_S235JR__nfp__15000ms__pip-on__t8.json                    (8 nested parts, 32 sheets)
results/4mm_S235JR__alns__60000ms__pip-on__seed-1__t8.json           (4 nested parts, 29 sheets)
results/test_pip_71__nfp__pip-on.json                                (1 roundel in 71x71 hole)
results/test_pip_180__nfp__pip-on.json                               (2 holdplates in 180x180 holes)
results/analysis_test_pip_71__test_pip_71__nfp__pip-on.json
results/analysis_test_pip_180__test_pip_180__nfp__pip-on.json
results/analysis_4mm_S235JR__4mm_S235JR__nfp__15000ms__pip-on__t8.json
results/analysis_8mm_S235JR__8mm_S235JR__nfp__5000ms__pip-auto__t8__sort-area-desc.json
results/analysis_4mm_S235JR__4mm_S235JR__blf__15000ms__pip-auto__t8__sort-area-desc.json
results/envelope_reference_check.json
results/manual/manual_8mm_S235JR__nfp__5000ms__original-order__t8.json
```

*End of report.*
