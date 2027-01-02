#!/usr/bin/env python3
"""Input key and success marker for the pull-request merge-gate job-result cache.

A cached job is skipped only when an earlier run of the same job on the same pull
request already succeeded on identical inputs. The key is a SHA-256 over the job
identity, the git blob ids of every file the job can read (`git ls-files -s`, the
same squash-stable pattern as the World bundle `inputs_digest`) and a few literal
facts. When in doubt a mode includes more files, never fewer: a false hit would
skip a test, a false miss only costs a re-run.

Modes
  rust-fast       changed-crate closure (workspace path dependencies of every
                  selected crate, all kinds) plus Cargo/toolchain inputs. A crate
                  whose closure sources can read outside their own directory
                  (include_str!, CARGO_MANIFEST_DIR, `../`, processes, ...) is
                  not hermetic: the whole tree minus provably unread prefixes
                  is keyed instead.
  rust-workspace  every Rust source, manifest, lock, toolchain/config and
                  Cargo-adjacent file (Rust policy, supply chain).
  tree            every tracked file (governance and policy validators).

Ledger (rust_fast legs)
  `plan` keys every selected crate on its own closure (`--per-package`, test
  shards) or all of them on one shared key (Clippy). `select` drops the crates
  whose key is in the restored ledger, `junit-passed` lists only crates with an
  observed passing nextest suite and no failed or incomplete suite, and `record`
  adds only those keys. A fix to one
  failing crate then re-runs that crate and its dependents, not the whole leg.

Failures are never cached and any error here yields an empty key, which means
"no caching, run everything". Only the standard library is used.
"""
from __future__ import annotations

import argparse
import functools
import hashlib
import json
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path, PurePosixPath

KEY_VERSION = "jobresult-v1"
DOMAIN = "oteryn:merge-gate/job-result/v1"
MARKER_NAME = "marker.json"
LEDGER_NAME = "ledger.json"
# Oldest entries are dropped first; a dropped entry only costs a re-run.
LEDGER_LIMIT = 2000

# Always part of every key, in every mode.
COMMON_FILES = (
    ".github/workflows/merge-gate.yml",
    ".github/workflows/rust-fast-archive.yml",
    "tools/repository/run_rust_fast_archive.py",
    "tools/repository/collect_rust_fast_results.py",
    "tools/ci/shared_dispatch_archive.py",
    "tools/qualification/native_entry_room/prebuilt.py",
    "tools/repository/classify_pr_test_lanes.py",
    "tools/repository/job_result_key.py",
)
# Cargo and toolchain inputs, matched on the base name anywhere in the tree.
CARGO_BASENAMES = frozenset({
    "Cargo.toml", "Cargo.lock", "rust-toolchain", "rust-toolchain.toml",
    "rustfmt.toml", ".rustfmt.toml", "clippy.toml", ".clippy.toml", "deny.toml",
    "workspace-boundaries.toml", ".cargo-checksum.json", "build.rs",
})
CARGO_DIR_SEGMENT = ".cargo"
WORKSPACE_PREFIXES = ("vendor/", "docs/migration/")
WORKSPACE_SUFFIXES = (".rs", ".toml")

# Directories that no Rust source reads (guarded by test_job_result_key.py). They
# only relax the whole-tree fallback of non-hermetic crates.
UNREAD_PREFIXES = (
    ".claude/", ".agents/", "docs/superpowers/", "docs/agents/programs/",
    "docs/agents/prompts/", "docs/agents/tasks/",
)

# Anything that lets Rust code, a build script or a test look outside the files of
# its own crate directory.
ESCAPE = re.compile(
    r"CARGO_MANIFEST_DIR|OUT_DIR|include_str!|include_bytes!|\binclude!|#\s*\[\s*path\b"
    r"|current_dir|env::var|option_env!|\benv!\s*\(|Command::new|std::process|read_dir"
    r"|walkdir|WalkDir|canonicalize|\.parent\(\)|ancestors\(\)|\bglob\s*\(|git2"
    r'|"[^"\n]*\.\.[/"]'
)


class KeyError_(Exception):
    """The inputs cannot be enumerated completely; the caller must not cache."""


def git(root: Path, *args: str) -> bytes:
    try:
        return subprocess.check_output(["git", "-C", str(root), *args], stderr=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError) as error:
        raise KeyError_(f"git {' '.join(args)} failed") from error


def tracked(root: Path) -> dict[str, tuple[str, str, str]]:
    """Tracked path -> (mode, blob, stage), from the index."""
    listing = git(root, "ls-files", "-s", "-z").decode("utf-8", "surrogateescape")
    files: dict[str, tuple[str, str, str]] = {}
    for row in listing.split("\0"):
        if not row:
            continue
        meta, _, path = row.partition("\t")
        parts = meta.split(" ")
        if len(parts) != 3 or not path:
            raise KeyError_("malformed git ls-files row")
        files[path] = (parts[0], parts[1], parts[2])
    if not files:
        raise KeyError_("no tracked files")
    return files


def is_cargo_input(path: str) -> bool:
    pure = PurePosixPath(path)
    return pure.name in CARGO_BASENAMES or CARGO_DIR_SEGMENT in pure.parts[:-1] or pure.name == ".cargo"


def is_workspace_input(path: str) -> bool:
    return (
        is_cargo_input(path)
        or path.startswith(WORKSPACE_PREFIXES)
        or path.endswith(WORKSPACE_SUFFIXES)
        or path.endswith(".lock")
    )


def under(path: str, directory: str) -> bool:
    return directory in ("", ".") or path == directory or path.startswith(directory.rstrip("/") + "/")


def read_packages(tsv: Path) -> list[tuple[str, str]]:
    rows = []
    for line in tsv.read_text(encoding="utf-8").splitlines():
        if line:
            name, _, flags = line.partition("\t")
            rows.append((name, flags))
    if not rows:
        raise KeyError_("empty selected package list")
    return rows


def closure_directories(root: Path, metadata: dict, selected: list[str]) -> tuple[set[str], bool]:
    """Directories of the selected crates and every path dependency (all kinds).

    The flag is true when a path dependency is not a workspace member, whose own
    dependencies are then unknown (the caller falls back to the whole tree).
    """
    workspace_root = Path(metadata["workspace_root"]).resolve(strict=True)
    if workspace_root != root.resolve(strict=True):
        raise KeyError_("metadata workspace root differs from the checkout")
    members = set(metadata["workspace_members"])
    by_name: dict[str, dict] = {}
    by_dir: dict[str, dict] = {}
    for package in metadata["packages"]:
        if package["id"] not in members:
            continue
        directory = Path(package["manifest_path"]).resolve(strict=True).parent.relative_to(root.resolve(strict=True)).as_posix()
        by_name[package["name"]] = package
        by_dir[directory] = package
    directories: set[str] = set()
    external = False
    pending = list(selected)
    seen: set[str] = set()
    while pending:
        name = pending.pop()
        if name in seen:
            continue
        seen.add(name)
        package = by_name.get(name)
        if package is None:
            raise KeyError_(f"selected package {name} is not a workspace member")
        directory = Path(package["manifest_path"]).resolve(strict=True).parent.relative_to(root.resolve(strict=True)).as_posix()
        directories.add("" if directory == "." else directory)
        for dependency in package.get("dependencies", []):
            path = dependency.get("path")
            if not path:
                continue
            try:
                relative = Path(path).resolve(strict=True).relative_to(root.resolve(strict=True)).as_posix()
            except (OSError, ValueError) as error:
                raise KeyError_("path dependency outside the checkout") from error
            relative = "" if relative == "." else relative
            owner = by_dir.get(relative)
            if owner is None:
                directories.add(relative)
                external = True
            else:
                pending.append(owner["name"])
    return directories, external


@functools.lru_cache(maxsize=None)
def file_escapes(root: Path, path: str) -> bool:
    try:
        text = (root / path).read_text(encoding="utf-8", errors="replace")
    except OSError as error:
        raise KeyError_(f"cannot read {path}") from error
    return ESCAPE.search(text) is not None


def escapes_crate(root: Path, files: dict[str, tuple[str, str, str]], directories: set[str]) -> bool:
    return any(
        path.endswith(".rs") and any(under(path, directory) for directory in directories) and file_escapes(root, path)
        for path in files
    )


def select_paths(mode: str, root: Path, files: dict[str, tuple[str, str, str]], metadata: Path | None, rows: list[tuple[str, str]] | None) -> tuple[set[str], list[str]]:
    """Return (keyed tracked paths, human notes)."""
    selected = {path for path in files if path in COMMON_FILES or is_cargo_input(path)}
    notes: list[str] = []
    if mode == "tree":
        return set(files), ["whole tree"]
    if mode == "rust-workspace":
        selected |= {path for path in files if is_workspace_input(path)}
        return selected, ["rust workspace inputs"]
    if mode != "rust-fast":
        raise KeyError_(f"unknown mode {mode}")
    if metadata is None or rows is None:
        raise KeyError_("rust-fast needs --metadata and --packages")
    directories, external = closure_directories(root, json.loads(metadata.read_text(encoding="utf-8")), [name for name, _ in rows])
    notes.append(f"closure directories={len(directories)}")
    if external or escapes_crate(root, files, directories):
        notes.append("non-hermetic closure: whole tree minus unread prefixes")
        selected |= {path for path in files if not path.startswith(UNREAD_PREFIXES)}
    else:
        selected |= {path for path in files if any(under(path, directory) for directory in directories)}
    return selected, notes


def compute_key(job: str, mode: str, root: Path, extras: list[str], metadata: Path | None = None, packages: Path | None = None) -> tuple[str, list[str]]:
    return compute_rows_key(job, mode, root, extras, metadata, read_packages(packages) if packages is not None else None)


def compute_rows_key(job: str, mode: str, root: Path, extras: list[str], metadata: Path | None, rows: list[tuple[str, str]] | None, files: dict[str, tuple[str, str, str]] | None = None) -> tuple[str, list[str]]:
    if rows is not None and not rows:
        raise KeyError_("empty selected package list")
    label = re.sub(r"[^A-Za-z0-9._-]+", "-", job).strip("-")
    if not label:
        raise KeyError_("empty job label")
    files = tracked(root) if files is None else files
    for path in COMMON_FILES:
        if path not in files:
            raise KeyError_(f"{path} is not tracked")
    keyed, notes = select_paths(mode, root, files, metadata, rows)
    digest = hashlib.sha256()
    digest.update(DOMAIN.encode() + b"\n")
    digest.update(f"job {label}\nmode {mode}\n".encode())
    for extra in sorted(extras):
        digest.update(f"extra {extra}\n".encode())
    if rows is not None:
        digest.update(b"packages\n" + "".join(f"{name}\t{flags}\n" for name, flags in rows).encode() + b"\n")
    for path in sorted(keyed):
        mode_bits, blob, stage = files[path]
        digest.update(f"{mode_bits} {blob} {stage} {path}\n".encode("utf-8", "surrogateescape"))
    notes.append(f"keyed files={len(keyed)}/{len(files)}")
    return f"{KEY_VERSION}-{label}-{digest.hexdigest()}", notes


def write_output(name: str, value: str) -> None:
    target = os.environ.get("GITHUB_OUTPUT")
    if target:
        with open(target, "a", encoding="utf-8") as handle:
            handle.write(f"{name}={value}\n")


def command_key(args: argparse.Namespace) -> int:
    try:
        key, notes = compute_key(
            args.job, args.mode, Path(args.root), args.extra,
            Path(args.metadata) if args.metadata else None,
            Path(args.packages) if args.packages else None,
        )
    except (KeyError_, OSError, ValueError, KeyError) as error:
        print(f"::warning title=job-result cache disabled::{type(error).__name__}: {error}")
        write_output("key", "")
        return 0
    print(f"job-result key {key} ({'; '.join(notes)})")
    write_output("key", key)
    return 0


def command_marker(args: argparse.Namespace) -> int:
    directory = Path(args.dir)
    directory.mkdir(parents=True, exist_ok=True)
    server = os.environ.get("GITHUB_SERVER_URL", "")
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    run_id = os.environ.get("GITHUB_RUN_ID", "")
    marker = {
        "version": 1,
        "key": args.key,
        "run_id": run_id,
        "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", ""),
        "run_url": f"{server}/{repository}/actions/runs/{run_id}",
        "sha": os.environ.get("GITHUB_SHA", ""),
    }
    (directory / MARKER_NAME).write_text(json.dumps(marker, sort_keys=True) + "\n", encoding="utf-8")
    return 0


def command_verify(args: argparse.Namespace) -> int:
    hit = False
    if args.key:
        try:
            marker = json.loads((Path(args.dir) / MARKER_NAME).read_text(encoding="utf-8"))
            hit = marker.get("version") == 1 and marker.get("key") == args.key
        except (OSError, ValueError, AttributeError):
            hit = False
        if hit:
            print(f"::notice title=job-result cache hit::{args.key} succeeded earlier in {marker.get('run_url')} (sha {marker.get('sha')}); steps skipped")
        else:
            print("job-result cache miss: running the job")
    else:
        print("job-result cache disabled for this run: running the job")
    write_output("hit", "true" if hit else "false")
    return 0


def read_ledger(directory: Path) -> dict[str, dict]:
    try:
        ledger = json.loads((directory / LEDGER_NAME).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    entries = ledger.get("entries") if isinstance(ledger, dict) and ledger.get("version") == 1 else None
    return {key: value for key, value in entries.items() if isinstance(value, dict)} if isinstance(entries, dict) else {}


def command_plan(args: argparse.Namespace) -> int:
    """One key per selected package (--per-package) or one key shared by all of them."""
    units: dict[str, str] = {}
    try:
        root, metadata = Path(args.root), Path(args.metadata)
        rows = read_packages(Path(args.packages))
        if args.per_package:
            files = tracked(root)
            for name, flags in rows:
                try:
                    units[name] = compute_rows_key(f"{args.job}-{name}", "rust-fast", root, args.extra, metadata, [(name, flags)], files)[0]
                except (KeyError_, OSError, ValueError, KeyError) as error:
                    print(f"::warning title=job-result cache disabled for {name}::{type(error).__name__}: {error}")
                    units[name] = ""
        else:
            key = compute_rows_key(args.job, "rust-fast", root, args.extra, metadata, rows)[0]
            units = {name: key for name, _ in rows}
    except (KeyError_, OSError, ValueError, KeyError) as error:
        print(f"::warning title=job-result cache disabled::{type(error).__name__}: {error}")
        units = {}
    Path(args.out).write_text(json.dumps({"version": 1, "units": units}, sort_keys=True) + "\n", encoding="utf-8")
    keyed = sum(1 for key in units.values() if key)
    print(f"job-result plan {args.job}: {keyed}/{len(units)} units keyed")
    write_output("keyed", "true" if keyed else "false")
    return 0


def read_plan(path: Path) -> dict[str, str]:
    try:
        plan = json.loads(path.read_text(encoding="utf-8"))
        units = plan["units"] if plan.get("version") == 1 else {}
    except (OSError, ValueError, AttributeError, KeyError, TypeError):
        return {}
    return {name: key for name, key in units.items() if isinstance(key, str)} if isinstance(units, dict) else {}


def command_select(args: argparse.Namespace) -> int:
    """Write the selected packages whose unit key is not in the restored ledger."""
    units = read_plan(Path(args.plan))
    entries = read_ledger(Path(args.dir))
    remaining = []
    for name, flags in read_packages(Path(args.packages)):
        key = units.get(name, "")
        if key and key in entries:
            print(f"::notice title=job-result cache hit::{name} passed earlier in {entries[key].get('run_url')} (sha {entries[key].get('sha')}); skipped")
        else:
            remaining.append(f"{name}\t{flags}\n")
    Path(args.out).write_text("".join(remaining), encoding="utf-8")
    print(f"job-result ledger: {len(remaining)} package(s) to run")
    write_output("hit", "false" if remaining else "true")
    return 0


def command_record(args: argparse.Namespace) -> int:
    """Add the unit keys of the passed packages to the ledger; never a failed one."""
    units = read_plan(Path(args.plan))
    if args.passed:
        try:
            passed = [line.strip() for line in Path(args.passed).read_text(encoding="utf-8").splitlines() if line.strip()]
        except OSError:
            passed = []
    else:
        passed = [name for name, _ in read_packages(Path(args.packages))]
    directory = Path(args.dir)
    directory.mkdir(parents=True, exist_ok=True)
    entries = read_ledger(directory)
    server = os.environ.get("GITHUB_SERVER_URL", "")
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    run_id = os.environ.get("GITHUB_RUN_ID", "")
    recorded = 0
    for name in passed:
        key = units.get(name, "")
        if not key:
            continue
        entries.pop(key, None)
        entries[key] = {"unit": name, "run_url": f"{server}/{repository}/actions/runs/{run_id}", "sha": os.environ.get("GITHUB_SHA", "")}
        recorded += 1
    entries = dict(list(entries.items())[-LEDGER_LIMIT:])
    (directory / LEDGER_NAME).write_text(json.dumps({"version": 1, "entries": entries}) + "\n", encoding="utf-8")
    print(f"job-result ledger: recorded {recorded} unit(s), {len(entries)} total")
    return 0


def command_junit_passed(args: argparse.Namespace) -> int:
    """Observed passing packages, aggregating binary ids `pkg` and `pkg::kind/name`."""
    observed: set[str] = set()
    failed: set[str] = set()
    incomplete: set[str] = set()
    try:
        tree = ET.parse(args.junit)
    except (OSError, ET.ParseError) as error:
        print(f"::warning title=job-result cache::unreadable JUnit report: {error}")
        Path(args.out).write_text("", encoding="utf-8")
        return 0
    for suite in tree.iter("testsuite"):
        package = suite.get("name", "").split("::", 1)[0]
        # The scenario package holds the tests of the dispatch package.
        packages = {package, "oteryn-gameplay-dispatch"} if package == "oteryn-gameplay-dispatch-scenarios" else {package}
        cases = list(suite.iter("testcase"))
        bad = any(int(suite.get(field, "0") or 0) for field in ("failures", "errors"))
        bad = bad or any(case.find(tag) is not None for case in cases for tag in ("failure", "error", "flakyFailure", "rerunFailure"))
        if bad or not package:
            failed |= packages
        declared_tests = suite.get("tests")
        if declared_tests is not None and int(declared_tests) != len(cases):
            incomplete |= packages
        elif any(case.find("skipped") is None for case in cases) or (
            declared_tests is not None and int(declared_tests) == 0
            and not int(suite.get("skipped", "0") or 0)
        ):
            # An explicit zero-test suite is an observed empty shard. An absent
            # suite, an empty container or only skipped cases proves no pass.
            observed |= packages
    if "" in failed:
        Path(args.out).write_text("", encoding="utf-8")
        return 0
    passed = [name for name, _ in read_packages(Path(args.packages))
              if name in observed and name not in failed and name not in incomplete]
    Path(args.out).write_text("".join(f"{name}\n" for name in passed), encoding="utf-8")
    print(f"JUnit: {len(passed)} package(s) passed, failed: {', '.join(sorted(failed)) or 'none'}, incomplete: {', '.join(sorted(incomplete)) or 'none'}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    key = sub.add_parser("key")
    key.add_argument("--job", required=True)
    key.add_argument("--mode", required=True, choices=("rust-fast", "rust-workspace", "tree"))
    key.add_argument("--root", default=".")
    key.add_argument("--metadata")
    key.add_argument("--packages")
    key.add_argument("--extra", action="append", default=[])
    key.set_defaults(handler=command_key)
    marker = sub.add_parser("marker")
    marker.add_argument("--key", required=True)
    marker.add_argument("--dir", required=True)
    marker.set_defaults(handler=command_marker)
    verify = sub.add_parser("verify")
    verify.add_argument("--key", default="")
    verify.add_argument("--dir", required=True)
    verify.set_defaults(handler=command_verify)
    plan = sub.add_parser("plan")
    plan.add_argument("--job", required=True)
    plan.add_argument("--root", default=".")
    plan.add_argument("--metadata", required=True)
    plan.add_argument("--packages", required=True)
    plan.add_argument("--extra", action="append", default=[])
    plan.add_argument("--per-package", action="store_true")
    plan.add_argument("--out", required=True)
    plan.set_defaults(handler=command_plan)
    select = sub.add_parser("select")
    select.add_argument("--plan", required=True)
    select.add_argument("--packages", required=True)
    select.add_argument("--dir", required=True)
    select.add_argument("--out", required=True)
    select.set_defaults(handler=command_select)
    record = sub.add_parser("record")
    record.add_argument("--plan", required=True)
    record.add_argument("--dir", required=True)
    group = record.add_mutually_exclusive_group(required=True)
    group.add_argument("--passed", help="file with one passed package name per line")
    group.add_argument("--packages", help="TSV whose every package passed")
    record.set_defaults(handler=command_record)
    junit = sub.add_parser("junit-passed")
    junit.add_argument("--junit", required=True)
    junit.add_argument("--packages", required=True)
    junit.add_argument("--out", required=True)
    junit.set_defaults(handler=command_junit_passed)
    args = parser.parse_args(argv)
    return args.handler(args)


if __name__ == "__main__":
    sys.exit(main())
