# General solver landscape for LaserNest

**Date:** 2026-12-28  
**Scope:** research only. No changes were made to `src/`, `Cargo.toml`, or `dist/`.  
**Question:** can LaserNest send its layouts through a general “puzzle solver” instead of using per-shape rules?

## Bottom line

- A generic CSP/SAT/MILP “puzzle solver” is **not** a drop-in answer: it has no native model for arbitrary
  polygons, clearance, item holes, or part-in-hole nesting. The relevant general category is
  **2D true-shape irregular bin packing**.
- **Sparrow is not that engine.** It is an MIT strip-packing optimizer. Jagua-rs rejects item holes, Sparrow has
  one continuous strip (no multi-bin), and it has no route for fixed obstacles. Splitting its strip into
  1500×3000 sheets is **not safe**. Do not integrate it as the product engine.
- `u-nesting` already provides every required geometric feature and is the correct baseline: multi-sheet, item
  holes, part-in-hole, independent part spacing and edge margin.
- **Best low-cost alternative to spike:** `bin-packing` 0.9.1, solver **Osprey** — MIT, pure Rust, explicit
  multi-sheet, item holes, part-in-hole, defects, arbitrary allowed rotations, independent item/bin spacing.
  Blocker: MSRV 1.99 and no wall-clock time limit/cancel hook; young 0.x crate; part-in-hole at production
  batch sizes is not yet proven on LaserNest data.
- **Best feature-complete fallback:** Nestbolt core (MIT, Rust) — multi-sheet + holes + part-in-hole with a
  time budget and an independent Clipper2 validator. Blocker: much larger integration surface, unpublished
  crates, and a huge upstream Git repository (use its release source archive or sparse checkout).
- **ironnest is not an overall replacement as shipped.** Its Rust API takes one simple outline per item and
  only has container-level holes; a part-in-hole job is modelled by nesting into a parent-as-container. It
  also has a single `min_sep` for part-to-part and part-to-boundary, not an independent 10 mm edge margin.
  Clean, deterministic, pure Rust — but a benchmark on hole-free/container-hole groups does not establish
  parity on LaserNest’s holed groups.
- **Dunnock is feature-complete but Windows-blocked.** Apache-2.0, C++17, multi-sheet, item holes,
  part-in-hole, separate spacing/edge. But it is a **shared library only**, CMake **refuses MSVC**, its Windows
  DLL is cross-built with MinGW-w64, and it only supports 0/90/180/270° rotations. Viable fallback only if the
  product accepts shipping a MinGW DLL beside the exe (or changes Windows target) and drops the 45° mode.
- **Recommended path:** keep `u-nesting` as the baseline, implement an Osprey adapter behind the existing
  validated `EngineOutput` boundary and A/B it on real groups. If Osprey fails, test Nestbolt core. Keep
  ironnest for hole-free/container-hole comparison only. Treat Dunnock as an offline benchmark oracle unless
  the packaging/rotation trade-offs are accepted.

The rest of this note records the evidence and the exact blockers.

---

## 1. Requirements used for the comparison

From the current product configuration and true-shape adapter:

- stock 1500 × 3000 mm, 10 mm edge margin, part gap = 1 × thickness;
- 90° rotations (4 poses), with an optional 8-pose / 45° mode;
- multiple sheets (unlimited stock);
- parts may contain holes, and smaller parts may be nested inside those holes;
- pure-Rust Windows x86_64 app, single portable `.exe`, static MSVC CRT; no Python/Node/Java runtime.

References: `src/model.rs:110-175`, `src/nesting.rs:116-168`, `Cargo.toml:14-21`,
`.cargo/config.toml:1-2`, `README.md:4-7,334`.

The current true-shape path already passes holes and `with_part_in_part(true)` to u-nesting and sets
`LayoutRules { spacing, margin, multi_sheet: true }`; see `src/nesting.rs:123-143,145-168,201-221`.
u-nesting’s own docs state that spacing is between parts, margin applies to every boundary edge and hole, and
parts are never placed over a hole: u-nesting-d2 `README.md:218-225`.

---

## 2. Options matrix — embeddable candidates

| Option | License / runtime | Multi-sheet | Item holes / part-in-hole | 45° rotations / independent edge margin | Verdict for LaserNest |
|---|---|---|---|---|---|
| **u-nesting 0.31.0** (current) | MIT, Rust crate | **Yes** (`solve_multi_strip`) | **Yes / Yes** | **Yes / Yes** | **Baseline; already integrated and validated** |
| **bin-packing 0.9.1** (Osprey) | MIT, pure Rust crate | **Yes** (`IrregularBin.quantity`, multiple layouts) | **Yes / Yes** (item `Shape2D` holes; explicit small test; pocket anchors in both search paths) | **Yes / Yes** | **Primary spike**; MSRV 1.99, no time/cancel API, young |
| **Nestbolt 0.6.x core** | MIT (jagua-rs MPL-2.0, sparrow MIT), Rust crates | **Yes** | **Yes / Yes** | **Yes / Yes** | **Secondary spike**; strongest 1:1 feature evidence, much larger integration/vendor |
| **ironnest 0.7.0** | MPL-2.0, Rust core + PyO3 wheel | **Yes** | **No per-item holes**; part-in-hole only via parent-as-container | 45° yes; **independent edge margin no** (single `min_sep`) | **Not an overall replacement**; deterministic/light for hole-free or container-hole jobs, or a fork base |
| **Dunnock 2.0.0** | Apache-2.0 (+ Clipper2 BSL-1.0), C++17 + C ABI + Python | **Yes** | **Yes / Yes** | **No** (0/90/180/270° or 0/180° only) / Yes (`spacing_mm`, `edge_mm`) | **Fallback only if MinGW DLL + dropping 45° mode accepted**; otherwise benchmark oracle |
| **Sparrow 0.3.0 / jagua-rs 2.0.0** | MIT / MPL-2.0, Rust | **No** (one strip) | **No / No** | margin and part gap share one offset; no multi-sheet | **Reject as product engine** |

MSRV/build notes: app declares Rust ≥1.90 and was built with 1.100.1 (`README.md:334`). Osprey requires 1.99;
Nestbolt 1.98; ironnest 1.88; Sparrow 1.90; jagua-rs 2.0.0 1.90. All Rust options except Dunnock are pure Rust
with no native C dependency.

### Reference-only / app-level engines

| Option | License / runtime | Multi-sheet + holes / part-in-hole | Why not an embedded dependency |
|---|---|---|---|
| **Deepnest-next** | MIT, JavaScript/Electron + C++ N-API addon | Yes; yes, parts can go in holes of larger ones | Desktop app, not a library; Electron/Node runtime. Deepnest 2.0 Rust engine is “in development” |
| **Deepnest-rust** | GPL-3.0-or-later, Rust | Yes; multiple sheets, irregular sheets, sheets with holes, containment tree | GPL would force the combined product under GPL; very early (2 stars, created 2026-11-30) |
| **Deepnest-rs / opennest-rs** | MIT, Rust/Tauri | Deepnest port; engine crate `crates/nest` | Tauri app port, not packaged as a solver library; early |
| **SVGnest** | MIT, browser JavaScript | Multi-bin yes; part-in-part optional, non-recursive | Browser tool, no embeddable API; reference algorithm |
| **libnest2d** | LGPLv3, C++ header-only | Multi-bin yes; item-hole polygons exist, but part-in-hole requires `explore_holes` and a suitable NFP implementation the library says it does not have | LGPL + C++ toolchain + incomplete part-in-hole; not recommended |
| **PackingSolver** | MIT, C++ library / CLI / Python | Multi-bin yes (`bin packing`, variable-sized); holes, defects, item/bin/defect spacing | Dedicated general solver, but C++/Python runtime; not pure Rust; part-in-hole not advertised/verified; benchmark oracle |
| **Nest2D** | No clearly licensed single library found; existing projects are apps or unlicensed | n/a | Not a candidate |
| **snugly** | MIT-0, Rust (MSRV 1.88) | Single atlas, not multi-sheet; pixel/UV masks; has `nest_in_holes` | Atlas/UV packer, not exact mm sheet nesting |

Evidence for the reference table is listed in §5.

---

## 3. Sparrow and jagua-rs: what they actually support

Local clone: `research/sparrow-src`, HEAD `07f8bf5` (2026-12-21), MIT, edition 2024, MSRV 1.90
(`research/sparrow-src/Cargo.toml:7-13`). `jagua-rs` paths below are from the crates.io cache for 2.0.0:
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/jagua-rs-2.0.0/`.

### 3.1 Strip packing only; one layout

- `sparrow` describes itself as “2D irregular strip packing” (`research/sparrow-src/Cargo.toml:23`).
- The only public optimizer is `optimize(instance: SPInstance, …) -> Result<SPSolution>`
  (`research/sparrow-src/src/optimizer/mod.rs:29-37,81`).
- `SPProblem` owns one `strip` and one `layout` (`jagua-rs-2.0.0/src/probs/spp/entities/problem.rs:10-17`);
  `SPSolution` contains one strip and one layout snapshot (`…/spp/entities/solution.rs:7-12`).
- `Strip` is one rectangle with fixed height and variable width (`…/spp/entities/strip.rs:8-15`).
- Sparrow depends on jagua-rs with only the `spp` feature (`research/sparrow-src/Cargo.toml:13`). There is no
  BPP code or multi-sheet solver in Sparrow.

### 3.2 Item holes are rejected; therefore part-in-hole is impossible

`jagua-rs` explicitly rejects a polygon item with holes:

```rust
ExtShape::Polygon(ep) => {
    ensure!(ep.inner.is_empty(), "item {} has unsupported holes", ext_item.id);
    import_described_polygon(&ep.outer, …)
}
```

(`jagua-rs-2.0.0/src/io/import.rs:73-78`; the external representation also documents “Polygons with holes and
multipolygons are not supported”, `…/src/io/ext_repr.rs:11`.)

Sparrow’s README says the same for its current release: “Legacy orientation fields and item holes are rejected”
(`research/sparrow-src/README.md:106-112`). Without item holes, a part’s cut-out cannot be an obstacle and
cannot host another part; only the outer contour is represented. This alone disqualifies Sparrow for the
current product model.

### 3.3 Multi-sheet: unsupported in open-source Sparrow

- One strip, one layout, one `SPSolution` (§3.1); no list of bins or sheet index.
- The maintainer’s issue #61 says a bin-packing adaptation exists but “will remain closed source”, with
  perpetual licences offered; a properly implemented public PR “would be welcome”, but none is present.
  https://github.com/JeroenGar/sparrow/issues/61 (comments 2025-12-24 and 2026-07-01).
- Issue #140 (“Multi-plate support”) was closed with a pointer to #61:
  https://github.com/JeroenGar/sparrow/issues/140
- The released v0.3.0 and current `main` are still strip packing. (Local `main` pins jagua-rs 2.0.0; v0.3.0’s
  README/release uses jagua-rs 1.0. The item-hole rejection is true of 2.0.0 and is the relevant check.)

### 3.4 Obstacles / fixed separators: jagua-rs has the data model, Sparrow does not expose it

`jagua-rs` itself can represent fixed forbidden regions:

- `Container` has `quality_zones`; quality 0 becomes `BasicHazardEntity::Hole` hazards
  (`jagua-rs-2.0.0/src/entities/container.rs:16-24,108-117,169-179`).
- The importer merges container holes with quality-0 zones and builds them as hazard shapes
  (`…/src/io/import.rs:99-107,144-214`).
- jagua-rs 2.0.0 also has a BPP data model: `Bin { container, stock, cost }` with multiple bins, and a
  `BPProblem` holding multiple layouts (`…/src/probs/bpp/entities/bin.rs:5-16`, `instance.rs:7-14`,
  `problem.rs:17-25`). But `probs/bpp/mod.rs` only exposes `entities`, `io`, and `util` — there is **no BPP
  optimizer** in jagua-rs.

Sparrow cannot use those zones:

- `TryFrom<Strip> for Container` constructs the rectangle with `vec![]` quality zones
  (`jagua-rs-2.0.0/src/probs/spp/entities/strip.rs:44-53`).
- `SPProblem::new` and `change_strip_width` rebuild the layout from the Strip, with no setter for zones
  (`…/probs/spp/entities/problem.rs:21-31,34-44`).
- That is not merely untested: Sparrow’s overlap tracker and collision loss end in
  `unimplemented!("unsupported hazard entity")` for any non-`Exterior` container hazard
  (`research/sparrow-src/src/quantify/tracker.rs:76-81`,
  `research/sparrow-src/src/eval/collision_loss.rs:90-94`).
- The open feature request for fixed forbidden zones documents the same missing plumbing and the same
  `unimplemented!` arms: https://github.com/JeroenGar/sparrow/issues/196. The open request for filling
  closed spaces (part-in-hole) is https://github.com/JeroenGar/sparrow/issues/187.

So: **jagua-rs** can hold multi-bin containers and hole/quality zones, and could be the foundation of a custom
multi-bin solver. **Sparrow** does not provide that solver or the obstacle plumbing.

### 3.5 A strip layout cannot be split into 1500 × 3000 sheets safely

- The strip is one continuous rectangle; there are no internal sheet walls and no per-sheet margins
  (`…/spp/entities/strip.rs:8-15,40-53`).
- The compression phase shrinks the strip at a **random split position**
  (`research/sparrow-src/src/optimizer/compress.rs:64-72`); exploration also rewrites the width
  (`…/optimizer/explore.rs:26-57`).
- Therefore a placed part may straddle any multiple of 1500 mm, and even a part that does not straddle has no
  guarantee of 10 mm clearance from that seam. Post-processing the SVG/JSON into sheets cannot repair either
  condition without moving or discarding parts; it would require re-solving.
- The only safe single-strip use is one sheet per solve: set strip width 1500, height 3000, solve, then
  manually choose a subset, solve the rest, and repeat. That is manual bin packing, discards the global
  multi-sheet optimization, and still cannot handle item holes.
- Fixed separators at 1500 mm boundaries would require the jagua quality-zone support above plus a custom
  optimizer; Sparrow offers neither through its API.

### 3.6 Clearance semantics

Jagua’s SPP importer has a single `min_item_separation`; items are inflated and containers deflated by half
that distance (`jagua-rs-2.0.0/src/io/import.rs:47-55`). It cannot express the product’s two independent
clearances (10 mm edge margin, thickness-sized part gap) in one SPP solve. The strip path has no separate edge
margin. Only the custom Container-zone route could separate them.

### 3.7 License, version, dependency weight, Windows static build

- **License:** Sparrow is MIT (`research/sparrow-src/Cargo.toml:9`); jagua-rs is MPL-2.0
  (`jagua-rs-2.0.0/Cargo.toml:38`). MPL-2.0 is file-level copyleft and is compatible with an MIT application
  if license notices and source for MPL files are provided. The app already handles an MPL dependency
  (`acadrust`) in `THIRD_PARTY_NOTICES.md:14-17`. It would add another MPL source to that process.
- **Rust/edition:** Sparrow workspace is edition 2024, `rust-version = 1.90`
  (`research/sparrow-src/Cargo.toml:7-8`). The app declares ≥1.90 and uses 1.100.1, so MSRV is not a blocker.
- **Distribution:** Sparrow is not published on crates.io. The crates.io `sparrow` is an unrelated 2020
  in-memory database crate; the open request to publish (under a new name) is
  https://github.com/JeroenGar/sparrow/issues/182. Use a pinned Git commit or vendor the source. The README
  and release notes refer to v0.3.0; local HEAD is `07f8bf5`.
- **Dependency weight:** Sparrow adds jagua-rs plus `rand 0.10`, `rand_distr`, `rayon`, `numfmt`, `svg 0.18`,
  `itertools 0.16`, `slotmap`, `float-cmp`, `ordered-float`, `tap`, `serde`, `serde_json`, `getrandom` (see
  `research/sparrow-src/Cargo.toml:12-50`). jagua-rs itself depends on `geo 0.33`; the app already depends on
  `geo 0.34` (`Cargo.toml:17`), so Cargo would compile both versions. These are pure Rust crates; no C
  toolchain or native DLL is required, so a static-CRT MSVC build is technically feasible. That does not fix
  the functional blockers.
- **Is there a hidden “multi-sheet” mode?** No open-source one. The only multi-sheet work I found built on
  Sparrow/jagua is Nestbolt, which adds its own fixed-sheet search and only uses unmodified Sparrow for the
  hole-free one-sheet tail (see §4.3).

**Verdict:** do not use Sparrow/jagua as the product nesting engine. It is a strong strip-packing research
engine and a useful collision-detection library, but its SPP model lacks the three product requirements
(item holes, multi-sheet, independent edge margin). A custom BPP/hole solver on jagua is possible but is a
research/development project, not an integration.

---

## 4. Candidate details

### 4.1 `bin-packing` 0.9.1 — Osprey (primary spike)

**What it is:** a MIT crate (`Cargo.toml:13-16,38`) with an `irregular` module; package README main reports
Osprey “nests brackets and curved parts on sheets or rolls. Fit parts inside holes and avoid defects”
(https://github.com/0xdoublesharp/bin-packing/blob/main/README.md#L26). It is published on crates.io as
`bin-packing` 0.9.1 (2026-12-23); GitHub main at the 0.9.1 release is `fdba3d5`.

**Why it fits the product model:**

- `Shape2D` is one or more `Polygon2D { exterior, holes }`; holes are explicit item geometry
  (`src/irregular/model.rs:60-77`). `IrregularDemand` has a quantity, allowed rotation ranges, mirror flag,
  and profit (`:119-138`).
- `IrregularBin` has an outline, quantity (or unlimited), cost, **defects**, and its own spacing
  (`:97-117`). `IrregularProblem { bins, demands }` is the multi-sheet/job model (`:140-148`).
- Options include `item_spacing`, `bin_spacing` (outer boundary and bin holes), `defect_spacing`,
  `rotation_step_degrees`, and discrete rotation ranges (`:172-217`). This maps cleanly:
  bin = 1500 × 3000 rectangle with no quantity limit; `bin_spacing = 10.0`; `item_spacing = thickness`;
  allowed rotations `{0,45,90,…,315}` for 8-pose or `{0,90,180,270}` for 4-pose; `can_mirror = false`.
- `solve_irregular(problem, options)` returns layouts, unplaced quantities, and a `feasible` flag
  (`src/irregular/mod.rs:73-82`; `model.rs:250-276`). Multi-sheet is covered by `IrregularBin.quantity` and
  `IrregularSolution.layouts`; tests assert two separate layouts and shipment-scale counts
  (`src/irregular/mod.rs:192-204,2188-2197`, plus ignored release-scale test at `:459-481`).
- Part-in-hole is explicitly tested: a 4×4 frame with a 2×2 hole and a 2×2 square; the square is placed at
  (1,1) and `used_area == 16` (the frame area plus the square) (`src/irregular/mod.rs:897-918`).
- Pocket anchors are generated from every placed polygon’s interior rings in both the contact path
  (`src/irregular/engine.rs:583-598`) and the large-order production path
  (`src/irregular/engine/production.rs:119-126,251`).
- It supports defects and spacing as first-class options, which are useful for the 10 mm edge margin and for
  future remnant/defect support.

**Caveats / blockers before adoption:**

1. **MSRV 1.99** (`Cargo.toml:14`). The app declares Rust ≥1.90; raising to 1.99 drops users/CI on 1.90–1.98.
   The build machine is on 1.100.1, so local builds work; this is a product support-policy change.
2. **No wall-clock limit or cancellation/progress hook** in the irregular API. The only effort control is the
   deterministic work budget (`max_states`, `beam_width`, `max_candidates_per_item` in
   `model.rs:175-201`; public signature `mod.rs:73-82`). The app’s Quick/Balanced/Thorough time budgets and
   GUI cancel behavior would need a product decision and a worker-thread wrapper. A large job can overrun a
   desired interactive budget.
3. **Part-in-hole evidence at production scale is thin.** The explicit positive regression is a two-part
   case. The large-order test that mentions pockets is deliberately oversubscribed and only asserts
   `unplaced == [1,1]` (`src/irregular/mod.rs:324-341`); it does not prove that deep or many-part
   part-in-hole layouts are good. The engine does generate pocket anchors in the production path, but
   real-data sheet counts and nested-part counts must be measured.
4. **Maturity.** 0.x, single maintainer, created 2026-04-12, ~2.5k downloads at check. The package README
   is thin; the detailed claims are in the GitHub main README. There is no head-to-head against u-nesting;
   its benchmark compares against Sparrow on strip orders
   (`README.md#L120` at main). Pin an exact version or vendor it.
5. **Adapter work:** convert `PartGeometry` to `Shape2D` (outer ring + holes; decide policy for nested
   islands/multipolygons), map IDs/quantities, map rotations, and re-run LaserNest’s existing exact validator.
   The crate’s `validate_irregular` is a useful second check (`src/irregular/mod.rs:116`).
6. **Features:** use `default-features = false, features = ["irregular", "parallel"]` (or omit `parallel` for a
   single-threaded library) to avoid compiling the unrelated 1D/2D/3D solvers. Dependencies are pure Rust:
   `geo 0.34` (already used by the app), `rand 0.10.5`, `rayon`, `rstar 0.14`, `serde`, `thiserror`
   (`Cargo.toml:164-188`). No C, no build script, static MSVC CRT compatible.

**Verdict:** the best integration cost/benefit candidate. Spike it first and judge it on LaserNest’s own
holed groups, not on its strip benchmark.

### 4.2 Nestbolt core 0.6.x (secondary; strongest feature evidence)

**What it is:** a MIT-licensed Rust project (workspace `license = "MIT"`,
`Cargo.toml:7-12`) for fixed-sheet nesting. Its README calls it a free open-source nesting library, with CLI,
Rust crates, and WASM entry points (`docs/EMBEDDING.md:3-10`; `README.md:22,80`). It is built on jagua-rs and
sparrow but is **not** just Sparrow:

- README: “Fixed-sheet search lays the last sheets end to end as one walled strip and shrinks the last sheet
  with a port of Sparrow’s separator; parts move between sheets and an emptied sheet disappears. … One sheet
  of hole-free parts without defects is exactly Sparrow’s own strip-packing problem … so Nestbolt runs
  unmodified Sparrow for the rest of the budget.”
  (`README.md:198-206`).
- It advertises margins, part/edge spacing, several sheets, several stock sizes with limits, defects,
  remnant outlines, arbitrary rotation lists and mirroring, and “Small parts can sit inside the holes of
  larger parts” (`README.md:138-145`).
- It uses jagua-rs 2.0.0 with both `bpp` and `spp` (`Cargo.toml:20`) and pins a Sparrow Git revision
  (`Cargo.toml:29`). The `nestbolt-core` search feature pulls jagua-rs, Rand, Rayon, slotmap and Sparrow;
  non-search builds only import/export/quoting (`crates/core/Cargo.toml` feature list).
- Independent validation uses a separate Clipper2-based validator; the embedding example validates the final
  layout and reports placed count/repeatability (`docs/EMBEDDING.md:186-211`). The README’s showcase claims
  29 of 451 parts inside holes, checked by that validator (`README.md:26-32`).
- It supports work-count budgets with a hard wall-clock cap and progress/cancellation-style controls
  (`docs/EMBEDDING.md:74-100,296-311`; `crates/core/src/sheets.rs` `Options { seconds, seed, timing,
  time_limit, … }`).

**Integration caveats / blockers:**

1. **Not on crates.io; `publish = false`** (workspace `Cargo.toml:12`). Use a pinned release source archive
   or sparse checkout. A plain Cargo Git dependency downloads the whole repository: issue #13 reports
   ~3.2 GB download and ~5 GB extraction per commit because `benchmarks/results` is included
   (https://github.com/skulitom/Nestbolt/issues/13). Its docs recommend the source archive `/ release
   assets` (`docs/EMBEDDING.md:148-168`).
2. **Bigger integration surface.** Its API is built around its own `Library` / `Request` / `Sheet` project
   model and DXF/SVG importer/exporter (`docs/EMBEDDING.md:157-199`). LaserNest already has a PDMFABEXPORT
   DXF parser, output DXF writer, reports, and validation. Using Nestbolt would either duplicate/alter that
   front end or require constructing its project model directly and mapping its placements back; this is
   materially more work than a `solve_irregular`-style call.
3. **MSRV 1.98**, edition 2024, and a larger dependency set (jagua-rs 2.0, Sparrow Git, clipper2-rust,
   roxmltree, svgtypes, schemars, encoding_rs, etc.). Pure Rust and static-CRT-capable, but more compile time
   and binary size than Osprey.
4. **Part-in-hole rotation coupling.** Its embedding docs say a small part may go in a hole only if it may
   turn with the larger part (“under a larger part with free rotation only small parts with free rotation do”)
   (`docs/EMBEDDING.md:43-48`). LaserNest gives all parts in a group the same rotation set (4 or 8 poses), so
   this is likely compatible today, but it is a semantic to verify against the app’s rotation options.
5. **Version churn.** It is a pre-1.0, actively changing project (many releases in Nov–Dec 2026; embedding
   docs warn that Rust/WASM functions may change between versions, `docs/EMBEDDING.md:3-10`). Pin a release
   source and re-run the real-data A/B before upgrading.
6. **License notices:** MIT project plus MPL-2.0 jagua-rs and MIT Sparrow; include its notices and retain
   third-party notices when vendoring (`README.md:199-206`, `docs/EMBEDDING.md:278-281`).

**Verdict:** the most credible “full feature” MIT Rust option after u-nesting, with better real-world
part-in-hole evidence than Osprey. Its cost is a larger, more opinionated integration; worth it only if
Osprey’s quality or part-in-hole behavior is insufficient, or if a full pipeline replacement is desired.

### 4.3 ironnest 0.7.0 (lead-requested): licence, vendoring, footprint, and model gap

Local clone: `research/ironnest-src` at `a586131` (0.7.0, 2026-12-19). It is a fork-and-extend of jagua-rs
pushed to f64, with a deterministic optimizer; PyPI wheels are the primary distribution.

**Licence / vendoring:**

- Workspace-wide **MPL-2.0** (`research/ironnest-src/Cargo.toml:8-12`; `LICENSE` is the MPL-2.0 text).
  File-level copyleft: the rest of LaserNest may remain MIT; MPL files stay MPL; modifications to MPL files
  must be made available under MPL. This is the same policy category the product already handles for
  acadrust (`THIRD_PARTY_NOTICES.md:14-17`).
- **Every crate has `publish = false`** (`crates/ironnest/Cargo.toml:7-8`; same in geo/cde/optimizer/py).
  There is no crates.io Rust package (crates.io search for `ironnest` is empty; PyPI `ironnest` is the
  Python wheel). To embed, vendor the workspace crates or use a pinned Git dependency, then pin the commit
  in `Cargo.lock`.
- Source-availability compliance: the existing notices process points MPL components at a crates.io source
  URL. ironnest has no crates.io source, so the notice must point to the pinned GitHub commit/tag, or the
  source must be included in the distribution (`vendor/ironnest-src` or an archive). The current
  `licenses/crates/...` layout copies licence text; verify the notices generator handles path/git deps
  (it already treats acadrust specially in `THIRD_PARTY_NOTICES.md:14-17`).
- Vendoring only `crates/ironnest`, `crates/optimizer`, `crates/geo`, `crates/cde` is sufficient for Rust;
  the PyO3 `crates/py` is not needed. The vendored workspace root uses `version.workspace`, `edition.workspace`,
  `license.workspace`; keep its workspace manifest or convert those to literals. The repo pins Rust 1.96.0
  in `rust-toolchain.toml` for development, but the crates declare MSRV 1.88 (`Cargo.toml:10`), which fits the
  app’s ≥1.90 environment.

**Compile / dependency footprint (core, no Python):**

- `cargo tree -p ironnest --target x86_64-pc-windows-msvc` resolves roughly 30 pure-Rust packages. Direct
  external dependencies are: `i_overlay = 7.0.2` (with `i_float`, `i_key_sort`, `i_shape`, `i_tree`),
  `anyhow`, `float-cmp`, `itertools`, `libm`, `log`, `ndarray` (with `matrixmultiply`, `num-complex`,
  `num-integer`, `rawpointer`), `num-traits`, `ordered-float`, `serde`/`serde_derive`, `slotmap`
  (`crates/geo/Cargo.toml`, `crates/cde/Cargo.toml`, `crates/optimizer/Cargo.toml`).
- No C/C++, no `build.rs` in the engine crates (only `autocfg`/`version_check` build helpers from transitive
  crates). No PyO3, Rayon or Rand on the core default path; `parallel` is an opt-in empty feature on the
  optimizer (`crates/optimizer/Cargo.toml`). The workspace lock has 59 packages, but that includes the
  PyO3/dev-only graph; the Rust core tree above is the relevant one.
- Pure Rust + static MSVC CRT is compatible. No native runtime or DLL. Compile time is likely modest
  (ndarray/i_overlay are the larger pure-Rust dependencies); no Rosetta/FMA tricks or platform-specific code
  are required.

**Capability gaps for LaserNest:**

1. **No per-item holes.** `nest` takes `items: &[Vec<[f64;2]>]` — one simple outline per item type; `qty`,
   `container` outline, and a separate `holes: &[Vec<[f64;2]>]` list are container-level keep-out zones.
   The docs explicitly define holes as zones inside the *container* that no part may overlap, including “to
   nest inside a part — the solid region of an already-placed part, leaving its void nestable”
   (`crates/optimizer/src/lib.rs:453-464`). `Sheet` likewise contains only `outline` and `holes`
   (`crates/optimizer/src/lib.rs` `pub struct Sheet`).
   So ironnest can pre-nest a part set into one parent shape (via `prepare`), and it can avoid sheet
   defects/holes, but it **cannot** represent a holed part as an item in a multi-part, multi-sheet job.
   Part-in-hole among items is not in the API. For LaserNest’s current model, submitting only outer outlines
   would make holes solid (safe but loses all part-in-hole capacity); there is no way to submit the hole
   rings.
2. **No independent edge margin.** `min_sep` is the minimum separation between any two parts **and**
   part-to-boundary/hole (`crates/optimizer/src/lib.rs:464`). There is no separate 10 mm edge parameter.
   A workaround would be to pre-shrink the sheet outline by (10 mm − thickness) and use `min_sep =
   thickness`, but that is a geometry transformation, breaks when thickness > 10 mm, and is not the same
   policy as u-nesting’s `spacing` + `margin`. (LaserNest’s validator requires at least 10 mm, so extra margin
   may pass, but this is a workaround rather than a first-class fit.)
3. **Multi-sheet yes, fixed-size yes:** `nest_multi`/`nest_multi_with_config` take a list of `Sheet`s and fill
   them in order, spilling demand forward (`crates/optimizer/src/lib.rs:930-1010`; `MultiSheetSolution`).
4. **Determinism/control:** work budgets (no wall clock) and cancellation/progress/thread caps are a plus
   (`README.md` and `crates/optimizer/src/lib.rs` `RunControl`). It is a clean placement oracle; it does not
   handle DXF, cut paths, or validation. The app would still use its own parser/writer/validator.
5. **Maturity:** 0.7.0, created 2026-06-21, ~6 GitHub stars at check, PyPI-first. Its README claims
   deterministic cross-platform output and 92–99% density on rectangles; it is not a general
   multi-thousand-part production benchmark against u-nesting. The lead’s benchmark is useful for the
   hole-free case; it should not be extrapolated to holed groups.

**Verdict:** licence-wise manageable, footprint-wise light, and a good deterministic engine for **hole-free
parts or container-hole/remnant jobs**. It is **not** an overall replacement for u-nesting on LaserNest’s
model because item holes + part-in-hole + independent edge margin are absent. Adding item holes to ironnest
would require extending its CDE fork’s Item model and optimizer/NFP/pocket logic — a fork, not an integration.

### 4.4 Dunnock 2.0.0 (lead-requested; fallback if ironnest disappoints)

**What it is:** Polhem Labs AB’s C++17 nesting library with a plain C interface and Python package,
Apache-2.0, first public version 2.0.0 (`README.md:5-12,117,134`). It nests parts on rectangular sheets,
with holes and part-in-hole, separate `spacing_mm` and `edge_mm`, and quarter-turn presets
(`README.md:5-7,55-59`). The engine docs explicitly say “small parts go into the holes of larger ones” and
describe the hole-clearing algorithm (`docs/engine.md:9-12,82-87,126-140`).

**Feature fit:**

- multi-sheet, multiple sheet formats, stock counts; rectangular sheets; unlimited sheets;
- parts with holes, part-in-hole; spacing/edge; thickness/density/remnant/sheet cost; 0/90/180° rotation
  steps and 0/180°; deterministic work-count search with fast/balanced/thorough presets;
- C ABI: four functions in `include/dunnock.h` (`dunnock_abi_version`, `dunnock_build_info`,
  `dunnock_compute`, `dunnock_free`); input is one packed little-endian buffer (ABI v6), output is JSON;
- benchmarks report robust wins over Sparrow, PackingSolver, ironnest, Deepnest, SVGnest and libnest2d on
  public/held-out instances (`README.md:101-127`).

**Integration blockers (Windows/MSVC and product parity):**

1. **MSVC is not supported.** `CMakeLists.txt:26-28` is an explicit
   `if(MSVC) message(FATAL_ERROR "dunnock builds with GCC or Clang. On Windows use MinGW-w64; …")`.
   The Windows build script cross-builds `dunnock.dll` with MinGW-w64 GCC in a Debian container
   (`.github/workflows/ci.yml:66-81`; `tools/build-windows-dll.sh`). The app is currently
   `x86_64-pc-windows-msvc` with `+crt-static` (`.cargo/config.toml:1-2`).
2. **Shared library only.** `add_library(dunnock SHARED …)` (`CMakeLists.txt:49`); no static target is
   installed. The DLL links its own GCC/C++ runtime statically (`CMakeLists.txt:77-80`), so it is
   self-contained except for system DLLs, but it is still a second binary. To keep the single-exe/static-CRT
   product, you would have to:
   - load `dunnock.dll` at runtime (`libloading`/`LoadLibrary`) or generate an MSVC import lib, ship the DLL
     beside the exe; or
   - build a static library with MinGW and switch the Rust app to `x86_64-pc-windows-gnu` (and patch CMake,
     which only exposes SHARED), a major packaging/toolchain change; or
   - try clang-cl/MSVC compatibility by patching the build — untested and explicitly unsupported.
   Embedding/extracting the DLL from the exe would avoid a sidecar file but is a hack, not a supported
   distribution path.
3. **No Rust crate/bindings.** crates.io has no `dunnock`; integration means manually serializing the ABI v6
   binary input (header/formats/parts/holes) in Rust and parsing JSON output (plus mapping its placement
   convention: rotate about origin, then lower-left bbox at `(x_mm,y_mm)`, `docs/engine.md:55-58`). This is
   doable (the C ABI is simple and well documented), but it is bespoke FFI/serialization code and a second
   format to maintain.
4. **No 45° rotations.** The input’s `rotation_step` accepts only 90, 180, or 0
   (`docs/input-format.md:19`); the README lists `(0,90,180,270)`, `(0,180)`, `(0,)`
   (`README.md:57`). LaserNest supports 4 or 8 poses (`src/model.rs:164-175`), so the 8-pose/45° mode would
   be lost or need a separate fallback. `normalise` only straightens parts drawn at an odd angle to a
   smallest bounding rectangle under 90° stepping (`docs/input-format.md:25`); it is not arbitrary 45°
   rotation support.
5. **Preset timing is coarse and not cancellable.** Presets target about 10 s / 60 s / 600 s on the largest
   public benchmark instances, with the longest observed runs 13.46 s / 92.17 s / 828.44 s
   (`README.md:66-74`). The input has only `preset` (0/1/2) and `search`; there is no custom work/time limit
   or progress/cancel callback; the engine runs synchronously on one thread (`include/dunnock.h`,
   `docs/input-format.md:13-28`). LaserNest’s Quick/Balanced/Thorough budgets (5/15/40 s) do not map cleanly;
   “thorough” is a 10-minute-class call. A background worker can hide the UI block, but cannot cancel it.
6. **Precision/hole cleaning.** The engine works in integers at 1 µm (`docs/engine.md:76`); Clipper2 round
   joins can sit up to 2 µm inside arcs (`:79-82`), and holes that are not simple at 1 µm are ignored
   (`:85-87`). LaserNest currently works at 6 decimal mm and has exact geometry validation. This is probably
   acceptable for cutting but must be checked against the app’s validator and tolerance.
7. **Maturity/licence:** first public version 2.0.0, repo created 2026-12-13, 2 stars at check, company
   backed and benchmarked. Apache-2.0 is permissive; include `LICENSE`, `NOTICE`, and Clipper2’s BSL-1.0
   licence (`NOTICE:1-17`; `README.md:134-137`). No copyleft.

**Verdict:** algorithmically the strongest fallback for feature parity (holes + part-in-hole + multi-sheet +
separate edge margin), and licence-wise clean. **But it cannot be linked into the current MSVC single-exe
build as a static dependency.** It is viable only if the product accepts a MinGW-built `dunnock.dll` sidecar
(or a Windows GNU/static build or an unsupported patched MSVC build), and accepts losing 45° rotations or
keeping u-nesting for that mode. Otherwise use it as an offline benchmark oracle, not a shipping dependency.

If pursued, the smallest spike is: cross-build `dunnock.dll` from the pinned v2.0.0 source with MinGW, call
it from a Rust `extern "C"`/`libloading` test harness on one real LaserNest group, validate the returned
outlines with the existing exact validator, and measure sheet count vs u-nesting. Do not change the
production build target until that spike passes.

---

## 5. Other engines — evidence and why they are reference-only

- **Deepnest-next** (`https://github.com/deepnest-next/deepnest`): MIT (`README.md:103`). True-shape,
  “Small parts can go into the holes of bigger ones” (`:40`), “Multiple sheets … deepnest fills them one
  after another” (`:47`), C++ NFP core (`:49`). It is an Electron desktop app; Deepnest 2.0’s Rust engine is
  “in development” (`:88-89`). A real 2026 bug in part-in-hole exports (issue #229) was fixed; that shows
  the feature is actively maintained, but it is still app-level. No embeddable library/runtime for a
  pure-Rust portable exe.
- **Deepnest-rust** (`https://github.com/streetgt/deepnest-rust`): Rust port, “crates/deepnest-core — the
  nesting engine as a library” (`README.md:61`), multiple sheets, irregular sheets, sheets with holes and a
  containment tree (`:142-154`). Released under **GPL-3.0-or-later** (`:204-209`). A link into the MIT
  product would impose GPL on the combined distribution; not acceptable without a deliberate product
  relicense. Also created 2026-11-30 and very early (2 stars).
- **Deepnest-rs / opennest-rs** (`https://github.com/capret/Deepnest-rs`): MIT Tauri port, native Rust
  `crates/nest` engine (`README.md:1-6,24-35,55-66`), but a desktop-app port with Tauri/webview and
  Node-based build requirements; not a published library. Reference only.
- **SVGnest** (`https://github.com/Jack000/SVGnest`): MIT (`LICENSE.txt`), browser JavaScript. Minimizes
  number of bins (`readme.md:20,83-84`), optional part-in-part (`:104`), but recursive placement is
  explicitly not implemented (`:111`). No library API; browser runtime. Reference algorithm.
- **libnest2d** (`https://github.com/Ultimaker/libnest2d`): LGPLv3 (`README.md:28-32`), C++ header-only.
  Multi-bin nesting returns a bin count (`README.md:193`; tests `tests/test.cpp:569-587`). Item polygons
  carry holes, but the NFP placer’s `explore_holes` option says: “This will only work if a suitable nfp
  implementation is provided. The library has no such implementation right now.”
  (`include/libnest2d/placers/nfpplacer.hpp:79-86`). So multi-bin exists, but part-in-hole is not usable
  out of the box; LGPL + C++ toolchain are further costs. Not recommended.
- **PackingSolver** (`https://github.com/fontanf/packingsolver`): MIT (`README.md:7`), C++ library, CLI,
  Python package, browser build (`:33`). Supports irregular shapes with holes, defects, item-item/bin/defect
  spacing, and bin packing/variable-sized bin packing (`:40,56,62-63`). It is the most complete general
  solver found, but it is C++/Python, not a pure-Rust embed; part-in-hole is not advertised as a distinct
  feature (holes/defects are). Best used as a benchmark oracle or a future C++/FFI project, not the
  portable exe’s dependency.
- **Nest2D:** no single permissively licensed embeddable engine under this name was found. Public hits are a
  Vue app (`VovaStelmashchuk/nest2d`, MIT, but app-level), an AGPL-3.0 Python package
  (`EthanRosenthal/nest2D`), and an unlicensed binary release repo (`LiangYi0921/nesting2d-releases`).
  The usable open-source C++ library in this space is libnest2d.
- **snugly** (`https://github.com/Azazel-Labs/snugly`): MIT-0, Rust, MSRV 1.88. It is a deterministic 2D
  **atlas/UV** packer: irregular outlines are represented by per-column/row masks, with options for
  `fill_holes` and `nest_in_holes` (`README.md:19-30,70-110`). It has one atlas target, not multiple
  1500×3000 sheets, and its geometry is raster/grid-based rather than exact polygon NFP. Not suitable as the
  product nesting engine; useful only as an idea/reference for hole-filling heuristics.

---

## 6. Recommendation and decision gate

### 6.1 What to do

1. **Keep u-nesting 0.31.0 as the production baseline.** It is the only already-integrated engine with the
   full feature set, and the app has independent `check_layout` + `validate.rs` gates around it.
2. **Spike Osprey (`bin-packing` 0.9.1) first.** It is the smallest, most direct pure-Rust API that exposes
   item holes, part-in-hole, multi-sheet, independent spacing, and arbitrary rotation lists. Add it as a
   candidate behind the existing `EngineOutput` boundary; keep u-nesting as fallback until proven.
3. **If Osprey fails on real holed groups, spike Nestbolt core.** It has the strongest real-world
   part-in-hole evidence and a full multi-sheet engine, at the cost of a larger vendored integration.
4. **Treat ironnest as a hole-free/container-hole benchmark.** Do not adopt it as the general engine unless
   LaserNest is willing to (a) drop item holes/part-in-hole, or (b) fund a fork that adds per-item holes and a
   separate edge margin. Its licence/footprint are manageable; the model gap is the blocker.
5. **Treat Dunnock as the algorithmic fallback, gated on Windows packaging.** Only proceed if a MinGW DLL
   sidecar (or a deliberate switch to a GNU/static build) and losing 45° rotations are acceptable. Otherwise
   use it as a benchmark oracle to judge Osprey/u-nesting, not as a dependency.
6. **Do not integrate Sparrow.** It would be a regression in features (holes, part-in-hole, multi-sheet,
   edge margin), not an optimization.

### 6.2 Real-data spike acceptance criteria

Use a frozen set of real LaserNest groups, including:

- at least one group with holed parts and substantial part-in-hole nesting (the current app records
  `nested_parts` / `inside_hole`; `src/validate.rs:220-275`);
- the production 8 mm / 59-sheet-class group and a small/quick group;
- both 4-pose and 8-pose rotation settings.

For each candidate:

- all requested copies placed, no `unplaced`/`not_fitted`;
- every layout passes both the existing exact LaserNest validator and the engine’s independent readback
  (Osprey `validate_irregular`; Nestbolt’s validator; Dunnock’s placement re-check);
- sheets ≤ u-nesting on every group at comparable effort (the engine must not buy validity with extra
  sheets);
- wall time within the product’s current effort budgets, with no unexplained overrun beyond the chosen work
  budget; worker-thread responsiveness/cancel behavior recorded;
- count/report the number of parts inside holes, and compare with u-nesting so part-in-hole is not silently
  lost;
- record binary size/build time and, for Dunnock, the extra DLL and its load path.

If a candidate fails any validity/feature gate, do not integrate it; the existing u-nesting baseline stays.

### 6.3 Exact blockers, grouped

**Sparrow / jagua-rs**
- SPP only; one strip/layout/solution; no multi-bin optimizer.
- Item holes rejected at import; no part-in-hole.
- No fixed-obstacle API through Sparrow; jagua-rs container zones/BPP model exist but are not wired into
  Sparrow (`Strip` passes empty zones; Sparrow panics on non-`Exterior` hazards).
- Strip cannot be safely split at 1500 mm: no walls, no per-sheet margin, random split during compression.
- Only one `min_item_separation` offset; cannot express 10 mm edge + thickness gap separately.
- Not on crates.io; no open-source multi-sheet adaptation; closed-source BPP version is separate.

**Osprey (`bin-packing` 0.9.1)**
- MSRV 1.99 vs app’s declared 1.90.
- No wall-clock limit or cancel/progress; only work budgets. GUI effort mapping/product decision needed.
- Part-in-hole at production scale not demonstrated on LaserNest data; explicit positive test is small;
  large-order pocket test is weak.
- Young 0.x crate; pin/vendor; adapter and accepted-format policy (nested islands/multipolygons) needed.

**Nestbolt**
- Not on crates.io; `publish = false`; huge Git repo (~3.2 GB) if used as a Git dependency; use release
  source archive/sparse checkout.
- Larger project/import/export API; integration duplicates or bypasses LaserNest’s existing DXF pipeline.
- MSRV 1.98; larger dependency tree; pre-1.0 version churn.
- Part-in-hole rotation coupling; verify with the app’s per-group rotation setting.

**ironnest**
- **No per-item holes / general part-in-hole** (items are one outline; holes are container keep-outs;
  `prepare()` nests into a parent-as-container). Fatal for the current product model.
- **No independent edge margin** (single `min_sep` for part-part and part-boundary/hole).
- `publish = false`; MPL-2.0 vendoring + source-availability notices; no crates.io.
- Work-budget (not wall-clock) effort model; has cancel/progress, but effort mapping needs product design.
- Early (0.7.0, 6 stars) and no LaserNest/real-data validation yet.

**Dunnock**
- MSVC unsupported (`CMakeLists.txt:26-28`); Windows DLL is MinGW-w64; shared library only
  (`CMakeLists.txt:49`); single-exe/static-CRT build would need a DLL sidecar or a major target/build change.
- No Rust binding; manual binary ABI v6 serializer + JSON output parser + placement-convention mapping.
- Only 0/90/180/270° rotations; no 45° (8-pose) mode.
- Presets ~10/60/600 s, no custom budget/cancel/progress; one synchronous thread.
- 1 µm integer geometry/hole cleaning vs current 6-decimal mm exact geometry; validate tolerance.
- First public release 2.0.0 (v2.0.0), very young; Apache-2.0/BSL notices.

---

## 7. Evidence index (quick lookup)

**Local project**
- Current engine config: `src/nesting.rs:116-168`, `src/model.rs:110-175`, `Cargo.toml:14-21`.
- Current validation/nested-part counting: `src/validate.rs:127-170,220-275`.
- Single-exe/static CRT: `README.md:4-7`, `.cargo/config.toml:1-2`.
- Existing MPL handling: `THIRD_PARTY_NOTICES.md:14-17`, `licenses/crates/acadrust-0.7.0/`.
- u-nesting multi-strip/part-in-part: `u-nesting-d2-0.31.0/src/nester.rs:1370-1387` (docs on
  `solve_multi_strip`), `…/src/geometry.rs:78-127`; README `:218-225`; current adapter `src/nesting.rs:123-168`.

**Sparrow / jagua**
- Local clone commit `07f8bf5`; `research/sparrow-src/Cargo.toml:7-13,23,34-50`.
- `research/sparrow-src/README.md:15,106-112`; `src/optimizer/mod.rs:29-37,81`;
  `src/optimizer/compress.rs:64-72`; `src/optimizer/explore.rs:26-57`;
  `src/quantify/tracker.rs:76-81`; `src/eval/collision_loss.rs:90-94`.
- `jagua-rs-2.0.0/src/io/import.rs:47-55,73-78,99-107,144-214`; `src/io/ext_repr.rs:11`;
  `src/entities/container.rs:16-24,108-117,169-179`;
  `src/probs/spp/entities/{strip.rs:8-15,44-53; problem.rs:10-17,21-31,34-44; solution.rs:7-12}`;
  `src/probs/bpp/entities/{bin.rs:5-16; instance.rs:7-14; problem.rs:17-25}`; `src/probs/bpp/mod.rs:1-7`.
- Issues: #61 (closed-source BPP adaptation), #140 (multi-plate), #182 (not on crates.io), #187 (hole filling
  open), #196 (fixed forbidden zones open).

**Osprey (`bin-packing` 0.9.1)**
- Crate source inspected at `$TEMP/lasernest-solver-research/bin-packing-0.9.1`; GitHub main is release
  `fdba3d5`.
- `Cargo.toml:13-16,38,164-188`; `src/irregular/model.rs:60-77,97-117,119-138,140-148,172-217,250-276`.
- `src/irregular/mod.rs:73-82,116,192-204,324-341,459-481,897-918,2188-2197`;
  `src/irregular/engine.rs:583-598`; `src/irregular/engine/production.rs:119-126,251`.
- README main: `#L26` (Osprey holes/defects), `#L120` (Sparrow benchmark); crates.io `bin-packing` 0.9.1.
- GitHub: https://github.com/0xdoublesharp/bin-packing (commits: `fdba3d5`, 2026-12-23).

**Nestbolt**
- README: https://github.com/skulitom/Nestbolt/blob/main/README.md
  (`:22,80,138-145,179,198-206,26-32`); embedding docs `docs/EMBEDDING.md:3-10,43-48,148-216,296-311`;
  `Cargo.toml:7-12,20,29`; `crates/core/Cargo.toml` features/deps.
- Git dependency size issue: https://github.com/skulitom/Nestbolt/issues/13
- Build/usage: MIT; uses jagua-rs 2.0.0 (`bpp` + `spp`) and Sparrow Git revision
  `73c02f6…`; independent Clipper2 validator.

**ironnest**
- Local clone: `research/ironnest-src` at `a586131` (0.7.0, 2026-12-19); upstream
  https://github.com/TexasCoding/ironnest.
- `Cargo.toml:8-12` (edition 2024, MSRV 1.88, MPL-2.0); `crates/ironnest/Cargo.toml:7-8`
  (`publish = false`); `crates/optimizer/Cargo.toml`, `crates/geo/Cargo.toml`, `crates/cde/Cargo.toml`
  dependency lists.
- `crates/optimizer/src/lib.rs:453-464` (items = one outline; holes = container keep-out; single `min_sep`),
  `:475-484` (`nest` signature), `:930-938` (`nest_multi_with_config`), `pub struct Sheet`.
- README `:1-20,46-48,126-132,168-169`; `Cargo.lock` 59 packages (includes PyO3/dev).
- Local `cargo tree -p ironnest --target x86_64-pc-windows-msvc` used for the core tree above.

**Dunnock**
- Upstream: https://github.com/Polhem-AB/dunnock (v2.0.0, 2026-12-13/16, 2 stars).
- README `:5-12,55-59,66-74,79-83,101-127,134-137`; `CONTRIBUTING.md` for Windows/MinGW;
  `CMakeLists.txt:26-28` (MSVC fatal), `:49` (SHARED), `:77-80` (static runtime in DLL);
  `.github/workflows/ci.yml:66-81` (MinGW DLL cross-build); `tools/build-windows-dll.sh`;
  `include/dunnock.h` (4 C functions, ABI 6); `docs/input-format.md:13-28,61-64` (rotation_step; holes);
  `docs/engine.md:55-58,76-87,126-140`; `NOTICE:1-17`.
- Apache-2.0 + Clipper2 Boost-1.0; no Rust crate on crates.io.

**Other engines**
- Deepnest-next: https://github.com/deepnest-next/deepnest (`README.md:40,47,49,88-89,103`); issue #229.
- Deepnest-rust: https://github.com/streetgt/deepnest-rust (`README.md:61,142-154,204-209`; GPL).
- Deepnest-rs: https://github.com/capret/Deepnest-rs (`README.md:1-6,24-35,55-66`; MIT).
- SVGnest: https://github.com/Jack000/SVGnest (`readme.md:20,83-84,104,111`; MIT `LICENSE.txt`).
- libnest2d: https://github.com/Ultimaker/libnest2d (`README.md:28-32,193`);
  `include/libnest2d/placers/nfpplacer.hpp:79-86`; `tests/test.cpp:569-587`.
- PackingSolver: https://github.com/fontanf/packingsolver (`README.md:7,33,40,56,62-63`; MIT).
- snugly: https://github.com/Azazel-Labs/snugly (`README.md:19-30,70-110`; MIT-0).

---

*Research note only. No product code, Cargo manifest, or `dist/` artifact was modified. The local clones and
crate caches are evidence; `bin-packing`/Nestbolt/Dunnock/ironnest were not added to the product and no
benchmarks were run as part of this note.*
