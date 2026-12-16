"""Carry admitted timed definitions into the native server provider.

Values/transform pairs are already owned by TIMED-CONTENT-1. The small admission
completion uses Canary 47dfd51 items.xml: nonstackable wearable boots/amulet, no
container, extra slot, vocation or level restriction. Worn boots remain repair-only.
"""

import copy
import hashlib
import json
import sys
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_profile_composition import encode_native_profile

# I05 skill rings: power 3050 -> 3087 fist +4 (TibiaWiki overrides stale Crystal +6;
# Monk Vocation Update 2025-04-08, TibiaWiki Power Ring history: +6 -> +4).
# Crystal 201189f8 data/items/items.xml supplies the pairs and durations
# (:6927-6936, :7339-7350), sword 3091 -> 3094, axe 3092 -> 3095, club 3093 -> 3096 skill 4
# (:7392-7457); each active form lasts 1800 s with stopduration on the base.
SKILL_RINGS = {3050: 3087, 3091: 3094, 3092: 3095, 3093: 3096}

IDS = (
    {3051, 3053, 3081, 3088, 3089, 3090, 3097, 3099, 3549, 6529, 6530}
    | set(SKILL_RINGS)
    | set(SKILL_RINGS.values())
)
# Crystal 201189f8 data/items/items.xml:6317-6349.
TORCH_STAGES = {2921: 500, 2922: 500, 2923: 450, 2924: 500, 2925: 400, 2926: 350}
SKILL_RING_KEYS = {
    f"oteryn:item.tibia.i{i}" for i in set(SKILL_RINGS) | set(SKILL_RINGS.values())
}

# Blue and green plasma items retain custody in their base form. The active
# definitions supply the banked timer and the worn modifiers.
PLASMA_PAIRS = {23529: 23530, 23531: 23532, 23542: 23526, 23543: 23527}
PLASMA_IDS = set(PLASMA_PAIRS) | set(PLASMA_PAIRS.values())

# Global requirements and stats are cross-checked in the g2-itimed evidence.
PLASMA = {
    23529: 23530,
    23531: 23532,
    23533: 23534,
    23542: 23526,
    23543: 23527,
    23544: 23528,
    50150: 50151,
    50152: 50153,
}
PRISMATIC = 16114
ARBOREAL = 39186
# The Rookie Guard: Hyacinth grants the carried Star Ring (Crystal 201189f8 hyacinth.lua:133).
# Pinned Canary 04b83b51 items.xml:30620-30646 (the donor read below; the TIMED packet
# already carries both rows): 12669 stopduration, transformequipto 12670; 12670
# duration 600, transformdeequipto 12669, decayTo 0, and no regeneration attribute.
STAR_RING = 12669
PLASMA_EXPIRY_UPDATES = {base: worn for base, worn in PLASMA.items() if base not in PLASMA_PAIRS}
EQUIP_EXPIRY_PAIRS = {
    PRISMATIC: 16264,
    **PLASMA_EXPIRY_UPDATES,
    ARBOREAL: 39187,
    STAR_RING: 12670,
}


def known(value):
    return {"state": "KNOWN", "value": value}


def equip_expiry_updates(root, records, pairs=EQUIP_EXPIRY_PAIRS):
    """Project both forms of each pair after the existing custody owners."""
    sys.path.insert(0, str(root / "tools/content-schema/item-authoring"))
    from crystal_equipment_slice import REGENERATION
    from lower_equip_abilities_packet import (
        canary_modifiers,
        canary_pin,
        canary_resistances,
        load_canary_top_level,
    )
    from srx1_profile_updates import compact_item_record

    canary_pin()
    donor = load_canary_top_level()
    needed = set(pairs) | set(pairs.values())
    keys = {f"oteryn:item.tibia.i{i}": i for i in needed}
    definitions = {}
    for path in (root / "content/items/definitions").glob("items-*.json"):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            if definition["identity"]["key"] in keys:
                definitions[keys[definition["identity"]["key"]]] = definition
    bindings = {
        int(row["external_id"]): row
        for row in json.loads(
            (root / "imports/crystalserver/bindings/items.json").read_bytes()
        )["bindings"]
        if row["target"]["key"] in keys and row["disposition"] == "EXACT"
    }
    existing = {
        keys[row["production_definition"]["production_key"]]: row
        for row in records
        if row["production_definition"]["production_key"] in keys
    }
    if definitions.keys() != needed or bindings.keys() != needed:
        raise ValueError("TIMED_EQUIP_EXPIRY_EXACT_IDENTITIES")

    def profile(item_id):
        definition = definitions[item_id]
        identity = definition["identity"]
        binding = bindings[item_id]
        if binding["target"] != identity:
            raise ValueError(f"TIMED_EQUIP_EXPIRY_BINDING:{item_id}")
        return {
            "authoring": {"item": identity},
            "semantics": copy.deepcopy(definition["semantics"]),
            "attributes": {"speed_bonus": 0},
            "admission": {
                "materializable": True,
                "stack_class": "NonStackable",
                "legal_destinations": ["CharacterInventory", "Ground"],
            },
            "production_definition": {
                "family": "Item",
                "production_key": identity["key"],
                "revision_ref": identity["revision"],
            },
            "production_binding": binding,
        }

    def align_edge(semantics, item_id, kind, target_id):
        definition = definitions[item_id]["semantics"]["use_transform"]
        edge = next(
            row for row in definition["value"]["targets"] if row["kind"] == kind
        )
        target = definitions[target_id]["identity"]
        if edge["target"] != known(
            {"key": target["key"], "revision": target["revision"]}
        ):
            raise ValueError(f"TIMED_EQUIP_EXPIRY_EDGE:{item_id}:{kind}")
        if semantics.get("use_transform", {}).get("state") != "KNOWN":
            # Native admission requires the complete ordered set of transform slots.
            semantics["use_transform"] = copy.deepcopy(definition)
            return
        targets = semantics["use_transform"]["value"]["targets"]
        for position, current in enumerate(targets):
            if current["kind"] == kind:
                if current["target"]["state"] == "KNOWN" and current != edge:
                    raise ValueError(
                        f"TIMED_EQUIP_EXPIRY_EDGE_CONFLICT:{item_id}:{kind}"
                    )
                targets[position] = copy.deepcopy(edge)
                return
        raise ValueError(f"TIMED_EQUIP_EXPIRY_MISSING_EDGE:{item_id}:{kind}")

    projected = {}
    for base_id, worn_id in pairs.items():
        attrs = donor[worn_id]
        if (
            donor[base_id]["transformequipto"] != str(worn_id)
            or donor[base_id]["stopduration"] != "1"
            or attrs["transformdeequipto"] != str(base_id)
        ):
            raise ValueError(f"TIMED_EQUIP_EXPIRY_DONOR_EDGE:{base_id}")
        base = (
            profile(base_id)
            if base_id not in existing
            else copy.deepcopy(existing[base_id])
        )
        worn = (
            profile(worn_id)
            if worn_id not in existing
            else copy.deepcopy(existing[worn_id])
        )
        base_semantics, worn_semantics = base["semantics"], worn["semantics"]
        timer = worn_semantics["temporal"]["value"]
        expiry = attrs["decayto"]
        decay_target = timer["decay_target"].get("value")
        if (
            timer["duration"] != known(int(attrs["duration"]) * 1000)
            or timer["consumption_mode"] != known("AUTHORITATIVE_ACTIVE_TIME_BUDGET")
            or timer["stop_duration"] != known(True)
            or (expiry == "0" and decay_target is not None)
            or (
                expiry != "0"
                and decay_target
                != {
                    "key": f"oteryn:item.tibia.i{expiry}",
                    "revision": "definition-r1",
                }
            )
        ):
            raise ValueError(f"TIMED_EQUIP_EXPIRY_TIMER:{worn_id}")
        align_edge(base_semantics, base_id, "EQUIP", worn_id)
        align_edge(worn_semantics, worn_id, "DEEQUIP", base_id)
        if base_id == PRISMATIC:
            # Both wiki infoboxes give level 120 with unrestricted vocation.
            for pattern in base_semantics["equipment"]["value"]["patterns"]["value"]:
                pattern["vocations"] = known([])
            base_semantics["container"] = {"state": "NOT_APPLICABLE"}
            base_semantics["stack"] = known(
                {
                    "stackable": known(False),
                    "stack_max": {"state": "NOT_APPLICABLE"},
                }
            )
        if worn_id not in existing:
            for group in ("equipment", "stack", "container", "physical"):
                worn_semantics[group] = copy.deepcopy(base_semantics[group])
        if base_id in PLASMA:
            _, modifiers = canary_modifiers(
                {key: value for key, value in attrs.items() if key not in REGENERATION}
            )
            _, resistances = canary_resistances(attrs)
            if (
                not isinstance(modifiers, list)
                or resistances is not None
                and not isinstance(resistances, list)
            ):
                raise ValueError(f"TIMED_EQUIP_EXPIRY_DONOR_ABILITIES:{worn_id}")
            for attribute, (kind, parameter) in REGENERATION.items():
                if attribute in attrs:
                    modifiers.append(
                        {
                            "kind": kind,
                            "parameter": known(
                                {"kind": parameter, "value": int(attrs[attribute])}
                            ),
                            "evaluation_phase": {"state": "UNKNOWN"},
                            "priority": {"state": "UNKNOWN"},
                            "target_domain": {"state": "UNKNOWN"},
                        }
                    )
            worn_semantics["skill_modifiers"] = known(
                {
                    "modifiers": known(sorted(modifiers, key=lambda row: row["kind"])),
                }
            )
            base_semantics["skill_modifiers"] = known({"modifiers": known([])})
            # The equipment-effects owner reads protection from the carried identity.
            if resistances:
                for semantics in (base_semantics, worn_semantics):
                    semantics["protection"] = known(
                        {
                            "armor": {"state": "UNKNOWN"},
                            "resistances": known(resistances),
                        }
                    )
        if base_id == ARBOREAL:
            # The worn view contributes the normal magic boost. Preserve the
            # carried profile's other effects, which the worn view does not add.
            modifiers = base_semantics["skill_modifiers"]["value"]["modifiers"]["value"]
            modifiers[:] = [
                row for row in modifiers if row["kind"] != "MAGIC_LEVEL_POINTS"
            ]
        for item_id, row in ((base_id, base), (worn_id, worn)):
            if row != existing.get(item_id):
                compact_item_record(row)
            projected[row["production_definition"]["production_key"]] = row
    return projected


def check_base_plasma():
    from qengine_reward_item_profiles import PROFILE
    from register_spell_families import NATIVE_MANIFEST, provider_order, spell_import

    root = Path(__file__).resolve().parents[2]
    predecessor = json.loads((root / PROFILE).read_bytes())
    old_timed_keys = {item_key(item_id) for item_id in IDS | set(PLASMA_PAIRS.values())}
    predecessor["records"] = [
        row
        for row in predecessor["records"]
        if row["production_definition"]["production_key"] not in old_timed_keys
    ]
    generated = {
        PROFILE: spell_import.canonical_bytes(predecessor),
        NATIVE_MANIFEST: (root / NATIVE_MANIFEST).read_bytes(),
    }
    admit(
        root,
        generated,
        PROFILE,
        NATIVE_MANIFEST,
        provider_order,
        spell_import.canonical_bytes,
    )
    emitted = {
        row["production_definition"]["production_key"]: row
        for row in json.loads(generated[PROFILE])["records"]
    }
    for base_id, active_id in PLASMA_PAIRS.items():
        base = emitted[item_key(base_id)]
        active = emitted[item_key(active_id)]
        if (
            base["admission"] != active["admission"]
            or base["semantics"]["equipment"] != active["semantics"]["equipment"]
            or not any(
                transform["kind"] == "EQUIP"
                and transform["target"]
                == {
                    "state": "KNOWN",
                    "value": {"key": item_key(active_id), "revision": "definition-r1"},
                }
                for transform in base["semantics"]["use_transform"]["value"]["targets"]
            )
        ):
            raise SystemExit(f"Plasma equipped form cannot resolve from base {base_id}")
    print(f"Plasma timers: verified {len(PLASMA_PAIRS)} native Item pairs")


def main():
    import argparse

    from house_decoration_actions import PROFILES as HOUSE_PROFILES, apply_top_order
    from srx1_profile_updates import PATH, encode_updates

    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--write-timed", action="store_true")
    action.add_argument("--check-timed", action="store_true")
    action.add_argument("--check-plasma", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    manifest_path = root / "content/spells.manifest.json"
    manifest_raw = manifest_path.read_bytes()
    manifest = json.loads(manifest_raw)
    provider = (root / "content" / manifest["item_profiles"]["path"]).read_bytes()
    updates_path = root / PATH
    before = updates_path.read_bytes()
    updates = json.loads(before)
    if updates["base_sha256"] != hashlib.sha256(provider).hexdigest() or (
        manifest["item_profiles"]["sha256"] != updates["base_sha256"]
    ):
        raise SystemExit("TIMED_EQUIP_EXPIRY_BASE_PIN")
    pairs = PLASMA_EXPIRY_UPDATES if args.check_plasma else EQUIP_EXPIRY_PAIRS
    base = {
        row["production_definition"]["production_key"]: row
        for row in json.loads(provider)["records"]
    }
    projected = equip_expiry_updates(root, base.values(), pairs)
    apply_top_order(projected.values(), json.loads((root / HOUSE_PROFILES).read_bytes()))
    merged = {
        row["production_definition"]["production_key"]: row
        for row in updates["records"]
    }
    if len(merged) != len(updates["records"]):
        raise SystemExit("TIMED_EQUIP_EXPIRY_DUPLICATE_UPDATE")
    for key, row in projected.items():
        if base.get(key) == row:
            merged.pop(key, None)
        else:
            merged[key] = row
    updates["records"] = [
        merged[key]
        for key in sorted(
            merged,
            key=lambda key: (
                key.endswith(".i40450"),
                int(key.rsplit(".i", 1)[1]),
            ),
        )
    ]
    after = encode_updates(updates)
    if len(after) > 200_000 or len(merged) > 128:
        raise SystemExit("TIMED_EQUIP_EXPIRY_UPDATE_BOUNDS")
    manifest["item_profile_updates"]["sha256"] = hashlib.sha256(after).hexdigest()
    manifest_after = encode_updates(manifest)
    if args.write_timed:
        updates_path.write_bytes(after)
        manifest_path.write_bytes(manifest_after)
    elif before != after or manifest_raw != manifest_after:
        raise SystemExit("TIMED_EQUIP_EXPIRY_UPDATE_DRIFT")
    print(f"{len(pairs)} timed equip/expiry pairs verified")
    if args.check_plasma:
        check_base_plasma()


def item_key(item_id):
    return f"oteryn:item.tibia.i{item_id}"


def plasma_profiles(root, definitions, bindings):
    from crystal_equipment_slice import REGENERATION
    from grizzly_shop_profiles import accepted_first
    from lower_equip_abilities_packet import CANARY_MODIFIER_POINTS
    from qengine_reward_item_profiles import CLIENT, CLIENT_SHA, XML, XML_SHA, source

    xml = (root / XML).read_bytes()
    client = (root / CLIENT).read_bytes()
    if (hashlib.sha256(xml).hexdigest(), hashlib.sha256(client).hexdigest()) != (
        XML_SHA,
        CLIENT_SHA,
    ):
        raise ValueError("PLASMA_SOURCE_PIN")
    nodes = source.xml_index(xml)
    physical = {
        row["server_item_id"]: row
        for row in source.policies(client, xml, set(PLASMA_PAIRS))
    }
    objects = source.engine_items.load_appearance_objects(client)
    modifier_types = {
        attr: (kind, "SIGNED_POINTS") for attr, kind in CANARY_MODIFIER_POINTS.items()
    }
    modifier_types.update(REGENERATION)
    records = []
    for base_id, active_id in PLASMA_PAIRS.items():
        base = definitions[item_key(base_id)]
        active = definitions[item_key(active_id)]
        inactive_attrs = source.attrs(nodes[base_id])
        active_attrs = source.attrs(nodes[active_id])
        if (
            inactive_attrs.get("transformequipto") != str(active_id)
            or inactive_attrs.get("stopduration") != "1"
            or active_attrs.get("transformdeequipto") != str(base_id)
            or active_attrs.get("duration") != "1800"
            or active_attrs.get("decayto") != "0"
        ):
            raise ValueError(f"PLASMA_TIMER_SOURCE_DRIFT:{active_id}")
        for definition, kind, target in (
            (base, "EQUIP", active),
            (active, "DEEQUIP", base),
        ):
            transforms = definition["semantics"]["use_transform"]["value"]["targets"]
            if not any(
                transform["kind"] == kind
                and transform["target"]
                == source.K(
                    {field: target["identity"][field] for field in ("key", "revision")}
                )
                for transform in transforms
            ):
                raise ValueError(f"PLASMA_CANONICAL_TRANSFORM_DRIFT:{active_id}")
        semantics = copy.deepcopy(active["semantics"])
        base_profile = source.profile(
            base_id, nodes[base_id], objects[base_id], physical[base_id], bindings, None
        )
        if base_profile["admission"] != {
            "materializable": True,
            "stack_class": "NonStackable",
            "legal_destinations": ["CharacterInventory", "Ground"],
        }:
            raise ValueError(f"PLASMA_BASE_CUSTODY_DRIFT:{base_id}")
        for group in ("physical", "stack", "container"):
            semantics[group] = base_profile["semantics"][group]
        semantics["equipment"] = accepted_first(
            semantics["equipment"], base["semantics"]["equipment"]
        )
        semantics["temporal"]["value"]["decay_target"] = source.NA
        if semantics["temporal"]["value"] != {
            "consumption_mode": source.K("AUTHORITATIVE_ACTIVE_TIME_BUDGET"),
            "duration": source.K(int(active_attrs["duration"]) * 1000),
            "stop_duration": source.K(True),
            "decay_target": source.NA,
        }:
            raise ValueError(f"PLASMA_CANONICAL_TIMER_DRIFT:{active_id}")
        semantics["protection"] = source.K(
            {"armor": source.K(0), "resistances": source.K([])}
        )
        semantics["skill_modifiers"] = source.K(
            {
                "modifiers": source.K(
                    [
                        {
                            "kind": kind,
                            "parameter": source.K(
                                {"kind": parameter, "value": int(active_attrs[attr])}
                            ),
                            "evaluation_phase": source.U,
                            "priority": source.U,
                            "target_domain": source.U,
                        }
                        for attr, (kind, parameter) in sorted(modifier_types.items())
                        if attr in active_attrs
                    ]
                )
            }
        )
        binding = bindings[str(active_id)]
        if binding["disposition"] != "EXACT" or binding["target"] != active["identity"]:
            raise ValueError(f"PLASMA_ACTIVE_BINDING_DRIFT:{active_id}")
        records.append(
            {
                "authoring": {"item": active["identity"]},
                "semantics": semantics,
                "attributes": base_profile["attributes"],
                "admission": base_profile["admission"],
                "production_definition": {
                    "family": "Item",
                    "production_key": item_key(active_id),
                    "revision_ref": active["identity"]["revision"],
                },
                "production_binding": binding,
                "production_binding_qualification": None,
            }
        )
    return records


def load_definitions(root, required):
    definitions = {}
    for path in (root / "content/items/definitions").glob("items-*.json"):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            if definition["identity"]["key"] in required:
                definitions[definition["identity"]["key"]] = definition
    if definitions.keys() != required:
        raise ValueError("TIMED_PROFILE_DEFINITIONS_MISSING")
    return definitions


def admit(root, generated, profile_path, manifest_path, order, canonical):
    document = json.loads(generated[profile_path])
    bindings = json.loads(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )["bindings"]
    # The dragon hoard grants the active life ring directly. The callback provider
    # already admits its base, so use 3052 only as the source of wearable facts.
    life_ring_base = "oteryn:item.tibia.i3052"
    definitions = load_definitions(
        root, {item_key(i) for i in IDS | PLASMA_IDS | TORCH_STAGES.keys()} | {life_ring_base}
    )
    plasma = plasma_profiles(
        root, definitions, {row["external_id"]: row for row in bindings}
    )
    existing = {
        row["production_definition"]["production_key"] for row in document["records"]
    }
    for record in plasma:
        if record["production_definition"]["production_key"] in existing:
            raise ValueError("PLASMA_ACTIVE_PROFILE_DUPLICATE")
    document["records"].extend(plasma)
    life_ring = definitions.pop(life_ring_base)["semantics"]
    for key, source in sorted(definitions.items()):
        item_id = int(key.rsplit(".i", 1)[1])
        if item_id not in IDS | TORCH_STAGES.keys():
            continue
        if any(
            row["production_definition"]["production_key"] == key
            for row in document["records"]
        ):
            raise ValueError("TIMED_PROFILE_DUPLICATE")
        binding = next(row for row in bindings if row["target"] == source["identity"])
        if binding["disposition"] != "EXACT":
            raise ValueError("TIMED_PROFILE_BINDING")
        semantics = copy.deepcopy(source["semantics"])
        # TIMEDITEMS2-1: the inactive time ring has no speed ability. The active
        # form carries the admitted +30 modifier and inherits the base wearability.
        # Canary items.xml: 3053 -> 3090, speed=30, duration=600, deequip=3053.
        if key == "oteryn:item.tibia.i3053":
            semantics["skill_modifiers"] = {"state": "UNKNOWN"}
        if key in ("oteryn:item.tibia.i3089", "oteryn:item.tibia.i3090"):
            base = (
                life_ring
                if key == "oteryn:item.tibia.i3089"
                else definitions["oteryn:item.tibia.i3053"]["semantics"]
            )
            for group in ("equipment", "stack", "physical"):
                semantics[group] = copy.deepcopy(base[group])
        # I05: Crystal 201189f8 data/items/items.xml:7458-7489: dwarven ring 3097 ->
        # 3099, suppressdrunk=1, duration=3600, stopduration on the base, deequip=3097,
        # decayTo=0. TibiaWiki (Global) agrees: one hour, any vocation. The active
        # form carries the definition's SUPPRESS_DRUNK and inherits base wearability.
        # I05: a skill ring's base carries no skill in Crystal (only transformequipto and
        # stopduration); the active form keeps its definition skill and inherits base wearability.
        if key in {f"oteryn:item.tibia.i{i}" for i in SKILL_RINGS}:
            semantics["skill_modifiers"] = {"state": "UNKNOWN"}
        for base_id, active_id in SKILL_RINGS.items():
            if key == f"oteryn:item.tibia.i{active_id}":
                base = definitions[f"oteryn:item.tibia.i{base_id}"]["semantics"]
                for group in ("equipment", "stack", "physical"):
                    semantics[group] = copy.deepcopy(base[group])
        if key == "oteryn:item.tibia.i3099":
            base = definitions["oteryn:item.tibia.i3097"]["semantics"]
            for group in ("equipment", "stack", "physical"):
                semantics[group] = copy.deepcopy(base[group])
        # ENERGY-RING-1: the active form inherits the wiki's existing wearable facts,
        # including KNIGHT/MONK/PALADIN (never Canary's older vocation list).
        # Pinned Canary 04b83b51 data/items/items.xml: 3051 -> 3088, manashield=1,
        # duration=600, deequip=3051, decayTo=0. Timed promotion already carries
        # the duration and pair; only complete the active form's equipment facts.
        # Global's 2:1 rule is domain logic, not a new content/schema attribute:
        # https://www.tibia.com/news/?subtopic=newsarchive&id=8833
        if key == "oteryn:item.tibia.i3088":
            base = definitions["oteryn:item.tibia.i3051"]["semantics"]
            for group in ("equipment", "stack", "physical"):
                semantics[group] = copy.deepcopy(base[group])
            semantics["skill_modifiers"] = {
                "state": "KNOWN",
                "value": {
                    "modifiers": {
                        "state": "KNOWN",
                        "value": [
                            {
                                "kind": "MANA_SHIELD",
                                "parameter": {
                                    "state": "KNOWN",
                                    "value": {"kind": "BOOLEAN", "value": True},
                                },
                                "evaluation_phase": {"state": "UNKNOWN"},
                                "priority": {"state": "UNKNOWN"},
                                "target_domain": {"state": "UNKNOWN"},
                            }
                        ],
                    }
                },
            }
        if item_id in TORCH_STAGES:
            # The physical torch clock owns every stage regardless of custody.
            semantics["physical"]["value"]["weight"] = known(TORCH_STAGES[item_id])
            semantics["temporal"] = {"state": "NOT_APPLICABLE"}
            semantics["use_transform"] = {"state": "NOT_APPLICABLE"}
        semantics["container"] = {"state": "NOT_APPLICABLE"}
        semantics["stack"] = {
            "state": "KNOWN",
            "value": {
                "stackable": {"state": "KNOWN", "value": False},
                "stack_max": {"state": "NOT_APPLICABLE"},
            },
        }
        if key != "oteryn:item.tibia.i6530" and item_id not in TORCH_STAGES:
            for pattern in semantics["equipment"]["value"]["patterns"]["value"]:
                if key not in ("oteryn:item.tibia.i3051", "oteryn:item.tibia.i3088"):
                    pattern["vocations"] = {"state": "KNOWN", "value": []}
                if (
                    key
                    in (
                        "oteryn:item.tibia.i3053",
                        "oteryn:item.tibia.i3089",
                        "oteryn:item.tibia.i3090",
                        "oteryn:item.tibia.i3097",
                        "oteryn:item.tibia.i3099",
                    )
                    or key in SKILL_RING_KEYS
                ):
                    pattern["vocations"]["value"] = [
                        "DRUID",
                        "KNIGHT",
                        "MONK",
                        "PALADIN",
                        "SORCERER",
                    ]
                pattern["level"] = {"state": "KNOWN", "value": 0}
        document["records"].append(
            {
                "authoring": {"item": source["identity"]},
                "semantics": semantics,
                "attributes": {
                    "speed_bonus": 30 if key == "oteryn:item.tibia.i3090" else 0
                },
                "admission": {
                    "materializable": True,
                    "stack_class": "NonStackable",
                    "legal_destinations": ["CharacterInventory", "Ground"],
                },
                "production_definition": {
                    "family": "Item",
                    "production_key": key,
                    "revision_ref": source["identity"]["revision"],
                },
                "production_binding": binding,
                "production_binding_qualification": None,
            }
        )
    document["records"].sort(key=order)
    data = encode_native_profile(document)
    generated[profile_path] = data
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(data).hexdigest()
    generated[manifest_path] = canonical(manifest)


if __name__ == "__main__":
    main()
