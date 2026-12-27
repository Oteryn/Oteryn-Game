"""Check the empty offline map inside a lossless capture, in physical pixels."""
import argparse
from pathlib import Path

from PIL import Image, ImageChops


def inspect_map(image, x, y, tile, *, player=False):
    right, bottom = x + 15 * tile, y + 11 * tile
    if tile <= 0 or min(x, y) < 0 or right > image.width or bottom > image.height:
        raise ValueError("Map rectangle must fit in the capture")
    patch = image.crop((x, y, right, bottom)).convert("RGB")
    if player:
        # Only accept a solid, centred offline player marker, never arbitrary HUD pixels.
        cx, cy = patch.width // 2, patch.height // 2
        radius = tile // 2
        box = (cx - radius, cy - radius, cx + radius, cy + radius)
        center = patch.crop(box)
        marker = center.getbbox()
        if not marker:
            raise ValueError("Missing offline player marker")
        x0, y0, x1, y1 = marker
        if (abs(x0 + x1 - 2 * radius) > 2 or abs(y0 + y1 - 2 * radius) > 2
                or abs(x1 - x0 - (y1 - y0)) > 1
                or not all(tile * 0.25 <= side <= tile * 0.5 for side in (x1 - x0, y1 - y0))
                or center.crop(marker).getcolors(1) != [
                    ((x1 - x0) * (y1 - y0), (220, 40, 40))
                ]):
            raise ValueError("Unexpected offline player marker")
        patch.paste((0, 0, 0), box)
    red, green, blue = patch.split()
    mask = ImageChops.lighter(red, ImageChops.lighter(green, blue))
    count = patch.width * patch.height - mask.histogram()[0]
    if not count:
        return 0, None
    left, top, end_x, end_y = patch.getbbox()
    return count, (x + left, y + top, x + end_x, y + end_y)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    for field in ("x", "y", "tile"):
        parser.add_argument(field, type=int)
    parser.add_argument("--player", action="store_true", help="Require a central offline marker")
    args = parser.parse_args()
    with Image.open(args.capture) as image:
        try:
            count, bounds = inspect_map(image, args.x, args.y, args.tile, player=args.player)
        except ValueError as exc:
            parser.error(str(exc))
    print(f"Non-black pixels {count}, bounding box {bounds}")
    raise SystemExit(int(bool(count)))
