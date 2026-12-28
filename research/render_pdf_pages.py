"""Render selected pages of a LaserNest PDF to PNG for visual inspection.

Usage: python render_pdf_pages.py <pdf> <output_folder> <1-based page> [page ...]
Uses PyMuPDF (fitz), which rasterises the vector PDF itself and is independent of
the Rust renderer that wrote it.
"""
from __future__ import annotations

import sys
from pathlib import Path

import pymupdf


def main() -> int:
    pdf_path = Path(sys.argv[1])
    out_dir = Path(sys.argv[2])
    out_dir.mkdir(parents=True, exist_ok=True)
    doc = pymupdf.open(pdf_path)
    for raw in sys.argv[3:]:
        page_no = int(raw)
        page = doc[page_no - 1]
        pix = page.get_pixmap(dpi=96)
        target = out_dir / f"page-{page_no:02d}.png"
        pix.save(target)
        print(f"{target}  {pix.width}x{pix.height}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
