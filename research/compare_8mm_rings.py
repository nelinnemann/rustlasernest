import json
import math
from pathlib import Path

root = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research")
py = json.loads((root / "nesting-probe" / "data" / "8mm_S235JR.json").read_text(encoding="utf-8"))
rs = json.loads((root / "rust_8mm.json").read_text(encoding="utf-8"))
rs_by_item = {p["item"]: p for p in rs["parts"]}


def area(ring):
    s = 0.0
    for i in range(len(ring)):
        x1, y1 = ring[i]
        x2, y2 = ring[(i + 1) % len(ring)]
        s += x1 * y2 - x2 * y1
    return abs(s) / 2


def perim(ring):
    return sum(math.dist(ring[i], ring[(i + 1) % len(ring)]) for i in range(len(ring)))


for p in py["parts"]:
    item = p["spec"]["item"]
    q = rs_by_item[item]
    po, qo = p["outer"], q["outer"]
    print(f"=== {item} qty={p['quantity']}  py outer n={len(po)} area={area(po):.3f} perim={perim(po):.3f}   rust outer n={len(qo)} area={area(qo):.3f} perim={perim(qo):.3f}")
    print(f"    py bbox {min(x for x,_ in po):.3f},{min(y for _,y in po):.3f} - {max(x for x,_ in po):.3f},{max(y for _,y in po):.3f}")
    print(f"    rs bbox {min(x for x,_ in qo):.3f},{min(y for _,y in qo):.3f} - {max(x for x,_ in qo):.3f},{max(y for _,y in qo):.3f}")
    # Count how many rust vertices exist in the python ring (rounded).
    pset = {(round(x, 3), round(y, 3)) for x, y in po}
    missing = [(round(x, 3), round(y, 3)) for x, y in qo if (round(x, 3), round(y, 3)) not in pset]
    print(f"    rust vertices not found in py ring: {len(missing)} -> {missing[:6]}")
    if item == "10284":
        print("    PY outer:", [(round(x, 2), round(y, 2)) for x, y in po])
        print("    RS outer:", [(round(x, 2), round(y, 2)) for x, y in qo])
