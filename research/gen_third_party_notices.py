"""Generate THIRD_PARTY_NOTICES.md and copy third-party licence files.

Reads `cargo metadata --format-version 1`, traverses the resolved normal/build
dependency graph from the root package, and copies licence files found next
to each crate's Cargo.toml into licenses/crates/<name>-<version>/.
"""
from __future__ import annotations

import json
import re
import shutil
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(r"C:\Users\NielsLinnemann\Documents\Laser\LaserNest-rs")
CARGO = r"C:\Users\NielsLinnemann\.cargo\bin\cargo.exe"
LICENSE_DIR = ROOT / "licenses" / "crates"
NOTICE = ROOT / "THIRD_PARTY_NOTICES.md"


def main() -> int:
    raw = subprocess.check_output([CARGO, "metadata", "--format-version", "1"], cwd=ROOT)
    meta = json.loads(raw)
    packages = {p["id"]: p for p in meta["packages"]}
    root_id = meta["resolve"]["root"]
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

    # Direct dependencies of the root package (normal + windows target deps),
    # with their version requirements so the table shows the version actually
    # requested (several crates appear in multiple versions transitively).
    direct_reqs = {
        d["name"]: d.get("req", "*")
        for d in packages[root_id]["dependencies"]
        if d.get("kind") != "dev"
    }

    def req_matches(req: str, version: str) -> bool:
        req = req.strip().lstrip("^=~")
        if req in ("*", ""):
            return True
        return all(w == h for w, h in zip(req.split("."), version.split(".")))

    # Reachable normal/build dependency graph (skip dev-dependencies).
    seen: set[str] = set()
    stack = [root_id]
    while stack:
        pid = stack.pop()
        if pid in seen or pid not in nodes:
            continue
        seen.add(pid)
        for dep in nodes[pid].get("deps", []):
            kinds = [k.get("kind") for k in dep.get("dep_kinds", [])]
            if any(k is None or k == "build" for k in kinds):
                stack.append(dep["pkg"])

    deps = sorted(
        (packages[pid] for pid in seen if pid != root_id),
        key=lambda p: (p["name"].lower(), p["version"]),
    )
    print(f"reachable packages: {len(deps)} (registry, Git and vendored path packages)")
    lic_counts = Counter(p.get("license") or "UNKNOWN" for p in deps)
    for license_id, count in lic_counts.most_common():
        print(f"  {count:3d}  {license_id}")

    # Copy licence files from each package directory.
    copied: dict[str, list[str]] = {}
    missing: list[str] = []
    for p in deps:
        manifest = Path(p["manifest_path"])
        src_dir = manifest.parent
        dest = LICENSE_DIR / f"{p['name']}-{p['version']}"
        files: list[str] = []
        if src_dir.is_dir():
            for f in sorted(src_dir.iterdir()):
                if f.is_file() and re.match(r"(?i)^(licen[cs]e|copying|notice|unlicense)", f.name):
                    dest.mkdir(parents=True, exist_ok=True)
                    shutil.copyfile(f, dest / f.name)
                    files.append(f.name)
        if files:
            copied[p["id"]] = files
        else:
            missing.append(f"{p['name']} {p['version']}")

    lines: list[str] = []
    add = lines.append
    add("# Third-party notices — LaserNest")
    add("")
    add("LaserNest is released under the MIT License (see `LICENSE`). It is built on the")
    add("pure-Rust crates listed below. Each crate remains under its own licence; the")
    add("corresponding licence texts are copied under `licenses/crates/<name>-<version>/`")
    add("where the crate distribution contains them.")
    add("")
    add("**Bundled assets:** Fira Sans Regular/Bold (`assets/FiraSans-*.ttf`) are under the")
    add("SIL Open Font License 1.1 — see `licenses/FiraSans-OFL.txt` and")
    add("`licenses/FiraSans-NOTICE.md` for source URLs and SHA-256 hashes.")
    add("")
    add("**Important copyleft/licence notes:**")
    add("")
    add("- **acadrust 0.7.0** is licensed under the Mozilla Public License 2.0 (MPL-2.0).")
    add("  Its source is available from <https://crates.io/crates/acadrust/0.7.0>; the")
    add("  licence text is in `licenses/crates/acadrust-0.7.0/`.")
    add("- **NestBolt 0.6.1** (MIT) is vendored under `vendor/nestbolt/`; its own")
    add("  `THIRD_PARTY_NOTICES` is included under `licenses/nestbolt/`. It builds on")
    add("  **jagua-rs 2.0.0** (MPL-2.0, source at <https://crates.io/crates/jagua-rs/2.0.0>)")
    add("  and **Sparrow 0.3.0** (MIT, pinned Git revision in Cargo.lock).")
    add("- **geo-polygonize-core 1.3.0** is vendored with its `geo` dependency aligned to 0.33 so it")
    add("  shares NestBolt's geometry dependency; its MIT OR Apache-2.0 licence is unchanged.")
    add("- **svg2pdf 0.13.0** (MIT OR Apache-2.0) is vendored under `vendor/svg2pdf/` with a local")
    add("  determinism fix: font and pending-resource maps are `BTreeMap` instead of `HashMap` so")
    add("  repeated runs write byte-identical PDFs. The upstream licences and NOTICE are unchanged")
    add("  and copied under `licenses/crates/svg2pdf-0.13.0/`.")
    add("- Other MPL-2.0 components, if listed below, keep their source available from crates.io")
    add("  under the same version.")
    add("- MIT, Apache-2.0, BSD, ISC, Zlib, Unicode and similar permissive licences require")
    add("  preserving their copyright and licence notices; the texts are in `licenses/crates/`.")
    add("")
    add("## Direct dependencies")
    add("")
    add("| Crate | Version | Licence | Repository / crates.io |")
    add("|---|---|---|---|")
    selected_direct = []
    for name in sorted(direct_reqs, key=str.lower):
        matches = [
            p
            for p in deps
            if p["name"] == name and req_matches(direct_reqs[name], p["version"])
        ]
        if not matches:
            matches = [p for p in deps if p["name"] == name][:1]
        selected_direct.extend(matches)
    for p in selected_direct:
        repo = p.get("repository") or f"https://crates.io/crates/{p['name']}/{p['version']}"
        add(f"| {p['name']} | {p['version']} | {p.get('license') or 'see crate'} | <{repo}> |")
    add("")
    add("## All resolved dependencies")
    add("")
    add(f"Resolved packages reachable in the Cargo dependency graph: **{len(deps)}**")
    add("(normal and build dependencies for all targets, including vendored path packages and")
    add("pinned Git dependencies; dev-only crates are not distributed).")
    add("")
    add("| Crate | Version | Licence |")
    add("|---|---|---|")
    for p in deps:
        add(f"| {p['name']} | {p['version']} | {p.get('license') or 'see crate'} |")
    add("")
    add("## Licence summary")
    add("")
    add("| Licence identifier (as declared in Cargo metadata) | Crates |")
    add("|---|---:|")
    for license_id, count in lic_counts.most_common():
        add(f"| {license_id} | {count} |")
    add("")
    if missing:
        add("## Crates without a licence file in the local registry copy")
        add("")
        add("The following packages declare a licence in Cargo metadata but no recognised licence")
        add("file was present next to the downloaded manifest; consult the crate on crates.io:")
        add("")
        for m in missing:
            add(f"- {m}")
        add("")
    NOTICE.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote {NOTICE}")
    print(f"copied licence files for {len(copied)} packages; missing: {len(missing)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
