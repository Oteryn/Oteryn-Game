"""Compare two diagnostics ZIPs or directories captured during the same gameplay.

Exit 1 when FPS or 1% low falls beyond tolerance, 2 for invalid comparisons.
CPU/GPU load and allocation figures are informational, not pass/fail criteria.
"""
import argparse
import csv
import json
import math
import statistics
import zipfile
from collections import defaultdict
from contextlib import nullcontext
from pathlib import Path


def summarize(report):
    with (nullcontext(report) if report.is_dir() else zipfile.ZipFile(report)) as src:
        def lines(name):
            body = (src / name).read_bytes() if isinstance(src, Path) else src.read(name)
            return body.decode("utf-8").splitlines()

        frames = iter(csv.DictReader(lines("frames.csv")))
        samples = list(map(json.loads, lines("samples.jsonl")))
        events = [e for e in map(json.loads, lines("events.jsonl"))
                  if e["type"] in ("profile_requested", "profile_ready")]
    row = next(frames, None)
    times = []
    metrics = defaultdict(list)
    settings = None
    profiling = warmed = False
    event_index = 0
    for sample in samples:
        batch = []
        end = sample["frame_id"]
        while row and int(row["id"]) <= end:
            batch.append(row)
            row = next(frames, None)
        skip = profiling
        while event_index < len(events) and events[event_index]["frame"] <= end:
            profiling = events[event_index]["type"] == "profile_requested"
            skip = True
            event_index += 1
        frame = sample["frame"]
        if (skip or sample["phase"] != "playing" or not frame["focused"]
                or not batch or any(f["focus"] != "true" for f in batch)):
            warmed = False
            continue
        if not warmed:
            warmed = True
            continue
        gpu = sample.get("gpu") or {}
        key = (gpu.get("adapter"), gpu.get("backend"), frame["window_px"],
               frame["vsync"], frame["present"], sample["cap_fps"])
        if settings is not None and key != settings:
            raise ValueError("Mixed graphics settings within report")
        settings = key
        times.extend(int(f["dt_us"]) for f in batch)
        for group, names in (
            ("machine", ("cpu_process_pct", "gpu_process_pct")),
            ("gpu", ("opaque_2d_p95_us", "transparent_2d_p95_us", "ui_p95_us", "upscaling_p95_us")),
            ("heap", ("allocations", "allocated_bytes")),
        ):
            for name in names:
                value = (sample.get(group) or {}).get(name)
                if value is not None:
                    if group == "heap":
                        value /= len(batch)
                        name += "_per_frame"
                    metrics[name].append(value)
    if len(times) < 120 or min(times) <= 0:
        raise ValueError("Need at least 120 valid focused gameplay frames after warmup")
    times.sort(reverse=True)
    stats = {
        "fps": 1e6 / statistics.mean(times),
        "fps_1pct_low": 1e6 / statistics.mean(times[:math.ceil(len(times) / 100)]),
        **{key: statistics.mean(values) for key, values in metrics.items()},
    }
    return settings, len(times), stats


def compare(before, after, tolerance):
    a, n, base = summarize(before)
    b, m, current = summarize(after)
    if a != b:
        raise ValueError("Adapter, backend, resolution, VSync, presentation or FPS cap differ")
    print(f"Focused gameplay frames: {n} -> {m}")
    failed = False
    for key in sorted(base.keys() | current.keys()):
        if key not in base or key not in current:
            print(f"{key}: unavailable for comparison")
            continue
        old, new = base[key], current[key]
        delta = f"{(new / old - 1) * 100:+.2f}%" if old else "n/a"
        print(f"{key}: {old:.2f} -> {new:.2f} ({delta})")
        if key in ("fps", "fps_1pct_low") and new < old * (1 - tolerance / 100):
            failed = True
    return int(failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--tolerance-pct", type=float, default=5)
    args = parser.parse_args()
    if not 0 <= args.tolerance_pct < 100:
        parser.error("Expected tolerance in [0, 100)")
    try:
        return compare(args.baseline, args.candidate, args.tolerance_pct)
    except (OSError, ValueError, KeyError, TypeError, csv.Error, zipfile.BadZipFile) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    raise SystemExit(main())
