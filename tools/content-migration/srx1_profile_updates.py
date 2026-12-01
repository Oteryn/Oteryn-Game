"""Generate the pinned SRX-1 Item updates and encode the qualified base."""

import copy
import hashlib
import json

PATH = "content/items/definitions/srx1-item-updates.json"
MAX_ITEM_PROFILES = 20 * 1024 * 1024  # native_gameplay::MAX_ITEM_PROFILES
# Keep the historical encoding choice for existing provider pins.
LEGACY_ITEM_PROFILE_ENCODING_LIMIT = 16 * 1024 * 1024
MAX_ITEM_UPDATES = 140  # native_gameplay::item_profile_updates::MAX_ITEM_UPDATES
SRX1_COMPACTION_BYTES = 225_000
MAX_ITEM_UPDATE_BYTES = 242_000  # native_gameplay::item_profile_updates::MAX_ITEM_UPDATE_BYTES


def compact_item_record(row):
    """Omit only facts that the native decoder defaults to the same value."""
    attributes = row["attributes"]
    if attributes.get("spell_augments") == []:
        attributes.pop("spell_augments")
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


def compact_item_provider(document, canonical, exact_keys):
    for row in document["records"]:
        if row["production_definition"]["production_key"] not in exact_keys:
            compact_item_record(row)
    return canonical(document)


OMIT_IF_UNKNOWN = ('field_condition', 'rune_consumption', 'field_replaceable')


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


# Crystal 201189f8 items.xml gives identical attributes for these rows in the
# retained Canary XML. The admitted Crystal identity bindings supply the keys.
Q115_REWARD_ITEMS = frozenset({
    8225, 8453, 8717, 8718, 8719, 8746, 9042, 9626, 9627, 12669, 12671,
    12672, 12674, 12675, 12724, 12740, 12784, 12788, 12789, 28483,
})


def quest_reward_records(root):
    from qengine_reward_item_profiles import CLIENT, CLIENT_SHA, XML, XML_SHA, source

    raw = (root / XML).read_bytes()
    client = (root / CLIENT).read_bytes()
    if hashlib.sha256(raw).hexdigest() != XML_SHA or hashlib.sha256(client).hexdigest() != CLIENT_SHA:
        raise ValueError("Q115_REWARD_ITEM_SOURCE_PIN")
    xml = source.xml_index(raw)
    objects = source.engine_items.load_appearance_objects(client)
    bindings = source.binding_index((root / "imports/crystalserver/bindings/items.json").read_bytes())
    physical = {r["server_item_id"]: r for r in source.policies(client, raw, Q115_REWARD_ITEMS)}
    profiles = [
        source.profile(item, xml[item], objects[item], physical[item], bindings, None)
        for item in sorted(Q115_REWARD_ITEMS)
    ]
    document = source.bind_profiles(
        {"schema": "OTERYN_NATIVE_ITEM_PROFILES/v1", "records": profiles},
        bindings, Q115_REWARD_ITEMS,
    )
    for row in document["records"]:
        if row["admission"]["legal_destinations"] != ["CharacterInventory", "Ground"]:
            raise ValueError("Q115_REWARD_ITEM_CUSTODY")
        compact_item_record(row)
    return document["records"]


def generate(root, generated, profile_path, manifest_path, order, canonical):
    import dispenser_item_profiles
    import equipment_eligibility
    import foolish_item_profiles
    import house_decoration_actions
    import qengine_reward_item_profiles
    import srx1_potion_variants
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
    for provider in (original_document, enriched):
        foolish_item_profiles.admit(root, provider, order)
    # The common source attributes belong in the base for late Item admissions too.
    house_decoration_actions.apply_top_order(original_document["records"], house_overlay)
    # Qualify both provider versions after the source owners' exact comparisons
    # so updated records cannot restore unknown eligibility.
    eligibility = equipment_eligibility.load_facts(root)
    equipment_eligibility.complete(original_document, eligibility)
    equipment_eligibility.complete(enriched, eligibility)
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
    updates = [
        row
        for row in enriched["records"]
        if original.get(row["production_definition"]["production_key"]) != row
    ]
    if not updates or len(updates) > MAX_ITEM_UPDATES:
        raise ValueError("SRX1_ITEM_UPDATE_BOUNDS")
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
            if (
                row["production_definition"]["production_key"] in decoration_keys
                and row["admission"]["legal_destinations"] == ["Ground"]
            ):
                for field in ("field_replaceable", "rune_consumption"):
                    if row["attributes"].get(field) is None:
                        row["attributes"].pop(field, None)
                if row.get("production_binding_qualification") is None:
                    row.pop("production_binding_qualification", None)
        base = canonical(original_document)
    if len(base) > LEGACY_ITEM_PROFILE_ENCODING_LIMIT:
        base = compact_item_provider(original_document, canonical, exact_keys)
    if len(base) > MAX_ITEM_PROFILES:
        raise ValueError(f"SRX1_ITEM_PROVIDER_SIZE:{len(base)}>{MAX_ITEM_PROFILES}")
    generated[profile_path] = base
    document = {
        "schema": "OTERYN_NATIVE_ITEM_UPDATES/v1",
        "base_sha256": hashlib.sha256(base).hexdigest(),
        "records": sorted(updates, key=order),
    }

    def encode_updates():
        return (
            json.dumps(document, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
            + "\n"
        ).encode()

    data = encode_updates()
    if len(data) > SRX1_COMPACTION_BYTES:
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
        data = encode_updates()
    if len(data) > SRX1_COMPACTION_BYTES:
        raise ValueError("SRX1_ITEM_UPDATE_SIZE")
    existing = {
        row["production_definition"]["production_key"]
        for row in original_document["records"] + document["records"]
    }
    for row in quest_reward_records(root):
        if row["production_definition"]["production_key"] not in existing:
            document["records"].append(row)
    document["records"].sort(key=order)
    data = encode_updates()
    if len(document["records"]) > MAX_ITEM_UPDATES or len(data) > MAX_ITEM_UPDATE_BYTES:
        raise ValueError("SRX1_QUEST_REWARD_UPDATE_BOUNDS")
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(base).hexdigest()
    manifest["item_profile_updates"] = {
        "path": "items/definitions/srx1-item-updates.json",
        "sha256": hashlib.sha256(data).hexdigest(),
    }
    generated[PATH] = data
    generated[manifest_path] = canonical(manifest)
