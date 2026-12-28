"""Render research/comb24_proto/placements.json (L-only or extended) to PNG."""
from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest")
from lasernest.layout import load_specs
from lasernest.geometry import transform_shape
from PIL import Image, ImageDraw
from shapely import affinity

ROOT = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs")
path = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "research/comb24_proto/placements.json")
data = json.loads(path.read_text(encoding="utf-8"))
specs = {
    s.source.name[:5]: s
    for s in load_specs(Path(r"C:\Users\NielsLinnemann\Documents\Laser\2026-12-22"))
    if abs(s.thickness_mm - 8.0) < 1e-9 and s.material == "S235JR"
}
COLORS = {
    "10284": (160, 195, 235),
    "10285": (245, 190, 140),
    "10286": (170, 215, 175),
    "10287": (240, 175, 175),
    "10218": (190, 170, 235),
    "10227": (245, 220, 150),
}
scale = 0.42
W, H = int(1500 * scale), int(3000 * scale)
for sheet in (0, 1):
    img = Image.new("RGB", (W, H), "white")
    draw = ImageDraw.Draw(img)
    draw.rectangle([0, 0, W - 1, H - 1], outline=(150, 150, 150))
    for p in data["placements"]:
        if p["sheet"] != sheet:
            continue
        item = p["item"]
        shape = specs[item].geometry.material_shape
        if p.get("mirrored"):
            shape = affinity.scale(shape, xfact=-1.0, yfact=1.0, origin=(0.0, 0.0))
        world = transform_shape(shape, p["x"], p["y"], p.get("rotation_deg", p.get("rot", 0.0)))
        # image y is flipped (sheet origin bottom-left)
        def px(ring):
            return [(x * scale, H - y * scale) for x, y in ring.coords]

        draw.polygon(px(world.exterior), fill=COLORS.get(item, (220, 220, 220)), outline=(20, 20, 20))
        for hole in world.interiors:
            draw.polygon(px(hole), fill="white", outline=(40, 40, 40))
        b = world.bounds
        draw.text(((b[0] + b[2]) / 2 * scale - 8, H - (b[1] + b[3]) / 2 * scale), item[:2] + ("m" if p.get("mirrored") else ""), fill=(10, 10, 10))
    out = path.parent / f"comb24_sheet{sheet + 1}.png"
    img.save(out)
    print("wrote", out)
