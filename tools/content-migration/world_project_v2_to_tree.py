#!/usr/bin/env python3
"""Regenerate the successor authoring tree from protected WorldProject/v2.

--items-only refreshes the complete Item shards, index and ranged projection
needed by the World materializer, using the same admission owners as full conversion.
Other families, source receipts and registries remain the full converter's responsibility.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from collections import Counter
from contextlib import contextmanager
from pathlib import Path
from typing import Any

from item_taxonomy import build_taxonomy, taxonomy_inputs
from item_tree_index import ITEM_SHARD_SIZE, item_index_fields
from prepare_loot_completion import replay_world_loot

ROOT = Path(__file__).resolve().parents[2]
LEGACY = ROOT / "content" / "world"
ADMISSION_MAIN = "ec0e12a7927dcd4d98f7d1151f6b8ee100c1b65c"
REVISION = "tree-npc-reviewed-definitions-r1"
FIELD_CENSUS = (
    ROOT
    / "docs"
    / "agents"
    / "evidence"
    / "OTV2-20260925-tibiawiki-item-master-field-census-v1.json"
)
WAVE1_STAGED = (
    ROOT
    / "docs"
    / "agents"
    / "evidence"
    / "OTV2-20260925-item-enrichment-wave1-staged.json"
)
# Charm is a static family authored under tools/content-schema/charm-authoring (`charm_authoring.py content`);
# it has no legacy WorldProject source, so this generator only registers the committed family.
CHARM_INDEX = "content/charms/index.json"
# Proficiency likewise (tools/content-schema/proficiency-authoring, `proficiency_authoring.py content`).
PROFICIENCY_INDEX = "content/proficiencies/index.json"
PROFICIENCY_BINDINGS = "content/proficiencies/bindings.json"
# RewardClaim likewise (tools/content-schema/reward-claim-authoring, `reward_claim_authoring.py content`).
REWARD_CLAIM_INDEX = "content/interactions/reward_claims/index.json"
# StarterKit likewise (tools/content-schema/starter-kit-authoring, `starter_kit_authoring.py content`).
STARTER_KIT_INDEX = "content/starter/index.json"
QUEST_INDEX = "content/quests/definitions/index.json"
# A12 (ITEM-ID-1): the staged packet is history naming retired Item keys; its targets are emitted
# through the append-only alias table (content/items/aliases.json).
ITEM_ALIASES = ROOT / "content" / "items" / "aliases.json"
# Creature admission families (OTERYN_WORLD_PROJECT_V2_CREATURE_ADMISSION_V1): family -> (tree node, shard stem).
CREATURE_FAMILIES = {
    "Creature": ("content/creatures/definitions/", "creatures"),
    "Presentation": ("content/presentations/definitions/", "presentations"),
    "Behavior": ("content/behaviors/", "behaviors"),
    "Loot": ("content/loot/", "loot"),
    "Ability": ("content/abilities/definitions/", "abilities"),
    "Effect": ("content/abilities/effects/", "effects"),
    "Formula": ("content/abilities/formulas/", "formulas"),
}
# Service declaration shard families (OTERYN_WORLD_PROJECT_V2_NPC_ADMISSION_V1): tree family -> (node, shard stem, discriminating field).
SERVICE_FAMILIES = {
    "Service.Trade": ("content/services/trade/", "trade", "offers"),
    "Service.Bank": ("content/services/bank/", "bank", "bank"),
    "Service.Promotion": ("content/services/promotion/", "promotion", "promotion"),
    "Service.Blessing": ("content/services/blessings/", "blessing", "blessing"),
    "Service.Travel": ("content/services/travel/", "travel", "routes"),
}
# Canonical capability relations: a known typed fact names the ruleset that governs it.
CAPABILITY_RULES = (
    ("rulesets/items/enchanting/", "lifecycle.enchantable=true"),
    ("rulesets/items/exaltation-forge/", "forge"),
    ("rulesets/items/imbuements/", "imbuement.slot_count>=1"),
)


def canonical_bytes(value: Any) -> bytes:
    return (
        json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        + "\n"
    ).encode("utf-8")


def load(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def write(relative: str, value: Any, *, root: Path | None = None) -> None:
    path = (root or ROOT) / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(canonical_bytes(value))


def write_registry(relative: str, value: Any, *, root: Path | None = None) -> None:
    # One key per line, so PRs that register different families merge without a textual conflict.
    text = json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + "\n"
    ((root or ROOT) / relative).write_text(text, encoding="utf-8", newline="\n")


def refresh_bestiary_inventory(root: Path) -> None:
    """Refresh strict canonical populations in readers, validators and goldens."""
    index = load(root / "content/creatures/definitions/index.json")
    shards = index["shards"]
    if (
        not shards
        or len(shards) != len(set(shards))
        or any(
            not re.fullmatch(
                r"content/creatures/definitions/creatures-[0-9]{5}-[0-9]{5}\.json", path
            )
            for path in shards
        )
    ):
        raise RuntimeError("BESTIARY_SHARD_INVENTORY")
    records = [record for path in shards for record in load(root / path)["records"]]
    count = len(records)
    if count != index["record_count"]:
        raise RuntimeError("BESTIARY_SHARD_COUNT")
    binding_count = sum(len(record.get("source_bindings", [])) for record in records)
    if binding_count != index["attached_source_bindings"]:
        raise RuntimeError("BESTIARY_BINDING_COUNT")
    bestiary_count = 0
    boss_counts = Counter()
    for record in records:
        authoring = record.get("authoring")
        if (
            not isinstance(authoring, dict)
            or authoring.get("kind") != "Creature"
            or not isinstance(authoring.get("profile"), dict)
        ):
            raise RuntimeError("BESTIARY_AUTHORING_SHAPE")
        bestiary = authoring["profile"].get("bestiary")
        if bestiary is not None:
            if not isinstance(bestiary, dict):
                raise RuntimeError("BESTIARY_PROFILE_SHAPE")
            bestiary_count += 1
        profile = authoring["profile"]
        boss = profile.get("details", {}).get("bosstiary") or profile.get("bosstiary")
        if boss is not None:
            boss_counts[boss["category"]] += 1
    body = f"const SHARDS: [(&str, &[u8]); {len(shards)}] = [\n"
    for path in shards:
        body += f'    (\n        "{path}",\n        include_bytes!(\n            "../../../../../../{path}"\n        ),\n    ),\n'
    body += f"];\nconst CREATURE_COUNT: usize = {count:_};\nconst CREATURE_BINDING_COUNT: usize = {binding_count:_};\nconst BESTIARY_COUNT: usize = {bestiary_count:_};"
    target = root / "crates/gameplay/content/src/content/project/bestiary.rs"
    text = target.read_text()
    replacements = (
        (
            r"const SHARDS: \[\(&str, &\[u8\]\); [0-9]+\] = \[[\s\S]*?\n\];\nconst CREATURE_COUNT: usize = [0-9_]+;\nconst CREATURE_BINDING_COUNT: usize = [0-9_]+;\nconst BESTIARY_COUNT: usize = [0-9_]+;",
            body,
        ),
        (r"max_documents: [0-9_]+,", f"max_documents: {len(shards) + 1},"),
        (
            r"assert_eq!\(catalogue\.bestiary\.len\(\), [0-9_]+\);",
            f"assert_eq!(catalogue.bestiary.len(), {bestiary_count:_});",
        ),
        (
            r"assert_eq!\(catalogue\.bosstiary\.len\(\), [0-9_]+\);",
            f"assert_eq!(catalogue.bosstiary.len(), {sum(boss_counts.values()):_});",
        ),
        *(
            (
                rf'\("{category}", [0-9_]+\)',
                f'("{category}", {boss_counts[category]:_})',
            )
            for category in ("bane", "archfoe", "nemesis")
        ),
        (
            r"assert_eq!\(limits\(\)\.max_reference_records, [0-9_]+\);",
            f"assert_eq!(limits().max_reference_records, {count:_});",
        ),
        (
            r"fn canonical_projection_retains_all_[0-9]+_admitted_bestiary_blocks",
            f"fn canonical_projection_retains_all_{bestiary_count}_admitted_bestiary_blocks",
        ),
    )
    for pattern, replacement in replacements:
        text, replaced = re.subn(pattern, lambda _, value=replacement: value, text)
        if replaced != 1:
            raise RuntimeError("BESTIARY_INVENTORY_SEAM")
    validator = root / "tools/content-migration/validate_world_project_v2_to_tree.py"
    validator_text = validator.read_text()
    pin = f"LEGACY_CREATURE_COUNT = {count:_}"
    validator_text, pinned = re.subn(
        r"^LEGACY_CREATURE_COUNT = [0-9_]+$", pin, validator_text, flags=re.MULTILINE
    )
    if pinned == 0:
        anchor = 'LEGACY = ROOT / "content" / "world"\n'
        if validator_text.count(anchor) != 1:
            raise RuntimeError("BESTIARY_VALIDATOR_PIN_SEAM")
        validator_text = validator_text.replace(
            anchor,
            anchor
            + "# Generated by refresh_bestiary_inventory from the canonical Creature shards.\n"
            + pin
            + "\n",
        )
    elif pinned != 1:
        raise RuntimeError("BESTIARY_VALIDATOR_PIN_SEAM")
    validator_text, binding_pinned = re.subn(
        r"^LEGACY_CREATURE_BINDING_COUNT = [0-9_]+$",
        f"LEGACY_CREATURE_BINDING_COUNT = {binding_count:_}",
        validator_text,
        flags=re.MULTILINE,
    )
    if binding_pinned != 1:
        raise RuntimeError("BESTIARY_VALIDATOR_BINDING_PIN_SEAM")
    validator_text, guarded = re.subn(
        r"""require\(counts\[(['"])Creature\1\] == (?:[0-9_]+|LEGACY_CREATURE_COUNT), (['"])LEGACY_CREATURE_COUNT\2\)""",
        'require(counts["Creature"] == LEGACY_CREATURE_COUNT, "LEGACY_CREATURE_COUNT")',
        validator_text,
    )
    if guarded != 1:
        raise RuntimeError("BESTIARY_VALIDATOR_GUARD_SEAM")
    golden = root / "tools/content-migration/test_world_project_v2_to_tree.py"
    golden_text = golden.read_text()
    for pattern, expected in (
        (
            r"""(?m)^([ \t]*assert family_counts\[(?:'Creature'|"Creature")\] == )[0-9_]+$""",
            count,
        ),
        (
            r'(?m)^([ \t]*assert lock\["source_binding_counts"\] == \{[^{}]*?"Creature":\s*)[0-9_]+',
            binding_count,
        ),
    ):
        golden_text, guarded = re.subn(
            pattern,
            lambda match, expected=expected: match.group(1) + f"{expected:_}",
            golden_text,
        )
        if guarded != 1:
            raise RuntimeError("BESTIARY_CORPUS_GOLDEN_SEAM")
    charm = (
        root
        / "crates/gameplay/dispatch/src/gameplay_transport/charm_progression_tests.rs"
    )
    charm_text, charm_pinned = re.subn(
        r"assert_eq!\(bestiary\.races\.len\(\), [0-9_]+\);",
        f"assert_eq!(bestiary.races.len(), {bestiary_count:_});",
        charm.read_text(),
    )
    if charm_pinned != 1:
        raise RuntimeError("BESTIARY_CHARM_GOLDEN_SEAM")
    # The embedded source occupies one index plus the generated Creature shards.
    # Keep caller limits exact without raising their other decoding budgets.
    document_limits = {}
    for relative, expected in (
        ("apps/game-server/src/qualification/client_phases/full_row_p02.rs", 1),
        ("apps/game-server/src/qualification/client_phases/full_row_p05.rs", 1),
        ("apps/game-server/src/qualification/client_phases/full_row_w22b.rs", 1),
        ("crates/gameplay/content/src/content/creature_reward.rs", 1),
        ("crates/gameplay/dispatch/src/gameplay_transport/charm_progression.rs", 2),
        ("crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/echo_warden.rs", 1),
        ("crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/character_title_sources_fixtures.rs", 1),
        ("crates/gameplay/durability/src/durability/bestiary_progress.rs", 1),
        ("crates/gameplay/durability/src/durability/character_title/completion.rs", 1),
        ("crates/gameplay/durability/src/durability/charm_state.rs", 1),
        ("crates/gameplay/progression/src/bestiary_charm_crystal_parity_tests.rs", 1),
    ):
        path = root / relative
        if not path.is_file():
            continue
        updated, matches = re.subn(
            r"max_documents: [0-9_]+,(\s+max_document_bytes: 2_500_000,\s+max_total_bytes: 8_000_000,)",
            rf"max_documents: {len(shards) + 1},\1",
            path.read_text(),
        )
        if matches != expected:
            raise RuntimeError(f"BESTIARY_DOCUMENT_LIMIT_SEAM:{relative}")
        document_limits[path] = updated
    # Validate every source and replacement seam before publishing the strict
    # reader, validator and record/binding/charm population pins together.
    target.write_text(text)
    validator.write_text(validator_text)
    golden.write_text(golden_text)
    charm.write_text(charm_text)
    for path, updated in document_limits.items():
        path.write_text(updated)


def retained_quest_registration(root: Path) -> tuple[dict[str, Any], list[str]]:
    """Retain the separately authored Quest family; never synthesize its records."""
    manifest = load(root / "content/manifest.json")
    if "Quest" not in manifest["families"]:
        return {}, []
    registration = manifest["families"]["Quest"]
    if registration.get("index") != QUEST_INDEX:
        raise RuntimeError("QUEST_INDEX_PATH")
    index = load(root / QUEST_INDEX)
    if (
        index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or index.get("family") != "Quest"
    ):
        raise RuntimeError("QUEST_INDEX_MISSING")
    count = index.get("record_count")
    if type(count) is not int or count < 0 or registration.get("records") != count:
        raise RuntimeError("QUEST_REGISTRATION_COUNT")
    shards = index.get("shards")
    if not isinstance(shards, list) or len(shards) != len(set(shards)):
        raise RuntimeError("QUEST_SHARDS")
    actual = 0
    for relative in shards:
        if not isinstance(relative, str) or not re.fullmatch(
            r"content/quests/definitions/quests-[0-9]{5}-[0-9]{5}\.json", relative
        ):
            raise RuntimeError("QUEST_SHARD_PATH")
        shard = load(root / relative)
        if shard.get("family") != "Quest" or shard.get("shard", {}).get("count") != len(
            shard.get("records", [])
        ):
            raise RuntimeError("QUEST_SHARD_COUNT")
        actual += len(shard["records"])
    if actual != count:
        raise RuntimeError("QUEST_RECORD_COUNT")
    return {"Quest": {"records": count, "index": QUEST_INDEX}}, [QUEST_INDEX, *shards]


def target_id(target: dict[str, Any]) -> tuple[str, str, str]:
    return (target["family"], target["key"], target["revision"])


def capability_relations(
    definition: dict[str, Any], authoring: dict[str, Any] | None
) -> list[dict[str, str]]:
    semantics = definition.get("semantics", {})
    imbuement = semantics.get("imbuement", {})
    slots = (
        imbuement.get("value", {}).get("slot_count", {})
        if imbuement.get("state") == "KNOWN"
        else {}
    )
    facts = {
        "lifecycle.enchantable=true": bool(
            authoring and (authoring.get("lifecycle") or {}).get("enchantable") is True
        ),
        "forge": bool(authoring and authoring.get("forge")),
        "imbuement.slot_count>=1": slots.get("state") == "KNOWN"
        and slots["value"] >= 1,
    }
    return [
        {"relation": "CAPABILITY_GOVERNED_BY", "ruleset": ruleset, "basis": basis}
        for ruleset, basis in CAPABILITY_RULES
        if facts[basis]
    ]


def item_alias_targets() -> dict[str, str]:
    """The current alias target of every retired Item key (latest entry version wins)."""
    current: dict[str, dict[str, Any]] = {}
    for entry in load(ITEM_ALIASES)["entries"]:
        current[entry["key"]] = entry
    return {
        key: entry["target"]
        for key, entry in current.items()
        if entry["state"] == "ALIAS"
    }


def canonical_item_target(
    target: dict[str, Any], aliases: dict[str, str]
) -> dict[str, Any]:
    if target["family"] != "Item" or target["key"] not in aliases:
        raise RuntimeError(f"STAGED_ITEM_TARGET_WITHOUT_ALIAS:{target['key']}")
    return {**target, "key": aliases[target["key"]]}


def git_blob_sha(path: Path) -> str:
    data = path.read_bytes()
    return hashlib.sha1(
        b"blob " + str(len(data)).encode("ascii") + b"\0" + data
    ).hexdigest()


def apply_summer_item_admissions(definitions, root=ROOT):
    spec = importlib.util.spec_from_file_location(
        "summer_corpse_items",
        root / "tools/content-schema/native-gameplay/summer_corpse_items.py",
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.apply_admissions(definitions, root)


def apply_primal_item_admissions(definitions, root=ROOT):
    spec = importlib.util.spec_from_file_location(
        "primal_corpse_items",
        root / "tools/content-schema/native-gameplay/primal_corpse_items.py",
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.apply_admissions(definitions, root)


def apply_encounter_corpse_admissions(definitions, root=ROOT):
    spec = importlib.util.spec_from_file_location(
        "encounter_corpse_items",
        root / "tools/content-schema/native-gameplay/encounter_corpse_items.py",
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.apply_admissions(definitions, root)
    module.apply_rat_admissions(definitions, root)
    spec = importlib.util.spec_from_file_location(
        "native_goal_corpse_items",
        root / "tools/content-schema/native-gameplay/native_goal_corpse_items.py",
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.apply_admissions(definitions, root)

    spec = importlib.util.spec_from_file_location(
        "native_goal_loot_items",
        root / "tools/content-schema/native-gameplay/native_goal_loot_items.py",
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.apply_admissions(definitions, root)
    sys.path.insert(0, str(root / "tools/content-schema/native-gameplay"))
    import questpc2_soul_loot_items

    questpc2_soul_loot_items.apply_admissions(definitions, root)
    import questpc2_rotten_loot_items

    questpc2_rotten_loot_items.apply_admissions(definitions, root)
    from outfit_reward_item_profiles import (
        apply_admissions as apply_outfit_item_admissions,
    )

    apply_outfit_item_admissions(definitions, root)
    apply_verified_loot_corpses(definitions, root)


def apply_verified_loot_corpses(definitions, root):
    from primal_corpse_items import corpse_definition
    from quest_corpse_profiles import XML, XML_SHA, grizzly, item_id, world_objects

    # Pinned Canary items.xml, independently corroborated by Crystal 201189f8.
    roots = {
        286: (5, 10, 287),
        5974: (5, 10, 4029),
        5990: (10, 10, 4083),
        5994: (5, 10, 4095),
        6045: (7, 10, 4339),
        19103: (10, 10, 19104),
    }
    raw = (root / XML).read_bytes()
    if hashlib.sha256(raw).hexdigest() != XML_SHA:
        raise ValueError("VERIFIED_LOOT_CORPSE_XML_PIN")
    nodes = grizzly.source.xml_index(raw)
    worlds = world_objects(root, set(roots))
    by_key = {row["identity"]["key"]: row for row in definitions}
    for number, expected in roots.items():
        definition = by_key[f"oteryn:item.tibia.i{number}"]
        attributes = grizzly.source.attrs(nodes[number])
        if tuple(attributes[field] for field in ("containersize", "duration", "decayto")) != tuple(
            map(str, expected)
        ):
            raise ValueError(f"VERIFIED_LOOT_CORPSE_DONOR_MISMATCH:{number}")
        world = worlds[number]
        if (
            item_id(definition["identity"]) != number
            or world["provenance"]["item_pointer"] != definition["identity"]
            or world["kind"] != {"state": "KNOWN", "value": "corpse"}
            or world["movable"] != {"state": "KNOWN", "value": False}
        ):
            raise ValueError(f"VERIFIED_LOOT_CORPSE_WORLD_OBJECT:{number}")
        capacity, duration, decay_to = expected
        observed = corpse_definition(definition, capacity, duration * 1000, decay_to, False)
        groups = ("physical", "stack", "container", "temporal")
        semantics = definition.setdefault("semantics", observed["semantics"])
        if definition["stack_class"] not in ("Unknown", "NonStackable") or any(
            grizzly.known_conflict(semantics.get(group, grizzly.source.U), observed["semantics"][group])
            for group in groups
        ):
            raise ValueError(f"VERIFIED_LOOT_CORPSE_KNOWN_FACT_CONFLICT:{number}")
        for group in groups:
            semantics[group] = observed["semantics"][group]
        definition.update(materializable=True, stack_class="NonStackable")


def item_projection_tables(item_records, authoring):
    """Derive catalogue taxonomy and capability relations from effective Item facts."""
    definitions = {target_id(row["identity"]): row for row in item_records}
    assignments = load(FIELD_CENSUS)["family_assignments"]
    taxonomy = build_taxonomy(
        definitions, authoring, assignments, *taxonomy_inputs(ROOT)
    )
    relations = []
    for key, definition in sorted(definitions.items()):
        if rules := capability_relations(definition, authoring.get(key)):
            relations.append({"source": definition["identity"], "relations": rules})
    return {
        "content/items/taxonomy/items.json": {
            "schema": "OTERYN_ITEM_TAXONOMY/v1",
            "family_profile_contract": "tools/content-schema/item-authoring/profile-catalog.json",
            "legacy_family_profile_contract": "docs/agents/evidence/OTV2-20260925-tibiawiki-item-master-field-census-v1.json#family_assignments",
            "records": taxonomy,
        },
        "content/items/relations/items.json": {
            "schema": "OTERYN_ITEM_RELATIONS/v1",
            "records": relations,
        },
    }


def materialize_item_tree(
    reference,
    declarations,
    editor,
    sources,
    *,
    output_root=None,
    unlowered_candidates=None,
):
    """Write the complete Item cohort through the normal admission owners."""
    authoring_by_target = {
        target_id(row["item"]): row for row in declarations.get("item_authoring", [])
    }
    editors = {target_id(row["target"]): row for row in editor["entries"]}
    bindings: dict[tuple[str, str, str], list[dict[str, Any]]] = {}
    for row in sources["source_identity_bindings"]:
        bindings.setdefault(target_id(row["target"]), []).append(row)
    for rows in bindings.values():
        rows.sort(key=canonical_bytes)

    item_records = [
        row for row in reference["records"] if row["identity"]["family"] == "Item"
    ]
    # Accepted reward Item facts are tree-first; retain them across legacy regeneration.
    from quest_reward_item_semantics import apply_admissions

    apply_admissions(item_records, ROOT)
    apply_summer_item_admissions(item_records)
    apply_primal_item_admissions(item_records)
    apply_encounter_corpse_admissions(item_records)
    from amber_item_semantics import apply_container_fact

    apply_container_fact(item_records, ROOT)
    from enchanting_item_profiles import apply_admissions as apply_enchanting_admissions

    apply_enchanting_admissions(item_records)
    from boss_conditional_item_reference import (
        extend_records as extend_conditional_reference,
    )

    extend_conditional_reference(item_records, ROOT)
    from boss_movement_item_profiles import (
        extend_records as extend_boss_movement_references,
    )

    extend_boss_movement_references(item_records, ROOT)
    from boss_corpse_terminal_reference import (
        extend_records as extend_corpse_terminal_reference,
    )

    extend_corpse_terminal_reference(item_records, ROOT)
    from fourth_quarter_corpses import (
        extend_item_references as extend_fourth_quarter_references,
    )

    extend_fourth_quarter_references(ROOT, item_records)
    from qready1_cradle_item_profiles import extend_records as extend_cradle_references

    extend_cradle_references(item_records, ROOT)
    from cook_quest_items import extend_references as extend_cook_references

    extend_cook_references(item_records, ROOT)
    from magnolia_torch import extend_references as extend_magnolia_torch

    extend_magnolia_torch(item_records, ROOT)
    from cake_bridge_reference import extend_records as extend_cake_bridge_reference

    extend_cake_bridge_reference(item_records, ROOT)
    from nrwicked_profiles import extend_records as extend_arbaziloth_fire

    extend_arbaziloth_fire(item_records, ROOT)
    from galthen_door_reference import extend_records as extend_galthen_door_references

    extend_galthen_door_references(item_records)
    from encounter_loot_item_admissions import (
        apply_admissions as apply_encounter_loot_admissions,
    )

    apply_encounter_loot_admissions(item_records, ROOT)
    from itemhold_q import apply_admissions as apply_quest_item_holds

    apply_quest_item_holds(item_records, ROOT)
    from tainted_talisman import apply_admissions as apply_tainted_talisman

    apply_tainted_talisman(item_records, ROOT)
    from engclaim_item_profiles import apply_admissions as apply_engclaim_items

    apply_engclaim_items(item_records, ROOT)
    # Replay the captured Global details over the sealed legacy admission.
    from import_cyclopedia_global import apply_admissions as apply_client
    from import_cyclopedia_global import load_capture, project_item_authoring

    capture = load_capture(ROOT)
    apply_client(item_records, ROOT, rows=capture)
    authoring_by_target = project_item_authoring(
        ROOT,
        {target_id(row["identity"]): row for row in item_records},
        authoring_by_target,
        rows=capture,
    )
    # Global healing potion facts win over the legacy package (HEALPAR).
    from healing_global_overrides import apply_definitions as apply_global_potions

    apply_global_potions(item_records)
    from crystal_equipment_profiles import apply_admissions as apply_crystal_equipment

    apply_crystal_equipment(item_records, ROOT)
    from writable_item_profiles import old_paper_definition

    item_records.append(old_paper_definition(ROOT))
    from crystal_ordinary_items import extend_references as extend_door_references

    extend_door_references(item_records, ROOT)
    from ordinary_corpse_profiles import extend_definitions as extend_corpse_definitions

    extend_corpse_definitions(ROOT, item_records)
    from ordinary_corpse_slice2 import (
        extend_references as extend_ordinary_corpse_references,
    )

    extend_ordinary_corpse_references(item_records, ROOT)
    from ordinary_corpse_cohort import (
        extend_item_references as extend_third_quarter_references,
    )

    extend_third_quarter_references(item_records, ROOT)
    from w4_content import extend_corpses

    extend_corpses(ROOT, item_records)
    from lower_global_item_admissions import apply_admissions as apply_global_admissions

    if unlowered_candidates is not None:
        # Retain the authored candidates before reading any native provider.
        unlowered_candidates.extend(
            dict(row) for row in item_records if not row["materializable"]
        )
        seed_item_prerequisites(item_records)
    else:
        apply_global_admissions(item_records, ROOT)
    return write_item_tree(
        reference,
        editor,
        sources,
        item_records,
        authoring_by_target,
        editors,
        bindings,
        output_root or ROOT,
    )


def write_item_tree(
    reference,
    editor,
    sources,
    item_records,
    authoring_by_target,
    editors,
    bindings,
    root,
):
    item_shards: list[str] = []
    for start in range(0, len(item_records), ITEM_SHARD_SIZE):
        rows = []
        for definition in item_records[start : start + ITEM_SHARD_SIZE]:
            key = target_id(definition["identity"])
            row: dict[str, Any] = {"definition": definition}
            if key in editors:
                row["editor"] = editors[key]
            if key in bindings:
                row["source_bindings"] = bindings[key]
            authoring = {
                field: value
                for field, value in authoring_by_target.get(key, {}).items()
                if field not in {"item", "taxonomy"}
            }
            if authoring:
                row["authoring"] = authoring
            rows.append(row)
        end = start + len(rows) - 1
        relative = f"content/items/definitions/items-{start:05d}-{end:05d}.json"
        item_shards.append(relative)
        write(
            relative,
            {
                "schema": "OTERYN_ITEM_AUTHORING_SHARD/v1",
                "family": "Item",
                "source_legacy_role": "content/world/definitions/reference.json",
                "shard": {
                    "index": start // ITEM_SHARD_SIZE,
                    "start": start,
                    "end": end,
                    "count": len(rows),
                },
                "records": rows,
            },
            root=root,
        )

    # Ranged projection scans canonical Item shards directly. Remove only this
    # owner's superseded numeric shards before it reads the new complete cohort.
    retained = set(item_shards)
    for stale in sorted((root / "content/items/definitions").glob("items-*.json")):
        if (
            re.fullmatch(r"items-[0-9]{5}-[0-9]{5}\.json", stale.name)
            and stale.relative_to(root).as_posix() not in retained
        ):
            stale.unlink()

    from ranged_item_profiles import RANGED_PROFILES
    from ranged_item_profiles import outputs as ranged_outputs

    ranged_generated = (
        ranged_outputs(root) if root == ROOT else ranged_outputs(root, source_root=ROOT)
    )
    (root / RANGED_PROFILES).write_bytes(ranged_generated[RANGED_PROFILES])

    item_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "Item"
    ]
    index_path = "content/items/index.json"
    prior_index = load(root / index_path) if (root / index_path).is_file() else {}
    index = {
        "schema": "OTERYN_FAMILY_INDEX/v1",
        "family": "Item",
        **item_index_fields(root, item_shards),
        "legacy_source": {
            "path": "content/world/definitions/reference.json",
            "git_blob_sha": git_blob_sha(LEGACY / "definitions" / "reference.json"),
            "schema": reference["schema"],
            "world_id": reference["world_id"],
            "coordinate_frame": reference["coordinate_frame"],
        },
        "attached_editor_entries": sum(
            row["target"]["family"] == "Item" for row in editor["entries"]
        ),
        "attached_source_bindings": len(item_bindings),
        "attached_authoring_entries": len(authoring_by_target),
    }
    if "spell_imports" in prior_index:
        index["spell_imports"] = prior_index["spell_imports"]
    write(index_path, index, root=root)
    tables = item_projection_tables(item_records, authoring_by_target)
    for relative, table in tables.items():
        write(relative, table, root=root)
    lock_path = "content/content.lock.json"
    if (root / lock_path).is_file():
        lock = load(root / lock_path)
        lock["item_authoring_counts"] = {
            "authoring": len(authoring_by_target),
            "taxonomy": len(tables["content/items/taxonomy/items.json"]["records"]),
            "relation_sources": len(
                tables["content/items/relations/items.json"]["records"]
            ),
        }
        write_registry(lock_path, lock, root=root)
    return item_records, item_shards, authoring_by_target, editors, bindings, tables


def seed_item_prerequisites(items):
    """Retain accepted canonical headers for native source qualification in staging."""
    from grizzly_shop_profiles import accepted_first, known_conflict
    from lower_global_item_admissions import (
        PORTABLE_CUSTODY_GROUPS,
        portable_custody_keys,
    )

    portable = portable_custody_keys(ROOT)
    pending = {
        target_id(row["identity"]): row for row in items if not row["materializable"]
    }
    for path in (ROOT / "content/items/definitions").glob("items-*.json"):
        for entry in load(path)["records"]:
            prior = entry["definition"]
            row = pending.get(target_id(prior["identity"]))
            if row is None or not prior["materializable"]:
                continue
            groups = ("physical", "stack")
            if prior["identity"]["key"] in portable:
                groups += PORTABLE_CUSTODY_GROUPS
            if row["stack_class"] not in ("Unknown", prior["stack_class"]) or any(
                known_conflict(row["semantics"][g], prior["semantics"][g])
                for g in groups
            ):
                continue
            row["semantics"] = dict(row["semantics"])
            for group in groups:
                row["semantics"][group] = accepted_first(
                    row["semantics"][group], prior["semantics"][group]
                )
            row["materializable"] = True
            row["stack_class"] = prior["stack_class"]


ITEM_STAGE_COPIES = {
    "content/items",
    "content/content.lock.json",
    "content/manifest.json",
    "content/project.json",
    "content/creatures/prey-tiers.json",
    "content/creatures/prey-slot-values.json",
    "docs/balance",
    "tools/content-schema/native-gameplay",
}


@contextmanager
def staged_item_registration(root):
    """Give native readers private Item shards and writable proof/Prey outputs."""
    # The custody reader rejects escaped paths, including symlinks. Copy its
    # exact pinned inputs without adding them to the writable output set.
    copies = set(ITEM_STAGE_COPIES)
    intent = (
        root / "tools/content-schema/native-gameplay/authored-npc-item-custody.json"
    )
    if intent.is_file():
        for entry in load(intent)["inputs"]:
            relative = Path(entry["path"])
            if (
                relative.is_absolute()
                or ".." in relative.parts
                or not (root / relative).resolve().is_relative_to(root.resolve())
            ):
                raise ValueError("AUTHORED_NPC_CUSTODY_PATH")
            copies.add(relative.as_posix())
    with tempfile.TemporaryDirectory(
        prefix=".item-registration-", dir=root
    ) as directory:
        stage = Path(directory)

        def populate(source, target):
            for child in source.iterdir():
                if child == stage or child.name == ".git":
                    continue
                relative = child.relative_to(root).as_posix()
                destination = target / child.name
                if relative in copies:
                    if child.is_dir():
                        shutil.copytree(child, destination)
                    else:
                        shutil.copy2(child, destination)
                elif any(path.startswith(relative + "/") for path in copies):
                    destination.mkdir()
                    populate(child, destination)
                else:
                    destination.symlink_to(child, target_is_directory=child.is_dir())

        populate(root, stage)
        yield stage


def finalise_item_admissions(root, generated, item_records, candidates):
    from lower_global_item_admissions import apply_admissions
    from srx1_profile_updates import CONDITION_RINGS

    apply_admissions(candidates, root, native_outputs=generated)
    replacements = {row["identity"]["key"]: row for row in candidates}
    rings = {f"oteryn:item.tibia.i{item}" for item in CONDITION_RINGS}
    changed = False
    for row in item_records:
        key = row["identity"]["key"]
        replacement = replacements.get(key)
        if replacement is not None and row != replacement:
            row.update(replacement)
            changed = True
        if key in rings and not row["materializable"]:
            raise ValueError(f"CONDITION_RING_ITEM_NOT_ADMITTED:{key}")
    return changed


def refresh_item_registration_inputs(stage):
    """Refresh whole-shard pins through their existing source qualification owners."""
    import questpc2_soul_loot_items
    from grizzly_shop_profiles import refresh_canonical_input_pins

    # The merge regenerator seeds derived profiles from the incoming package.
    # Prove their selected rows against that exact Git parent before repinning.
    incoming = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", "MERGE_HEAD^{commit}"],
        cwd=stage,
        capture_output=True,
        text=True,
        check=False,
    ).stdout.strip()
    if not incoming:
        questpc2_soul_loot_items.refresh_input_pins(stage)
    profile_baseline = incoming or "ed788c4bb1e2b420c8bfbd7a9bd68e36ea8ebfeb"
    refresh_canonical_input_pins(stage, profile_baseline)
    import condition_potion_profiles

    refresh_canonical_input_pins(
        stage,
        profile_baseline,
        packet_path=condition_potion_profiles.PATH,
        keys={f"oteryn:item.tibia.i{i}" for i in condition_potion_profiles.IDS},
    )
    # Weight imports may change a shared shard without changing the qualified rod.
    import gathering_item_profiles

    gathering_item_profiles.refresh_qualified_proof(stage)
    # Existing captures still prove selected rows. The quest batch also has
    # exact captured custody facts for a subset of the newly admitted cohort.
    from lower_global_item_admissions import portable_custody_keys
    from refresh_item_overlay_inputs import refresh

    portable = portable_custody_keys(stage)
    for name in (
        "monk-reward-profiles.json",
        "qnpcfx-item-profiles.json",
        "quest-batch3-item-profiles.json",
        "quests-2-emperor-item-profiles.json",
    ):
        relative = "tools/content-schema/native-gameplay/" + name
        options = (
            {"portable_custody_keys": portable}
            if name == "quest-batch3-item-profiles.json"
            else {}
        )
        try:
            packet = refresh(relative, root=stage, base=incoming or "HEAD", **options)
        except ValueError as error:
            if not incoming or str(error) != "ITEM_OVERLAY_SELECTED_FACT_DRIFT":
                raise
            # Some selected rows retain Item admissions from the current parent.
            # The refresher still proves the exact capture and every selected row.
            packet = refresh(relative, root=stage, base="HEAD", **options)
        (stage / relative).write_bytes(packet)
    import m42_cooking_canonical
    from build_full_spell_artifact import ITEM_KEYS, LIMITS, item_keys

    keys = item_keys(stage / "content/items/definitions")
    if len(keys) > LIMITS["item_keys"]:
        raise ValueError("Native input exceeds bounded provider size: item_keys")
    (stage / ITEM_KEYS.relative_to(ROOT)).write_bytes(keys)
    m42_cooking_canonical.refresh(stage)


def register_item_tree(
    stage,
    reference,
    editor,
    sources,
    item_records,
    authoring_by_target,
    editors,
    bindings,
    unlowered_candidates,
):
    from register_spell_families import outputs as spell_outputs

    refresh_item_registration_inputs(stage)

    def finalise(generated):
        if finalise_item_admissions(
            stage, generated, item_records, unlowered_candidates
        ):
            write_item_tree(
                reference,
                editor,
                sources,
                item_records,
                authoring_by_target,
                editors,
                bindings,
                stage,
            )
            # Source pins must be refreshed from the real predecessor, never
            # from an intermediate digest that has not been published.
            relative = "tools/content-schema/native-gameplay"
            shutil.copytree(ROOT / relative, stage / relative, dirs_exist_ok=True)
            refresh_item_registration_inputs(stage)

    generated = spell_outputs(stage, finalise_items=finalise)
    # All validation is complete before any canonical Item or provider output
    # is replaced. The registrar's registered Item index and lock take priority.
    for relative in sorted(ITEM_STAGE_COPIES):
        path = stage / relative
        for source in sorted(path.rglob("*")) if path.is_dir() else (path,):
            if not source.is_file() or source.suffix not in (".json", ".md"):
                continue
            locator = source.relative_to(stage).as_posix()
            destination = ROOT / locator
            if locator not in generated:
                data = source.read_bytes()
                if not destination.is_file() or destination.read_bytes() != data:
                    generated[locator] = data
    for relative, data in generated.items():
        destination = ROOT / relative
        if not destination.is_file() or destination.read_bytes() != data:
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(data)
    for path in (ROOT / "content/items/definitions").glob("items-*.json"):
        relative = path.relative_to(ROOT)
        if (
            re.fullmatch(r"items-[0-9]{5}-[0-9]{5}\.json", path.name)
            and not (stage / relative).is_file()
        ):
            path.unlink()


def main(*, items_only: bool = False, output_root=None, register_only=False) -> int:
    if items_only:
        records, shards, _, _, _, _ = materialize_item_tree(
            load(LEGACY / "definitions/reference.json"),
            load(LEGACY / "definitions/declarations.json"),
            load(LEGACY / "editor/author.json"),
            load(LEGACY / "provenance/sources.json"),
            output_root=output_root,
            unlowered_candidates=[] if output_root is not None else None,
        )
        print(f"PASS Item prerequisites items={len(records)} item_shards={len(shards)}")
        return 0
    with staged_item_registration(ROOT) as stage:
        if register_only:
            reference = load(LEGACY / "definitions/reference.json")
            editor = load(LEGACY / "editor/author.json")
            sources = load(LEGACY / "provenance/sources.json")
            candidates = []
            items, _, authoring, editors, bindings, _ = materialize_item_tree(
                reference,
                load(LEGACY / "definitions/declarations.json"),
                editor,
                sources,
                output_root=stage,
                unlowered_candidates=candidates,
            )
            register_item_tree(
                stage,
                reference,
                editor,
                sources,
                items,
                authoring,
                editors,
                bindings,
                candidates,
            )
            return 0
        return convert_tree(stage)


def convert_tree(stage) -> int:
    # D1093: canonical cosmetics are tree-first. Validate before writing any derived output;
    # historical identity-only Mount/Outfit packets are never reinterpreted as authored facts.
    cosmetics_source = ROOT / "content/cosmetics/outfits/authoring.json"
    cosmetics_output = ROOT / "content/cosmetics/outfits/native-cosmetics.json"
    cosmetics_outputs = {}
    if cosmetics_source.exists() or cosmetics_output.exists():
        tool = ROOT / "tools/content-schema/cosmetics-authoring/cosmetics_authoring.py"
        spec = importlib.util.spec_from_file_location(
            "canonical_cosmetics_authoring", tool
        )
        if spec is None or spec.loader is None:
            raise RuntimeError("COSMETICS_MATERIALIZER_MISSING")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        cosmetics_outputs = module.materialized_outputs(ROOT)
    reference = load(LEGACY / "definitions" / "reference.json")
    # Crystal's explicit monster.loot={} is distinct from unavailable loot data.
    from primal_reference_overlay import apply_reference as apply_primal_reference

    apply_primal_reference(reference["records"], ROOT)
    declarations = load(LEGACY / "definitions" / "declarations.json")
    editor = load(LEGACY / "editor" / "author.json")
    sources = load(LEGACY / "provenance" / "sources.json")
    imports = load(LEGACY / "provenance" / "imports.json")

    wave1 = load(WAVE1_STAGED)
    item_aliases = item_alias_targets()
    unlowered_candidates = []
    item_records, item_shards, authoring_by_target, editors, bindings, tables = (
        materialize_item_tree(
            reference,
            declarations,
            editor,
            sources,
            output_root=stage,
            unlowered_candidates=unlowered_candidates,
        )
    )
    replay_world_loot(
        reference["records"],
        item_records,
        load(ROOT / "imports/crystalserver/t2-loot/loot-completion.json"),
    )
    from ranged_item_profiles import RANGED_PROFILES

    declarations_blob_sha = git_blob_sha(LEGACY / "definitions" / "declarations.json")

    mount_declarations = [
        row for row in declarations["records"] if row.get("kind") == "Mount"
    ]
    if len(mount_declarations) != 252:
        raise RuntimeError(f"MOUNT_SOURCE_COUNT_MISMATCH:{len(mount_declarations)}")

    mount_rows = []
    for declaration in mount_declarations:
        target = {
            "family": "Mount",
            "key": declaration["identity"]["key"],
            "revision": declaration["identity"]["revision"],
        }
        key = target_id(target)
        row: dict[str, Any] = {"declaration": declaration}
        if key in editors:
            row["editor"] = editors[key]
        if key in bindings:
            row["source_bindings"] = bindings[key]
        mount_rows.append(row)
    mount_relative = (
        f"content/cosmetics/mounts/mounts-00000-{len(mount_rows) - 1:05d}.json"
    )
    write(
        mount_relative,
        {
            "schema": "OTERYN_MOUNT_AUTHORING_SHARD/v1",
            "family": "Mount",
            "source_legacy_role": "content/world/definitions/declarations.json",
            "shard": {
                "index": 0,
                "start": 0,
                "end": len(mount_rows) - 1,
                "count": len(mount_rows),
            },
            "records": mount_rows,
        },
    )

    taxonomy_rows = tables["content/items/taxonomy/items.json"]["records"]
    relation_rows = tables["content/items/relations/items.json"]["records"]
    wave1_facts = [
        {
            "target": canonical_item_target(item["target"], item_aliases),
            "batch_id": wave1["batch_id"],
            "source_key": wave1["source"]["source_key"],
            "source_revision": wave1["source"]["source_revision"],
            "identity_namespace": wave1["source"]["identity_namespace"],
            "external_id": item["external_id"],
            "revision_id": item["revision_id"],
            "source_digest": item["source_digest"],
            "mapper": wave1["mapper"],
            "evidence": wave1["source"]["evidence"],
            "definition_facts": item["facts"],
            "authoring_facts": item["authoring_provenance"],
        }
        for item in wave1["items"]
    ]

    profiles = {
        target_id(row["target"]): row["data"]
        for row in declarations.get("authoring_profiles", [])
    }
    from spite_global_event_rule import apply as apply_spite_global_event_rule

    apply_spite_global_event_rule(profiles, ROOT)
    from w4_content import bind_corpses

    bind_corpses(ROOT, profiles)
    for key, profile in profiles.items():
        if key[0] == "Creature":
            profile["profile"]["details"].setdefault("reference_level", None)
    creature_shards: dict[str, list[str]] = {}
    creature_counts: dict[str, int] = {}
    for family, (node, stem) in CREATURE_FAMILIES.items():
        records = [
            row for row in reference["records"] if row["identity"]["family"] == family
        ]
        creature_counts[family] = len(records)
        creature_shards[family] = []
        for start in range(0, len(records), ITEM_SHARD_SIZE):
            rows = []
            for definition in records[start : start + ITEM_SHARD_SIZE]:
                key = target_id(definition["identity"])
                row = {"definition": definition}
                if key in profiles:
                    row["authoring"] = profiles[key]
                if key in bindings:
                    row["source_bindings"] = bindings[key]
                rows.append(row)
            end = start + len(rows) - 1
            relative = f"{node}{stem}-{start:05d}-{end:05d}.json"
            creature_shards[family].append(relative)
            write(
                relative,
                {
                    "schema": "OTERYN_CREATURE_ADMISSION_SHARD/v1",
                    "family": family,
                    "source_legacy_role": "content/world/definitions/reference.json",
                    "shard": {
                        "index": start // ITEM_SHARD_SIZE,
                        "start": start,
                        "end": end,
                        "count": len(rows),
                    },
                    "records": rows,
                },
            )
        write(
            f"{node}index.json",
            {
                "schema": "OTERYN_FAMILY_INDEX/v1",
                "family": family,
                "record_count": len(records),
                "shard_size": ITEM_SHARD_SIZE,
                "shards": creature_shards[family],
                "legacy_source": {
                    "path": "content/world/definitions/reference.json",
                    "git_blob_sha": git_blob_sha(
                        LEGACY / "definitions" / "reference.json"
                    ),
                    "schema": reference["schema"],
                },
                "attached_authoring_profiles": sum(
                    target_id(row["identity"]) in profiles for row in records
                ),
                "attached_source_bindings": sum(
                    len(bindings.get(target_id(row["identity"]), [])) for row in records
                ),
            },
        )

    creature_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "Creature"
    ]
    item_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "Item"
    ]
    mount_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "Mount"
    ]
    # Import-only TibiaWiki evidence (a facts file naming its own batch, e.g. the Item family fallback) is not
    # part of WorldProject/v2; keep its source and batch rows when regenerating the shared import indexes.
    wiki_facts = sorted((ROOT / "imports/tibiawiki/facts").glob("*.json"))
    import_only = (
        {load(path).get("batch_id") for path in wiki_facts}
        - {row["batch_id"] for row in imports["batches"]}
        - {None}
    )
    kept_sources = [
        row
        for row in load(ROOT / "imports/tibiawiki/sources.json")["sources"]
        if row["import_batch_id"] in import_only
    ]
    kept_batches = [
        row
        for row in load(ROOT / "imports/tibiawiki/batches.json")["batches"]
        if row["batch_id"] in import_only
    ]
    outputs = {
        "imports/crystalserver/sources.json": {
            "schema": "OTERYN_IMPORT_SOURCES/v1",
            "sources": [
                row
                for row in sources["sources"]
                if row["key"] == "oteryn:source.crystalserver"
            ],
        },
        "imports/crystalserver/batches.json": {
            "schema": "OTERYN_IMPORT_BATCHES/v1",
            "batches": [
                row
                for row in imports["batches"]
                if row["source_repository"] == "zimbadev/crystalserver"
            ],
        },
        "imports/canary/sources.json": {
            "schema": "OTERYN_IMPORT_SOURCES/v1",
            "sources": [
                row
                for row in sources["sources"]
                if row["key"] == "oteryn:source.canary"
            ],
        },
        "imports/canary/batches.json": {
            "schema": "OTERYN_IMPORT_BATCHES/v1",
            "batches": [
                row
                for row in imports["batches"]
                if row["source_repository"] == "opentibiabr/canary"
            ],
        },
        "imports/canary/bindings/creatures.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Creature",
            "bindings": [
                row
                for row in creature_bindings
                if row["source_key"] == "oteryn:source.canary"
            ],
        },
        # Game version 15.30: creatures CrystalServer has at its pinned 15.30 commit and Canary lacks bind to the Crystal file.
        "imports/crystalserver/bindings/creatures.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Creature",
            "bindings": [
                row
                for row in creature_bindings
                if row["source_key"] == "oteryn:source.crystalserver"
            ],
        },
        "imports/forgottenserver/sources.json": {
            "schema": "OTERYN_IMPORT_SOURCES/v1",
            "sources": [
                row
                for row in sources["sources"]
                if row["key"] == "oteryn:source.forgottenserver"
            ],
        },
        "imports/forgottenserver/batches.json": {
            "schema": "OTERYN_IMPORT_BATCHES/v1",
            "batches": [
                row
                for row in imports["batches"]
                if row["source_repository"] == "otland/forgottenserver"
            ],
        },
        "imports/forgottenserver/bindings/creatures.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Creature",
            "bindings": [
                row
                for row in creature_bindings
                if row["source_key"] == "oteryn:source.forgottenserver"
            ],
        },
        "imports/tibiawiki/sources.json": {
            "schema": "OTERYN_IMPORT_SOURCES/v1",
            "sources": [
                row
                for row in sources["sources"]
                if row["key"] == "oteryn:source.tibiawiki"
            ]
            + kept_sources,
        },
        "imports/tibiawiki/batches.json": {
            "schema": "OTERYN_IMPORT_BATCHES/v1",
            "batches": [
                row
                for row in imports["batches"]
                if row["batch_id"]
                in {
                    source["import_batch_id"]
                    for source in sources["sources"]
                    if source["key"] == "oteryn:source.tibiawiki"
                }
            ]
            + kept_batches,
        },
        "imports/tibiawiki/bindings/items.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Item",
            "bindings": item_bindings,
        },
        "imports/tibiawiki/bindings/mounts.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Mount",
            "bindings": mount_bindings,
        },
        # D44 wiki-authored creatures bind to their TibiaWiki page id.
        "imports/tibiawiki/bindings/creatures.json": {
            "schema": "OTERYN_SOURCE_IDENTITY_BINDINGS/v1",
            "family": "Creature",
            "bindings": [
                row
                for row in creature_bindings
                if row["source_key"] == "oteryn:source.tibiawiki"
            ],
        },
        "imports/tibiawiki/facts/items-wave1.json": {
            "schema": "OTERYN_IMPORTED_FACT_PROVENANCE/v1",
            "family": "Item",
            "batch_id": wave1["batch_id"],
            "snapshot_sha256": wave1["source"]["snapshot_sha256"],
            "records": wave1_facts,
        },
    }
    for relative, value in outputs.items():
        write(relative, value)

    write(
        "content/cosmetics/mounts/index.json",
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": "Mount",
            "record_count": len(mount_rows),
            "shards": [mount_relative],
            "legacy_source": {
                "path": "content/world/definitions/declarations.json",
                "git_blob_sha": declarations_blob_sha,
                "schema": declarations["schema"],
            },
            "attached_editor_entries": sum(
                row["target"]["family"] == "Mount" for row in editor["entries"]
            ),
            "attached_source_bindings": len(mount_bindings),
        },
    )

    npc_declarations = [
        row for row in declarations["records"] if row.get("kind") == "NPC"
    ]
    if len(npc_declarations) != 1296:
        raise RuntimeError(f"NPC_SOURCE_COUNT_MISMATCH:{len(npc_declarations)}")

    npc_rows = []
    for declaration in npc_declarations:
        target = {
            "family": "NPC",
            "key": declaration["identity"]["key"],
            "revision": declaration["identity"]["revision"],
        }
        key = target_id(target)
        row = {"declaration": declaration}
        if key in bindings:
            row["source_bindings"] = bindings[key]
        npc_rows.append(row)

    npc_shards: list[str] = []
    for start in range(0, len(npc_rows), ITEM_SHARD_SIZE):
        rows = npc_rows[start : start + ITEM_SHARD_SIZE]
        end = start + len(rows) - 1
        relative = f"content/npcs/definitions/npcs-{start:05d}-{end:05d}.json"
        npc_shards.append(relative)
        write(
            relative,
            {
                "schema": "OTERYN_NPC_AUTHORING_SHARD/v1",
                "family": "NPC",
                "source_legacy_role": "content/world/definitions/declarations.json",
                "shard": {
                    "index": start // ITEM_SHARD_SIZE,
                    "start": start,
                    "end": end,
                    "count": len(rows),
                },
                "records": rows,
            },
        )
    npc_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "NPC"
    ]
    write(
        "content/npcs/definitions/index.json",
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": "NPC",
            "record_count": len(npc_rows),
            "shard_size": ITEM_SHARD_SIZE,
            "shards": npc_shards,
            "legacy_source": {
                "path": "content/world/definitions/declarations.json",
                "git_blob_sha": declarations_blob_sha,
                "schema": declarations["schema"],
            },
            "attached_source_bindings": sum(
                len(row.get("source_bindings", [])) for row in npc_rows
            ),
        },
    )

    # Encounter admission (OTERYN_WORLD_PROJECT_V2_ENCOUNTER_ADMISSION_V1): declaration, profile and source binding per row.
    encounter_rows = []
    for declaration in (
        row for row in declarations["records"] if row.get("kind") == "Encounter"
    ):
        key = (
            "Encounter",
            declaration["identity"]["key"],
            declaration["identity"]["revision"],
        )
        row = {"declaration": declaration}
        if key in profiles:
            row["authoring"] = profiles[key]
        if key in bindings:
            row["source_bindings"] = bindings[key]
        encounter_rows.append(row)
    encounter_shards: list[str] = []
    for start in range(0, len(encounter_rows), ITEM_SHARD_SIZE):
        rows = encounter_rows[start : start + ITEM_SHARD_SIZE]
        end = start + len(rows) - 1
        relative = (
            f"content/encounters/definitions/encounters-{start:05d}-{end:05d}.json"
        )
        encounter_shards.append(relative)
        write(
            relative,
            {
                "schema": "OTERYN_ENCOUNTER_AUTHORING_SHARD/v1",
                "family": "Encounter",
                "source_legacy_role": "content/world/definitions/declarations.json",
                "shard": {
                    "index": start // ITEM_SHARD_SIZE,
                    "start": start,
                    "end": end,
                    "count": len(rows),
                },
                "records": rows,
            },
        )
    encounter_bindings = [
        row
        for row in sources["source_identity_bindings"]
        if row["target"]["family"] == "Encounter"
    ]
    write(
        "content/encounters/definitions/index.json",
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": "Encounter",
            "record_count": len(encounter_rows),
            "shard_size": ITEM_SHARD_SIZE,
            "shards": encounter_shards,
            "legacy_source": {
                "path": "content/world/definitions/declarations.json",
                "git_blob_sha": declarations_blob_sha,
                "schema": declarations["schema"],
            },
            "attached_authoring_profiles": sum(
                "authoring" in row for row in encounter_rows
            ),
            "attached_source_bindings": sum(
                len(row.get("source_bindings", [])) for row in encounter_rows
            ),
        },
    )

    dialogue_declarations = [
        row for row in declarations["records"] if row.get("kind") == "Dialogue"
    ]
    if len(dialogue_declarations) != 859:
        raise RuntimeError(
            f"DIALOGUE_SOURCE_COUNT_MISMATCH:{len(dialogue_declarations)}"
        )

    # No source bindings exist for Dialogue declarations (WorldProject/v2 NPC admission wave A).
    dialogue_rows = [
        {"declaration": declaration} for declaration in dialogue_declarations
    ]
    dialogue_shards: list[str] = []
    for start in range(0, len(dialogue_rows), ITEM_SHARD_SIZE):
        rows = dialogue_rows[start : start + ITEM_SHARD_SIZE]
        end = start + len(rows) - 1
        relative = f"content/dialogues/definitions/dialogues-{start:05d}-{end:05d}.json"
        dialogue_shards.append(relative)
        write(
            relative,
            {
                "schema": "OTERYN_DIALOGUE_AUTHORING_SHARD/v1",
                "family": "Dialogue",
                "source_legacy_role": "content/world/definitions/declarations.json",
                "shard": {
                    "index": start // ITEM_SHARD_SIZE,
                    "start": start,
                    "end": end,
                    "count": len(rows),
                },
                "records": rows,
            },
        )
    write(
        "content/dialogues/definitions/index.json",
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": "Dialogue",
            "record_count": len(dialogue_rows),
            "shard_size": ITEM_SHARD_SIZE,
            "shards": dialogue_shards,
            "legacy_source": {
                "path": "content/world/definitions/declarations.json",
                "git_blob_sha": declarations_blob_sha,
                "schema": declarations["schema"],
            },
        },
    )

    document_rows = [
        {"declaration": row}
        for row in declarations["records"]
        if row.get("kind") == "Document"
    ]
    if len(document_rows) != 1609 or any(
        row["target"]["family"] == "Document"
        for row in sources["source_identity_bindings"]
    ):
        raise RuntimeError("DOCUMENT_SOURCE_COUNT_OR_BINDING_MISMATCH")
    document_shards = []
    for start in range(0, len(document_rows), ITEM_SHARD_SIZE):
        rows = document_rows[start : start + ITEM_SHARD_SIZE]
        end = start + len(rows) - 1
        relative = f"content/documents/documents-{start:05d}-{end:05d}.json"
        document_shards.append(relative)
        write(
            relative,
            {
                "schema": "OTERYN_DOCUMENT_AUTHORING_SHARD/v1",
                "family": "Document",
                "source_legacy_role": "content/world/definitions/declarations.json",
                "shard": {
                    "index": start // ITEM_SHARD_SIZE,
                    "start": start,
                    "end": end,
                    "count": len(rows),
                },
                "records": rows,
            },
        )
    write(
        "content/documents/index.json",
        {
            "schema": "OTERYN_FAMILY_INDEX/v1",
            "family": "Document",
            "record_count": len(document_rows),
            "shard_size": ITEM_SHARD_SIZE,
            "shards": document_shards,
            "legacy_source": {
                "path": "content/world/definitions/declarations.json",
                "git_blob_sha": declarations_blob_sha,
                "schema": declarations["schema"],
            },
        },
    )

    service_records = [
        row for row in declarations["records"] if row.get("kind") == "Service"
    ]
    if len(service_records) != 407:
        raise RuntimeError(f"SERVICE_SOURCE_COUNT_MISMATCH:{len(service_records)}")

    service_shards: dict[str, list[str]] = {}
    service_counts: dict[str, int] = {}
    for family, (node, stem, field) in SERVICE_FAMILIES.items():
        # Native serialization omits empty arrays; source-held merchants keep their
        # existing trade identities and Service declarations even with no offers.
        records = [
            row
            for row in service_records
            if field in row
            or row["identity"]["key"].startswith(f"oteryn:service.{stem}.")
        ]
        service_counts[family] = len(records)
        service_shards[family] = []
        # Keep the published legacy trade shard stable when adding service variants.
        shard_size = 324 if family == "Service.Trade" else ITEM_SHARD_SIZE
        for start in range(0, len(records), shard_size):
            rows = [
                {"declaration": declaration}
                for declaration in records[start : start + shard_size]
            ]
            end = start + len(rows) - 1
            relative = f"{node}{stem}-{start:05d}-{end:05d}.json"
            service_shards[family].append(relative)
            write(
                relative,
                {
                    "schema": "OTERYN_SERVICE_AUTHORING_SHARD/v1",
                    "family": family,
                    "source_legacy_role": "content/world/definitions/declarations.json",
                    "shard": {
                        "index": start // shard_size,
                        "start": start,
                        "end": end,
                        "count": len(rows),
                    },
                    "records": rows,
                },
            )
        write(
            f"{node}index.json",
            {
                "schema": "OTERYN_FAMILY_INDEX/v1",
                "family": family,
                "record_count": len(records),
                "shard_size": shard_size,
                "shards": service_shards[family],
                "legacy_source": {
                    "path": "content/world/definitions/declarations.json",
                    "git_blob_sha": declarations_blob_sha,
                    "schema": declarations["schema"],
                },
            },
        )
    if sum(service_counts.values()) != len(service_records):
        raise RuntimeError(f"SERVICE_FIELD_SPLIT_MISMATCH:{service_counts}")

    charm_index = load(ROOT / CHARM_INDEX)
    if (
        charm_index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or charm_index.get("family") != "Charm"
    ):
        raise RuntimeError("CHARM_INDEX_MISSING")
    charm_count = charm_index["record_count"]
    proficiency_index = load(ROOT / PROFICIENCY_INDEX)
    if (
        proficiency_index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or proficiency_index.get("family") != "Proficiency"
    ):
        raise RuntimeError("PROFICIENCY_INDEX_MISSING")
    proficiency_count = proficiency_index["record_count"]
    reward_claim_index = load(ROOT / REWARD_CLAIM_INDEX)
    if (
        reward_claim_index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or reward_claim_index.get("family") != "RewardClaim"
    ):
        raise RuntimeError("REWARD_CLAIM_INDEX_MISSING")
    reward_claim_count = reward_claim_index["record_count"]
    starter_kit_index = load(ROOT / STARTER_KIT_INDEX)
    if (
        starter_kit_index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or starter_kit_index.get("family") != "StarterKit"
    ):
        raise RuntimeError("STARTER_KIT_INDEX_MISSING")
    starter_kit_count = starter_kit_index["record_count"]
    quest_families, quest_managed = retained_quest_registration(ROOT)
    creature_managed = [path for shards in creature_shards.values() for path in shards]
    creature_managed += [f"{node}index.json" for node, _ in CREATURE_FAMILIES.values()]
    service_managed = [path for shards in service_shards.values() for path in shards]
    service_managed += [f"{node}index.json" for node, _, _ in SERVICE_FAMILIES.values()]
    for relative, data in cosmetics_outputs.items():
        path = ROOT / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    managed = sorted(
        [
            *cosmetics_outputs,
            *(
                ["content/cosmetics/outfits/authoring.json"]
                if cosmetics_outputs
                else []
            ),
            *item_shards,
            RANGED_PROFILES,
            mount_relative,
            "content/items/index.json",
            "content/cosmetics/mounts/index.json",
            *creature_managed,
            *npc_shards,
            "content/npcs/definitions/index.json",
            *encounter_shards,
            "content/encounters/definitions/index.json",
            *dialogue_shards,
            "content/dialogues/definitions/index.json",
            *document_shards,
            "content/documents/index.json",
            *service_managed,
            CHARM_INDEX,
            *charm_index["shards"],
            PROFICIENCY_INDEX,
            *proficiency_index["shards"],
            PROFICIENCY_BINDINGS,
            REWARD_CLAIM_INDEX,
            *reward_claim_index["shards"],
            STARTER_KIT_INDEX,
            *starter_kit_index["shards"],
            *quest_managed,
            *outputs.keys(),
        ]
    )
    # A family that grows renames its last shard; drop the superseded shard files so every shard is managed.
    shard_name = re.compile(r"-\d{5}-\d{5}\.json$")
    managed_set = set(managed)
    for directory in sorted(
        {
            (ROOT / path).parent
            for path in managed
            if shard_name.search(path) and path not in item_shards
        }
    ):
        for stale in sorted(directory.glob("*.json")):
            relative = stale.relative_to(ROOT).as_posix()
            if shard_name.search(stale.name) and relative not in managed_set:
                stale.unlink()
    write_registry(
        "content/manifest.json",
        {
            "schema": "OTERYN_GAME_CONTENT_TREE_MANIFEST/v1",
            "project_revision": REVISION,
            "admission_main": ADMISSION_MAIN,
            "managed_files": [{"path": path} for path in managed],
            "families": {
                "Item": {
                    "records": len(item_records),
                    "index": "content/items/index.json",
                },
                "Mount": {
                    "records": len(mount_rows),
                    "index": "content/cosmetics/mounts/index.json",
                },
                "Charm": {"records": charm_count, "index": CHARM_INDEX},
                "Proficiency": {
                    "records": proficiency_count,
                    "index": PROFICIENCY_INDEX,
                },
                "RewardClaim": {
                    "records": reward_claim_count,
                    "index": REWARD_CLAIM_INDEX,
                },
                "StarterKit": {
                    "records": starter_kit_count,
                    "index": STARTER_KIT_INDEX,
                },
                **quest_families,
                **{
                    family: {
                        "records": creature_counts[family],
                        "index": f"{node}index.json",
                    }
                    for family, (node, _) in CREATURE_FAMILIES.items()
                },
                "NPC": {
                    "records": len(npc_rows),
                    "index": "content/npcs/definitions/index.json",
                },
                "Encounter": {
                    "records": len(encounter_rows),
                    "index": "content/encounters/definitions/index.json",
                },
                "Dialogue": {
                    "records": len(dialogue_rows),
                    "index": "content/dialogues/definitions/index.json",
                },
                "Document": {
                    "records": len(document_rows),
                    "index": "content/documents/index.json",
                },
                **{
                    family: {
                        "records": service_counts[family],
                        "index": f"{node}index.json",
                    }
                    for family, (node, _, _) in SERVICE_FAMILIES.items()
                },
            },
            "compatibility": {
                "legacy_root": "content/world",
                "legacy_mutated": False,
                "runtime_switch_authorized": False,
            },
        },
        root=stage,
    )
    write_registry(
        "content/content.lock.json",
        {
            "schema": "OTERYN_GAME_CONTENT_TREE_LOCK/v1",
            "project_revision": REVISION,
            "admission_main": ADMISSION_MAIN,
            "legacy_blobs": {
                "reference": git_blob_sha(LEGACY / "definitions" / "reference.json"),
                "declarations": declarations_blob_sha,
                "editor": git_blob_sha(LEGACY / "editor" / "author.json"),
                "sources": git_blob_sha(LEGACY / "provenance" / "sources.json"),
                "imports": git_blob_sha(LEGACY / "provenance" / "imports.json"),
            },
            "family_counts": {
                "Item": len(item_records),
                "Mount": len(mount_rows),
                **creature_counts,
                "NPC": len(npc_rows),
                "Encounter": len(encounter_rows),
                "Dialogue": len(dialogue_rows),
                "Document": len(document_rows),
                **service_counts,
                "Charm": charm_count,
                "Proficiency": proficiency_count,
                "RewardClaim": reward_claim_count,
                "StarterKit": starter_kit_count,
                **{
                    family: value["records"] for family, value in quest_families.items()
                },
            },
            "item_authoring_counts": {
                "authoring": len(authoring_by_target),
                "taxonomy": len(taxonomy_rows),
                "relation_sources": len(relation_rows),
            },
            "source_binding_counts": {
                "Item": len(item_bindings),
                "Mount": len(mount_bindings),
                "Creature": len(creature_bindings),
                "NPC": len(npc_bindings),
                "Encounter": len(encounter_bindings),
            },
            "authoring_profile_counts": dict(
                sorted(Counter(family for family, _, _ in profiles).items())
            ),
            "editor_entry_counts": {
                "Item": sum(
                    row["target"]["family"] == "Item" for row in editor["entries"]
                ),
                "Mount": sum(
                    row["target"]["family"] == "Mount" for row in editor["entries"]
                ),
            },
        },
        root=stage,
    )
    write_registry(
        "content/project.json",
        {
            "schema": "OTERYN_GAME_CONTENT_TREE_PROJECT/v1",
            "project_revision": REVISION,
            "manifest": "content/manifest.json",
            "content_lock": "content/content.lock.json",
            "migrated_families": [
                "Item",
                "Mount",
                *CREATURE_FAMILIES,
                "NPC",
                "Encounter",
                "Dialogue",
                "Document",
                "Service",
                "Charm",
                "Proficiency",
                "RewardClaim",
                "StarterKit",
                *quest_families,
            ],
            "legacy_compatibility_root": "content/world",
            "runtime_source": "legacy_until_separately_qualified",
            "next_population_families": [
                family
                for family in [
                    "Quest",
                    "Achievement",
                    "Outfit",
                    "Area",
                    "House",
                    "WorldObject",
                ]
                if family not in quest_families
            ],
        },
        root=stage,
    )
    refresh_bestiary_inventory(ROOT)
    # The model hashes the spawn corpus; compile it against the new Creature shards.
    subprocess.run(
        [sys.executable, str(ROOT / "tools/world-bundle-compiler/convert_spawns.py")],
        cwd=ROOT,
        check=True,
    )
    register_item_tree(
        stage,
        reference,
        editor,
        sources,
        item_records,
        authoring_by_target,
        editors,
        bindings,
        unlowered_candidates,
    )
    print(
        f"PASS items={len(item_records)} creatures={creature_counts['Creature']} creature_records={sum(creature_counts.values())} creature_profiles={len(profiles)} item_shards={len(item_shards)} mounts={len(mount_rows)} authoring={len(authoring_by_target)} taxonomy={len(taxonomy_rows)} relation_sources={len(relation_rows)} relations={sum(len(row['relations']) for row in relation_rows)} npcs={len(npc_rows)} encounters={len(encounter_rows)} npc_bindings={len(npc_bindings)} dialogues={len(dialogue_rows)} service_trade={service_counts['Service.Trade']} service_travel={service_counts['Service.Travel']}"
    )
    # Static rulesets are outside the legacy DefinitionFamily registry. Restore
    # their separately qualified registration after rebuilding the legacy tree.
    # Imbuement bindings pin the admitted Item definitions, including their
    # custody headers. Rebuild that evidence from the published Item tree.
    imbuement = ROOT / "tools/content-schema/imbuement-authoring"
    subprocess.run(
        [sys.executable, str(imbuement / "refresh_binding_evidence_pin.py")],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(
        [sys.executable, str(imbuement / "imbuement_authoring.py"), "build"],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(
        [
            sys.executable,
            str(ROOT / "tools/content-schema/imbuement-authoring/imbuement_content.py"),
            "content",
        ],
        cwd=ROOT,
        check=True,
    )
    subprocess.run(
        [
            sys.executable,
            str(ROOT / "tools/content-schema/craft-authoring/craft_authoring.py"),
            "content",
        ],
        cwd=ROOT,
        check=True,
    )
    return 0


def cli(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--items-only",
        action="store_true",
        help="refresh Item prerequisites without other families or registry generation",
    )
    mode.add_argument("--refresh-bestiary-inventory", action="store_true")
    args = parser.parse_args(argv)
    if args.refresh_bestiary_inventory:
        refresh_bestiary_inventory(ROOT)
        print("PASS canonical Creature/Bestiary reader inventory refreshed")
        return 0
    stage = os.environ.get("OTERYN_STAGED_ITEM_ROOT") if args.items_only else None
    return main(items_only=args.items_only, output_root=Path(stage) if stage else None)


if __name__ == "__main__":
    raise SystemExit(cli())
