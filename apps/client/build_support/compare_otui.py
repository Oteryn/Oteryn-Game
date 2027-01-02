"""Compare native panel captures by filename, without scaling or registration.

Usage: python build_support/compare_otui.py REFERENCE ACTUAL --out result.json
Use like-for-like language, DPI, data and panel state for parity assertions.
Missing files or size changes count as failures, never as identical regions.
"""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageChops, ImageStat


def compare(reference, actual):
    if not actual.is_file():
        return {"status": "missing"}
    with Image.open(reference) as a, Image.open(actual) as b:
        if a.size != b.size:
            return {"status": "size", "reference": a.size, "actual": b.size}
        delta = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
        red, green, blue = delta.split()
        histogram = ImageChops.lighter(red, ImageChops.lighter(green, blue)).histogram()
        pixels = a.width * a.height
        return {
            "status": "identical" if histogram[0] == pixels else "different",
            "size": a.size,
            "pixels": pixels,
            "different": pixels - histogram[0],
            "above_8": sum(histogram[9:]),
            "mean_absolute_rgb": ImageStat.Stat(delta).mean,
            "bounds": delta.getbbox(),
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("actual", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    panels = sorted(args.reference.glob("*.png"))
    if not panels or args.reference.resolve() == args.actual.resolve():
        parser.error("Provide a populated reference and a separate actual directory")
    report = {p.name: compare(p, args.actual / p.name) for p in panels}
    args.out.write_text(json.dumps(report, indent=2), encoding="utf-8")
    return int(any(r["status"] != "identical" for r in report.values()))


if __name__ == "__main__":
    raise SystemExit(main())
