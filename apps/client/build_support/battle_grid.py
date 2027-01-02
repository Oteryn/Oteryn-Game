"""Shared constraints for the docked two-row filter grid."""


def apply_grid(sheet, cell, gap, offset):
    def valid(value, lo, hi):
        return type(value) is int and lo <= value <= hi

    if not (valid(cell, 14, 22) and valid(gap, 0, 6) and valid(offset, 0, 12)
            and 6 * cell + 5 * gap <= 156):
        raise ValueError("Invalid six-column battle grid")
    sheet.setdefault("battle.filters", {}).update(row_gap=gap, padding=[offset, 0, 0, 0])
    sheet.setdefault("battle.filters.row", {}).update(
        width=6 * cell + 5 * gap, column_gap=gap)
    sheet.setdefault("battle.filters.button", {}).update(width=cell, height=cell)


def imported_grid(nodes, baseline):
    """Import only an unambiguous six-column panel. Keep native defaults otherwise."""
    path = ["battleWindow", "filterPanel"]
    panels = [n for n in nodes if n["path"] == path]
    layouts = [n for n in nodes if n["path"] == path + ["layout"]]
    defaults = [n for n in baseline if n["path"] == path]
    if len(panels) != 1 or len(layouts) != 1 or len(defaults) != 1:
        return {}
    layout = layouts[0]["props"]
    if layout.get("type") != "grid" or layout.get("num-columns") != "6":
        return {}
    sheet = {}
    try:
        w, h = map(int, layout["cell-size"].split())
        if w != h:
            return {}
        offset = int(panels[0]["props"]["margin-top"]) - int(defaults[0]["props"]["margin-top"])
        apply_grid(sheet, w, int(layout["cell-spacing"]), offset)
    except (KeyError, ValueError):
        return {}
    return sheet
