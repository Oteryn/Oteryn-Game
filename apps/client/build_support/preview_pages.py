"""List or page through the native offline HUD toolbar without building Bevy.

python -B build_support/preview_pages.py
python -B build_support/preview_pages.py --dir HUD_DIRECTORY --page 1
python -B build_support/preview_pages.py --dir HUD_DIRECTORY --restore

Use the directory containing the live sidebar. The first page change saves
the original bytes. If the file did not exist, restore removes it. In this
case restart the offline preview to restore its in-memory defaults.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import re
import tempfile

SHELL = Path(__file__).resolve().parents[3] / "crates/client-kit/src/bevy_shell"
SIZE = 8


def block(source, key):
    match = re.search(r"\bconst " + key + r"\s*:[^=]+?=\s*&\[(.*?)\];", source, re.S)
    if not match:
        raise ValueError(f"Missing native registry {key}")
    return re.sub(r"(?m)^\s*//.*$", "", match[1])


def records(body, pattern):
    regex = re.compile(pattern)
    while body.strip():
        match = regex.match(body)
        if not match:
            raise ValueError(f"Unsupported toolbar entry {body.strip()[:65]}")
        yield match.groups()
        body = body[match.end():]


def registry(shell=SHELL):
    ui = (shell / "ui.rs").read_text("utf8").split("impl Control {", 1)[1]
    mapping = dict(re.findall(r'Self::(\w+)\s*=>\s*"([^"]+)"', ui.split("fn checked", 1)[0]))
    grid = (shell / "ui/toolbar/grid.rs").read_text("utf8")
    toolbar = (shell / "ui/toolbar.rs").read_text("utf8")
    fixed = set(re.findall(r'"([^"]+)"', block(grid, "FIXED")))
    ids = []
    pattern = r'\s*\(\s*"[^"]+"\s*,\s*Control::(\w+)(?:\("([^"]+)"\))?\s*,?\s*\)\s*,?'
    for variant, arg in records(block(toolbar, "TOOLBAR"), pattern):
        key = arg if variant in ("Panel", "Shortcut") else mapping.get(variant)
        if not key:
            raise ValueError(f"Unknown control {variant}")
        if key not in fixed:
            ids.append(key)
    extra = r'\s*\(\s*"([^"]+)"\s*,\s*"[^"]+"\s*,\s*Extra::\w+\s*,?\s*\)\s*,?'
    ids.extend(key for key, in records(block(grid, "EXTRA"), extra))
    if not ids or len(ids) != len(set(ids)):
        raise ValueError("Empty or duplicate native registry")
    return ids


def pages(ids):
    return [ids[i:i + SIZE] for i in range(0, len(ids), SIZE)]


def atomic(path, data):
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        tmp.write(data)
    scratch = Path(tmp.name)
    try:
        scratch.replace(path)
    finally:
        scratch.unlink(missing_ok=True)


def digest(raw):
    return hashlib.sha256(raw).hexdigest() if raw is not None else None


def update(folder, page=None):
    target = folder / "preview-toolbar.json"
    backup = folder / ".preview-toolbar.pages.json"
    raw = target.read_bytes() if target.exists() else None
    if backup.exists():
        state = json.loads(backup.read_bytes())
        if digest(raw) not in state["allowed"]:
            raise ValueError("Toolbar changed externally. Backup retained.")
        original = base64.b64decode(state["original"], validate=True) if state["original"] is not None else None
    elif page is None:
        raise ValueError("No previous toolbar backup")
    else:
        original = raw
    if page is None:
        if original is None:
            target.unlink(missing_ok=True)
        else:
            atomic(target, original)
        backup.unlink()
        return
    new = (json.dumps(page, indent=2) + "\n").encode()
    state = {"original": None if original is None else base64.b64encode(original).decode(),
             "allowed": [digest(raw), digest(new)]}
    atomic(backup, json.dumps(state).encode())
    atomic(target, new)
    # Only the published page remains valid once both writes are complete.
    state["allowed"] = [digest(new)]
    atomic(backup, json.dumps(state).encode())


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dir", type=Path)
    actions = parser.add_mutually_exclusive_group()
    actions.add_argument("--page", type=int)
    actions.add_argument("--restore", action="store_true")
    args = parser.parse_args()
    if (args.restore or args.page is not None) and not args.dir:
        parser.error("Provide --dir for edits")
    try:
        if args.restore:
            update(args.dir)
            return
        groups = pages(registry())
        if args.page is None:
            print(json.dumps(groups, indent=2))
        elif 1 <= args.page <= len(groups):
            update(args.dir, groups[args.page - 1])
            print(json.dumps(groups[args.page - 1]))
        else:
            parser.error(f"Choose page 1 to {len(groups)}")
    except (OSError, ValueError, KeyError, IndexError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
