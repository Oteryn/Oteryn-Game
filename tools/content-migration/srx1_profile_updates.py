"""Generate the pinned SRX-1 Item updates and encode the qualified base."""

import copy
import hashlib
import json

from native_profile_composition import (
    MAX_ITEM_PROFILE_BYTES as MAX_ITEM_PROFILES,
)
from native_profile_composition import (
    read_starting_loadout_profiles,
    require_item_record_bound,
)

PATH = "content/items/definitions/srx1-item-updates.json"
# Keep the historical encoding choice for existing provider pins.
LEGACY_ITEM_PROFILE_ENCODING_LIMIT = 16 * 1024 * 1024


# Crystal 201189f8 items.xml:7326-7338,7365-7379,7490-7503. The canonical
# definitions already carry the durations and equip/deequip targets.
CONDITION_RINGS = {
    3086: (3049, [("INVISIBILITY", "BOOLEAN", True)]),
    3089: (
        3052,
        [
            ("HEALTH_GAIN", "SIGNED_POINTS", 2),
            ("HEALTH_TICKS", "MILLISECONDS", 6000),
            ("MANA_GAIN", "SIGNED_POINTS", 8),
            ("MANA_TICKS", "MILLISECONDS", 6000),
        ],
    ),
    3100: (
        3098,
        [
            ("HEALTH_GAIN", "SIGNED_POINTS", 6),
            ("HEALTH_TICKS", "MILLISECONDS", 6000),
            ("MANA_GAIN", "SIGNED_POINTS", 24),
            ("MANA_TICKS", "MILLISECONDS", 6000),
        ],
    ),
}


def condition_ring_updates(root, base, *, draft=False):
    def key(item):
        return f"oteryn:item.tibia.i{item}"

    def known(value):
        return {"state": "KNOWN", "value": value}

    active_keys = {key(item) for item in CONDITION_RINGS}
    definitions = {}
    for path in (root / "content/items/definitions").glob("items-*.json"):
        for row in json.loads(path.read_bytes())["records"]:
            definition = row["definition"]
            if definition["identity"]["key"] in active_keys:
                definitions[definition["identity"]["key"]] = definition
    bindings = json.loads(
        (root / "imports/crystalserver/bindings/items.json").read_bytes()
    )
    exact = {
        row["target"]["key"]: row
        for row in bindings["bindings"]
        if row["disposition"] == "EXACT" and row["target"]["key"] in active_keys
    }
    profiles = {
        row["production_definition"]["production_key"]: row for row in base["records"]
    }
    updates = []
    for active, (inactive, modifiers) in CONDITION_RINGS.items():
        carried = profiles[key(inactive)]
        definition = definitions[key(active)]
        if not draft and not definition["materializable"]:
            raise ValueError(f"CONDITION_RING_ITEM_NOT_ADMITTED:{active}")
        identity = definition["identity"]
        if exact[key(active)]["target"] != identity:
            raise ValueError(f"CONDITION_RING_BINDING:{active}")
        # Reuse the qualified base slot, eligibility and physical admission.
        # Preserve any existing worn-form attributes and provenance.
        source = profiles.get(key(active), carried)
        row = copy.deepcopy(source)
        semantics = copy.deepcopy(definition["semantics"])
        for field in ("equipment", "physical", "container", "stack", "charges"):
            semantics[field] = copy.deepcopy(carried["semantics"][field])
        semantics["temporal"]["value"]["decay_target"] = {"state": "NOT_APPLICABLE"}
        semantics["skill_modifiers"] = known(
            {
                "modifiers": known(
                    [
                        {
                            "kind": kind,
                            "parameter": known({"kind": parameter, "value": value}),
                            "evaluation_phase": {"state": "UNKNOWN"},
                            "priority": {"state": "UNKNOWN"},
                            "target_domain": {"state": "UNKNOWN"},
                        }
                        for kind, parameter, value in modifiers
                    ]
                )
            }
        )
        row["authoring"]["item"] = identity
        row["semantics"] = semantics
        row["production_definition"] = {
            "family": identity["family"],
            "production_key": identity["key"],
            "revision_ref": identity["revision"],
        }
        row["production_binding"] = exact[key(active)]
        updates.append(compact_item_record(row))
    return updates


def with_condition_ring_updates(
    root, base, updates, order, house_overlay, *, draft=False
):
    from house_decoration_actions import apply_top_order

    ring_updates = condition_ring_updates(root, base, draft=draft)
    keys = {row["production_definition"]["production_key"] for row in ring_updates}
    combined = [
        row
        for row in updates
        if row["production_definition"]["production_key"] not in keys
    ]
    combined.extend(ring_updates)
    # Timed items and worn rings can still add or replace rows after House admission.
    apply_top_order(combined, house_overlay)
    return sorted(combined, key=order)


def compact_item_record(row):
    """Omit only facts that the native decoder defaults to the same value."""
    attributes = row["attributes"]
    for field in ("field_condition", "field_replaceable", "rune_consumption"):
        if attributes.get(field) is None:
            attributes.pop(field, None)
    if row.get("production_binding_qualification") is None:
        row.pop("production_binding_qualification", None)
    # First-party constructor receipts bind the explicit raw semantics.
    if row["production_binding"]["source_key"] != "oteryn:source.oteryn_authored":
        row["semantics"] = {
            field: fact
            for field, fact in row["semantics"].items()
            if fact != {"state": "UNKNOWN"}
        }
    return row


def same_projected_record(existing, capture):
    """Whether an admitted row is the capture after provider compaction."""
    rows = [copy.deepcopy(existing), copy.deepcopy(capture)]
    for row in rows:
        compact_item_record(row)
        row["attributes"].pop("always_on_top", None)
        row["attributes"].pop("always_on_top_order", None)
    return rows[0] == rows[1]


def encode_updates(document):
    return (
        json.dumps(document, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
        + "\n"
    ).encode()


def compact_item_provider(document, canonical, exact_keys):
    for row in document["records"]:
        if row["production_definition"]["production_key"] not in exact_keys:
            compact_item_record(row)
    return canonical(document)


OMIT_IF_UNKNOWN = ("field_condition", "rune_consumption", "field_replaceable")


def omit_unknown_attributes(row):
    attributes = row["attributes"]
    for name in OMIT_IF_UNKNOWN:
        if attributes.get(name) is None:
            attributes.pop(name, None)


def exact_source_keys(packet):
    from floor_assembly_profiles import IDS as floor_assembly_ids
    from lion_trial_item_profiles import SOURCE_RECORDS as lion_trial_ids

    return {
        row["production_definition"]["production_key"]
        for group in ("records", "custody_promotions")
        for row in packet[group]
    } | {
        f"oteryn:item.tibia.i{item_id}"
        for item_id in floor_assembly_ids | lion_trial_ids.keys()
    }


def coalesce_dispenser_top_order(document, source_records, house_overlay):
    """Coalesce only exact dispenser owner facts plus verified source top flags.

    Crystal items.cpp:203-208 enriches the generic House admission first. The
    strict dispenser compiler must still compare every other source fact.
    """
    import house_decoration_actions

    expected = copy.deepcopy(source_records)
    house_decoration_actions.apply_top_order(expected, house_overlay)
    enriched = {row["production_definition"]["production_key"]: row for row in expected}
    original = {
        row["production_definition"]["production_key"]: row for row in source_records
    }
    for index, row in enumerate(document["records"]):
        key = row["production_definition"]["production_key"]
        if key not in enriched:
            continue
        candidate, projected = copy.deepcopy((row, enriched[key]))
        compact_item_record(candidate)
        compact_item_record(projected)
        if candidate == projected:
            document["records"][index] = copy.deepcopy(original[key])


def generate(
    root, generated, profile_path, manifest_path, order, canonical, *, draft=False
):
    import client_item_admissions
    import crystal_item_decay
    import dispenser_item_profiles
    import equipment_eligibility
    import foolish_item_profiles
    import house_decoration_actions
    import native_item_consumer_facts
    import qengine_reward_item_profiles
    import srx1_potion_variants
    import starting_loadout_profiles
    import timed_item_profiles
    import writing_item_admission

    base = generated[profile_path]
    overlay = {profile_path: base, manifest_path: generated[manifest_path]}
    house_overlay = json.loads((root / house_decoration_actions.PROFILES).read_bytes())
    document = json.loads(overlay[profile_path])
    dispenser_source = json.loads((root / dispenser_item_profiles.PATH).read_bytes())
    coalesce_dispenser_top_order(document, dispenser_source["records"], house_overlay)
    overlay[profile_path] = canonical(document)
    for module in (
        dispenser_item_profiles,
        srx1_potion_variants,
        writing_item_admission,
    ):
        module.admit(root, overlay, profile_path, manifest_path, order, canonical)
    # W18 source top-order facts enrich the final specialized rows only. Reapplying
    # generic furniture transforms here would overwrite the writing owner's policy.
    enriched = json.loads(overlay[profile_path])
    house_decoration_actions.apply_top_order(
        enriched["records"],
        json.loads((root / house_decoration_actions.PROFILES).read_bytes()),
    )
    original_document = json.loads(base)
    # The common source attributes belong in the base for late Item admissions too.
    house_decoration_actions.apply_top_order(
        original_document["records"], house_overlay
    )
    client_profiles = client_item_admissions.profiles(root)
    for provider in (original_document, enriched):
        client_item_admissions.admit(provider, client_profiles, order)
        foolish_item_profiles.admit(root, provider, order)
    # Qualify both provider versions after the source owners' exact comparisons
    # so updated records cannot restore unknown eligibility.
    objects = client_item_admissions.client_objects(root)
    capture = client_item_admissions.load_capture(root)
    for provider in (original_document, enriched):
        client_item_admissions.apply_audit(
            root,
            {
                r["production_definition"]["production_key"]: r["semantics"]
                for r in provider["records"]
            },
            objects,
            capture,
        )
    # The decay projection admits its own Items after this point.
    present = {
        row["production_definition"]["production_key"]
        for row in original_document["records"]
    }
    facts = equipment_eligibility.load_facts(root)
    eligibility = [fact for fact in facts if fact["key"] in present]
    late = [fact for fact in facts if fact["key"] not in present]
    equipment_eligibility.complete(original_document, eligibility)
    equipment_eligibility.complete(enriched, eligibility)
    for provider in (original_document, enriched):
        native_item_consumer_facts.complete(root, provider["records"])
    exact_keys = exact_source_keys(
        json.loads(generated[qengine_reward_item_profiles.PROOF])
    )
    # Omit redundant nulls after the exact source comparisons. Rust reads either
    # representation as Unknown.
    # The QENGINE, Lion Trial and floor assembly proofs compare complete source rows.
    for profile_document in (original_document, enriched):
        for row in profile_document["records"]:
            if row["production_definition"]["production_key"] not in exact_keys:
                omit_unknown_attributes(row)
    original = {
        row["production_definition"]["production_key"]: row
        for row in original_document["records"]
    }
    projected = timed_item_profiles.equip_expiry_updates(root, enriched["records"])
    enriched_by_key = {
        row["production_definition"]["production_key"]: row
        for row in enriched["records"]
    }
    enriched_by_key.update(projected)
    updates = [row for key, row in enriched_by_key.items() if original.get(key) != row]
    add_sacred_antler_profile(root, updates, order, house_overlay)
    add_radiant_loot_profiles(root, updates, order)
    if not updates or len(updates) > 128:
        raise ValueError("SRX1_ITEM_UPDATE_BOUNDS")
    updates = with_condition_ring_updates(
        root, original_document, updates, order, house_overlay, draft=draft
    )
    # Project xdecay after the specialized owners so their existing records
    # keep their non-temporal facts, including those in the SRX-1 supplement.
    crystal_item_decay.apply_to_providers(root, original_document, updates, order)
    late_keys = {fact["key"] for fact in late}
    client_item_admissions.apply_audit(
        root,
        {
            row["production_definition"]["production_key"]: row["semantics"]
            for row in original_document["records"]
            if row["production_definition"]["production_key"] in late_keys
        },
        objects,
        capture,
    )
    equipment_eligibility.complete(original_document, late)
    # Ground-only decoration records can omit unknown field conditions.
    # Keep the separate source records used by exact policy witnesses intact.
    decoration_keys = {
        row["production_definition"]["production_key"]
        for row in house_overlay["records"]
    }
    for row in original_document["records"]:
        if (
            row["production_definition"]["production_key"] in decoration_keys
            and row["admission"]["legal_destinations"] == ["Ground"]
            and row["attributes"].get("field_condition") is None
        ):
            row["attributes"].pop("field_condition", None)
    base = canonical(original_document)
    if len(base) > LEGACY_ITEM_PROFILE_ENCODING_LIMIT:
        # Preserve the exact profiles while omitting absent optional fields on
        # the same Ground decoration cohort.
        for row in original_document["records"]:
            if row["production_definition"][
                "production_key"
            ] in decoration_keys and row["admission"]["legal_destinations"] == [
                "Ground"
            ]:
                for field in ("field_replaceable", "rune_consumption"):
                    if row["attributes"].get(field) is None:
                        row["attributes"].pop(field, None)
                if row.get("production_binding_qualification") is None:
                    row.pop("production_binding_qualification", None)
        base = canonical(original_document)
    if len(base) > LEGACY_ITEM_PROFILE_ENCODING_LIMIT:
        base = compact_item_provider(original_document, canonical, exact_keys)
    if len(base) > MAX_ITEM_PROFILES:
        raise ValueError("SRX1_ITEM_PROVIDER_SIZE")
    if not updates or len(updates) > 128:
        raise ValueError("SRX1_ITEM_UPDATE_BOUNDS")
    document = {
        "schema": "OTERYN_NATIVE_ITEM_UPDATES/v1",
        "base_sha256": hashlib.sha256(base).hexdigest(),
        "records": updates,
    }

    data = encode_updates(document)
    if len(data) > 200_000:
        # The provider and its supplements use the same native Item decoder.
        # Omit decode-equivalent defaults and keep only rows that still change
        # the base provider after that normalization.
        records = []
        for row in document["records"]:
            key = row["production_definition"]["production_key"]
            predecessor = copy.deepcopy(original.get(key))
            if key not in exact_keys:
                compact_item_record(row)
                if predecessor is not None:
                    compact_item_record(predecessor)
            if predecessor != row:
                records.append(row)
        document["records"] = records
        data = encode_updates(document)
    if len(data) > 200_000:
        raise ValueError("SRX1_ITEM_UPDATE_SIZE")
    manifest = json.loads(generated[manifest_path])
    supplement = read_starting_loadout_profiles(
        root, manifest, generated.get(starting_loadout_profiles.FRAGMENT)
    )
    require_item_record_bound(original_document, document, supplement)
    generated[profile_path] = base
    manifest["item_profiles"]["sha256"] = hashlib.sha256(base).hexdigest()
    manifest["item_profile_updates"] = {
        "path": "items/definitions/srx1-item-updates.json",
        "sha256": hashlib.sha256(data).hexdigest(),
    }
    generated[PATH] = data
    generated[manifest_path] = canonical(manifest)


def add_radiant_loot_profiles(root, updates, order):
    from radiant_loot_custody_profiles import records

    existing = {row["production_definition"]["production_key"]: row for row in updates}
    for record in records(root):
        key = record["production_definition"]["production_key"]
        if key in existing:
            if existing[key] != record:
                raise ValueError(f"conflicting Radiant loot update: {key}")
        else:
            updates.append(record)
    updates.sort(key=order)


def add_sacred_antler_profile(root, records, order, house_overlay):
    from house_decoration_actions import apply_top_order
    from qengine_reward_item_profiles import capture

    # Crystal 201189f8 data/items/items.xml:43832–43836 and the pinned client facts.
    (profile,) = capture(root, {22009})["records"]
    if profile["admission"]["stack_class"] != "NonStackable":
        raise ValueError("Sacred Antler Talisman must be nonstackable")
    omit_unknown_attributes(profile)
    apply_top_order([profile], house_overlay)
    key = profile["production_definition"]["production_key"]
    existing = [
        row for row in records if row["production_definition"]["production_key"] == key
    ]
    if existing:
        if existing != [profile]:
            raise ValueError("conflicting Sacred Antler Talisman update")
    else:
        records.append(profile)
        records.sort(key=order)


if __name__ == "__main__":
    import argparse
    import sys
    from pathlib import Path

    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from house_decoration_actions import PROFILES as HOUSE_PROFILES
    from import_spell_families import canonical_bytes
    from register_spell_families import NATIVE_MANIFEST, provider_order

    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write-rings", action="store_true")
    mode.add_argument("--check-rings", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    update_path = root / PATH
    manifest_path = root / NATIVE_MANIFEST
    current = update_path.read_bytes()
    updates = json.loads(current)
    manifest = json.loads(manifest_path.read_bytes())
    house_overlay = json.loads((root / HOUSE_PROFILES).read_bytes())
    if updates["base_sha256"] != manifest["item_profiles"]["sha256"]:
        raise ValueError("Item updates do not bind the current provider")
    base_bytes = (root / "content" / manifest["item_profiles"]["path"]).read_bytes()
    if hashlib.sha256(base_bytes).hexdigest() != updates["base_sha256"]:
        raise ValueError("SRX1_ITEM_UPDATE_BASE")
    base = json.loads(base_bytes)
    if args.write_rings or args.check_rings:
        if (
            hashlib.sha256(current).hexdigest()
            != manifest["item_profile_updates"]["sha256"]
        ):
            raise ValueError("SRX1_ITEM_UPDATE_PIN")
        updates["records"] = with_condition_ring_updates(
            root, base, updates["records"], provider_order, house_overlay
        )
    else:
        add_sacred_antler_profile(
            root, updates["records"], provider_order, house_overlay
        )
        add_radiant_loot_profiles(root, updates["records"], provider_order)
    data = canonical_bytes(updates)
    if len(data) > 200_000 or len(updates["records"]) > 128:
        raise ValueError("SRX1_ITEM_UPDATE_BOUNDS")
    require_item_record_bound(
        base, updates, read_starting_loadout_profiles(root, manifest)
    )
    manifest["item_profile_updates"]["sha256"] = hashlib.sha256(data).hexdigest()
    for path, expected in (
        (update_path, data),
        (manifest_path, canonical_bytes(manifest)),
    ):
        if args.check or args.check_rings:
            if path.read_bytes() != expected:
                raise SystemExit(f"stale SRX1 Item updates: {path}")
        else:
            path.write_bytes(expected)
