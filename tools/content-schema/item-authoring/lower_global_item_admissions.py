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


def group_value(record, name):
    group = record.get("semantics", {}).get(name, UNKNOWN)
    return group["value"] if group["state"] == "KNOWN" else {}


def known_value(group, field):
    leaf = group.get(field, UNKNOWN)
    return leaf["value"] if leaf["state"] == "KNOWN" else None


def qualify(
    definition, *, flags, profile, global_weight, routed, navigation_only=False
):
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

    if navigation_only:
        return None, "sealed_navigation_header"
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


def sources(root):
    # The standalone authoring command uses the same capture reader as both generators.
    migration = str(ROOT / "tools/content-migration")
    if migration not in sys.path:
        sys.path.append(migration)
    from import_cyclopedia_global import load_weights

    content = root / "content"
    manifest = read(content / "spells.manifest.json")
    profiles = {}
    for provider in NATIVE_PROVIDERS:
        pin = manifest[provider]
        rows = json.loads(checked(content / pin["path"], pin["sha256"]))["records"]
        for row in rows:
            identity = row["production_definition"]
            key = identity["production_key"]
            if key in profiles and (
                provider != "item_profile_updates"
                or profiles[key]["production_definition"] != identity
            ):
                raise ValueError(f"unexpected native profile collision: {key}")
            profiles[key] = row

    routes = set()
    for family in ("objects", "terrain"):
        for shard in sorted((content / "world" / family).glob("*.json")):
            for row in read(shard).get("records", []):
                if pointer := row.get("provenance", {}).get("item_pointer"):
                    routes.add(pointer["key"])
    appearances = load_appearance_objects(checked(root / CLIENT, CLIENT_SHA))
    navigation = {
        row["target"]["key"]
        for path in NAVIGATION_PROOFS
        for row in read(root / path)["records"]
    }
    return profiles, routes, appearances, load_weights(root), navigation


def plan(definitions, source_facts):
    profiles, routes, appearances, weights, navigation = source_facts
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
            navigation_only=key in navigation,
        )
        if reason:
            holds[key] = reason
        else:
            admissions[key] = lowered
    return admissions, holds


def apply_admissions(definitions, root):
    """Apply an already-qualified admission at the canonical Item writer's replay seam."""
    definitions = list(definitions)
    admissions, holds = plan(definitions, sources(root))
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
