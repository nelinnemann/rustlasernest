# Fira Sans — bundled fonts and license

LaserNest bundles the **Fira Sans** typeface (Regular and Bold) for preview pages and PDF reports.
The font files are embedded into the binary by `src/render.rs` (`include_bytes!`), and are used both
for rendering the pages (resvg/usvg) and for measuring glyph widths when fitting text.

| File | Source | SHA-256 |
|---|---|---|
| `assets/FiraSans-Regular.ttf` | `https://raw.githubusercontent.com/google/fonts/main/ofl/firasans/FiraSans-Regular.ttf` | `C29556A2719BF613EF3D5E070E40D903A8965D9C081BECA1375DC1E6E0F93C23` |
| `assets/FiraSans-Bold.ttf` | `https://raw.githubusercontent.com/google/fonts/main/ofl/firasans/FiraSans-Bold.ttf` | `A4D8E149ECDD4874A0726EB0AF894488B3B31C423D6B0017C8F415ED1B795B45` |
| `licenses/FiraSans-OFL.txt` | `https://raw.githubusercontent.com/google/fonts/main/ofl/firasans/OFL.txt` | `8F24842E9174BEDA18A556C2AE7D54F5DC444340C19A3A9EF77E23BCA366ADBD` |

Copyright (c) 2012-2015, The Mozilla Foundation and Telefonica S.A.

Licensed under the **SIL Open Font License, Version 1.1** — see `FiraSans-OFL.txt` in this folder
(the full license text, including the Reserved Font Name clause and the conditions for bundling and
redistribution). The fonts are used unmodified.

Only these two faces are loaded by the renderer; system fonts are deliberately not used, so preview
output is deterministic across machines.
