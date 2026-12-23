"""Install reviewed creature stat, attack and loot corrections into the staged world.

The facts live in creature_reference_corrections.json. Every change names the value it
replaces, so a changed upstream value stops the run instead of being overwritten.
Re-running on an already corrected package changes nothing.
"""

from __future__ import annotations

import copy
import json
from pathlib import Path

FACTS = "tools/content-migration/creature_reference_corrections.json"


def load_facts(repo_root: Path) -> dict | None:
    path = repo_root / FACTS
    return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None


def correct_races(repo_root: Path, records: list) -> None:
    """Override reviewed blood races in creature-races.json rows."""
    races = (load_facts(repo_root) or {}).get("races", {})
    for record in records:
        race = races.get(record["creature"]["key"])
        if race:
            record["race"] = race


def _step(value, part):
    if isinstance(part, dict):
        matches = [row for row in value if row["ability"]["key"] == part["ability"]]
        if len(matches) != 1:
            raise ValueError(f"expected one behaviour entry for {part['ability']}")
        return matches[0]
    return value.get(part)


def _set(profile: dict, path: list, before, after, where: str) -> None:
    if not path:
        if profile == after:
            return
        if profile != before:
            raise ValueError(f"{where}: unexpected current profile")
        profile.clear()
        profile.update(after)
        return
    parent = profile
    for part in path[:-1]:
        parent = _step(parent, part)
    current = parent.get(path[-1])
    if current == after:
        return
    if current != before:
        raise ValueError(f"{where} {path}: expected {before!r}, found {current!r}")
    parent[path[-1]] = after


def _append(profile: dict, change: dict) -> None:
    rows = profile.setdefault(change["path"][0], [])
    if change["value"] not in rows:
        rows.append(change["value"])
        if change["path"][0] == "abilities":
            # The project validator wants the references sorted; attack slots keep
            # their order because source callback owners use them by index.
            rows.sort(key=lambda ref: (ref["family"], ref["key"], ref["revision"]))


def _link_loot(creature: dict, added: list) -> None:
    """Point a creature without a loot table at the Loot record added for it."""
    loot, = (r["identity"] for r in added if r["identity"]["family"] == "Loot")
    if creature.get("loot") not in (None, loot):
        raise ValueError(f"{creature['identity']['key']}: already has a loot table")
    creature["loot"] = loot


def _entry(item: str, row: list) -> dict:
    low, high, ppm = row
    return {
        "item": {"family": "Item", "key": item, "revision": "definition-r1"},
        "min_count": low,
        "max_count": high,
        "probability_ppm": ppm,
    }


def _values(entries: list) -> list:
    return sorted(
        [e["min_count"], e["max_count"], e["probability_ppm"]] for e in entries
    )


def _occurrences(entries: list) -> list:
    """Name each entry by its item and how many entries of that item precede it."""
    seen: dict = {}
    names = []
    for entry in entries:
        item = entry["item"]["key"]
        names.append((item, seen.get(item, 0)))
        seen[item] = seen.get(item, 0) + 1
    return names


def _replace_entries(record: dict, profiles: dict, entries: list) -> None:
    """Replace the entries and keep the per-entry loot details beside their items."""
    details = profiles.get(("Loot", record["identity"]["key"]))
    if details is not None:
        kept = dict(
            zip(_occurrences(record["entries"]), details["entries"], strict=True)
        )
        details["entries"] = [
            kept.get(name, {"skip_later_same_item_after_success": False})
            for name in _occurrences(entries)
        ]
    record["entries"] = entries


def _loot_record(records: dict, profiles: dict, creature: str) -> dict:
    return records[("Loot", records[("Creature", creature)]["loot"]["key"])]


def apply(reference: dict, declarations: dict, facts: dict) -> None:
    records = {
        (r["identity"]["family"], r["identity"]["key"]): r for r in reference["records"]
    }
    profiles = {
        (p["target"]["family"], p["target"]["key"]): p["data"]["profile"]
        for p in declarations["authoring_profiles"]
    }
    for added in facts["add"]:
        for record in added["records"]:
            key = (record["identity"]["family"], record["identity"]["key"])
            if key not in records:
                reference["records"].append(record)
                records[key] = record
        for declared in added["profiles"]:
            key = (declared["target"]["family"], declared["target"]["key"])
            if key not in profiles:
                declarations["authoring_profiles"].append(declared)
                profiles[key] = declared["data"]["profile"]
        if "loot_for" in added:
            _link_loot(records[("Creature", added["loot_for"])], added["records"])
    for change in facts["set"]:
        key = tuple(change["target"])
        _set(
            profiles[key],
            change["path"],
            change["before"],
            change["after"],
            key[1],
        )
    for change in facts["append"]:
        _append(profiles[tuple(change["target"])], change)
    for change in facts["loot"]:
        record = _loot_record(records, profiles, change["creature"])
        item = change["item"]
        found = [e for e in record["entries"] if e["item"]["key"] == item]
        current = _values(found)
        if current == sorted(change["after"]):
            continue
        if current != sorted(change["before"]):
            raise ValueError(f"{change['creature']} {item}: unexpected loot {current}")
        position = (
            record["entries"].index(found[0]) if found else len(record["entries"])
        )
        kept = [e for e in record["entries"] if e["item"]["key"] != item]
        kept[position:position] = [_entry(item, row) for row in change["after"]]
        _replace_entries(record, profiles, kept)
    for table in facts["loot_tables"]:
        record = _loot_record(records, profiles, table["creature"])
        current = [
            [e["item"]["key"], e["min_count"], e["max_count"], e["probability_ppm"]]
            for e in record["entries"]
        ]
        name = lambda row: [f"oteryn:item.tibia.i{row[0]}", *row[1:]]
        after = [name(row) for row in table["after"]]
        if current == after:
            continue
        if current != [name(row) for row in table["before"]]:
            raise ValueError(f"{table['creature']}: unexpected loot table")
        _replace_entries(
            record, profiles, [_entry(row[0], row[1:]) for row in after]
        )


def corrected(records: list, profiles: list, facts: dict | None) -> tuple:
    """Return copies of a pinned source cohort with the corrections of its own rows."""
    records, profiles = copy.deepcopy((records, profiles))
    if facts is None:
        return records, profiles
    creatures = {
        r["identity"]["key"] for r in records if r["identity"]["family"] == "Creature"
    }
    targets = {(p["target"]["family"], p["target"]["key"]) for p in profiles}
    own = {
        "add": [],
        **{k: [c for c in facts[k] if tuple(c["target"]) in targets]
           for k in ("set", "append")},
        **{k: [c for c in facts[k] if c["creature"] in creatures]
           for k in ("loot", "loot_tables")},
    }
    apply({"records": records}, {"authoring_profiles": profiles}, own)
    return records, profiles


def _same_resistances(left: list | None, right: list | None) -> bool:
    """Compare resistances; the native provider may omit the zero rows."""
    rows = lambda value: [r for r in value or [] if r["percent"]["numerator"]]
    return rows(left) == rows(right)


def install_native(repo_root: Path, creatures: dict) -> None:
    """Apply the Creature and Behavior corrections to the native provider rows.

    The provider keeps its own Creature and Behavior bodies. Its Ability, Effect and
    Formula bodies are copied from the corrected world afterwards.
    """
    facts = load_facts(repo_root)
    if facts is None:
        return
    profiles = {
        (body["target"]["family"], body["target"]["key"]): body["data"]["profile"]
        for row in creatures["records"]
        for body in (row["profile"], row.get("behavior"))
        if body
    }
    for change in facts["set"]:
        key = tuple(change["target"])
        profile = profiles.get(key)
        if profile is None:
            continue
        before = change["before"]
        if change["path"] == ["resistances"]:
            current = profile.get("resistances")
            if _same_resistances(current, before):
                before = current
        _set(profile, change["path"], before, change["after"], key[1])
    for change in facts["append"]:
        profile = profiles.get(tuple(change["target"]))
        if profile is not None:
            _append(profile, change)


def corrected_schedule(schedule: dict, creature: str, group: str, facts: dict | None) -> dict:
    """Return a pinned schedule slot with the corrections of its own chance and interval."""
    schedule = copy.deepcopy(schedule)
    behavior = creature.replace("oteryn:creature.", "oteryn:behavior.creature.", 1)
    slot = [group, {"ability": schedule["ability"]["key"]}]
    for change in (facts or {}).get("set", []):
        if change["target"] == ["Behavior", behavior] and change["path"][:2] == slot:
            _set(schedule, change["path"][2:], change["before"], change["after"], behavior)
    return schedule


def added_attacks(facts: dict | None) -> list:
    """List the attack slots that the corrections add to existing behaviours."""
    return [
        change["value"]
        for change in (facts or {}).get("append", [])
        if change["target"][0] == "Behavior" and change["path"] == ["attacks"]
    ]


def install(repo_root: Path, package: Path) -> None:
    facts = load_facts(repo_root)
    if facts is None:
        return
    paths = [
        package / "definitions" / n for n in ("reference.json", "declarations.json")
    ]
    reference, declarations = (json.loads(p.read_bytes()) for p in paths)
    apply(reference, declarations, facts)
    for path, value in zip(paths, (reference, declarations)):
        path.write_text(
            json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n",
            encoding="utf-8",
        )
