# NestBolt 0.6.1 and the 8 mm S235JR L-flange "staircase" — findings

Date: 2026-12-28. Scope: `research/lprobe/` only; no changes to `src/`, `Cargo.toml`,
`vendor/`, `docs/` or existing research files. Everything below was produced by the
standalone probe crate in this folder, which builds the same NestBolt `Job` as
`src/nestbolt.rs` and calls `nestbolt_core::sheets::optimize` directly.

## TL;DR

1. **`allow_mirror = true` does not produce the user's staircase pattern.** At seed 0,
   45 s, 4 rotations the full 92-piece job is 2 sheets either way: no-mirror = 56 + 36
   pieces (53.6 % + 35.0 % util), mirror = 50 + 42 pieces (56.3 % + 32.3 % util).
   The mirror flag is honoured (mirrored placements appear and pass NestBolt's
   validator) but only **0–3 of 92 pieces** are mirrored in 45 s runs, and **0 mirrored
   L-flanges** in all but two 2-sheet runs (1 L each at `compress_fraction=0.5` and in
   the full-job `[90,270]` seed-1 run).
2. **No NestBolt option tested produced the clean staircase / balanced 24/24 L split.**
   L-flanges per sheet stay 25–35 / 13–23 for the full job and 33–35 / 13–15 for the
   long-parts-only job. The longest clean staircase run is 2–6 pieces, vs **16 and 21
   pieces** in the reference comb (`comb_proto_reference_combined.png`). Changing
   seeds (0–3), `quick_start`, `warm_fraction` (0 / 0.3), `compress_fraction` (0 / 0.5),
   Thorough 90 s, 8 rotations or restricting rotations to `[90,270]` did not change
   that. `window=1` made things much worse (4 sheets). `[0,180]` is infeasible
   (2068 mm arm > 1480 mm usable width).
3. **The staircase pattern plus all 44 small parts is feasible on 2 sheets, and
   NestBolt can complete it when the L positions are given.** With the comb
   reference's L placements as `Stock.defects` on two sheets (count = 1 each) and only
   the 44 small parts as parts, `optimize` placed **all 44 small parts on comb sheet 1**
   (valid = true, 45.1 s, 44/44). Combined layout: sheet 1 = **71 pieces (27 L + 44
   small, 56.6 % util)**, sheet 2 = **21 L (32.0 %)**; independent exact-geometry
   check: min pairwise gap 8.000 mm, min edge 10.000 mm. Preview:
   `comb_with_smalls_combined.png`. So the pattern is not blocked by the small parts
   or by NestBolt's validator; NestBolt's own unconstrained search just does not
   construct the comb from scratch at 45–90 s.
4. Mirroring is not the missing ingredient for chirality: the part set already
   contains near-mirror pairs **10284 ↔ 10285** and **10286 ↔ 10287** (symmetric
   difference of 6 737 and 9 931 mm², ~6–7 % of part area; `chirality_check.py`), and
   the comb prototype uses **zero** mirrored parts. Mirroring 10285 was never chosen
   by the search in the long-L-only job even at 90 s.

Bottom line for the product: `allow_mirror` / search options alone will not give the
reference staircase. Producing it needs a seeded/pattern-generated L layout (or a
custom placement search); NestBolt is then useful as the validator/filler for the small
parts in the residual space.

## Probe setup

- `Cargo.toml` + `src/main.rs`: standalone crate, path deps to
  `vendor/nestbolt/crates/core` and `vendor/nestbolt/crates/validator`; separate target
  dir `research/lprobe_target`; no dependency on the `lasernest` crate.
- `src/main.rs` mirrors `src/nestbolt.rs`: one `Stock` 1500 × 3000, `count: None`,
  margins 10 mm on all sides, `outline: []`, `defects: []`, `clearance = gap + 0.01 =
  8.01`, `edge_clearance = 0.005`, `Mode::All`, `Rotations::List`, `priority: 1.0`,
  `Options{seconds, seed, timing: Wall, ..Default}` plus the knobs exposed by the CLI.
  `--items`, `--rot-list` and `--defects-from` were added for the extra experiments.
- Geometry:
  - `parts_8mm_rust.json` — copy of `research/rust_8mm.json` (Rust extraction used by
    the current adapter; 6 parts, quantities 24 + 20 + 16 + 16 + 8 + 8 = 92 pieces).
  - `parts_8mm_python.json` — `python research/lprobe/dump_geometry.py` from
    `lasernest.layout.load_specs` (Python reference). For the L parts 10284–10287 the
    two outlines are effectively identical (same 54 vertices, mean area difference
    < 0.05 mm²; `research/compare_8mm_rings.py`); only the small parts differ slightly
    (e.g. 10218 outer 91 vs 95 points, 1.7 mm²). Both were run; conclusions are
    identical (`python_geom_*` rows).
- Build:
  ```powershell
  $cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
  & $cargo build --release --offline --manifest-path research\lprobe\Cargo.toml `
      --target-dir research\lprobe_target
  ```
- Single run pattern:
  ```powershell
  $exe = "research\lprobe_target\release\lprobe.exe"
  & $exe --parts research\lprobe\parts_8mm_rust.json --out research\lprobe_out\<tag>.json `
      --tag <tag> --mirror --seconds 45 --seed 0 --rotations 4
  ```
  (add `--quick-start`, `--warm-fraction`, `--compress-fraction`, `--window`,
  `--rot-list 90,270`, `--items 10284,10285,10286,10287`, `--defects-from <layout.json>`).

## Metrics used in the table

- **pieces/sheet, L/sheet, util%/sheet**: from the probe JSON. util% is net part area
  on that sheet / 4.5 m². Every complete 92-piece 2-sheet run has total net area 3.987
  m² → 44.30 % overall; only the split differs.
- **mirrored (L)**: total mirrored placements, and how many of them are L-flanges
  (10284–10287).
- **stair pairs / longest run**: for each L-flange the narrow long arm (30–31 mm wide)
  is measured at the centre of the long axis (union of the spans at the centreline, so
  bolt holes do not split the arm). Adjacent lanes sorted across the arm direction
  count as a staircase pair when lane pitch is 37–41 mm and the shift along the arm is
  25–100 mm. This is the comb/staircase geometry of `research/comb_proto.py`
  (39 mm pitch, 39 mm shift). **Comb reference: 45 pairs, longest run 21** (sheet 1:
  27 L, 25 pairs, run 16; sheet 2: 21 L, 20 pairs, run 21).
- **best clean offcut**: largest full-width top/bottom strip (width 1500) or
  full-length left/right strip (length 3000) between the 10 mm edge allowance and the
  extents of the placed parts, at least 100 mm deep — same definition as the app
  summary (e.g. `1500 × 872.5 mm`).
- wall s: wall-clock run time (budget is total run time; 90 s runs take ~88–90 s).

## Results — full 92-piece job (`parts_8mm_rust.json` unless noted)

Generated from the JSONs by `python research/lprobe/summarize_runs.py`
(also written to `research/lprobe_out/summary_table.md` and `summary.json`).

| tag | parts | items | mirror | seed | rot | s | quick | warm | comp | win | sheets | pieces/sheet | L/sheet | util%/sheet | mirrored (L) | stair pairs | longest run | best clean offcut | wall s | valid |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| baseline_rust | rust | all | False | 0 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 56+36 | 30/18 | 53.6+35.0 | 0 (0) | 13 | 3 | top 1500x815.8mm 1.22m2 | 44.3 | True |
| mirror_45s_s0 | rust | all | True | 0 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 50+42 | 35/13 | 56.3+32.3 | 1 (0) | 15 | 4 | top 1500x835.3mm 1.25m2 | 44.4 | True |
| mirror_s1_45 | rust | all | True | 1 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 57+35 | 34/14 | 59.3+29.3 | 0 (0) | 18 | 5 | top 1500x788.7mm 1.18m2 | 44.3 | True |
| mirror_s2_45 | rust | all | True | 2 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 51+41 | 33/15 | 55.7+32.9 | 1 (0) | 19 | 6 | top 1500x831.0mm 1.25m2 | 44.4 | True |
| mirror_s3_45 | rust | all | True | 3 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 58+34 | 25/23 | 50.8+37.8 | 2 (0) | 13 | 4 | top 1500x555.7mm 0.83m2 | 44.0 | True |
| nomirror_s1_45 | rust | all | False | 1 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 58+34 | 32/16 | 56.9+31.7 | 0 (0) | 13 | 4 | top 1500x812.8mm 1.22m2 | 44.4 | True |
| mirror_rot8_45 | rust | all | True | 0 | 8 | 45 | False | 0.1 | 0.25 | 12 | 2 | 55+37 | 33/15 | 55.8+32.8 | 1 (0) | 18 | 4 | top 1500x831.6mm 1.25m2 | 44.3 | True |
| nomirror_rot8_45 | rust | all | False | 0 | 8 | 45 | False | 0.1 | 0.25 | 12 | 2 | 62+30 | 29/19 | 55.3+33.3 | 0 (0) | 19 | 5 | top 1500x794.7mm 1.19m2 | 44.3 | True |
| mirror_thorough90 | rust | all | True | 0 | 4 | 90 | False | 0.1 | 0.25 | 12 | 2 | 48+44 | 35/13 | 56.8+31.8 | 2 (0) | 13 | 3 | top 1500x872.5mm 1.31m2 | 89.2 | True |
| mirror_quickstart | rust | all | True | 0 | 4 | 45 | True | 0.1 | 0.25 | 12 | 2 | 51+41 | 34/14 | 55.6+33.1 | 0 (0) | 14 | 6 | top 1500x836.5mm 1.25m2 | 44.3 | True |
| mirror_warm000 | rust | all | True | 0 | 4 | 45 | False | 0 | 0.25 | 12 | 2 | 53+39 | 30/18 | 51.9+36.7 | 0 (0) | 17 | 4 | top 1500x796.5mm 1.19m2 | 44.3 | True |
| mirror_warm030 | rust | all | True | 0 | 4 | 45 | False | 0.3 | 0.25 | 12 | 2 | 52+40 | 34/14 | 56.7+31.9 | 2 (0) | 16 | 4 | top 1500x865.6mm 1.30m2 | 44.4 | True |
| mirror_compress00 | rust | all | True | 0 | 4 | 45 | False | 0.1 | 0 | 12 | 2 | 45+47 | 35/13 | 54.6+34.0 | 0 (0) | 15 | 4 | top 1500x848.9mm 1.27m2 | 45.5 | True |
| mirror_compress50 | rust | all | True | 0 | 4 | 45 | False | 0.1 | 0.5 | 12 | 2 | 61+31 | 27/21 | 52.4+36.2 | 3 (1) | 12 | 4 | top 1500x726.4mm 1.09m2 | 44.3 | True |
| mirror_window1 | rust | all | True | 0 | 4 | 45 | False | 0.1 | 0.25 | **1** | **4** | 33+33+14+12 | 14/11/14/12 | 24.5+24.5+21.2+18.4 | 14 (4) | 14 | 6 | top 1500x873.5mm 1.31m2 | 43.6 | True |
| python_geom_nomirror | python | all | False | 0 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 58+34 | 33/15 | 58.0+30.6 | 0 (0) | 18 | 7 | top 1500x803.2mm 1.20m2 | 44.4 | True |
| python_geom_mirror | python | all | True | 0 | 4 | 45 | False | 0.1 | 0.25 | 12 | 2 | 55+37 | 31/17 | 53.2+35.4 | 0 (0) | 22 | 4 | top 1500x795.9mm 1.19m2 | 44.3 | True |
| F_mirror_rot90270_s0_45 | rust | all | True | 0 | 2 (90/270) | 45 | False | 0.1 | 0.25 | 12 | 2 | 54+38 | 32/16 | 53.7+34.9 | 1 (0) | 14 | 4 | top 1500x816.8mm 1.23m2 | 44.4 | True |
| F_mirror_rot90270_s1_45 | rust | all | True | 1 | 2 (90/270) | 45 | False | 0.1 | 0.25 | 12 | 2 | 58+34 | 31/17 | 55.2+33.4 | 2 (1) | 14 | 2 | top 1500x792.5mm 1.19m2 | 44.3 | True |
| F_mirror_rot90270_s0_90 | rust | all | True | 0 | 2 (90/270) | 90 | False | 0.1 | 0.25 | 12 | 2 | 47+45 | 35/13 | 55.9+32.7 | 0 (0) | 17 | 5 | top 1500x872.2mm 1.31m2 | 88.3 | True |
| F_nomirror_rot90270_s0_45 | rust | all | False | 0 | 2 (90/270) | 45 | False | 0.1 | 0.25 | 12 | 2 | 53+39 | 35/13 | 57.7+30.9 | 0 (0) | 20 | 8 | top 1500x834.9mm 1.25m2 | 44.4 | True |

Summary of the options (all 2-sheet full-job runs place 92/92, valid, total util 44.30 %):

- Mirror on vs off at the same seed/settings: seed 0 45 s 13→15 stair pairs / run 3→4;
  seed 1 (no-mirror rot4 13/4 vs mirror 18/5). Across 9 mirror full-job 45 s runs the
  mean was 15.4 pairs / run 4.6 vs 13.0 / 3.5 for the two no-mirror 45 s rot4 runs —
  a small, seed-noise-sized difference. The best full-job run by staircase pairs is
  `python_geom_mirror` (22 pairs, run 4); by longest run `F_nomirror_rot90270_s0_45`
  (20 pairs, run 8), which has **no mirroring**.
- L per sheet is never balanced: max. L on sheet 2 among full-job runs is 23
  (`mirror_s3_45`, 25/23, but sheet 1 util drops to 50.8 %); most are 13–18.
- Best clean end offcut among 2-sheet full-job runs: **1500 × 872.5 mm (1.31 m²)**,
  `mirror_thorough90`. Nothing reaches 1000 mm; `mirror_warm030` 865.6 mm,
  `F_mirror_rot90270_s0_90` 872.2 mm. So the reported app run's 872.9 mm offcut is
  reproduced in magnitude; no setting extends it materially.
- `quick_start` (14 pairs, run 6, 2 sheets) did not unlock a staircase; `warm_fraction`
  0 or 0.3 and `compress_fraction` 0 or 0.5 only reshuffled the per-sheet split;
  `window=1` gave **4 sheets** (do not use); 8 rotations gave 2 sheets but no better
  pattern than 4 rotations.

## Extra experiments (lead's follow-up requests)

### 1. Long-parts-only job (48 L, no Moment Arms/brackets), mirror on

| tag | rotations | seed | s | sheets | pieces/sheet | L/sheet | util%/sheet | mirrored | best clean offcut | wall s |
|---|---|---|---|---|---|---|---|---|---|---|
| L_mirror_rot90270_s0_45 | 90/270 | 0 | 45 | 2 | 33+15 | 33/15 | 51.1+22.9 | 0 | top 1500x834.0mm 1.25m2 | 43.8 |
| L_mirror_rot90270_s1_45 | 90/270 | 1 | 45 | 2 | 34+14 | 34/14 | 52.5+21.4 | 0 | top 1500x872.0mm 1.31m2 | 44.5 |
| L_mirror_rot90270_s2_45 | 90/270 | 2 | 45 | 2 | 35+13 | 35/13 | 54.1+19.9 | 0 | top 1500x872.8mm 1.31m2 | 44.4 |
| L_mirror_rot90270_s0_90 | 90/270 | 0 | 90 | 2 | 34+14 | 34/14 | 52.6+21.4 | 0 | top 1500x872.4mm 1.31m2 | 89.5 |
| L_nomirror_rot90270_s0_45 | 90/270 | 0 | 45 | 2 | 34+14 | 34/14 | 52.6+21.4 | 0 | top 1500x845.8mm 1.27m2 | 44.2 |
| L_mirror_rot4_s0_45 | 0/90/180/270 | 0 | 45 | 2 | 34+14 | 34/14 | 52.6+21.4 | 0 | top 1500x835.8mm 1.25m2 | 43.6 |
| L_mirror_rot0180_s0_45 | 0/180 | 0 | 45 | — | **failed in 0.4 s** | — | — | — | — | 0.4 |

- `[90,270]` with mirror on does **not** give two balanced chains of 24: NestBolt puts
  33–35 Ls on sheet 1 and 13–15 on sheet 2 (the dense packing on sheet 1 is its own
  mixture of 39 mm cascades and straight columns; see
  `L_mirror_rot90270_s2_45_combined.png`). Sheet 2 then has a clean top offcut of
  834–873 mm. **Zero L-flanges were mirrored** in every long-only run, at 45 s and at
  90 s, seeds 0/1/2, with `[90,270]`; the no-mirror control is the same 34/14, so
  mirroring is not what limits it.
- `[0,180]` fails immediately: `part spec-0 does not fit any sheet at its allowed
  rotations ...; more time will not help` (the 2068 mm arm cannot fit the 1480 mm usable
  width horizontally). Full log: `research/lprobe_out/L_mirror_rot0180_s0_45.log`.
- `[0,90,180,270]` long-only: 34/14, no better than `[90,270]`.

### 2. Full 92-piece job with rotations restricted to `[90,270]`

Rows `F_*` above: mirror seed 0 = 54 + 38 (32/16 L, 1 mirrored, 0 L), seed 1 = 58 + 34
(31/17 L, 2 mirrored incl. 1 L), 90 s seed 0 = 47 + 45 (35/13 L, 0 mirrored), no-mirror
seed 0 = 53 + 39 (35/13 L, 0 mirrored). All 2 sheets, valid, 44.30 % total util; none
balanced; staircase counts are 14–20 pairs with longest runs 2–8, i.e. within the
run-to-run spread of the 4-rotation runs rather than a comb-like chain. The 90 s
`[90,270]` run's offcut is 872.2 mm. No improvement from restricting rotations.

### 3. Balanced L split / 1000+ mm offcut check

- **No run reached ≥ 24 L on each sheet.** The largest minimum L count is 23
  (`mirror_s3_45`: 25/23, full job, 2 sheets), and that run's sheet 1 util is only
  50.8 % with a 555.7 mm offcut. Closest to balanced (smallest |L1 − L2|) is 25/23;
  the rest are ≥ 8 apart (e.g. 35/13, 34/14, 33/15). Long-only runs are 33–35 / 13–15.
- **No 2-sheet run leaves a clean end offcut ≥ 1000 mm**; the maximum is 1500 × 872.5
  mm (`mirror_thorough90`, full job, 1.31 m²) and 1500 × 872.8 mm in the long-only
  `L_mirror_rot90270_s2_45` (1.31 m²). `window=1` reaches 873.5 mm but uses 4 sheets.
  Your seed-0 mirror run's 872.9 mm offcut is in the same family; seed 0 at 45 s in
  this probe gave 835.3 mm, `warm_fraction=0.3` 865.6 mm, 90 s 872.5 mm.
- `quick_start` did not help: 34/14 L, 14 pairs, run 6, 2 sheets, offcut 836.5 mm.

### 4. Placing the 44 small parts into the comb residual space via `Stock.defects`

Command (using the comb reference layout `comb_proto_reference.json`, built by
`make_comb_reference.py` from `research/comb_proto.py`):

```powershell
& research\lprobe_target\release\lprobe.exe `
  --parts research\lprobe\parts_8mm_rust.json `
  --out research\lprobe_out\defects_comb_smalls.json `
  --tag defects_comb_smalls --items 10218,10227 --mirror --seconds 45 --seed 0 `
  --rot-list 0,90,180,270 `
  --defects-from research\lprobe_out\comb_proto_reference.json
```

- The probe builds **2 stocks** (ids `defect-sheet-0`, `defect-sheet-1`), each
  1500 × 3000, margins 10 mm, `count: Some(1)`, `defects` = the 27 / 21 L-flange
  polygons of that comb sheet (outer ring only, solid; the comb reference has no small
  parts). Parts = 10218 × 24 + 10227 × 20 = 44 small pieces (quantities from the DXF
  filenames; the message's "4x10218" is taken as the file's 24 — all 44 were placed).
  mirror on, rotations `[0,90,180,270]`, 45 s, seed 0.
- Result: `valid = true`, 45.1 s, **44/44 small parts placed, all on stock
  `defect-sheet-0`** (the comb's sheet 1); no small part needed on comb sheet 2.
  `sheets=1` in the JSON because NestBolt reports only the used sheet.
- Merged comb + small layout (`merge_layouts.py` → `comb_with_smalls.json`):
  - sheet 1: **71 pieces = 27 L + 44 small**, 56.6 % util;
  - sheet 2: **21 L**, 32.0 % util;
  - `verify_combined.py` (L from Python-reference geometry, small parts from
    Rust-extracted geometry; exact Shapely contours): **min pairwise gap 8.000 mm,
    min edge 10.000 mm, valid = true**; 92/92 pieces accounted for.
  - Preview: `comb_with_smalls_combined.png` (hires per sheet also present:
    `comb_with_smalls_sheet1_hires.png`, `comb_with_smalls_sheet2_hires.png`).
- So yes: the comb's residual space fits all 44 small parts on one sheet, and
  NestBolt's own validator accepts the combined layout. This proves the reference
  pattern is compatible with a 2-sheet layout for all 92 pieces; it is the
  *unconstrained* NestBolt search that does not generate the comb.

## Previews (all in `research/lprobe_out/`)

Reference / target pattern:
- `comb_proto_reference_combined.png` — the hand comb/staircase (`research/comb_proto.py`): 27 L on sheet 1, 21 L on sheet 2, 39 mm pitch chains of 16 and 21.
- `comb_with_smalls_combined.png` — comb + all 44 small parts on sheet 1 (2 sheets, 92 pieces, independent check 8.000/10.000 mm).

NestBolt results:
- `baseline_rust_combined.png` — no mirror, seed 0, 45 s (56+36 pieces; 13 stair pairs, run 3).
- `mirror_45s_s0_combined.png` — mirror, seed 0, 45 s (50+42; 15 pairs, run 4; only 1 mirrored piece, a small part).
- `mirror_s2_45_combined.png` — mirror, seed 2, 45 s (51+41; best mirror staircase count 19 pairs, run 6).
- `mirror_thorough90_combined.png` — mirror, 90 s (48+44; best clean offcut 872.5 mm; 13 pairs, run 3).
- `mirror_window1_combined.png` — `window=1` failure (4 sheets).
- `F_mirror_rot90270_s0_90_combined.png` — full job, mirror, `[90,270]`, 90 s (47+45).
- `L_mirror_rot90270_s2_45_combined.png` — long-only, mirror, `[90,270]`, seed 2 (35/13; 0 mirrored).
- `L_mirror_rot90270_s0_90_combined.png` — long-only, mirror, `[90,270]`, 90 s (34/14; 0 mirrored).
- Every layout JSON has a matching `<tag>_combined.png` / `_sheetN.png`; key runs also
  have `_hires.png` sheets (mirror_thorough90, mirror_s2_45, F_mirror_rot90270_s0_90,
  L_mirror_rot90270_s2_45, L_mirror_rot90270_s0_90, mirror_window1, comb_with_smalls,
  baseline_rust, mirror_45s_s0).

## Reproduce

```powershell
cd C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
& $cargo build --release --offline --manifest-path research\lprobe\Cargo.toml --target-dir research\lprobe_target

# full matrix (17 runs, ~15 min) and extras (11 runs, ~10 min), sequential
powershell -NoProfile -ExecutionPolicy Bypass -File research\lprobe\run_experiments.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File research\lprobe\run_experiments_extra.ps1

python research\lprobe\dump_geometry.py               # optional: Python-reference parts JSON
python research\lprobe\chirality_check.py             # 10284/10285 and 10286/10287 mirror similarity
python research\lprobe\make_comb_reference.py         # comb reference layout JSON
python research\lprobe\render_layout.py research\lprobe_out\<tag>.json --hires
python research\lprobe\summarize_runs.py              # summary_table.md + summary.json
python research\lprobe\merge_layouts.py               # comb_with_smalls.json
python research\lprobe\verify_combined.py             # independent exact-geometry check
```

Files: `research/lprobe/` (probe crate + scripts + `parts_8mm_*.json`),
`research/lprobe_out/` (per-run JSON, logs, PNGs, `summary_table.md`, `summary.json`),
`research/lprobe_target/` (separate cargo target dir).

## Caveats / notes

- Wall-clock budgets are not deterministic. All results are single runs; the 45 s
  matrix shows a spread of 12–22 staircase pairs for the same sheet count (2), so
  seed-to-seed variance is larger than any mirror effect. The 90 s runs reached the
  same 2 sheets and did not add staircase structure (13–17 pairs).
- The full-job mirror runs' 0–3 mirrored pieces are mostly Moment Arms (10218) and
  brackets (10227) — e.g. the only mirrored piece in `mirror_45s_s0` is a small part;
  L mirroring appears in only two 2-sheet runs (1 L each at `compress_fraction=0.5`
  and in `F_mirror_rot90270_s1_45`).
  The mirror candidate is used by the search, just rarely; a 4-sheet `window=1` run
  used 4 mirrored Ls, showing the flag does take effect when the packing is forced
  awkward.
- The `research/out_8mm_mirror1/` app run (6 sheets, 49/6/5/10/13/9 pieces with Ls at
  ~297 mm bbox pitch and no interlocking) is inconsistent with all 28 probe runs and
  with the later 2-sheet app run (52 pieces / 56.7 %, 872.9 mm offcut). It was
  produced while my cargo build was running on all 8 cores; treat it as a
  CPU-contention / stale-binary outlier, not as an effect of mirroring. The probe's
  mirror runs never failed to reach 2 sheets at 45–90 s.
- The comb reference is a hand prototype (`research/comb_proto.py`) with no small
  parts and no claim of being optimal; it is used here as the documented shape of the
  user's staircase. Its L geometry matches the Rust-extracted L geometry to < 0.05 mm²
  outer area (same 54 vertices), so the defect experiment is not an artifact of
  Python-vs-Rust polygonization. Only the small-part outlines differ slightly between
  the two extractions; the `python_geom_*` full-job runs show the conclusions do not
  depend on that choice.
- NestBolt's public `sheets::Options` surface is exactly the fields probed here plus
  `timing`, `time_limit`, `first_look`, `first_layout_seconds`; the inner
  `construct::Options` (`random_samples`, `free_rotations`) is not exposed through
  `sheets::optimize`. There is no API to seed `optimize` with a start layout; the
  `Stock.defects` route above is the only way to impose the comb on NestBolt without
  patching vendor code.
- Verdict on the lead's question: `allow_mirror` / seed / `quick_start` / warm /
  compress / Thorough / 8 rotations / `[90,270]` alone **do not** produce the
  staircase. `allow_mirror` is not even the lever (0–1 L-flanges mirrored in 2-sheet
  runs). A seeded/pattern-generated L layout (comb as defects or as initial
  placements) is required; once seeded, NestBolt fills all 44 small parts into the
  comb's residual space on sheet 1 and the combined 2-sheet/92-piece layout validates.
