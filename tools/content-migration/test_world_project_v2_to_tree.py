#!/usr/bin/env python3
import argparse
import copy
import importlib.util
import json
import re
import sys
from pathlib import Path
from unittest.mock import patch

from parallel_checks import Check, run_checks

ROOT = Path(__file__).resolve().parents[2]


def test_relation_rows_route_by_owner():
    """D322: PR Use validation applies to PR Use rows only; main-only rows keep main's checks."""
    spec = importlib.util.spec_from_file_location(
        "migration_d322",
        ROOT / "tools/content-migration/validate_world_project_v2_to_tree.py",
    )
    migration = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(migration)
    targets = migration.use_relation_targets()
    relations = {
        migration.target_id(row["source"])
        for row in migration.load(ROOT / "content/items/relations/items.json")[
            "records"
        ]
    }
    real_use = migration.validate_use_relation
    routed = []
    migration.validate_use_relation = lambda row, definition: (
        routed.append(migration.target_id(row["source"])),
        real_use(row, definition),
    )
    with patch.object(
        migration,
        "validate_item_enrichment",
        wraps=migration.validate_item_enrichment,
    ) as enrichment:
        migration.main()
    enrichment.assert_called_once()
    enrichment_args = enrichment.call_args
    migration.validate_use_relation = real_use
    # Main-only rows exist and none of them reaches the PR Use validator.
    assert len(routed) == 55 and set(routed) <= targets and relations - targets, (
        "main-only relation row routed to Use"
    )
    # A PR Use row whose sealed Use owner is lost falls out of the closed55 and fails closed.
    dropped = min(set(routed))
    real_targets = migration.use_relation_targets
    migration.use_relation_targets = lambda: real_targets() - {dropped}
    try:
        try:
            migration.validate_item_enrichment(
                *enrichment_args.args, **enrichment_args.kwargs
            )
        except migration.ValidationError as error:
            assert str(error) == "RELATION_COVERAGE", error
        else:
            raise AssertionError("PR Use row without its sealed owner accepted")
        with patch(
            "register_spell_families.outputs",
            side_effect=AssertionError("invalid ownership reached full content replay"),
        ):
            try:
                migration.main()
            except migration.ValidationError as error:
                assert str(error) == "RELATION_COVERAGE", error
            else:
                raise AssertionError("PR Use row without its sealed owner accepted")
    finally:
        migration.use_relation_targets = real_targets
    print("ok test_relation_rows_route_by_owner")


def test_closed_weapon_metadata_admission():
    spec = importlib.util.spec_from_file_location(
        "migration",
        ROOT / "tools/content-migration/validate_world_project_v2_to_tree.py",
    )
    migration = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(migration)
    rows, receipt = migration.closed_weapon_metadata()
    owners = {
        migration.target_id(row["item"]): copy.deepcopy(row)
        for row in receipt["parent_authoring"]
    }
    for key, row in rows.items():
        owners.setdefault(key, {"item": row["target"]}).update(
            copy.deepcopy(row["facts"])
        )
    migration.extend_forge289_owners(owners)
    aliases = migration.item_alias_targets()
    staged = {
        migration.staged_item_target(row["target"], aliases): row
        for row in migration.load(
            ROOT
            / "docs/agents/evidence/OTV2-20260925-item-enrichment-wave1-staged.json"
        )["items"]
    }
    migration.validate_item_authoring_targets(owners, staged)
    key = list(rows)[-1]
    field = next(iter(rows[key]["facts"]))
    variants = []
    for mutation in (
        lambda row: row.pop(field),
        lambda row: row.update(use_ability="invented"),
        lambda row: row["item"].update(revision="wrong"),
        lambda row: row.update({field: False}),
    ):
        bad = copy.deepcopy(owners)
        mutation(bad[key])
        variants.append(bad)
    wrong = copy.deepcopy(owners)
    wrong[key][field] = (
        {"numerator": 1, "denominator": 100}
        if isinstance(wrong[key][field], dict)
        else wrong[key][field] + 1
    )
    variants += [
        wrong,
        {k: v for k, v in owners.items() if k != key},
        owners | {("Item", "unlisted", "definition-r1"): {}},
    ]
    for bad in variants:
        try:
            migration.validate_item_authoring_targets(bad, staged)
        except migration.ValidationError:
            pass
        else:
            raise AssertionError("unqualified weapon owner accepted")
    admitted = {
        migration.target_id(row["source"]): row
        for row in receipt["new_derived_relations"]
    }
    definitions = {
        migration.target_id(row["identity"]): row
        for row in migration.load(ROOT / "content/world/definitions/reference.json")[
            "records"
        ]
    }
    relation_key = next(iter(admitted))
    row, definition = admitted[relation_key], definitions[relation_key]
    migration.validate_weapon_relation(row, definition, rows, admitted)
    for value in (None, 0, True):
        bad = copy.deepcopy(definition)
        bad["semantics"]["imbuement"] = (
            {"state": "UNKNOWN"}
            if value is None
            else {
                "state": "KNOWN",
                "value": {"slot_count": {"state": "KNOWN", "value": value}},
            }
        )
        try:
            migration.validate_weapon_relation(row, bad, rows, admitted)
        except migration.ValidationError:
            pass
        else:
            raise AssertionError("unknown/non-positive slot accepted")
    for mutation in (
        lambda r: r["relations"][0].update(basis="weapon_attack_modifier_points"),
        lambda r: r["relations"][0].update(ruleset="rulesets/items/exaltation-forge/"),
        lambda r: r["relations"].append(copy.deepcopy(r["relations"][0])),
        lambda r: r["source"].update(key="unlisted"),
        lambda r: r.update(extra="unqualified"),
    ):
        bad = copy.deepcopy(row)
        mutation(bad)
        try:
            migration.validate_weapon_relation(bad, definition, rows, admitted)
        except migration.ValidationError:
            pass
        else:
            raise AssertionError("unqualified weapon relation accepted")
    read_bytes = Path.read_bytes
    with patch(
        "pathlib.Path.read_bytes",
        lambda p: (
            b"forged"
            if p.name == "OTV2-20261002-item-weapon-metadata-promotion-v1.json"
            else read_bytes(p)
        ),
    ):
        try:
            migration.closed_weapon_metadata()
        except migration.ValidationError as error:
            assert str(error) == "WEAPON_METADATA_PACKET_DIGEST"
        else:
            raise AssertionError("forged weapon packet accepted")
    print("ok test_closed_weapon_metadata_admission")


def assert_document_roundtrip_negatives(declarations, sources):
    import validate_world_project_v2_to_tree as validator

    docs = [row for row in declarations["records"] if row.get("kind") == "Document"]
    rows = [{"declaration": row} for row in docs]
    assert validator.validate_document_rows(rows, declarations, sources) == 1609
    bad_rows = copy.deepcopy(rows)
    bad_rows[0]["declaration"]["content"][0] += " altered"
    bad_reference = copy.deepcopy(declarations)
    creature = next(
        row
        for row in bad_reference["authoring_profiles"]
        if row["data"]["kind"] == "Creature"
    )
    creature["data"]["profile"].setdefault("details", {})["encyclopedia_document"] = {
        "family": "Document",
        "key": "oteryn:document/missing",
        "revision": "definition-r1",
    }
    bad_binding = copy.deepcopy(sources)
    bad_binding["source_identity_bindings"].append(
        {"target": {"family": "Document", **docs[0]["identity"]}}
    )
    for args in [
        (rows[:-1], declarations, sources),
        (bad_rows, declarations, sources),
        (rows, bad_reference, sources),
        (rows, declarations, bad_binding),
    ]:
        try:
            validator.validate_document_rows(*args)
        except validator.ValidationError:
            pass
        else:
            raise AssertionError(
                "Dropped/rewritten Document, dangling ref or fabricated binding was accepted"
            )


def test_closed_bank_admission():
    spec = importlib.util.spec_from_file_location(
        "bank_migration",
        ROOT / "tools/content-migration/validate_world_project_v2_to_tree.py",
    )
    migration = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(migration)
    declarations = json.loads(
        (ROOT / "content/world/definitions/declarations.json").read_text()
    )
    migration.validate_native_bank_admission(declarations)
    mutations = []
    # Each operator changes one admitted data invariant, leaving all unrelated facts intact.
    for operation in (
        "missing_flag",
        "false_flag",
        "wrong_provenance",
        "extra_offer",
        "duplicate_bank",
        "missing_consumer",
        "other_consumer",
        "changed_farewell",
        "generated_greeting",
        "missing_s10_consumer",
        "other_s10_consumer",
        "duplicate_s10_reference",
    ):
        bad = copy.deepcopy(declarations)
        service = next(
            row
            for row in bad["records"]
            if row.get("kind") == "Service" and row.get("bank") is True
        )
        npc = next(
            row
            for row in bad["records"]
            if row.get("kind") == "NPC"
            and row["identity"]["key"] == "oteryn:npc.paulie"
        )
        dialogue = next(
            row
            for row in bad["records"]
            if row.get("kind") == "Dialogue"
            and row["identity"]["key"] == "oteryn:dialogue.npc.paulie"
        )
        if operation in (
            "missing_s10_consumer",
            "duplicate_s10_reference",
            "other_s10_consumer",
        ):
            standard = {
                "family": "Service",
                "key": "oteryn:service.bank.standard",
                "revision": "definition-r1",
            }
            target = next(
                row
                for row in bad["records"]
                if row.get("kind") == "NPC"
                and row["identity"]["key"]
                == (
                    "oteryn:npc.norf"
                    if operation == "other_s10_consumer"
                    else "oteryn:npc.atur"
                )
            )
            if operation == "missing_s10_consumer":
                target["services"].remove(standard)
            else:
                target["services"].append(standard)
        elif operation == "missing_flag":
            service.pop("bank")
        elif operation == "false_flag":
            service["bank"] = False
        elif operation == "wrong_provenance":
            service["fields"][0]["value"]["value"] = "profession=banker"
        elif operation == "extra_offer":
            service["offers"] = []
        elif operation == "duplicate_bank":
            bad["records"].append(copy.deepcopy(service))
        elif operation == "missing_consumer":
            npc["services"] = []
        elif operation == "other_consumer":
            other = next(
                row
                for row in bad["records"]
                if row.get("kind") == "NPC"
                and row["identity"]["key"] != "oteryn:npc.paulie"
            )
            other.setdefault("services", []).append(copy.deepcopy(npc["services"][0]))
        elif operation == "changed_farewell":
            dialogue["farewell"] = ["unadmitted replacement"]
        elif operation == "generated_greeting":
            dialogue["greet"] = ["unadmitted generated reply"]
        mutations.append((operation, bad))
    for operation, bad in mutations:
        try:
            migration.validate_native_bank_admission(bad)
        except migration.ValidationError:
            pass
        else:
            raise AssertionError(f"unqualified Bank admission accepted: {operation}")
    print("ok test_closed_bank_admission positive +12 closed negatives")


def test_package_tree_contract():
    source_claim_count = len(
        json.loads(
            (
                ROOT / "tools/content-schema/quest-authoring/samples/chests/claims.json"
            ).read_text()
        )["claims"]
    )
    sys.path.insert(0, str(ROOT / "tools/content-schema/reward-claim-authoring"))
    import engclaim_native
    import nrwicked_native

    source_claim_count += len(engclaim_native.CASES)
    source_claim_count += len(nrwicked_native.records()[0])
    project = json.loads((ROOT / "content/project.json").read_text(encoding="utf-8"))
    manifest = json.loads((ROOT / "content/manifest.json").read_text(encoding="utf-8"))
    lock = json.loads((ROOT / "content/content.lock.json").read_text(encoding="utf-8"))

    assert project["runtime_source"] == "legacy_until_separately_qualified"
    assert manifest["compatibility"] == {
        "legacy_mutated": False,
        "legacy_root": "content/world",
        "runtime_switch_authorized": False,
    }
    from world_project_v2_to_tree import retained_quest_registration

    quest_families, quest_paths = retained_quest_registration(ROOT)
    if quest_families:
        assert (
            "Quest" in project["migrated_families"]
            and "Quest" not in project["next_population_families"]
        )
        assert set(quest_paths).issubset(
            {row["path"] for row in manifest["managed_files"]}
        )

    reference = json.loads(
        (ROOT / "content/world/definitions/reference.json").read_text()
    )
    from market_ware_item_profiles import LATEST
    from validate_world_project_v2_to_tree import source_qualified_item_references

    latest = sorted(map(int, json.loads((ROOT / LATEST).read_bytes())["items"]))
    assert len(latest) == 73
    expected_items = source_qualified_item_references(reference, ROOT)
    legacy_items = [
        row for row in reference["records"] if row["identity"]["family"] == "Item"
    ]
    assert len(legacy_items) == 34111, "legacy package count remains unchanged"
    assert [row["identity"]["key"] for row in expected_items[len(legacy_items) :]] == [
        f"oteryn:item.tibia.i{item}"
        for item in (
            43860,
            43589,
            43590,
            42851,
            42853,
            43625,
            35136,
            35686,
            48109,
            49120,
            40016,
            40598,
            40601,
            40603,
            # q115 train 2: three 20 Years a Cook Items and the Magnolia torch.
            44525,
            44527,
            44528,
            54610,
            48227,
            49362,
            36547,
            36548,
            11108,
            8748,
            39934,
            39935,
            39936,
            39937,
            39938,
            39939,
            48340,
            48401,
            48396,
            # LF train: the initial Rootthing corpse stages.
            48402,
            48397,
            # Global client Market wares in client-item-admissions.json.
            53009,
            *range(53174, 53193),
            53287,
            53288,
            53423,
            54755,
            *latest,
        )
    ], "only the exact source-qualified reference extensions are admitted"
    # Replaying an extension with a changed semantic fact must refuse, not normalize it.
    tampered = copy.deepcopy(reference)
    tampered["records"].extend(copy.deepcopy(expected_items[len(legacy_items) :]))
    # The Market ware owner completes 43860 after its reference stage. Restore the exact
    # reference row, so that the tampered row below is the only changed fact.
    import boss_conditional_item_reference as conditional

    completed = next(
        row for row in tampered["records"] if row["identity"]["key"] == conditional.KEY
    )
    completed.clear()
    completed.update(conditional.definition())
    next(
        row
        for row in tampered["records"]
        if row["identity"]["key"] == "oteryn:item.tibia.i43625"
    )["materializable"] = True
    try:
        source_qualified_item_references(tampered, ROOT)
    except ValueError as error:
        assert str(error) == "BOSS_MOVEMENT_REFERENCE_CHANGED", error
    else:
        raise AssertionError("changed source-qualified reference accepted")
    # Official Cradle references retain UNKNOWN semantics and reject changed custody.
    for item in (40016, 40598, 40601, 40603):
        tampered = copy.deepcopy(reference)
        tampered["records"].extend(copy.deepcopy(expected_items[len(legacy_items) :]))
        next(
            row
            for row in tampered["records"]
            if row["identity"]["key"] == f"oteryn:item.tibia.i{item}"
        )["materializable"] = True
        try:
            source_qualified_item_references(tampered, ROOT)
        except ValueError as error:
            assert (
                str(error)
                == f"QREADY1_CRADLE_REFERENCE_CHANGED:oteryn:item.tibia.i{item}"
            ), error
        else:
            raise AssertionError("changed Cradle reference accepted")
    tampered = copy.deepcopy(reference)
    tampered["records"].extend(copy.deepcopy(expected_items[len(legacy_items) :]))
    next(
        row
        for row in tampered["records"]
        if row["identity"]["key"] == "oteryn:item.tibia.i39934"
    )["materializable"] = True
    try:
        source_qualified_item_references(tampered, ROOT)
    except ValueError as error:
        assert (
            str(error)
            == "CRYSTAL_ORDINARY_DOOR_REFERENCE_CHANGED:oteryn:item.tibia.i39934"
        )
    else:
        raise AssertionError("changed Crystal door reference accepted")
    tampered = copy.deepcopy(reference)
    tampered["records"].extend(copy.deepcopy(expected_items[len(legacy_items) :]))
    next(
        row
        for row in tampered["records"]
        if row["identity"]["key"] == "oteryn:item.tibia.i35136"
    )["materializable"] = True
    try:
        source_qualified_item_references(tampered, ROOT)
    except ValueError as error:
        assert str(error) == "Invalid corpse reference 35136", error
    else:
        raise AssertionError("changed source-qualified corpse reference accepted")
    # Match the materializer's source-proven, exact Primal empty-loot admission.
    # Its witness rejects changed identities and every nonempty or unrelated Loot.
    from primal_reference_overlay import apply_reference

    apply_reference(reference["records"], ROOT)
    creature_families = [
        "Creature",
        "Presentation",
        "Behavior",
        "Loot",
        "Ability",
        "Effect",
        "Formula",
    ]
    family_counts = {
        family: sum(row["identity"]["family"] == family for row in reference["records"])
        for family in creature_families
    }
    assert family_counts["Creature"] == 2_138
    # One Crystal 201189f8 star-herb handler extends the frozen129 conversion cohort.
    # The alternate tainted-antler key was a duplicate of the same whole-stack transform.
    conversion_keys = {
        row["identity"]["key"]
        for row in json.loads((ROOT / "content/craft/recipes.json").read_bytes())[
            "records"
        ]
    }
    assert "oteryn:item-conversion.tainted-souls-antler-talisman" in conversion_keys
    assert (
        "oteryn:item-conversion.tainted-souls-sacred-antler-talisman" in conversion_keys
    )
    assert "oteryn:item-conversion.tainted-antler-talisman" not in conversion_keys
    assert (
        lock["family_counts"]
        == {
            "Item": len(expected_items),
            "Mount": 252,  # Exact source-qualified extensions above.
            **family_counts,
            "Document": 1609,
            "Encounter.Raid": json.loads(
                (ROOT / "content/encounters/raids/index.json").read_text()
            )["record_count"],
            "NPC": 1296,
            "Dialogue": 859,
            "Service.Trade": 346,  # 342 plus Coco, Jimbin, his beer variant and day-shift Wes.
            "Service.Travel": 59,
            "Service.Bank": 2,
            "Service.Promotion": 7,
            "Service.Blessing": 10,
            "Encounter": 108,
            "Charm": 25,
            "Proficiency": 443,
            "RewardClaim": source_claim_count,
            "StarterKit": 1,
            "item_conversion": 136,  # q115 adds the Thornfire prepared bucket and Roshamuul three; then the cookie tray fill.
            **{family: value["records"] for family, value in quest_families.items()},
        }
    )
    assert lock["source_binding_counts"] == {
        "Item": 476,
        "Mount": 252,
        "Creature": 2_155,
        "Encounter": 108,
        "NPC": 2747,
    }
    assert lock["editor_entry_counts"] == {"Item": 165, "Mount": 252}

    paths = [row["path"] for row in manifest["managed_files"]]
    assert len(paths) == len(set(paths))
    shard_name = re.compile(r"-\d{5}-\d{5}\.json$")
    for directory in {
        (ROOT / path).parent for path in paths if shard_name.search(path)
    }:
        stale = sorted(
            file.relative_to(ROOT).as_posix()
            for file in directory.glob("*.json")
            if shard_name.search(file.name)
            and file.relative_to(ROOT).as_posix() not in paths
        )
        assert not stale, stale
    assert (
        sum(path.startswith("content/items/definitions/items-") for path in paths) == 69
    )
    assert any(path.startswith("content/cosmetics/mounts/mounts-") for path in paths)
    assert any(
        path.startswith("content/creatures/definitions/creatures-") for path in paths
    )
    assert any(path.startswith("content/npcs/definitions/npcs-") for path in paths)
    assert any(
        path.startswith("content/dialogues/definitions/dialogues-") for path in paths
    )
    assert any(
        path.startswith("content/encounters/definitions/encounters-") for path in paths
    )
    assert any(path.startswith("content/services/trade/trade-") for path in paths)
    assert any(path.startswith("content/services/travel/travel-") for path in paths)
    assert "imports/canary/bindings/creatures.json" in paths
    assert "imports/tibiawiki/bindings/creatures.json" in paths
    assert all(not path.startswith("content/world/") for path in paths)

    assert manifest["families"]["NPC"] == {
        "records": 1296,
        "index": "content/npcs/definitions/index.json",
    }
    assert manifest["families"]["Dialogue"] == {
        "records": 859,
        "index": "content/dialogues/definitions/index.json",
    }
    assert manifest["families"]["Service.Trade"] == {
        "records": 345,  # 342 plus Coco, Jimbin and his beer variant.
        "index": "content/services/trade/index.json",
    }
    assert manifest["families"]["Service.Travel"] == {
        "records": 59,
        "index": "content/services/travel/index.json",
    }
    assert manifest["families"]["Service.Bank"] == {
        "records": 2,
        "index": "content/services/bank/index.json",
    }
    assert manifest["families"]["Service.Promotion"] == {
        "records": 7,
        "index": "content/services/promotion/index.json",
    }
    assert manifest["families"]["Service.Blessing"] == {
        "records": 10,
        "index": "content/services/blessings/index.json",
    }
    assert any(path.startswith("content/services/bank/bank-") for path in paths)
    assert manifest["families"]["Charm"] == {
        "records": 25,
        "index": "content/charms/index.json",
    }
    assert (
        "Charm" in project["migrated_families"]
        and "Charm" not in project["next_population_families"]
    )
    assert (
        any(path.startswith("content/charms/charms-") for path in paths)
        and "content/charms/index.json" in paths
    )
    assert manifest["families"]["Proficiency"] == {
        "records": 443,
        "index": "content/proficiencies/index.json",
    }
    assert (
        "Proficiency" in project["migrated_families"]
        and "Proficiency" not in project["next_population_families"]
    )
    assert (
        sum(path.startswith("content/proficiencies/proficiencies-") for path in paths)
        == 3
    )
    assert (
        "content/proficiencies/index.json" in paths
        and "content/proficiencies/bindings.json" in paths
    )
    assert manifest["families"]["RewardClaim"] == {
        "records": source_claim_count,
        "index": "content/interactions/reward_claims/index.json",
    }
    assert "RewardClaim" in project["migrated_families"]
    assert (
        sum(
            path.startswith("content/interactions/reward_claims/reward-claims-")
            for path in paths
        )
        == 3
    )
    assert "content/interactions/reward_claims/index.json" in paths
    assert manifest["families"]["StarterKit"] == {
        "records": 1,
        "index": "content/starter/index.json",
    }
    assert "StarterKit" in project["migrated_families"]
    assert (
        "content/starter/starter-kits-00000-00000.json" in paths
        and "content/starter/index.json" in paths
    )
    assert (
        "NPC" in project["migrated_families"]
        and "Dialogue" in project["migrated_families"]
        and "Service" in project["migrated_families"]
    )
    assert (
        "NPC" not in project["next_population_families"]
        and "Dialogue" not in project["next_population_families"]
        and "Service" not in project["next_population_families"]
    )

    assert manifest["families"]["Document"] == {
        "records": 1609,
        "index": "content/documents/index.json",
    }
    assert "Document" in project["migrated_families"]
    assert sum(path.startswith("content/documents/documents-") for path in paths) == 4
    assert (
        "content/documents/index.json" in paths
        and "Document" not in lock["source_binding_counts"]
    )

    print(f"PASS managed_files={len(paths)} item_shards=69")


def test_document_contract():
    assert_document_roundtrip_negatives(
        json.loads((ROOT / "content/world/definitions/declarations.json").read_text()),
        json.loads((ROOT / "content/world/provenance/sources.json").read_text()),
    )


INTERNAL_CHECKS = {
    "package-tree-contract": test_package_tree_contract,
    "document-roundtrip-negatives": test_document_contract,
    "closed-weapon-metadata": test_closed_weapon_metadata_admission,
    "relation-row-ownership": test_relation_rows_route_by_owner,
    "closed-bank-admission": test_closed_bank_admission,
}


def check_inventory(*, workflow_checks=False):
    checks = [
        Check(name, (sys.executable, str(Path(__file__).resolve()), "--case", name))
        for name in INTERNAL_CHECKS
    ]

    def schedule_check(command, *, cwd=None, check=True):
        if not check:
            raise ValueError("every migration check must propagate failures")
        if command[1:4] == ["-m", "unittest", "-v"]:
            # The previous single unittest invocation named these exact modules/classes.
            # Keep each complete module, with its own interpreter and fixture lifetime.
            checks.extend(
                Check(name, tuple(command[:4] + [name]), cwd) for name in command[4:]
            )
        else:
            checks.append(Check(Path(command[1]).name, tuple(command), cwd))

    # The admitted native successor must reproduce exact bytes over immutable r25.
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_monster_seven_spell_overlay.py"),
        ],
        check=True,
    )

    # Keep the standalone Quest preservation guards on the migration workflow's test path.
    schedule_check(
        [
            sys.executable,
            str(
                ROOT / "tools/content-migration/test_quest_registration_preservation.py"
            ),
        ],
        check=True,
    )

    # Run complete custody modules and retained QN3/Feaster source contracts.
    schedule_check(
        [
            sys.executable,
            "-m",
            "unittest",
            "-v",
            "test_boss_corpse_profiles",
            "test_authored_npc_item_profiles",
            "test_quest_corpse_profiles",
            "test_boss_reward_yield_profiles",
            "test_ordinary_loot_weights",
            "test_equipment_source_overlaps",
            "test_equipment_known_speed_pin",
            "test_refresh_equipment_profile_pin",
            "test_refresh_season_creature_inventory",
            "test_m42_cooking_canonical",
            "test_quest_batch3_item_profiles",
            "test_questpc7_merge_audit_callbacks",
        ],
        cwd=ROOT / "tools/content-migration",
        check=True,
    )

    # Verify the fixed Boss corpse source cohort on the native gameplay test path.
    schedule_check(
        [
            sys.executable,
            "-m",
            "unittest",
            "-v",
            "test_full_spell_artifact.CorpseSourceCohortTests",
        ],
        cwd=ROOT / "tools/content-schema/native-gameplay",
        check=True,
    )

    # Check both committed Rotten custody and composition with earlier loot owners.
    schedule_check(
        [
            sys.executable,
            "-m",
            "unittest",
            "-v",
            "test_questpc2_rotten_loot_items",
        ],
        cwd=ROOT / "tools/content-schema/native-gameplay",
        check=True,
    )

    # Core Item admission is a separate accepted data overlay, retained by every regeneration.
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-schema/native-gameplay/summer_corpse_items.py"),
            "--check",
        ],
        check=True,
    )
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_quest_reward_item_semantics.py"),
        ],
        check=True,
    )
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_amber_item_semantics.py"),
        ],
        check=True,
    )
    # Exercise the closed Lion Item composition and refusals on the migration gate.
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_lion_trial_item_profiles.py"),
        ],
        check=True,
    )
    # Exercise the closed M04 diary promotion, replay and refusal contract.
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_engnpc_m04_item_profiles.py"),
        ],
        check=True,
    )
    # Preserve qualified earlier World Change owners and verify the source packet.
    schedule_check(
        [
            sys.executable,
            str(
                ROOT
                / "tools/content-schema/native-gameplay/test_world_change_item_profiles.py"
            ),
        ],
        check=True,
    )
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/quest_reward_item_semantics.py"),
            "--check",
        ],
        check=True,
    )

    # The RewardClaim family has no legacy source: its own authoring tool must reproduce it exactly.
    reward_claim_tool = ROOT / "tools" / "content-schema" / "reward-claim-authoring"
    for script in (
        "test_reward_claim_authoring.py",
        "test_reward_claim_variant_authoring.py",
    ):
        schedule_check([sys.executable, script], cwd=reward_claim_tool, check=True)
    # StarterKit likewise.
    starter_kit_tool = ROOT / "tools" / "content-schema" / "starter-kit-authoring"
    schedule_check(
        [sys.executable, "test_starter_kit_authoring.py"],
        cwd=starter_kit_tool,
        check=True,
    )

    schedule_check(
        [sys.executable, str(ROOT / "tools/content-migration/test_item_taxonomy.py")],
        check=True,
    )
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/test_item_official_navigation.py"),
        ],
        check=True,
    )

    # Native Forge profiles and the latest Forge SQL admission migration move together.
    schedule_check(
        [
            sys.executable,
            str(ROOT / "tools/content-migration/forge_sql_admission.py"),
            "--check",
        ],
        check=True,
    )

    if workflow_checks:
        # Flatten the workflow's independent outer scripts into this SAME pool.
        # Item taxonomy is already in the inventory above; execute it exactly once.
        for relative in (
            "tools/content-migration/test_source_relocations.py",
            "tools/content-migration/test_regenerate_content.py",
            "tools/merge-driver/test_oteryn_additive_driver.py",
            "tools/content-migration/test_npc_presence_stage.py",
            "tools/content-migration/test_item_navigation_source_supplement.py",
            "tools/content-migration/test_item_engine_navigation.py",
            "tools/content-migration/test_item_external_family_refinement.py",
            "tools/content-migration/test_item_bounded7_navigation.py",
        ):
            checks.append(
                Check(Path(relative).name, (sys.executable, str(ROOT / relative)))
            )
    return checks


def main():
    parser = argparse.ArgumentParser(
        description="Run every content migration equivalence check."
    )
    parser.add_argument("--jobs", type=int, choices=range(1, 5), default=2)
    parser.add_argument("--case", choices=INTERNAL_CHECKS, help=argparse.SUPPRESS)
    parser.add_argument("--list-checks", action="store_true")
    parser.add_argument(
        "--workflow-checks",
        action="store_true",
        help="include the independent outer migration workflow checks in this pool",
    )
    args = parser.parse_args()
    if not __debug__:
        parser.error("migration assertions require Python without -O")
    if args.case:
        INTERNAL_CHECKS[args.case]()
    elif args.list_checks:
        print(
            "\n".join(
                check.name
                for check in check_inventory(workflow_checks=args.workflow_checks)
            )
        )
    else:
        run_checks(
            check_inventory(workflow_checks=args.workflow_checks), jobs=args.jobs
        )


if __name__ == "__main__":
    main()
