"""Geometric analysis of lprobe layouts: L-flange lanes, combs/staircases and gaps.

Usage: python research/lprobe/analyze_layout.py <layout.json> [more.json ...]

For every long L-flange (10284..10287) the placement is transformed exactly as
NestBolt's validator does and its narrow "lane" (the 30-31 mm wide long arm) is
measured at the middle of the part, where only the long arm is present.  A
39 mm lane pitch with a 39 mm shift along the arm is the hand-comb /
staircase interlock seen in research/comb_proto.py; 300 mm pitch is a plain
bounding-box row.
"""
from __future__ import annotations

import json
import math
import sys
from collections import Counter
from pathlib import Path

from shapely.geometry import LineString, Polygon

PARTS_FILE = Path(__file__).resolve().parent / "parts_8mm_rust.json"
PARTS = {p["item"]: p for p in json.loads(PARTS_FILE.read_text(encoding="utf-8"))["parts"]}
L_ITEMS = {"10284", "10285", "10286", "10287"}


def transform(points, p):
    mir, rot = p["mirrored"], p["rotation_radians"]
    c, s = math.cos(rot), math.sin(rot)
    tx, ty = p["x"], p["y"]
    out = []
    for x, y in points:
        if mir:
            x = -x
        out.append((x * c - y * s + tx, x * s + y * c + ty))
    return out


def shape_of(p):
    part = PARTS[p["item"]]
    outer = transform(part["outer"], p)
    holes = [transform(h, p) for h in part["holes"]]
    return Polygon(outer, holes), outer


def lane_of(poly, bb, vertical):
    """The narrow long-arm interval at the middle of the long axis."""
    if vertical:
        y = (bb[1] + bb[3]) / 2
        inter = poly.intersection(LineString([(bb[0] - 5, y), (bb[2] + 5, y)]))
    else:
        x = (bb[0] + bb[2]) / 2
        inter = poly.intersection(LineString([(x, bb[1] - 5), (x, bb[3] + 5)]))
    geoms = getattr(inter, "geoms", [inter])
    spans = []
    for g in geoms:
        if g.is_empty:
            continue
        cs = list(g.coords)
        if vertical:
            spans.append((min(c[0] for c in cs), max(c[0] for c in cs)))
        else:
            spans.append((min(c[1] for c in cs), max(c[1] for c in cs)))
    spans.sort()
    if not spans:
        return None
    # The centreline can pass through the bolt holes in the long arm, splitting
    # it into several spans.  The arm is the union of all of them, not just the
    # widest single span (which would shrink to the web between two holes).
    return (min(s[0] for s in spans), max(s[1] for s in spans))


def analyze(path):
    lay = json.loads(Path(path).read_text(encoding="utf-8"))
    cfg = lay["config"]
    W, H = lay["stock_mm"]
    print("=" * 118)
    print(f"{lay['tag']} | mirror={cfg['mirror']} seed={cfg['seed']} rot={len(cfg['rotations_deg'])} "
          f"sec={cfg['seconds']} quick={cfg['quick_start']} warm={cfg['warm_fraction']} "
          f"comp={cfg['compress_fraction']} win={cfg['window']} | sheets={len(lay['sheets'])} "
          f"pieces={len(lay['placements'])} mirrored={sum(1 for p in lay['placements'] if p['mirrored'])} "
          f"elapsed={lay.get('elapsed_seconds', 0.0):.1f}s")
    for si, sheet in enumerate(lay["sheets"]):
        ps = [p for p in lay["placements"] if p["sheet_index"] == si]
        ls = []
        for p in ps:
            if p["item"] not in L_ITEMS:
                continue
            poly, outer = shape_of(p)
            xs = [q[0] for q in outer]
            ys = [q[1] for q in outer]
            bb = (min(xs), min(ys), max(xs), max(ys))
            vertical = (bb[3] - bb[1]) > 1500
            lane = lane_of(poly, bb, vertical)
            if lane is None:
                continue
            ls.append(dict(item=p["item"], rot=p["rotation_deg"], mir=p["mirrored"],
                           bb=bb, vertical=vertical, lane=lane, poly=poly))
        # analyze vertical Ls grouped by lane x
        report = []
        for orient in (True, False):
            rows = [q for q in ls if q["vertical"] == orient]
            if not rows:
                continue
            rows.sort(key=lambda q: q["lane"][0])
            # drop duplicates at same lane (parts in the same lane cannot happen)
            pitches = []
            for a, b in zip(rows, rows[1:]):
                pitch = b["lane"][0] - a["lane"][0]
                shift = (b["bb"][1] - a["bb"][1]) if orient else (b["bb"][0] - a["bb"][0])
                gap = (b["lane"][0] - a["lane"][1]) if orient else (b["lane"][0] - a["lane"][1])
                pitches.append((round(pitch, 1), round(shift, 1), round(gap, 1),
                                f"{a['item']}/{b['item']}", "M" if b["mir"] else "-"))
            hist = Counter(round(p[0]) for p in pitches)
            staircase = [p for p in pitches if 37 <= p[0] <= 41 and 25 <= abs(p[1]) <= 100]
            aligned = [p for p in pitches if 37 <= p[0] <= 41 and abs(p[1]) < 25]
            boxrow = [p for p in pitches if p[0] > 150]
            report.append((orient, rows, pitches, hist, staircase, aligned, boxrow))
            kind = "vertical" if orient else "horizontal"
            print(f"  sheet{si + 1} {kind} Ls={len(rows)}: lane-pitch histogram "
                  f"{dict(sorted(hist.items()))} | staircase(pitch37-41 & |shift|25-100)={len(staircase)} "
                  f"| aligned(pitch37-41)={len(aligned)} | boxrow(pitch>150)={len(boxrow)}")
            print(f"    pitches (pitch, shift, lane-gap, items, mirror): {pitches}")
            # longest cascade: consecutive rows where pitch ~39 and shift ~same sign 25..100
            best = 0
            run = 1
            for p in pitches:
                if 37 <= p[0] <= 41 and 25 <= abs(p[1]) <= 100:
                    run += 1
                    best = max(best, run)
                else:
                    run = 1
            print(f"    longest consecutive staircase run: {best} pieces")
        print(f"  sheet{si + 1}: pieces={len(ps)} L={len(ls)} small={len(ps) - len(ls)} "
              f"util={sheet['utilization_pct']:.1f}% mirrored={sheet['mirrored_pieces']}")


for arg in sys.argv[1:]:
    analyze(arg)
