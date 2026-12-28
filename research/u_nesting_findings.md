# u-nesting 0.31.0 multi-sheet findings (8 mm group)

Research-only; no product code left modified. App call site: `src/nesting.rs:160-168` builds `Config::new().with_strategy(...).with_spacing(...).with_margin(...).with_time_limit(...)` and calls `Nester2D::solve_multi_strip`; `src/nesting.rs:262-266` currently runs BLF then NFP (or a configured search strategy).

Roots cited below:

- **D2** = `C:\Users\NielsLinnemann\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\u-nesting-d2-0.31.0`
- **CORE** = `C:\Users\NielsLinnemann\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\u-nesting-core-0.31.0`
- **U** = `C:\Users\NielsLinnemann\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\u-nesting-0.31.0`

## TL;DR

1. **The 7–8 vs 4 result is mostly a budget/fallback bug, not a search-quality result.** `solve_multi_strip` gives each sheet a share of the whole-run clock. On the 8 mm group the total net area is 3.987 m² < 4.5 m²/sheet, so the area lower bound is **one sheet**: sheet 0 receives the **entire** budget. Every default GA/BRKGA/SA/GDRR/ALNS run hits `TimeLimit` on sheet 0; the loop then sets `budget_spent`, and **all remaining sheets are filled with plain BLF**. The 7–8-sheet layouts are NFP/GA first sheet + 5-flange 90° BLF rows on every later sheet.
2. **The search strategies optimize one sheet with a piece-count-heavy fitness.** GA/BRKGA/SA use `100 * placed/total + 10 * density`; GDRR/ALNS use `1000 * unplaced + (1 - density)`. A 65 mm tab counts as much as a 2068 mm flange. The decoders front-load all 44 small parts on sheet 0 (GA/BRKGA take ~18-19 long flanges too), leaving a long-only remainder.
3. **The “never worse than BLF/NFP” guarantee is per sheet, not whole-run.** It is applied inside each single-sheet strategy call against BLF and the greedy NFP pass on that same remaining input. It does not compare whole-run sheet count, and it is absent once the run falls back to BLF.
4. **There is no public multi-sheet search control.** `solve_multi_strip` is a fixed private loop; no API to choose sheet subsets/order, influence fallback, merge/repack sheets, or optimize sheet count directly. Config options (`seed`, `population_size`, `max_generations`, `max_iterations`, `target_utilization`, `stagnation_limit`) only alter each single-sheet run. A better general multi-sheet search requires our own outer loop around single-sheet `solve()` (or a custom NFP decoder).
5. **Tiny per-sheet search budgets fix the BLF-tail regression but do not beat NFP.** With GA `population=2, generations=0`, BRKGA `2/0`, or SA `max_iterations=1`, the 8 mm group with area-desc input order returns **4 sheets** (same as NFP area-desc) instead of 7–8. ALNS still hits the clock and returns 8.
6. **Built-in strategies cannot reproduce the hand comb** (2 sheets) as-is: every decoder places each piece at the single NFP bottom-left position. The comb uses staggered non-bottom-left positions (39 mm pitch, 90°/270° patterns). Reaching it needs a custom position-aware search (beam/k-best placements or LNS with position moves), not just another order/rotation GA inside `solve_multi_strip`.
7. **`Separation` is not a multi-sheet solution.** It is single-sheet only, refuses multi-strip, refuses `allow_part_in_part` geometries, and only shortens when the start layout places **every** piece passed to it. `run_separation` is `pub(crate)`; there is no public seeded/lower-level entry point. Measured: all 92 on a 1500×3000 sheet → 55/92, no compaction; 1500×6000 → 66/92; 1500×9000 → 92/92, 20 s, used length 7955 mm (still > 2 sheets).

---

## 1. Why the built-in searches lose to NFP

### 1.1 The multi-strip loop and the run-wide clock

`Nester2D::solve_multi_strip` / `solve_multi_strip_with_progress` → private `solve_multi_strip_reporting` (`D2/src/nester.rs:1370-1628`). It validates once, then iterates sheets. On each iteration (`D2/src/nester.rs:1432-1482`):

```text
left = if time_limit == 0 { None } else { Some(time_limit - elapsed) }
if left == Some(0) { budget_spent = true }
remaining_area = sum(g.measure() * g.quantity())          // net piece area
sheets_ahead  = ceil(remaining_area / boundary.measure()).max(1)
share         = ceil(left / sheets_ahead)
sheet_nester  = if budget_spent { constructive_fill() }   // no limit, strategy = BLF
                else             { self.with_time_limit(share) }
whole_budget  = share >= left
result = sheet_nester.run_strategy_reporting(remaining, boundary)
if whole_budget && result.stop_reason == TimeLimit { budget_spent = true }
```

- `constructive_fill()` is **`Strategy::BottomLeftFill`, `time_limit_ms = 0`**, i.e. unbounded BLF (`D2/src/nester.rs:303-316`).
- The time limit is run-wide, not per sheet; shares are divided by the *area lower bound* of sheets still ahead (`D2/src/nester.rs:1443-1466`).
- The search budget inside a strategy is the whole of `time_limit_ms` (`D2/src/nester.rs:660-674`); GA/BRKGA/SA/GDRR/ALNS each first spend part of it on a greedy NFP start (`greedy_start`, `D2/src/nester.rs:676-698`), and the search gets what is left.
- On the 8 mm group: total net area **3.987 m²** (research report table; 92 pieces) and `Boundary2D::rectangle(1500,3000).measure()` = **4.5 m²**. Therefore `sheets_ahead = ceil(3.987/4.5) = 1`, `share = left = the full run budget`, and `whole_budget = true` on sheet 0.
- The default search budgets are large: GA/BRKGA pop 30, 50 generations (`D2/src/nester.rs:37-45`, `340-374`); SA 500 iterations (`:793`); GDRR/ALNS 1000 iterations (`:377-405`). At 92 pieces they do not finish in 15–30 s, so they stop with `StopReason::TimeLimit` on sheet 0. `budget_spent` becomes true and every later sheet is BLF.

This exactly matches the measured layouts:

| 30 s run (seed 1, original order; `research/strategy_8mm_30s.log`) | sheets | per-sheet piece counts |
|---|---:|---|
| `nfp` | **4** | `{0:53, 1:12, 2:14, 3:13}` |
| `ga` | 7 | `{0:63, 1:5, 2:5, 3:5, 4:5, 5:6, 6:3}` |
| `brkga` | 7 | `{0:63, 1:5, 2:5, 3:5, 4:5, 5:7, 6:2}` |
| `sa` | 8 | `{0:56, 1:5, 2:5, 3:5, 4:5, 5:5, 6:7, 7:4}` |
| `gdrr` | 7 | `{0:60, 1:5, 2:5, 3:5, 4:5, 5:7, 6:5}` |
| `alns` | 8 | `{0:55, 1:5, 2:5, 3:5, 4:5, 5:5, 6:6, 7:6}` |

The 15 s original-order result files show the same pattern in detail (`research/nesting-probe/results/8mm_S235JR__ga__15000ms__pip-auto__seed-1__t8.json`):

- GA sheet 0: 62 pieces = **10284×3 + 10285×7 + 10286×2 + 10287×6 = 18 long L-flanges**, plus **all 24 arms (10218) and all 20 tabs (10227)**.
- GA sheets 1–6: 5, 5, 5, 5, 6, 4 long pieces; rotations are **all 90°**; these are BLF rows, not interlocking layouts.
- NFP area-desc sheet 0: 55 pieces = 11 long L-flanges + all 24 arms + all 20 tabs; sheets 1–3: 11, 14, 12 long pieces with mixed 90°/270° interlocking.

So: sheet 0 consumes all small parts and some long pieces; the BLF tail can fit only about five long L-flanges per sheet. NFP keeps going with shape-aware placement and fits 11–14 long pieces per sheet.

`budget_spent` is also entered immediately if `left == 0` before a sheet; with `max_strips = 100` safety cap (`D2/src/nester.rs:1425`).

### 1.2 What each search actually optimizes

All of these are **single-sheet** optimizers over all remaining pieces. They differ in representation/neighbourhood, but none has a global sheet-count, remainder-quality, or “total material” term.

**GA / BRKGA / SA**

- Chromosome/solution is a permutation of **instances** plus a per-instance rotation (and mirror gene), total instances = all remaining pieces (`D2/src/ga_nesting.rs:26-95`, `299-317`; `D2/src/brkga_nesting.rs:200-268`; `D2/src/sa_nesting.rs:158-191`). Identical copies are distinct genes.
- Decode places instances in the encoded order, each at its encoded rotation, greedily at the **single best NFP bottom-left placement**; if no placement fits, that instance is skipped and decoding continues (`GA:363-505`; `BRKGA:205-363`; `SA:137-286`). There is no position search, backtracking, or “try another corner”.
- Fitness (`D2/src/ga_nesting.rs:516-522`, `brkga_nesting.rs:393-399`, `sa_nesting.rs:348-354`):
  `nesting_fitness(placed, total, density) = 100 * placed/total + 10 * density`
  (`D2/src/placement_utils.rs:414-432`), where `density = placed_area / (used_length * cross_extent)` from the sheet start (`layout_density`, `:385-412`).
  One placed piece is worth `100/total`; for 92 pieces that is ~1.09, while density ranges 0–10. The objective is count-first but density can move it; regardless, a small part is worth the same count as a long flange.
- They seed the population with the greedy NFP layout when it completes (`seed_genes`, `placement_utils.rs:330-364`; GA `ga_nesting.rs:524-537`; BRKGA `initial_population`; SA `initial_solution`), and `not_worse_than_baselines` later floors the result at the better of BLF and greedy NFP on that sheet.

**GDRR / ALNS**

- Solutions are one-sheet layouts with a `placed`/`unplaced` list; destroy/repair rebuilds one sheet using NFP bottom-left insertion (`D2/src/gdrr_nesting.rs:357-418`, `alns_nesting.rs:571-608`), initial solution is area-desc NFP (`gdrr_nesting.rs:424+`, `alns_nesting.rs:449-456`).
- Fitness is **lower is better**: `1000 * unplaced.len() + (1 - density)` (`gdrr_nesting.rs:91-127`, `alns_nesting.rs:93-108`). One unplaced piece outweighs any density difference, so this is strictly count-first, independent of piece area.
- Neither takes a global multi-sheet score; they stop based on their own iteration/time budgets. `max_iterations` is read by both; `target_utilization` and `stagnation_limit` are not read by GDRR/ALNS (`CORE/src/solver.rs:177-206`).

**NFP / BLF**

- NFP is a deterministic greedy single pass: for each geometry, each instance, try all allowed rotations and keep the earliest valid placement (`D2/src/nester.rs:427-615`; candidate choice at `:489-547`). It is fast enough on the 8 mm group (4 sheets in ~2 s for area-desc, ~5 s original) to finish all sheets within the clock, so the multi-strip loop never enters the BLF fallback.
- BLF is a row packer (`D2/src/nester.rs:1017-1278`) that treats shapes by AABB; on the long 8 mm flanges it packs ~5 per sheet.

**Consequence:** choices that maximize pieces *on the current sheet* can leave a remainder that is expensive on later sheets. The first-sheet layout is not evaluated by what the rest of the run costs. The hand comb exists because the long pieces themselves need a different arrangement, which these decoders cannot express.

### 1.3 Is the NFP baseline guarantee per-sheet or whole-run?

**Per sheet.** `not_worse_than_baselines` (`D2/src/nester.rs:622-650`) compares a metaheuristic result with:
- fresh `bottom_left_fill(geometries, boundary)` for the same sheet, and
- the `greedy` result from `greedy_start` — the NFP greedy pass for the same sheet and same remaining input.

The comparator is `solution_quality` (`D2/src/nester.rs:103-152`): `(placed_count, strip_length)`; more placed pieces wins, ties go to shorter strip length. It is invoked inside each strategy's single-sheet method (`GA:732`, `BRKGA:764`, `SA:814`, `GDRR:838`, `ALNS:870`, `separation:885-890`). It is **not** applied at the `solve_multi_strip` level, and once `budget_spent` is true the loop directly runs `constructive_fill()` (BLF) with no NFP floor.

The README states the guarantee as “on the same input” and “greedy NFP whenever that pass completes within the time limit” (`U/README.md:213-232`). In multi-strip the “same input” is the remaining set for one sheet. Therefore:

- It protects against a search returning fewer pieces *on a sheet* than BLF/NFP on that same sheet.
- It does **not** protect total sheet count: a first sheet with more pieces can leave a worse remainder; and the BLF fallback on later sheets is not compared with NFP at all.
- The measured 7–8-sheet results are consistent with this: the first search sheet has 61–63 pieces and beats both baselines on that sheet, while the BLF tail loses the run.

### 1.4 Measured mitigation: keep the per-sheet search within its own budget

A temporary probe (built as an example, then removed; 8 mm group, seed 1, area-desc input order) shows the fallback is the dominant cause:

| Configuration (time limit 10 s unless noted) | sheets | per-sheet counts | wall | stop |
|---|---:|---|---:|---|
| NFP (baseline) | 4 | 55, 12, 14, 11 | 2.0 s | completed |
| GA `population=2, generations=0` | **4** | 57, 13, 11, 11 | 3.6 s | iteration_limit |
| GA `population=2, generations=5` (15 s limit) | **4** | 57, 13, 11, 11 | 3.5 s | iteration_limit |
| BRKGA `population=2, generations=0` | **4** | 59, 11, 12, 10 | 3.6 s | iteration_limit |
| SA `max_iterations=1` | **4** | 55, 12, 14, 11 | 4.7 s | iteration_limit |
| GDRR `max_iterations=1` | 5 | 55, 12, 9, 12, 4 | 7.4 s | iteration_limit |
| ALNS `max_iterations=1` | 8 | 55, 5, 5, 5, 5, 5, 6, 6 | 10.0 s | time_limit |
| GA `population=2, generations=0`, original order | 5 | 58, 12, 11, 9, 2 | 5.6 s | iteration_limit |

Why this works: GA/BRKGA/SA end on `IterationLimit`/generation budget **before** the shared clock is exhausted, so `budget_spent` stays false and each sheet still gets a real search (and the NFP greedy floor). ALNS's calibration/one iteration still consumes the 10 s clock on this instance, so it still triggers the BLF tail. Note also that if the greedy NFP pass itself hits `TimeLimit`, `whole_budget` still sets `budget_spent`; merely making the metaheuristic budget small is not a robust fix for every group. This is a useful emergency mitigation, not the answer to reaching 2 sheets.

`Config::with_max_generations(0)` is legal and evaluates the initial population only; `population_size` must be ≥2; `max_iterations` must be ≥1 (`CORE/src/solver.rs:308-372`, `401-511`).

---

## 2. Public API / configuration inventory

### 2.1 Entry points

| API | Scope | Notes |
|---|---|---|
| `Nester2D::solve(&geometries, &boundary)` | **one sheet** | via `u_nesting::Solver` trait (`D2/src/nester.rs:1678-1684`; trait `CORE/src/solver.rs:627-653`). Validates, runs any strategy, filters placements, records unplaced, sets `total_requested` (`nester.rs:1635-1670`). `Config::time_limit_ms` is the single-sheet budget here. |
| `Nester2D::solve_with_progress` | one sheet | observation only. |
| `Nester2D::solve_multi_strip` | fixed multi-sheet loop | `D2/src/nester.rs:1370-1376`; private loop `:1392-1628`. No hook to choose subsets, change fallback, merge sheets, or score globally. |
| `Nester2D::solve_multi_strip_with_progress` | fixed multi-sheet loop | callback observes each sheet run; cannot alter it. |
| `Nester2D::validate` | public validation | `nester.rs:1290-1323`. |
| `Nester2D::cancel_handle()` / `Solver::cancel` | cancellation | `nester.rs:320-322`; shared `Arc<AtomicBool>` with time-limit clones. Checks only between pieces/iterations; overshoot possible. |
| Lower-level single-sheet runners | one sheet | `ga_nesting::run_ga_nesting` (`D2/src/ga_nesting.rs:563-582`), `brkga_nesting::run_brkga_nesting` (`:420-435`), `sa_nesting::run_sa_nesting` (`:393-410`) are public and accept **`seed_layout: Option<&[Placement<f64>]>`**; `run_gdrr_nesting` (`:685`) and `run_alns_nesting` (`:630`) are public but do not take a seed layout. All still use the same one-sheet fitness/NFP-bottom-left decoder; calling them bypasses Nester2D's validation/filter/floor unless you reproduce it. |
| `separation::run_separation` | one sheet | **`pub(crate)`** (`D2/src/separation.rs:732`); `SeparationConfig` is public (`:82-98`) but there is no public function taking it. `can_shorten` is also `pub(crate)` (`:102`). Only entry is `Strategy::Separation` through `solve`/`solve_multi_strip`. |

### 2.2 Config knobs (`CORE/src/solver.rs:290-393`; builders `:439-511`)

| Setting | Read by | Effect in multi-strip | Useful for global search? |
|---|---|---|---|
| `strategy`, `spacing`, `margin`, `time_limit_ms` | all | per-sheet run, except `time_limit_ms` is split by the multi-strip loop | no global control |
| `seed` | GA, BRKGA, SA, GDRR, ALNS, Separation, HybridExact | per-sheet stochastic run; reproducible only when the run ends on its own budget, **not** when cut short by the clock (`CORE/src/solver.rs:360-372`) | helps reproducibility, not objective |
| `target_utilization` | GA, BRKGA, SA, Separation only (`solver.rs:171-173`, `198-203`) | GA/BRKGA/SA turn it into `target_fitness = nesting_fitness(1,1,target) = 100 + 10*target` (`nester.rs:652-658`); it can only be reached when **all** pieces fit and density ≥ target. GDRR/ALNS ignore it. Separation uses it as `target_density` (`nester.rs:891-897`). | **not** a multi-sheet or per-sheet utilization target; usually unreachable for multi-sheet demand |
| `population_size`, `max_generations` | GA, BRKGA | per-sheet only; defaults 30/50 | only for shrinking each search to avoid budget exhaustion |
| `max_iterations` | SA, GDRR, ALNS, Separation, HybridExact | per-sheet only | same |
| `stagnation_limit` | GA, BRKGA, SA, Separation | per-sheet only | same |
| `multi_sheet` | all 2D strategies **except Separation** (`CORE/src/solver.rs:181`) | there is no `multi_sheet` field in `Config`; it is a solver method choice in Rust. `solve_multi_strip` also refuses a strategy that does not read it (`nester.rs:1399-1411`) | no |
| `with_part_in_part` (Geometry2D) | NFP, GA, BRKGA, SA, GDRR, ALNS (`solver.rs:136-147`) | BLF and Separation **refuse** geometries with the flag set (`nester.rs:1296-1314`); BLF fallback (`constructive_fill`) ignores pockets, so a pip run that spends its budget loses hole-nesting capability on later sheets | not a search control |

Additional API facts:

- `Geometry2D::with_priority` exists (`D2/src/geometry.rs:37-38`, `129-132`) but no 2D strategy reads `priority()`; input order is the only ordering lever (confirmed by grep of `D2/src`). 
- Multi-strip positions are **global** in x (`position[0] += strip_index * strip_width`, `boundary_index = strip_index`; `nester.rs:1504-1518`); `result.to_boundary_local(stock_width)` converts back (`CORE/src/result.rs:341-361`). A single-sheet `solve` result is already sheet-local.
- `solve_multi_strip` reports `utilization = total piece area / (sheets * sheet area)` (`nester.rs:1617-1624`), not the objective.
- `strip_stats.used_length` / `total_material_used` are x-extent based, not y-length on the tall 1500×3000 sheet (`nester.rs:1567-1604`); compute used length along the packing axis yourself if reporting it.
- `NfpCache`, `PlacedGeometry`, and most `nfp` functions are public (`D2/src/lib.rs:63-80`; signatures at `nfp.rs:220,244,308,327,385,407,423,1053,1073,1152,1213,1483,1541,1553,1665,1677,1689,1703`). Only `placement_utils::nfps_against_placed` is `pub(crate)` (`placement_utils.rs:80-138`); a custom decoder must reproduce that ~50-line helper from public `compute_nfp_mirrored` / `NfpCache` / `offset_nfp` / `translate_nfp` / `rotate_nfp`.

### 2.3 Conclusion for API use

A better **general multi-sheet** search must be implemented outside `solve_multi_strip`:

- Keep `Nester2D::solve_multi_strip` with NFP only as a baseline/candidate generator, or
- Write an outer loop that calls `Nester2D::solve(&remaining, &boundary)` per sheet, controls the ordering/subsets/budgets, and scores complete runs globally, or
- Write a custom NFP decoder/search for sequence + rotation + placement using the public `d2::nfp` primitive layer.

No existing config can make the built-in search optimize total sheets, choose a better remainder, or avoid the BLF tail while retaining arbitrary search time. `target_utilization`, `max_generations`, `seed`, `part_in_part`, etc. are all single-sheet run knobs.

---

## 3. Caveats with many identical pieces, long pieces, and Separation

### 3.1 Many identical pieces

- GA/BRKGA/SA expand every geometry quantity into separate instance genes (`ga_nesting.rs:299-317`; `brkga_nesting.rs:382-391`; `sa_nesting.rs:158-191`). For 48 identical flanges the permutation has 48 interchangeable genes, and a swap/crossover between two identical copies produces the same layout. The search wastes evaluations in a huge symmetric space.
- The chromosome length is the total number of pieces (92), so each generation = 30 full decodes of up to 92 NFP placements; default 50 generations is 1500 decodes on sheet 0. On the 8 mm group this is why the default run hits the clock and triggers the BLF tail.
- There is no count-level/block representation, no duplicate-copy canonicalisation, and no per-family rotation pattern gene. A 90°/270° interleaving that repeats per family is not represented compactly; GA/SA mutate one instance at a time (e.g., `ga_nesting.rs:167-176`, `210-224`; SA operators at `sa_nesting.rs:332-346`).
- `layout_order` tie-breaking by instance etc. is deterministic, but symmetry remains (`placement_utils.rs:291-314`).

For a custom optimizer, use **type-level branching**: one decision per geometry type plus a remaining-count vector, and only assign instance numbers when emitting placements. Rotations that are geometrically equivalent for a symmetric part should be deduplicated.

### 3.2 Long pieces

- The single-sheet count objective (`100*placed/total`; or 1000 per unplaced) treats tabs, arms and 2068 mm flanges equally. On 8 mm all 44 small parts are put on sheet 0, leaving a long-only remainder.
- Every built-in decoder takes only the single NFP **bottom-left** candidate per (piece, rotation) (`find_bottom_left_placement` returns one point; `nfp.rs:1213-1218`; GA/BRKGA/SA decoders call it once). The feasible region's corners are IFP/NFP vertices and edge crossings (`nfp.rs:1223-1226`), but none of the strategies enumerates them beyond the least one. The hand comb uses non-bottom-left corner positions at a 39 mm pitch (`research/comb_proto.py:53-83`). Order/rotation GA alone cannot express that.
- NFP greedy on long pieces gets only ~11–14 flanges per sheet after sheet 0. The BLF fallback gets ~5. Even with a perfect tail budget, NFP-order search reaches 4 sheets here, not 2.
- A single NFP computation for a long piece can exceed a short budget; time is checked only before each piece (`nester.rs:471-487`), so 15 s limits overshot to 30–88 s on the dense groups (research REPORT §3.6). Any own outer loop needs a hard watchdog via `cancel_handle` and should assume one-piece overrun.
- `sample_step` is derived from the smallest piece side (or the sheet), both in the shared helper (`placement_utils.rs:15-37`) and SA's local helper (`sa_nesting.rs:288-303`); smaller parts make the grid finer and the NFP work more expensive. This matters when mixing 65 mm tabs with 2068 mm flanges.

### 3.3 `Strategy::Separation`

Source facts:

- **Single-sheet only**: `Strategy::reads_setting(TwoD, "multi_sheet")` is false for Separation (`CORE/src/solver.rs:181`). `solve_multi_strip` returns `invalid_option` (`D2/src/nester.rs:1399-1411`). README says “one rectangular sheet” (`U/README.md:200`).
- **Boundary restriction**: only an axis-aligned rectangle/strip with no holes; enforced by `can_shorten` (`D2/src/separation.rs:102-112`) and `validate` (`nester.rs:1316-1321`). A non-rectangular boundary or boundary with holes is refused.
- **Part-in-part not supported**: `places_in_holes()` excludes Separation (`CORE/src/solver.rs:141-147`); any geometry with `allow_part_in_part(true)` is refused by `validate` (`nester.rs:1296-1314`). So it cannot be used on the 4 mm pip groups with the flag set.
- **All pieces must already be placed**: `run_separation` says “the result is `start` itself … when it leaves a piece out: a layout has a length to shorten only when it holds everything” (`separation.rs:728-731`). It builds `poses_of` for every requested instance; if any is absent it returns the start unchanged (`separation.rs:784-789`, `879-904`). The strategy's `start` is the better of greedy NFP and BLF on that input (`nester.rs:876-906`); there is no public way to feed our own NFP layout or a partial layout.
- **Lower-level API is not usable outside the crate**: `run_separation` and `can_shorten` are `pub(crate)` (`separation.rs:732`, `102`). `SeparationConfig` is public but has no public runner. `Nester2D::solve` with `Strategy::Separation` is the only public path.

Measured on the 8 mm group (single-sheet `solve`, area-desc, seed 1; temporary probe):

| Boundary | time | placed | used box | stop | outcome |
|---|---:|---:|---|---|---|
| 1500×3000 | 15 s | 55/92 | 1480×2980 | completed | no compaction: start lacked 37 pieces |
| 1500×6000 | 20 s | 66/92 | 1480×4410 | completed | no compaction: start lacked 26 pieces |
| 1500×9000 | 20 s | 92/92 | 1480×7955 | time_limit | all placed; still >2 sheets of 3000 |

Implications:

- Repeated **per-sheet** use is technically possible with `Nester2D::new(Config...with_strategy(Strategy::Separation)).solve(&subset, &boundary)` on a chosen subset. But each call's start is regenerated from greedy NFP/BLF, not from the previous layout. It only compacts if the greedy start already places **all** pieces of that subset on one sheet. It cannot be applied to “all remaining pieces” when they span more than one sheet.
- Even if it compacts a chosen sheet subset, it only shortens the used length; it does not choose better pieces or move pieces between sheets. It is therefore at best an optional post-compaction step for already-assigned sheets, not a multi-sheet or remainder optimizer.
- A tall-strip `Separation` run could in principle be an alternative strip packer, but on this instance the 9000 mm strip did not reach a 2-sheet length in 20 s, and there is no clean-cut/sheet-decomposition API. Do not base the general optimizer on it.

---

## 4. Recommended general algorithm path (pure Rust)

### 4.0 Immediate safe fix (low effort, measurable)

Stop relying on the built-in search strategies' default multi-sheet behavior. Either:

1. Keep `solve_multi_strip` with **NFP only**, multiple input orders, and choose the best run; or
2. Use an own outer loop that runs NFP per sheet on the remaining set (never BLF tail).

This already removes the 7–8-sheet regression. For a given remaining set, per-sheet NFP is a valid general baseline for any shape set and any rotations; it needs only public API. For a minimal emergency mitigation inside the current architecture, cap the search's own budget so it finishes before the shared clock:

```rust
let cfg = Config::new()
    .with_strategy(Strategy::GeneticAlgorithm)      // or Brkga
    .with_spacing(gap).with_margin(margin)
    .with_time_limit(total_ms)
    .with_population_size(2)
    .with_max_generations(0);                       // stop on own budget, not the clock
```

This measured 4 sheets on 8 mm (area-desc) for GA/BRKGA/SA. It is not a 2-sheet fix, and it is fragile for groups where the greedy NFP pass itself exceeds the per-sheet share.

### 4.1 Own outer loop (public API, no custom NFP code)

Per-sheet `solve` with explicitly managed budgets:

```rust
use u_nesting::{Config, Solver, Strategy};
use u_nesting::d2::{Boundary2D, Geometry2D, Nester2D};

fn decode_with_nfp(
    geoms: &[Geometry2D],
    boundary: &Boundary2D,
    gap: f64,
    margin: f64,
    sheet_budget_ms: u64,
) -> Vec<u_nesting::SolveResult<f64>> {
    let nester = Nester2D::new(
        Config::new()
            .with_strategy(Strategy::NfpGuided)
            .with_spacing(gap)
            .with_margin(margin)
            .with_time_limit(sheet_budget_ms), // full budget for every sheet
    );
    let mut remaining: Vec<Geometry2D> = geoms.to_vec();
    let mut sheets = Vec::new();
    while !remaining.is_empty() {
        let res = nester.solve(&remaining, boundary).expect("valid input");
        // NFP's stop_reason can be TimeLimit: if it is, retry this sheet with
        // a larger budget or fall back to your own deadline; never silently
        // switch to BLF for the rest of the run.
        if res.placements.is_empty() { break; }
        // count placed copies per geometry id (Geometry trait for quantity/id)
        // build next remaining with with_quantity(q - placed)
        // sheets.push(res);
    }
    sheets
}
```

- `Nester2D::solve` does the full validation/filter and returns sheet-local placements, `unplaced`, and `stop_reason`.
- Use `geom.quantity()` / `geom.id()` from `u_nesting::core::geometry::Geometry`; `Geometry2D::with_quantity` to rebuild.
- For a baseline portfolio, sort by `geometries[i].measure()` (net area), bbox area, longest side, original, reverse, and maybe a seeded shuffle; decode each full run and keep the layout with minimum `(sheet_count, sum used_length, last-sheet waste)`.
- Because each `solve` creates a fresh `Nester2D`/NFP cache per call, this is simple but not the fastest way to run hundreds of candidates. For search, move to 4.2/4.3.

### 4.2 Global sequence/rotation search with a custom NFP decoder

This is the direct fix for the myopic objective. Represent a **complete-run candidate** as:

```text
sequence: Vec<TypeId>        // length = total instances; identical copies are just repeated ids
rotation: Vec<RotIdx>        // per sequence position or per type (start per-type; optionally refine per instance)
```

Evaluate it with a custom decoder:

1. Iterate sheets 0..; for each sheet, walk the sequence in order, skipping pieces already placed or not fitting; place each at its encoded rotation using NFP (bottom-left or, for 4.3, a chosen candidate position). When no remaining sequence piece fits, open the next sheet.
2. Use one shared `NfpCache` across all candidate evaluations. Key it by `(type_i_id, type_j_id, relative_rotation, mirror_i, mirror_j)`; identical copies share the same NFP. This is the main performance advantage over repeated `solve` calls and is possible because `NfpCache` is public (`D2/src/nfp.rs:1663-1701`).
3. Reimplement the ~50-line `nfps_against_placed` helper (it is `pub(crate)` at `placement_utils.rs:80-138`) using public `compute_nfp_mirrored`, `NfpCache::get_or_compute_mirrored`, `offset_nfp`, `rotate_nfp`, `translate_nfp`, `PlacedGeometry`; use `compute_ifp_with_margin_and_mirror`, `inset_boundary`, `hole_nfps`, and `find_bottom_left_placement` exactly as the built-in decoders do.
4. Score **the whole run**, e.g. lexicographic:
   - `sheets_used` (primary),
   - `sum of used length along PackingAxis::Y` (or total material length; compute from actual transformed AABB extents, not `strip_stats.used_length`),
   - optionally last-sheet waste / area lower bound of remainder.
   Do not use `100*placed/total` per sheet; do not compare only the current sheet.
5. Search: multi-start SA / ALNS / GA over the sequence and rotations with this whole-run decoder. For identical copies use **type-level moves**: swap two types, relocate a contiguous block, reverse a block, change one type's rotation, or change one instance's rotation; avoid swapping two identical copies. For 92 pieces and six types, the type-level space is small enough to enumerate/beam much more effectively than 92! instance permutations.
6. Seed the search with the best deterministic NFP runs (area-desc etc.) and never accept a worse global score; keep the NFP baseline as a guaranteed floor.

This removes the BLF tail and the small-piece front-loading. It should reliably match NFP's 4 and may improve some groups. However, with a bottom-left-only decoder it is not guaranteed to find the 2-sheet comb: the built-in NFP can only create bottom-left placements, while the comb is a non-bottom-left staggered pattern.

### 4.3 Position-aware beam / LNS (needed to approach 2 sheets)

To reach the hand-comb density in a general way, the optimizer must search **placement positions**, not only order/rotation. The public NFP layer exposes everything needed:

- Candidate positions are the corners of the feasible region: IFP vertices, each placed NFP's vertices, and edge crossings (`nfp.rs:1223-1226`). `Nfp.polygons` is public (`nfp.rs:84-93`), `point_outside_all_nfps` is public (`:1073`), `verify_no_overlap_mirrored` is public (`:1553`), `find_bottom_left_placement` (`:1213`) is the built-in single-candidate version.
- Implement `feasible_corners(ifp, nfps, ...) -> Vec<(f64,f64)>` and rank them (e.g., by packing-axis progress, then `y`/`x`, plus a spread of non-earliest corners). Try all allowed rotations and keep the top `k` per piece/type.
- **Beam search over complete states**: state = placed pieces (type, instance, position, rotation) on sheets so far + remaining counts. Expand by choosing a piece type (e.g., largest remaining area first, or top-k) and its allowed rotations × top-k candidate positions; avoid branching on identical copies. Score a partial state by `(sheets_so_far + area_lower_bound(remaining, sheet_area), used length sum, ...)`; keep beam width B. To finish a partial state, greedily NFP-fill the remaining pieces and use that complete layout's global score (rollout). The open beam lets the search pick a non-bottom-left corner that the bottom-left decoder would never choose.
- **Or LNS over positions**: start from a complete 4-sheet NFP/sequence-search layout; repeatedly select a set of pieces across one or two sheets, remove them, and reinsert them with top-k corners/rotations using the same NFP cache; accept a move only if `(sheets, used_length)` improves or via simulated annealing. This is the multi-sheet, position-aware analogue of GDRR/ALNS and is likely more scalable than a full beam for large groups.
- **Pattern/array candidates for repeated concave parts**: for a type with many identical copies, use the self-NFP (`compute_nfp_mirrored(type, type, delta, ...)`) to derive compact translations (e.g., a translation vector that places the next copy in a notch); generate candidate clusters of k copies with a fixed pitch/rotation, check legal placement, and offer the cluster as a macro-piece move in the beam/LNS. This is general for repeated concave parts (not L-specific) and is the natural way to let a search discover comb/stagger structures quickly. The hand prototype's 39 mm pitch at 90°/270° is an example of such a cluster (`research/comb_proto.py:53-83`).
- Use `check_layout` (`LayoutRules { spacing, margin, multi_sheet: true }`, `D2/src/check.rs:239-248`, `269-387`) on the final assembled layout after `to_boundary_local`, as the app already does. For a custom per-sheet decoder, validate each sheet against its assigned subset or assemble a global result with `boundary_index` and convert.

This is the part that all current strategies lack. The built-in GA/BRKGA/SA/GDRR/ALNS runners and the public `run_*_nesting` functions are still bottom-left decoders; they cannot substitute for it, regardless of budget or seed.

### 4.4 Sheet-level lookahead / merge (cheap global improvements)

- **Rollout score**: for each candidate layout for sheet `i` (from NFP orders, a tiny-budget GA/BRKGA/SA, or beam/position search), remove its pieces and estimate the remaining sheets with a fast NFP run (or at least the area/longest-side lower bound plus a greedy NFP rollout). Accept the candidate minimizing `1 + tail_sheets` and total used length, not `placed_count`. This directly addresses the GA sheet-0 problem: the 62-piece sheet 0 (18 long + all small parts) leaves 30 long flanges, while the 55-piece NFP sheet 0 leaves 41 long flanges; a correct global evaluation compares the tails.
- **Repack last k sheets**: after a complete run, take the pieces from the last two sheets (or last k) and run the sequence search/beam to try to fit them in fewer sheets. This is general, uses the same decoder, and can lower 4→3 or 3→2 without touching earlier sheets.
- **Portfolio of deterministic decoders**: NFP order variants are cheap and deterministic; use original, area-desc, bbox-desc, longest-side-desc, reverse, plus random permutations. Measured 8 mm NFP: original 5, area-desc 4. For rectangular-heavy groups the prototype's envelope engine is better (MaxRects/Guillotine + sheet merging; see `research/nesting-probe/REPORT.md:316-337`), so a production engine may eventually combine an envelope/rectangle portfolio with true-shape NFP and the positional search. That is separate from this u-nesting question.

### 4.5 Budgeting and validation for the new loop

- Do not use one shared `time_limit_ms` with area-share splitting for the new optimizer; manage an explicit deadline per phase/candidate. `cancel_handle()` + a watchdog thread is still recommended because NFP/check work is only interruptible between pieces (`nester.rs:320-322, 471-487`).
- For reproducibility, use `Config::seed` with time_limit 0 and fixed generation/iteration budgets, or implement the RNG seed in the outer search; seeded clock-limited runs are not reproducible (`CORE/src/solver.rs:360-372`).
- Always run `check_layout` after assembly; the app's existing validation path (`src/nesting.rs:201-221`) is correct. Note per-sheet vs multi-sheet rules as above.
- `unplaced` is deduplicated by geometry id (`CORE/src/result.rs:118-123`); count unplaced instances as `total_requested - placements.len()`. For a custom decoder, track counts explicitly.

---

## 5. Source map (quick index)

| Topic | File:line |
|---|---|
| App call to `solve_multi_strip`; NFP/BLF choice | `LaserNest-rs/src/nesting.rs:160-168`, `262-266` |
| `solve_multi_strip` loop / budget share / BLF fallback | `D2/src/nester.rs:1392-1628`; `1432-1482`; `303-316` |
| `search_budget_ms` / greedy start | `D2/src/nester.rs:660-674`; `676-698` |
| GA/BRKGA/SA/GDRR/ALNS configs and per-sheet calls | `D2/src/nester.rs:700-871` |
| Per-sheet guarantee (`not_worse_than_baselines`, quality) | `D2/src/nester.rs:622-650`; `103-152` |
| Search fitness (`nesting_fitness`, `layout_density`) | `D2/src/placement_utils.rs:385-432` |
| GA decode / evaluate | `D2/src/ga_nesting.rs:363-505`; `516-522` |
| BRKGA decode / evaluate | `D2/src/brkga_nesting.rs:205-363`; `393-399` |
| SA decode / evaluate | `D2/src/sa_nesting.rs:137-286`; `348-354` |
| GDRR / ALNS fitness and repair | `D2/src/gdrr_nesting.rs:91-127`, `357-418`; `D2/src/alns_nesting.rs:93-108`, `571-608` |
| Config fields / defaults / builders | `CORE/src/solver.rs:290-393`, `439-511` |
| Which strategy reads which setting | `CORE/src/solver.rs:158-206` |
| `places_in_holes` | `CORE/src/solver.rs:136-147` |
| Public single-sheet runners with seed layout | `D2/src/ga_nesting.rs:563-582`; `D2/src/brkga_nesting.rs:420-435`; `D2/src/sa_nesting.rs:393-410` |
| `Solver` trait | `CORE/src/solver.rs:627-653` |
| Separation config / private runner / all-pieces rule | `D2/src/separation.rs:82-98`; `728-740`; `879-904` |
| Separation multi-sheet refusal / validation | `D2/src/nester.rs:1399-1411`; `1296-1321`; `CORE/src/solver.rs:181` |
| Public NFP primitives relevant to a custom decoder | `D2/src/nfp.rs:220-244,308-327,385-429,1053-1073,1152-1213,1483-1553,1663-1703` |
| `check_layout` rules | `D2/src/check.rs:239-248`, `269-387` |
| README guarantee / separation / benchmark caveats | `U/README.md:200-232`, `364-397` |
| 8 mm measurements (30 s, per sheet) | `research/strategy_8mm_30s.log` |
| 15 s result files (composition/rotations) | `research/nesting-probe/results/8mm_S235JR__ga__15000ms__pip-auto__seed-1__t8.json`; `...__nfp__5000ms__pip-auto__t8__sort-area-desc.json` |
| Prior dataset/report (net area 3.987 m², NFP/BLF/order findings) | `research/nesting-probe/REPORT.md:114-129`, `204-232`, `243-275`, `396-448` |
| Hand comb prototype (non-bottom-left pitch pattern) | `research/comb_proto.py:53-83` |

*Temporary probes used for the measured mitigation/Separation tables were removed after the runs; the production `src/`, `Cargo.toml` and examples were not modified.*
