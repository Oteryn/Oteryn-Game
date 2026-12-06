#!/usr/bin/env python3
"""Build the weekly, informational dependency report."""

import argparse
from collections import defaultdict
from pathlib import Path
import time
import tomllib
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen
import json


ROOT = Path(__file__).resolve().parents[2]
USER_AGENT = "oteryn-deps-scan"


def version_tuple(version):
    """Return the numeric core of a stable semantic version."""
    core = version.strip().lstrip("v").split("+", 1)[0]
    if "-" in core:
        raise ValueError(f"not a stable version: {version}")
    parts = core.split(".")
    if len(parts) != 3 or not all(part.isdigit() for part in parts):
        raise ValueError(f"not a semantic version: {version}")
    return tuple(map(int, parts))


def classify_version(current, latest):
    """Classify the largest stable semver component that changed."""
    old, new = version_tuple(current), version_tuple(latest)
    if old == new:
        return "current"
    if old[0] != new[0]:
        return "major"
    if old[1] != new[1]:
        return "minor"
    return "patch"


def exact_pin(value):
    """Extract an exact x.y.z pin from a Cargo dependency value."""
    if isinstance(value, dict):
        value = value.get("version")
    if not isinstance(value, str):
        return None
    value = value.strip()
    if value.startswith("="):
        value = value[1:].strip()
    try:
        version_tuple(value)
    except ValueError:
        return None
    return value


def parse_pins(document):
    sections = [document.get("workspace", {}).get("dependencies", {})]
    sections.extend(document.get(section, {})
                    for section in ("dependencies", "dev-dependencies", "build-dependencies"))
    for target in document.get("target", {}).values():
        sections.extend(target.get(section, {})
                        for section in ("dependencies", "dev-dependencies", "build-dependencies"))
    pins = {}
    for dependencies in sections:
        pins.update({name: pin for name, value in dependencies.items()
                     if (pin := exact_pin(value)) is not None})
    return pins


def lock_duplicates(document):
    versions = defaultdict(set)
    for package in document.get("package", []):
        versions[package["name"]].add(package["version"])
    return {name: sorted(found, key=version_tuple) for name, found in versions.items()
            if len(found) > 1}


def cargo_documents(root):
    paths = [root / "Cargo.toml"]
    paths.extend(sorted((root / "apps").glob("*/Cargo.toml")))
    paths.extend(sorted((root / "crates").glob("**/Cargo.toml")))
    return [(path, tomllib.loads(path.read_text())) for path in paths]


class CratesClient:
    def __init__(self):
        self.last_request = None

    def latest(self, name):
        if self.last_request is not None:
            time.sleep(max(0, 1 - (time.monotonic() - self.last_request)))
        request = Request(f"https://crates.io/api/v1/crates/{quote(name, safe='')}",
                          headers={"User-Agent": USER_AGENT})
        self.last_request = time.monotonic()
        with urlopen(request, timeout=20) as response:
            return json.load(response)["crate"]["max_stable_version"]


def render_report(dependencies, duplicates, rust, vendors, errors, audit, deny):
    lines = ["# Weekly dependency scan", "",
             "This report is informational; available updates and advisories do not fail the job.", "",
             "## Exact Cargo pins", "",
             "| Crate | Pinned | Latest stable | Status |", "|---|---:|---:|---|"]
    if dependencies:
        lines.extend(f"| `{name}` | `{current}` | `{latest}` | {status} |"
                     for name, current, latest, status in dependencies)
    else:
        lines.append("| _None_ | | | current |")
    lines.extend(["", "## Duplicate Cargo.lock packages", ""])
    lines.extend(f"- `{name}`: {', '.join(f'`{v}`' for v in versions)}"
                 for name, versions in sorted(duplicates.items()))
    if not duplicates:
        lines.append("- None.")
    lines.extend(["", "## Rust toolchain", "",
                  f"- Pinned: `{rust[0]}`", f"- Latest stable: `{rust[1]}`",
                  f"- Status: {rust[2]}", "", "## Vendored forks", ""])
    lines.extend(f"- `{name}` `{current}` → `{latest}` ({status})"
                 for name, current, latest, status in vendors)
    if not vendors:
        lines.append("- None.")
    lines.extend(["", "## Network errors", ""])
    lines.extend(f"- `{name}`: {message}" for name, message in errors)
    if not errors:
        lines.append("- None.")
    for heading, contents in (("cargo audit", audit), ("cargo deny check advisories", deny)):
        lines.extend(["", f"## {heading}", "", "```text", contents.rstrip() or "No output.", "```"])
    return "\n".join(lines) + "\n"


def latest_rust():
    request = Request("https://static.rust-lang.org/dist/channel-rust-stable.toml",
                      headers={"User-Agent": USER_AGENT})
    with urlopen(request, timeout=20) as response:
        return tomllib.load(response)["pkg"]["rust"]["version"].split()[0]


def scan(root):
    pins = {}
    for path, document in cargo_documents(root):
        for name, version in parse_pins(document).items():
            pins.setdefault(name, version)
    client, errors, dependencies = CratesClient(), [], []
    cache = {}

    def query(name):
        if name not in cache:
            try:
                cache[name] = client.latest(name)
            except (HTTPError, URLError, TimeoutError, OSError, KeyError, ValueError) as error:
                errors.append((name, str(error)))
                cache[name] = None
        return cache[name]

    for name, current in sorted(pins.items()):
        if latest := query(name):
            dependencies.append((name, current, latest, classify_version(current, latest)))
        else:
            dependencies.append((name, current, "unavailable", "unknown"))

    vendors = []
    for manifest in sorted((root / "vendor").glob("*/Cargo.toml")):
        package = tomllib.loads(manifest.read_text())["package"]
        current, name = package["version"], package["name"]
        if latest := query(name):
            vendors.append((name, current, latest, classify_version(current, latest)))

    pinned_rust = tomllib.loads((root / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    try:
        stable_rust = latest_rust()
        rust = (pinned_rust, stable_rust, classify_version(pinned_rust, stable_rust))
    except (HTTPError, URLError, TimeoutError, OSError, KeyError, ValueError) as error:
        errors.append(("rust stable channel", str(error)))
        rust = (pinned_rust, "unavailable", "unknown")
    lock = tomllib.loads((root / "Cargo.lock").read_text())
    return dependencies, lock_duplicates(lock), rust, vendors, errors


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    try:
        result = scan(ROOT)
        audit = (ROOT / "cargo-audit.txt").read_text(errors="replace")
        deny = (ROOT / "cargo-deny.txt").read_text(errors="replace")
        args.out.write_text(render_report(*result, audit, deny))
    except (OSError, tomllib.TOMLDecodeError, KeyError, TypeError, ValueError) as error:
        print(f"dependency scan failed: {error}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
