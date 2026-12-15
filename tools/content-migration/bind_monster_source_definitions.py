"""Bind the canonical monster definition closure into the existing pinned native input.

The adopted overlay stays immutable. This derived successor carries display
names and official balance overrides from the canonical definitions; its SHA
is independently retained in the loader-decoded artifact.
World/channel authority is still checked separately at runtime.
"""
from __future__ import annotations
import hashlib
import json
from pathlib import Path

CREATURES = "content/creatures/definitions/spell-native-profiles.json"
MANIFEST = "content/spells.manifest.json"

def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()

def definition_digest(root: Path):
    reference = json.loads((root / "content/world/definitions/reference.json").read_bytes())
    declarations = json.loads((root / "content/world/definitions/declarations.json").read_bytes())
    provenance = json.loads((root / "content/world/provenance/sources.json").read_bytes())
    closure = {
        "schema": "OTERYN_NATIVE_MONSTER_DEFINITIONS/v1",
        "records": reference["records"],
        "authoring_profiles": declarations["authoring_profiles"],
        "declarations": declarations["records"],
        "sources": provenance["sources"],
        "source_identity_bindings": provenance["source_identity_bindings"],
    }
    return hashlib.sha256(canonical(closure)).hexdigest()

def explicit_reference_levels(value):
    """Materialize the nullable MRL default without changing any other source fact."""
    if isinstance(value, dict):
        if value.get("kind") == "Creature" and "profile" in value:
            value["profile"]["details"].setdefault("reference_level", None)
        for child in value.values():
            explicit_reference_levels(child)
    elif isinstance(value, list):
        for child in value:
            explicit_reference_levels(child)


def bind_attack_definitions(root: Path, creatures):
    """Attach source bodies to every admitted canonical Creature, preserving its policy.

    Summoned Creature references have their own admitted profiles and must not
    recursively copy another creature's entire behaviour into an attack closure.
    Legacy fixture identities absent from the canonical corpus retain their
    existing explicitly qualified execution data.
    """
    reference = json.loads((root / "content/world/definitions/reference.json").read_bytes())
    declarations = json.loads((root / "content/world/definitions/declarations.json").read_bytes())
    explicit_reference_levels(declarations)

    def identity(value):
        if not isinstance(value, dict) or not all(
                key in value for key in ("family", "key", "revision")):
            return None
        return tuple(value[key] for key in ("family", "key", "revision"))

    def index(rows, field):
        result = {}
        for row in rows:
            key = identity(row.get(field))
            if key is not None:
                if key in result:
                    raise ValueError("duplicate canonical monster attack identity")
                result[key] = row
        return result

    records = index(reference["records"], "identity")
    profiles = index(declarations["authoring_profiles"], "target")
    for creature in creatures["records"]:
        profile = creature.get("profile")
        key = identity(profile.get("target")) if isinstance(profile, dict) else None
        behavior = creature.get("behavior")
        if key not in records and key not in profiles:
            continue
        if key not in records or key not in profiles:
            raise ValueError("incomplete canonical monster Creature root")
        canonical_name = profiles[key]["data"]["profile"]["details"].get("display_name")
        details = profile["data"]["profile"]["details"]
        if canonical_name is not None and details["display_name"] != canonical_name:
            # Crystal's registered name is a spell parameter. Wiki corrections are display labels.
            creature.setdefault("registration_name", details["display_name"])
            details["display_name"] = canonical_name
        if not behavior:
            continue
        behavior_key = identity(behavior["target"])
        if behavior_key not in records or behavior_key not in profiles:
            raise ValueError("admitted monster Behavior is absent from canonical definitions")
        # Native policy overlays (balance and existing admission decisions) remain
        # unchanged. Only executable Ability/Effect/Formula bodies come from the
        # canonical closure; exact Creature and Behavior roots remain the admitted ones.
        admitted = {key: profile, behavior_key: behavior}
        selected = set(admitted)

        def visit(value):
            if isinstance(value, list):
                for child in value:
                    visit(child)
            elif isinstance(value, dict):
                target = identity(value) if set(value) == {"family", "key", "revision"} else None
                if target and target[0] in {"Ability", "Effect", "Formula"}:
                    if target in selected:
                        return
                    if target not in records or target not in profiles:
                        raise ValueError(f"missing canonical monster attack body: {target}")
                    selected.add(target)
                    if len(selected) > 128:
                        raise ValueError("native monster attack closure exceeds its 128-record bound")
                    visit(records[target])
                    visit(profiles[target])
                else:
                    for child in value.values():
                        visit(child)

        visit(profile)
        visit(behavior)
        creature["attack_definitions"] = {
            "records": [records[target] for target in sorted(selected)],
            "profiles": [admitted.get(target, profiles[target]) for target in sorted(selected)],
        }


def bind_nibblemaw_wave(root: Path, creatures):
    records = []
    for row in creatures["records"]:
        match row:
            case {"profile": {"target": {"key": "oteryn:creature.nibblemaw"}}}:
                records.append(row)
    if not records:
        return
    creature, = records
    packet = json.loads((root / "content/abilities/source-imports/nibblemaw-wave.json").read_bytes())
    case, = packet["cases"]
    if creature["profile"]["target"]["key"] != case["creature"]:
        raise ValueError("Nibblemaw Wave creature binding changed")
    behavior = creature["behavior"]
    entry = behavior["data"]["profile"]["attacks"][case["entry"]]
    if entry["ability"]["key"] != case["ability"]:
        raise ValueError("Nibblemaw Wave predecessor slot changed")
    behavior["data"]["profile"]["attacks"][case["entry"]] = case["schedule"]
    closure = creature["attack_definitions"]
    wave = packet["abilities"][case["ability"]]
    for section, identity, rows in (
        ("profiles", "target", [behavior, *wave["profiles"]]),
        ("records", "identity", wave["records"]),
    ):
        for authored in rows:
            index, = (i for i, row in enumerate(closure[section]) if row[identity] == authored[identity])
            closure[section][index] = authored


def bind_marapur_foam_stalker(creatures):
    rows = {
        row["profile"]["target"]["key"]: row
        for row in creatures["records"]
    }
    venerable = rows.get("oteryn:creature.venerable_foam_stalker")
    if venerable is None:
        return
    ordinary = rows["oteryn:creature.foam_stalker"]["profile"]
    profile = venerable["profile"]
    (attack_profile,) = (
        candidate for candidate in venerable["attack_definitions"]["profiles"]
        if candidate["target"] == profile["target"]
    )
    # Crystal 201189f8 items.xml:72786-72791 gives the ordinary Foam Stalker
    # body. Global supplies no distinct corpse for its Marapur variant.
    corpse = ordinary["data"]["profile"]["details"]["corpse_item"]
    if corpse["key"] != "oteryn:item.tibia.i39344":
        raise ValueError("MARAPUR_FOAM_STALKER_CORPSE")
    for entry in (profile, attack_profile):
        details = entry["data"]["profile"]["details"]
        if details.get("corpse_item") not in (None, corpse):
            raise ValueError("MARAPUR_FOAM_STALKER_CORPSE")
        details["corpse_item"] = corpse.copy()
    if profile != attack_profile:
        raise ValueError("MARAPUR_FOAM_STALKER_ATTACK_PROFILE")


def bind_definitions(root: Path, generated: dict[str, bytes]):
    result = dict(generated)
    creatures = json.loads(result[CREATURES])
    ledger = root / "content/creatures/official-balance.json"
    if ledger.is_file():
        declarations = json.loads((root / "content/world/definitions/declarations.json").read_bytes())
        canonical_profiles = {row["target"]["key"]: row["data"]["profile"]
                              for row in declarations["authoring_profiles"] if row["target"]["family"] == "Creature"}
        del declarations
        native_profiles = {row["profile"]["target"]["key"]: row["profile"]["data"]["profile"]
                           for row in creatures["records"]}
        for override in json.loads(ledger.read_bytes())["overrides"]:
            key = "oteryn:creature." + override["creature"]
            source, target = canonical_profiles[key], native_profiles[key]
            if override["field"] == "experience":
                target["experience"] = source["experience"]
            else:
                element = override["field"].removesuffix("_sensitivity")
                resistance = next(row for row in source["resistances"] if row["damage_type"] == element)
                native = next(row for row in target["resistances"] if row["damage_type"] == element)
                native["percent"] = resistance["percent"]
        for override in json.loads(ledger.read_bytes()).get("reference_overrides", []):
            key = "oteryn:creature." + override["creature"]
            native_profiles[key][override["field"]] = canonical_profiles[key][override["field"]]
    explicit_reference_levels(creatures)
    bind_attack_definitions(root, creatures)
    bind_marapur_foam_stalker(creatures)
    bind_nibblemaw_wave(root, creatures)
    creatures["source_definitions_sha256"] = definition_digest(root)
    result[CREATURES] = canonical(creatures) + b"\n"
    manifest = json.loads(result[MANIFEST])
    manifest["creature_profiles"]["sha256"] = hashlib.sha256(result[CREATURES]).hexdigest()
    result[MANIFEST] = canonical(manifest) + b"\n"
    return result
