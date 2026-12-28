# Research and verification evidence

This folder holds the verification scripts, probe crates, run logs and curated evidence behind the
figures in [README.md](../README.md) and [docs/VERIFICATION.md](../docs/VERIFICATION.md).

## What is tracked

* `verify_output.py` — independent Python verification of the exported DXFs, reports, previews and
  vector PDF (counts, copies, Shapely gap/edge reconstruction, mirroring, PDF text and ink checks).
* `package_dist.ps1` — builds `dist/LaserNest/`, the portable zip and `dist/SHA256SUMS.txt`, and
  places stable copies of the reference PDFs and DXF hand-off archives in `dist/`.
* `export_dxf_handoff.py` — mirrors the GUI's **Save DXF set…** action (DXF folder, manifest, zip).
* `release_gui_smoke.ps1`, `editor_gui_smoke.ps1` — GUI smoke runs; the editor script also exercises
  the real sheet-11 rotate/drag/apply path when passed `-Apply`.
* `lprobe/` — the standalone NestBolt staircase experiment crate and its findings
  (`FINDINGS.md`); `lprobe_out/` contains the run table and preview evidence.
* `nesting-probe/` — the earlier Python reference/probe crate. `data/` holds the 69 reference
  part-geometry JSON files used by `tests/dxf_contract.rs`; its generated `results/` and `logs/`
  are not tracked.
* `comb24_proto.py`, `comb24_render.py`, `comb24_proto/` — prototype layout and previews that led to
  the production `src/staircase.rs` candidate.
* The top-level run logs, analysis scripts, `touchup_bench.rs` and solver comparison logs referenced
  in the verification record.

## What is intentionally not tracked

* The customer PDMFABEXPORT DXF corpus and copies of it (for example `8mm-source/` and
  `nestbolt-clean-4mm/`).
* Generated packages such as `out_*`, `final-base-*`, `final-demo-*`, `stock-border-smoke/` and
  `release-gui-smoke-source/`.
* Downloaded/extracted third-party probe sources (`sparrow-src/`, `nestbolt-src/`, `iced-probe/`
  and similar) and all probe `target/` trees.
* Build outputs under the project's own `target/` and `dist/`.

The final build outputs are attached to the GitHub release instead. Local output folders and the
exact run logs are referenced by absolute path in the verification record.

## Running the verification

* `tests/dxf_contract.rs` and `tests/staircase.rs` use the real 2026-12-22 corpus when it is present.
  Point `LASERNEST_SAMPLE_DIR` at the folder containing the source DXFs, or place it at the default
  path used by the tests. When the corpus is absent, those real-corpus tests print a skip message
  and return; the synthetic and reference-data tests still run.
* The independent verifier takes an output folder and the source corpus folder as arguments:

  ```powershell
  $env:PYTHONIOENCODING = 'utf-8'
  python research\verify_output.py <output-folder> <source-dxf-folder>
  ```

  It needs `ezdxf`, `shapely`, `pypdf` and `pymupdf` from the Python reference environment.
