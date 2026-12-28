# Verification record — LaserNest 0.2.0 (pure Rust + Iced)

Date: 2026-12-28 (Europe/Copenhagen). Build host: Windows x86_64 MSVC, 16 CPU cores, rustc 1.100.1.
Release binary: `LaserNest.exe`, **28,378,624 bytes**, SHA-256
`89392389B3EE3B536C73982A3F15F17CEEC0431DB508D483AC15C683F9B2BC42` (built 2026-12-28 21:32:42).

This revision adds **flat-pattern mirroring** (allowed by default, reflected cut geometry and
reports) and a **geometry-detected staircase-comb candidate** for repeated long L profiles. The
8 mm group now packs 24 L-flanges per sheet into two interlocked staircases with 8 mirrored flat
patterns, 46 pieces per sheet and a clean 1500 × 472 mm top strip on each sheet; the quality review
has **0** flagged sheets. The previous revision's **vector PDF report** and **closed 1500 × 3000 mm
stock outline in every sheet DXF** remain in place. Sections 1, 2, 3.2, 3.3, 4 and 7 were re-run
with this binary; the final outputs are `LaserNest_Output_20261228-214144` (automatic base) and
`LaserNest_Output_20261228-213511` (touched-up demo).

Repository note: this record describes the verification run on the build host. Generated output
packages, probe build trees, copied customer DXF files and downloaded third-party probe sources are
**not committed** to <https://github.com/nelinnemann/rustlasernest>; the curated scripts, probe
crates and evidence under `research/` are tracked and explained in `research/README.md`. The `v0.2.0`
release carries the portable app, both DXF hand-off sets, both vector PDF reports and
`SHA256SUMS.txt`.

## 1. Final automatic real-dataset run

Command:

```powershell
LaserNest.exe --source "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"
```

* Exit code **0**, wall time **57.6 s** (run_info `elapsed_s` 52.38; the 8 mm group took 44.94 s,
  of which the NestBolt candidate took 44.45 s).
* Output package: `C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-214144`
* 69 input DXFs → 1,326 pieces, 10 material/thickness groups → **55 sheets**, **69.14 % net material
  utilisation** (171.12 m² net / 247.50 m² stock), **56 parts nested in cutouts**, min part gap
  **1.000 mm**, min part-to-stock-edge distance **10.000 mm**, **8 mirrored flat patterns**.
* Per-group results (engine, gap, edge):

| Group | Sheets | Pieces | Nested | Engine | Min gap mm | Min edge mm |
|---|---:|---:|---:|---|---:|---:|
| 1 mm DX51D+Z275 | 1 | 40 | 0 | envelope | 1.000 | 10.000 |
| 1 mm S235JR | 11 | 300 | 0 | envelope | 1.000 | 10.000 |
| 1.5 mm S235JR | 3 | 77 | 0 | envelope | 1.500 | 10.000 |
| 2 mm S235JR | 3 | 64 | 0 | envelope | 2.000 | 10.000 |
| 3 mm S235JR | 5 | 144 | 0 | envelope | 3.000 | 10.000 |
| 4 mm S235JR | 27 | 433 | 56 | envelope + hole nesting | 4.000 | 10.000 |
| 6 mm S235JR | 1 | 128 | 0 | envelope | 6.000 | 10.000 |
| 8 mm S235JR | 2 | 92 | 0 | true-shape (staircase comb) | 8.000 | 10.000 |
| 10 mm S235JR | 1 | 24 | 0 | envelope | 10.000 | 10.000 |
| 12 mm S235JR | 1 | 24 | 0 | envelope | 12.000 | 10.000 |

* 8 mm group: envelope candidate 9 sheets; NestBolt candidate **2 sheets / 92 pieces** in 44.45 s
  with 1 mirrored piece (gap 8.118 mm, edge 10.080 mm, NestBolt validator valid, 0 violations,
  `parts_in_holes=0`); staircase-comb candidate **2 sheets / 92 pieces**, 46 pieces per sheet, 24
  L-flanges per sheet (12 descending + 12 ascending), **8 mirrored `10285` flanges** (4 per sheet),
  gap **8.000 mm**, edge **10.000 mm**, clean **1500 × 472 mm** top strip on each sheet. The comb
  candidate was selected on the equal-sheet tie. Its `engine_details` records the pitch (40 mm),
  48 L parts, 12 per chain, the two gap bins and the per-sheet mirrored count.
* 4 mm group: envelope candidate 27 sheets with 56 nested parts; NestBolt candidate was rejected by
  its edge-fit guard (`part spec-30 does not fit any sheet ... at the 10 mm target`), and the
  u-nesting fallback was skipped to preserve hole nesting. The envelope layout is selected.
* Geometry corrections applied in this run: `10288...` was auto-aligned by −8.29° before nesting;
  the 4 mm `Steel` file (16 pieces) was grouped as S235JR. Both are noted in the group notes.
* Output: 55 cut DXFs (one per sheet; each contains all part contours on layer `0`, mirrored parts
  as reflected outlines, plus one closed **1500 × 3000 mm stock outline** on layer `0` in the
  default cut mode), 55 sheet PNGs +
  `Summary.png`, **56-page vector** `LaserNest_Preview.pdf` (**4,859,810 bytes**, SHA-256
  `CF678F1F706AEE8AE939D789919818A10851D3A7B2355E22208BF8B091F838A0`), `packing_report.csv`,
  `sheet_summary.csv`, `summary.txt`, `run_info.json`.
* `run_info.json.export` records `dxf_files=55`, `dxf_folder="dxf"`, `stock_border="cut"`,
  `stock_border_layer="0"`, `stock_border_size_mm=[1500,3000]`, the outline description and
  `pdf_graphics="vector (SVG converted with svg2pdf; embedded Fira Sans subsets, selectable text, no raster images)"`.
* Quality review: **0 of 51** multi-sheet sheets is flagged. **32 sheets leave clean end offcuts**
  totalling **41.86 m² gross** (at least 100 mm deep/wide after the 10 mm cut allowance); full lists
  in `run_info.json.quality_review` and `summary.txt`. The 4 mm group's 11 low-use sheets all leave
  clean end offcuts (largest 1500 × 980 mm); **both** 8 mm staircase-comb sheets leave a clean
  **1500 × 472 mm** top strip (0.71 m² each), so their 44.3 % utilisation is not flagged; 10 mm
  leaves 1500 × 2840 mm (4.26 m²) and is not flagged because it is a single-sheet group.
* Settings: `allow_mirror=true`; totals report `mirrored_pieces=8`; `packing_report.csv` has a
  `Mirrored` column (8 rows `yes`, all `10285`). The 8 mm group note names the staircase comb, the
  two interlocked staircases, the 8 mirrored flat patterns and the clean top strip on every sheet;
  each 8 mm sheet page carries the comb engine note, a note that 4 flat parts are mirrored and the
  offcut summary. Preview badges for those eight pieces carry the `M` suffix.
* Nested-island warning: `PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf`; its cutouts were kept
  free of other parts and its 136 cut primitives retained in its cut DXF.
* `run_info.json` contains `"manual_touchup": []` for a run with no manual edit.

## 2. Independent Python verification (automatic base package)

Command:

```powershell
$env:PYTHONIOENCODING='utf-8'
python research\verify_output.py "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-214144" "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"
```

Result: **PASS — every check passed**. Log: `research/verify_comb.log`.

* Re-read all 55 output DXFs with ezdxf: **27,178 entities** = 27,123 part entities on layer `0`
  + **55 closed 1500 × 3000 mm stock outlines** on layer `0`. Checked counts, layers, units,
  part extents (excluding the outline), and that each outline has exactly four corners at
  `(0,0)`, `(1500,0)`, `(1500,3000)`, `(0,3000)` with zero bulge and elevation.
* Reconstructed all 1,326 placements with Shapely from `packing_report.csv` and the Python reference
  geometry. The verifier applies the same minimum-area-rectangle alignment to `10288` using the
  full-precision `orientation_correction_deg` in `run_info.json`; this is required because the old
  Python reference keeps that source file skewed.
* **Mirroring checks**: `packing_report.csv` contains the `Mirrored` column; `run_info.json` has
  `settings.allow_mirror` and `totals.mirrored_pieces`; the 8 rows marked `yes` equal the reported
  total; each mirrored placement is reconstructed as a reflection in local X, then rotation and
  translation, and its reported bbox and DXF geometry are checked like any other piece.
* `sheets=55 pieces=1326 source_files=69`, `dxf_files=55`, `dxf_stock_outlines=55`,
  `stock_border='cut'`, previews `55+Summary`, `pdf_pages=56`, `pdf_raster_images=0`,
  `nested_in_cutouts(Shapely)=56`, nested-island rows 1.
* Shapely minimum pair gap **0.9911 mm** (nominal 1.0 mm) and minimum edge **9.980 mm** (target
  10 mm), both on the 90°-compensated oblique clamp `10251`; difference within the ≤0.02 mm curve
  flattening tolerance. Rust validation measured 1.000 mm / 10.000 mm on the output polygon geometry.
* `max_report_bbox_delta=0.0200 mm`; `max_dxf_extent_violation=0.0049 mm`; 8 mm Shapely minimum gap
  **7.99 mm**, minimum edge **10.0 mm**.
* Group sheet counts from the independent report:
  `1.5mm:3, 10mm:1, 12mm:1, 1mm_DX51D:1, 1mm:11, 2mm:3, 3mm:5, 4mm:27, 6mm:1, 8mm:2`.
* **Vector PDF verification**: 56 pages; pypdf reports **0 images** and the raw file contains **0**
  `/Subtype /Image` XObjects; **112** embedded `/FontFile2` TrueType subsets; **112** `/ToUnicode`
  maps; **49,943 characters** of selectable text. The summary page contains `Nesting summary` and
  `LaserNest`; every sheet page contains its own DXF filename and `Sheet` label. The page content
  stream applies `720 0 0 1008 0 0 cm` to the 1 × 1 pt SVG form XObject. PyMuPDF rendered pages 1,
  2 and 13 at 48 dpi with dark-pixel ratios **0.1168 / 0.1244 / 0.1202** (a blank page would be
  0.0000); pages 1 and 13 were also inspected visually and match the PNG previews.
  The rasterised ink check and the page-transform assertion were added after PyMuPDF rendering
  caught a page-scaling defect during development (the form XObject was initially placed at
  0.48 pt instead of the 720 × 1008 pt page; pypdf text extraction and the image/font checks alone
  did not catch it).
* **Stock-outline modes**: `cut` is checked on all 55 sheets above. `reference` and `none` were
  checked on a 5-file / 4-sheet subset (`research/stock-border-smoke/reference` and `.../none`)
  with the same verifier: reference mode wrote **1,104 entities = 1,100 parts on layer 0 + 4 closed outlines on layer
  `STOCK`**; none mode wrote **1,100 entities and 0 outlines**. Both returned `RESULT: PASS`.
  Logs: `research/verify_stock_border_reference.log` and
  `research/verify_stock_border_none.log`. `--stock-border bogus` exits with code 2.

## 3. Manual touch-up editor (drag, snap, rotate)

### 3.1 Logic and unit coverage

The editor is implemented in `src/editor.rs` (session state) and `src/touchup.rs` (exact geometry and
snapping), with the canvas UI in `src/app.rs` and the re-export path in
`src/pipeline.rs::apply_manual_touchup`. It shares the validator's bounds tolerance (0.005 mm) and
gap tolerance (0.01 mm) and its collision convention (the full silhouette for parts with nested cut
islands).

Verified behaviour:

* An exact edge violation and an exact part-spacing violation are rejected by `check_sheet`, with
  the measured distance and required value in the message.
* Dragging to x = 31.5 mm (a 20 mm part beside a 20 mm part at 10 mm) snaps to x = 31 mm, an exact
  1.0 mm gap; the live check reports edge 10.0 mm, gap 1.0 mm, nearest part #1, and the snap label
  `1.0 mm gap to part #1`.
* The exact edge check rejects a part 4 mm from the edge; an invalid overlapping drop on a pinned
  110 × 60 mm sheet is rejected and reverted; rotation that cannot fit is rejected; valid rotations
  commit and Undo restores the previous rotation and clears the dirty flag.
* Host + nested-child parts move and rotate as one rigid group; `hit_test` selects the child in a
  host cutout when clicked.
* The exact sheet-11 scenario is a unit test: 23 × 1200 × 77 mm rows plus three vertical strips plus
  the vertical strip at x=1211, y=1211. Rotating the strip 90° finds a valid snapped position;
  dragging it above row 27 commits bounding box x=10..1210, y=1804..1881 with edge 10.0 mm and gap
  1.0 mm; the measured largest clean rectangle changes from 1201 × 1187 mm (1.43 m²) to
  1500 × 1109 mm (1.66 m²), and the clean end offcut from 1500 × 579 mm to 1500 × 1109 mm.
* `apply_manual_touchup` has an end-to-end synthetic test: it writes the cut DXF, preview PNG, PDF,
  packing report, sheet summary, `summary.txt` and `run_info.json` from the edited sheet, updates
  the group engine to `envelope + manual touch-up`, appends the audit candidate and
  `manual_touchup` entry, and refreshes the offcut group note. An overlapping edit and a part-set
  change are both rejected **before** any of those files is rewritten (the test compares the
  summary and `run_info.json` bytes before and after the rejected call).
* GUI message wiring tests cover opening the editor only on a sheet page, locking the form until
  Cancel, selecting on press, snapping on move, commit on release, and zoom anchoring under the
  pointer.
* Auto-rotate tests: a 20 × 40 vertical part dragged into a 25 mm horizontal slot is rotated 90°
  automatically and placed at a valid 1 mm gap, with the snap label starting `auto-rotated 90°`
  and `info.auto_rotation_deg = Some(90.0)`. The same drag with `auto_rotate = false` stays in
  the original orientation, is rejected, and reverts. Square parts ignore identical rotating
  frames so auto-rotate cannot shift a part that did not change footprint.
* Mirroring tests: `mirrored_transform_matches_the_nestbolt_contract` checks the local-X reflection,
  rotation and translation against the NestBolt adapter convention;
  `mirrored_placement_keeps_its_reflection_through_drag_and_rotation` proves an editor drag/rotate
  keeps a mirrored part reflected; `write_sheet_applies_mirrored_placement_geometry` reads the
  written DXF back and checks the reflected outline; and
  `mirror_setting_reaches_the_layout_config_and_is_locked_while_running` covers the GUI checkbox,
  the layout config and the lock while a run is active.

### 3.4 Performance and auto-rotate

The first release of the editor was slow because every pointer move rebuilt collision geometry for
all placements for every snap candidate, ran an exact closest-point edge search for the display
line, and redrew every part on the canvas each frame. The optimised implementation:

* builds a `CollisionIndex` (exact collision polygon and bbox per placement) and the rotated
  selection frames once at drag start (`DragSolver`), then each pointer move checks only the moved
  selection against the cached static polygons;
* uses the canvas `Cache` for the background, stock outline, all non-selected parts and their labels;
  only the selected part, the nearest outline and the dimension/gap guides are redrawn while dragging;
* computes exact closest-point display geometry on click/release instead of every move; the numeric
  gap shown in the panel remains the exact contour-check value, and the in-drag guide uses a fast
  bounding-box line labelled with that exact value;
* evaluates auto-rotation during drag only when the current orientation cannot be placed validly;
  allowed rotations are tried, identical-footprint rotations are skipped, and the nearest valid
  snapped position within 64 mm is chosen. A 25 mm penalty prefers the previous orientation so it
  does not flicker. The toolbar toggle disables it.

Benchmark (release build, real layout, `research/touchup_bench.rs`, logs
`research/touchup_bench_before.log` and `research/touchup_bench_final.log`):

| Case | Before optimisation | Final |
|---|---:|---:|
| 1 mm S235JR sheet 11 (27 parts), drag per move | 4.4 ms | **0.3 ms** |
| Same sheet, rotate 90° | 8.7 ms | **8.3 ms** |
| Worst 4 mm sheet (58 parts, selected part 2,317 vertices), drag per move | — | **1.0 ms** |
| Same part, rejected rotation (oversized in the stock) | — | 35–39 ms |
| Exact closest-point display geometry (idle/drop) | 6.7–11.3 ms per move | only on click/release (6.8–11.5 ms) |

`begin_move` / `end_move` (one click or one drop) still take 7–13 ms on the parts above because that
is when exact closest-point display geometry is computed. The canvas static-layer cache is part of
the release GUI smoke (screenshot `docs/screenshots/editor-sheet11.png`); pan and zoom change the
view transform, so the static layer is rebuilt for those frames only.

### 3.2 Release GUI smoke on the real dataset

Script: `research/editor_gui_smoke.ps1 -Apply` (release `LaserNest.exe`, full real dataset, autorun
hooks documented in README). Log: `research/editor_gui_smoke_apply.log`.

* Run finished: 55 sheets, 1,326 pieces, 56 nested, 1 warning, 56 pages; page 13 = **1 mm S235JR
  sheet 11/11** (27 pieces). Output package: `...\LaserNest_Output_20261228-213511`.
* Scripted actions use the same `EditorSession` API as the canvas: select part 20, rotate 90°, drag
  its bounding-box lower-left to (10, 1804).
* Rotation result: `bbox=[290.0, 1804.0, 1490.0, 1881.0]`, label
  `sheet edge; 1.0 mm gap to part #27` (the strip is rotated around its centre and snapped to the
  nearest valid position within the 900 mm rotation search).
* Drag result: `Committed`, `bbox=[10.0, 1804.0, 1210.0, 1881.0]`, valid, exact min edge
  **10.0 mm**, exact min gap **1.0 mm**, nearest part **#27**.
* Live scrap after the move: clean end offcut (`top`, 1500 × 1109 mm, 1.6635 m²), largest clean
  rectangle (1500 × 1109 mm, 1.6635 m²), largest clean square (1109 × 1109 mm, 1.23 m²).
* `Apply & regenerate` completed: `[lasernest-autorun] touchup-applied sheet=12 output=...`
  (sheet 12 is global sheet index 12; group-local sheet 11). Result: `RESULT: PASS`.
* Screenshot of the release GUI while applying: `docs/screenshots/editor-sheet11.png` (also shows
  the selected part, the four edge dimension lines, the nearest-part outline and gap label, and the
  live clearance/scrap panel).
* Touched-up demo package:
  `C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-213511`.
  Its **vector** `LaserNest_Preview.pdf` is 4,864,948 bytes, SHA-256
  `E1A8F2352D00A7924811E35A31811C80E20CF49AE3AAD957A810B7F340E1AAA6`.

### 3.3 Independent verification of the touched-up package

Command:

```powershell
$env:PYTHONIOENCODING='utf-8'
python research\verify_output.py "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-213511" "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"
```

Result: **PASS — every check passed**. Log: `research/verify_comb_demo.log`.

* Still 55 sheets / 1,326 pieces / 56 pages; **27,178 DXF entities** (27,123 parts + 55 closed
  stock outlines on layer `0`); counts and copies unchanged.
* Independent Shapely checks: minimum pair gap 0.9911 mm (unchanged oblique clamp), minimum edge
  9.980 mm (unchanged); 8 mm group minimum gap **7.99 mm**, minimum edge **10.0 mm** (the same
  deterministic staircase-comb layout as the base). The 8 mm group is still `true-shape (staircase
  comb)`, 2 sheets / 46 pieces per sheet / 8 mirrored, and the NestBolt candidate is still present
  in `run_info.json` as a non-selected candidate.
* Vector PDF: 56 pages, 0 raster images, 112 embedded TrueType subsets, 112 `/ToUnicode` maps,
  50,432 characters of extractable text; PyMuPDF dark-pixel ratios 0.1171 / 0.1244 / 0.1194 for
  pages 1, 2 and 13. All 55 DXFs carry one closed stock outline on layer `0`.
* Edited sheet 11: piece 20 (`10226`) at `X=10, Y=1804, rotation=180°`, size 1200 × 77 mm; group
  engine `envelope + manual touch-up`; exact group min gap 1.0 mm / edge 10.0 mm.
* Quality review: `flagged_sheets=0` of 51; `reusable_remnant_sheets=32`; clean end offcut area
  **42.65 m²** (up from 41.86 m² on the automatic base). Sheet 11's row in `sheet_summary.csv`:
  utilisation 54.88 %, no quality flag, remnant `top`, 1500 × 1109 mm, 1.6635 m², engine
  `envelope + manual touch-up`. The group note now reads `Reusable end offcuts: ... (largest
  1500 × 1109 mm on sheet 11)` followed by `Manual touch-up applied on sheet 11; package
  re-validated exactly.`
* `run_info.json.manual_touchup` contains one entry: sheet 11, global sheet 12, group
  `1mm_S235JR`, original engine `envelope`, applied 2026-12-28 21:35:16. The edited group's
  `chosen_candidate` is the appended manual candidate; the original envelope candidate remains in
  `candidates` for audit.
* `summary.txt` validation section records `Manual touch-up groups: 1 (re-validated exactly after
  editing)`.

The live panel's trade-off is deliberate: the removable full-width end offcut and largest clean
rectangle both grow, while the single largest square **anywhere** on the sheet is 1109 mm after the
move versus 1187 mm before (the old 1201 × 1187 side pocket). The editor shows both measures, so
the operator can choose between a full-width 1500 × 1109 mm offcut and a 1201 × 1187 mm pocket.

## 4. Test suite

Command: `cargo test` (log `research/test_final.log`). **101/101 passed**:

| Target | Tests | Result |
|---|---:|---|
| `src/lib.rs` | 71 | passed |
| `tests/app.rs` | 6 | passed |
| `tests/dxf_contract.rs` | 20 | passed |
| `tests/render.rs` | 3 | passed |
| `tests/staircase.rs` | 1 | passed |

The two real-corpus tests in `tests/dxf_contract.rs` and the one in `tests/staircase.rs` use the
PDMFABEXPORT dataset (`LASERNEST_SAMPLE_DIR`, defaulting to the local 2026-12-22 folder). If that
corpus is absent, those three tests print a skip message and return; the other 98 tests still run.

The new staircase tests in `src/lib.rs` cover L-role detection, rejection of plain rectangles and
short non-L parts, balanced role assignment that mirrors only the required parts, split/round-robin
distribution across sheets, a synthetic L group with a different profile and stock size that must
produce a complete comb and pass exact validation, and a non-L group that must be declined.
`tests/staircase.rs` runs the candidate on the real 8 mm corpus and asserts 2 sheets, 92 pieces, 46
pieces per sheet, 24 L-flanges per sheet (12 + 12), 8 mirrored `10285` flanges, a clean top offcut of
at least 400 mm on each sheet, and successful exact validation. The only new DXF contract test is
the mirrored-placement write/read-back check; existing DXF, renderer, app and editor tests remain
green.

The renderer tests enforce the vector-PDF contract: 0 `/Subtype /Image` XObjects, embedded
fonts with `/ToUnicode`, one form XObject per page, the `720 0 0 1008 0 0 cm` page scaling, and
byte-identical output across runs. The stock-outline tests verify a closed four-corner stock
rectangle on layer `0` (cut), layer `STOCK` (reference) or absent (none), plus exact part entity
counts and layers; a GUI unit test checks that **Save DXF set** copies only DXFs, writes
`DXF_README.txt`, and never overwrites an earlier export.

The editor work added 18 tests covering exact edge/gap rejection, exact-gap snapping, rotation search,
host+nested-child rigid movement, Undo/Reset, the real sheet-11 rotate-and-drag scenario, invalid
drop/rotation reversion, largest-empty-rectangle/square measurement, GUI editor message wiring and
zoom anchoring, canvas `Program` press/move/release/wheel event mapping, and the apply/re-export
pipeline (including fail-before-write for an invalid edit). The auto-rotate tests cover dragging
into a slot that requires rotation and the disabled path. Previously added coverage for
skew-orientation normalization, material alias
handling and remnant-aware quality review remains green.
`tests/dxf_contract.rs` independently compares all 69 real parts with the Python reference: max
bbox delta 0.0100 mm excluding the rotated 10251, max relative area delta 0.000212.

## 5. General-solver evaluation and the staircase-comb candidate

The user asked for a general solution rather than a hard-coded L-shape layout. Four general engines
were evaluated against the same real groups and independently checked, and they remain the product's
general engines: NestBolt is the primary true-shape search, u-nesting the fallback, and the envelope
packer the fast baseline. Because none of them consistently produced the interlocked two-staircase
layout for the 8 mm L group, a **geometry-detected staircase-comb candidate** was added alongside
them. It does not replace the general engines: it applies only to groups of repeated long-armed L
profiles, declines when ineligible, and is compared with the general candidates on sheet count
(winning ties).

| Group | Envelope | u-nesting NFP | NestBolt 0.6.1 | Dunnock 2.0 (not shipped) | Staircase comb | Other |
|---|---:|---:|---:|---:|---:|---|
| 8 mm | 9 | 4 (greedy NFP, ~4 s) | 2 (45 s, exact validated) | 2 fast, 4.16 s | **2** (12 + 12 L per sheet, 8 mirrored, selected) | ironnest 2 (106.7 s, no item holes); Osprey 7; Osprey/ironnest rejected for production |
| 4 mm | **27** (56 nested) | 28 (~50 s) | 27 at 9.8 mm margin (fit guard at 10 mm) | 27 fast 4.24 s; 27 balanced 42.84 s | — (not an L-profile group) | 2,000 randomized MaxRects trials still 27 |
| 1 mm | **11** | — | — | 11 fast 0.01 s | — | — |
| 1.5 / 2 / 3 mm | **3 / 3 / 5** | — | — | — | — | at net-area lower bound (3/3/5) |

* **NestBolt** is the selected general engine: pure Rust, MIT, multi-sheet, item holes, native
  part-in-hole and an independent validator. It is vendored under `vendor/nestbolt` (source archive
  SHA-256 `98f3e347a35238e5aa3124042019617a9ab7620c0cb9d1bdd468ef55268ccad9`). Its adapter passes
  `allow_mirror` through; the final 8 mm run's NestBolt candidate was valid at 2 sheets with 1
  mirrored piece (8.118 mm gap, 10.080 mm edge) but was not selected because the comb candidate also
  reached 2 sheets.
* **Dunnock** is C++17 with a C ABI, MSVC unsupported and a shared-library-only Windows build; it was
  used only as a benchmark oracle and is not shipped. Its 4 mm fast/balanced results both stayed at
  27 sheets, and its 1 mm result stayed at 11.
* **Osprey** (`bin-packing` 0.9.1) placed only 20 of 48 long L-parts on 8 mm in its contact path and
  produced 7 sheets on the full group; 4 mm was incomplete. Not adopted.
* **ironnest** 0.7.0 has no per-item holes and attempted a 38.5 GB allocation on the 4 mm group; not
  adopted. It did independently confirm 2 sheets on 8 mm with a 200-sample budget (106.7 s).
* The 4 mm group's two lowest-utilisation sheets are 56.8 %; NestBolt at 9.8 mm margin also
  produced 27 sheets, and Dunnock fast/balanced produced 27 sheets. The chosen 4 mm layout keeps the
  10 mm edge target.
* **8 mm lower bound**: with quarter-turn rotations all 48 L-legs are 2068 mm long and must run along
  the 3000 mm direction; 48 legs at the minimum 30 mm width + 8 mm gap need 48 × 38 = 1,824 mm,
  exceeding the 1480 mm usable width. At least two sheets are required; NestBolt and the staircase
  comb both reach two, and the comb is selected on the tie.
* **Staircase-comb research and candidate**: a 28-run NestBolt experiment varying seed, orientation
  set (4/8/90–270°), effort (45/90 s), `quick_start`, `warm_fraction`, `compress_fraction`, window
  and mirroring produced valid 2-sheet results but no two-chain staircase; the longest clean
  staircase run was 2–6 L pieces and mirrored placements were 0–3 of 92 pieces (0 mirrored L-flanges
  in all but two runs). The complete findings are in `research/lprobe/FINDINGS.md`, with the run
  table in `research/lprobe_out/summary_table.md`. Supplying the comb's L positions as NestBolt
  defects showed the small parts can be placed around the pattern, confirming the pattern itself was
  the missing capability. `src/staircase.rs` therefore detects L profiles from their outer contour
  (bbox aspect, material-area ratio, three occupied bbox corners with the diagonal corner empty,
  empty centre), measures leg/foot thickness from the outer ring, computes the pitch as gap +
  maximum leg thickness + 1.0 mm, balances the descending/ascending roles (mirroring only where
  needed and allowed), lays out two interlocked staircases per sheet and packs the remaining parts
  by bounding envelope into the computed gap rectangles. Every non-L part is placed by `MaxRectsBin`
  with several packer orderings; the whole result is validated by the same exact validator as the
  general engines. No part IDs, sizes or dataset names are hard-coded.
* **Mirroring dependence**: the comb mirrors 8 of the 16 `10285` flanges so the two staircases can
  use the same handed profile (12 + 12 L per sheet). With `--no-mirror` the comb declines the 8 mm
  group and NestBolt returns a valid 2-sheet layout with 0 mirrored pieces (log
  `research/8mm_nomirror_final.log`; quality review then flags one low-use sheet because that layout
  has no clean end strip on both sheets).

## 6. Edge clearance and manufacturer tolerance

The manufacturer accepts an edge gap of **5–10 mm** and prefers 10 mm. The shipped final package
uses 10 mm throughout. A separate NestBolt trial on 4 mm with a 9.8 mm margin packed all 433 pieces
into 27 sheets, measured **9.805 mm** minimum edge and **4.010 mm** number gap (`nestbolt-out-4`).
It was not used because it did not reduce the sheet count and the exact 10 mm envelope layout is
preferred. The CLI/GUI edge clearance is configurable down to the manufacturer's 5 mm minimum.

## 7. Additional release checks

* **Quick effort** on the full dataset (final build): exit 0, **62 sheets**, 61.33 % net, **7.3 s**;
  envelope-only (NestBolt and staircase comb skipped, 0 mirrored pieces). Output
  `research/out_quick_final` was independently verified: **PASS**, 62 stock outlines on layer `0`,
  27,185 DXF entities, 63-page vector PDF with 0 raster images, 126 embedded font subsets and
  54,170 characters of extractable text (ink ratios 0.1167 / 0.1244 / 0.1202). Logs:
  `research/quick_final_run.log`, `research/verify_quick_final.log`.
* **45° rotations** on the 8 mm group (`--rotations 8 --effort balanced`; earlier build before the
  staircase-comb candidate): exit 0, **2 sheets / 92 pieces**, 45.4 s, minimum gap 8.119 mm, edge
  10.066 mm, NestBolt selected. Output `research/out_8mm_rot8_final` and log
  `research/rot8_final.log` retained as evidence.
* **Thorough effort** on the 8 mm group (earlier build before the staircase-comb candidate): see
  `research/out_8mm_thorough/summary.txt` (90 s NestBolt budget path: exit 0, 2 sheets / 92 pieces,
  90.3 s, minimum gap 8.121 mm, edge 10.071 mm).
* **Release GUI smoke**: `research/release_gui_smoke.ps1` launched the final release executable,
  ran the real pipeline in the GUI, captured the window and returned `RESULT: PASS` (4 sheets /
  85 pieces / 8 nested / 1 warning, 5 preview pages; output
  `research/release-gui-smoke-source/LaserNest_Output_20261228-213556`). The capture shows the
  **Allow mirrored flat-pattern parts** checkbox, the **Stock outline in DXF** picker and the
  **DXF SHEETS** card with **Open DXF folder** / **Save DXF set…**. Capture:
  `docs/screenshots/release-gui-finished.png`.
* **Touch-up editor GUI smoke**: `research/editor_gui_smoke.ps1 -Apply` (see section 3.2) returned
  `RESULT: PASS` on the full 55-sheet dataset; capture:
  `docs/screenshots/editor-sheet11.png`. The edited output was independently verified (section 3.3).
* **Build**: `cargo build --release --bin LaserNest` completed successfully; executable is
  **28,378,624 bytes**, SHA-256 `89392389B3EE3B536C73982A3F15F17CEEC0431DB508D483AC15C683F9B2BC42`;
  PE machine `0x8664` (x86_64); no `VCRUNTIME`, `api-ms-win-crt`, `MSVCP` or `ucrtbase` strings; a
  standalone `--version` launch from a separate folder with a minimal PATH succeeded
  (`LaserNest 0.2.0`, exit 0). `--help` lists `--stock-border <cut|reference|none>`,
  `--no-mirror` and `--rotations`, among the other options.
* **Packaging**: `research/package_dist.ps1` copies the final exe, README, this verification record,
  screenshots and licences into `dist/LaserNest/`, rebuilds `dist/LaserNest-portable-win64.zip` and
  writes `dist/SHA256SUMS.txt`. It also places stable copies of both vector PDFs and both DXF
  hand-off archives in `dist/`. The extracted portable zip was launched from a separate folder with
  a minimal PATH; `LaserNest.exe --version` printed `LaserNest 0.2.0` (exit 0) and the extracted exe
  SHA-256 matched the release build.
* **Solver comparison logs**: `research/nestbolt_direct_8mm.log`,
  `research/nestbolt_direct_8mm_45.log`, `research/nestbolt_direct_4mm.log`,
  `research/dunnock_8mm_fast.log`, `research/dunnock_4mm_fast.log`,
  `research/dunnock_4mm_balanced.log`, `research/dunnock_1mm_fast.log`,
  `research/strategy_8mm_30s.log`, `research/strategy_4mm_120s.log`.
* **Dependencies/licenses**: `THIRD_PARTY_NOTICES.md` lists **492** resolved packages reachable in the
  dependency graph (normal/build, including vendored NestBolt/geo-polygonize-core/svg2pdf and pinned
  Git Sparrow); licence texts are copied for **420** packages, and **72** declare a licence without
  shipping a
  licence file in the local registry copy (listed in the notices). NestBolt's own notices are in
  `licenses/nestbolt/`. `acadrust` and `jagua-rs` are MPL-2.0 with source available from crates.io at
  their pinned versions; NestBolt is MIT and its source is vendored under `vendor/nestbolt/`.
  `svg2pdf` 0.13.0 (MIT OR Apache-2.0) is vendored under `vendor/svg2pdf/` with only the
  deterministic-ordering fix; its licence and `NOTICE` are in `licenses/crates/svg2pdf-0.13.0/`.
  `pdf-writer` is 0.12.1 (MIT OR Apache-2.0). The editor adds the `canvas` and `advanced` features
  of the already-present Iced dependency; the earlier vector-PDF revision added the svg2pdf and
  pdf-writer dependency set. This mirroring/staircase revision adds no new crates.

## 8. Caveats

* Sheet count is a strong heuristic result, not a proof of global optimality. The 8 mm two-sheet
  result meets a geometry-based lower bound; 4 mm and 1 mm counts were not reduced by the tested
  general engines, but a better packing is not ruled out mathematically. The final 8 mm layout is
  the deterministic staircase comb, so repeated runs give the same 2 sheets, 46 pieces per sheet,
  8 mirrored pieces, 8.000 mm gap, 10.000 mm edge and 1500 × 472 mm top strip. The NestBolt
  candidate still runs first and is a wall-clock search: on the final base it produced a different
  valid two-sheet layout with 1 mirrored piece, 8.118 mm gap and 10.080 mm edge; it is kept in the
  candidate list and loses the equal-sheet tie to the comb. The final overall numbers (55 sheets,
  1,326 pieces, 0 flags, 32 clean end offcuts / 41.86 m²) are therefore stable for this dataset; the
  touched-up demo differs only through the manual sheet-11 edit (42.65 m²).
* Automatic nesting still minimises sheet count; it does **not** optimise offcut shape
  automatically. The manual editor shows the clean end offcut and the largest clean rectangle and
  square, and lets the operator make the final trade-off. The sheet-11 example is in section 3.
* The quality review treats a clean full-width/full-length end strip at least 100 mm deep as reusable
  offcut and does not flag it. Only low-use multi-sheet sheets without such a strip are flagged; on
  the final data **0** sheets are flagged. The earlier interlocked 8 mm layout no longer appears:
  both staircase-comb sheets leave a clean 1500 × 472 mm strip. Flags are advisory and are not a
  proof that a different sheet count or pattern exists.
* The **staircase comb** is a specialist candidate, not a universal layout engine. It is tried only
  for L-profile groups at Balanced/Thorough effort with mirroring allowed where needed; it declines
  groups whose profiles are incompatible, whose remaining parts do not fit the computed gap
  rectangles, or whose candidate fails validation. In those cases NestBolt, u-nesting or the
  envelope layout is used as before. The small parts are packed in the gaps by bounding envelope,
  not true shape. `--no-mirror` makes the 8 mm group decline the comb and fall back to NestBolt
  (2 sheets, 0 mirrored, one low-use sheet flagged); Quick effort never runs the comb.
* **Mirroring** is on by default (`allow_mirror=true`); the 8 mm result reflects 8 of the 16 `10285`
  flanges. A mirrored flat pattern cuts as the reflected outline and validates accordingly, but a
  formed part's bend direction is reversed unless intended. Review the `Mirrored` rows, `M` badges
  and candidate `engine_details` (`mirroring_allowed`, `mirrored_pieces`) before cutting; use
  `--no-mirror` or clear the GUI checkbox to forbid reflected parts.
* Editor snapping uses part bounding boxes; exact validity is always measured on material contours
  with the validator's tolerances. A snapped position is re-checked and is never assumed valid.
  Rotation search is limited to the nearest valid snapped position within 900 mm; a rotation that
  cannot find one is rejected. Auto-rotate on drag is engaged only when the current orientation
  cannot be placed validly; it searches within 64 mm and is on by default (toolbar toggle). While
  dragging, the gap guide uses a fast bounding-box line and the numeric gap stays exact; exact
  closest-point display geometry is recomputed on release. Scrap rectangle/square recalculation is
  deferred until drop on sheets with more than 80 parts; edge and gap clearances remain live.
  Panning and zooming rebuild the cached static canvas layer; the drag and rotation path reuses it.
* `Apply & regenerate` validates everything before writing and then rewrites the run's existing
  output package in place (no new folder). A disk I/O failure during regeneration is reported but
  already-written files are not rolled back; Cancel leaves the package untouched. The editor
  changes positions/rotations only and never modifies source DXFs. It opens on the current GUI
  run's sheets; it does not load an older output package from disk.
* Curve flattening tolerance (0.02 mm) means independent reconstruction can measure slightly under
  nominal gaps/edges (0.9911 mm on the rotated clamp); the Rust validator checks the exported contour
  polygons and passes at 1.000 mm / 10.000 mm. No kerf compensation or lead-ins are applied.
* The DXF stock outline is a plain closed `LWPOLYLINE` at exactly the configured stock size
  (1500 × 3000 mm by default). In the default `cut` mode it is on layer `0`, so a cutter that cuts
  layer `0` also cuts the plate outline. Choose `reference` (layer `STOCK`) or `none` when the
  cutter supplies its own stock or should not cut the border. The outline is not kerf-offset, and
  the DXF still contains no labels, dimensions or title block. With a non-default `--stock-width` /
  `--stock-length` the outline follows the configured size.
* The PDF report is vector (paths plus embedded subset fonts, selectable/searchable text) and is
  built from the same SVG pages as the PNG previews; both remain inspection documents, not
  measurement drawings. The PNG previews are raster. The PDF is not a cutting file; use the sheet
  DXFs.
* The nested-island file `PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf` should be confirmed with
  the designer/supplier before cutting; its inner contours are still cut as loose scrap.
* NestBolt's fit guard is stricter than the exact validator for parts nearly filling the usable
  width. The 4 mm group therefore remains on the exact envelope layout, and the 9.8 mm margin trial
  is not part of the shipped package.
