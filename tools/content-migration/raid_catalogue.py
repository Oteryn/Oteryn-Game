#!/usr/bin/env python3
"""RAIDS-GLOBAL: reconcile pinned raid sources, staged evidence and native map bindings.

The staged apply-plan is checked byte for byte before any write. Crystal is the
primary executable source. The archived wiki identities and unresolved observations
remain in the catalogue; a missing binding or rule is an inactive reason, never a
replacement coordinate, creature, schedule or broadcast. Run `content --check` for
the focused validator; `content` also registers the family in the content manifests.
"""

from __future__ import annotations

import argparse
import copy
import datetime
import hashlib
import json
import re
import sys
from pathlib import Path

if sys.flags.isolated:
    # Allow the repository-local helpers when invoked as python3 -I.
    sys.path.insert(0, str(Path(__file__).resolve().parent))

import feroxa_raid
import salgadora_raid
import seasonal_raids
from raid_catalogue_source import (
    APPLY_PLAN,
    CAPTURE,
    CAPTURE_SCHEMA,
    CATALOGUE,
    CRYSTAL_COMPATIBILITY_RAIDS,
    CRYSTAL_FIRING_DECISIONS,
    EVIDENCE,
    EVIDENCE_DIR,
    FAMILY,
    FRAME,
    GLOBAL_RAID_HOLDS,
    INDEX,
    OLD_WIDOW,
    PLACEMENTS,
    REGISTRY,
    REPOSITORY,
    REVISION,
    ROOT,
    SCHEMA,
    apply_global_timeline,
    area_anchor,
    bind_area,
    citation,
    creature_catalogue,
    encoded,
    load,
    normalized_messages,
    qualify,
    raid_kind,
    reconcile_global,
    rectangle,
    slug,
    source_bosses,
    verified_apply_plan,
    verified_sources,
    wiki_links,
    wiki_milliseconds,
    xml,
    xml_variant,
)

# Keep the source helpers available to the catalogue validators and tests.
__all__ = [
    "APPLY_PLAN",
    "CAPTURE_SCHEMA",
    "FAMILY",
    "FRAME",
    "PLACEMENTS",
    "REGISTRY",
    "REPOSITORY",
    "REVISION",
    "apply_global_timeline",
    "bind_area",
    "raid_kind",
    "rectangle",
    "xml",
]


def lua_flower(source: dict, placements: dict) -> dict:
    text = source["text"]
    amount = re.search(r"local DRYADS_PER_WAVE = (\d+)", text)
    interval = re.search(r"local WAVE_INTERVAL = (\d+) \* 60 \* 1000", text)
    pattern = (
        r'message = "([^\"]+)",\s*from = \{ x = (\d+), y = (\d+), z = (\d+) \},'
        r"\s*to = \{ x = (\d+), y = (\d+), z = (\d+) \}"
    )
    matches = list(re.finditer(pattern, text))
    if amount is None or interval is None or len(matches) != 4:
        raise ValueError("RAID_FLOWER_SOURCE_SHAPE")
    areas = []
    for match in matches:
        area = {
            "from": dict(zip(("x", "y", "floor"), map(int, match.groups()[1:4]), strict=True)),
            "to": dict(zip(("x", "y", "floor"), map(int, match.groups()[4:7]), strict=True)),
        }
        bind_area(area, placements)
        areas.append(
            {
                "message": match.group(1),
                "kind": "advance",
                "area": area,
                "source": citation(source, text.count("\n", 0, match.start()) + 1),
            }
        )
    return {
        "requested_per_wave": int(amount.group(1)),
        "shared_attempt_budget": int(amount.group(1)) * 10,
        "interval_ms": int(interval.group(1)) * 60_000,
        "month": 6,
        "start": "startup",
        "repeat": "indefinite_four_area_cycle",
        "areas": areas,
        "creature": "oteryn:creature.dryad",
        "sources": [citation(source, 1), citation(source, 28), citation(source, 49)],
    }


def calendar_schedule(observation: dict) -> dict:
    # Inclusive World reset dates: the source end server-save belongs to the next
    # inactive reset date. Null times/frequency remain unknown, not midnight.
    result = {"kind": "calendar", "window": None, "interval_ms": None, "observations": observation}
    windows = {
        "October 31": (10, 31, 10, 31),
        "October 31 server save": (10, 31, 11, 2),
        "December 20 server save": (12, 20, 12, 27),
        "April 1 server save": (4, 1, 4, 14),
        "June": (6, 1, 6, 30),
    }
    label = observation.get("start", observation.get("date", observation.get("season")))
    if label in windows:
        result["window"] = dict(
            zip(("start_month", "start_day", "end_month", "end_day"), windows[label], strict=True)
        )
    if "interval_hours" in observation:
        result["interval_ms"] = observation["interval_hours"] * 3_600_000
    return result


HALLOWEEN_HARE = "oteryn:raid.kazordoon_raids.the_halloween_hare"

# Terrain cells from the archived Mapper Coords (region * 256 + cell offset).
# Pumpkin's creature page gives three alternatives for the four-hour firing.
HALLOWEEN = {
    HALLOWEEN_HARE: (
        24 * 3_600_000,
        [(32624, 32018, 7)],
        "wiki:20165:1135570",
    ),
    "oteryn:raid.northern_darama_raids.the_mutated_pumpkin": (
        4 * 3_600_000,
        [(33115, 32398, 7), (33095, 32381, 7), (33092, 32418, 7)],
        "wiki:29889:1139122",
    ),
}


def halloween_variant(record: dict, facts: dict) -> None:
    interval, cells, cell_ref = HALLOWEEN[record["key"]]
    (name,) = facts["creatures"]["value"]
    observation = facts["schedule"]["value"]
    timeline = facts["broadcast_timeline"]["value"]
    if any(
        wiki_milliseconds(event["offset"]) != index * interval
        or event["message"] != timeline[0]["message"]
        for index, event in enumerate(timeline)
    ):
        raise ValueError("HALLOWEEN_ARCHIVE_TIMELINE")
    schedule = calendar_schedule(observation)
    if not schedule["window"] or (schedule["interval_ms"] or interval) != interval:
        raise ValueError("HALLOWEEN_ARCHIVE_SCHEDULE")
    if record["key"] == HALLOWEEN_HARE:
        (wave_observation,) = facts["wave_count_observations"]["value"]
        if "right after the server save on October 31 in a single wave" not in wave_observation:
            raise ValueError("HALLOWEEN_HARE_ARCHIVE_ANCHOR")
        # Wiki 20165:1135570 describes the observed raid. Crystal's 16:00
        # scheduler request has no corresponding executable raid.
        schedule["kind"] = "post_save"
        del schedule["interval_ms"]
        reasons = []
    else:
        # Wiki 20158:1135815 starts at World opening. SaveInterval opens
        # its first slot on the first scheduler poll after the save.
        schedule.update(kind="save_interval", interval_ms=interval)
        reasons = []
    record.update(
        schedule=schedule,
        end={"kind": "until_reset", "despawn_after_ms": None},
        inactive_reasons=reasons,
        variants=[],
    )
    message_source = {
        "evidence": "TIBIAWIKI_STRUCTURED",
        **facts["broadcast_timeline"]["sources"][0],
    }
    location_source = {
        "evidence": "TIBIAWIKI_STRUCTURED",
        "source": cell_ref,
        "selector": "Mapper Coords",
    }
    for x, y, floor in cells:
        cell = {"x": x, "y": y, "floor": floor}
        area = {"from": dict(cell), "to": dict(cell)}
        record["variants"].append(
            {
                "key": area_anchor(area),
                "announcements": [
                    {
                        "delay_ms": 0,
                        "text": timeline[0]["message"],
                        "kind": "advance",
                        "source": message_source,
                    }
                ],
                "unresolved": [],
                "waves": [
                    {
                        "delay_ms": 0,
                        "entries": [
                            {
                                "creature": "oteryn:creature." + slug(name),
                                "source_name": name,
                                "amount": {"min": 1, "max": 1},
                                "area_anchor": area_anchor(area),
                                "area": area,
                                "boss": name in record["boss_names"],
                                "spawn_mode": "single",
                                "source": location_source,
                            }
                        ],
                    }
                ],
            }
        )


def lua_sugar(source: dict, creatures: dict[str, bool]) -> dict:
    text = source["text"]
    bounds = re.findall(r"Position\((\d+),\s*(\d+),\s*(\d+)\)", text)
    if len(bounds) != 2:
        raise ValueError("RAID_SUGAR_AREA")
    area = {
        end: dict(zip(("x", "y", "floor"), map(int, point), strict=True))
        for end, point in zip(("from", "to"), bounds, strict=True)
    }

    def number(name):
        match = re.search(rf"\b{name}\s*=\s*([\d.]+)", text)
        if not match:
            raise ValueError("RAID_SUGAR_CONFIG:" + name)
        return match.group(1)

    from decimal import Decimal

    days = re.search(r"allowedDays\s*=\s*\{([^}]+)\}", text)
    timeout = re.search(r'autoAdvance\("(\d+)h"\)', text)
    if days is None or timeout is None:
        raise ValueError("RAID_SUGAR_SCHEDULE")
    weekdays = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
    schedule = {
        "kind": "lua",
        "allowed_weekdays": [
            weekdays.index(day) + 1 for day in re.findall(r'"([^\"]+)"', days.group(1))
        ],
        "min_active_players": int(number("minActivePlayers")),
        "check_interval_ms": 60_000,
        "active_idle_ms": 300_000,
        "checks_per_day": 1380,
        "min_gap_ms": 0,
        "max_checks_per_day": None,
        "initial_chance_milli_percent": int(Decimal(number("initialChance")) * 1000),
        "target_chance_per_day_milli_percent": int(Decimal(number("targetChancePerDay")) * 1000),
        "max_chance_per_check_milli_percent": int(Decimal(number("maxChancePerCheck")) * 1000),
    }
    creature = "oteryn:creature.sugar_mommy"
    return {
        "key": "raid:candia.sugarmommy",
        "name": "Sugar Mommy",
        "wiki_area": "Candia",
        "wiki_sources": [],
        "schedule": schedule,
        "variant_group": None,
        "inactive_reasons": [],
        "end": {
            "kind": "boss_death_or_timeout",
            "despawn_after_ms": int(timeout.group(1)) * 3_600_000,
        },
        "sources": [citation(source, 1)],
        "wiki_records": [],
        "variants": [
            {
                "key": "candia.sugarmommy",
                "announcements": [],
                "unresolved": [],
                "sources": [citation(source, 1)],
                "waves": [
                    {
                        "delay_ms": 0,
                        "raw_delay_ms": 0,
                        "entries": [
                            {
                                "creature": creature,
                                "source_name": "Sugar Mommy",
                                "amount": {"min": 1, "max": 1},
                                "area_anchor": area_anchor(area),
                                "area": area,
                                "spawn_mode": "zone",
                                "boss": True,
                                "source": citation(source, 14),
                            }
                        ],
                    }
                ],
            }
        ],
    }


def xml_schedule(node: dict, ordinal: int) -> dict:
    attrs = node["attributes"]
    return {
        "kind": "legacy_xml",
        "interval_s": int(attrs["interval2"]) * 60,
        "margin_ms": int(attrs.get("margin", 0)) * 60_000,
        "repeat": attrs.get("repeat", "false").lower() in {"true", "1", "yes"},
        "source_order": ordinal,
    }


def old_widow_schedule(record: dict) -> None:
    # Canary registers this same Plains of Havoc boss and fixed boss cell.
    # Crystal's custom-map registry points to an XML that spawns Ferumbras.
    for path, line, sha256 in (
        (
            "data-otservbr-global/scripts/raids/bosses/the_old_widow.lua",
            4,
            "321e2d2c9e8ffad9e43811ebdfb20cabf5ddc6314876d6b44a9451364c06f273",
        ),
        (
            "data/libs/systems/raids.lua",
            12,
            "a8d60451df573ea3a69b63f5cefb3a862b233a2c261fee3cc557e2e9eb6a3be8",
        ),
    ):
        record["sources"].append(
            {
                "repository": "opentibiabr/canary",
                "revision": "47dfd51f45280a59a1d3e50ba7edd573d7234446",
                "path": path,
                "line": line,
                "sha256": sha256,
                "evidence": "OTS_HYPOTHESIS_ONLY",
            }
        )
    record["schedule"] = {
        "kind": "lua",
        "allowed_weekdays": list(range(1, 8)),
        "min_active_players": 3,
        "check_interval_ms": 60_000,
        "active_idle_ms": 300_000,
        "checks_per_day": 23 * 60,
        "min_gap_ms": 0,
        "max_checks_per_day": None,
        "initial_chance_milli_percent": 20,
        "target_chance_per_day_milli_percent": 20,
        "max_chance_per_check_milli_percent": 800,
    }
    record["end"] = {
        "kind": "despawn_after",
        "despawn_after_ms": 24 * 60 * 60 * 1000,
    }
    record["end_source"] = (
        "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:"
        "data-otservbr-global/scripts/raids/bosses/the_old_widow.lua:28-36"
    )


def build_records(
    sources: dict[str, dict],
    evidence: dict,
    reconciliation: dict,
    creatures: dict[str, bool],
    placements: dict,
    root: Path = ROOT,
) -> list[dict]:
    wiki = {r["key"]: r for r in evidence["records"]}
    wiki_bosses = {slug(name) for r in wiki.values() for name in r["facts"]["boss"]["value"]}
    donor_bosses = source_bosses(sources)
    variants = {
        path: xml_variant(source, creatures, wiki_bosses, donor_bosses)
        for path, source in sources.items()
        if path.startswith("data-global/raids/") and path.endswith(".xml") and path != REGISTRY
    }
    matched, candidates = set(), {}
    definitions = reconciliation["source_raid_definitions"]
    for match in reconciliation["records"]:
        if match["identification_basis"] != "FULL_BROADCAST_SET":
            continue
        for index in match["source_indexes"]:
            source = definitions[index]["source"]
            if source["repository"] == REPOSITORY and source["path"].startswith("data-global/"):
                candidates.setdefault(source["path"], []).append(match["key"])
    # Join unique exact named bosses so a conflicting donor definition cannot
    # evade its Global evidence by appearing as a separate, apparently complete
    # raid. This join identifies the subject, not proof of its wave composition.
    boss_identities, boss_definitions = {}, {}
    for key, observed in wiki.items():
        for name in observed["facts"]["boss"]["value"]:
            boss_identities.setdefault(slug(name), set()).add(key)
    for path, variant in variants.items():
        for wave in variant["waves"]:
            for entry in wave["entries"]:
                boss_definitions.setdefault(slug(entry["source_name"]), set()).add(path)
    exact_boss = {}
    for boss, identities in boss_identities.items():
        paths = boss_definitions.get(boss, set())
        if len(identities) == len(paths) == 1:
            path, identity = next(iter(paths)), next(iter(identities))
            exact_boss.setdefault(path, set()).add(identity)
            candidates.setdefault(path, []).append(identity)
    # The prompt expressly preserves the already admitted Badger identity.
    badger = "oteryn:raid.ab_dendriel_raids.badger_raid_in_ab_dendriel"
    if badger in wiki:
        candidates["data-global/raids/abdendriel/badgers.xml"] = [badger]
    registered = {
        "data-global/raids/" + row["attributes"]["file"]: (i, row)
        for i, row in enumerate(xml(sources[REGISTRY]["text"])["children"])
    }
    absent = set(registered) - sources.keys()
    if absent:
        raise ValueError("RAID_REGISTRY_MISSING_FILES:" + ",".join(sorted(absent)))
    records = []
    for path, source in sorted(sources.items()):
        if (
            not path.startswith("data-global/raids/")
            or not path.endswith(".xml")
            or path == REGISTRY
        ):
            continue
        variant = variants[path]
        messages = normalized_messages([a["text"] for a in variant["announcements"]])
        identities = []
        for key in sorted(set(candidates.get(path, []))):
            known = normalized_messages(
                [v["message"] for v in wiki[key]["facts"]["broadcast_timeline"]["value"]]
            )
            if key == badger or key in exact_boss.get(path, set()) or (known and known <= messages):
                identities.append(key)
                matched.add(key)
        facts = wiki[identities[0]]["facts"] if identities else {}
        entry = registered.get(path)
        if entry:
            ordinal, node = entry
            attrs = node["attributes"]
            schedule = xml_schedule(node, ordinal)
            key = (
                "raid:badger"
                if path.endswith("/abdendriel/badgers.xml")
                else "raid:" + re.sub(r"[^a-zA-Z0-9:._/-]", "_", attrs["name"])
            )
            refs = [citation(source, 1), citation(sources[REGISTRY], node["line"])]
        else:
            key, schedule, refs = (
                "raid:"
                + path.removeprefix("data-global/raids/").removesuffix(".xml").replace("/", "."),
                {"kind": "unknown"},
                [citation(source, 1)],
            )
        stem = Path(path).stem
        group = re.sub(r"\d+$", "", stem) if re.search(r"\d+$", stem) else None
        record = {
            "key": key,
            "name": facts.get("name", {}).get(
                "value", entry[1]["attributes"]["name"] if entry else stem
            ),
            "wiki_area": facts.get("area", {}).get("value", ""),
            "boss_names": facts.get("boss", {}).get("value", []),
            "wiki_sources": sorted(
                {s for identity in identities for s in wiki_links(wiki[identity])}
            ),
            "wiki_records": identities,
            "sources": refs,
            "schedule": schedule,
            "variant_group": f"raid-group:{Path(path).parent.name}.{group}" if group else None,
            "variants": [variant],
            "end": {"kind": "until_reset", "despawn_after_ms": None},
            "inactive_reasons": [],
        }
        if key == "raid:edron.feroxa":
            # Crystal 9f5a72c data-global/lib/quests/grimvale.lua:46-48:
            # the spawned boss has twenty hours, independently of server save.
            # The retained Lua occurrence owns its absolute timeline and exact
            # boss position; the XML capture remains preserved as source evidence.
            record["variants"] = [feroxa_raid.variant(root, area_anchor)]
            record["requires_world_change"] = {"key": "grimvale", "variant": "full_moon"}
            record["end"] = {
                "kind": "boss_death_or_timeout",
                "despawn_after_ms": 20 * 60 * 60 * 1000,
            }
            record["end_source"] = (
                "crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data-global/lib/quests/grimvale.lua:46-48"
            )
        if key == "raid:edron.madmage":
            # Their Master's Voice owns the servant waves and the final mage.
            # Keep the XML as evidence without a second independent firing.
            record["wiki_sources"].append(
                "https://tibia.fandom.com/index.php?curid=55047&oldid=1110638"
            )
            record["inactive_reasons"].append("world_change_owned:their_masters_voice")
        if key == "raid:furyfate.furyosa":
            # Accepted EVENTS-WORLD-1 W6/W10:343permille entry availability also gates this raid.
            record["requires_world_change"] = {"key": "fury_gates", "variant": None}
            record["world_change_binding"] = (
                "EVENTS-WORLD-1 W6/W10; WORLD-SRC-1105 native activation"
            )
        for identity in identities:
            reconcile_global(record, wiki[identity])
        if key == "raid:darashia.thepalecount":
            # Northern Darama Raids: two boss floors, access four minutes after
            # the warning and ejection fifteen minutes after it. The retained
            # z14/z15 x128-y126 sectors bound the lair's connected floor tiles.
            # Its two source stairs are at x33001/x33002 on z12. Use the
            # adjacent unoccupied ground immediately north as the common exit.
            record["pale_count_lair"] = {
                "from": {"x": 32940, "y": 32406, "floor": 14},
                "to": {"x": 32982, "y": 32429, "floor": 15},
                "entrance": [
                    {"x": 33001, "y": 32432, "floor": 12},
                    {"x": 33002, "y": 32432, "floor": 12},
                ],
                "exit": {"x": 33001, "y": 32431, "floor": 12},
            }
            first = min(message["delay_ms"] for message in variant["announcements"])
            last_wave = max(wave["delay_ms"] for wave in variant["waves"])
            record["end"] = {
                "kind": "despawn_after", "despawn_after_ms": first + 900_000 - last_wave,
            }
            record["end_source"] = (
                "https://tibia.fandom.com/wiki/Northern_Darama_Raids#The_Pale_Count"
            )
        if key in CRYSTAL_COMPATIBILITY_RAIDS:
            record["compatibility_decision"] = (
                "g2-raida: Crystal XML program and registry clock selected; Global observations retained"
            )
        decision = CRYSTAL_FIRING_DECISIONS.get(key)
        if decision in record["inactive_reasons"]:
            record["inactive_reasons"].remove(decision)
            record["compatibility_decision"] = (
                f"Retain Crystal XML events for this firing recipe; reviewed {decision}"
            )
        if key == OLD_WIDOW:
            old_widow_schedule(record)
        if key in GLOBAL_RAID_HOLDS:
            record["inactive_reasons"].append(GLOBAL_RAID_HOLDS[key])
        if key == "raid:roshamuul.gaz_haragoth":
            # The donors agree on the prison wave, its messages and its odds.
            # Global identifies Dreamcatcher Hill as the pre-defeat location.
            # Keep the observed Global timeline on the evidence record.
            record["inactive_reasons"].remove(
                "global_broadcast_sequence_conflict:oteryn:raid.roshamuul_raids.gaz_haragoth"
            )
            opening = copy.deepcopy(record)
            opening["key"] += "_opening"
            opening["name"] += " (Dreamcatcher Hill)"
            opening["defeat_gate"] = {"phase": "before_first_defeat"}
            source = "https://www.tibiawiki.com.br/index.php?oldid=420666"
            opening["compatibility_decision"] = (
                "Spawn at Dreamcatcher Hill once after each reset until the first defeat. " + source
            )
            first_variant = opening["variants"][0]
            first_variant["announcements"] = []
            first_wave = first_variant["waves"][0]
            first_wave["delay_ms"] = 0
            hill = {"x": 33630, "y": 32371, "floor": 5}
            entry = first_wave["entries"][0]
            entry["area"] = {"from": hill, "to": hill}
            entry["area_anchor"] = area_anchor(entry["area"])
            qualify(opening, creatures, placements)
            records.append(opening)
            record["defeat_gate"] = {
                "phase": "after_first_defeat", "opening_raid": opening["key"]
            }
            record["compatibility_decision"] = (
                "Crystal prison tile, announcements, 86400 second mean and 720 minute margin."
            )
        qualify(record, creatures, placements)
        records.append(record)
    for key, observed in sorted(wiki.items()):
        if key in matched:
            continue
        facts = observed["facts"]
        observation = facts["schedule"]["value"]
        calendar = isinstance(observation, dict) and any(
            k in observation for k in ("start", "date", "season")
        )
        record = {
            "key": key,
            "name": facts["name"]["value"],
            "wiki_area": facts["area"]["value"],
            "boss_names": facts["boss"]["value"],
            "wiki_records": [key],
            "wiki_sources": wiki_links(observed),
            "sources": [],
            "schedule": calendar_schedule(observation) if calendar else {"kind": "unknown"},
            "variants": [],
            "variant_group": None,
            "end": {"kind": "unknown", "despawn_after_ms": None},
            "inactive_reasons": [
                "wiki_donor_identity_unresolved",
                "native_wave_area_unknown",
                "message_kind_or_timing_unresolved",
            ],
        }
        if calendar:
            record["inactive_reasons"].append("calendar_firing_rule_unresolved")
        if key in HALLOWEEN:
            halloween_variant(record, facts)
        if key in seasonal_raids.DAILY_KEYS:
            seasonal_raids.daily_record(root, record, facts, sources, citation)
        if key.endswith("dryad_invasion"):
            source = sources["data-global/scripts/raids/world_changes/flower_month.lua"]
            record["sources"] = [citation(source, 1)]
            record["donor_cycle"] = lua_flower(source, placements)
            record["inactive_reasons"].remove("native_wave_area_unknown")
            if any(not entry["area"]["regions"] for entry in record["donor_cycle"]["areas"]):
                record["inactive_reasons"].append("donor_flower_area_unbound")
            # WORLD-SRC owner2026-11-05 explicitly selects donor-following spawn admission.
            cycle = record["donor_cycle"]
            record["schedule"].update(
                interval_ms=cycle["interval_ms"] * len(cycle["areas"]), repeat=True
            )
            record["end"] = {"kind": "until_reset", "despawn_after_ms": None}
            announcements, waves = [], []
            for index, entry in enumerate(cycle["areas"]):
                delay = index * cycle["interval_ms"]
                announcements.append(
                    {
                        "delay_ms": delay,
                        "text": entry["message"],
                        "kind": "advance",
                        "source": entry["source"],
                    }
                )
                waves.append(
                    {
                        "delay_ms": delay,
                        "entries": [
                            {
                                "creature": cycle["creature"],
                                "source_name": "Dryad",
                                "amount": {
                                    "min": cycle["requested_per_wave"],
                                    "max": cycle["requested_per_wave"],
                                },
                                "area_anchor": area_anchor(entry["area"]),
                                "area": copy.deepcopy(entry["area"]),
                                "boss": False,
                                "spawn_mode": "shared_area",
                                "source": entry["source"],
                            }
                        ],
                    }
                )
            record["variants"] = [
                {
                    "key": "crystal:flower_month_cycle",
                    "announcements": announcements,
                    "waves": waves,
                    "unresolved": [],
                }
            ]
            record["inactive_reasons"] = [
                reason
                for reason in record["inactive_reasons"]
                if reason
                not in {
                    "wiki_donor_identity_unresolved",
                    "message_kind_or_timing_unresolved",
                    "calendar_firing_rule_unresolved",
                }
            ]
            record["compatibility_decision"] = (
                "WORLD-SRC-1105: owner-authorized Crystal Flower Month cycle; archived Global conflict retained"
            )
        qualify(record, creatures, placements)
        records.append(record)
    sugar = lua_sugar(sources["data-global/scripts/raids/bosses/sugar_mommy.lua"], creatures)
    sugar["sources"].append(citation(sources["data/libs/systems/raids.lua"], 90))
    qualify(sugar, creatures, placements)
    records.append(sugar)
    salgadora = salgadora_raid.record()
    qualify(salgadora, creatures, placements)
    records.append(salgadora)
    records.sort(key=lambda r: r["key"])
    if len({r["key"] for r in records}) != len(records):
        raise ValueError("RAID_DUPLICATE_KEY")
    return records


def iceberg_raid(placements, creatures, stampede):
    """Use the donor's Chakoya roster on the retained northern iceberg floor."""
    source = {
        "url": "https://www.tibiawiki.com.br/index.php?curid=36564&oldid=442219",
        "donor": "https://github.com/zimbadev/crystalserver/blob/"
                 "201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L20474",
    }
    area = {"from": {"x": 32609, "y": 32547, "floor": 6},
            "to": {"x": 32619, "y": 32557, "floor": 6}}
    waves = []
    for delay, species in [(2000, "windcaller"), (92000, "tribewarden"), (182000, "toolshaper")]:
        waves.append({"delay_ms": delay, "entries": [{
            "creature": "oteryn:creature.chakoya_" + species,
            "source_name": "Chakoya " + species.title(),
            "amount": {"min": 3, "max": 3},
            "area_anchor": area_anchor(area),
            "area": copy.deepcopy(area),
            "boss": False,
            "spawn_mode": "area",
            "source": source,
        }]})
    schedule = copy.deepcopy(stampede["schedule"])
    schedule["source_order"] = 65535  # After the pinned donor XML registry.
    record = {
        "key": "raid:porthope.chakoya_iceberg",
        "name": "porthope.chakoya_iceberg",
        "schedule": schedule,
        "end": {"kind": "despawn_after", "despawn_after_ms": schedule["margin_ms"]},
        "inactive_reasons": [],
        "variant_group": None,
        "sources": [source],
        "compatibility_decision": "Oteryn: Port Hope Stampede's schedule and six-hour margin "
                                  "supply the cadence and lifetime; Crystal's 90-second "
                                  "Chakoya respawn supplies the wave spacing.",
        "variants": [{"key": "oteryn:chakoya_iceberg", "announcements": [{
            "delay_ms": 1000,
            "kind": "advance",
            "text": "A Chakoya iceberg has washed ashore north of Port Hope.",
            "source": source,
        }], "waves": waves}],
    }
    qualify(record, creatures, placements)
    return record


def registered(project: dict, manifest: dict, lock: dict, count: int) -> tuple:
    project, manifest, lock = map(copy.deepcopy, (project, manifest, lock))
    if FAMILY not in project["migrated_families"]:
        project["migrated_families"].append(FAMILY)
    project["next_population_families"] = [
        f for f in project["next_population_families"] if f != FAMILY
    ]
    manifest["families"][FAMILY] = {"records": count, "index": INDEX}
    paths = {row["path"] for row in manifest["managed_files"]} | {INDEX, CATALOGUE, EVIDENCE}
    manifest["managed_files"] = [{"path": path} for path in sorted(paths)]
    lock["family_counts"][FAMILY] = count
    return project, manifest, lock


def bewitched_raid(root, creatures, placements):
    rule = load(root, "content/encounters/world-quests/bewitched-rounds.json")
    source = {"url": rule["raid"]["sources"][0],
              "basis": "Raid population and boss eligibility. Retained encounter area."}
    event = {"url": "https://www.tibiawiki.com.br/index.php?curid=3285&oldid=437123",
             "basis": "Oteryn encounter placement and population; source event and cadence"}
    # The whole witch cellar: the largest wave needs 36 tiles.
    area = {"from": {"x": 32768, "y": 32019, "floor": 8},
            "to": {"x": 32772, "y": 32029, "floor": 8}}

    def entry(creature, name, low, high, boss):
        return {"creature": creature, "source_name": name, "amount": {"min": low, "max": high},
                "area_anchor": area_anchor(area), "area": dict(area), "boss": boss,
                "spawn_mode": "area", "source": source}

    record = {
        "key": "oteryn:raid.bewitched", "name": "Bewitched", "kind": "calendar",
        "wiki_area": "Green Claw Swamp", "boss_names": ["Bane Lord"],
        "wiki_records": [], "wiki_sources": [], "sources": [event, source],
        "schedule": {"kind": "calendar", "repeat": True,
                     "window": {"start_month": rule["start_month"], "start_day": rule["start_day"],
                                "end_month": 6, "end_day": 25},
                     "interval_ms": rule["raid"]["interval_seconds"] * 1000, "source": source},
        "variants": [{"key": "oteryn:bewitched", "announcements": [
                          {"delay_ms": 0, "kind": "warning",
                           "text": "The swamp witches need new reagents for their brew!", "source": event}],
                      # The boss takes its tile before the wave can fill the cellar.
                      "waves": [{"delay_ms": 0, "entries": [
                          entry(rule["raid"]["boss"], "Bane Lord", 1, 1, True),
                          entry("oteryn:creature.bane_bringer", "Bane Bringer", 20, 35, False)]}],
                      "unresolved": []}],
        "variant_group": None,
        "end": {"kind": "despawn_after", "despawn_after_ms": rule["wave_seconds"] * 1000},
        "inactive_reasons": [],
    }
    qualify(record, creatures, placements)
    if not record["active"]:
        raise ValueError(f"Bewitched raid is unbound: {record['inactive_reasons']}")
    return record


def timed_hatch_records(root: Path, creatures: dict, placements: dict) -> list[dict]:
    """Lower the World-change owner's hatch sites through native raid placement."""
    path = "content/encounters/world-changes/owner-catalogue.json"
    raw = (root / path).read_bytes()
    source = {"policy": path, "sha256": hashlib.sha256(raw).hexdigest(),
              "evidence": "OTERYN_AUTHORED_POLICY"}
    result = []
    for event in json.loads(raw)["entries"]:
        hatch = event.get("binding", {}).get("timed_hatch")
        if hatch is None or event["status"] != "QUALIFIED":
            continue
        # The scheduler uses the authoritative season clock. The catalogue
        # calendar encodes the same date range with an inclusive end.
        last = datetime.date(2000, *hatch["end"]) - datetime.timedelta(days=1)
        for nest in hatch["nests"]:
            x, y, z = nest["position"]
            area = {"from": {"x": x - 2, "y": y - 2, "floor": z},
                    "to": {"x": x + 2, "y": y + 2, "floor": z}}
            creature_name = hatch["creature"].split(".")[-1].replace("_", " ").title()
            record = {
                "key": nest["raid"], "name": event["title"] + " nest",
                "wiki_area": "Public dragon nest", "boss_names": [],
                "wiki_records": [], "wiki_sources": event["source_refs"],
                "sources": [source], "variant_group": None, "inactive_reasons": [],
                "schedule": {"kind": "calendar", "interval_ms": hatch["delay_ms"],
                             "window": dict(zip(("start_month", "start_day", "end_month", "end_day"),
                                                (*hatch["start"], last.month, last.day), strict=True))},
                "end": {"kind": "despawn_after", "despawn_after_ms": hatch["lifetime_ms"]},
                "variants": [{"key": nest["raid"], "announcements": [],
                              "unresolved": [], "sources": [source], "waves": [{
                    "delay_ms": 0, "entries": [{
                        "creature": hatch["creature"], "source_name": creature_name,
                        "amount": {"min": 1, "max": 1}, "area": area,
                        "area_anchor": area_anchor(area), "spawn_mode": "area",
                        "boss": False, "source": source,
                    }],
                }]}],
            }
            qualify(record, creatures, placements)
            if not record["active"]:
                raise ValueError("TIMED_HATCH_UNBOUND:" + nest["raid"])
            result.append(record)
    return result


def open_zzaion_siege(root: Path, records: list[dict]) -> None:
    """The siege gate (siege-gate.json) binds the breach, so the raid runs on its Global clock."""
    gate = load(root, "content/encounters/raids/siege-gate.json")
    record = next(r for r in records if r["key"] == gate["raid"])
    [variant] = record["variants"]
    for row, delay in zip(variant["announcements"],
                          (0, 180_000, 600_000, 1_200_000, 1_800_000), strict=True):
        row["delay_ms"] = delay
        row["text"] = row["text"].replace("!.", "!")
    for wave in variant["waves"]:
        wave["delay_ms"] = 1_801_000
    if gate["breach"] not in {row["text"] for row in variant["announcements"]}:
        raise ValueError("Zzaion breach announcement is unbound")
    record["inactive_reasons"] = []
    record["active"] = True


def outputs(root: Path, *, register: bool = True) -> dict[str, bytes]:
    staged = verified_apply_plan(root)
    sources = verified_sources(load(root, CAPTURE))
    evidence = json.loads(staged[EVIDENCE])
    records = build_records(
        sources,
        evidence,
        load(root, f"{EVIDENCE_DIR}/raid-source-reconciliation.json"),
        creature_catalogue(root),
        load(root, PLACEMENTS),
        root,
    )
    if (root / seasonal_raids.CAPTURE).is_file():
        records.extend(
            seasonal_raids.records(
                root, qualify, bind_area, citation, creature_catalogue(root), load(root, PLACEMENTS)
            )
        )
        records.sort(key=lambda record: record["key"])
    stampede = next(r for r in records if r["key"] == "raid:porthope.stampede")
    records.append(iceberg_raid(load(root, PLACEMENTS), creature_catalogue(root), stampede))
    records.append(bewitched_raid(root, creature_catalogue(root), load(root, PLACEMENTS)))
    records.extend(timed_hatch_records(root, creature_catalogue(root), load(root, PLACEMENTS)))
    open_zzaion_siege(root, records)
    records.sort(key=lambda record: record["key"])
    totals = {
        kind: {
            "total": sum(r["kind"] == kind for r in records),
            "active": sum(r["kind"] == kind and r["active"] for r in records),
        }
        for kind in ("city", "area", "boss", "multi_variant", "calendar")
    }
    document = {
        "schema": SCHEMA,
        "generator": "tools/content-migration/raid_catalogue.py",
        "source_revision": REVISION,
        "coordinate_frame": FRAME,
        "records": records,
        "totals": totals,
    }
    result = {EVIDENCE: staged[EVIDENCE], CATALOGUE: encoded(document)}
    result[INDEX] = encoded(
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": FAMILY,
            "record_count": len(records),
            "active_count": sum(r["active"] for r in records),
            "population_state": "POPULATED",
            "shards": [CATALOGUE],
            "evidence_shards": [EVIDENCE],
            "evidence_record_count": len(evidence["records"]),
            "totals": totals,
            "generator": "tools/content-migration/raid_catalogue.py",
            "catalogue_sha256": hashlib.sha256(result[CATALOGUE]).hexdigest(),
            "apply_plan_sha256": hashlib.sha256((root / APPLY_PLAN).read_bytes()).hexdigest(),
            "source_capture_sha256": hashlib.sha256((root / CAPTURE).read_bytes()).hexdigest(),
            "seasonal_source_capture_sha256": hashlib.sha256(
                (root / seasonal_raids.CAPTURE).read_bytes()
            ).hexdigest()
            if (root / seasonal_raids.CAPTURE).is_file()
            else None,
        }
    )
    if register:
        names = ("project", "manifest", "content.lock")
        for name, value in zip(
            names,
            registered(*(load(root, f"content/{n}.json") for n in names), len(records)),
            strict=True,
        ):
            result[f"content/{name}.json"] = encoded(value)
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs="?", choices=["content"], default="content")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--no-register", action="store_true")
    args = parser.parse_args()
    generated = outputs(args.root, register=not args.no_register)
    stale = [
        path
        for path, raw in generated.items()
        if not (args.root / path).is_file() or (args.root / path).read_bytes() != raw
    ]
    if args.check:
        if not stale:
            records = {row["key"]: row for row in json.loads(generated[CATALOGUE])["records"]}
            for key in sorted(CRYSTAL_COMPATIBILITY_RAIDS):
                record = records.get(key)
                if (
                    not record
                    or not record["active"]
                    or record["schedule"]["kind"] != "legacy_xml"
                    or not record["schedule"]["interval_s"]
                    or record.get("requires_world_change")
                ):
                    print(f"raid scheduler admission: FAIL {key}")
                    return 1
                print(f"raid scheduler admission: {key} active")
        print("raid catalogue check: " + ("FAIL " + ", ".join(stale) if stale else "ok"))
        if stale:
            return 1
        admitted = {key for key, record in records.items() if record["active"]}
        inactive = CRYSTAL_FIRING_DECISIONS.keys() - admitted
        for key in CRYSTAL_FIRING_DECISIONS:
            print(f"raid scheduler admission: {key} {'active' if key in admitted else 'inactive'}")
        return int(bool(inactive))
    for path, raw in generated.items():
        destination = args.root / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(raw)
    index = json.loads(generated[INDEX])
    print(
        f"raid catalogue: total={index['record_count']} active={index['active_count']} kinds={index['totals']}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
