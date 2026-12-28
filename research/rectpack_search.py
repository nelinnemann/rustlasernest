"""Experiment: randomized multi-start MaxRects on the *existing* top-level units.

This does not change hole pre-nesting; it only asks whether a stronger general
rectangle-bin search can pack the same 4 mm / 1 mm top-level units into fewer
sheets.  Reads the v2 output CSV, uses the recorded top-level bbox plus the
configured gap, and models the stock as one large bin.
"""
from __future__ import annotations

import csv
import math
import random
import sys
import time
from collections import defaultdict
from pathlib import Path

OUT = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs\research\out_fix12")
STOCK_W, STOCK_H, EDGE = 1500.0, 3000.0, 10.0
GAP_BY_GROUP = {
    "1mm_S235JR": 1.0,
    "1.5mm_S235JR": 1.5,
    "2mm_S235JR": 2.0,
    "3mm_S235JR": 3.0,
    "4mm_S235JR": 4.0,
    "6mm_S235JR": 6.0,
    "8mm_S235JR": 8.0,
    "1mm_DX51D+Z275": 1.0,
}


def load_units():
    rows = list(csv.DictReader((OUT / "packing_report.csv").open(encoding="utf-8-sig")))
    units = defaultdict(list)
    for r in rows:
        if r["In_Hole"] == "yes":
            continue
        units[r["Group"]].append((float(r["Width_mm"]), float(r["Height_mm"]), r["Item"], int(r["Sheet"])))
    return units


class Rect:
    __slots__ = ("x", "y", "w", "h")

    def __init__(self, x, y, w, h):
        self.x, self.y, self.w, self.h = x, y, w, h

    @property
    def right(self):
        return self.x + self.w

    @property
    def top(self):
        return self.y + self.h

    def contains(self, o):
        return o.x >= self.x and o.y >= self.y and o.right <= self.right and o.top <= self.top

    def intersects(self, o):
        return not (self.y >= o.top or self.top <= o.y or self.x >= o.right or self.right <= o.x)


class Bin:
    def __init__(self, w, h, fitness):
        self.free = [Rect(0.0, 0.0, w, h)]
        self.placed = []
        self.fitness = fitness

    def fit_value(self, m, w, h):
        if self.fitness == "bssf":
            return min(m.w - w, m.h - h)
        if self.fitness == "baf":
            return m.w * m.h - w * h
        if self.fitness == "bl":
            return m.y + h
        return max(m.w - w, m.h - h)

    def select(self, w, h, rotation=True):
        best = None
        for m in self.free:
            if w <= m.w + 1e-12 and h <= m.h + 1e-12:
                fit = self.fit_value(m, w, h)
                if best is None or fit < best[1] - 1e-12:
                    best = (Rect(m.x, m.y, w, h), fit)
        if rotation:
            for m in self.free:
                if h <= m.w + 1e-12 and w <= m.h + 1e-12:
                    fit = self.fit_value(m, h, w)
                    if best is None or fit < best[1] - 1e-12:
                        best = (Rect(m.x, m.y, h, w), fit)
        return best

    def add(self, w, h, rotation=True):
        sel = self.select(w, h, rotation)
        if sel is None:
            return False
        r = sel[0]
        nxt = []
        for m in self.free:
            if m.intersects(r):
                if r.x > m.x:
                    nxt.append(Rect(m.x, m.y, r.x - m.x, m.h))
                if r.right < m.right:
                    nxt.append(Rect(r.right, m.y, m.right - r.right, m.h))
                if r.top < m.top:
                    nxt.append(Rect(m.x, r.top, m.w, m.top - r.top))
                if r.y > m.y:
                    nxt.append(Rect(m.x, m.y, m.w, r.y - m.y))
            else:
                nxt.append(m)
        # Remove contained free rectangles.
        keep = []
        for i, a in enumerate(nxt):
            contained = False
            for j, b in enumerate(nxt):
                if i == j:
                    continue
                if b.contains(a) and (not a.contains(b) or j < i):
                    contained = True
                    break
            if not contained:
                keep.append(a)
        self.free = keep
        self.placed.append(r)
        return True


def pack(units, order, fitness, rotation=True):
    bins = []
    for idx in order:
        w, h, *_ = units[idx]
        placed = False
        chosen = None
        for bi, b in enumerate(bins):
            sel = b.select(w, h, rotation)
            if sel is not None and (chosen is None or sel[1] < chosen[0] - 1e-12):
                chosen = (sel[1], bi)
        if chosen is not None:
            bins[chosen[1]].add(w, h, rotation)
            placed = True
        if not placed:
            b = Bin(1484.0, 2984.0, fitness)
            if not b.add(w, h, rotation):
                return None
            bins.append(b)
    return bins


def score(units, order, fitness):
    bins = pack(units, order, fitness)
    if bins is None:
        return (10**9, 0.0)
    # Objective: sheet count first, then encourage load on the final sheet to be
    # low (suggesting it could disappear) and full sheets to be balanced.
    areas = [sum(r.w * r.h for r in b.placed) for b in bins]
    last = areas[-1]
    return (len(bins), last)


def main():
    group_filter = sys.argv[1] if len(sys.argv) > 1 else "4mm_S235JR"
    trials = int(sys.argv[2]) if len(sys.argv) > 2 else 100
    units_raw = load_units()
    for group, raw in sorted(units_raw.items()):
        if group not in GAP_BY_GROUP:
            continue
        if group_filter not in ("all", group):
            continue
        gap = GAP_BY_GROUP[group]
        units = [(w + gap, h + gap) for w, h, *_ in raw]
        n = len(units)
        base_orders = []
        for keyname, key in [
            ("area", lambda i: units[i][0] * units[i][1]),
            ("perimeter", lambda i: units[i][0] + units[i][1]),
            ("long", lambda i: (max(units[i]), min(units[i]))),
            ("width", lambda i: units[i][0]),
            ("height", lambda i: units[i][1]),
        ]:
            base_orders.append((keyname, sorted(range(n), key=key, reverse=True)))
        print(f"=== {group}: {n} top-level units, {len(base_orders)} sort orders, {trials} random trials", flush=True)
        best = None
        for name, order in base_orders:
            for fitness in ("bssf", "baf", "bl", "blsf"):
                sc = score(units, order, fitness)
                if best is None or sc < best[0]:
                    best = (sc, fitness, name, order)
                    print(f"  base {name:<9} {fitness:<5} -> {sc[0]} sheets last={sc[1]/1e6:.2f}m2", flush=True)
        rng = random.Random(12345)
        start = time.time()
        for t in range(trials):
            # Mix of full shuffles and sorted order with random noise.
            mode = t % 3
            if mode == 0:
                order = list(range(n))
                rng.shuffle(order)
            elif mode == 1:
                noise = {i: rng.random() for i in range(n)}
                order = sorted(range(n), key=lambda i: units[i][0] * units[i][1] * (0.7 + 0.6 * noise[i]), reverse=True)
            else:
                noise = {i: rng.random() for i in range(n)}
                order = sorted(range(n), key=lambda i: max(units[i]) * (0.7 + 0.6 * noise[i]), reverse=True)
            when = None
            for fitness in ("bssf", "baf", "bl", "blsf"):
                sc = score(units, order, fitness)
                if best is None or sc < best[0]:
                    best = (sc, fitness, f"random-{t}", list(order))
                    print(f"  trial {t:<4} {fitness:<5} -> {sc[0]} sheets last={sc[1]/1e6:.2f}m2", flush=True)
                    when = fitness
            if when and t % 10 == 0:
                print(f"    ... after {t+1} trials, {time.time()-start:.1f}s", flush=True)
        sc, fitness, name, _ = best
        print(f"BEST {group}: {sc[0]} sheets (baseline output {max(u[3] for u in raw)}), last-sheet {sc[1]/1e6:.2f}m2, {fitness}, {name}", flush=True)


if __name__ == "__main__":
    main()
