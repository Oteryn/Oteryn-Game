"""Reconcile Reference Item admission with existing exact native inventory policy.

The Reference header admits a Physical Item with CharacterInventory capability
when materializable is true and stack_class is NonStackable or StackCapable.
Any typed stack facts must agree with that class. A known stackable=true also
needs a positive maximum. See project.rs:699 and reference_playable.rs:1755,1836
under crates/gameplay/content/src/content/.

Native inventory independently requires the exact active-generation profile.
Use its admitted stack shape and pinned appearance flags for portability,
with the corrected Global Cyclopedia weight where captured. Keep map owners,
admissions, represented conflicts and specialized fields under their current
owners. D82 caps a supported native stack at 100.
"""

import argparse
import copy
import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

import d289_holds
from engine_items import load_appearance_objects
from lower_client_physical_packet import CLIENT, CLIENT_SHA
from lower_wiki_stats_packet import known

ROOT = Path(__file__).resolve().parents[3]
PREFIX = "oteryn:item.tibia.i"
UNKNOWN = {"state": "UNKNOWN"}
PORTABLE_CUSTODY_PACKET = (
    "tools/content-schema/native-gameplay/itemcap-portable-source.json"
)
PORTABLE_CUSTODY_GROUPS = ("classification", "container", "charges", "temporal")
NATIVE_PROVIDERS = (
    "item_profiles",
    "item_profile_updates",
    "starting_loadout_item_profiles",
)
# These published taxonomy proofs pin a navigation-only Reference header.
NAVIGATION_PROOFS = (
    "tools/content-migration/samples/engine-family-navigation-265.json",
    "tools/content-migration/samples/navigation-seven-20261001.json",
    "tools/content-migration/samples/official-rule-only-navigation-six.json",
    "imports/tibiawiki/facts/items-bounded7-navigation-20261002.json",
    "imports/tibiawiki/facts/items-external-family18-20261001.json",
)
COOKBOOK = "content/quests/hot-cuisine-batch3.json"
FORGE_PROOF = (
    "docs/agents/evidence/OTV2-20261002-item-forge3332-source-qualification-v2.json"
)
MODIFIER_RECEIPT = "docs/agents/evidence/OTV2-20261002-item-numeric-modifier17-current-receipt-v13.json"
MAIL_FACTS = "tools/content-schema/native-gameplay/mail-item-facts.json"
QUEST_REWARDS = "tools/content-schema/native-gameplay/qengine-reward-item-profiles.json"
WRITABLE_PROFILES = "content/items/writable-profiles.json"
WRITING_ADMISSION = "tools/content-schema/native-gameplay/writing-item-profiles.json"
TASK_BOARD_PROFILES = (
    "tools/content-schema/native-gameplay/task-board-item-profiles.json"
)


def group_value(record, name):
    group = record.get("semantics", {}).get(name, UNKNOWN)
    return group["value"] if group["state"] == "KNOWN" else {}


def known_value(group, field):
    leaf = group.get(field, UNKNOWN)
    return leaf["value"] if leaf["state"] == "KNOWN" else None


def qualify(definition, *, flags, profile, global_weight, routed, header_hold=None):
    """Return a reconciled definition or the first reason to hold its admission."""
    identity = definition["identity"]
    key = identity["key"]
    if definition["materializable"]:
        return None, "already_materializable"
    if routed:
        return None, "world_owned"
    if key in d289_holds.NATIVE_CORE_HOLD_KEYS:
        return None, "sealed_native_core"
    if flags is None:
        return None, "missing_appearance"
    if not flags.get("flags.take") or flags.get("flags.unmove"):
        return None, "nonportable_appearance"
    if profile is None:
        return None, "missing_native_profile"
    target = {
        "family": identity["family"],
        "production_key": key,
        "revision_ref": identity["revision"],
    }
    binding = profile["production_binding"]
    if (
        profile["production_definition"] != target
        or binding["disposition"] != "EXACT"
        or binding["target"] != identity
    ):
        return None, "native_identity_mismatch"
    admission = profile["admission"]
    if (
        not admission["materializable"]
        or "CharacterInventory" not in admission["legal_destinations"]
    ):
        return None, "native_inventory_not_admitted"

    physical = group_value(profile, "physical")
    if known_value(physical, "pickupable") is not True or physical.get(
        "movable", UNKNOWN
    ) not in (UNKNOWN, known(True)):
        return None, "native_portability_conflict"
    weight = known_value(physical, "weight")
    if type(weight) is not int or not 0 <= weight <= 0xFFFFFFFF:
        return None, "native_weight_unresolved"
    if global_weight is not None and weight != global_weight:
        return None, "native_weight_conflict"

    stack = group_value(profile, "stack")
    stackable = known_value(stack, "stackable")
    stack_class = admission["stack_class"]
    maximum = known_value(stack, "stack_max")
    if (
        type(stackable) is not bool
        or stack_class != ("StackCapable" if stackable else "NonStackable")
        or (stackable and (type(maximum) is not int or not 1 <= maximum <= 100))
    ):
        return None, "native_stack_unresolved"
    if stackable != flags.get("flags.cumulative", False):
        return None, "appearance_stack_conflict"
    if definition["stack_class"] not in ("Unknown", stack_class):
        return None, "retained_stack_conflict"

    # Only fill accepted core leaves. A known disagreement needs its own owner.
    facts = {
        "physical": {
            "movable": known(True),
            "pickupable": known(True),
            "weight": known(weight),
        },
        "stack": {
            "stackable": known(stackable),
            "stack_max": stack.get("stack_max", UNKNOWN),
        },
    }
    updated = copy.deepcopy(definition)
    semantics = updated.setdefault("semantics", {})
    for group, leaves in facts.items():
        existing = semantics.get(group, UNKNOWN)
        if existing["state"] not in ("UNKNOWN", "KNOWN"):
            return None, f"retained_{group}_conflict"
        retained = existing.get("value", {})
        for field, value in leaves.items():
            if value == UNKNOWN and field in retained:
                continue
            if retained.get(field, UNKNOWN) not in (UNKNOWN, value):
                return None, f"retained_{group}_conflict"
            retained[field] = value
        semantics[group] = known(retained)

    if header_hold:
        return None, header_hold
    updated["stack_class"] = stack_class
    updated["materializable"] = True
    return updated, None


def read(path):
    return json.loads(path.read_bytes())


def checked(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"source digest drift: {path}")
    return data


def header_holds(root, ground_carriers):
    from quest_callback_profiles import _requested_inputs

    holds = {
        row["target"]["key"]: "sealed_navigation_header"
        for path in NAVIGATION_PROOFS
        for row in read(root / path)["records"]
    }
    # The cookbook witness compares the whole row. Forge and modifier receipts
    # guard the header. Mail, quest rewards and writing own the transition from a
    # Ground-only writable carrier to portable custody.
    keys = {
        ingredient["item"]
        for recipe in read(root / COOKBOOK)["recipes"]
        for ingredient in [*recipe["ingredients"], recipe["reward"]]
    }
    keys.add(read(root / FORGE_PROOF)["target"]["key"])
    keys.update(
        f"{PREFIX}{identifier}"
        for identifier in read(root / MODIFIER_RECEIPT)["closed_ids"]
    )
    keys.update(f"{PREFIX}{row['id']}" for row in read(root / MAIL_FACTS)["rows"])
    quest_rewards = read(root / QUEST_REWARDS)
    reward_keys = {
        row["production_definition"]["production_key"]
        for row in quest_rewards["records"] + quest_rewards["custody_promotions"]
    }
    keys.update(
        row["item"]["key"]
        for row in read(root / WRITABLE_PROFILES)["records"]
        if row["item"]["key"] in reward_keys
    )
    keys.update(
        row["production_definition"]["production_key"]
        for row in read(root / WRITING_ADMISSION)["records"]
        if row["production_definition"]["production_key"] in ground_carriers
    )
    # The authored callback's XML custody path depends on the Reference header.
    # Keep that path so its richer native mechanics survive ordinary composition.
    # The Ulala offering takes the lizard leather whose header the existing
    # gathering provider already admits.
    _, authored_items, _ = _requested_inputs(root)
    # The task board pins the lowered definition of its cohort. An authored
    # callback that only names one of those Items reuses that admission.
    task_board = {
        row["key"] for row in read(root / TASK_BOARD_PROFILES)["canonical_inputs"]
    }
    # An Item that only the Beregar railway names keeps its Global admission;
    # the railway reuses it. Items another authored owner names stay sealed.
    _, without_railway, _ = _requested_inputs(root, railway=False)
    railway = set(authored_items) - set(without_railway)
    keys.update(set(authored_items) - task_board - railway - {f"{PREFIX}5876"})
    for key in keys:
        holds.setdefault(key, "sealed_owner_header")
    return holds


def sources(root, *, native_outputs=None):
    # The standalone authoring command uses the same capture reader as both generators.
    migration = str(ROOT / "tools/content-migration")
    if migration not in sys.path:
        sys.path.append(migration)
    from import_cyclopedia_global import load_weights

    content = root / "content"

    def native_bytes(path):
        if native_outputs is not None:
            return native_outputs[f"content/{path}"]
        return (content / path).read_bytes()

    manifest = json.loads(native_bytes("spells.manifest.json"))
    profiles = {}
    ground_carriers = set()
    for provider in NATIVE_PROVIDERS:
        pin = manifest[provider]
        raw = native_bytes(pin["path"])
        if hashlib.sha256(raw).hexdigest() != pin["sha256"]:
            raise ValueError(f"source digest drift: {content / pin['path']}")
        rows = json.loads(raw)["records"]
        for row in rows:
            identity = row["production_definition"]
            key = identity["production_key"]
            if key in profiles and (
                provider != "item_profile_updates"
                or profiles[key]["production_definition"] != identity
            ):
                raise ValueError(f"unexpected native profile collision: {key}")
            profiles[key] = row
            if (
                provider == "item_profiles"
                and not row["admission"]["materializable"]
                and row["admission"]["legal_destinations"] == ["Ground"]
            ):
                ground_carriers.add(key)

    routes = set()
    for family in ("objects", "terrain"):
        for shard in sorted((content / "world" / family).glob("*.json")):
            for row in read(shard).get("records", []):
                if pointer := row.get("provenance", {}).get("item_pointer"):
                    routes.add(pointer["key"])
    appearances = load_appearance_objects(checked(root / CLIENT, CLIENT_SHA))
    return (
        profiles,
        routes,
        appearances,
        load_weights(root),
        header_holds(root, ground_carriers),
    )


def plan(definitions, source_facts):
    profiles, routes, appearances, weights, protected = source_facts
    admissions = {}
    holds = {}
    for definition in definitions:
        key = definition["identity"]["key"]
        suffix = key.removeprefix(PREFIX)
        if not suffix.isdecimal() or definition["materializable"]:
            continue
        identifier = int(suffix)
        lowered, reason = qualify(
            definition,
            flags=appearances.get(identifier, {}).get("flags"),
            profile=profiles.get(key),
            global_weight=weights.get(identifier),
            routed=key in routes,
            header_hold=protected.get(key),
        )
        if reason:
            holds[key] = reason
        else:
            admissions[key] = lowered
    return admissions, holds


def portable_custody_keys(root):
    packet = root / PORTABLE_CUSTODY_PACKET
    if not packet.is_file():
        return set()
    return {f"{PREFIX}{row['id']}" for row in read(packet)["candidates"]}


def apply_admissions(definitions, root, *, native_outputs=None):
    """Apply an already-qualified admission at the canonical Item writer's replay seam."""
    definitions = list(definitions)
    source_facts = sources(root, native_outputs=native_outputs)
    admissions, holds = plan(definitions, source_facts)
    # The closed ITEMCAP cohort carries complete typed custody facts. Publish
    # those alongside the header, leaving other native owners at their old seam.
    profiles = source_facts[0]
    for key in admissions.keys() & portable_custody_keys(root):
        for group in PORTABLE_CUSTODY_GROUPS:
            # A compacted native update (srx1 compact_item_record, e.g. the timed
            # Star Ring pair) omits an Unknown fact; the native decoder reads it as Unknown.
            admissions[key]["semantics"][group] = profiles[key]["semantics"].get(
                group, {"state": "UNKNOWN"}
            )
    for definition in definitions:
        if lowered := admissions.get(definition["identity"]["key"]):
            definition.update(lowered)
    return len(admissions), Counter(holds.values())


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--list-ids", action="store_true")
    args = parser.parse_args()
    index = read(args.root / "content/items/index.json")
    definitions = (
        row["definition"]
        for shard in index["shards"]
        for row in read(args.root / shard)["records"]
    )
    admissions, holds = plan(definitions, sources(args.root))
    result = {"qualifying": len(admissions), "holds": dict(Counter(holds.values()))}
    if args.list_ids:
        result.update({"admissions_by_key": sorted(admissions), "holds_by_key": holds})
    print(json.dumps(result, sort_keys=True, indent=2))


if __name__ == "__main__":
    main()
