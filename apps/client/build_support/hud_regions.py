"""Compare an already open Bevy dialog in a native 100% client-area PNG.

python -B hud_regions.py hud.png reference124 widget-styles.json prey result
Add --at X Y for a dragged dialog. Default is centred, rounding down.
Specify the visible dialog explicitly. Dimensions do not establish visibility.
Use a separate output directory per capture to avoid mixing unrelated frames.
"""
import argparse
import json
from pathlib import Path

from PIL import Image
from capture_hud import compare
from hud_gallery import render

DIALOGS = {
    "channelswindow": "channelsWindow",
    "communicationwindow": "communicationWindow",
    "game_highscore": "window.highscores",
    "game_rewardwall": "window.reward_wall",
    "game_stash": "window.stash",
    "outfitwindow": "window.outfit",
    "prey": "window.prey",
    "quickloot": "window.quick_loot",
    "ruleviolation": "ruleViolationWindow",
    "t_imbui": "window.imbuing",
}


def read_png(path):
    with Image.open(path) as image:
        if image.format != "PNG":
            raise ValueError(f"Expected a PNG capture at {path}")
        return image.convert("RGB")


def region(capture, refs, styles, panel, out, at=None):
    if panel not in DIALOGS:
        raise ValueError(f"Unknown dialog {panel}")
    key = DIALOGS[panel]
    sheet = json.loads(styles.read_bytes())
    rule = sheet.get(key) if isinstance(sheet, dict) else None
    if not isinstance(rule, dict):
        raise ValueError(f"Missing style {key}")
    w, h = rule.get("width"), rule.get("height")
    if not all(type(v) is int and v > 0 for v in (w, h)):
        raise ValueError(f"Missing or invalid dimensions for {key}")
    refpath = refs / (panel + ".png")
    ref = read_png(refpath)
    if ref.size != (w, h):
        raise ValueError(f"{panel} reference {ref.size} differs from style {(w, h)}")
    frame = read_png(capture)
    x, y = at if at is not None else ((frame.width - w) // 2, (frame.height - h) // 2)
    if not (0 <= x <= frame.width - w and 0 <= y <= frame.height - h):
        raise ValueError(f"{panel} at {(x, y)} exceeds capture {frame.size}")
    if out.resolve() == refs.resolve() or out.resolve() in (capture.parent.resolve(), refpath.parent.resolve()):
        raise ValueError("Keep the gallery separate from the input captures")
    if any(p.parent.name != panel for p in out.glob("*/comparison.png")):
        raise ValueError("Choose a separate gallery for this capture")
    print(panel, key, "crop", x, y, w, h, "explicit" if at is not None else "centred")
    compare(frame, ref, out / panel, x, y)
    frame.save(out / "hud.png")
    render(out)
    return x, y, w, h


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("capture", "references", "styles"):
        parser.add_argument(name, type=Path)
    parser.add_argument("panel", choices=DIALOGS)
    parser.add_argument("out", type=Path)
    parser.add_argument("--at", nargs=2, type=int, metavar=("X", "Y"))
    args = parser.parse_args()
    try:
        region(args.capture, args.references, args.styles, args.panel, args.out, args.at)
    except (ValueError, OSError) as exc:
        parser.error(str(exc))
