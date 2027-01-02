"""Static OTUI anchor pass: inclusive edges in local parent coordinates, no Lua.

Root positions are origin-relative. Unknown or dynamic dimensions remain None.
Layout-managed children without anchors need their layout or intrinsic measurements.
"""
from collections import Counter, defaultdict
from functools import lru_cache


AXES = (("left", "right", "horizontalcenter"), ("top", "bottom", "verticalcenter"))


def number(raw):
    try:
        return int(raw)
    except (TypeError, ValueError):
        return None


def inset(props, key, side):
    if key + "-" + side in props:
        return number(props[key + "-" + side])
    parts = props.get(key, "0").split()
    if not 1 <= len(parts) <= 4:
        return None
    index = ("top", "right", "bottom", "left").index(side)
    if len(parts) == 3 and index == 3:
        index = 1
    return number(parts[index % len(parts)])


def pair(props, name, axis):
    parts = props.get(name, "").split()
    return number(parts[axis]) if len(parts) == 2 else None


def declarations(props):
    result = {}
    for key, value in props.items():
        if not key.startswith("anchors."):
            continue
        edge = key[8:].lower()
        if edge in ("fill", "centerin"):
            for axis in AXES:
                for part in axis[:2] if edge == "fill" else axis[2:]:
                    result[part] = (value, part)
        else:
            target, _, hook = value.rpartition(".")
            result[edge] = (target, hook.lower())
    return result


def solve(nodes, root_widths=None):
    widgets = {}
    siblings = defaultdict(list)
    names = defaultdict(list)
    props, anchors, position = {}, {}, {}
    issues = defaultdict(set)
    for n in nodes:
        i, parent = n["index"], n["parent"]
        if parent is not None and parent not in widgets:
            continue
        if n["kind"].startswith(("$", "@", "&")) or n["kind"] in ("layout", "image-source"):
            continue
        widgets[i] = n
        props[i] = n.get("effective", n["props"])
        if parent is None and root_widths and len(n["path"]) == 1:
            width = root_widths.get(n["path"][0])
            if width and not {"width", "size"}.intersection(props[i]):
                props[i] = dict(props[i], width=str(width))
        anchors[i] = declarations(props[i])
        if set(anchors[i]).difference(*AXES):
            issues[i].add("unknown-anchor")
        position[i] = len(siblings[parent])
        siblings[parent].append(i)
        if "id" in props[i]:
            names[parent, props[i]["id"]].append(i)

    active = set()

    def target(i, ref):
        parent = widgets[i]["parent"]
        if ref in ("prev", "next"):
            offset = position[i] + (1 if ref == "next" else -1)
            if 0 <= offset < len(siblings[parent]):
                return siblings[parent][offset]
        elif ref:
            matches = names[parent, ref]
            if len(matches) == 1:
                return matches[0]
            if matches:
                issues[i].add("ambiguous-sibling:" + ref)
                return None
        issues[i].add("missing-target:" + ref)
        return None

    def anchor(i, axis, edge):
        start, end, center = AXES[axis]
        ref, hook = anchors[i][edge]
        if hook not in AXES[axis]:
            issues[i].add("invalid-hook:" + edge)
            return None
        if ref == "parent":
            parent = widgets[i]["parent"]
            before = inset(props[parent], "padding", start)
            if hook == start:
                point = before
            else:
                after = inset(props[parent], "padding", end)
                length = read(parent, axis, "length")
                if None in (after, length):
                    return None
                point = length - 1 - after
                if hook == center:
                    if before is None:
                        return None
                    point = (point + before) // 2
        else:
            other = target(i, ref)
            if other is None:
                return None
            point = read(other, axis, hook)
        if point is None:
            return None
        low = inset(props[i], "margin", start) if edge != end else 0
        high = inset(props[i], "margin", end) if edge != start else 0
        if None in (low, high):
            issues[i].add("unknown-margin:" + edge)
            return None
        return point + low - high

    @lru_cache(None)
    def read(i, axis, field):
        key = (i, axis, field)
        if key in active:
            issues[i].add("cycle:" + field)
            return None
        active.add(key)
        try:
            return evaluate(i, axis, field)
        finally:
            active.remove(key)

    def evaluate(i, axis, field):
        start, end, center = AXES[axis]
        edges = anchors[i] if widgets[i]["parent"] is not None else {}
        if field in edges:
            return anchor(i, axis, field)
        if field == "length":
            if start in edges and end in edges:
                low, high = read(i, axis, start), read(i, axis, end)
                if None in (low, high):
                    return None
                if high < low - 1:
                    issues[i].add("inverted:" + start)
                    return None
                return high - low + 1
            size = ("width", "height")[axis]
            value = (number(props[i][size]) if size in props[i]
                     else pair(props[i], "size", axis))
            return value if value is not None and value >= 0 else None
        if field == start and not any(edge in edges for edge in AXES[axis]):
            return 0 if widgets[i]["parent"] is None else pair(props[i], "position", axis)
        size = read(i, axis, "length")
        if size is None:
            return None
        half = max(0, size - 1) // 2
        if field == start:
            hook = end if end in edges else center
            high = read(i, axis, hook)
            return None if high is None else high - (size - 1 if hook == end else half)
        low = read(i, axis, start)
        return None if low is None else low + (size - 1 if field == end else half)

    rows = []
    for i, node in widgets.items():
        rect = [read(i, 0, "left"), read(i, 1, "top"),
                read(i, 0, "length"), read(i, 1, "length")]
        for value, key in zip(rect, ("x", "y", "width", "height")):
            if value is None:
                issues[i].add("unknown:" + key)
        rows.append(dict(index=i, line=node["line"], path=node["path"], rect=rect,
                         issues=sorted(issues[i])))
    read.cache_clear()
    return rows


def dock_widths(catalog):
    """Fixed dock children acquire their logical width from the host at runtime."""
    host = catalog.get("game_interface/gameinterface.otui", {})
    panels = [n for n in host.get("nodes", []) if n["parent"] is None
              and n["name"] == "GameSidePanel"]
    if len(panels) != 1:
        return {}
    props = panels[0].get("effective", panels[0]["props"])
    width = number(props.get("width", ""))
    if width is None or not 1 <= width <= 4096:
        return {}
    return {
        "game_inventory/inventory.otui": {"maininventorypanel": width},
        "game_minimap/minimap.otui": {"mainmappanel": width},
        "game_healthinfo/healthinfo.otui": {"mainhealthmanapanel": width},
        "game_mainpanel/mainoptionspanel.otui": {"mainoptionspanel": width},
    }


def resolve_anchors(catalog):
    widths = dock_widths(catalog)
    result = {file: solve(module["nodes"], widths.get(file)) for file, module in catalog.items()}
    totals = Counter(widgets=0, complete=0, partial=0, unknown=0, cycles=0)
    for rows in result.values():
        for row in rows:
            totals["widgets"] += 1
            missing = row["rect"].count(None)
            totals["unknown" if missing == 4 else "partial" if missing else "complete"] += 1
            totals["cycles"] += int(any(s.startswith("cycle:") for s in row["issues"]))
    return result, dict(totals)
