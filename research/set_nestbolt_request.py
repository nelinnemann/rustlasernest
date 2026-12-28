"""Clone a Nestbolt request JSON with explicit sheet/margin/edge settings."""
from __future__ import annotations

import argparse
import json
from pathlib import Path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("source", type=Path)
    ap.add_argument("dest", type=Path)
    ap.add_argument("--width", type=float, default=1500.0)
    ap.add_argument("--height", type=float, default=3000.0)
    ap.add_argument("--margin", type=float, default=10.0)
    ap.add_argument("--edge-spacing", type=float, default=0.0)
    args = ap.parse_args()
    req = json.loads(args.source.read_text(encoding="utf-8"))
    for sheet in req["sheets"]:
        sheet["width_mm"] = args.width
        sheet["height_mm"] = args.height
        sheet["margins_mm"] = {side: args.margin for side in ("left", "right", "bottom", "top")}
    req["edge_spacing_mm"] = args.edge_spacing
    args.dest.write_text(json.dumps(req, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"wrote {args.dest}: {args.width}x{args.height}, margin={args.margin}, edge_spacing={args.edge_spacing}")


if __name__ == "__main__":
    main()
