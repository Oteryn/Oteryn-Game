"""Compare lossless RGB captures at identical physical resolution.

python visual_regression.py approved.png current.png --map 40 60 720 528 --icon 890 10 24 24 --panel 880 50 160 18
Use --offline instead of --map for a preview without terrain. Repeat --icon
for each tightly cropped static icon and --panel for stable header/border
strips, excluding live counters. All rectangles are X Y WIDTH HEIGHT.
Exit 0 for pass, 1 for regression, 2 for invalid inputs. Never updates baseline.
"""
import argparse

from PIL import Image, ImageChops


def crop(image, rect):
    x, y, w, h = rect
    if min(x, y) < 0 or min(w, h) <= 0 or x + w > image.width or y + h > image.height:
        raise ValueError(f"ROI {rect} outside {image.size} or empty")
    return image.crop((x, y, x + w, y + h)).convert("RGB")


def detail(patch):
    # A name, targeting cursor or health arc on a blank map is not terrain.
    # Measure distributed local contrast, not exact pixels of moving actors.
    w, h = patch.size
    if min(w, h) < 24:
        raise ValueError("Map ROI must be at least 24 x 24")
    count = 0
    for y in range(6):
        for x in range(6):
            tile = patch.crop((x*w//6, y*h//6, (x+1)*w//6, (y+1)*h//6))
            count += any(hi - lo >= 28 for lo, hi in tile.getextrema())
    return count


def compare(baseline, capture, *, icons, panels, world=None, offline=False):
    if offline == (world is not None):
        raise ValueError("Specify either map ROI or offline mode")
    if not icons or not panels:
        raise ValueError("Both icon and panel ROIs are required")
    if baseline.size != capture.size:
        return [f"Resolution changed from {baseline.size} to {capture.size}"]
    errors = []
    if world is not None:
        expected = detail(crop(baseline, world))
        if expected < 12:
            raise ValueError("Baseline map has insufficient detail")
        actual = detail(crop(capture, world))
        if actual < max(12, expected * 0.5):
            errors.append(f"map {world}: possible missing terrain ({actual}/36 detailed cells, baseline {expected})")
    for kind, regions in (("icon", icons), ("panel", panels)):
        for rect in regions:
            ref = crop(baseline, rect)
            if all(hi - lo < 24 for lo, hi in ref.getextrema()):
                raise ValueError(f"Baseline {kind} {rect} lacks contrast")
            diff = ImageChops.difference(ref, crop(capture, rect))
            r, g, b = diff.split()
            counts = ImageChops.lighter(r, ImageChops.lighter(g, b)).histogram()
            changed = sum(counts[13:]) / sum(counts)
            if changed > 0.01:
                errors.append(f"{kind} {rect}: {changed:.2%} pixels changed")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("baseline")
    parser.add_argument("capture")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--offline", action="store_true")
    mode.add_argument("--map", type=int, nargs=4)
    for name in ("--icon", "--panel"):
        parser.add_argument(name, type=int, nargs=4, action="append", required=True)
    args = parser.parse_args()
    try:
        with Image.open(args.baseline) as ref, Image.open(args.capture) as current:
            failures = compare(ref, current, icons=args.icon, panels=args.panel,
                               offline=args.offline, world=args.map)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(*failures or ["PASS"], sep="\n")
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())
