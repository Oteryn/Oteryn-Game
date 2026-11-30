"""Project the pinned Forgotten Server Undead Jester into canonical Creature content."""

import hashlib
import json
from decimal import Decimal

from creature_admission_stage import Mapper, Stage
from import_spell_families import canonical_bytes

SOURCE = "docs/reference/content-prep/prey-content-1/creature-source-profiles/undead_jester.json"
REPOSITORY = "otland/forgottenserver"
PIN = "098641981400f8ff89959f427f0e8718d9dd22e2"
SOURCE_KEY = "oteryn:source.forgottenserver"
REVISION = "forgottenserver-undead-jester:" + PIN
BATCH = "forgottenserver-undead-jester-r1"
KEY = "oteryn:creature.undead_jester"
SOURCE_SHA256 = "aeb4d776f8a06310c4fbd73b9fadc19c0156c7fd42976812c391f13e495decbd"
# Current identities for the older TFS item numbers. See daily-seasonal-creatures.md.
ITEMS = dict(
    zip(
        (20522, 2667, 9108, 9694, 9695, 9696, 9697, 9698, 9699, 7963),
        (18241, 3578, 8853, 8779, 8780, 8781, 8782, 8783, 8784, 901),
        strict=True,
    )
)


def ref(family, path="undead_jester"):
    return {"family": family, "key": f"canary:{family.lower()}/{path}", "revision": PIN}


def source_definition(root):
    raw = (root / SOURCE).read_bytes()
    if hashlib.sha256(raw).hexdigest() != SOURCE_SHA256:
        raise ValueError("Undead Jester source capture digest")
    document = json.loads(raw)
    (source,) = [row for row in document["sources"] if row["id"] == "tfs16"]
    if (source["repository"], source["revision"], source["git_blob"]) != (
        REPOSITORY,
        PIN,
        "f99e241a3e63cafc7a64230d6c8c41113e76544f",
    ):
        raise ValueError("Undead Jester source identity")
    return raw, document, source


def race_record(root, binding):
    _, document, source = source_definition(root)
    creature = {"family": "Creature", "key": KEY, "revision": "definition-r1"}
    if (
        binding["source_key"],
        binding["source_revision"],
        binding["identity_namespace"],
        binding["external_id"],
        binding["target"],
        binding["disposition"],
    ) != (SOURCE_KEY, REVISION, "forgottenserver/monster-file", source["path"], creature, "EXACT"):
        raise ValueError("Undead Jester race binding")
    return {
        "creature": creature,
        "race": document["tfs16_source_definition"]["root"]["attributes"]["race"],
        "disposition": "explicit",
        "source": {
            "repository": REPOSITORY,
            "revision": PIN,
            "path": source["path"],
            "sha256": source["sha256"],
        },
    }


def stage(root, reference):
    raw, document, source = source_definition(root)
    monster = document["tfs16_source_definition"]["root"]
    attrs = monster["attributes"]
    rows = {row["tag"]: row for row in monster["children"]}
    health = rows["health"]["attributes"]
    look = rows["look"]["attributes"]
    flags = {
        name: int(value)
        for row in rows["flags"]["children"]
        for name, value in row["attributes"].items()
    }
    bestiary = rows["bestiary"]["attributes"]
    melee, drunk = [row["attributes"] for row in rows["attacks"]["children"]]
    armor = rows["defenses"]["attributes"]
    (invisible,) = [row["attributes"] for row in rows["defenses"]["children"]]
    (summon,) = [row["attributes"] for row in rows["summons"]["children"]]
    voice = rows["voices"]
    loot = [row["attributes"] for row in rows["loot"]["children"]]
    item_keys = {
        row["identity"]["key"]
        for row in reference
        if row["identity"]["family"] == "Item"
    }
    item_map = {}
    for item in [int(look["corpse"]), 2886, *(int(row["id"]) for row in loot)]:
        key = f"oteryn:item.tibia.i{ITEMS.get(item, item)}"
        if key not in item_keys:
            raise ValueError(f"Undead Jester item is unbound: {key}")
        item_map[item] = key

    observations = document["wikibr_observations"]["fields"]
    targeting = rows["targetchange"]["attributes"]
    creature = {
        "identity": ref("Creature"),
        "behavior": ref("Behavior"),
        "presentation": ref("Presentation"),
        "loot": ref("Loot"),
        "display_name": attrs["name"],
        "inspection": {"description": attrs["nameDescription"]},
        "name_forms": {"article": "an"},
        "stats": {
            "initial_health": int(health["now"]),
            "max_health": int(health["max"]),
            "experience": int(attrs["experience"]),
            "speed": observations["speed"],
            "armor": int(armor["armor"]),
            "defense": int(armor["defense"]),
            "mitigation_percent": {"numerator": 1, "denominator": 5},
            "critical_chance_percent": 0,
        },
        "resistances": [
            {
                "damage_type": name,
                "reduction_percent": {"numerator": int(value), "denominator": 1},
            }
            for row in rows["elements"]["children"]
            for element, value in row["attributes"].items()
            for name in [
                {"lifedrain": "life_drain"}.get(
                    element.removesuffix("Percent"), element.removesuffix("Percent")
                )
            ]
        ],
        "immunities": {
            "damage_types": [],
            "conditions": sorted(
                name
                for row in rows["immunities"]["children"]
                for name, enabled in row["attributes"].items()
                if enabled == "1"
            ),
        },
        "bestiary": {
            "class": bestiary["class"],
            "taxonomy": "undead",
            "difficulty": bestiary["difficulty"],
            "occurrence": bestiary["occurrence"].replace(" ", "_"),
            "kill_thresholds": [
                int(bestiary[field]) for field in ("prowess", "expertise", "mastery")
            ],
            "charm_points": observations["charm_points"],
        },
        "flags": {"attackable": True, "health_hidden": False, "illusionable": False},
        "summoning": {"summonable": False, "convinceable": False, "is_familiar": False},
        "system_eligibility": {
            "prey": False,
            "exclusive_prey": False,
            "forge": False,
            "reward_boss": False,
        },
        "spawn_eligibility": {
            "period": "all",
            "ignore_period_underground": False,
            "blocked_by_nearby_players": False,
        },
        "damage_reflection": [],
        "healing_from_damage": [],
        "corpse_item": ref("Item", look["corpse"]),
        "death_residue": {"item": ref("Item", "2886"), "fluid_type": attrs["race"]},
    }
    behavior = {
        "identity": ref("Behavior"),
        "event_bindings": [],
        "movement": {
            "can_walk": True,
            "pass_through": False,
            "pushable": observations["pushable"],
            "push_items": bool(flags["canpushitems"]),
            "push_creatures": bool(flags["canpushcreatures"]),
            "field_permissions": {"energy": False, "fire": False, "poison": True},
        },
        "targeting": {
            "hostile": True,
            "can_target": True,
            "sense_invisible": True,
            "flee_health": 0,
            "target_distance_tiles": flags["targetdistance"],
            "static_attack_chance_percent": flags["staticattack"],
            "change_target": {
                "interval_ms": int(targeting["interval"]),
                "chance_percent": int(targeting["chance"]),
            },
        },
        "voices": {
            "interval_ms": int(voice["attributes"]["interval"]),
            "chance_percent": int(voice["attributes"]["chance"]),
            "entries": [
                {"text": row["attributes"]["sentence"], "mode": "say"}
                for row in voice["children"]
            ],
        },
        "summons": {
            "max_summons": int(rows["summons"]["attributes"]["maxSummons"]),
            "entries": [
                {
                    "creature": ref(
                        "Creature", summon["name"].lower().replace(" ", "_")
                    ),
                    "interval_ms": int(summon["interval"]),
                    "chance_percent": int(summon["chance"]),
                    "count": 1,
                }
            ],
        },
        "attacks": [],
        "defenses": [],
    }
    dependencies = {
        "formulas": [],
        "abilities": [],
        "effects": [],
        "documents": [],
        "loot_tables": [],
    }
    for slot, definition, range_tiles, condition, duration_ms in (
        ("attack-1", melee, 1, None, None),
        ("attack-2", drunk, int(drunk["range"]), "drunk", 10_000),
        ("defense-1", invisible, 0, "invisible", int(invisible["duration"])),
    ):
        path = f"undead_jester/{slot}"
        ability, effect = ref("Ability", path), ref("Effect", path)
        dependencies["abilities"].append(
            {
                "identity": ability,
                "kind": "melee" if condition is None else "spell",
                "range_tiles": range_tiles,
                "needs_target": range_tiles > 0,
                "needs_direction": False,
                "effects": [effect],
            }
        )
        if condition:
            dependencies["effects"].append(
                {
                    "identity": effect,
                    "operation": "condition",
                    "duration_ms": duration_ms,
                    "condition": {"type": condition, "lifetime": "fixed_duration"},
                    "presentation": (
                        {"projectile_asset_binding": "canary.appearance:missile/energy"}
                        if condition == "drunk"
                        else {
                            "impact_asset_binding": "canary.appearance:effect/mortarea"
                        }
                    ),
                }
            )
        else:
            formula = ref("Formula", path)
            dependencies["formulas"].append(
                {
                    "identity": formula,
                    "kind": "range",
                    "magnitude": {
                        "minimum": abs(int(melee["min"])),
                        "maximum": abs(int(melee["max"])),
                    },
                }
            )
            dependencies["effects"].append(
                {
                    "identity": effect,
                    "operation": "damage",
                    "damage_type": "physical",
                    "formula": formula,
                    "mitigated_by": ["armor", "shield"],
                }
            )
        group = "attacks" if slot.startswith("attack") else "defenses"
        behavior[group].append(
            {
                "ability": ability,
                "interval_ms": int(definition["interval"]),
                "chance_percent": int(definition.get("chance", 100)),
            }
        )

    presentation = {
        "appearance": {
            "asset_binding": f"canary.appearance:outfit/{look['type']}",
            "palette_bindings": [
                {
                    "slot": slot,
                    "palette_binding": f"canary.appearance:palette/{look[slot]}",
                }
                for slot in ("head", "body", "legs", "feet")
            ],
            "attachment_bindings": [
                {
                    "slot": "addon",
                    "asset_binding": f"canary.appearance:outfit/{look['type']}/addon-{look['addons']}",
                }
            ],
            "visual_effect_bindings": [],
        },
        "light": {"level": 0},
        "audio": {"event_bindings": []},
    }
    table = {
        "entries": [
            {
                "item": ref("Item", row["id"]),
                "min_count": 1,
                "max_count": 1,
                "probability_percent": Decimal(row["chance"]) / 1000,
                "skip_later_same_item_after_success": False,
            }
            for row in loot
        ]
    }
    staged = Stage(Mapper(item_map))
    staged.stage_dependencies(dependencies, KEY)
    staged.stage_monster(
        {
            "creature": creature,
            "behavior": behavior,
            "presentation": presentation,
            "loot": table,
        },
        source["path"],
        {
            "source_key": SOURCE_KEY,
            "source_revision": REVISION,
            "identity_namespace": "forgottenserver/monster-file",
            "external_id": source["path"],
        },
    )
    return raw, staged


def admit(root, generated):
    from cake_native_successor import (
        CREATURES,
        PRESENTATIONS,
        read_project_document,
        union_profiles,
    )

    declarations = read_project_document(root, "definitions/declarations.json")[
        "authoring_profiles"
    ]
    reference = read_project_document(root, "definitions/reference.json")["records"]
    (definition,) = [row for row in reference if row["identity"]["key"] == KEY]
    (profile,) = [
        row for row in declarations if row["target"] == definition["identity"]
    ]
    native, presentations, appended = union_profiles(
        json.loads(generated[CREATURES]),
        json.loads(generated[PRESENTATIONS]),
        [{"definition": definition, "authoring": profile["data"]}],
        declarations,
        preserve_existing_display_aliases=True,
    )
    if appended != [definition["identity"]]:
        raise ValueError("Undead Jester native membership")
    generated[CREATURES] = canonical_bytes(native)
    generated[PRESENTATIONS] = canonical_bytes(presentations)
    path = "content/spells.manifest.json"
    manifest = json.loads(generated[path])
    manifest["presentation_profiles"]["sha256"] = hashlib.sha256(
        generated[PRESENTATIONS]
    ).hexdigest()
    generated[path] = canonical_bytes(manifest)
    return generated
