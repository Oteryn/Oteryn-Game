"""Apply a local HUD preset to a running live-ui client. No Cargo or login."""
import argparse
import json
from pathlib import Path
import re
import time
from watch_otui import publish, snapshot
import subprocess
import sys
import tempfile


def valid(value, lo, hi):
    return type(value) is int and lo <= value <= hi


def grid(raw, cell, gap):
    if not (valid(cell, 14, 21) and valid(gap, 0, 8)
            and 5 * cell + 4 * gap <= 108 and cell + gap <= 22):
        raise ValueError("Invalid five-column grid")
    lines = raw.decode("utf8").splitlines(keepends=True)
    ids = [i for i, line in enumerate(lines) if line.strip() == "id: options"]
    if len(ids) != 1:
        raise ValueError("Expected one options widget")
    start = ids[0]
    depth = len(lines[start]) - len(lines[start].lstrip())
    fields = {"cell-size": f"{cell} {cell}", "cell-spacing": str(gap)}
    for index in range(start + 1, len(lines)):
        line = lines[index]
        if not line.strip() or line.lstrip().startswith("//"):
            continue
        indent = len(line) - len(line.lstrip())
        if indent < depth:
            break
        name = line.strip().partition(":")[0]
        if indent == depth + 2 and name in fields:
            lines[index] = re.sub(r":.*?(?=\r?\n?$)", ": " + fields.pop(name), line)
    if fields:
        raise ValueError("Incomplete toolbar grid")
    return "".join(lines).encode()


def compile_preset(preset, base, sidebar):
    if not isinstance(preset, dict) or set(preset) - {"grid", "rules", "battle_grid"}:
        raise ValueError("Expected grid, battle_grid or rules")
    if "grid" in preset:
        pair = preset["grid"]
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("Expected [cell, gap]")
        sidebar = grid(sidebar, *pair)
    sheet = json.loads(base)
    if "battle_grid" in preset:
        values = preset["battle_grid"]
        if not isinstance(values, list) or len(values) != 3:
            raise ValueError("Expected battle_grid [cell, gap, vertical_offset]")
        cell, gap, offset = values
        from battle_grid import apply_grid
        apply_grid(sheet, cell, gap, offset)
    rules = preset.get("rules", [])
    if not isinstance(rules, list):
        raise ValueError("Expected a list of rules")
    for rule in rules:
        if not isinstance(rule, dict) or set(rule) != {"names", "style"}:
            raise ValueError("Expected names and style")
        names, style = rule["names"], rule["style"]
        if not isinstance(names, list) or not names or not isinstance(style, dict):
            raise ValueError("Expected widget names and a style object")
        for key, value in style.items():
            if key in ("width", "height"):
                ok = valid(value, 1, 4096)
            elif key in ("left", "top"):
                ok = valid(value, 0, 4096)
            elif key in ("row_gap", "column_gap"):
                ok = valid(value, 0, 256)
            elif key in ("padding", "text_rgb", "background"):
                ok = (isinstance(value, list) and len(value) == (3 if key == "text_rgb" else 4)
                      and all(valid(v, 0, 256 if key == "padding" else 255) for v in value))
            else:
                ok = False
            if not ok:
                raise ValueError(f"Unsupported style or invalid value for {key}")
        for name in names:
            if not isinstance(name, str) or not 1 <= len(name.encode()) <= 128:
                raise ValueError("Invalid name")
            sheet.setdefault(name, {}).update(style)
    result = json.dumps(sheet, indent=2, ensure_ascii=False).encode()
    if len(sheet) > 512 or len(result) > 65536 or len(sidebar) > 65536:
        raise ValueError("Live editor limits exceeded")
    return result, sidebar


def sync_typography(expected, observed, baseline=None):
    """F10 can change the typography header independently of grid rules."""
    header = re.compile(rb"^// Oteryn typography: (?:-1|[012]) [01] [01]\r?\n")
    if header.sub(b"", expected, count=1) != header.sub(b"", observed, count=1):
        raise RuntimeError("External sidebar edit detected. Review before restarting.")
    if baseline is None:
        return observed
    match = header.match(observed)
    return (match.group() if match else b"") + header.sub(b"", baseline, count=1)


def sync_grid(expected, observed, preset):
    """Accept only a valid F10 grid edit, optionally alongside a font change."""
    if observed == expected:
        return None
    if not isinstance(preset, dict):
        raise ValueError("Invalid preset")
    try:
        sync_typography(expected, observed)
        return None
    except RuntimeError:
        pass
    options = observed.decode("utf8").split("id: options", 1)
    if len(options) != 2:
        raise RuntimeError("Missing options grid")
    size = re.search(r"(?m)^\s*cell-size: (\d+) \1\s*$", options[1])
    gap = re.search(r"(?m)^\s*cell-spacing: (\d+)\s*$", options[1])
    if not size or not gap:
        raise RuntimeError("Invalid grid change")
    pair = [int(size[1]), int(gap[1])]
    sync_typography(grid(expected, *pair), observed)
    return dict(preset, grid=pair)


def baseline(state, current):
    # Reuse a previous input only if the corresponding output is still intact.
    # A user edit made while the watcher was stopped becomes the new baseline.
    if not state.is_file():
        return current
    saved = json.loads(state.read_bytes())
    return tuple(raw if raw != saved[key]["output"].encode() else saved[key]["base"].encode()
                 for key, raw in zip(("styles", "sidebar"), current))


def remember(state, original, current):
    data = {key: {"base": base.decode(), "output": raw.decode()}
            for key, base, raw in zip(("styles", "sidebar"), original, current)}
    with tempfile.NamedTemporaryFile(dir=state.parent, delete=False) as temp:
        temp.write(json.dumps(data, ensure_ascii=False).encode())
    Path(temp.name).replace(state)


def import_styles(root, base):
    """Generate styles in isolation, leaving the active editor files alone."""
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run([sys.executable, "-B", str(Path(__file__).with_name("import_otui.py")),
                        str(root), "--out", folder], check=True)
        generated = json.loads((Path(folder) / "widget-styles.json").read_bytes())
    for name, props in json.loads(base).items():
        generated.setdefault(name, {}).update(props)
    return json.dumps(generated).encode()


def fit_preview(raw, logical_height):
    """Use empty tracker space before pushing VIP below the offline viewport."""
    if logical_height is None:
        return raw
    sheet = json.loads(raw)
    panels = ("Skills", "quest.tracker.0", "prey.tracker", "imbuement_tracker.window", "VIP")
    heights = [sheet.get(key, {}).get("height") for key in panels]
    if not all(valid(h, 1, 4096) for h in heights):
        return raw
    overflow = sum(heights) - logical_height
    if overflow <= 0:
        return raw
    for name, minimum in (("imbuement_tracker.window", 96), ("prey.tracker", 68),
                          ("Skills", 150), ("VIP", 75), ("quest.tracker.0", 96)):
        trim = min(overflow, max(0, sheet[name]["height"] - minimum))
        sheet[name]["height"] -= trim
        overflow -= trim
        if not overflow:
            break
    return json.dumps(sheet, indent=2, ensure_ascii=False).encode()


def run(preset, sidebar, watch, root=None, preview_height=None):
    sheet = sidebar.with_name("widget-styles.json")
    state = sidebar.with_name("." + sidebar.name + ".live-state.json")
    current = (sheet.read_bytes(), sidebar.read_bytes())
    original = baseline(state, current)
    last = None
    budget = None
    source = None
    styles = original[0]
    while True:
        imported = False
        if root is not None:
            try:
                revision = snapshot(root)
                if revision != source:
                    candidate = import_styles(root, original[0])
                    if revision != snapshot(root):
                        raise ValueError("OTUI changed during import")
                    styles, source, imported = candidate, revision, True
            except (OSError, ValueError, subprocess.CalledProcessError) as exc:
                if not watch:
                    raise
                print("Keeping last good OTUI:", exc, flush=True)
                time.sleep(1)
                continue
        raw = preset.read_bytes()
        if watch and last == raw:
            observed = sidebar.read_bytes()
            if observed != current[1]:
                try:
                    updated = sync_grid(current[1], observed, json.loads(raw))
                except ValueError:
                    time.sleep(.25)
                    continue
                if updated is not None:
                    raw = publish(preset, raw, (json.dumps(updated, indent=2, ensure_ascii=False) + "\n").encode())
                    # Keep the original grid, so removing the override brings it back.
                    edited = grid(current[1], *updated["grid"])
                    original = (original[0], sync_typography(edited, observed, original[1]))
                    current = (current[0], observed)
        previous = budget
        if preview_height is not None:
            try:
                scale = int(sidebar.with_name("hud.scale").read_text(encoding="ascii"))
            except (OSError, ValueError):
                scale = 122
            if not 90 <= scale <= 130:
                scale = 122
            budget = preview_height * 100 // scale - 2
        if imported or raw != last or budget != previous:
            last = raw
            try:
                new = compile_preset(json.loads(raw), styles, original[1])
            except ValueError as exc:
                if not watch:
                    raise
                print("Keeping last good style:", exc, flush=True)
            else:
                if sheet.read_bytes() != current[0]:
                    raise RuntimeError("External stylesheet edit detected. Review before restarting.")
                observed = sync_typography(current[1], sidebar.read_bytes())
                if observed != current[1]:
                    original = (original[0], sync_typography(current[1], observed, original[1]))
                    current = (current[0], observed)
                    new = compile_preset(json.loads(raw), styles, original[1])
                new = (fit_preview(new[0], budget), new[1])
                if new[0] != current[0]:
                    publish(sheet, current[0], new[0])
                try:
                    if new[1] != current[1]:
                        publish(sidebar, current[1], new[1])
                except Exception:
                    if new[0] != current[0]:
                        publish(sheet, new[0], current[0])
                    raise
                current = new
                remember(state, original, current)
                print("Published", len(json.loads(new[0])), "named rules", flush=True)
        if not watch:
            return
        time.sleep(.25)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("preset", type=Path)
    parser.add_argument("sidebar", type=Path)
    parser.add_argument("--watch", action="store_true")
    parser.add_argument("--otui-root", type=Path, help="Layer imported window geometry below manual rules")
    parser.add_argument("--preview-height", type=int, help="Offline client height in pixels, used with hud.scale")
    args = parser.parse_args()
    try:
        run(args.preset, args.sidebar, args.watch, args.otui_root, args.preview_height)
    except KeyboardInterrupt:
        pass
