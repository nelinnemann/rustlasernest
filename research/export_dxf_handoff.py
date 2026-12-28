"""Build a hand-off DXF set from a LaserNest output folder.

This mirrors the GUI's **Save DXF set...** action: copy the generated sheet DXFs
unchanged into a new `LaserNest_DXF_<run timestamp>` folder, write the same
`DXF_README.txt` manifest, and optionally zip the folder for hand-off.

Usage: python export_dxf_handoff.py <output_folder> <destination_folder> [--zip]
"""
from __future__ import annotations

import hashlib
import json
import shutil
import sys
from pathlib import Path


def fmt_num(value: float) -> str:
    return format(value, "g")


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    out = Path(sys.argv[1]).resolve()
    destination = Path(sys.argv[2]).resolve()
    make_zip = "--zip" in sys.argv[3:]
    run_info = json.loads((out / "run_info.json").read_text(encoding="utf-8"))
    export = run_info["export"]
    index = json.loads((out / "previews" / "index.json").read_text(encoding="utf-8"))
    run_stamp = out.name.removeprefix("LaserNest_Output_")
    target = destination / f"LaserNest_DXF_{run_stamp}"
    suffix = 2
    while target.exists():
        target = destination / f"LaserNest_DXF_{run_stamp}_{suffix}"
        suffix += 1
    target.mkdir(parents=True)
    files = sorted((out / "dxf").glob("*.dxf"), key=lambda p: p.name)
    for file in files:
        shutil.copyfile(file, target / file.name)
        if sha256(file) != sha256(target / file.name):
            raise SystemExit(f"copy hash mismatch: {file.name}")
    config = run_info["settings"]
    manifest = [
        "LaserNest DXF sheet export",
        f"Generated: {run_info['generated_at']}",
        f"Source folder: {run_info['source_folder']}",
        f"Stock: {config['stock_width_mm']:.0f} x {config['stock_length_mm']:.0f} mm",
        f"Stock outline: {export['stock_border_description']}",
        f"Sheets: {len(files)}",
        "Parts and part cut contours are on layer 0. The stock outline, when present, is a closed rectangle; its layer and inclusion are stated above.",
        "",
        "Sheets in this export:",
    ]
    for entry in index["pages"]:
        if entry.get("kind") != "sheet":
            continue
        sheet = entry["sheet"]
        manifest.append(
            "- {} — {} {} mm, sheet {:02d}/{:02d}, {} piece(s)".format(
                Path(sheet["dxf"]).name,
                sheet["material"],
                fmt_num(float(sheet["thickness_mm"])),
                int(sheet["index"]),
                int(sheet["count"]),
                int(sheet["pieces"]),
            )
        )
    (target / "DXF_README.txt").write_text("\n".join(manifest) + "\n", encoding="utf-8")
    print(f"hand-off folder: {target}")
    print(f"dxf files: {len(files)}  total: {sum(p.stat().st_size for p in files):,} bytes")
    print("README stock line:", export["stock_border_description"])
    if make_zip:
        archive = target.with_suffix(".zip")
        if archive.exists():
            archive.unlink()
        import zipfile

        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            for file in sorted(target.iterdir(), key=lambda p: p.name):
                zf.write(file, arcname=f"{target.name}/{file.name}")
        print(f"zip: {archive} ({archive.stat().st_size:,} bytes) sha256={sha256(archive)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
