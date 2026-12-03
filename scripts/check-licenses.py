#!/usr/bin/env python3
"""Dependency license gate.

Scans Cargo.lock and package-lock.json and fails on copyleft / non-commercial
licenses. Designed to run in CI with only Python 3.11+ and no network.

Usage:
  python3 scripts/check-licenses.py            # scan current repo
  python3 scripts/check-licenses.py --root .   # explicit root
  python3 scripts/check-licenses.py --warn-unknown
  python3 scripts/check-licenses.py --markdown THIRD-PARTY-LICENSES.md
"""
from __future__ import annotations

import argparse
import glob
import io
import json
import os
import sys
import tarfile
import tomllib
from dataclasses import dataclass

ALLOW = {
    "MIT", "MIT-0", "APACHE-2.0", "APACHE-2.0 WITH LLVM-EXCEPTION",
    "BSD-2-CLAUSE", "BSD-3-CLAUSE", "ISC", "ZLIB", "0BSD", "UNLICENSE",
    "UNICODE-3.0", "CDLA-PERMISSIVE-2.0", "BSL-1.0", "CC0-1.0",
    "MIT OR APACHE-2.0",  # normalized legacy spellings handled below
}
# Strong copyleft or non-commercial terms: hard failure unless the expression
# offers a permissive OR branch.
DENY = {
    "AGPL-3.0", "AGPL-3.0-ONLY", "AGPL-3.0-OR-LATER",
    "GPL-2.0", "GPL-2.0-ONLY", "GPL-2.0-OR-LATER",
    "GPL-3.0", "GPL-3.0-ONLY", "GPL-3.0-OR-LATER",
    "SSPL-1.0", "EUPL-1.1", "EUPL-1.2", "BUSL-1.1",
    "CC-BY-NC-4.0", "CC-BY-NC-SA-4.0", "CC-BY-SA-4.0",
    "OSL-3.0", "EPL-2.0", "CDDL-1.0", "CDDL-1.1",
    "COMMONS-CLAUSE", "JSON",  # JSON license is legally awkward; review
}
# Weak copyleft: allowed only with an explicit, reviewed exception.
REVIEW = {"LGPL-2.1", "LGPL-2.1-ONLY", "LGPL-2.1-OR-LATER",
          "LGPL-3.0", "LGPL-3.0-ONLY", "LGPL-3.0-OR-LATER",
          "MPL-2.0", "EPL-1.0"}


KNOWN = {
    # Verified against crates.io; used when the local registry cache is cold.
    "ar_archive_writer": "Apache-2.0 WITH LLVM-exception",
    "fd-lock": "MIT OR Apache-2.0",
    "fiat-crypto": "MIT OR Apache-2.0 OR BSD-1-Clause",
    "linux-raw-sys": "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
    "libredox": "MIT",
    "memfd": "MIT OR Apache-2.0",
    "object": "Apache-2.0 OR MIT",
    "psm": "MIT OR Apache-2.0",
    "redox_syscall": "MIT",
    "redox_users": "MIT",
    "rustix-linux-procfs": "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
    "winapi": "MIT OR Apache-2.0",
    "winapi-i686-pc-windows-gnu": "MIT OR Apache-2.0",
    "winapi-util": "Unlicense OR MIT",
    "winapi-x86_64-pc-windows-gnu": "MIT OR Apache-2.0",
    "windows-sys": "MIT OR Apache-2.0",
    "windows-targets": "MIT OR Apache-2.0",
    "windows_aarch64_gnullvm": "MIT OR Apache-2.0",
    "windows_aarch64_msvc": "MIT OR Apache-2.0",
    "windows_i686_msvc": "MIT OR Apache-2.0",
    "windows_x86_64_gnu": "MIT OR Apache-2.0",
    "windows_x86_64_gnullvm": "MIT OR Apache-2.0",
    "windows_x86_64_msvc": "MIT OR Apache-2.0",
    "winx": "Apache-2.0 WITH LLVM-exception",
}

@dataclass
class Finding:
    ecosystem: str
    name: str
    version: str
    license: str
    status: str  # ok | review | fail | skip
    note: str = ""


def split_top(expr: str, op: str) -> list[str]:
    """Split on a top-level operator, ignoring parentheses."""
    parts, depth, start = [], 0, 0
    i = 0
    while i < len(expr):
        c = expr[i]
        if c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
        elif depth == 0 and expr[i:i + len(op)].upper() == op:
            parts.append(expr[start:i].strip())
            i += len(op)
            start = i
            continue
        i += 1
    parts.append(expr[start:].strip())
    return [p for p in parts if p]


def strip_parens(expr: str) -> str:
    expr = expr.strip()
    while expr.startswith("(") and expr.endswith(")"):
        depth = 0
        balanced = True
        for i, c in enumerate(expr):
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0 and i != len(expr) - 1:
                    balanced = False
                    break
        if not balanced:
            break
        expr = expr[1:-1].strip()
    return expr


def norm(expr: str) -> str:
    return " ".join(expr.upper().split())


def evaluate(expr: str) -> tuple[str, str]:
    """Return (status, note) for an SPDX-ish expression."""
    e = strip_parens(expr).replace("/", " OR ")
    if not e or e.upper() == "UNKNOWN":
        return "review", "license missing"
    if e.upper().startswith("LICENSEREF-"):
        return "skip", "private package"

    and_parts = split_top(e, " AND ")
    if len(and_parts) > 1:
        statuses = [evaluate(p) for p in and_parts]
        for status, note in statuses:
            if status == "fail":
                return "fail", note
        for status, note in statuses:
            if status == "review":
                return "review", note
        return "ok", ""

    or_parts = split_top(e, " OR ")
    if len(or_parts) > 1:
        results = [(p, *evaluate(p)) for p in or_parts]
        for p, status, _ in results:
            if status == "ok":
                weak = [x for x, st, _ in results if st == "review"]
                note = "choose permissive branch over " + ", ".join(weak) if weak else ""
                return "ok", note
        for p, status, note in results:
            if status == "fail":
                return "fail", note
        return "review", results[0][2]

    token = norm(e)
    if token in ALLOW:
        return "ok", ""
    if any(token == d or token.startswith(d) for d in DENY):
        return "fail", "copyleft/non-commercial: " + token
    if any(token == r or token.startswith(r) for r in REVIEW):
        return "review", "weak copyleft: " + token
    return "review", "unknown license"


def cargo_license(name: str, version: str, roots: list[str]) -> str | None:
    for r in roots:
        f = os.path.join(r, f"{name}-{version}", "Cargo.toml")
        if os.path.exists(f):
            try:
                return tomllib.load(open(f, "rb")).get("package", {}).get("license")
            except Exception:
                return None
    # Fall back to cached .crate archives.
    for f in glob.glob(os.path.expanduser("~/.cargo/registry/cache/*/*.crate")):
        base = os.path.basename(f)[:-6]
        if not base.endswith(f"-{version}"):
            continue
        if "-".join(base.split("-")[: -1]) != name:
            continue
        try:
            with tarfile.open(f, "r:gz") as t:
                m = [x for x in t.getmembers()
                     if x.name.endswith("/Cargo.toml") and x.name.count("/") == 1]
                if m:
                    d = tomllib.load(io.BytesIO(t.extractfile(m[0]).read()))
                    return d.get("package", {}).get("license")
        except Exception:
            return None
    return None


def scan_cargo(root: str) -> list[Finding]:
    lock = os.path.join(root, "Cargo.lock")
    if not os.path.exists(lock):
        return []
    data = tomllib.load(open(lock, "rb"))
    roots = glob.glob(os.path.expanduser("~/.cargo/registry/src/*"))
    out = []
    for p in data.get("package", []):
        name, version = p["name"], p["version"]
        lic = cargo_license(name, version, roots) or KNOWN.get(name)
        if not lic:
            # Path/workspace crates have no `source`; our own git deps start with aiapp-.
            src = p.get("source") or ""
            own = (not src) or (src.startswith("git+") and name.startswith("aiapp-"))
            lic = "LicenseRef-Proprietary" if own else "UNKNOWN"
        status, note = evaluate(lic)
        out.append(Finding("cargo", name, version, lic, status, note))
    return out


def scan_npm(root: str) -> list[Finding]:
    out = []
    for lock in glob.glob(os.path.join(root, "**", "package-lock.json"), recursive=True):
        if "node_modules" in lock:
            continue
        try:
            data = json.load(open(lock))
        except Exception:
            continue
        for path, meta in (data.get("packages") or {}).items():
            if not path or not isinstance(meta, dict):
                continue
            name = meta.get("name") or path.split("node_modules/")[-1]
            version = meta.get("version", "")
            lic = meta.get("license") or "UNKNOWN"
            if isinstance(lic, list):
                lic = " OR ".join(lic)
            status, note = evaluate(str(lic))
            out.append(Finding("npm", name, version, str(lic), status, note))
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=".")
    ap.add_argument("--warn-unknown", action="store_true")
    ap.add_argument("--markdown", default="")
    args = ap.parse_args()

    findings = scan_cargo(args.root) + scan_npm(args.root)
    if not findings:
        print("no lockfiles found")
        return 0

    fails = [f for f in findings if f.status == "fail"]
    reviews = [f for f in findings if f.status == "review"]
    skips = [f for f in findings if f.status == "skip"]

    print(f"scanned {len(findings)} packages: "
          f"{len(findings) - len(fails) - len(reviews) - len(skips)} ok, "
          f"{len(reviews)} review, {len(fails)} fail, {len(skips)} private")

    for f in sorted(fails, key=lambda x: (x.ecosystem, x.name)):
        print(f"FAIL  [{f.ecosystem}] {f.name} {f.version}: {f.license} ({f.note})")
    for f in sorted(reviews, key=lambda x: (x.ecosystem, x.name)):
        print(f"REVIEW [{f.ecosystem}] {f.name} {f.version}: {f.license} ({f.note})")

    if args.markdown:
        with open(args.markdown, "w") as fh:
            fh.write("# Third-Party Licenses\n\n")
            fh.write("Generated by `scripts/check-licenses.py`. Review before release.\n\n")
            fh.write("| Ecosystem | Package | Version | License | Status |\n")
            fh.write("|---|---|---|---|---|\n")
            for f in sorted(findings, key=lambda x: (x.ecosystem, x.name)):
                fh.write(f"| {f.ecosystem} | {f.name} | {f.version} | {f.license} | {f.status} |\n")
        print(f"wrote {args.markdown}")

    if fails:
        return 1
    if reviews and not args.warn_unknown:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
