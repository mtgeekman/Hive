"""Checks every locked package against OSV.dev, which carries RustSec and the GitHub advisories.

Reads Cargo.lock (the crates.io packages) and ui/package-lock.json, asks OSV which of those exact
versions have an advisory, and prints each one with its CVE and severity. npm packages only the
dev tooling uses are marked [dev]. A Rust crate's line does not say whether the Windows build
compiles it: `cargo tree -i <name>@<version> --target x86_64-pc-windows-msvc -e normal` does.

Dev only, never shipped: run from anywhere as `python tools/audit/osv_check.py`. It makes network
calls to api.osv.dev, which Hive's own code never does. Exits 1 when it finds an advisory, else 0.
"""

import json
import re
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BATCH = 500


def cargo_packages():
    text = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    found = []
    for block in text.split("[[package]]")[1:]:
        name = re.search(r'^name = "([^"]+)"', block, re.M)
        version = re.search(r'^version = "([^"]+)"', block, re.M)
        source = re.search(r'^source = "([^"]+)"', block, re.M)
        if name and version and source and "crates.io" in source.group(1):
            found.append(("crates.io", name.group(1), version.group(1), False))
    return found


def npm_packages():
    lock = json.loads((ROOT / "ui/package-lock.json").read_text(encoding="utf-8"))
    found = []
    for path, info in lock.get("packages", {}).items():
        if not path or "version" not in info:
            continue
        name = info.get("name") or path.split("node_modules/")[-1]
        found.append(("npm", name, info["version"], bool(info.get("dev"))))
    return found


def post(url, body):
    request = urllib.request.Request(url, data=json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.load(answer)


def get(url):
    with urllib.request.urlopen(url, timeout=60) as answer:
        return json.load(answer)


def main():
    packages = cargo_packages() + npm_packages()
    crates = sum(1 for p in packages if p[0] == "crates.io")
    print(f"Checking {crates} crates and {len(packages) - crates} npm packages against OSV.dev")
    hits = []
    for at in range(0, len(packages), BATCH):
        batch = packages[at : at + BATCH]
        queries = [{"package": {"ecosystem": eco, "name": name}, "version": version} for eco, name, version, _ in batch]
        for package, result in zip(batch, post("https://api.osv.dev/v1/querybatch", {"queries": queries})["results"]):
            for vuln in result.get("vulns", []):
                hits.append((package, vuln["id"]))
    seen = set()
    for (eco, name, version, dev), vid in hits:
        if (name, version, vid) in seen:
            continue
        seen.add((name, version, vid))
        advisory = get(f"https://api.osv.dev/v1/vulns/{vid}")
        cves = ",".join(a for a in advisory.get("aliases", []) if a.startswith("CVE")) or "-"
        severity = (advisory.get("database_specific") or {}).get("severity") or ""
        summary = (advisory.get("summary") or advisory.get("details", "")).replace("\n", " ")[:110]
        tag = " [dev]" if dev else ""
        print(f"{eco:9} {name} {version}{tag} {vid} {cves} {severity} :: {summary}")
    print(f"Advisories found: {len(seen)}")
    return 1 if seen else 0


if __name__ == "__main__":
    sys.exit(main())
