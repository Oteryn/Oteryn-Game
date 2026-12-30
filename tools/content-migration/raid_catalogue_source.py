"""Pinned source receipts and XML wave lowering for the raid catalogue."""

from __future__ import annotations

import copy
import hashlib
import json
import re
from pathlib import Path
from xml.parsers import expat

ROOT = Path(__file__).resolve().parents[2]
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
REPOSITORY = "zimbadev/crystalserver"
CAPTURE_SCHEMA = "OTERYN_CRYSTAL_RAID_SOURCE_CAPTURE/v1"
SCHEMA = "OTERYN_RAID_CATALOGUE/v1"
FAMILY = "Encounter.Raid"
FRAME = "global-target-2026-09-27"
CAPTURE = "imports/crystalserver/raids-201189f.json"
REGISTRY = "data-global/raids/raids.xml"
EVIDENCE_DIR = "docs/reference/content-prep/raid-content-1"
APPLY_PLAN = f"{EVIDENCE_DIR}/content-apply-plan.json"
INDEX = "content/encounters/raids/index.json"
CATALOGUE = "content/encounters/raids/catalogue.json"
EVIDENCE = "content/encounters/raids/evidence-00000-00121.json"
PLACEMENTS = "content/world/placements/index.json"
CITY_NAMES = {
    "ab'dendriel",
    "ankrahmun",
    "carlin",
    "darashia",
    "edron",
    "kazordoon",
    "liberty bay",
    "port hope",
    "rookgaard",
    "svargrond",
    "thais",
    "venore",
    "yalahar",
}
MAX_CREATURES = 500  # Crystal yalahar/vampires.xml:6-12; RAIDS-GLOBAL 2026-11-01.
MAX_WAVES = 50  # Crystal oramond/walkers.xml:4-53, 50 separately scheduled spawns.


# Global admission requires the owning encounter or world-state prerequisite.
GLOBAL_RAID_HOLDS = {
    "raid:abdendriel.chayenne": "global_raid_membership_unproven:historical_unavailable",
    "raid:farmine.zulazzathecorruptor": "global_siege_trigger_and_gate_transition_unbound",
    "raid:oramond.ravenger": "global_oramond_catacombs_quest_trigger_unbound",
    "raid:porthope.gorga": "global_regular_spawn_has_no_public_raid",
}

# Content gap lane g2-raida uses the complete Crystal XML programs for these
# identities. Keep the Global observations alongside the compatibility choice.
CRYSTAL_COMPATIBILITY_RAIDS = {
    "raid:abdendriel.dragons",
    "raid:abdendriel.warwolves",
    "raid:ankrahmun.cobras",
    "raid:ankrahmun.gargoyles",
    "raid:ankrahmun.nomads",
    "raid:ankrahmun.terramites",
    "raid:carlin.amazons",
    "raid:carlin.lesserundeads",
    "raid:carlin.trolls",
    "raid:carlin.undeads",
}

# Reviewed discrepancies for the Crystal 15.30 firing recipes. Retain the
# observations and clear only the specific reason resolved by each decision.
CRYSTAL_FIRING_DECISIONS = {
    "raid:farmine.blightfather": (
        "global_broadcast_sequence_conflict:oteryn:raid.zao_raids.lancer_beetles_raid_on_muggy_plains"
    ),
    "raid:kazordoon.goblins": (
        "global_broadcast_sequence_conflict:oteryn:raid.kazordoon_raids.goblin_raid_from_femor_hills"
    ),
    "raid:libertybay.quaras": (
        "global_broadcast_sequence_conflict:oteryn:raid.vandura_raids.quara_scout_raid_on_liberty_bay_plantations"
    ),
    "raid:porthope.serpentspawns": (
        "global_broadcast_time_unit_unresolved:oteryn:raid.tiquanda_raids.serpent_spawn_raid_in_deeper_banuta"
    ),
    "raid:svargrond.barbarianssvargrond1": (
        "global_broadcast_sequence_conflict:oteryn:raid.hrodmir_raids.barbarian_raid_in_on_svargrond"
    ),
    "raid:svargrond.ghazbaran": (
        "global_timeline_conflict_unanchored_source_waves:oteryn:raid.hrodmir_raids.ghazbaran_raid_in_the_formorgar_mines"
    ),
    "raid:thais.orcs": (
        "global_broadcast_time_unit_unresolved:oteryn:raid.thais_raids.orc_raid_on_thais"
    ),
    "raid:venore.hunters": (
        "global_creatures_conflict:10_bears_15_hunters_vs_donor_15_hunters_only"
    ),
    "raid:venore.the_old_widow": (
        "global_broadcast_time_unit_unresolved:oteryn:raid.venore_raids.giant_spider_raid_on_plains_of_havoc"
    ),
}
OLD_WIDOW = "raid:venore.the_old_widow"

# Crystal registers identical Orc bodies in data-global and data-crystal;
# the catalogue has the compact spelling used by the latter registration.
# The Oramond XML misspells the only Dark Trails boss in the donor monster tree.
CRYSTAL_CREATURE_ALIASES = {
    "orc_sam_backpack": "orc_sambackpack",
    "the_ravenger": "the_ravager",
}


def encoded(value: object) -> bytes:
    return (json.dumps(value, indent=2, ensure_ascii=False, sort_keys=True) + "\n").encode()


def slug(value: str) -> str:
    return re.sub(r"[^a-z0-9]+", "_", value.lower()).strip("_")


def load(root: Path, path: str) -> dict:
    return json.loads((root / path).read_bytes())


def verified_apply_plan(root: Path) -> dict[str, bytes]:
    result = {}
    for row in load(root, APPLY_PLAN)["target_files"]:
        target, staged = row["target_path"], row["staged_path"]
        if (
            not target.startswith("content/encounters/raids/")
            or not staged.startswith(EVIDENCE_DIR + "/")
            or ".." in Path(target).parts
            or ".." in Path(staged).parts
            or target in result
        ):
            raise ValueError("RAID_APPLY_PATH")
        raw = (root / staged).read_bytes()
        if hashlib.sha256(raw).hexdigest() != row["sha256"]:
            raise ValueError(f"RAID_APPLY_SHA256 {staged}")
        result[target] = raw
    return result


def verified_sources(snapshot: dict) -> dict[str, dict]:
    if (
        snapshot.get("schema") != CAPTURE_SCHEMA
        or snapshot.get("repository") != REPOSITORY
        or snapshot.get("revision") != REVISION
    ):
        raise ValueError("RAID_SOURCE_REVISION")
    result = {}
    for row in snapshot["files"]:
        raw = row["text"].encode()
        if hashlib.sha256(raw).hexdigest() != row["sha256"]:
            raise ValueError(f"RAID_SOURCE_SHA256 {row['path']}")
        if (
            hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
            != row["git_blob"]
        ):
            raise ValueError(f"RAID_SOURCE_GIT_BLOB {row['path']}")
        if row["path"] in result:
            raise ValueError("RAID_SOURCE_DUPLICATE")
        result[row["path"]] = row
    if REGISTRY not in result:
        raise ValueError("RAID_SOURCE_REGISTRY")
    return result


def xml(text: str) -> dict:
    parser = expat.ParserCreate()
    stack, roots = [], []

    def start(tag, attributes):
        node = {
            "tag": tag,
            "attributes": attributes,
            "line": parser.CurrentLineNumber,
            "children": [],
        }
        (stack[-1]["children"] if stack else roots).append(node)
        stack.append(node)

    parser.StartElementHandler = start
    parser.EndElementHandler = lambda _: stack.pop()
    parser.Parse(text, True)
    if len(roots) != 1:
        raise ValueError("RAID_XML_ROOT")
    return roots[0]


def citation(source: dict, line: int) -> dict:
    return {
        "repository": REPOSITORY,
        "revision": REVISION,
        "path": source["path"],
        "line": line,
        "sha256": source["sha256"],
        "evidence": "OTS_HYPOTHESIS_ONLY",
    }


def rectangle(attributes: dict) -> dict:
    if "x" in attributes:
        first = {
            "x": int(attributes["x"]),
            "y": int(attributes["y"]),
            "floor": int(attributes["z"]),
        }
        last = dict(first)
    elif "radius" in attributes:
        radius = int(attributes["radius"])
        first = {
            "x": max(0, int(attributes["centerx"]) - radius),
            "y": max(0, int(attributes["centery"]) - radius),
            "floor": int(attributes["centerz"]),
        }
        last = {
            "x": min(65535, int(attributes["centerx"]) + radius),
            "y": min(65535, int(attributes["centery"]) + radius),
            "floor": first["floor"],
        }
    else:
        first = {
            "x": int(attributes["fromx"]),
            "y": int(attributes["fromy"]),
            "floor": int(attributes["fromz"]),
        }
        last = {
            "x": int(attributes["tox"]),
            "y": int(attributes["toy"]),
            "floor": int(attributes["toz"]),
        }
    # uniform_random sorts reversed bounds (Crystal src/utils/tools.cpp:431-439); this is the
    # same rectangle, not a relocated position or an inferred native coordinate.
    return {
        "from": {k: min(first[k], last[k]) for k in first},
        "to": {k: max(first[k], last[k]) for k in first},
    }


def area_anchor(area: dict) -> str:
    return "raid-anchor:" + "-".join(
        "_".join(str(area[end][key]) for key in ("x", "y", "floor")) for end in ("from", "to")
    )


def bind_area(area: dict, placements: dict) -> bool:
    area["coordinate_frame"] = placements.get("coordinate_frame")
    area["regions"] = []
    if placements.get("coordinate_frame") != FRAME or placements.get("region_size") != 256:
        return False
    low, high = area["from"], area["to"]
    if any(not 0 <= low[k] <= high[k] <= (15 if k == "floor" else 65535) for k in low):
        return False
    for region in placements["regions"]:
        match = re.search(r"region-z(\d+)-x(\d+)-y(\d+)\.b3$", region["path"])
        if not match:
            continue
        floor, x, y = map(int, match.groups())
        if (
            low["floor"] <= floor <= high["floor"]
            and low["x"] // 256 <= x <= high["x"] // 256
            and low["y"] // 256 <= y <= high["y"] // 256
            and region["tiles"] > 0
        ):
            area["regions"].append({"path": region["path"], "sha256": region["sha256"]})
    area["binding_source"] = PLACEMENTS
    area["transform_source"] = "tools/world-bundle-compiler/convert_spawns.py:88-104"
    return bool(area["regions"])


def source_bosses(sources: dict[str, dict]) -> dict[str, dict]:
    result = {}
    for path, source in sources.items():
        if not path.startswith("data-global/monster/"):
            continue
        name = re.search(r'Game.createMonsterType\("([^\"]+)"\)', source["text"])
        boss = re.search(r"monster\.bosstiary\s*=|rewardBoss\s*=\s*true", source["text"])
        if name and boss:
            result[slug(name.group(1))] = citation(
                source, source["text"].count("\n", 0, boss.start()) + 1
            )
    return result


def xml_variant(
    source: dict,
    creatures: dict[str, bool],
    wiki_bosses: set[str],
    donor_bosses: dict[str, dict] | None = None,
) -> dict:
    events = xml(source["text"])["children"]
    events = sorted(events, key=lambda e: int(e["attributes"].get("delay", 0)))
    announcements, waves, unknown = [], [], []
    previous_source, previous_actual = 0, 0
    for index, event in enumerate(events):
        attrs, tag = event["attributes"], event["tag"]
        if tag not in {"announce", "areaspawn", "singlespawn"}:
            unknown.append(f"unsupported_donor_event:{tag}:{source['path']}:{event['line']}")
            continue
        delay = max(1000, int(attrs["delay"]))
        actual = delay if index == 0 else previous_actual + max(1000, delay - previous_source)
        previous_source, previous_actual = delay, actual
        if tag == "announce":
            kind = {"warning": "warning", "event": "advance", "default": "advance"}.get(
                attrs.get("type", "event").lower()
            )
            if kind is None:
                unknown.append(f"unsupported_message_type:{attrs['type']}")
                kind = "unknown"
            announcements.append(
                {
                    "delay_ms": actual,
                    "raw_delay_ms": int(attrs["delay"]),
                    "text": attrs["message"],
                    "kind": kind,
                    "source": citation(source, event["line"]),
                }
            )
            continue
        area = rectangle(attrs)
        entries = []
        for monster in [event] if tag == "singlespawn" else event["children"]:
            values = monster["attributes"]
            name = slug(values["name"])
            creature = "oteryn:creature." + CRYSTAL_CREATURE_ALIASES.get(name, name)
            if (source["path"], values["name"]) == (
                "data-global/raids/venore/orc_sam_backpack.xml",
                "Orc Sam Backpack",
            ):
                # Crystal 201189f8's two orc raid scripts differ only in the
                # registered name. Use the existing definition with loot 3244.
                creature = "oteryn:creature.orc_sambackpack"
            low = high = 1
            if tag == "areaspawn":
                low, high = int(values.get("minamount", 0)), int(values.get("maxamount", 0))
                if low == high == 0:
                    low = high = int(values["amount"])
            boss_source = (donor_bosses or {}).get(slug(values["name"]))
            entries.append(
                {
                    "creature": creature,
                    "source_name": values["name"],
                    "amount": {"min": low, "max": high},
                    "area_anchor": area_anchor(area),
                    "area": copy.deepcopy(area),
                    "spawn_mode": "single" if tag == "singlespawn" else "area",
                    "boss": creatures.get(creature, False)
                    or slug(values["name"]) in wiki_bosses
                    or boss_source is not None,
                    "boss_source": boss_source,
                    "source": citation(source, monster["line"]),
                }
            )
        waves.append({"delay_ms": actual, "raw_delay_ms": int(attrs["delay"]), "entries": entries})
    return {
        "key": source["path"],
        "announcements": announcements,
        "waves": waves,
        "sources": [citation(source, 1)],
        "unresolved": unknown,
    }


def raid_kind(record: dict) -> str:
    if record["schedule"]["kind"] in {"calendar", "post_save", "save_interval"}:
        return "calendar"
    if len(record["variants"]) > 1 or record.get("variant_group"):
        return "multi_variant"
    if record.get("boss_names") or any(
        entry["boss"] for v in record["variants"] for w in v["waves"] for entry in w["entries"]
    ):
        return "boss"
    area = record.get("wiki_area", "").lower().removesuffix(" city").removesuffix(" centre")
    return "city" if area in CITY_NAMES else "area"


def qualify(record: dict, creatures: dict[str, bool], placements: dict) -> None:
    reasons = record["inactive_reasons"]
    if record["schedule"]["kind"] == "unknown":
        reasons.append("schedule_unknown")
    if not record["variants"] or any(not v["waves"] for v in record["variants"]):
        reasons.append("waves_unknown")
    for variant in record["variants"]:
        reasons.extend(variant.get("unresolved", []))
        if len(variant["waves"]) > MAX_WAVES:
            reasons.append(f"wave_limit:{len(variant['waves'])}>{MAX_WAVES}")
        requested = sum(e["amount"]["max"] for w in variant["waves"] for e in w["entries"])
        if requested > MAX_CREATURES:
            reasons.append(f"creature_limit:{requested}>{MAX_CREATURES}")
        for wave in variant["waves"]:
            for entry in wave["entries"]:
                if entry["creature"] not in creatures:
                    reasons.append("creature_unbound:" + entry["source_name"])
                if not bind_area(entry["area"], placements):
                    reasons.append("area_unbound:" + entry["area_anchor"])
                if not 0 < entry["amount"]["min"] <= entry["amount"]["max"] <= MAX_CREATURES:
                    reasons.append("amount_unknown_or_invalid:" + entry["source_name"])
    record["inactive_reasons"] = sorted(set(reasons))
    record["active"] = not record["inactive_reasons"]
    record["kind"] = raid_kind(record)


def creature_catalogue(root: Path) -> dict[str, bool]:
    result = {}
    for path in sorted((root / "content/creatures/definitions").glob("creatures-*.json")):
        for record in json.loads(path.read_bytes())["records"]:
            details = record["authoring"]["profile"]["details"]
            result[record["definition"]["identity"]["key"]] = (
                details.get("bosstiary") is not None or details["system_eligibility"]["reward_boss"]
            )
    if not result:
        raise ValueError("RAID_CREATURE_CATALOGUE_EMPTY")
    return result


def normalized_messages(messages: list[str]) -> set[str]:
    return {" ".join(text.lower().split()) for text in messages if text}


def wiki_links(record: dict) -> list[str]:
    return sorted(
        {
            row["source"]
            for fact in record["facts"].values()
            if isinstance(fact, dict)
            for row in fact.get("sources", [])
            if row["source"].startswith("wiki:")
        }
    )


def wiki_milliseconds(offset: str) -> int | None:
    """Read explicit hh:mm:ss; preserve ambiguous two-field 00:MM observations.

    The archived Ferumbras/Morgaroth clocks use nonzero MM:SS. Other two-field
    values such as 00:04 do not establish whether the unit was minutes/seconds.
    Their interpretation stays unresolved instead of silently multiplying by 60.
    """
    parts = offset.split(":")
    if not all(part.isdigit() for part in parts):
        return None
    numbers = list(map(int, parts))
    if not any(numbers):
        return 0
    if len(numbers) == 3 and all(number < 60 for number in numbers[1:]):
        return (numbers[0] * 3600 + numbers[1] * 60 + numbers[2]) * 1000
    if len(numbers) == 2 and numbers[0] > 0 and numbers[1] < 60:
        return (numbers[0] * 60 + numbers[1]) * 1000
    return None


def apply_global_timeline(variant: dict, timeline: list[dict], refs: list[dict]) -> bool:
    """Override exact known clocks only; never interpolate an unanchored wave.

    A source spawn at precisely an announcement's source timestamp retains that
    relationship when Global corrects the announcement clock. Source timestamps
    and citations remain alongside the resolved Global values for auditing.
    """
    known = [event for event in timeline if event.get("message")]
    announcements = variant["announcements"]
    times = [wiki_milliseconds(event["offset"]) for event in known]
    if len(known) != len(announcements) or not known or any(at is None for at in times):
        return False
    anchors = {event["raw_delay_ms"]: at for event, at in zip(announcements, times, strict=True)}
    if len(anchors) != len(announcements) or any(
        w["raw_delay_ms"] not in anchors for w in variant["waves"]
    ):
        return False
    for event, observed, at in zip(announcements, known, times, strict=True):
        event["delay_ms"], event["text"] = at, observed["message"]
        event["global_sources"] = refs
    for wave in variant["waves"]:
        wave["delay_ms"] = anchors[wave["raw_delay_ms"]]
        wave["timing_basis"] = "source_same_timestamp_as_global_announcement"
        wave["global_sources"] = refs
    variant["timeline_basis"] = "global_exact_announcements_and_direct_source_wave_anchors"
    return True


def reconcile_global(record: dict, observed: dict) -> None:
    facts, variant = observed["facts"], record["variants"][0]
    record.setdefault("global_observations", []).append(
        {
            "key": observed["key"],
            "facts": {
                key: facts[key]
                for key in (
                    "broadcast_timeline",
                    "schedule",
                    "wave_count_observations",
                    "wave_timing",
                )
                if key in facts
            },
        }
    )
    if record["key"] in CRYSTAL_COMPATIBILITY_RAIDS:
        return
    timeline = facts["broadcast_timeline"]["value"]
    known = [event for event in timeline if event.get("message")]
    announcements = variant["announcements"]
    refs = facts["broadcast_timeline"]["sources"]
    if known:
        source_messages = [" ".join(a["text"].lower().split()) for a in announcements]
        global_messages = [" ".join(a["message"].lower().split()) for a in known]
        # The exact unique boss identity resolves these donor spelling mistakes;
        # the Global source, rather than a string-similarity guess, supplies text.
        corrected_identity = record["key"] in {"raid:edron.orshabaal", "raid:libertybay.ferumbras"}
        if source_messages != global_messages and not corrected_identity:
            record["inactive_reasons"].append(
                "global_broadcast_sequence_conflict:" + observed["key"]
            )
        else:
            times = [wiki_milliseconds(event["offset"]) for event in known]
            if any(at is None for at in times):
                record["inactive_reasons"].append(
                    "global_broadcast_time_unit_unresolved:" + observed["key"]
                )
            elif (
                corrected_identity
                or any(
                    max(1000, at) != event["raw_delay_ms"]
                    for at, event in zip(times, announcements, strict=True)
                )
            ) and not apply_global_timeline(variant, timeline, refs):
                record["inactive_reasons"].append(
                    "global_timeline_conflict_unanchored_source_waves:" + observed["key"]
                )
    # These explicit Global observations contradict the source event counts or
    # require a separate native access/state owner. Approximate prose counts are
    # retained as evidence; they never become fabricated exact spawn entries.
    conflicts = {
        "raid:venore.hunters": "global_creatures_conflict:10_bears_15_hunters_vs_donor_15_hunters_only",
    }
    if record["key"] in conflicts:
        record["inactive_reasons"].append(conflicts[record["key"]])
