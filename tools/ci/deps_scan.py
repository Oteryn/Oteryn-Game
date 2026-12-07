#!/usr/bin/env python3
"""Build the weekly, informational dependency report."""

import argparse
from collections import defaultdict
from http.client import IncompleteRead
import json
import os
from pathlib import Path
import time
import tomllib
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
USER_AGENT = "oteryn-deps-scan"
NETWORK_BUDGET_SECONDS = 600
REQUEST_TIMEOUT_SECONDS = 5
# crates.io crawler policy: at most one request per second.
REQUEST_INTERVAL_SECONDS = 1.0
# GitHub refuses an issue body longer than this many characters.
ISSUE_BODY_LIMIT = 65536
# Advisories that cargo audit still reports and that are accepted with a reason.
# Remove an entry when the lock file no longer contains the affected version.
KNOWN_ADVISORIES = (
    ("RUSTSEC-2026-0386", "tokio",
     "the vulnerable AsyncFd API is not called; the vendored tokio fork is removed by "
     "FORK-REMOVE, which moves the workspace to tokio 1.54.1"),
    ("RUSTSEC-2026-0459", "libsqlite3-sys",
     "the sqlx sqlite feature is off, so the crate is only in the lock file and not "
     "built; a later sqlx bump drops it"),
)


def version_tuple(version):
    """Return the numeric core of a semantic version, including prereleases."""
    core = version.strip().lstrip("v").split("+", 1)[0].split("-", 1)[0]
    parts = core.split(".")
    if len(parts) != 3 or not all(part.isdigit() for part in parts):
        raise ValueError(f"not a semantic version: {version}")
    return tuple(map(int, parts))


def classify_version(current, latest):
    old, new = version_tuple(current), version_tuple(latest)
    if old == new:
        return "current"
    if old[0] != new[0]:
        return "major"
    if old[1] != new[1]:
        return "minor"
    return "patch"


def dependency_pin(name, value):
    """Return a registry crate name and explicitly exact Cargo requirement."""
    if isinstance(value, dict):
        if "path" in value:
            return None
        registry_name = value.get("package", name)
        value = value.get("version")
    else:
        registry_name = name
    if not isinstance(value, str) or not value.strip().startswith("="):
        return None
    version = value.strip()[1:].strip()
    try:
        version_tuple(version)
    except ValueError:
        return None
    return registry_name, version


def exact_pin(value):
    result = dependency_pin("dependency", value)
    return result[1] if result else None


def parse_pins(document):
    sections = [document.get("workspace", {}).get("dependencies", {})]
    sections.extend(document.get(section, {})
                    for section in ("dependencies", "dev-dependencies", "build-dependencies"))
    for target in document.get("target", {}).values():
        sections.extend(target.get(section, {})
                        for section in ("dependencies", "dev-dependencies", "build-dependencies"))
    pins = {}
    for dependencies in sections:
        for name, value in dependencies.items():
            if pin := dependency_pin(name, value):
                pins[pin[0]] = pin[1]
    return pins


def lock_duplicates(document):
    versions = defaultdict(set)
    for package in document.get("package", []):
        versions[package["name"]].add(package["version"])
    return {name: sorted(found, key=lambda version: (version_tuple(version), version))
            for name, found in versions.items() if len(found) > 1}


def collapse_multiline_inline_tables(contents):
    """Collapse newlines inside inline tables accepted by Cargo but not TOML 1.0."""
    output, braces, quote_char, escaped = [], 0, None, False
    for character in contents:
        if quote_char:
            output.append(character)
            if quote_char == '"' and character == "\\" and not escaped:
                escaped = True
            elif character == quote_char and not escaped:
                quote_char = None
            else:
                escaped = False
        elif character in ('"', "'"):
            quote_char = character
            output.append(character)
        elif character == "{":
            braces += 1
            output.append(character)
        elif character == "}":
            if braces:
                index = len(output) - 1
                while index >= 0 and output[index].isspace():
                    index -= 1
                if index >= 0 and output[index] == ",":
                    del output[index]
            braces -= 1
            output.append(character)
        elif character == "\n" and braces:
            output.append(" ")
        else:
            output.append(character)
    return "".join(output)


def load_toml(path):
    contents = path.read_text()
    try:
        return tomllib.loads(contents)
    except tomllib.TOMLDecodeError:
        return tomllib.loads(collapse_multiline_inline_tables(contents))


def cargo_documents(root):
    workspace = load_toml(root / "Cargo.toml")
    paths = {root / "Cargo.toml"}
    for member in workspace.get("workspace", {}).get("members", []):
        paths.update(path / "Cargo.toml" for path in root.glob(member) if path.is_dir())
    return [(path, load_toml(path)) for path in sorted(paths)]


class CratesClient:
    def __init__(self, budget=NETWORK_BUDGET_SECONDS):
        self.deadline = time.monotonic() + budget
        self.next_request = 0.0

    def latest(self, name):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("dependency lookup time budget exhausted")
        time.sleep(max(0.0, self.next_request - time.monotonic()))
        self.next_request = time.monotonic() + REQUEST_INTERVAL_SECONDS
        request = Request(f"https://crates.io/api/v1/crates/{quote(name, safe='')}",
                          headers={"User-Agent": USER_AGENT})
        with urlopen(request, timeout=min(REQUEST_TIMEOUT_SECONDS, remaining)) as response:
            return json.load(response)["crate"]["max_stable_version"]


def render_report(dependencies, duplicates, rust, vendors, errors, audit, deny, run_url=None):
    lines = ["# Weekly dependency scan", "",
             "This report is informational; available updates and advisories do not fail the job.", "",
             "## Exact Cargo pins", "", "| Crate | Pinned | Latest stable | Status |",
             "|---|---:|---:|---|"]
    lines.extend(f"| `{name}` | `{current}` | `{latest}` | {status} |"
                 for name, current, latest, status in dependencies)
    if not dependencies:
        lines.append("| _None_ | | | current |")
    lines.extend(["", "## Duplicate Cargo.lock packages", ""])
    lines.extend(f"- `{name}`: {', '.join(f'`{v}`' for v in versions)}"
                 for name, versions in sorted(duplicates.items()))
    if not duplicates:
        lines.append("- None.")
    lines.extend(["", "## Rust toolchain", "", f"- Pinned: `{rust[0]}`",
                  f"- Latest stable: `{rust[1]}`", f"- Status: {rust[2]}",
                  "", "## Vendored forks", ""])
    lines.extend(f"- `{name}` `{current}` → `{latest}` ({status})"
                 for name, current, latest, status in vendors)
    if not vendors:
        lines.append("- None.")
    outputs = [("cargo audit", audit.rstrip() or "No output."),
               ("cargo deny check advisories", deny.rstrip() or "No output.")]

    def raw(heading, contents):
        return f"\n\n## {heading}\n\n```text\n{contents}\n```"

    output_location = (f"[workflow run]({run_url})" if run_url
                       else "the workflow run log")
    note = f"\n\n[truncated to fit the issue; full output in {output_location}]"
    known_lines = ["", "## Known accepted advisories", ""]
    known_lines.extend(f"- `{advisory}` (`{crate}`): {reason}."
                       for advisory, crate, reason in KNOWN_ADVISORIES)

    def report_head(error_text):
        return "\n".join(lines + ["", "## Network errors", "", error_text] + known_lines)

    error_text = "\n".join(f"- `{name}`: {message}" for name, message in errors) or "- None."
    # Reserve the fenced output headings and their worst-case truncation notices so
    # an unusually large HTTP error cannot consume the issue body's whole budget.
    error_budget = max(0, ISSUE_BODY_LIMIT - len(report_head("")) - 1
                       - sum(len(raw(heading, "")) for heading, _ in outputs)
                       - len(note) * len(outputs))
    if len(error_text) > error_budget:
        marker = "\n- _Additional network error details truncated._"
        if error_budget >= len(marker):
            error_text = error_text[:error_budget - len(marker)].rstrip() + marker
        else:
            error_text = error_text[:error_budget]
    head = report_head(error_text)

    report = head + "".join(raw(heading, contents) for heading, contents in outputs) + "\n"
    if len(report) <= ISSUE_BODY_LIMIT:
        return report
    # Keep every table; cut the raw tool output, which the run log holds in full.
    fixed_length = (len(head) + 1 + len(note) * len(outputs)
                    + sum(len(raw(heading, "")) for heading, _ in outputs))
    budget = max(0, ISSUE_BODY_LIMIT - fixed_length)
    sizes = [len(contents) for _, contents in outputs]
    if sizes[0] <= budget // 2:
        keep = [sizes[0], budget - sizes[0]]
    elif sizes[1] <= budget // 2:
        keep = [budget - sizes[1], sizes[1]]
    else:
        keep = [budget // 2, budget - budget // 2]
    report = head + "".join(
        raw(heading, contents[:size]) + (note if size < len(contents) else "")
        for (heading, contents), size in zip(outputs, keep)) + "\n"
    if len(report) > ISSUE_BODY_LIMIT:
        marker = "\n\n_[report truncated to fit the issue]_"
        report = report[:ISSUE_BODY_LIMIT - len(marker)] + marker
    return report


def latest_rust(timeout=REQUEST_TIMEOUT_SECONDS):
    request = Request("https://static.rust-lang.org/dist/channel-rust-stable.toml",
                      headers={"User-Agent": USER_AGENT})
    with urlopen(request, timeout=timeout) as response:
        return tomllib.load(response)["pkg"]["rust"]["version"].split()[0]


NETWORK_ERRORS = (HTTPError, URLError, TimeoutError, OSError, IncompleteRead,
                  KeyError, ValueError, json.JSONDecodeError)


def scan(root):
    pins = {}
    for _path, document in cargo_documents(root):
        for name, version in parse_pins(document).items():
            pins.setdefault(name, version)
    client, errors, dependencies, cache = CratesClient(), [], [], {}

    def query(name):
        if name not in cache:
            try:
                cache[name] = client.latest(name)
            except NETWORK_ERRORS as error:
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
        package = load_toml(manifest)["package"]
        current, name = package["version"], package["name"]
        if latest := query(name):
            vendors.append((name, current, latest, classify_version(current, latest)))
    pinned_rust = load_toml(root / "rust-toolchain.toml")["toolchain"]["channel"]
    try:
        stable_rust = latest_rust()
        rust = (pinned_rust, stable_rust, classify_version(pinned_rust, stable_rust))
    except NETWORK_ERRORS as error:
        errors.append(("rust stable channel", str(error)))
        rust = (pinned_rust, "unavailable", "unknown")
    return dependencies, lock_duplicates(load_toml(root / "Cargo.lock")), rust, vendors, errors


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    try:
        result = scan(ROOT)
        audit = (ROOT / "cargo-audit.txt").read_text(errors="replace")
        deny = (ROOT / "cargo-deny.txt").read_text(errors="replace")
        # The full tool output goes to the run log; the issue may hold a truncated copy.
        print(audit)
        print(deny)
        run_url = None
        if all(os.environ.get(name) for name in ("GITHUB_SERVER_URL", "GITHUB_REPOSITORY",
                                                 "GITHUB_RUN_ID")):
            run_url = (f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}"
                       f"/actions/runs/{os.environ['GITHUB_RUN_ID']}")
        args.out.write_text(render_report(*result, audit, deny, run_url))
    except (OSError, tomllib.TOMLDecodeError, KeyError, TypeError, ValueError) as error:
        print(f"dependency scan failed: {error}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
