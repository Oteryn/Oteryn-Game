#!/usr/bin/env python3
"""Shard the gameplay mutation ratchet across CI jobs and compare the result.

The nightly workflow (.github/workflows/mutation-nightly.yml) calls this in
three steps. `plan` prints the job matrix for the crates in
tools/qualification/mutants/baseline.json. `shard` runs one cargo-mutants
shard through qualify.shard and records its exit status. `compare` merges the
downloaded shards per crate with qualify.summarize and applies the same checks
as `run.sh --check`: a failed or missing shard, a timeout, a stale exclusion,
or more non-excluded misses than the baseline fails the run. Every missed
mutant outside exclusions.json is listed; for a crate whose baseline is 0 each
of them was caught when the baseline was recorded.
"""

import argparse
import importlib.util
import json
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MUTANTS = ROOT / "tools/qualification/mutants"
SHARDS = 4
CRATE_TIMEOUT = 12600  # seconds; inside the 240-minute job timeout
STATUS = "exit-status"


def load_qualify():
    spec = importlib.util.spec_from_file_location("qualify", MUTANTS / "qualify.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def plan(_args):
    crates = sorted(read_json(MUTANTS / "baseline.json"))
    include = [{"crate": c, "shard": i} for c in crates for i in range(SHARDS)]
    print(json.dumps({"include": include}, separators=(",", ":")))
    return 0


def shard(args):
    qualify = load_qualify()
    if args.crate not in read_json(MUTANTS / "baseline.json"):
        sys.exit(f"{args.crate} is not in baseline.json")
    options = argparse.Namespace(shards=SHARDS, crate_timeout=CRATE_TIMEOUT)
    status, directory = qualify.shard(
        args.executable, args.crate, args.index, options, args.output.resolve()
    )
    (directory / STATUS).write_text(f"{status}\n", encoding="utf-8")
    print(f"{args.crate} shard {args.index}/{SHARDS}: cargo-mutants exited {status}")
    return 0


def missed_names(directories):
    names = []
    for directory in directories:
        try:
            report = read_json(directory / "mutants.out/outcomes.json")
        except (OSError, ValueError):
            continue
        for outcome in report.get("outcomes", []):
            if outcome.get("summary") == "MissedMutant":
                names.append(outcome["scenario"]["Mutant"]["name"])
    return sorted(names)


def compare(args):
    qualify = load_qualify()
    baseline = read_json(MUTANTS / "baseline.json")
    exclusions = read_json(MUTANTS / "exclusions.json")
    report = {"cargo_mutants_version": args.version, "shards": SHARDS, "crates": {}}
    lines = ["## Gameplay mutation nightly", ""]
    lines.append("| crate | caught | missed | excluded | ratchet missed | baseline | timeout | unviable |")
    lines.append("|---|---|---|---|---|---|---|---|")
    failed = False
    for crate in sorted(baseline):
        errors = []
        shards = []
        for index in range(SHARDS):
            directory = args.input / crate / str(index)
            try:
                status = int((directory / STATUS).read_text(encoding="utf-8"))
            except (OSError, ValueError):
                errors.append(f"{crate}: shard {index} produced no result")
                continue
            shards.append((status, directory))
        crate_exclusions = exclusions.get(crate, {})
        result = qualify.summarize(crate, shards, args.version, crate_exclusions)
        result["errors"] = errors + result["errors"]
        if result["ratchet_missed"] > baseline[crate]:
            result["errors"].append(
                f"{crate}: missed {result['ratchet_missed']} exceeds baseline {baseline[crate]}"
            )
        if result["totals"]["timeout"]:
            result["errors"].append(f"{crate}: timed-out mutants prevent a conclusive check")
        surviving = [
            name
            for name in missed_names(directory for _, directory in shards)
            if name not in crate_exclusions
        ]
        result["surviving"] = surviving
        if surviving and baseline[crate] == 0:
            result["errors"].extend(
                f"{crate}: previously caught mutant now survives: {name}" for name in surviving
            )
        report["crates"][crate] = result
        failed |= bool(result["errors"])
        totals = result["totals"]
        lines.append(
            f"| {crate} | {totals['caught']} | {totals['missed']} | {len(result['excluded'])} "
            f"| {result['ratchet_missed']} | {baseline[crate]} | {totals['timeout']} | {totals['unviable']} |"
        )
    errors = [error for result in report["crates"].values() for error in result["errors"]]
    lines.append("")
    lines.append("Result: " + ("FAIL" if failed else "PASS"))
    lines.extend(f"- {error}" for error in errors)
    for crate, result in report["crates"].items():
        lines.extend(f"- {crate} surviving: `{name}`" for name in result["surviving"])
    args.summary.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    text = "\n".join(lines) + "\n"
    print(text)
    step_summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if step_summary:
        with open(step_summary, "a", encoding="utf-8") as handle:
            handle.write(text)
    return int(failed)


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("plan").set_defaults(run=plan)
    run = commands.add_parser("shard")
    run.add_argument("--executable", required=True)
    run.add_argument("--crate", required=True)
    run.add_argument("--index", type=int, required=True, choices=range(SHARDS))
    run.add_argument("--output", type=Path, required=True)
    run.set_defaults(run=shard)
    check = commands.add_parser("compare")
    check.add_argument("--version", required=True)
    check.add_argument("--input", type=Path, required=True)
    check.add_argument("--summary", type=Path, required=True)
    check.set_defaults(run=compare)
    args = parser.parse_args(argv)
    return args.run(args)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
