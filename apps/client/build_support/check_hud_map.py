"""Check the empty offline map inside a lossless capture, in physical pixels."""
import argparse
from pathlib import Path

from PIL import Image, ImageChops


def inspect_map(image, x, y, tile):
    right, bottom = x + 15 * tile, y + 11 * tile
    if tile <= 0 or min(x, y) < 0 or right > image.width or bottom > image.height:
        raise ValueError("Map rectangle must fit in the capture")
    patch = image.crop((x, y, right, bottom)).convert("RGB")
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
    args = parser.parse_args()
    with Image.open(args.capture) as image:
        try:
            count, bounds = inspect_map(image, args.x, args.y, args.tile)
        except ValueError as exc:
            parser.error(str(exc))
    print(f"Non-black pixels {count}, bounding box {bounds}")
    raise SystemExit(int(bool(count)))
