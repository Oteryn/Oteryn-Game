"""PARITY-IMBUE-FORGE-WIRE-1: imbuement slots of native item policies from pinned Canary items.xml.

Canary is the value source and Crystal the cross-check: a native record whose source id
declares `imbuementslot` gets its slot count and allowed families; any disagreement with
the committed Crystal facts stops generation. Every other record keeps its imbuement state.

    python3 tools/content-migration/imbuement_item_profiles.py --stage-crystal <crystal items.xml>
rewrites the Crystal facts; register_spell_families.py [--check] applies the overlay.

    python3 -I tools/content-migration/imbuement_item_profiles.py --stage-application-audit <201189f8 items.xml> [--check]
captures the qualified 15.30 imbuement application policies.
    python3 -I tools/content-migration/imbuement_item_profiles.py --publish-application-audit [--check]
projects those policies onto the published native Item provider and its registration pins.
    python3 -I tools/content-migration/imbuement_item_profiles.py --check-scroll-items <201189f8 items.xml>
checks the existing Basic scroll and utility admissions against pinned item identities.
"""

import argparse
import hashlib
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from native_profile_composition import (
    MAX_ITEM_PROFILE_BYTES,
    encode_native_profile,
    read_starting_loadout_profiles,
    require_item_record_bound,
)

CANARY = "imports/canary/items-xml/items.xml"
CANARY_SHA256 = "1cf2992cdd7cc5b97bcf930b8c89676ec1627170008e995fd2576110e26022f2"
CRYSTAL_FACTS = "imports/crystalserver/facts/items-imbuement-slots.json"
CRYSTAL_REVISION = "ff7ede593c69d4c658b382c97443e8155926924a"
CRYSTAL_SHA256 = "c847293e980b40ec146e2b7f68a62366513a1c0566d16b7c3a011136087021eb"
# Historical ff7ede5 cross-check: the original three native items and the
# admitted Vibrancy boots. The equipment audit has its own source and cohort.
CRYSTAL_SLOT_COHORT = {
    2854,
    3264,
    3349,
    813,
    818,
    819,
    820,
    3079,
    3551,
    3552,
    3554,
    3556,
    4033,
    5461,
    7457,
    9017,
    10323,
    10386,
    13997,
    16112,
    19374,
    21169,
    21981,
    22086,
    34097,
    34098,
    43884,
    43887,
    44648,
    44649,
    50240,
    50291,
}
AUDIT_FACTS = "imports/crystalserver/facts/items-imbuement-parity-201189f8.json"
AUDIT_SOURCE = {
    "path": "data/items/items.xml",
    "repository": "zimbadev/crystalserver",
    "revision": "201189f871d23597b82caf88fd611454a2ddefb8",
    "sha256": "8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509",
}
# items.xml `imbuementslot` child keys (Canary src/items/functions/item/item_parse.cpp) to
# the content family names.
FAMILIES = {
    "critical hit": "CRITICAL_HIT",
    "elemental damage": "ELEMENTAL_DAMAGE",
    "elemental protection death": "PROTECTION_DEATH",
    "elemental protection earth": "PROTECTION_EARTH",
    "elemental protection energy": "PROTECTION_ENERGY",
    "elemental protection fire": "PROTECTION_FIRE",
    "elemental protection holy": "PROTECTION_HOLY",
    "elemental protection ice": "PROTECTION_ICE",
    "increase capacity": "INCREASE_CAPACITY",
    "increase speed": "INCREASE_SPEED",
    "life leech": "LIFE_LEECH",
    "mana leech": "MANA_LEECH",
    "paralysis deflection": "PARALYSIS_REMOVAL",
    "paralysis removal": "PARALYSIS_REMOVAL",  # Crystal's name for the same boots category.
    "skillboost axe": "SKILL_AXE",
    "skillboost club": "SKILL_CLUB",
    "skillboost distance": "SKILL_DISTANCE",
    "skillboost fist": "SKILL_FIST",
    "skillboost magic level": "SKILL_MAGIC_LEVEL",
    "skillboost shielding": "SKILL_SHIELDING",
    "skillboost sword": "SKILL_SWORD",
}
# ReferenceImbuementFamily wire order.
ORDER = [
    "CRITICAL_HIT",
    "ELEMENTAL_DAMAGE",
    "PROTECTION_DEATH",
    "PROTECTION_EARTH",
    "PROTECTION_ENERGY",
    "PROTECTION_FIRE",
    "PROTECTION_HOLY",
    "PROTECTION_ICE",
    "INCREASE_CAPACITY",
    "INCREASE_SPEED",
    "LIFE_LEECH",
    "MANA_LEECH",
    "PARALYSIS_REMOVAL",
    "SKILL_AXE",
    "SKILL_CLUB",
    "SKILL_DISTANCE",
    "SKILL_FIST",
    "SKILL_MAGIC_LEVEL",
    "SKILL_SHIELDING",
    "SKILL_SWORD",
]
TIERS = {"2": "Two", "3": "Three", "10": "Ten"}

APPLICATION_FACTS = "imports/crystalserver/facts/items-imbuement-application-201189f8.json"
APPLICATION_SCHEMA = "OTERYN_ITEM_IMBUEMENT_APPLICATION_AUDIT/v1"
APPLICATION_COMMUNITY = "tools/content-schema/imbuement-authoring/samples/imbuement-eligibility.json"
APPLICATION_CANARY_SOURCE = {
    "path": CANARY,
    "sha256": CANARY_SHA256,
    "revision": "47dfd51f45280a59a1d3e50ba7edd573d7234446",
}
APPLICATION_IDS = {
    2865, 2866, 2868, 2869, 2870, 2871, 2872, 3553, 5949, 8860, 9602, 9604,
    9605, 10202, 10324, 10327, 14248, 14249, 14674, 16099, 16100, 19159,
    21292, 22084, 24393, 24395, 27651, 28571, 28724, 28725, 29419, 29421,
    29422, 30395, 30396, 31580, 31614, 31625, 32616, 32620, 34155, 34253,
    34254, 36657, 36658, 36659, 36660, 37536, 37610, 39155, 39156,
}
APPLICATION_COMMUNITY_TYPES = {
    "CRITICAL_HIT": ("strike",),
    "ELEMENTAL_DAMAGE": ("electrify", "frost", "reap", "scorch", "venom"),
    "INCREASE_CAPACITY": ("featherweight",),
    "INCREASE_SPEED": ("swiftness",),
    "LIFE_LEECH": ("vampirism",),
    "MANA_LEECH": ("void",),
    "PARALYSIS_REMOVAL": ("vibrancy",),
    "SKILL_AXE": ("chop",),
    "SKILL_CLUB": ("bash",),
    "SKILL_SWORD": ("slash",),
}
# The retained item-level eligibility evidence disputes these donor allowances.
# See imbuement-application-evidence.md for the source decisions and two held items.
APPLICATION_WITHHELD = {34155: {"ELEMENTAL_DAMAGE"}, 37610: {"INCREASE_SPEED"}}


def slots(xml_bytes, ids):
    """`{id: {'slot_count': n, 'families': {family: tier}}}` for the wanted ids that declare slots."""
    found = {}
    for item in ET.fromstring(xml_bytes).iter("item"):
        if "id" in item.attrib:
            item_ids = [int(item.attrib["id"])]
        elif "fromid" in item.attrib:
            item_ids = list(
                range(int(item.attrib["fromid"]), int(item.attrib["toid"]) + 1)
            )
        else:
            continue
        wanted = [i for i in item_ids if i in ids]
        for attribute in item.findall("attribute"):
            if attribute.get("key", "").lower() != "imbuementslot" or not wanted:
                continue
            families = {}
            for child in attribute.findall("attribute"):
                family = FAMILIES[child.get("key").lower()]
                if family in families or child.get("value") not in TIERS:
                    raise ValueError(f"IMBUEMENT_ITEM_SLOT {wanted}")
                families[family] = child.get("value")
            for i in wanted:
                if i in found:
                    raise ValueError(f"IMBUEMENT_ITEM_DUPLICATE {i}")
                found[i] = {
                    "slot_count": int(attribute.get("value")),
                    "families": families,
                }
    return found


def capture_application_audit(root, crystal_xml):
    canary_xml = (root / CANARY).read_bytes()
    if (
        hashlib.sha256(crystal_xml).hexdigest() != AUDIT_SOURCE["sha256"]
        or hashlib.sha256(canary_xml).hexdigest() != CANARY_SHA256
    ):
        raise ValueError("Imbuement application donor pin differs")
    crystal = slots(crystal_xml, APPLICATION_IDS)
    if crystal.keys() != APPLICATION_IDS or crystal != slots(canary_xml, APPLICATION_IDS):
        raise ValueError("Imbuement application donors disagree")
    community = json.loads((root / APPLICATION_COMMUNITY).read_bytes())
    observed = {row["client_id"]: row for row in community["items"]}
    records = {}
    for item_id, policy in sorted(crystal.items()):
        evidence = observed[item_id]
        if (
            evidence["item_ref"]["key"] != f"oteryn:item.tibia.i{item_id}"
            or evidence["slots"] != policy["slot_count"]
        ):
            raise ValueError(f"Imbuement application item or slot mismatch: {item_id}")
        confirmed = {
            family: tier
            for family, tier in policy["families"].items()
            if all(
                evidence["allowed_types"].get(kind) == int(tier)
                for kind in APPLICATION_COMMUNITY_TYPES[family]
            )
        }
        if not confirmed or policy["families"].keys() - confirmed.keys() != (
            APPLICATION_WITHHELD.get(item_id, set())
        ):
            raise ValueError(f"Imbuement application eligibility mismatch: {item_id}")
        records[str(item_id)] = {**policy, "families": confirmed}
    return {
        "schema": APPLICATION_SCHEMA,
        "crystal_source": AUDIT_SOURCE,
        "canary_source": APPLICATION_CANARY_SOURCE,
        "community_source": APPLICATION_COMMUNITY,
        "records": records,
    }


def native_ids(document):
    return {
        int(r["production_binding"]["external_id"])
        for r in document["records"]
        if r.get("production_binding")
        and r["production_binding"]["external_id"].isdigit()
    }


def crystal_facts(xml_bytes, ids):
    if hashlib.sha256(xml_bytes).hexdigest() != CRYSTAL_SHA256:
        raise ValueError("IMBUEMENT_CRYSTAL_SOURCE")
    return {
        "evidence": "OtsHypothesisOnly",
        "extracted_by": "tools/content-migration/imbuement_item_profiles.py --stage-crystal",
        "schema": "OTERYN_CRYSTAL_ITEM_IMBUEMENT_SLOT_FACTS/v1",
        "scope": "imbuementslot of the native item policy source ids",
        "source": {
            "path": "data/items/items.xml",
            "repository": "zimbadev/crystalserver",
            "revision": CRYSTAL_REVISION,
            "sha256": CRYSTAL_SHA256,
        },
        "records": {str(i): row for i, row in sorted(slots(xml_bytes, ids).items())},
    }


def admit(root, generated, profile_path, manifest_path, order, canonical):
    source = (root / CANARY).read_bytes()
    if hashlib.sha256(source).hexdigest() != CANARY_SHA256:
        raise ValueError("IMBUEMENT_CANARY_SOURCE")
    document = json.loads(generated[profile_path])
    canary = slots(source, native_ids(document))
    crystal = json.loads((root / CRYSTAL_FACTS).read_bytes())
    if (
        crystal["source"]["revision"] != CRYSTAL_REVISION
        or crystal["source"]["sha256"] != CRYSTAL_SHA256
        or any(crystal["records"].get(str(i)) != row for i, row in canary.items())
    ):
        raise ValueError("IMBUEMENT_CRYSTAL_CROSS_CHECK")
    for record in document["records"]:
        binding = record.get("production_binding")
        row = (
            binding
            and binding["external_id"].isdigit()
            and canary.get(int(binding["external_id"]))
        )
        if not row:
            continue
        if (
            record["semantics"]["imbuement"] != {"state": "UNKNOWN"}
            or not 1 <= row["slot_count"] <= 3
        ):
            raise ValueError(f"IMBUEMENT_ITEM_PROFILE {binding['external_id']}")
        record["semantics"]["imbuement"] = {
            "state": "KNOWN",
            "value": {
                "slot_count": {"state": "KNOWN", "value": row["slot_count"]},
                "allowed_family_tiers": {
                    "state": "KNOWN",
                    "value": [
                        {"family": family, "tier": TIERS[row["families"][family]]}
                        for family in ORDER
                        if family in row["families"]
                    ],
                },
                "excluded_families": {"state": "KNOWN", "value": []},
            },
        }
    document["records"].sort(key=order)
    raw = encode_native_profile(document)
    generated[profile_path] = raw
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(raw).hexdigest()
    generated[manifest_path] = canonical(manifest)


def complete_boots(root, generated, profile_path, manifest_path, order, canonical):
    """Later shop/loot cohorts add boots after the original three Item profiles.

    Fill only their missing imbuement allowance, from the same pinned item donors.
    Canary adds Swiftness to boots of haste and Vibrancy to depth calcei. Galthen
    loot boots use Canary's tier three families, not Crystal's OT tier ten.
    Retain these explicit donor differences, as their existing owners require.
    """
    raw = (root / CANARY).read_bytes()
    if hashlib.sha256(raw).hexdigest() != CANARY_SHA256:
        raise ValueError("IMBUEMENT_CANARY_SOURCE")
    document = json.loads(generated[profile_path])
    source = slots(raw, native_ids(document))
    boots = {
        i: row for i, row in source.items() if "PARALYSIS_REMOVAL" in row["families"]
    }
    crystal = json.loads((root / CRYSTAL_FACTS).read_bytes())
    for item, row in boots.items():
        expected = row
        if item == 3079:
            expected = {"slot_count": 1, "families": {"PARALYSIS_REMOVAL": "3"}}
        elif item == 13997:
            expected = {"slot_count": 1, "families": {}}
        elif item in (44648, 44649):
            expected = {"slot_count": 1, "families": {"INCREASE_SPEED": "10"}}
        if crystal["records"].get(str(item)) != expected:
            raise ValueError(f"IMBUEMENT_BOOT_CROSS_CHECK {item}")
    for record in document["records"]:
        binding = record.get("production_binding")
        row = (
            binding
            and binding["external_id"].isdigit()
            and boots.get(int(binding["external_id"]))
        )
        if not row:
            continue
        expected = {
            "state": "KNOWN",
            "value": {
                "slot_count": {"state": "KNOWN", "value": row["slot_count"]},
                "allowed_family_tiers": {
                    "state": "KNOWN",
                    "value": [
                        {"family": family, "tier": TIERS[row["families"][family]]}
                        for family in ORDER
                        if family in row["families"]
                    ],
                },
                "excluded_families": {"state": "KNOWN", "value": []},
            },
        }
        existing = record["semantics"]["imbuement"]
        unknown_families = {
            "state": "KNOWN",
            "value": {
                "slot_count": expected["value"]["slot_count"],
                "allowed_family_tiers": {"state": "UNKNOWN"},
                "excluded_families": {"state": "UNKNOWN"},
            },
        }
        if existing not in ({"state": "UNKNOWN"}, unknown_families, expected):
            raise ValueError(f"IMBUEMENT_BOOT_PROFILE {binding['external_id']}")
        record["semantics"]["imbuement"] = expected
    document["records"].sort(key=order)
    encoded = encode_native_profile(document)
    generated[profile_path] = encoded
    manifest = json.loads(generated[manifest_path])
    manifest["item_profiles"]["sha256"] = hashlib.sha256(encoded).hexdigest()
    generated[manifest_path] = canonical(manifest)


EQUIPMENT_FACTS = "imports/crystalserver/facts/equipment-audit-imbuements.json"
EQUIPMENT_SCHEMA = "OTERYN_CRYSTAL_EQUIPMENT_AUDIT_IMBUEMENTS/v1"


def equipment_audit_ids(root):
    from crystal_equipment_profiles import FACTS as THIRD
    from crystal_equipment_quarter_1 import FACTS as FIRST
    from crystal_equipment_slice_4 import PACKET as FOURTH

    ids = {
        row["id"]
        for path in (FIRST, THIRD)
        for row in json.loads((root / path).read_bytes())["records"]
        if "held" not in row
    }
    return ids | native_ids(json.loads((root / FOURTH).read_bytes()))


def capture_equipment_audit(root, xml):
    from crystal_equipment_quarter_1 import REVISION
    from crystal_equipment_slice import SOURCES

    digest = SOURCES["data/items/items.xml"]
    if hashlib.sha256(xml).hexdigest() != digest:
        raise ValueError("Crystal equipment audit imbuement donor pin differs")
    return {
        "schema": EQUIPMENT_SCHEMA,
        "revision": REVISION,
        "items_xml_sha256": digest,
        "records": {
            str(i): row for i, row in slots(xml, equipment_audit_ids(root)).items()
        },
    }


def apply_equipment_audit(root, document):
    from crystal_equipment_quarter_1 import REVISION, known
    from crystal_equipment_slice import SOURCES

    facts = json.loads((root / EQUIPMENT_FACTS).read_bytes())
    if (
        facts["schema"] != EQUIPMENT_SCHEMA
        or facts["revision"] != REVISION
        or facts["items_xml_sha256"] != SOURCES["data/items/items.xml"]
    ):
        raise ValueError("Crystal equipment audit imbuement receipt differs")
    policies = {
        int(r["production_binding"]["external_id"]): r["semantics"]
        for r in document["records"]
        if r.get("production_binding")
        and r["production_binding"]["external_id"].isdigit()
    }
    for external_id, source in facts["records"].items():
        policy = policies[int(external_id)]
        prior = policy["imbuement"].get("value", {})
        count = known(source["slot_count"])
        if (
            not 1 <= source["slot_count"] <= 3
            or prior.get("slot_count", count) != count
        ):
            raise ValueError(
                f"Crystal equipment audit imbuement slots differ: {external_id}"
            )
        if prior.get("allowed_family_tiers", {}).get("state") == "KNOWN":
            continue
        policy["imbuement"] = known(
            {
                "slot_count": count,
                "allowed_family_tiers": known(
                    [
                        {"family": family, "tier": TIERS[source["families"][family]]}
                        for family in ORDER
                        if family in source["families"]
                    ]
                ),
                "excluded_families": prior.get("excluded_families", known([]))
                if prior.get("excluded_families", {}).get("state") == "KNOWN"
                else known([]),
            }
        )


def apply_client_socket_counts(document, capture):
    """Keep the donor family restrictions and take these counts from Global."""
    from crystal_equipment_quarter_1 import known

    ids = {43864, 43865, 43866, 51260, 51261, 51262, 51263, 51264, 51269}
    for record in document["records"]:
        identifier = int(record["production_binding"]["external_id"])
        if identifier not in ids:
            continue
        count = int(capture[identifier]["basic"]["Imbuement Slots"])
        if not 1 <= count <= 3:
            raise ValueError(f"Invalid Global imbuement slot count: {identifier}")
        semantics = record["semantics"]
        allowance = semantics.get("imbuement", {}).get("value", {})
        semantics["imbuement"] = known(
            {
                "allowed_family_tiers": {"state": "UNKNOWN"},
                "excluded_families": {"state": "UNKNOWN"},
                **allowance,
                "slot_count": known(count),
            }
        )


def application_audit_rows(root):
    facts = json.loads((root / APPLICATION_FACTS).read_bytes())
    if (
        facts["schema"] != APPLICATION_SCHEMA
        or facts["crystal_source"] != AUDIT_SOURCE
        or facts["canary_source"] != APPLICATION_CANARY_SOURCE
        or facts["community_source"] != APPLICATION_COMMUNITY
        or facts["records"].keys() != {str(item_id) for item_id in APPLICATION_IDS}
    ):
        raise ValueError("IMBUEMENT_APPLICATION_AUDIT_SOURCE")
    return facts["records"]


def apply_crystal_audit(root, *providers, require_all=True):
    """Apply the audited cohorts to their already admitted Item owners."""
    facts = json.loads((root / AUDIT_FACTS).read_bytes())
    if (
        facts["schema"] != "OTERYN_CRYSTAL_ITEM_IMBUEMENT_SLOT_FACTS/v1"
        or facts["source"] != AUDIT_SOURCE
    ):
        raise ValueError("IMBUEMENT_AUDIT_SOURCE")
    application = application_audit_rows(root)
    if facts["records"].keys() & application.keys():
        raise ValueError("IMBUEMENT_APPLICATION_AUDIT_OVERLAP")
    apply_audit_rows(facts["records"] | application, *providers, require_all=require_all)


def apply_audit_rows(rows, *providers, require_all=True):
    seen = set()
    for document in providers:
        for record in document["records"]:
            key = record["production_definition"]["production_key"]
            item_id = key.removeprefix("oteryn:item.tibia.i")
            if item_id not in rows:
                continue
            binding = record["production_binding"]
            if (
                item_id in seen
                or not record["admission"]["materializable"]
                or not binding
                or binding["external_id"] != item_id
                or binding["source_key"] != "oteryn:source.crystalserver"
                or binding["identity_namespace"] != "ots/item_server_id"
                or binding["disposition"] != "EXACT"
            ):
                raise ValueError(f"IMBUEMENT_AUDIT_ITEM_BINDING {key}")
            seen.add(item_id)
            row = rows[item_id]
            families = row["families"]
            if (
                not 1 <= row["slot_count"] <= 3
                or not families
                or families.keys() - set(ORDER)
            ):
                raise ValueError(f"IMBUEMENT_AUDIT_ITEM_PROFILE {key}")
            # These rows carry the complete accepted allowlist. An unlisted
            # family is ineligible without a separate exclusion.
            projected = {
                "state": "KNOWN",
                "value": {
                    "slot_count": {"state": "KNOWN", "value": row["slot_count"]},
                    "allowed_family_tiers": {
                        "state": "KNOWN",
                        "value": [
                            {"family": family, "tier": TIERS[families[family]]}
                            for family in ORDER
                            if family in families
                        ],
                    },
                    "excluded_families": {"state": "KNOWN", "value": []},
                },
            }
            if int(item_id) in APPLICATION_IDS:
                unknown = {"state": "UNKNOWN"}
                prior = record["semantics"].get("imbuement", unknown)
                if (
                    "CharacterInventory" not in record["admission"]["legal_destinations"]
                    or prior["state"] not in ("UNKNOWN", "KNOWN")
                    or any(
                        prior.get("value", {}).get(field, unknown) not in (unknown, value)
                        for field, value in projected["value"].items()
                    )
                ):
                    raise ValueError(f"IMBUEMENT_APPLICATION_AUDIT_CONFLICT {key}")
            record["semantics"]["imbuement"] = projected
    if require_all and (missing := rows.keys() - seen):
        raise ValueError(f"IMBUEMENT_AUDIT_MISSING_ITEMS {sorted(missing)}")


def application_outputs(root):
    """Refresh only the native policies and the registration entries that pin them."""
    from import_spell_families import canonical_bytes, digest
    from register_spell_families import FAMILY_INDEXES, NATIVE_MANIFEST, encoded

    manifest = json.loads((root / NATIVE_MANIFEST).read_bytes())
    base_pin = manifest["item_profiles"]
    update_pin = manifest["item_profile_updates"]
    base_path = f"content/{base_pin['path']}"
    update_path = f"content/{update_pin['path']}"
    base_raw = (root / base_path).read_bytes()
    update_raw = (root / update_path).read_bytes()
    base, updates = json.loads(base_raw), json.loads(update_raw)
    prior_sha = digest(base_raw)
    if (
        base["schema"] != "OTERYN_NATIVE_ITEM_PROFILES/v1"
        or updates["schema"] != "OTERYN_NATIVE_ITEM_UPDATES/v1"
        or base_pin["sha256"] != prior_sha
        or update_pin["sha256"] != digest(update_raw)
        or updates["base_sha256"] != prior_sha
    ):
        raise ValueError("IMBUEMENT_APPLICATION_PROVIDER_PIN")

    rows = application_audit_rows(root)
    apply_audit_rows(rows, base)
    # Updates replace whole rows, so also qualify any entries for this cohort.
    apply_audit_rows(rows, updates, require_all=False)
    base_raw = canonical_bytes(base)
    if len(base_raw) > MAX_ITEM_PROFILE_BYTES:
        raise ValueError("IMBUEMENT_APPLICATION_PROVIDER_SIZE")
    require_item_record_bound(base, updates, read_starting_loadout_profiles(root, manifest))
    base_pin["sha256"] = updates["base_sha256"] = digest(base_raw)
    update_raw = canonical_bytes(updates)
    update_pin["sha256"] = digest(update_raw)
    outputs = {
        base_path: base_raw,
        update_path: update_raw,
        NATIVE_MANIFEST: canonical_bytes(manifest),
    }
    for path in (FAMILY_INDEXES["Item"], "content/manifest.json", "content/content.lock.json"):
        raw = (root / path).read_bytes()
        registry = json.loads(raw)
        entries = (
            registry["spell_imports"]
            if path == FAMILY_INDEXES["Item"]
            else registry["spell_import"]["collections"]["Item"]
        )
        (descriptor,) = [entry for entry in entries if entry["path"] == base_path]
        if descriptor["sha256"] != prior_sha or descriptor["record_count"] != len(base["records"]):
            raise ValueError(f"IMBUEMENT_APPLICATION_REGISTRATION_PIN {path}")
        descriptor["sha256"] = base_pin["sha256"]
        outputs[path] = encoded(registry, registry=b'\n  "' in raw)
    return outputs


def check_scroll_items(root, crystal_xml):
    if hashlib.sha256(crystal_xml).hexdigest() != AUDIT_SOURCE["sha256"]:
        raise ValueError("IMBUEMENT_SCROLL_CRYSTAL_SOURCE")
    canary_xml = (root / CANARY).read_bytes()
    if hashlib.sha256(canary_xml).hexdigest() != CANARY_SHA256:
        raise ValueError("IMBUEMENT_CANARY_SOURCE")

    def identities(xml, ids):
        return {
            int(item.get("id")): (
                item.get("name"),
                int(item.find("attribute[@key='weight']").get("value")),
            )
            for item in ET.fromstring(xml).findall("item")
            if item.get("id") in ids
        }

    utility_ids = {"51442", "51443"}
    basic_ids = {str(i) for i in range(53751, 53775)}
    expected = identities(crystal_xml, utility_ids | basic_ids)
    if set(expected) != {int(i) for i in utility_ids | basic_ids} or (
        identities(canary_xml, utility_ids) != {int(i): expected[int(i)] for i in utility_ids}
        or identities(canary_xml, basic_ids)
    ):
        raise ValueError("IMBUEMENT_SCROLL_ITEM_SOURCES")

    definitions = root / "content/items/definitions"
    native = json.loads((definitions / "spell-native-profiles.json").read_bytes())
    items = json.loads((definitions / "items-28000-28499.json").read_bytes())
    admissions = {
        row["production_definition"]["production_key"]: (row["admission"], row["semantics"])
        for row in native["records"]
        if row["production_definition"]["production_key"].rsplit(".i", 1)[-1] in basic_ids
    }
    for row in items["records"]:
        definition = row["definition"]
        key = definition["identity"]["key"]
        if key.rsplit(".i", 1)[-1] in utility_ids:
            admissions[key] = (definition, definition["semantics"])
    for item_id, (name, weight) in expected.items():
        key = f"oteryn:item.tibia.i{item_id}"
        admission, semantics = admissions[key]
        if (
            admission["materializable"] is not True
            or semantics["presentation"]["value"]["name"] != {"state": "KNOWN", "value": name}
            or semantics["physical"]["value"]["weight"] != {"state": "KNOWN", "value": weight}
        ):
            raise ValueError(f"IMBUEMENT_SCROLL_ITEM_ADMISSION {key}")
    print(f"Verified {len(admissions)} materializable imbuement item identities and weights.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--stage-crystal", type=Path)
    source.add_argument("--stage-equipment-audit", type=Path)
    source.add_argument("--stage-application-audit", type=Path)
    source.add_argument("--publish-application-audit", action="store_true")
    source.add_argument("--check-scroll-items", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    if args.check_scroll_items:
        check_scroll_items(root, args.check_scroll_items.read_bytes())
        return 0
    if args.publish_application_audit:
        for path, data in application_outputs(root).items():
            if args.check:
                if (root / path).read_bytes() != data:
                    raise SystemExit(f"Stale imbuement application provider: {path}")
            else:
                (root / path).write_bytes(data)
        action = "Verified" if args.check else "Published"
        print(f"{action} native imbuement application policies for {len(APPLICATION_IDS)} items")
        return 0
    if args.stage_application_audit:
        facts = capture_application_audit(root, args.stage_application_audit.read_bytes())
        path = root / APPLICATION_FACTS
    elif args.stage_equipment_audit:
        facts = capture_equipment_audit(root, args.stage_equipment_audit.read_bytes())
        path = root / EQUIPMENT_FACTS
    else:
        facts = crystal_facts(args.stage_crystal.read_bytes(), CRYSTAL_SLOT_COHORT)
        path = root / CRYSTAL_FACTS
    raw = json.dumps(facts, indent=2, sort_keys=True) + "\n"
    if args.check:
        if path.read_text() != raw:
            raise SystemExit(f"Stale imbuement facts: {path}")
    else:
        path.write_text(raw)
    return 0


if __name__ == "__main__":
    sys.exit(main())
