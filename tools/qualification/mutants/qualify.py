"""Run independent cargo-mutants shards and check the per-crate ratchet."""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
CRATES = (
    "combat-rules",
    "encounter-rules",
    "social-rules",
    "spell-rules",
    "spell",
    "combat",
    "economy",
    "encounters",
    "progression",
    "housing",
    "content",
    "quests",
)
OUTCOMES = {
    "CaughtMutant": "caught",
    "MissedMutant": "missed",
    "Timeout": "timeout",
    "Unviable": "unviable",
}


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def shard(executable, crate, index, args, output):
    package = f"oteryn-gameplay-{crate}"
    directory = output / crate / str(index)
    directory.mkdir(parents=True)
    env = os.environ.copy()
    if args.shards > 1:
        # An inherited common Cargo target would serialize the shards.
        env.pop("CARGO_TARGET_DIR", None)
    command = [
        "timeout",
        "--signal=INT",
        "--kill-after=30s",
        str(args.crate_timeout),
        executable,
        "mutants",
        "--no-config",
        "--copy-target=false",
        "--package",
        package,
        "--test-package",
        package,
        "--cargo-arg=--locked",
        "--jobs=1",
        "--jobserver=false",
        "--build-timeout=600",
        "--sharding=round-robin",
        f"--shard={index}/{args.shards}",
        "--annotations=none",
        "--colors=never",
        "--output",
        str(directory),
    ]
    with (directory / "run.log").open("w", encoding="utf-8") as log:
        status = subprocess.run(
            command, env=env, stdout=log, stderr=log, check=False
        ).returncode
    return status, directory


def summarize(crate, shards, version, exclusions):
    files = {}
    totals = dict.fromkeys(OUTCOMES.values(), 0)
    observed = set()
    excluded = set()
    errors = []
    for status, directory in shards:
        if status not in (0, 2, 3):
            errors.append(f"{directory}: cargo-mutants exited {status}; see run.log")
        try:
            root = directory / "mutants.out"
            expected = {entry["name"] for entry in read_json(root / "mutants.json")}
            # cargo-mutants writes only the inventory when this shard is empty.
            if not expected and status == 0:
                continue
            report = read_json(root / "outcomes.json")
            if report["cargo_mutants_version"] != version:
                raise ValueError("unexpected cargo-mutants version")
            completed = set()
            baseline_passed = False
            for outcome in report["outcomes"]:
                scenario = outcome["scenario"]
                if scenario == "Baseline":
                    baseline_passed = outcome["summary"] == "Success"
                    continue
                mutant = scenario["Mutant"]
                name = mutant["name"]
                if name in observed or mutant["package"] != f"oteryn-gameplay-{crate}":
                    raise ValueError(f"duplicate or unexpected mutant: {name}")
                observed.add(name)
                completed.add(name)
                result = OUTCOMES[outcome["summary"]]
                counts = files.setdefault(mutant["file"], dict.fromkeys(totals, 0))
                counts[result] += 1
                totals[result] += 1
                if result == "missed" and name in exclusions:
                    excluded.add(name)
            if (
                not report["end_time"]
                or expected != completed
                or (expected and not baseline_passed)
            ):
                raise ValueError("incomplete shard or failed unmutated test run")
        except (OSError, ValueError, KeyError) as error:
            errors.append(f"{directory}: {error}")

    stale = exclusions.keys() - excluded
    if stale and not errors:
        errors.extend(
            f"{crate}: remove stale exclusion: {name}" for name in sorted(stale)
        )
    if not observed or totals["unviable"] == len(observed):
        errors.append(f"{crate}: no viable mutants measured")
    return {
        "totals": totals,
        "files": files,
        "excluded": sorted(excluded),
        "ratchet_missed": totals["missed"] - len(excluded),
        "errors": errors,
    }


def positive_int(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("expected a positive integer")
    return number


def main(executable, version, argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="check measured crates against baseline.json",
    )
    parser.add_argument(
        "--shards", type=positive_int, default=1, help="parallel shards per crate"
    )
    parser.add_argument(
        "--crate-timeout", type=positive_int, default=14400, metavar="SECONDS"
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=Path(tempfile.gettempdir()),
        help="parent for a new run directory",
    )
    parser.add_argument(
        "crates",
        nargs="*",
        metavar="CRATE",
        help=f"package suffixes: {', '.join(CRATES)}",
    )
    args = parser.parse_args(argv)

    baseline = read_json(HERE / "baseline.json")
    exclusions = read_json(HERE / "exclusions.json")
    crates = args.crates or (list(baseline) if args.check else CRATES)
    if not crates or set(crates) - set(CRATES) or len(set(crates)) != len(crates):
        parser.error("select distinct gameplay crates from --help")
    if args.check and any(
        type(baseline.get(crate)) is not int or baseline[crate] < 0 for crate in crates
    ):
        parser.error(
            "every checked crate must have a measured nonnegative missed baseline"
        )

    for crate, entries in exclusions.items():
        if crate not in CRATES or any(
            not reason.strip() or len(reason.splitlines()) != 1
            for reason in entries.values()
        ):
            parser.error(
                "each exclusion needs a gameplay crate, full mutant name, and one-line reason"
            )

    args.output.mkdir(parents=True, exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="oteryn-mutants-", dir=args.output)).resolve()
    print(f"Run directory: {output}", flush=True)
    report = {"cargo_mutants_version": version, "crates": {}}
    failed = False
    with ThreadPoolExecutor(max_workers=args.shards) as workers:
        for crate in crates:
            futures = [
                workers.submit(shard, executable, crate, index, args, output)
                for index in range(args.shards)
            ]
            result = summarize(
                crate,
                [future.result() for future in futures],
                version,
                exclusions.get(crate, {}),
            )
            report["crates"][crate] = result
            if args.check and result["ratchet_missed"] > baseline[crate]:
                result["errors"].append(
                    f"{crate}: missed {result['ratchet_missed']} exceeds baseline {baseline[crate]}"
                )
            if args.check and result["totals"]["timeout"]:
                result["errors"].append(
                    f"{crate}: timed-out mutants prevent a conclusive check"
                )
            failed |= bool(result["errors"])
            print(f"{crate}: {result['totals']}", flush=True)
            for error in result["errors"]:
                print(error, flush=True)
            (output / "summary.json").write_text(
                json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
            )
    return int(failed)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1], sys.argv[2], sys.argv[3:]))
