"""Compare keyed content in two Git snapshots without touching the checkout."""

import argparse
import json
import subprocess
from fnmatch import fnmatchcase

# Paths relative to content/. Indexes generally pin shards, not gameplay values.
KINDS = {
    "items": (
        "items/definitions/items-*.json",
        "items/definitions/spell-native-profiles.json",
    ),
    "creatures": (
        "creatures/definitions/creatures-*.json",
        "creatures/definitions/spell-native-profiles.json",
    ),
    "loot": ("loot/loot-*.json",),
    "spells": (
        "abilities/definitions/abilities-*.json",
        "abilities/effects/effects-*.json",
        "abilities/formulas/formulas-*.json",
        "abilities/*/player-spell*.json",
    ),
    "npc-shops": (
        "services/trade/trade-*.json",
        "npcs/regional-trade.json",
        "npcs/event-trade.json",
        "npcs/farmine-quest-shops.json",
    ),
    "npc-dialogue": (
        "dialogues/*.json",
        "npcs/regional-dialogue.json",
        "npcs/six-region-talk.json",
    ),
    "quests": (
        "quests/definitions/quests-*.json",
        "quests/journals/*.json",
        "quests/authored-bindings/*.json",
        "quests/missions/quest-state.json",
    ),
    "callbacks": ("quests/*callbacks.json", "quests/*-callbacks/*.json"),
    "spawns": ("world/spawns/spawns-*.json",),
    "map-regions": (
        "world/areas/regions/areas-*.json",
        "world/placements/index.json",
        "world/placements/region-*.b3",
    ),
}


def git(*args):
    return subprocess.check_output(["git", *args], stderr=subprocess.PIPE)


def snapshot(ref, kinds):
    commit = (
        git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}")
        .decode()
        .strip()
    )
    files = {kind: {} for kind in kinds}
    for entry in git("ls-tree", "--full-tree", "-rz", commit, "--", "content").split(
        b"\0"
    ):
        if not entry:
            continue
        meta, path = entry.decode().split("\t", 1)
        path = path.removeprefix("content/")
        for kind in kinds:
            if any(fnmatchcase(path, pattern) for pattern in KINDS[kind]):
                files[kind][path] = meta.split()[2]
                break
    return files


def rows(path, data):
    if isinstance(data, list):
        for row in data:
            if isinstance(row, dict) and "key" in row:
                yield row["key"], row
        return
    if path == "npcs/event-trade.json":
        for key, offers in data.items():
            yield key, {"offers": offers}
        return
    for key, service in data.get("services", {}).items():
        yield key, {"regional": service}
    for key, contact in data.get("contacts", {}).items():
        yield key, {path: contact}
    npcs = data.get("npcs", [])
    if isinstance(npcs, dict):
        for key, npc in npcs.items():
            yield key, {path: npc}
    else:
        for npc in npcs:
            yield npc.get("npc") or npc["key"], {path: npc}
    for row in data.get("rules", []):
        yield row["key"], row
    for row in data.get("selections", []):
        yield row["selected"]["key"], {"selection": row}
    for row in data.get("records", []):
        if row.get("native_binding") == "SOURCE_ONLY":
            continue
        if "production_definition" in row:
            yield row["production_definition"]["production_key"], {"native": row}
        elif path == "creatures/definitions/spell-native-profiles.json":
            yield row["profile"]["target"]["key"], {"native": row}
        else:
            body = row.get("definition", row.get("declaration", row))
            yield body["identity"]["key"], row
    for row in data.get("bundles", []):
        yield row["bundle"]["spell"]["identity"]["key"], row
    for row in data.get("areas", []):
        yield row["identity"]["key"], row
    for row in data.get("regions", []):
        yield row["path"], row
    for row in data.get("shops", []):
        yield row["service"], row
    for row in data.get("quests", []):
        section = "state" if path.endswith("quest-state.json") else "binding"
        yield row["quest"], {section: row}
    for row in data.get("journals", []):
        yield row["key"], {"journal": row}
    for row in data.get("callbacks", []):
        yield row["key"], row


def records(files):
    result = {}
    # Merge companion profiles and journals before comparing across shard boundaries.
    for path, blob in files.items():
        if path.endswith(".b3"):
            result.setdefault("content/" + path, {})["blob"] = blob
            continue
        try:
            data = json.loads(git("show", blob))
            for key, fields in rows(path, data):
                current = result.setdefault(key, {})
                if current.keys() & fields.keys() and current != fields:
                    # Some quest routes share a callback key across source files.
                    current.setdefault("variants", {})[path] = fields
                else:
                    current.update(fields)
        except (ValueError, KeyError, TypeError, AttributeError) as error:
            raise ValueError(f"content/{path}: {error}") from error
    return result


MISSING = object()


def changes(old, new, path=""):
    if isinstance(old, dict) and isinstance(new, dict):
        for name in sorted(old.keys() | new.keys()):
            field = f"{path}.{name}" if path else name
            if not name.isidentifier():
                field = f"{path}[{json.dumps(name)}]"
            yield from changes(
                old.get(name, MISSING),
                new.get(name, MISSING),
                field,
            )
    elif isinstance(old, list) and isinstance(new, list):
        for i in range(max(len(old), len(new))):
            yield from changes(
                old[i] if i < len(old) else MISSING,
                new[i] if i < len(new) else MISSING,
                f"{path}[{i}]",
            )
    elif type(old) is not type(new) or old != new:
        yield (
            path,
            {
                side: value
                for side, value in (("old", old), ("new", new))
                if value is not MISSING
            },
        )


def compare(before, after, limit):
    added = sorted(after.keys() - before.keys())
    removed = sorted(before.keys() - after.keys())
    changed = {}
    for key in sorted(before.keys() & after.keys()):
        fields = dict(changes(before[key], after[key]))
        if fields:
            changed[key] = fields
            if len(changed) == limit:
                break
    return {"added": added[:limit], "removed": removed[:limit], "changed": changed}


def display(pair, side):
    return (
        json.dumps(pair[side], sort_keys=True, ensure_ascii=False)
        if side in pair
        else "<missing>"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old")
    parser.add_argument("new", nargs="?", default="HEAD")
    parser.add_argument("--kind", choices=KINDS, action="append")
    parser.add_argument("--json", action="store_true")
    parser.add_argument(
        "--limit", type=int, help="maximum keys per kind and change category"
    )
    args = parser.parse_args()
    if args.limit is not None and args.limit < 1:
        parser.error("--limit must be positive")
    kinds = [k for k in KINDS if not args.kind or k in args.kind]
    try:
        old, new = (snapshot(ref, kinds) for ref in (args.old, args.new))
        report = {}
        for kind in kinds:
            if old[kind] == new[kind]:
                report[kind] = compare({}, {}, args.limit)
            else:
                report[kind] = compare(
                    records(old[kind]), records(new[kind]), args.limit
                )
    except subprocess.CalledProcessError as error:
        parser.error(error.stderr.decode(errors="replace").strip())
    except ValueError as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, sort_keys=True, ensure_ascii=False))
        return
    for kind, group in report.items():
        print(kind)
        for sign, category in [("+", "added"), ("-", "removed")]:
            for key in group[category]:
                print(f"  {sign} {key}")
        for key, fields in group["changed"].items():
            print(f"  ~ {key}")
            for name, pair in fields.items():
                print(f"    {name}: {display(pair, 'old')} -> {display(pair, 'new')}")


if __name__ == "__main__":
    try:
        main()
    except BrokenPipeError:
        pass
