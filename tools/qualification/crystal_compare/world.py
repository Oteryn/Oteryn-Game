"""Our base map: the `.b3` regions of content/world/placements, read without third-party modules.

The codec is OTERYN_WORLD_REGION_B3/v1 (tools/content-schema/world-authoring/convert_world_base.py).
Python before 3.14 has no zstd module, so the system library libzstd is called through ctypes.
"""
import collections
import ctypes
import ctypes.util
import functools
import multiprocessing
import struct

from common import fresh

INDEX = "content/world/placements/index.json"
ATTRIBUTES = (
    (1, "depth"), (2, "count"), (4, "action"), (8, "unique"), (16, "door"), (32, "text"), (64, "charges"), (128, "description"),
    (256, "teleport"), (512, "depot"),
)


@functools.lru_cache(maxsize=None)
def library():
    found = ctypes.util.find_library("zstd")
    if not found:
        raise SystemExit("the consistency area needs the system library libzstd to read the map")
    zstd = ctypes.CDLL(found)
    zstd.ZSTD_decompress.restype = ctypes.c_size_t
    zstd.ZSTD_decompress.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_size_t]
    zstd.ZSTD_isError.argtypes = [ctypes.c_size_t]
    return zstd


LIMIT = 16 << 20
ROOM = functools.lru_cache(maxsize=None)(lambda: ctypes.create_string_buffer(LIMIT))


def unpack(data):
    size = library().ZSTD_decompress(ROOM(), LIMIT, data, len(data))
    if library().ZSTD_isError(size):
        raise ValueError("damaged map region")
    return ctypes.string_at(ROOM(), size)


def sector(body, palette, wanted, used):
    """The wanted tiles of one 32x32 sector, as {cell: item ids}, and its marked items.

    The map has more than 30 million items, so the common one- and two-byte numbers are read in line.
    """
    at = 0

    def varint():
        nonlocal at
        value = shift = 0
        while True:
            byte = body[at]
            at += 1
            value |= (byte & 127) << shift
            if byte < 128:
                return value
            shift += 7

    tiles, marks, cell = {}, [], -1
    for _ in range(varint()):
        cell += 1 + varint()
        head = varint()
        if head & 1:
            varint()  # Tile flags.
        if head & 2:
            varint()  # House.
        if head & 4:
            for _ in range(varint()):
                varint()
        stack = []
        for _ in range(head >> 3):
            word = body[at]
            at += 1
            if word > 127:
                byte = body[at]
                if byte < 128:
                    word = word & 127 | byte << 7
                    at += 1
                else:
                    at -= 1
                    word = varint()
            stack.append(word >> 1)
            if word & 1:
                mask = varint()
                for bit, name in ATTRIBUTES:
                    if not mask & bit:
                        continue
                    if name in ("depth", "count", "door"):
                        at += 1
                    elif name in ("text", "description"):
                        size = varint()
                        at += size
                    elif name == "teleport":
                        varint()
                        varint()
                        at += 1
                    elif name in ("action", "unique"):
                        marks.append((name, varint(), cell, palette[word >> 1]))
                    else:
                        varint()
        used.update(stack)
        if cell in wanted:
            tiles[cell] = [palette[index] for index in stack]
    return tiles, marks


def region(task):
    """The wanted tiles, every marked item and the set of item ids of one region file."""
    path, palette, wanted = task
    data = path.read_bytes()
    floor, (east, south, sectors) = data[5], struct.unpack_from("<HHH", data, 6)
    cells = collections.defaultdict(set)
    for x, y, _ in wanted:
        cells[x // 32, y // 32].add(x % 32 + y % 32 * 32)
    tiles, marks, used = {}, [], set()
    for number in range(sectors):
        at = 12 + 9 * number
        offset, size = struct.unpack_from("<II", data, at + 1)
        x, y = east * 8 + data[at] % 8, south * 8 + data[at] // 8
        found, marked = sector(unpack(data[offset:offset + size]), palette, cells.get((x, y), ()), used)
        place = lambda cell: (x * 32 + cell % 32, y * 32 + cell // 32, floor)
        tiles.update((place(cell), stack) for cell, stack in found.items())
        marks += [(name, value, place(cell), item) for name, value, cell, item in marked]
    return tiles, marks, {palette[index] for index in used}


class Map:
    """`tiles`: wanted position -> item ids; `marks`: (action|unique, number) -> [(position, item)]."""

    def __init__(self, root, wanted):
        index = fresh(root / INDEX)
        palette = [entry.get("source_item_id", entry["key"]) for entry in index["palette"]]
        by_region = collections.defaultdict(set)
        for x, y, z in wanted:
            by_region[z, x // 256, y // 256].add((x, y, z))
        tasks = []
        for path in sorted((root / INDEX).parent.glob("region-*.b3")):
            head = path.open("rb").read(12)
            east, south = struct.unpack_from("<HH", head, 6)
            tasks.append((path, palette, by_region.get((head[5], east, south), frozenset())))
        self.tiles, self.marks, self.used = {}, collections.defaultdict(list), set()
        with multiprocessing.Pool(min(4, multiprocessing.cpu_count())) as pool:
            for tiles, marks, used in pool.imap_unordered(region, tasks, chunksize=16):
                self.tiles.update(tiles)
                self.used |= used
                for name, number, position, item in marks:
                    self.marks[name, number].append((position, item))
