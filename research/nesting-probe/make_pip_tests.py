"""Create tiny synthetic part-in-hole test groups from the exported 4mm parts."""
from __future__ import annotations

import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
DATA = HERE / "data"
src = json.loads((DATA / "4mm_S235JR.json").read_text(encoding="utf-8"))
by_item = {}
for p in src["parts"]:
    by_item.setdefault(p["spec"]["item"], p)


def part(item: str, qty: int, allow: bool) -> dict:
    p = json.loads(json.dumps(by_item[item]))
    p["quantity"] = qty
    p["allow_part_in_part"] = allow
    return p


def group(name: str, parts: list[dict], stock: float) -> dict:
    doc = {
        "group": name,
        "material": "S235JR",
        "thickness_mm": 4.0,
        "stock": {"width": stock, "height": stock},
        "margin_mm": 10.0,
        "spacing_mm": 4.0,
        "outline_count": len(parts),
        "piece_count": sum(p["quantity"] for p in parts),
        "net_area_mm2": sum(p["net_area_mm2"] * p["quantity"] for p in parts),
        "envelope_area_mm2": sum(p["envelope_area_mm2"] * p["quantity"] for p in parts),
        "parts": parts,
    }
    (DATA / f"{name}.json").write_text(json.dumps(doc, ensure_ascii=False, indent=1), encoding="utf-8")


# 10179 = 110x110 holdplate with a 71x71 circular centre hole. 10234 = 55x55 roundel.
group("test_pip_71", [part("10179", 1, True), part("10234", 3, False)], 300.0)
# 10088 = 2000x540 topplade with two 180x180 holes; 10179 and 10234 are guests.
group("test_pip_180", [part("10088", 1, True), part("10179", 2, False), part("10234", 3, False)], 2100.0)
print("wrote test_pip_71.json and test_pip_180.json")
