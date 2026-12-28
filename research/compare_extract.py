import json
import math
import sys
from pathlib import Path

root = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research")
rust = {r["file"]: r for r in json.loads((root / "rust_extract.json").read_text(encoding="utf-8"))}
py_parts = {}
for f in sorted((root / "nesting-probe" / "data").glob("*.json")):
    if f.name == "groups_index.json":
        continue
    doc = json.loads(f.read_text(encoding="utf-8"))
    for p in doc["parts"]:
        py_parts[p["id"]] = (doc["group"], p)


def fix_name(name: str) -> str:
    try:
        return name.encode("latin-1").decode("utf-8")
    except (UnicodeEncodeError, UnicodeDecodeError):
        return name


# inspect fields once
sample = next(iter(py_parts.values()))[1]
print("Python part fields:", sorted(sample.keys()))
print(f"Rust files: {len(rust)}  Python parts: {len(py_parts)}")

import statistics

deltas = []
pairs = 0
missing = []
for rid, r in rust.items():
    key = None
    for pid in py_parts:
        if fix_name(pid) == rid or pid == rid:
            key = pid
            break
    if key is None:
        missing.append(rid)
        continue
    group, p = py_parts[key]
    if not r["ok"]:
        print("RUST FAIL", rid, r["error"])
        continue
    outer = p["outer"]
    xs = [c[0] for c in outer]
    ys = [c[1] for c in outer]
    w = max(xs) - min(xs)
    h = max(ys) - min(ys)
    holes = len(p["holes"])
    dw, dh = r["width"] - w, r["height"] - h
    da = r["net_area"] - p["net_area_mm2"]
    pairs += 1
    deltas.append((abs(dw), abs(dh), abs(da) / max(1.0, p["net_area_mm2"]), rid, w, h, r["width"], r["height"], p["net_area_mm2"], r["net_area"], holes, r["holes"]))
    if r["holes"] != holes:
        print(f"HOLE COUNT {rid}: rust={r['holes']} py={holes} allow_pip={p.get('allow_part_in_part')}")
    if abs(dw) > 0.05 or abs(dh) > 0.05 or abs(da) > max(1.0, 1e-4 * abs(p["net_area_mm2"])):
        print(f"DIFF {rid}: dW={dw:.4f} dH={dh:.4f} dA={da:.4f} py=({w:.3f}x{h:.3f}, A={p['net_area_mm2']:.3f}, holes={holes}) rust=({r['width']:.3f}x{r['height']:.3f}, A={r['net_area']:.3f}, holes={r['holes']})")

print(f"matched pairs: {pairs}, missing in Python: {len(missing)}")
if deltas:
    print("max |dW|", max(d[0] for d in deltas))
    print("max |dH|", max(d[1] for d in deltas))
    print("max rel |dA|", max(d[2] for d in deltas))
    worst = sorted(deltas, key=lambda d: -d[2])[:5]
    for d in worst:
        print("  worst area:", d[3], "rel", d[2], "py", d[8], "rust", d[9])
print("nested-island parts in Rust:", [r["file"] for r in rust.values() if r.get("has_nested_islands")])
print("allow_pip parts in Python:", [(fix_name(k), p["id"]) for k, (g, p) in py_parts.items() if p.get("allow_part_in_part")][:20])
