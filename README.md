# LaserNest — pure Rust + Iced

LaserNest turns a folder of PDMFABEXPORT `.dxf` cut files into optimized cutting layouts on
1500 × 3000 mm sheets. It is a pure Rust desktop application: **acadrust** reads and writes the
DXFs, the general **NestBolt** fixed-sheet engine provides true-shape placement (with a
geometry-detected **staircase comb** specialist for repeated long L profiles and **u-nesting** as
fallback), and **Iced 0.14** renders the desktop UI. Flat-pattern parts may be **mirrored by
default**: the layout, exact validation, DXF cut file, reports and previews all carry the
reflected geometry, and mirrored pieces are marked. There is no Node/Deepnest, Python, Java,
browser or external solver process in the product; the Windows release is a single portable `.exe`
with the C runtime linked statically.

The app parses `<item>_<description>_<thickness>mm_<material>_<quantity>stk.dxf` filenames, groups
parts by material and thickness, keeps every group on its own sheets, nests all requested copies,
validates every placement against the exact extracted contours, and writes supplier cut DXFs for
every sheet (with a closed 1500 × 3000 mm stock outline by default), a **vector PDF report with
selectable text**, PNG previews and audit reports.

After a run, the built-in **sheet editor** supports the last human touch-up step: select a part,
drag it with snapping, rotate it, watch the exact edge clearance, neighbour gap and remaining
clean scrap update live, then apply. The edited sheet is re-validated exactly and the whole output
package (DXFs, PDF, reports) is regenerated.

**Repository:** <https://github.com/nelinnemann/rustlasernest>  
**Release downloads:** <https://github.com/nelinnemann/rustlasernest/releases/tag/v0.2.0> — portable
Windows app, DXF hand-off sets and vector PDF reports.  
**Release notes:** [docs/RELEASE_NOTES_0.2.0.md](docs/RELEASE_NOTES_0.2.0.md)

---

## Measured on the real 2026-12-22 dataset

Input: `C:\Users\NielsLinnemann\Documents\Laser\2026-12-22` (the local corpus; not included in the
repository) — 69 DXF files, 1,326 pieces in 10 material/thickness groups. Default settings:
1500 × 3000 mm stock, 10 mm edge clearance, 1.0 × thickness part spacing, hole nesting on,
4 rotations (90° steps), Balanced effort.

| Result | Value |
|---|---|
| Stock sheets | **55** (previous Rust build: 59; Python/Deepnest reference: 60) |
| Pieces placed | **1,326 / 1,326** (every source copy exactly once) |
| Parts nested inside cutouts | **56** (16 × 10179 holdplate + 40 × 10234 roundel) |
| Net material utilisation | **69.1 %** (previous Rust build: 64.5 %) |
| Measured minimum part gap | **1.000 mm** (required 1.0 mm = 1.0 × 1 mm) |
| Minimum part-to-stock-edge distance | **10.000 mm** (required 10 mm) |
| 8 mm L-profile layout | **Staircase comb** (true-shape): envelope 9 sheets → **2 sheets**, 24 L-flanges per sheet (12 descending + 12 ascending) interlocked in two staircases, 44 small parts in the gaps; 46 pieces per sheet |
| Mirroring | Allowed by default; **8 flat patterns mirrored** (four per sheet, all `10285`), giving both 8 mm sheets the same balanced 12 + 12 staircase; reported per piece and marked `M` in previews/editor |
| 8 mm clean offcut | **1500 × 472 mm** full-width top strip on **both** 8 mm sheets; exact 8.000 mm gap and 10.000 mm edge in the Rust validator |
| Quality review | **0 of 51** multi-sheet sheets flagged; **32** clean end offcuts totalling **41.86 m²** tracked as reusable |
| Nested cut-island warning | 1 file flagged: `PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf` |
| Full Balanced run (incl. previews, PDF, reports) | **57.6 s**; the 45 s NestBolt candidate on the 8 mm group still runs before the comb candidate is compared |
| Edge clearance | Target **10 mm**; manufacturer accepts 5–10 mm and prefers 10 mm |
| Manual touch-up editor | Select / drag / snap / rotate with exact edge + gap enforcement, live clearance and scrap readout, Apply regenerates the package |
| Touch-up demo (1 mm S235JR sheet 11, piece 20 moved above 27) | Clean top offcut 1500 × 579 → **1500 × 1109 mm**; largest clean rectangle 1201 × 1187 (1.43 m²) → **1500 × 1109 (1.66 m²)**; largest square anywhere 1187 → 1109 mm |
| DXF export | **55 sheet DXFs** (one per stock sheet), each with a closed **1500 × 3000 mm** stock outline; default outline is on layer `0` (cut with the parts), with layer `STOCK` reference or none selectable |
| Vector report PDF | **56 pages**, **0 raster images**, selectable/searchable text, embedded Fira Sans subsets, 720 × 1008 pt pages; **4,859,810 bytes** |

The 8 mm layout is deterministic: the staircase comb places both L staircases at fixed pitch and the
small parts in fixed gap rectangles, so repeated runs give the same 2 sheets, 46 pieces per sheet,
8.000 mm gap and 10.000 mm edge. The general NestBolt candidate still runs first (45 s at Balanced)
and can produce a different valid two-sheet arrangement from run to run; the comb candidate wins
ties on sheet count.

Per-group sheet counts:

| Group | Sheets | Pieces | Nested | Engine |
|---|---:|---:|---:|---|
| DX51D+Z275 1 mm | 1 | 40 | 0 | envelope |
| S235JR 1 mm | 11 | 300 | 0 | envelope |
| S235JR 1.5 mm | 3 | 77 | 0 | envelope |
| S235JR 2 mm | 3 | 64 | 0 | envelope |
| S235JR 3 mm | 5 | 144 | 0 | envelope |
| S235JR 4 mm | 27 | 433 | 56 | envelope + hole nesting |
| S235JR 6 mm | 1 | 128 | 0 | envelope |
| S235JR 8 mm | 2 | 92 | 0 | true-shape (staircase comb) |
| S235JR 10 mm | 1 | 24 | 0 | envelope |
| S235JR 12 mm | 1 | 24 | 0 | envelope |
| **Total** | **55** | **1,326** | **56** | |

`Quick` effort (envelope packer only, no comb or NestBolt) gives **62 sheets** in 7.3 s. `Balanced`
uses a 45 s NestBolt budget where the general search can reduce sheets and also tries the staircase
comb for eligible L-profile groups; `Thorough` raises the NestBolt budget to 90 s and also tries
groups only one sheet above the net-area lower bound.

The 8 mm result is the key specialist win. The group has 48 long L-flanges plus 44 small parts; with
the default quarter-turn rotations each 2068 mm leg exceeds the 1480 mm usable width, so it must run
along the 3000 mm sheet. 48 legs at even the minimum 30 mm leg width plus the 8 mm gap need
48 × 38 = 1,824 mm across the sheet, more than the 1480 mm usable width; at least two sheets are
therefore required. The **staircase comb** candidate detects the L profiles from their outer
contours, measures the leg/foot thickness to derive the pitch (gap + leg + 1.0 mm safety), assigns
each part a descending or ascending role, mirrors flat patterns where that is needed to balance the
two roles, lays out two interlocked staircases per sheet, and packs the remaining parts into the
computed gap rectangles. On this dataset both sheets are identical in structure: 12 descending and
12 ascending L-flanges plus 22 small parts, with a 1500 × 472 mm clean top strip. The general
NestBolt search also reaches 2 sheets, but even with mirroring, seeds and search-option trials it did
not produce this staircase; the comb candidate wins the tie. Nothing about the 8 mm parts is
hard-coded: the test suite also runs the candidate on a synthetic L group with different stock and
part dimensions, and declines groups that are not made of long-armed L profiles.

The 4 mm and 1 mm sheet counts were also checked with independent general engines (table below).
Neither found a sheet-count reduction, so those groups stay at **27** and **11**. The 4 mm layout in
this package keeps the 10 mm target; NestBolt's fit guard is slightly stricter for the 1479.8 mm-wide
`Toplåg_2` part, so the exact envelope engine retains that group. The manufacturer's 5–10 mm edge
window means a 9.805 mm trial layout would be acceptable if it ever reduced sheets; it did not, so
the package keeps 10 mm everywhere.

The quality review is deliberately independent of sheet-count optimality, but it does not treat a
clean removable offcut as waste. Low-use sheets whose empty area is squished into a full-width end
strip are reported as reusable offcuts rather than flagged. The staircase-comb layout leaves a clean
1500 × 472 mm top strip on **both** 8 mm sheets, so they are reported as reusable offcuts; **no**
multi-sheet sheet is flagged on this run. See
[Quality review, reusable end offcuts and low-utilisation flags](#quality-review-reusable-end-offcuts-and-low-utilisation-flags).

Preview examples from the final run (`docs/screenshots/`):

| Summary | 8 mm staircase-comb sheet 01 |
|---|---|
| ![Summary page](docs/screenshots/final-summary.png) | ![8 mm sheet](docs/screenshots/final-8mm-sheet-01.png) |

| 4 mm part-in-hole sheet | 4 mm nested-island (Chock) sheet 13 |
|---|---|
| ![Nested parts](docs/screenshots/final-4mm-nested-sheet-04.png) | ![Chock part](docs/screenshots/final-4mm-chock-sheet-13.png) |

---

## Quick start

### Desktop GUI

Run `LaserNest.exe` (in `dist\LaserNest\` after packaging, or `target\release\LaserNest.exe`).

1. Choose the DXF folder (the folder directly containing the PDMFABEXPORT DXFs).
2. Adjust **Edge clearance** (default 10 mm; the current manufacturer accepts 5–10 mm and prefers
   10 mm), **Part spacing** (0.5–2.0 × thickness, default 1.0),
   **Nest smaller parts inside cutouts**, **Allowed rotations** (4 × 90° or 8 × 45°),
   **Allow mirrored flat-pattern parts** (on by default; requires Balanced or Thorough to be used by
   the true-shape engines) and **Search effort** (Quick / Balanced / Thorough). Under **Stock outline
   in DXF**, choose **Cut on layer 0** (default), **Reference layer STOCK**, or **No stock outline**.
3. Press **Create layouts**. Progress, elapsed time and the current stage are shown while the
   pipeline runs on a background thread; the window stays responsive.
4. When done, inspect the summary and every sheet with the preview viewer (Summary page first, then
   one page per sheet; Prev/Next and page picker). The summary shows group quality and offcut notes;
   mirrored pieces carry an `M` suffix on their badge and each affected sheet has a mirroring note. Use
   **Open output folder** or **Open preview PDF** to hand the package to the workshop. The RESULT
   card's **DXF SHEETS** section shows how many DXFs were written and which stock outline they
   contain; **Open DXF folder** opens the generated `dxf/` folder, and **Save DXF set…** copies all
   sheet DXFs plus a `DXF_README.txt` into a new timestamped `LaserNest_DXF_…` folder under the
   destination you choose.
5. For a last human touch-up, open a sheet page and press **Edit sheet**. Click a part to select it,
   drag it to move (it snaps to exact edge/gap targets), rotate with the two buttons, and watch the
   live edge clearance, nearest-part gap and scrap measurements. **Apply & regenerate** re-validates
   the whole layout and rewrites the package; **Cancel** discards edits. An invalid drop or rotation
   is shown in red and reverted, never committed or exported.
6. Nested-island files are called out in an amber banner (and on the summary page / in reports).

Editing the source folder clears a stale result; previous output is never overwritten because each
GUI run creates a new timestamped output folder inside the source folder.

### Command line

Passing `--source` (or `--cli`) runs batch mode; running with no arguments opens the GUI.

```powershell
# Default Balanced run; output goes into a new LaserNest_Output_YYYYMMDD-HHMMSS folder in the source folder
LaserNest.exe --source "C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"

# Explicit new output folder, edge clearance 5 mm (manufacturer minimum), spacing 1.5 x thickness
LaserNest.exe --source "C:\path\to\dxf" --output "C:\path\to\new-output" `
  --edge 5 --gap-multiplier 1.5 --no-hole-nesting

# Fast envelope-only pass; 8 rotations (45-degree steps); extra effort
LaserNest.exe --source "C:\path\to\dxf" --effort quick
LaserNest.exe --source "C:\path\to\dxf" --rotations 8 --effort thorough

# Keep the stock outline on a separate reference layer (not cut with the parts), or omit it
LaserNest.exe --source "C:\path\to\dxf" --stock-border reference
LaserNest.exe --source "C:\path\to\dxf" --stock-border none

# Flat-pattern mirroring is allowed by default; this forbids reflected parts
LaserNest.exe --source "C:\path\to\dxf" --no-mirror

LaserNest.exe --help
```

| Option | Meaning |
|---|---|
| `--source <folder>` | Folder directly containing the `.dxf` files; selects CLI mode. |
| `--output <folder>` | Output folder; must be new or empty. Default: new timestamped folder inside the source folder. |
| `--edge <mm>` | Required clearance from every stock edge (default 10 mm; manufacturer accepts 5–10 mm). |
| `--gap-multiplier <x>` | Part-to-part spacing as a multiple of material thickness, 0.5–2.0 (default 1.0). |
| `--no-hole-nesting` | Disable exact part-in-hole pre-nesting and engine part-in-part placement. |
| `--rotations <4\|8>` | 4 = 90° steps (default), 8 = 45° steps. |
| `--effort <quick\|balanced\|thorough>` | Quick = envelope only; Balanced = envelope + 45 s NestBolt true-shape search where it can reduce sheets + staircase comb for repeated L profiles; Thorough = 90 s NestBolt budget and tries every eligible group. |
| `--no-mirror` | Forbid mirrored flat patterns (default: mirroring allowed). The 8 mm staircase comb needs mirroring to balance its two handed staircases; with this flag it is skipped and the general true-shape search is used. |
| `--stock-width`, `--stock-length` | Stock size in mm (defaults 1500 × 3000; the GUI uses 1500 × 3000). |
| `--stock-border <cut\|reference\|none>` | Stock outline in every sheet DXF: `cut` = closed stock rectangle on layer `0` with the parts (default), `reference` = same rectangle on layer `STOCK`, `none` = parts only. |
| `--cli` | Force CLI mode (with `--source`). |

CLI exit codes: `0` success, `1` processing/validation/write failure, `2` invalid arguments/options.
Progress goes to stderr, the readable summary and output paths go to stdout. Any error aborts
without producing a partial layout package; input DXFs are never modified.

---

## Output package

Every successful run writes a new folder (default `LaserNest_Output_YYYYMMDD-HHMMSS` inside the
source folder):

| File / folder | Contents |
|---|---|
| `dxf/LaserNest_<group>_Sheet_<nn>_of_<mm>.dxf` | Cut file per stock sheet in millimetres (R2010 DXF written by acadrust and verified by read-back): all part contours on layer `0`, plus a closed **1500 × 3000 mm** stock outline. Mirrored parts are written as the **reflected** outline, matching the validated placement. The default outline is on layer `0` (cut with the parts); `--stock-border reference` puts it on layer `STOCK`, `--stock-border none` omits it. The outline is the only extra entity; no labels, dimensions or title block. |
| `LaserNest_Preview.pdf` | **Vector** report: summary page followed by one inspection page per sheet (56 pages for the real run). Real vector paths and text with embedded Fira Sans subsets; no raster images. 720 × 1008 pt pages. |
| `previews/Summary.png` | Summary page: settings, totals, per-group table, quality/offcut notes, nested-island warning, legend. |
| `previews/LaserNest_<group>_Sheet_<nn>_of_<mm>.png` | Per-sheet inspection image (1500 × 2100 px), part-number badges, orange outlines for parts inside cutouts. |
| `previews/index.json` | Page order and sheet metadata (group, pieces, engine, utilisation, DXF path). |
| `packing_report.csv` | One row per placed piece: item, description, source file, copy, sheet, part number, bounding box, rotation, **`Mirrored`** (`yes`/`no`), origin, size, net area, in-hole flag, engine, DXF/preview links, nested-island flag, orientation correction and source material. |
| `sheet_summary.csv` | One row per sheet: pieces, net/stock/scrap area, utilisation, group-average utilisation, quality flag, clean-end-offcut edge/length/depth/area, nested-in-cutout count, engine, DXF/preview links. |
| `summary.txt` | Human-readable settings, totals, group table with quality notes, quality review, reusable-end-offcut list, validation statement, nested-island warning and file map. |
| `run_info.json` | Complete audit record: settings (including `allow_mirror`), totals (including `mirrored_pieces`), validation metrics, quality-review flags and remnants, per-group candidates/engine details (mirroring allowed and mirrored count), manual touch-ups, source-file SHA-256 hashes and dimensions, page index, and an `export` object (`dxf_files`, `dxf_folder`, `stock_border`, `stock_border_layer`, `stock_border_size_mm`, `stock_border_description`, `pdf_graphics`). |

CSV files are UTF-8 with BOM for Excel. `packing_report.csv` adds audit columns beyond the earlier
app: `Mirrored`, `Has_Nested_Islands`, `Origin_X_mm` / `Origin_Y_mm` (the placement origin used by
the DXF writer), `Orientation_Correction_deg` and `Source_Material`. `X_mm`/`Y_mm` remain the
transformed bounding-box minimum. A placement's local origin is the lower-left corner of the part's
extracted bounding box; for a mirrored part the outline is reflected in local X, then rotated
counter-clockwise about that origin, then translated. Rotated, auto-aligned parts have their bounding
box and origin in the **aligned** frame.

Preview pages (PNG and PDF) are for inspection only, not for measurement. Cut DXFs contain the part
contours plus the chosen stock outline; they contain no labels, dimensions, bend annotations or
title block. The PNG previews are raster inspection images; the PDF report is generated from the
same SVG pages as vector paths and embedded-font text.

---

## How it works

### Input and geometry

* **acadrust 0.7** reads the DXF. `$INSUNITS` must be 4 (mm); any non-millimetre file is rejected.
  Only model-space entities on layer `0` are cut geometry. Supported cut entities: `LINE`, `CIRCLE`,
  `ARC`, `SPLINE`, `ELLIPSE`, `LWPOLYLINE`. Unsupported cut entities (e.g. `POINT`, `TEXT`, `HATCH`)
  fail the batch with the entity type named; they are never silently skipped. Annotations on other
  layers (`Bends Up/Down`, `Overall Dimensions`, …) are ignored.
* Flat patterns are projected rigidly to local XY from XY, XZ/YZ, or an arbitrary oblique plane.
  OCS/WCS conventions are honoured. Arcs and circles are sampled on the same vertex density pattern
  as the reference ezdxf path flattening; tolerance is ≤ 0.02 mm chord error. The oblique-plane clamp
  `10251` is extracted 90° rotated relative to the earlier Python reference; both are rigid
  projections and the orientation is consistent for nesting.
* `geo-polygonize-core` stitches cut lines into the material polygon with its top-level cutouts.
  Contours that only form loose islands inside a cutout are detected and flagged; geometry extraction
  still succeeds. Multiple separate outer parts in one DXF are rejected.
* A source outline drawn off-axis is rigidly rotated to its minimum-area bounding rectangle before
  orientation testing when the tilt is at least 0.5° and the axis-aligned envelope wastes at least
  1 % of the oriented rectangle. The applied angle is reported per part. On the real data this
  corrects `10288_Bukket_Plade_m._Lem_f._Aske_2000mm_4mm_S235JR_4stk.dxf` by **−8.29°** (its envelope
  shrinks from 1030.5 × 2087.2 mm to about 750 × 2000 mm); all other parts are unchanged.
* The filename material token `Steel` is treated as the actual material **S235JR** (confirmed
  source-data alias for `10030_Lemplade_f._Askeinspektion_4mm_Steel_16stk.dxf`). The raw token is
  preserved as `Source_Material`; grouping and reports use S235JR. No other material labels are
  remapped.
* Filename duplicates/errors, unreadable files, non-mm units, malformed contours and oversize parts
  abort the whole batch before any output is written (fail-closed).

### Mirroring flat patterns

Flat sheet-metal patterns are asymmetric, so a reflected copy is a physically different part. Earlier
builds forced every placement to be a pure rotation, which makes handed groups hard to interlock. As
of this build, **mirroring is allowed by default** (`allow_mirror = true`; GUI **Allow mirrored
flat-pattern parts**, CLI `--no-mirror` to forbid it):

* A mirrored placement reflects the extracted material outline and every cut primitive in local X,
  then rotates and translates it. Cutouts and holes are reflected with the part, and ring winding is
  reversed so polygons remain valid. The same transform is used by the exact validator, the DXF
  writer, the preview renderer, the touch-up editor and the apply/regenerate path.
* The NestBolt adapter receives `allow_mirror`; the staircase comb mirrors only the parts that need
  the opposite handedness to balance its two roles. On the real 8 mm group that is **8 of the 16
  `10285` flanges** (four per sheet); all 48 L-flanges become compatible handed profiles. The
  envelope packer and the u-nesting fallback place unmirrored parts.
* `packing_report.csv` has a `Mirrored` column; preview badges append `M` to mirrored part numbers and
  each affected sheet gets a note (`N mirrored flat part(s); 'M' badge suffix marks them.`). The cut
  DXF uses the reflected outline. Editor labels show `#<n>M`, and the selected-part panel shows
  `Mirrored`. `summary.txt`, `run_info.json` (`settings.allow_mirror`, `totals.mirrored_pieces`,
  candidate details) and the summary page record mirroring; the summary page setting reads
  `Mirror flat patterns`.
* **Manufacturing check:** a mirrored flat pattern cuts correctly but a formed part will bend the
  opposite way unless that is intended. Review the `Mirrored` rows against the part's bend notes
  before cutting. `--no-mirror` (or clearing the checkbox) forbids reflected parts entirely; the
  8 mm staircase comb then declines the group and the general true-shape search runs instead (valid
  two-sheet result, 0 mirrored, different layout).

### Engines and selection

All groups are nested independently.

1. **Envelope + hole pre-nesting (always run).** Parts are packed by their axis-aligned bounding
   envelope with a MaxRects portfolio (Best/Short-Side, Best/Area, Bottom-Left, Best/Long-Side ×
   Area/Perimeter/Long-Side sorts, Bin-Best-Fit assignment) on a container enlarged by one part gap.
   This is fast and conservative. Before packing, whole smaller parts are placed into large cutouts
   using exact material geometry and an inward clearance of 0.0499 mm beyond the required gap (one
   part directly per host cutout; a nested part can itself hold further parts). Cutouts of files
   flagged with nested cut islands are never used. The envelope engine supplies the Quick layout and
   is the fallback for every other group.
2. **General true-shape search (NestBolt 0.6.1, vendored pure Rust).** For an eligible group,
   LaserNest builds a NestBolt `Job` directly from the exact material outlines and holes, the
   configured rotations, the 1500 × 3000 mm stock and the per-side edge margins. NestBolt runs its
   fixed-sheet separator search, spills demand across as many sheets as needed, and natively supports
   parts with holes and placing smaller parts inside the cutouts of larger parts. Mirroring is
   passed through as `allow_mirror` (default allowed); every reflected result is mapped and validated
   like any other placement. Parts flagged with nested cut islands are presented as a solid outer
   contour for the search, so their cutouts remain closed (the cut geometry itself is unchanged).

   The search is a wall-clock search: **45 s** per eligible group at Balanced effort and **90 s** at
   Thorough. It is attempted when the fast envelope needs more than one sheet and is at least two
   sheets above the net-area lower bound (one sheet at Thorough), or when the envelope engine fails.
   The candidate must pass NestBolt's own independent validator and LaserNest's exact validator.
   The adapter accepts any concave outline, holes, cutouts and 4- or 8-pose rotation sets.

   On the real Balanced run this attempts the 8 mm group and the 4 mm group. The 8 mm group goes
   from 9 envelope sheets to **2 sheets / 92 pieces**; NestBolt reaches the two-sheet bound but does
   not find the staircase comb, so its candidate loses the tie to the comb (see below). The 4 mm
   group is rejected by NestBolt's edge-fit guard for the 1479.8 mm-wide `Toplåg_2` part at the
   10 mm target, so the exact envelope layout is retained at 10 mm. A separate 9.8 mm-margin
   NestBolt trial packed the same 4 mm group into 27 sheets at a measured 9.805 mm minimum edge;
   that is inside the manufacturer's 5–10 mm window but does not reduce sheets, so the shipped
   layout keeps 10 mm.
3. **Staircase comb candidate (Balanced/Thorough, geometry-detected).** For a group containing
   repeated long-armed L profiles, the comb candidate inspects each outer contour, measures the
   leg/foot thickness from the outer ring, and recognises the descending/ascending roles reachable
   with rotation and mirroring. It computes the pitch as gap + maximum leg thickness + 1.0 mm
   safety, splits the L parts evenly between the two roles (mirroring only when required and
   allowed; declining the candidate if mirroring is off and the natural handedness does not balance),
   and builds two interlocked staircases per sheet. The remaining parts are packed by their bounding
   envelopes into the free gap rectangles; the resulting layout is then validated exactly like any
   other candidate. On the real 8 mm group this gives **2 sheets of 46 pieces** (24 L-flanges + 22
   small parts per sheet), **8 mirrored `10285` flanges**, a 1500 × 472 mm clean top strip on each
   sheet, and exact 8.000 mm gap / 10.000 mm edge. The candidate declines groups where the L parts
   are not compatible, where the remaining parts do not fit the gaps, or where its output fails
   validation; the general engines are always retained. No part IDs, sizes or dataset names are
   hard-coded; a synthetic unit test covers a different L profile and stock size.
4. **u-nesting fallback.** If NestBolt does not yield a usable layout, the previous true-shape path
   remains: for groups with at most 12 distinct outlines and no pre-nested parts, a bottom-left
   baseline and an NFP-guided search use full outlines and cutouts, with part-in-part enabled only
   where a cutout can hold another part. `u-nesting::check_layout` checks those layouts.

   Candidate order is **fewest sheets first**; on a tie a true-shape layout wins, and on an equal
   sheet count the staircase comb wins over the general NestBolt candidate. The envelope candidate is
   always retained, so a failed or worse general search can never lose the fast layout.
   * **Quick**: envelope only.
   * **Balanced**: envelope + 45 s NestBolt candidate where it can reduce sheets + staircase comb
     candidate; NFP fallback only if NestBolt fails. On the real data total run time is **57.6 s**
     including previews/PDF; the 45 s NestBolt search still runs before the comb is compared.
   * **Thorough**: 90 s NestBolt budget and triggers also for groups one sheet above the area lower
     bound; comb candidate and NFP fallback as above.
5. **Exact validation (all engines).** Every candidate is re-checked before it can be exported:
   every source copy exactly once; every part inside the edge-clearance boundary; every pair of
   material regions at least the configured gap apart (measured with `geo` on the exact extracted
   contours, including parts nested in cutouts); nested-island parts treated as their full outer
   envelope; in-hole flags derived from actual containment. The validation tolerance is 0.005 mm for
   sheet bounds and 0.01 mm for the gap. If the envelope result fails, a valid true-shape result can
   still be used; if both fail, the batch fails with a diagnostic and no package is written.
6. **DXF export and read-back.** Cut DXFs are written by acadrust in millimetres, with exact
   `LINE`/`CIRCLE` primitives and `LWPOLYLINE` for flattened curves. Every part contour is on layer
   `0`; mirrored parts use the reflected outline. The stock outline chosen in the GUI/CLI is appended
   as one closed four-corner `LWPOLYLINE` (layer `0`, layer `STOCK` or omitted). Each file is re-read
   and checked for entity counts, units,
   layers, the exact stock rectangle and stock extents. The independent Python verifier additionally
   re-read all 55 real DXFs (**27,178 entities** = 27,123 part primitives + 55 stock outlines),
   checked counts, layers, units, stock-outline geometry, part extents and reconstructed geometry.

### Quality review, reusable end offcuts and low-utilisation flags

A sheet can be underfilled in two different ways. If all parts are squished toward one end and the
remaining free area is a full-width strip at the top/bottom (or a full-length strip at a side), that
strip is a clean offcut for the next customer. If the free area is fragmented inside the layout, it
is much harder to reuse. The review measures both.

* For every sheet, the largest clean end strip is measured after reserving the configured edge
  clearance as a cut allowance. A full-width top/bottom or full-length left/right strip at least
  **100 mm** deep/wide is counted as a reusable offcut. The threshold is an advisory review
  setting, not a cutting rule.
* A sheet is flagged only when it is in a multi-sheet group, uses **less than 60 %** net material,
  and has **no** reusable clean end offcut. `critical` is used below 50 %. Low-use sheets that
  leave a clean end strip are reported as reusable offcuts, not flagged.
* `sheet_summary.csv` gains `Group_Avg_Utilisation_pct`, `Quality_Flag`,
  `Reusable_Remnant_Edge`, `Reusable_Remnant_Edge_Length_mm`, `Reusable_Remnant_Depth_mm` and
  `Reusable_Remnant_Area_m2`.
* `summary.txt` has `QUALITY REVIEW` and `REUSABLE END OFFCUTS` sections; `run_info.json` has
  `quality_review.flags`, `quality_review.remnants`, per-sheet counts and total clean offcut area.
* Group rows in the summary page/text report show either the flag or the clean-offcut summary.

On the final run **32 sheets leave clean end offcuts totalling 41.86 m² gross** and **0 of 51**
multi-sheet sheets are flagged. Both 8 mm staircase-comb sheets leave a clean **1500 × 472 mm** top
offcut (0.71 m² each); the 44.3 % group utilisation is therefore reusable material, not fragmented
scrap. The 4 mm group's eleven low-utilisation sheets all leave clean end offcuts (largest
1500 × 980 mm); they are not flagged. Single-sheet groups (for example 10 mm, which is only 1.8 %
material) leave very large clean offcuts (10 mm: 1500 × 2840 mm, 4.26 m²) and are reported rather
than flagged.

The offcuts are gross stock rectangles measured after the 10 mm edge cut allowance; they still
need normal trimming for the next customer. Flags are advisory, never invalidate a layout, and are
not a claim that a better sheet count exists. The engine comparison below shows why the remaining
sheet counts were retained.

### Manual touch-up editor (drag, snap, rotate)

Automatic nesting still minimises **sheet count**; it does not search for the best offcut shape.
The editor is the last human touch-up step. It works on a copy of one validated sheet, and the
source DXFs are never modified.

Open a sheet page in the preview panel and press **Edit sheet**:

* **Select** — click a part. Parts nested inside a cutout move and rotate rigidly with their host;
  click empty space (without dragging) to clear the selection.
* **Drag to move** — the raw pointer delta is snapped to the nearest **valid** target within
  24 mm: exact stock-edge clearance, stock centre, left/right/centre alignment with another part,
  and exact gap contact (`other edge ± required gap`). If no valid target is near, the part moves
  freely. The label reports the chosen snap, for example `1.0 mm gap to part #27`.
* **Rotate** — `Rotate 90° left/right` (or 45° when 8 rotations are configured) turns the selection
  around its material bounding-box centre. If that lands outside the usable area or on a neighbour,
  the nearest valid snapped position within **900 mm** is used; for example the 77 × 1200 mm strip
  on sheet 11 rotates to a valid horizontal position at the right sheet edge and the 1 mm gap above
  part 27. If no valid position exists the rotation is rejected.
* **Auto-rotate on drag** — enabled by default and toggleable in the editor toolbar. If the current
  orientation cannot be placed validly at the pointer, the editor tries the allowed rotations,
  ignores orientations with an identical footprint (for example a square), searches for the nearest
  valid snapped position within **64 mm**, and prefers the previously chosen orientation (a 25 mm
  switching penalty) to avoid flicker. The label reports it, for example
  `auto-rotated 90° left; 1.0 mm gap to part #27`. If the current orientation fits, it is kept;
  the rotate buttons remain the explicit way to change orientation.
* **View** — drag empty space to pan, mouse wheel zooms around the pointer, `Fit view` returns to
  the full sheet.
* **Undo / Reset / Cancel / Apply & regenerate** — Undo restores the previous committed step; Reset
  returns to the generated layout; Cancel discards the edits and leaves the package untouched.

**Hard limits.** The configured edge clearance and part spacing are enforced as limits, not
suggestions. The editor shares the validator's tolerances (0.005 mm bounds, 0.01 mm gap) and
collision conventions (the full outer envelope for parts with nested cut islands). A drop or
rotation is committed only when the exact check passes; an invalid candidate is drawn red, its
reason is shown, and releasing the pointer reverts to the last valid sheet. Snapping itself uses
part bounding boxes — it is a placement aid — but validity is always decided by the exact material
contour check, so a snapped position is never assumed to be valid.

**Performance.** Dragging and rotating were optimised after the first editor build: the collision
index and rotated frames are built once at drag start, each pointer move checks only the moved
selection against cached static polygons, and the canvas caches the background and all non-selected
parts in a static layer so each drag frame redraws only the selected part and guides. On the release
build (`research/touchup_bench.rs`, log `research/touchup_bench_final.log`):

* 1 mm S235JR sheet 11 (27 parts): 20 drag moves in **6.9 ms total**, average **0.3 ms/move**
  (before the optimisation: 4.4 ms/move); rotate 90° in **8.3 ms**.
* Worst 4 mm sheet tested (58 placements, selected part with 2,317 vertices): 20 drag moves in
  **20.2 ms total**, average **1.0 ms/move**; a rejected rotation of that oversized part takes
  35–39 ms; a valid rotation of typical parts is 3–8 ms.
* Exact closest-point display geometry is computed on selection/release (6.8–11.5 ms on the parts
  above). During an active drag the numeric gap is still exact from the contour check and the gap
  guide uses a fast bounding-box line.
* Panning/zooming changes the view transform, so the static layer is rebuilt for those frames; the
  drag and rotation path itself reuses the cached static layer.

**Live readout.** The side panel updates while dragging:

* selected part number, item, description, bounding-box size, rotation and position;
* exact edge clearance: closest edge plus left/right/bottom/top distances and the required value;
* exact nearest-part distance and part number, with the required gap;
* the active snap label;
* the clean **end offcut** (same definition as the quality review) and the largest clean empty
  rectangle and square. Clean scrap boxes keep every part's box the configured edge clearance away
  from the scrap; on sheets with more than 80 parts these two scrap measurements refresh on drop
  while clearances remain live.

On the canvas the selected part is highlighted, the four edge distances are drawn as dimension
lines, the nearest part is outlined, and the gap guide is labelled with the exact measured gap
(exact closest points when idle; a bounding-box guide while dragging). Part numbers are shown on
every visible part.

**Apply and audit.** `Apply & regenerate` first re-checks the edited sheet identity (same stock,
material/thickness, clearance settings and exactly the original set of parts), then rebuilds
**every** group from its placements and runs the same fail-closed `validate_output` as the automatic
pipeline. Only after all groups pass are the cut DXFs, preview PNGs, PDF, packing report, sheet
summary, `summary.txt` and `run_info.json` rewritten — in the existing output folder, not a new
one. The edited group's engine becomes `<engine> + manual touch-up`; the audit gets a
`manual_touchup` entry (sheet, global sheet, group, original engine, timestamp, note), an appended
chosen candidate and a refreshed offcut group note. Untouched groups keep their placements exactly.

![Manual touch-up editor on 1 mm S235JR sheet 11](docs/screenshots/editor-sheet11.png)

The regenerated preview page records the edit (`Envelope + manual touch-up`, page 13/56) and shows
the larger clean top offcut:

![Touched-up 1 mm S235JR sheet 11 preview](docs/screenshots/touched-up-1mm-sheet-11.png)

**Measured example — the user's sheet 11.** The final 1 mm S235JR sheet 11 has 27 pieces of `10226`
and piece 20 is the vertical 77 × 1200 mm strip at x=1211, y=1211. In the release GUI:
select part 20 → `Rotate 90° left` (snaps to the right edge + 1 mm gap above part 27) → drag left
above row 27. The committed bounding box is **x=10..1210, y=1804..1881**, with exact edge 10.00 mm
and exact 1.00 mm gap to part 27.

| Measure | Before | After |
|---|---:|---:|
| Clean end offcut (top) | 1500 × 579 mm (0.87 m²) | **1500 × 1109 mm (1.66 m²)** |
| Largest clean empty rectangle | 1201 × 1187 mm (1.43 m²) | **1500 × 1109 mm (1.66 m²)** |
| Largest clean square anywhere | 1187 × 1187 mm | 1109 × 1109 mm |
| Reusable end-offcut area, group | 0.87 m² | 1.66 m² |

The trade-off is visible in the live panel: the removable full-width end offcut and largest clean
rectangle both grow, while the single largest square anywhere is slightly smaller (the old layout's
1201 × 1187 side pocket disappears). Whether a full-width 1500 × 1109 mm offcut is more useful than a
1201 × 1187 mm pocket is the user's call, and the editor now shows both numbers while parts are
moved. The touched-up demo package is
`C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-213511`; it passes
the independent verifier and still uses 55 sheets / 1,326 pieces, with 32 clean end offcuts totalling
**42.65 m²** and **0** quality flags. The automatic base package is
`C:\Users\NielsLinnemann\Documents\Laser\2026-12-22\LaserNest_Output_20261228-214144`.

The editor's smoke-test hooks are documented under
[Automation / smoke hook](#automation--smoke-hook).

#### Why 27 sheets on 4 mm and 11 on 1 mm are retained

The general engines were tested on the same data independently of the Rust pipeline:

| Group | Envelope (shipped) | NestBolt | Dunnock 2.0 fast | Dunnock 2.0 balanced | u-nesting NFP |
|---|---:|---:|---:|---:|---:|
| 8 mm S235JR | 9 | **2** | **2** (4.2 s) | — | 4 |
| 4 mm S235JR | **27** | 27 (9.8 mm margin trial) | 27 (4.2 s) | 27 (42.8 s) | 28 |
| 1 mm S235JR | **11** | — | 11 (0.01 s) | — | — |

NestBolt at the strict 10 mm target rejects the 4 mm group on its fit guard; the 10 mm envelope
layout is kept. Dunnock is a C++ shared-library engine and is used here only as a benchmark oracle,
not shipped. No tested engine reduced 4 mm below 27; the engines tested on 1 mm (envelope and
Dunnock) both gave 11. The remaining sheet counts are therefore retained with 10 mm edge clearance.
A 26-sheet shape packing is not proven impossible, only not found by the tested engines; sheet
count remains a heuristic result, not a global optimum proof.

### Winding and NFP fallback findings

The u-nesting fallback is sensitive to polygon winding. `geo-polygonize-core` emits the opposite
winding to Shapely/GEOS; restoring the reference convention (outer ring clockwise, holes
counter-clockwise, first vertex preserved) reduced the 8 mm group from 6 sheets to 4 in the earlier
NFP-only build. Curve sampling density also matters: arcs/circles are sampled to the same adaptive
vertex counts as the reference pipeline. The primary NestBolt engine consumes the exact polygons
directly; these notes remain for the fallback path documented in `src/nesting.rs` and
`src/dxf_io.rs`.

### Nested cut islands — important

Some PDMFABEXPORT files contain contours **inside** a cutout (for example concentric circles).
`PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf` has outer cutouts that contain loose inner
islands/rings. These inner contours are cut as loose scrap; they are **not** extra requested parts.
LaserNest:

* keeps every cut contour from the source in the output DXF;
* treats the whole outer envelope of that part as off limits to every other part (its cutouts are
  never used for part-in-hole nesting), so no part can be cut out of the loose islands;
* flags the file in `summary.txt`, `run_info.json`, the summary preview page and the GUI banner;
* adds `Has_Nested_Islands = yes` to the affected rows of `packing_report.csv`.

Check with the designer/supplier that both outer and inner contours should be cut before sending
the file to production.

---

## Verification

The full command-by-command verification record, with the final output path, hashes, logs,
engine-comparison evidence and independent-check measurements, is in
[docs/VERIFICATION.md](docs/VERIFICATION.md).

Release assets (`v0.2.0`):

* `LaserNest-portable-win64.zip` — the portable application (exe, README, verification record,
  screenshots and licences); all shipped hashes are in `SHA256SUMS.txt`.
* `LaserNest_DXF_20261228-214144.zip` — the 55-sheet hand-off DXF set for the automatic base run
  (`LaserNest_Output_20261228-214144`).
* `LaserNest_DXF_20261228-213511.zip` — the 55-sheet hand-off DXF set for the touched-up demo
  (`LaserNest_Output_20261228-213511`).
* `LaserNest_Preview_base_20261228-214144.pdf` and
  `LaserNest_Preview_demo_20261228-213511.pdf` — the two vector reports.

The same files are produced locally in `dist/` by `research/package_dist.ps1`. Build outputs
(`target/`, `dist/`) and generated research packages are not committed to the repository; see
[research/README.md](research/README.md) for the tracked verification scripts, probe crates and
evidence, and for how the real-corpus tests locate the DXF dataset.

Run from the project root:

```powershell
cargo test --lib                 # 71 unit tests (editor, geometry, quality, pipeline, mirroring, staircase comb, GUI logic, stock-border modes, ...)
cargo test --test dxf_contract   # 20 DXF extraction/writer contract tests (including mirrored cut geometry)
cargo test --test render         # 3 preview/PDF renderer tests
cargo test --test app            # 6 GUI form/validation/state integration tests
cargo test --test staircase      # 1 real 8 mm staircase-comb integration test
cargo test                       # all 101 tests
```

The real-corpus tests (two in `tests/dxf_contract.rs`, one in `tests/staircase.rs`) need the
PDMFABEXPORT dataset. They use `LASERNEST_SAMPLE_DIR` when set (otherwise the local 2026-12-22 path);
if the corpus is absent they print a skip message and return, and the remaining 98 tests still run.

What was verified on the final real-data package:

* **Rust exact validation** passed for all 55 sheets / 1,326 pieces: counts, edge clearance, pairwise
  gaps and in-hole containment. The selected 8 mm **staircase-comb** layout has 2 sheets, 24
  L-flanges per sheet (12 descending + 12 ascending), 46 pieces per sheet, 8 mirrored flat patterns,
  8.000 mm minimum gap and 10.000 mm minimum edge, with a clean 1500 × 472 mm top strip on each
  sheet. The general NestBolt candidate also reached 2 sheets; the comb candidate was selected on
  the tie. `--no-mirror` falls back to NestBolt (2 sheets, 0 mirrored, valid).
* **DXF round-trip** in `write_sheet_dxf`: 55 DXFs, **27,178 entities** = 27,123 part primitives on
  layer `0` + **55 closed 1500 × 3000 mm stock outlines** on layer `0`; `$INSUNITS=4`; part extents
  within stock; read-back by acadrust and ezdxf; 20 contract tests including XZ/oblique planes,
  reversed-extrusion circles, spline/arcs, LWPOLYLINE bulges, ellipses, rotations, nested-in-hole
  writers, a mirrored placement written as the reflected outline, malformed inputs and all three
  stock-outline modes (layer `0`, layer `STOCK`, omitted).
* **Independent Python verification** (`research/verify_output.py`): re-read all output DXFs, all
  reports, all previews and the PDF, reconstructed every placement from the packing report and the
  Python reference geometry (with the same source-orientation normalisation), and re-checked counts,
  copies, bbox agreement (including mirrored placements), edge clearance, pairwise clearance,
  in-hole flags, nested-island rows, the `Mirrored` column against `run_info.totals.mirrored_pieces`
  (8), PNG dimensions (1500 × 2100), stock-outline geometry/layer/count, PDF page count (56),
  vector-only PDF content and selectable text. **RESULT: PASS — every check passed.**
  Measured with the reference reconstruction: minimum pair gap 0.9911 mm for the nominal 1.0 mm gap
  and minimum stock-edge distance 9.980 mm, both on the 90°-compensated oblique clamp `10251`; the
  **8 mm group measures 7.99 mm** minimum gap and 10.0 mm edge. These
  differences are within the ≤ 0.02 mm curve-flattening tolerance and the reference-extraction
  difference (max report bbox delta 0.020 mm, max DXF extent violation 0.0049 mm). The Rust
  validation measured 1.000 mm / 10.000 mm on the output contour polygons themselves (8.000 mm for
  the 8 mm comb).
* **Vector PDF**: independent pypdf inspection of the 56-page report found **0 raster images** and
  **0 `/Subtype /Image` XObjects**, 112 embedded TrueType font subsets (`/FontFile2`) with
  `/ToUnicode` maps, and **49,943 characters** of extractable text. The summary page contains
  selectable `Nesting summary`/`LaserNest` text, and every sheet page contains its own DXF filename.
  PyMuPDF rendered sample pages 1, 2 and 13 independently with dark-pixel ratios 0.1168, 0.1244 and
  0.1202 (a blank-page regression would give 0); pages 1 and 13 were also visually inspected. The
  page content scales each 1 × 1 pt SVG form XObject to the full 720 × 1008 pt page. The renderer
  test additionally checks the page transform, zero image XObjects, embedded fonts and byte-identical
  output across runs (`tests/render.rs`). The PNG previews remain raster.
* **Stock outline selection**: the default `cut` mode is verified on all 55 sheets above.
  `--stock-border reference` and `--stock-border none` were run on a 5-file / 4-sheet subset
  (`research/stock-border-smoke/`); the same independent verifier returned `RESULT: PASS` for both:
  **reference** = 1,104 entities with 4 closed outlines on layer `STOCK`, **none** = 1,100 entities
  and 0 outlines. `--stock-border bogus` is rejected with exit code 2. Logs:
  `research/verify_stock_border_reference.log`, `research/verify_stock_border_none.log`.
* **Engine comparison and staircase research**: NestBolt 0.6.1, Dunnock 2.0 (fast/balanced), Osprey
  0.9.1 and ironnest 0.7.0 were tested on the real groups; results and the reason for the final
  engine choice are in `docs/VERIFICATION.md`. The 8 mm staircase candidate was added after a
  structured NestBolt experiment (28 runs varying orientation set, seed, effort and mirroring; see
  `research/lprobe/FINDINGS.md`) produced valid two-sheet layouts but never the interlocked
  staircase. The comb candidate builds that pattern directly and is then validated by the same exact
  validator. NestBolt's 4 mm trial at 9.8 mm margin measured 9.805 mm minimum edge and 4.010 mm gap.
* **Preview/PDF renderer**: the synthetic fixture produces 4 vector pages with 0 images and
  byte-identical output across two renders; the real run produced 56 pages. PNG previews are still
  rasterised from the same SVG pages. `docs/screenshots/` contains the updated summary and sheet
  examples.
* **Release GUI smoke** with the final packaged executable (`research/release_gui_smoke.ps1`)
  returned `RESULT: PASS` on a 4-sheet / 85-piece subset (output
  `research/release-gui-smoke-source/LaserNest_Output_20261228-213556`) and the capture shows the
  **Allow mirrored flat-pattern parts** checkbox, the **Stock outline in DXF** picker and the
  **DXF SHEETS** card with **Open DXF folder** / **Save DXF set…**
  (`docs/screenshots/release-gui-finished.png`). `Save DXF set…` is covered by an automated test:
  it copies only DXFs, never overwrites an earlier export, and writes the stock-outline manifest.
* **Manual touch-up editor**: 18 new tests cover exact edge/gap rejection, exact-gap and
  alignment snapping, host+nested-child rigid movement, rotation search, auto-rotate on drag and
  its off switch, undo/reset, the real sheet-11 piece-20 rotate-and-drag scenario, invalid
  drop/rotation rejection, canvas zoom anchoring, canvas `Program` press/move/release/wheel event
  mapping, GUI message wiring and the full apply/re-export path (including rejecting an invalid
  edit before rewriting any file). **Mirroring** is covered by a geometry/NestBolt-contract test, an
  editor drag/rotate test that keeps the reflection, a DXF contract test that reads back the
  reflected outline, and the app test that wires `allow_mirror` into the config and locks it while a
  run is active. The release GUI was smoke-tested end-to-end on the real
  dataset: open sheet 11, select piece 20, rotate, snap-drag above piece 27, apply, regenerate and
  independently verify the package (`RESULT: PASS`; log `research/editor_gui_smoke_apply.log`;
  screenshot `docs/screenshots/editor-sheet11.png`). The regenerated demo output
  `LaserNest_Output_20261228-213511` passes `research/verify_output.py` with 55 sheets / 1,326
  pieces, the edited sheet at exact 10.00 mm edge and 1.00 mm gap, a 1500 × 1109 mm clean top
  offcut, 8 mirrored pieces, 0 flags and 32 clean end offcuts totalling 42.65 m². The same build's
  automatic base run `LaserNest_Output_20261228-214144` also passes the independent verifier
  (`RESULT: PASS`, log `research/verify_comb.log`).
  The release hot-path benchmark (`research/touchup_bench_final.log`) and the cached static canvas
  layer are described in the performance notes above.

### Precision and manufacturing notes

* Tolerance values are explicit: curve flattening ≤ 0.02 mm chord error; extracted/placement
  tolerance for bounds 0.005 mm and for the gap 0.01 mm; all dimensions in millimetres.
* Part spacing is measured between exact material contours. A gap multiplier of `g` sets the
  required minimum distance to `g × thickness`; the `Balanced` envelope layouts hit exactly that gap
  for rectangle-like parts. The selected 8 mm staircase-comb layout measured exactly **8.000 mm**
  minimum gap and **10.000 mm** minimum edge in the Rust validator; the independent reconstruction
  measured 7.99 mm and 10.0 mm for that group (the overall minimum is 0.9911 mm on the
  90°-compensated oblique clamp). Per-group reference-reconstruction minima are in
  `docs/VERIFICATION.md`.
* Mirrored flat patterns are cut from the **reflected** outline, validated on that same contour, and
  written to the sheet DXF as reflected geometry (the stock outline is unaffected). Reflecting a
  formed part reverses its bend direction relative to the flat pattern; verify the intended
  handedness against the bend notes before cutting. The `Mirrored` column, `M` badge suffix and
  sheet notes identify every reflected placement.
* Circles and lines are written as exact entities; arcs, splines, ellipses and bulges are flattened
  to polylines at ≤ 0.02 mm. Nesting and validation use the same sampled polygons, so physical cut
  contours can deviate from the sampled polygon by at most that flattening tolerance on curved outer
  edges. No kerf compensation, lead-ins, micro-joints or bend relief are added; apply the supplier's
  usual kerf offsets if required.
* PNG previews are raster renders for inspection. The PDF report is **vector** (paths plus embedded
  subset fonts with selectable/searchable text), built from the same SVG pages. Both are explicitly
  marked "preview only, not for measurement"; only the sheet DXFs are cutting files.
* `run_info.json` records source-file SHA-256 hashes, all engine candidates, settings, quality flags,
  reusable offcut strips, manual touch-ups (`manual_touchup`), validation metrics and the DXF/PDF
  `export` metadata for audit.
* The previous Python prototype is kept separately in `..\LaserNest` for reference; the Rust app
  does not invoke Python, Node, Deepnest or any external process for nesting/DXF work.
* The manufacturer accepts an edge gap of **5–10 mm** and prefers 10 mm. The shipped package uses
  10 mm throughout. Lower it with `--edge 5` (CLI) or the GUI field only when a job needs it.

---

## Project layout

```
Cargo.toml, Cargo.lock, .cargo/config.toml   Rust project; static MSVC CRT target flag
src/main.rs        entry point: GUI (no args) or CLI (--source/--cli); Windows console handling
src/cli.rs         clap CLI, options, progress and summary output
src/app.rs         Iced 0.14 desktop GUI (form, background worker, preview viewer, sheet editor)
src/editor.rs      stateful manual touch-up session: selection, drag/snap, rotation, undo, live info
src/touchup.rs     exact clearance checks, bbox snapping, rotation search, closest-point geometry
src/pipeline.rs    fail-closed load, grouping, engine selection, validation → output package
src/nestbolt.rs    NestBolt fixed-sheet true-shape adapter, fit guard and placement mapping
src/staircase.rs   geometry-detected staircase-comb candidate for repeated L profiles + gap packing
src/nesting.rs     u-nesting fallback engine, winding/density preparation, check_layout
src/envelope.rs    MaxRects envelope packer + exact part-in-hole pre-nesting
src/rectpack.rs    contained MaxRects free-rectangle packer (BSSF/BAF/BL/BLSF, BBF)
src/quality.rs     advisory low-utilisation review, clean end offcuts, largest empty rectangle/square
src/validate.rs    exact fail-closed validation and sheet plans
src/dxf_io.rs      acadrust DXF reader/writer, curve flattening, read-back verification
src/geometry.rs    rigid plane projection, OCS, polygonisation, nested-island detection, tilt alignment
src/model.rs       shared data types
src/render.rs      SVG→PNG pages (resvg), Summary.png, previews/index.json, vector PDF (svg2pdf + pdf-writer)
src/filenames.rs   PDMFABEXPORT filename parser and material alias canonicalisation
assets/            bundled Fira Sans Regular/Bold (OFL) + app icon
vendor/nestbolt/   vendored NestBolt 0.6.1 Rust workspace (MIT; includes its notices)
vendor/geo-polygonize-core-1.3.0/  polygoniser aligned to geo 0.33 for NestBolt dependency reuse
vendor/svg2pdf/    vendored svg2pdf 0.13.0 (MIT OR Apache-2.0) with deterministic font/resource ordering
licenses/          Fira Sans licence/notice and third-party licence texts
tests/             dxf_contract.rs, render.rs, app.rs, staircase.rs
research/          verification scripts, probe crates, run logs and curated evidence (see research/README.md)
examples/gui_smoke.rs  small GUI launcher used by the smoke-test harness
docs/screenshots/  final and GUI smoke evidence screenshots referenced above
```

### Building from source

Requires Windows x86_64 with the MSVC toolchain and Rust ≥ 1.98 (built with rustc 1.100.1). The
project pins a static CRT in `.cargo/config.toml` so the release `.exe` has no MSVC runtime DLL
dependency. NestBolt is vendored; its Rust dependencies (including the pinned Sparrow revision) are
fetched by Cargo on the first build. `svg2pdf` is vendored too: the only change from upstream 0.13.0
is deterministic ordering of font and pending-resource maps (`BTreeMap` instead of `HashMap`), so
repeated renders produce byte-identical PDFs.

```powershell
git clone https://github.com/nelinnemann/rustlasernest.git
cd rustlasernest
cargo build --release --bin LaserNest
# => target\release\LaserNest.exe
cargo test
```

The built executable is `target\release\LaserNest.exe`. `research\package_dist.ps1` produces the
packaged portable zip, README, verification record, screenshots and licences under `dist\` (not
committed). The real-corpus tests skip when the customer dataset is not present; set
`LASERNEST_SAMPLE_DIR` to its folder to run them.

### Automation / smoke hook

Normal use is unaffected. Setting `LASERNEST_AUTORUN=1` makes the GUI prefill the source folder from
`LASERNEST_AUTORUN_SOURCE` and start the run immediately; `LASERNEST_AUTORUN_PAGE` selects the page
shown when finished (`summary`/`1` default, `first`, `last`, or a 1-based page number). This is used
by the release smoke test and prints `[lasernest-autorun] starting/finished/failed ...` to stderr.
Without `LASERNEST_AUTORUN=1` these variables are ignored.

The manual touch-up editor has matching smoke hooks, used by
`research/editor_gui_smoke.ps1` (which runs the real dataset, opens 1 mm S235JR sheet 11, selects
part 20, rotates 90°, drags it above part 27 and optionally applies the edit):

| Variable | Effect |
|---|---|
| `LASERNEST_AUTORUN_EDIT` | `1`/`true` opens the current page in the editor; a number greater than 1 opens that 1-based page first. |
| `LASERNEST_AUTORUN_EDIT_SELECT` | Part number to select. |
| `LASERNEST_AUTORUN_EDIT_ROTATE` | Rotation in degrees (for example `90`). |
| `LASERNEST_AUTORUN_EDIT_MOVE` | `x,y` target for the selected part's bounding-box lower-left; a scripted drag with snapping. |
| `LASERNEST_AUTORUN_EDIT_APPLY=1` | Applies the edit and regenerates the package, exactly like **Apply & regenerate**. |

The hook calls the same `EditorSession` API as the interactive canvas and only runs in autorun mode.

---

## Known limitations

* Stock size is 1500 × 3000 mm in the GUI; the CLI can override width/length. The nesting models
  assume a rectangular sheet and axis-aligned stock.
* The DXF stock outline is one closed `LWPOLYLINE` rectangle exactly the configured stock width ×
  length (1500 × 3000 mm by default). The default **Cut on layer 0** mode means a cutter that cuts
  layer `0` also cuts the plate outline; choose **Reference layer STOCK** or **No stock outline**
  (CLI `--stock-border reference|none`) when the cutter supplies the stock or should not cut the
  border. The outline is not kerf-offset; apply kerf compensation as usual.
* 45° rotations (`--rotations 8`) are passed to NestBolt and the fallback true-shape/hole engines;
  the rectangle-envelope packer and the staircase comb use only quarter-turn (90°) orientations.
* Balanced effort spends up to 45 s on an eligible general true-shape group (Thorough 90 s), and the
  staircase comb is compared only after that search, so a job that triggers NestBolt takes about a
  minute on the real data (57.6 s). Quick remains envelope-only and never mirrors or runs the comb.
  There is no in-app Cancel button for a running NestBolt search; closing the window stops the app.
* NestBolt's fit guard is slightly stricter than the exact validator for parts that nearly fill the
  usable width. The 4 mm group is therefore kept on the exact envelope layout at 10 mm; the 9.8 mm
  margin trial is documented but not shipped because it saved no sheets.
* The **staircase comb** is a specialist candidate, not a universal solver. It applies only at
  Balanced/Thorough effort, only to groups containing repeated long-armed L profiles, and only when
  the remaining parts fit its computed gap rectangles; a group that fails those conditions declines
  the candidate and uses NestBolt, u-nesting or the envelope layout. With `--no-mirror` it declines
  when the natural handedness split cannot balance the two chains. The small parts in the gaps are
  packed by bounding envelope, not by true shape. No part IDs, sizes or dataset names are hard-coded;
  the comb is verified on a synthetic L group as well as the real 8 mm files.
* **Mirroring** is enabled by default and applies to flat patterns; the 8 mm staircase result relies
  on reflecting 8 of the 16 `10285` flanges. Mirrored parts are physically handed copies — check
  bend direction and any asymmetric features before cutting. Use `--no-mirror` / clear **Allow
  mirrored flat-pattern parts** if the job must use only rotated copies (the 8 mm layout then falls
  back to a valid two-sheet NestBolt layout with 0 mirrored pieces).
* The sheet count is a strong heuristic result, not a proof of global optimality. Fewest sheets is
  the primary objective; every chosen layout is validated exactly before export. The quality flags
  are advisory: clean end offcuts are reported as reusable material, while low-use sheets without
  one are flagged (0 flagged on the final data).
* Automatic nesting still minimises sheet count; it does not optimise offcut shape. The manual
  editor shows the clean end offcut and largest clean rectangle/square live so the human can make
  that final trade-off (the sheet-11 result is in the table above).
* Editor snapping is bounding-box based; exact clearance is always measured on material contours
  with the validator's tolerances before a move or rotation is committed. Rotation search is
  limited to the nearest valid snapped position within 900 mm and can be rejected if the part
  cannot fit. Auto-rotate on drag is engaged only when the current orientation cannot be placed
  validly; it searches within 64 mm and is on by default (toggle in the toolbar). While dragging,
  the gap guide uses a fast bounding-box line and the numeric gap stays exact; exact closest-point
  display geometry is recomputed on release.
* **Apply & regenerate** rewrites the run's existing output folder in place after all validation
  passes; it does not create a new folder. A disk I/O failure during regeneration is reported but
  already-written files are not rolled back. Cancel leaves the original package untouched.
* The editor changes positions and rotations only; it cannot add/remove parts, change quantities or
  edit the source DXFs. Scrap rectangle/square calculation is deferred until drop on sheets with
  more than 80 parts; edge/gap clearances stay live.
* The editor opens on the sheets of the current GUI run; it does not load an older output package
  from disk. To touch up an existing layout, run it in the GUI (about a minute on the real data),
  open the sheet page and press **Edit sheet**.
* Nested-island cutouts are conservatively unavailable for part-in-hole nesting; nested-island files
  must be reviewed before cutting.
* Kerf compensation/lead-ins/bend relief are not added; circle/arc contours are centreline cut
  geometry from the source DXFs.
* PNG previews are raster inspection images; the PDF report is vector (paths plus embedded subset
  fonts with selectable/searchable text) but is still an inspection report, not a measurement
  drawing. Only the sheet DXFs are cutting files.
* The DXF corpus contains no LWPOLYLINE/INSERT/HATCH/paper-space cut parts; those paths are covered
  by synthetic contract tests rather than the real files. R12/binary-DXF/DWG inputs are not supported
  by acadrust's reading path used here.

---

## Licences

LaserNest is released under the MIT License (see `LICENSE`). Third-party components retain their own
licences; see `THIRD_PARTY_NOTICES.md` and `licenses/`. In particular **acadrust** is MPL-2.0
(source from crates.io), **NestBolt** is MIT (vendored source plus its own `THIRD_PARTY_NOTICES`),
**jagua-rs** is MPL-2.0, **Sparrow** is MIT, **u-nesting** is MIT, **Dunnock** was used only as a
research benchmark and is not shipped, **Iced** is MIT, **svg2pdf** is MIT OR Apache-2.0 (vendored
0.13.0 with the determinism fix), **pdf-writer** is MIT OR Apache-2.0, and the bundled Fira Sans
fonts are under the SIL Open Font License 1.1 (`licenses/FiraSans-OFL.txt`).
