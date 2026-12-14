#!/usr/bin/env python3
"""Verify the generated dispatch PostgreSQL mounts without compiling the test crate."""

import argparse
from collections import Counter
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
DISPATCH = ROOT / "crates/gameplay/dispatch"
OWNER = DISPATCH / "src/gameplay_transport/monk_save_postgres_tests.rs"
SHARD_ENV = "OTERYN_DISPATCH_PG_SHARD"
UNITS_ENV = "OTERYN_DISPATCH_PG_UNITS"
DEFAULT_FAMILY_SHARDS = 6
MOUNT = re.compile(r'^#\[path\s*=\s*"([^"]+)"\s*\]([^\n]*)$', re.M)
MOD = re.compile(r"^(?:pub(?:\(.+?\))? )?mod (\w+);$")
INCLUDE = re.compile(r'^include!\("([^"]+)"\);$')
PRIMARY = "#[cfg(oteryn_pg_shard_primary)]"
TEST = re.compile(r"#\[(?:\w+::)?test(?:\([^\]]*\))?\]\s*(?:#\[[^\]]*\]\s*)*"
                  r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)")
SINGLE_CASE = re.compile(r"^\s*(?:quest_case|native_case)!\(\s*(\w+)\s*,", re.M)
DAMAGE_CASES = re.compile(r"^\s*damage_cases!\((.*?)^\s*\);", re.M | re.S)
DAMAGE_PAIR = re.compile(r'\(\s*(\w+)\s*,\s*(\w+)\s*,\s*"(?:[^"\\]|\\.)*"\s*,?\s*\)')
TEST_PREFIX = ("gameplay_transport", "monk_save", "postgres_tests")
SUPPORT_PATH = re.compile(r"\b(\w+)\s*::")
USE_TREE = re.compile(r"\buse\s+([^;]+);")
IDENTIFIER = re.compile(r"\w+")



def scan(path, primary, prefix=()):
    """Yield named tests and their specific module/include paths."""
    source = path.read_text(encoding="utf-8")
    names = [match[1] for match in TEST.finditer(source)
             if primary or not source[:match.start()].rstrip().endswith(PRIMARY)]
    # These macro calls name the tests they generate. A damage tuple generates two cases.
    names.extend(SINGLE_CASE.findall(source))
    for invocation in DAMAGE_CASES.finditer(source):
        for ordinary, native in DAMAGE_PAIR.findall(invocation[1]):
            names.extend((ordinary, native))
    yield path, tuple((*prefix, name) for name in names)
    override = None
    primary_only = False
    for line in map(str.strip, source.splitlines()):
        if attribute := MOUNT.fullmatch(line):
            override = path.parent / attribute[1]
            line = attribute[2].strip()
        if line in (PRIMARY, "#[cfg(not(oteryn_pg_shard_secondary))]"):
            primary_only = True
        elif included := INCLUDE.fullmatch(line):
            if primary or not primary_only:
                yield from scan((path.parent / included[1]).resolve(), primary, prefix)
            primary_only = False
        elif module := MOD.fullmatch(line):
            if primary or not primary_only:
                name = module[1]
                child = override or default_child(path, name)
                yield from scan(child.resolve(), primary, (*prefix, name))
            override = None
            primary_only = False
        elif line and not line.startswith(("#[", "//")):
            primary_only = False
            override = None


def default_child(path, name):
    parent = path.parent
    candidates = (directory / filename
                  for directory in (parent / path.stem, parent)
                  for filename in (f"{name}.rs", f"{name}/mod.rs"))
    return next(candidate for candidate in candidates if candidate.is_file())


def inventory(mounts, primary):
    files, cases = set(), Counter()
    for path in mounts:
        for child, names in scan(path, primary, (path.stem,)):
            files.add(child)
            cases.update(names)
    return files, cases


def verify_partition(expected, shards, label):
    observed = sum(shards, Counter())
    duplicates = sorted(name for name, count in (observed | expected).items() if count > 1)
    missing = sorted(expected.keys() - observed.keys())
    extra = sorted(observed.keys() - expected.keys())
    if duplicates or missing or extra:
        raise ValueError(f"{label}: {duplicates=} {missing=} {extra=}")


def mounts(dir, filename):
    return tuple(Path(path) for path, _ in MOUNT.findall((dir / filename).read_text()))


def primary_support_closure(owner, support):
    """Independently discover the support paths referenced by the primary owner."""
    by_name = {path.stem: path for path in support}
    pending = [owner]
    visited = set()
    reached = set()
    while pending:
        for path, _ in scan(pending.pop().resolve(), True):
            if path in visited:
                continue
            visited.add(path)
            pending.extend(child for child in path.with_suffix("").rglob("*.rs") if child.is_file())
            source = path.read_text(encoding="utf-8")
            names = set(SUPPORT_PATH.findall(source))
            # A qualified path can end in a module imported under another name.
            for tree in USE_TREE.findall(source):
                names.update(IDENTIFIER.findall(tree))
            for name in sorted((names & by_name.keys()) - reached):
                pending.append(by_name[name])
                reached.add(name)
    return tuple(path for path in support if path.stem in reached)


def verify_support_mounts(shard, actual, full, primary_closure):
    if shard != 1 or primary_closure is None:
        if actual != full:
            raise ValueError(f"support mounts changed for shard {shard}")
    elif actual != primary_closure:
        missing = sorted(path.stem for path in set(primary_closure) - set(actual))
        extra = sorted(path.stem for path in set(actual) - set(primary_closure))
        raise ValueError(f"units shard support closure mismatch: {missing=} {extra=}")


def resolve_test_shard(exact_test, shards):
    """Resolve one fully qualified PostgreSQL test, never a substring filter."""
    matches = []
    for index, cases in enumerate(shards, 1):
        for name, multiplicity in cases.items():
            # The static owner is included into postgres_tests itself; generated
            # mounts add their own module below that same Rust namespace.
            relative = name[1:] if name[0] == OWNER.stem else name
            if "::".join((*TEST_PREFIX, *relative)) == exact_test:
                matches.extend([index] * multiplicity)
    if not matches:
        raise ValueError(f"missing exact PostgreSQL test: {exact_test}")
    if len(matches) != 1:
        raise ValueError(f"ambiguous exact PostgreSQL test: {exact_test}: shards {matches}")
    return f"{matches[0]}/{len(shards)}"


def check(count, *, exact_test=None, units_separate=False):
    if units_separate and count < 2:
        raise ValueError("separate units require at least two shards")
    family_shards = count - 1 if units_separate else count
    diagnostics = sys.stderr if exact_test is not None else sys.stdout
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp)
        build = output / "build-script"
        subprocess.run([os.environ.get("RUSTC", "rustc"), "--edition=2024",
                        "build.rs", "-o", str(build)], cwd=DISPATCH, check=True)
        env = dict(os.environ, CARGO_MANIFEST_DIR=str(DISPATCH), OUT_DIR=str(output))
        env.pop(SHARD_ENV, None)
        env.pop(UNITS_ENV, None)

        def generate(shard=None):
            if shard is not None:
                env[SHARD_ENV] = f"{shard}/{count}"
                if units_separate:
                    env[UNITS_ENV] = "separate"
            result = subprocess.check_output([build], cwd=DISPATCH, env=env, text=True)
            primary = "cargo:rustc-cfg=oteryn_pg_shard_primary" in result.splitlines()
            secondary = "cargo:rustc-cfg=oteryn_pg_shard_secondary" in result.splitlines()
            if primary != (shard in (None, 1)) or secondary == primary:
                raise ValueError(f"incorrect primary cfg for shard {shard}")
            return primary, mounts(output, "postgres_tests_mounts.rs"), mounts(
                output, "postgres_test_support_mounts.rs"
            )

        primary, all_mounts, support = generate()
        support_files, support_tests = inventory(support, primary)
        if support_tests:
            raise ValueError(f"support contains tests: {sorted(support_tests)}")
        _, all_tests = inventory((*all_mounts, OWNER), primary)
        primary_closure = primary_support_closure(OWNER, support) if units_separate else None
        mount_sets, case_sets = [], []
        for shard in range(1, count + 1):
            primary, test_mounts, shared_mounts = generate(shard)
            verify_support_mounts(shard, shared_mounts, support, primary_closure)
            if units_separate and shard == 1 and test_mounts:
                raise ValueError("unit shard contains generated PostgreSQL family mounts")
            files, tests = inventory((*test_mounts, OWNER), primary)
            mount_sets.append(Counter(test_mounts))
            case_sets.append(tests)
            test_bytes = sum(path.stat().st_size for path in files - support_files)
            shard_support_files = (
                inventory(shared_mounts, primary)[0] if shared_mounts != support else support_files
            )
            support_bytes = sum(path.stat().st_size for path in shard_support_files)
            support_count = (
                f" (kept {len(shared_mounts)} of {len(support)} support modules)"
                if units_separate and shard == 1 else ""
            )
            print(f"{shard}/{count}: {test_bytes:,} test bytes ({test_bytes / 1e6:.3f} MB), "
                  f"{support_bytes:,} shared bytes, {sum(tests.values()):,} named tests{support_count}",
                  file=diagnostics)
            if family_shards == DEFAULT_FAMILY_SHARDS and test_bytes > 5_500_000:
                raise ValueError(f"shard {shard} exceeds the 5.5 MB test source budget")
        verify_partition(Counter(all_mounts), mount_sets, "mounts")
        verify_partition(all_tests, case_sets, "tests")
        print(f"Union matches all {sum(all_tests.values()):,} named tests, zero duplicates",
              file=diagnostics)
        if exact_test is not None:
            return resolve_test_shard(exact_test, case_sets)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("count", type=int)
    parser.add_argument("--units-separate", action="store_true", help="reserve shard 1 for units and the static owner")
    parser.add_argument("--test", help="resolve this fully qualified PostgreSQL test; print only k/n")
    args = parser.parse_args()
    if args.count < 1:
        parser.error("count must be positive")
    try:
        selected = check(args.count, exact_test=args.test, units_separate=args.units_separate)
    except ValueError as error:
        parser.error(str(error))
    if selected is not None:
        print(selected)


if __name__ == "__main__":
    main()
