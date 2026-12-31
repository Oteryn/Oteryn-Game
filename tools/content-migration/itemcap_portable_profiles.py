"""Capture and replay the ITEMCAP cohort through native Item registration."""

import argparse
import copy
import hashlib
import json
import re
from collections import Counter
from pathlib import Path
from subprocess import check_output

from grizzly_shop_profiles import REVISION, SOURCE_HASHES, known_conflict, source
from lower_global_item_admissions import (
    PREFIX,
    checked,
    group_value,
    known_value,
    qualify,
    read,
    sources,
)

ROOT = Path(__file__).resolve().parents[2]
BASE = "c78e4800fdc4b2c5e2f9d6535c0f6d8d0cb1b607"
PACKET = "tools/content-schema/native-gameplay/itemcap-portable-source.json"
BINDINGS = "imports/crystalserver/bindings/items.json"
REPORT = "docs/agents/evidence/ITEMCAP-2026-12-03-outcomes.json"
THORNFIRE_KEYS = frozenset({"oteryn:item.tibia.i12722", "oteryn:item.tibia.i12819"})
SCHEMA = "OTERYN_ITEMCAP_PORTABLE_SOURCE/v1"
XML_SHA = SOURCE_HASHES["items.xml"]
HEADER_SHA = "06d52ee83250ba852fe804c6b006b0aac150ceb26893e9079fa8c93502d209ca"
WATERING_ACTION = "data/scripts/actions/tools/watering_can.lua"
ACTION_SOURCES = {
    WATERING_ACTION: "80f20f6ded1c51096be5308f271fa139c5c4d4e1af32b1e190124d8bbded9f9e",
    "data/scripts/actions/tools/prepared_bucket.lua": "5e0d0253f913cb788a7fcbd6be41ad465b56ab1026c68226f80f79c31cefe01f",
    "data/scripts/actions/items/premium_scroll.lua": "e202f50e55ba8cbfe1aa8121317c938b54b5f28810eda586a16f47745216a92f",
}
DEFAULTS = {
    "item_type": "ITEM_TYPE_NONE",
    "weight": 0,
    "container_capacity": 8,
    "stack_max": 100,
    "decay_time": 0,
    "charges": 0,
}
KNOWN = source.K
UNKNOWN = source.U
NA = source.NA
TEMPORAL_FIELDS = {"duration", "decayto", "stopduration"}
TRANSFORM_FIELDS = {"transformequipto", "transformdeequipto", "rotateto"}
READABLE_FIELDS = {"writeable", "writeonceitemid", "maxtextlen"}
TYPED_FIELDS = {
    "weapontype",
    "attack",
    "armor",
    "defense",
    "slottype",
    "ammotype",
    "augments",
    "imbuementslot",
    "speed",
    "shoottype",
    "suppressdrown",
}
DISPLAY_FIELDS = {
    "description",
    "primarytype",
    "showcount",
    "showattributes",
    "showduration",
    "showcharges",
    "range",
    "loottype",
    "name",
}
PHYSICAL_FIELDS = {
    "weight",
    "containersize",
    "stacksize",
    "charges",
    "allowpickupable",
    "pickupable",
    "movable",
    "blockprojectile",
}


GOBLIN_BONE_KEY = "oteryn:item.tibia.i22682"


def definitions(root, identifiers=None):
    for shard in read(root / "content/items/index.json")["shards"]:
        for row in read(root / shard)["records"]:
            definition = row["definition"]
            if identifiers is None or definition["identity"]["key"] in identifiers:
                yield definition


def crystal_facts(node):
    """Retain only the selected fields, plus reasons requiring a specialist."""
    if node is None:
        return None
    fields = source.attrs(node)
    category = fields.get("type")
    unresolved = set(fields) - DISPLAY_FIELDS - PHYSICAL_FIELDS - {"type"}
    facts = {name: fields[name] for name in sorted(PHYSICAL_FIELDS & fields.keys())}
    if category is not None:
        facts["type"] = category
    # Crystal's explicit non-stopping expiry supplies the duration and edge.
    if (
        "duration" in fields
        and fields.get("decayto", "").isdecimal()
        and not source.bool_xml(fields.get("stopduration", "0"))
        and not TRANSFORM_FIELDS & unresolved
    ):
        facts["expiry"] = {
            "duration": int(fields["duration"]) * 1000,
            "target": int(fields["decayto"]),
        }
        unresolved -= TEMPORAL_FIELDS
    if (TEMPORAL_FIELDS | TRANSFORM_FIELDS) & unresolved:
        facts["owner"] = "temporal_or_transform_owner"
    elif READABLE_FIELDS & unresolved:
        facts["owner"] = "readable_or_writable_owner"
    elif category not in (None, "container"):
        facts["owner"] = "typed_item_owner"
    elif TYPED_FIELDS & unresolved or node.find("attribute[@key='script']") is not None:
        facts["owner"] = "equipment_or_script_owner"
    elif unresolved:
        facts["owner"] = "unsupported_crystal_rule"
    return facts


def capture_action_sources(crystal_root):
    """Capture exact action subjects and watering targets from the reviewed files."""
    actions = {}
    for path, sha in ACTION_SOURCES.items():
        text = checked(crystal_root / path, sha).decode()
        registered = set(re.findall(r"^\s*(\w+):register\(\)\s*$", text, re.MULTILINE))
        subjects = []
        for number, line in enumerate(text.splitlines(), 1):
            if registration := re.fullmatch(r"\s*(\w+):id\(([\d, ]+)\)", line):
                if registration[1] not in registered:
                    raise ValueError(f"ITEMCAP_CRYSTAL_ACTION_REGISTRATION {path}:{number}")
                subjects.extend(
                    {"id": int(item), "role": "action_item", "line": number}
                    for item in registration[2].split(",")
                )
            if path != WATERING_ACTION:
                continue
            if target := re.match(r"\s*ITEM_ACTION\[(\d+)\] = ", line):
                subjects.append({"id": int(target[1]), "role": "watering_target", "line": number})
            if pots := re.fullmatch(r"local (?:EMPTY|SEED)_POT = (\d+)", line):
                subjects.append({"id": int(pots[1]), "role": "watering_target", "line": number})
            if plant := re.fullmatch(
                r"\s*\w+ = \{ stages = (\{.*\}), done = (\d+), withered = (\d+) \},", line
            ):
                subjects.extend(
                    {"id": int(item), "role": "watering_target", "line": number}
                    for item in re.findall(r"\d+", " ".join(plant.groups()))
                )
        if not any(row["role"] == "action_item" for row in subjects):
            raise ValueError(f"ITEMCAP_CRYSTAL_ACTION_REGISTRATION {path}")
        actions[path] = {"sha256": sha, "subjects": subjects}
    return actions


def capture(root, path, header, crystal_root):
    from lower_global_item_admissions import plan

    if check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip() != BASE:
        raise ValueError("ITEMCAP_SOURCE_COHORT_BASE")
    statements = checked(header, HEADER_SHA).decode()
    if any(
        statement not in statements
        for statement in (
            f"ItemTypes_t type = {DEFAULTS['item_type']};",
            f"int32_t weight = {DEFAULTS['weight']};",
            f"uint16_t maxItems = {DEFAULTS['container_capacity']};",
            f"uint8_t stackSize = {DEFAULTS['stack_max']};",
            f"uint32_t decayTime = {DEFAULTS['decay_time']};",
            f"uint32_t charges = {DEFAULTS['charges']};",
        )
    ):
        raise ValueError("ITEMCAP_CRYSTAL_LOADER_DEFAULTS")
    nodes = source.xml_index(checked(path, XML_SHA))
    _, holds = plan(definitions(root), sources(root))
    ids = sorted(
        int(key.removeprefix(PREFIX))
        for key, reason in holds.items()
        if reason == "missing_native_profile"
    )
    return {
        "schema": SCHEMA,
        "base": BASE,
        "crystal": {
            "revision": REVISION,
            "path": "data/items/items.xml",
            "sha256": XML_SHA,
        },
        "loader_defaults": {
            "path": "src/items/items.hpp",
            "sha256": HEADER_SHA,
            "values": DEFAULTS,
        },
        "action_sources": capture_action_sources(crystal_root),
        "candidates": [
            {"id": item, "facts": crystal_facts(nodes.get(item))} for item in ids
        ],
    }


def has_flags(flags, *names):
    return any(flags.get("flags." + name) for name in names)


def profile(
    definition,
    flags,
    binding,
    facts,
    global_weight,
    *,
    routed,
    protected,
    decay_target=None,
    external_action=False,
):
    """Build a custody profile only where the original canonical gate also agrees."""
    identity = definition["identity"]
    if routed:
        return None, "world_owned"
    if protected:
        return None, protected
    if (
        not binding
        or binding["disposition"] != "EXACT"
        or binding["target"] != identity
    ):
        return None, "missing_exact_crystal_binding"
    if facts is None:
        return None, "missing_crystal_xml"
    if not has_flags(flags, "take") or has_flags(flags, "unmove"):
        return None, "nonportable_appearance"
    for field in ("movable", "pickupable", "allowpickupable"):
        if field in facts and not source.bool_xml(facts[field]):
            return None, "crystal_portability_conflict"

    semantics = definition["semantics"]
    if has_flags(flags, "liquidcontainer", "liquidpool") or group_value(
        definition, "fluid"
    ):
        return None, "fluid_instance_owner"
    if has_flags(flags, "write", "write_once") or group_value(
        definition, "readable_writeable"
    ):
        return None, "readable_or_writable_owner"
    if "owner" in facts:
        return None, facts["owner"]
    if external_action:
        return None, "external_action_owner"
    if has_flags(flags, "corpse", "player_corpse", "wrap", "unwrap", "wrapkit"):
        return None, "typed_item_owner"

    transforms = group_value(definition, "use_transform").get("targets", [])
    if any(target["target"]["state"] == "KNOWN" for target in transforms) or has_flags(
        flags, "wearout", "expirestop", "changedtoexpire", "rotate"
    ):
        return None, "temporal_or_transform_owner"
    temporal = semantics.get("temporal", UNKNOWN)
    if expiry := facts.get("expiry"):
        duration = expiry["duration"]
        if expiry["target"] and decay_target is None:
            return None, "unqualified_decay_target"
        observed = KNOWN(
            {
                "consumption_mode": KNOWN("DURABLE_ABSOLUTE_DEADLINE"),
                "duration": KNOWN(duration),
                "stop_duration": KNOWN(False),
                "decay_target": (
                    KNOWN(
                        {
                            "key": decay_target["key"],
                            "revision": decay_target["revision"],
                        }
                    )
                    if expiry["target"]
                    else NA
                ),
            }
        )
        if not 1 <= duration <= 0xFFFFFFFF or known_conflict(temporal, observed):
            return None, "temporal_or_transform_owner"
        temporal = observed
    elif temporal["state"] == "KNOWN" or has_flags(flags, "clockexpire", "expire"):
        return None, "temporal_or_transform_owner"
    else:
        temporal = NA

    patterns = known_value(group_value(definition, "equipment"), "patterns")
    if has_flags(flags, "clothes", "ammo", "dual_wielding", "skillwheel_gem"):
        # Equip admission requires retained slot and eligibility facts. An
        # appearance layer or a partial Wiki pattern grants no equip policy.
        required = (
            "primary_slot",
            "additional_reserved_slots",
            "mutually_exclusive_groups",
            "level",
            "vocations",
        )
        if (
            has_flags(flags, "skillwheel_gem")
            or not patterns
            or any(
                any(known_value(pattern, field) is None for field in required)
                for pattern in patterns
            )
        ):
            return None, "equipment_or_script_owner"
    # Retained Reference patterns can expose an equip slot independently of
    # the appearance flags, including the Extra slot on the black candle.
    if any(
        known_value(pattern, "primary_slot") is not None
        and any(known_value(pattern, field) is None for field in ("level", "vocations"))
        for pattern in patterns or ()
    ):
        return None, "unqualified_equipment_eligibility"

    charges = semantics.get("charges", UNKNOWN)
    if "charges" in facts:
        count = int(facts["charges"])
        observed = KNOWN({"count": KNOWN(count)})
        if not 1 <= count <= 0xFFFFFFFF or known_conflict(charges, observed):
            return None, "charged_instance_owner"
        charges = observed
    elif charges["state"] == "KNOWN" and known_value(charges["value"], "count") is None:
        return None, "charged_instance_owner"
    elif charges == UNKNOWN:
        charges = NA

    weight = global_weight
    if weight is None:
        weight = (
            int(facts["weight"])
            if "weight" in facts
            else known_value(group_value(definition, "physical"), "weight")
        )
    if weight is None:
        weight = DEFAULTS["weight"]

    stackable = has_flags(flags, "cumulative")
    stack_class = "StackCapable" if stackable else "NonStackable"
    maximum = known_value(group_value(definition, "stack"), "stack_max")
    if stackable and maximum is None:
        # Both pinned loader and Item custody use the source maximum of 100.
        maximum = int(facts.get("stacksize", DEFAULTS["stack_max"]))
    if stackable and not (
        type(maximum) is int
        and 1 <= maximum <= 100
        and ("stacksize" not in facts or maximum == int(facts["stacksize"]))
    ):
        return None, "retained_stack_conflict"
    if stackable and (charges["state"] == "KNOWN" or temporal["state"] == "KNOWN"):
        return None, "stateful_stack_owner"
    if not stackable and maximum is not None:
        return None, "retained_stack_conflict"

    container = has_flags(flags, "container") or facts.get("type") == "container"
    capacity = known_value(group_value(definition, "container"), "capacity")
    if "containersize" in facts:
        if not container:
            return None, "unqualified_container_role"
        crystal_capacity = int(facts["containersize"])
        if capacity is not None and capacity != crystal_capacity:
            return None, "retained_container_conflict"
        capacity = crystal_capacity
    if container and capacity is None:
        capacity = DEFAULTS["container_capacity"]
    if container and (
        stackable or type(capacity) is not int or not 1 <= capacity <= 65_535
    ):
        return None, "unresolved_container_custody"
    container_policy = KNOWN({"capacity": KNOWN(capacity)}) if container else NA
    if temporal["state"] == "KNOWN" and (container or charges["state"] == "KNOWN"):
        return None, "temporal_or_transform_owner"
    if known_conflict(semantics.get("container", UNKNOWN), container_policy):
        return None, "retained_container_conflict"

    classification = KNOWN(
        {"item_type": KNOWN("CONTAINER") if container else NA, "capabilities": UNKNOWN}
    )
    if known_conflict(semantics.get("classification", UNKNOWN), classification):
        return None, "retained_classification_conflict"

    row = {
        "authoring": {"item": identity},
        "semantics": {
            **copy.deepcopy(semantics),
            "classification": classification,
            "physical": KNOWN(
                {
                    "weight": KNOWN(weight),
                    "movable": KNOWN(True),
                    "pickupable": KNOWN(True),
                }
            ),
            "stack": KNOWN(
                {
                    "stackable": KNOWN(stackable),
                    "stack_max": KNOWN(maximum) if stackable else NA,
                }
            ),
            "container": container_policy,
            "charges": charges,
            "temporal": temporal,
        },
        "attributes": {
            "speed_bonus": None,
            "blocks_movement": has_flags(flags, "unpass"),
            "blocks_projectile": (
                source.bool_xml(facts["blockprojectile"])
                if "blockprojectile" in facts
                else has_flags(flags, "unsight")
            ),
            "immovable_block_solid": False,
            "has_height": has_flags(flags, "height"),
        },
        "admission": {
            "materializable": True,
            "stack_class": stack_class,
            "legal_destinations": ["CharacterInventory", "Ground"],
        },
        "production_definition": {
            "family": identity["family"],
            "production_key": identity["key"],
            "revision_ref": identity["revision"],
        },
        "production_binding": binding,
        "production_binding_qualification": None,
    }
    # Reuse the prior Global admission's physical, stack and authority checks.
    # The cohort is frozen before first publication, so replays include admitted rows.
    lowered, reason = qualify(
        {**definition, "materializable": False},
        flags=flags,
        profile=row,
        global_weight=global_weight,
        routed=routed,
        header_hold=protected,
    )
    if reason:
        return None, reason
    row["semantics"]["physical"] = lowered["semantics"]["physical"]
    row["semantics"]["stack"] = lowered["semantics"]["stack"]
    return row, None


def has_closed_decay_chain(record, profiles):
    """Prove the existing ordinary Item owner's bounded, exact decay closure."""
    seen = set()
    for _ in range(33):
        identity = record["production_binding"]["target"]
        key = identity["key"]
        semantics = record["semantics"]
        admission = record["admission"]
        if (
            key in seen
            or not admission["materializable"]
            or admission["stack_class"] != "NonStackable"
            or admission["legal_destinations"] != ["CharacterInventory", "Ground"]
            or group_value(record, "classification").get("item_type") != NA
            or semantics.get("container") != NA
            or semantics.get("charges") != NA
        ):
            return False
        seen.add(key)
        timer = semantics.get("temporal")
        if timer == NA:
            return True
        if timer is None or timer["state"] != "KNOWN":
            return False
        body = timer["value"]
        if (
            len(seen) > 32
            or known_value(body, "consumption_mode") != "DURABLE_ABSOLUTE_DEADLINE"
            or known_value(body, "stop_duration") is not False
            or not 0 < (known_value(body, "duration") or 0) <= 0xFFFFFFFF
            or any(
                type(record["attributes"].get(field)) is not bool
                for field in (
                    "blocks_movement",
                    "blocks_projectile",
                    "immovable_block_solid",
                )
            )
        ):
            return False
        if body["decay_target"] == NA:
            return True
        target = known_value(body, "decay_target")
        record = profiles.get(target["key"]) if target else None
        if (
            record is None
            or record["production_definition"]["revision_ref"] != target["revision"]
        ):
            return False
    return False


def plan(root, existing, outcomes=None):
    packet = read(root / PACKET)
    if (packet["schema"], packet["base"], packet["crystal"]["sha256"]) != (
        SCHEMA,
        BASE,
        XML_SHA,
    ):
        raise ValueError("ITEMCAP_SOURCE_PACKET")
    if packet["loader_defaults"] != {
        "path": "src/items/items.hpp",
        "sha256": HEADER_SHA,
        "values": DEFAULTS,
    }:
        raise ValueError("ITEMCAP_CRYSTAL_LOADER_DEFAULTS")
    action_sources = packet["action_sources"]
    if {path: row["sha256"] for path, row in action_sources.items()} != ACTION_SOURCES:
        raise ValueError("ITEMCAP_CRYSTAL_ACTION_SOURCES")
    action_items = {
        row["id"] for source in action_sources.values() for row in source["subjects"]
    }
    rows = {f"{PREFIX}{row['id']}": row for row in packet["candidates"]}
    if len(rows) != len(packet["candidates"]):
        raise ValueError("ITEMCAP_DUPLICATE_CANDIDATE")
    cohort = set(rows)
    bindings = source.binding_index((root / BINDINGS).read_bytes())
    published, routes, appearances, weights, protected = sources(root)
    registered = existing if existing is not None else published
    result = {}
    reasons = {}
    for definition in definitions(root, rows):
        key = definition["identity"]["key"]
        target = rows.pop(key)
        item = target["id"]
        if existing is not None and key in existing:
            continue
        # Crystal 201189f8 data/scripts/actions/tools/prepared_bucket.lua:34-83
        # uses i12722 and i12819 only in the Thornfire bucket actions, so the
        # Thornfire owner holds their custody rather than this cohort.
        if key in THORNFIRE_KEYS:
            continue
        if key == GOBLIN_BONE_KEY:
            # Crystal declares no engine key type here. The KEY class in the published
            # definition is our own: complete_ordinary_numbered_keys adds it after
            # this owner, so it must not count as another source's claim on a replay.
            definition = copy.deepcopy(definition)
            definition["semantics"]["classification"] = UNKNOWN
        facts = target["facts"]
        expiry = (facts or {}).get("expiry", {})
        edge = bindings.get(str(expiry.get("target")))
        record, reason = profile(
            definition,
            appearances.get(item, {}).get("flags", {}),
            bindings.get(str(item)),
            facts,
            weights.get(item),
            routed=key in routes,
            protected=protected.get(key),
            decay_target=edge["target"]
            if edge and edge["disposition"] == "EXACT"
            else None,
            external_action=item in action_items,
        )
        if record is not None:
            result[key] = record
        reasons[key] = reason or "admitted"
    if rows:
        raise ValueError("ITEMCAP_UNKNOWN_CANONICAL_IDENTITIES")
    # A cohort key that another owner already registered was skipped above, so its
    # registered row stays visible to the decay-closure proof.
    available = {
        key: row
        for key, row in registered.items()
        if key not in cohort
        or (existing is not None and key in existing)
        or key in THORNFIRE_KEYS
    } | result
    for key, row in result.items():
        if row["semantics"]["temporal"][
            "state"
        ] == "KNOWN" and not has_closed_decay_chain(row, available):
            reasons[key] = "unqualified_decay_target"
    if outcomes is not None:
        outcomes.update(reasons)
    return [row for key, row in result.items() if reasons[key] == "admitted"]


def admit(root, generated, path, order, canonical):
    document = json.loads(generated[path])
    existing = {
        row["production_definition"]["production_key"]: row
        for row in document["records"]
    }
    document["records"].extend(plan(root, existing))
    document["records"].sort(key=order)
    generated[path] = canonical(document)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--capture", nargs=2, metavar=("ITEMS_XML", "ITEMS_HPP"), type=Path
    )
    parser.add_argument("--write-report", action="store_true")
    parser.add_argument("--list-ids", action="store_true")
    parser.add_argument("--capture-action-sources", type=Path, metavar="CRYSTAL_ROOT")
    args = parser.parse_args()
    if args.capture:
        if args.capture_action_sources is None:
            parser.error("--capture requires --capture-action-sources")
        packet = capture(ROOT, *args.capture, args.capture_action_sources)
    elif args.capture_action_sources:
        packet = read(ROOT / PACKET)
        packet["action_sources"] = capture_action_sources(args.capture_action_sources)
    if args.capture or args.capture_action_sources:
        (ROOT / PACKET).write_text(
            json.dumps(packet, ensure_ascii=False, indent=2) + "\n"
        )
    outcomes = {}
    records = plan(ROOT, None, outcomes)
    result = {
        "counts": dict(sorted(Counter(outcomes.values()).items())),
        "profiles_sha256": hashlib.sha256(
            json.dumps(records, sort_keys=True).encode()
        ).hexdigest(),
    }
    if args.write_report or args.list_ids:
        result["outcomes"] = dict(sorted(outcomes.items()))
    if args.write_report:
        (ROOT / REPORT).write_text(json.dumps(result, sort_keys=True, indent=2) + "\n")
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
