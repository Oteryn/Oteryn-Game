"""SPELL-AUGMENT-1: attach pinned XML augment facts to already admitted Items."""
import hashlib
import importlib.util
import json
from decimal import Decimal

from native_profile_composition import encode_native_profile


# Selected source candidates in the Legs audit (Oteryn #3162).
LEGS_INSPECTION_ITEMS = {43876, 43881, 50146, 50269}


def inspection_augments(item_id, augments, spell_names):
    bindings = []
    for augment in augments:
        spell = augment["spell"]
        name = spell_names[spell]
        kind = augment["kind"]
        value = augment["value"]
        if kind == "cooldown":
            amount = f"-{format((Decimal(value) / 1000).normalize(), 'f')}s"
        else:
            amount = f"+{format((Decimal(value) / 100).normalize(), 'f')}%"
        spell_key = spell.replace(" ", "_").replace("'", "")
        target_key = f"oteryn:spell.{spell_key}"
        bindings.append({
            "key": f"oteryn:augment.item.i{item_id}.{spell_key}.{kind}",
            "inspection": f"{name} -> {amount} {kind.replace('_', ' ')}",
            "target": {"kind": "Generic", "target_key": target_key},
        })
    return sorted(bindings, key=lambda binding: binding["key"])


def apply_native(root, generated, path, manifest_path, canonical_bytes):
    spec = importlib.util.spec_from_file_location(
        "item_spell_augments", root / "tools/content-schema/native-gameplay/item_spell_augments.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    facts = module.pinned_item_spell_augments(qualify_spell_names=True)
    catalog = json.loads((root / (
        "tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
    )).read_bytes())
    spell_names = {
        spell["name"].lower(): spell["name"]
        for row in catalog["bundles"]
        if (spell := row["bundle"]["spell"])["carrier"] == "instant"
    }
    document = json.loads(generated[path])
    pending_inspection = LEGS_INSPECTION_ITEMS.copy()
    for record in document["records"]:
        item_id = int(record["production_binding"]["external_id"])
        if item_id in facts:
            record["attributes"]["spell_augments"] = facts[item_id]
        if item_id in LEGS_INSPECTION_ITEMS:
            authoring = record["authoring"]
            if (
                item_id not in pending_inspection
                or record["production_definition"]["production_key"] != f"oteryn:item.tibia.i{item_id}"
                or not facts.get(item_id)
                or authoring.get("augments")
            ):
                raise ValueError(f"Legs augment inspection source drift: {item_id}")
            authoring["augments"] = inspection_augments(item_id, facts[item_id], spell_names)
            pending_inspection.remove(item_id)
    if pending_inspection:
        raise ValueError(f"missing Legs augment inspection items: {sorted(pending_inspection)}")
    data = encode_native_profile(document)
    generated[path] = data
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(data).hexdigest()
    generated[manifest_path] = canonical_bytes(manifest)
