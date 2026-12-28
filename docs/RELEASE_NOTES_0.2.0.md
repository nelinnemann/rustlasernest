# LaserNest v0.2.0

Pure Rust + Iced desktop nesting of PDMFABEXPORT `.dxf` cut files on 1500 × 3000 mm sheets. The
Windows application is a single portable executable with the C runtime linked statically; no
Node/Deepnest, Python, Java or external solver runs in the product.

## Highlights

* **Mirrored flat patterns** — allowed by default (GUI **Allow mirrored flat-pattern parts**, CLI
  `--no-mirror` to forbid). The reflection is applied to the exact cut outline/perimeter primitives,
  validated, written to the sheet DXF, shown in previews/editor and reported per piece.
  `packing_report.csv` has a `Mirrored` column; mirrored preview badges and editor labels carry an
  `M` suffix; notices appear in `summary.txt`, `run_info.json` and the summary page.
* **Staircase-comb candidate for repeated L profiles** — geometry-detected and validated by the same
  exact validator as every other engine. It measures the leg/foot thickness and stock, balances the
  descending/ascending roles (mirroring only where needed), builds two interlocked staircases per
  sheet and packs the remaining parts into the computed gap rectangles. It declines groups that do
  not fit its scope; NestBolt, u-nesting and the envelope packer remain in place.
* **8 mm S235JR result** — 2 sheets / 92 pieces; 24 L-flanges per sheet in two staircases
  (12 descending + 12 ascending) plus 22 small parts; **8 mirrored `10285` flanges** (four per
  sheet); a clean **1500 × 472 mm** top strip on both sheets. Exact Rust validation: **8.000 mm**
  minimum gap and **10.000 mm** minimum edge.
* **Quality review** — 0 of 51 multi-sheet sheets flagged; 32 clean end offcuts totalling
  **41.86 m²** on the automatic base run.
* **Vector PDF report and closed stock outline** — 56-page report with selectable text, embedded
  Fira Sans subsets and no raster images; every sheet DXF carries a closed 1500 × 3000 mm stock
  outline on layer `0` (default cut), layer `STOCK` (reference) or omitted.
* **Sheet touch-up editor** — drag with snapping, rotate, live exact edge/gap/offcut readout, and
  **Apply & regenerate**, which re-validates the whole package before rewriting it.

Full dataset totals: **55 sheets, 1,326 pieces, 69.14 % net material utilisation**, in 57.6 s at
Balanced effort (the 45 s NestBolt candidate still runs before the comb is compared).

## Release assets

| Asset | Contents |
|---|---|
| `LaserNest-portable-win64.zip` | Portable app: `LaserNest.exe`, README, verification record, screenshots and third-party licences. |
| `LaserNest_DXF_20261228-214144.zip` | Automatic base run: 55 sheet DXFs + manifest. |
| `LaserNest_DXF_20261228-213511.zip` | Touched-up demo run: 55 sheet DXFs + manifest, including the edited 1 mm sheet 11. |
| `LaserNest_Preview_base_20261228-214144.pdf` | Automatic base run: 56-page vector report. |
| `LaserNest_Preview_demo_20261228-213511.pdf` | Touched-up demo run: 56-page vector report. |
| `SHA256SUMS.txt` | SHA-256 hashes for the executable, portable zip, PDFs and DXF hand-off archives. |

The release executable is `LaserNest.exe`, 28,378,624 bytes, SHA-256
`89392389B3EE3B536C73982A3F15F17CEEC0431DB508D483AC15C683F9B2BC42`. Every sheet DXF contains the
part contours on layer `0` plus the closed stock outline described in its manifest. The touched-up
demo uses 55 sheets / 1,326 pieces, with 0 flagged sheets and 32 clean end offcuts totalling
42.65 m²; the edited 1 mm S235JR sheet 11 leaves a 1500 × 1109 mm clean top offcut.

## Requirements

* Windows 10/11 x86_64. The portable exe links the C runtime statically and has no MSVC runtime DLL
  dependency.
* To build from source: Windows x86_64 with the MSVC toolchain and Rust ≥ 1.98 (built with rustc
  1.100.1). NestBolt, the polygoniser and svg2pdf are vendored; other crates are fetched by Cargo.

```powershell
git clone https://github.com/nelinnemann/rustlasernest.git
cd rustlasernest
cargo build --release --bin LaserNest
cargo test
```

The customer PDMFABEXPORT DXF corpus is **not** part of the repository or the source archives. The
DXF sets attached to this release are the cut files for the 2026-12-22 example job. Point
`LASERNEST_SAMPLE_DIR` at a folder containing the source DXFs to run the real-corpus tests; without
it those tests print a skip message and return while the rest of the suite runs.

## Verification

* `cargo test`: **101/101 passed** (71 lib, 6 GUI app, 20 DXF contract, 3 render, 1 real 8 mm
  staircase integration), plus a clean `cargo fmt --all -- --check`. The staircase candidate has
  unit coverage on a synthetic L group with different dimensions and stock, and rejection coverage
  for groups that are not long-armed L profiles.
* Independent Python verifier (`research/verify_output.py`): **PASS** on both packages. 55 DXFs,
  27,178 entities = 27,123 part primitives + 55 closed stock outlines; 56 vector PDF pages, 0 raster
  images, 112 embedded TrueType subsets and 49,943 extractable characters on the base run; the
  `Mirrored` rows (8) match `run_info.totals.mirrored_pieces` and reconstruct as reflected geometry.
* Shapely reconstruction: 8 mm minimum gap 7.99 mm and minimum edge 10.0 mm (nominal 8 mm gap and
  10 mm edge, within the ≤ 0.02 mm flattening tolerance); overall minimum gap 0.9911 mm on the
  rotated clamp part, minimum edge 9.980 mm.
* Portable zip extracted and launched from a separate folder with a minimal PATH: `LaserNest 0.2.0`,
  exit 0; extracted exe hash matches the release build.
* Full command-by-command evidence: `docs/VERIFICATION.md` and the tracked verification scripts,
  probe crates, run logs and evidence under `research/` (see `research/README.md`).

## Notes and limitations

* **Check mirroring for formed parts.** A mirrored flat pattern is cut as the reflected outline and
  validates on that geometry, but a formed part bends the opposite way unless intended. Review the
  `Mirrored` rows, `M` badges and bend notes before cutting. `--no-mirror` / clearing the checkbox
  forbids reflected parts; the 8 mm staircase comb then declines and the general NestBolt search
  returns a valid 2-sheet, 0-mirrored layout (one low-use sheet flagged).
* The staircase comb is a **specialist candidate**, not a universal solver: Balanced/Thorough only,
  repeated long-armed L profiles only, and only when the remaining parts fit its computed gaps. The
  small parts in those gaps are packed by bounding envelope. Groups outside that scope use NestBolt,
  u-nesting or the envelope packer. Quick effort is envelope-only.
* The 45 s NestBolt candidate still runs before the comb is compared at Balanced effort. Sheet count
  is a heuristic result, not a global optimality proof; every exported layout is validated exactly.
* Quality flags are advisory: clean removable end strips are reported as reusable material, while
  low-use multi-sheet layouts without one are flagged.
* No kerf compensation, lead-ins, micro-joints or bend relief are added; apply the supplier's usual
  offsets. PNG previews are raster; the PDF is vector but is still an inspection report. Only the
  sheet DXFs are cutting files.
* The nested-island file `PN-010334_Sideplade_Top_Chock_4mm_S235JR_1stk.dxf` should be confirmed with
  the designer/supplier before cutting; its inner contours are cut as loose scrap.

LaserNest is released under the MIT License. Third-party components retain their own licences; see
`LICENSE`, `THIRD_PARTY_NOTICES.md` and `licenses/` (bundled in the portable zip).
