"""Run a matrix of nest-probe benchmarks and aggregate results/summary.json."""
from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXE = HERE / "target" / "release" / "nest-probe.exe"
DATA = HERE / "data"
RESULTS = HERE / "results"
STOCHASTIC = {"ga", "brkga", "sa", "gdrr", "alns"}
DEFAULT_STRATEGIES = "blf,nfp,ga,brkga,sa,gdrr,alns"


def utc_now() -> str:
    return dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def parse_list(value: str) -> list[str]:
    return [v.strip() for v in value.split(",") if v.strip()]


def read_groups() -> list[dict]:
    return json.loads((DATA / "groups_index.json").read_text(encoding="utf-8"))["groups"]


def load_summary(path: Path) -> dict:
    if path.exists():
        try:
            return json.loads(path.read_text(encoding="utf-8"))
        except Exception:
            pass
    return {"runs": []}


def save_summary(path: Path, summary: dict) -> None:
    summary["updated_at"] = utc_now()
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(summary, ensure_ascii=False, indent=1), encoding="utf-8")
    tmp.replace(path)
    runs = summary["runs"]
    fields = ["run_id", "group", "strategy", "time_ms", "seed", "threads", "pip_requested", "sort_mode",
              "pip_effective_outlines", "exit_code", "ok", "sheets", "placed", "requested",
              "unplaced", "utilization", "wall_ms", "computation_ms", "stop_reason",
              "generations", "iterations", "check_ran", "check_violations", "check_ms",
              "min_edge_clearance_mm", "max_sheet_used_length_y_mm", "result_path", "error"]
    csv_path = path.with_suffix(".csv")
    with csv_path.open("w", encoding="utf-8", newline="") as fh:
        w = csv.DictWriter(fh, fieldnames=fields, extrasaction="ignore")
        w.writeheader()
        for r in runs:
            w.writerow(r)


def record_from_output(run_id: str, out_path: Path, group: str, strategy: str, time_ms: int,
                       seed: int | None, threads: int, pip: str, exit_code: int,
                       stdout: str, stderr: str) -> dict:
    rec = {
        "run_id": run_id, "group": group, "strategy": strategy, "time_ms": time_ms,
        "seed": seed, "threads": threads, "pip_requested": pip, "exit_code": exit_code,
        "ok": False, "result_path": str(out_path), "finished_at": utc_now(),
        "stdout": stdout.strip(), "stderr": stderr.strip()[-4000:],
    }
    if out_path.exists():
        try:
            doc = json.loads(out_path.read_text(encoding="utf-8"))
        except Exception as exc:
            rec["error"] = f"cannot parse output: {exc}"
            return rec
        if not doc.get("ok", False):
            rec["error"] = doc.get("error", "probe reported failure")
            return rec
        check = doc.get("check", {})
        edge = doc.get("edge", {})
        rec.update({
            "ok": exit_code == 0,
            "material": doc.get("material"),
            "thickness_mm": doc.get("thickness_mm"),
            "pip_requested": doc.get("pip_requested", pip),
            "sort_mode": doc.get("sort_mode"),
            "pip_supported": doc.get("pip_supported"),
            "pip_effective_outlines": doc.get("pip_effective_outlines"),
            "sheets": doc.get("sheets"),
            "placement_sheet_count": doc.get("placement_sheet_count"),
            "placed": doc.get("placed_pieces"),
            "requested": doc.get("requested_pieces"),
            "unplaced": doc.get("unplaced_pieces"),
            "unplaced_ids": doc.get("unplaced_ids"),
            "unplaced_reasons": doc.get("unplaced_reasons"),
            "utilization": doc.get("utilization"),
            "utilization_recomputed": doc.get("utilization_recomputed"),
            "total_piece_area_mm2": doc.get("total_piece_area_mm2"),
            "wall_ms": doc.get("wall_time_ms"),
            "computation_ms": doc.get("computation_time_ms"),
            "stop_reason": doc.get("stop_reason"),
            "generations": doc.get("generations"),
            "iterations": doc.get("iterations"),
            "best_fitness": doc.get("best_fitness"),
            "check_ran": check.get("ran"),
            "check_passed": check.get("passed"),
            "check_violations": check.get("violations"),
            "check_ms": check.get("elapsed_ms"),
            "min_edge_clearance_mm": edge.get("min_edge_clearance_mm"),
            "max_sheet_used_length_y_mm": edge.get("max_sheet_used_length_y_mm"),
        })
        if exit_code != 0:
            rec["error"] = f"exit code {exit_code} (violations or solver error)"
    else:
        rec["error"] = "no output JSON written"
    return rec


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--groups", default="all", help="comma list or 'all'")
    ap.add_argument("--strategies", default=DEFAULT_STRATEGIES)
    ap.add_argument("--times", default="5000,15000", help="comma list of ms")
    ap.add_argument("--seeds", default="", help="comma list; empty = no seed")
    ap.add_argument("--threads", type=int, default=8)
    ap.add_argument("--pip", default="auto", choices=["auto", "on", "off"])
    ap.add_argument("--sort", default="none",
                    choices=["none", "area-desc", "area-asc", "bbox-desc", "bbox-asc"])
    ap.add_argument("--no-check", action="store_true")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--summary", default=str(RESULTS / "summary.json"))
    ap.add_argument("--out-dir", default=str(RESULTS))
    ap.add_argument("--population", type=int, default=None)
    ap.add_argument("--generations", type=int, default=None)
    ap.add_argument("--iterations", type=int, default=None)
    ap.add_argument("--stagnation", type=int, default=None)
    ap.add_argument("--target-utilization", type=float, default=None)
    args = ap.parse_args()

    groups = read_groups()
    labels = [g["group"] for g in groups]
    if args.groups == "all":
        selected = labels
    else:
        selected = [g for g in parse_list(args.groups) if g in labels]
        missing = sorted(set(parse_list(args.groups)) - set(labels))
        if missing:
            print(f"unknown groups: {missing}; known: {labels}", file=sys.stderr)
            return 2
    strategies = parse_list(args.strategies)
    times = [int(t) for t in parse_list(args.times)]
    seeds: list[int | None] = [int(s) for s in parse_list(args.seeds)] or [None]

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    summary_path = Path(args.summary)
    summary = load_summary(summary_path)
    by_id = {r["run_id"]: r for r in summary["runs"]}

    extra = {}
    if args.population is not None:
        extra["population"] = args.population
    if args.generations is not None:
        extra["generations"] = args.generations
    if args.iterations is not None:
        extra["iterations"] = args.iterations
    if args.stagnation is not None:
        extra["stagnation"] = args.stagnation
    if args.target_utilization is not None:
        extra["target"] = args.target_utilization

    ran = []
    for group in selected:
        for strategy in strategies:
            for time_ms in times:
                for seed in seeds:
                    pip_tag = args.pip
                    name = f"{group}__{strategy}__{time_ms}ms__pip-{pip_tag}"
                    if seed is not None and strategy in STOCHASTIC:
                        name += f"__seed-{seed}"
                    name += f"__t{args.threads}"
                    if args.sort != "none":
                        name += f"__sort-{args.sort}"
                    if extra:
                        name += "__" + "_".join(f"{k}{v}" for k, v in extra.items())
                    out_path = out_dir / f"{name}.json"
                    run_id = out_path.name
                    if run_id in by_id and by_id[run_id].get("ok") and not args.force:
                        print(f"[skip] {run_id} (already ok)")
                        continue
                    cmd = [str(EXE), "--group", group, "--strategy", strategy,
                           "--time-ms", str(time_ms), "--threads", str(args.threads),
                           "--pip", args.pip, "--sort", args.sort, "--out", str(out_path)]
                    if seed is not None and strategy in STOCHASTIC:
                        cmd += ["--seed", str(seed)]
                    if args.no_check:
                        cmd += ["--no-check"]
                    for k, v in extra.items():
                        if k == "population":
                            cmd += ["--population", str(v)]
                        elif k == "generations":
                            cmd += ["--generations", str(v)]
                        elif k == "iterations":
                            cmd += ["--iterations", str(v)]
                        elif k == "stagnation":
                            cmd += ["--stagnation", str(v)]
                        elif k == "target":
                            cmd += ["--target-utilization", str(v)]
                    print(f"[run ] {run_id}", flush=True)
                    t0 = time.perf_counter()
                    proc = subprocess.run(cmd, cwd=HERE, capture_output=True, text=True)
                    host_s = time.perf_counter() - t0
                    if proc.stdout.strip():
                        print("       " + proc.stdout.strip().replace("\n", "\n       "), flush=True)
                    if proc.stderr.strip():
                        print("       stderr: " + proc.stderr.strip()[-1000:], flush=True)
                    rec = record_from_output(run_id, out_path, group, strategy, time_ms, seed,
                                             args.threads, args.pip, proc.returncode,
                                             proc.stdout, proc.stderr)
                    rec["host_wall_s"] = round(host_s, 3)
                    by_id[run_id] = rec
                    summary["runs"] = sorted(by_id.values(), key=lambda r: (
                        r.get("group", ""), r.get("strategy", ""), r.get("time_ms", 0),
                        r.get("seed") or 0, r.get("threads", 0), r.get("pip_requested", ""),
                        r.get("run_id", "")))
                    save_summary(summary_path, summary)
                    ran.append(rec)

    if ran:
        print("\n--- this invocation ---")
        print(f"{'group':18s} {'strat':6s} {'ms':>6s} {'seed':>4s} {'pip':>4s} {'sheets':>6s} {'placed':>7s} "
              f"{'util':>7s} {'wall_ms':>8s} {'check':>5s} {'stop':>15s}")
        for r in ran:
            print(f"{r.get('group',''):18s} {r.get('strategy',''):6s} {r.get('time_ms',0):6d} "
                  f"{str(r.get('seed')):>4s} {str(r.get('pip_effective_outlines','')):>4s} "
                  f"{str(r.get('sheets','')):>6s} {str(r.get('placed','')):>7s} "
                  f"{r.get('utilization',0):7.4f} {str(r.get('wall_ms','')):>8s} "
                  f"{str(r.get('check_violations','')):>5s} {str(r.get('stop_reason','')):>15s}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
