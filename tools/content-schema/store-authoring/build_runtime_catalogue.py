"""Build the runtime Store catalogue (rulesets/economy/store/catalogue.json).

Offers come from pinned Canary and the retained Crystal charged-item extract.
The native Inbox mint delivers one non-stackable instance with the native definition's
default charges, so charged offers must agree with those defaults.

  python build_runtime_catalogue.py --canary <canary@52550d5e>   # regenerate
  python build_runtime_catalogue.py --check                      # admission against content
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import runpy
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
STORE = ROOT / "rulesets/economy/store"
OUT = STORE / "catalogue.json"
PLATFORM_OUT = OUT.with_name("platform-catalogue.json")
# Item profile files. An item belongs to exactly one of them.
PROFILES = (
    ROOT / "content/items/definitions/spell-native-profiles.json",
    ROOT / "tools/content-schema/native-gameplay/srx1-potion-profiles.json",
)
COSMETICS = STORE / "cosmetics.json"
COSMETIC_COHORT = STORE / "s06-global-offers.json"
NATIVE_COSMETICS = ROOT / "content/cosmetics/outfits/authoring.json"
CANARY_COMMIT = "52550d5e"
SOURCE = "data/modules/scripts/gamestore/catalog/consumables_exercise_weapons.lua"
CATEGORY = "consumables.exercise-weapons"
PREY_PRODUCTS = {
    "permanent-prey-slot": "OTERYN_PERMANENT_PREY_SLOT_OFFER/v1",
    "prey-list-expansion": "OTERYN_PREY_LIST_EXPANSION_OFFER/v1",
}
BLESSINGS = ROOT / "rulesets/character/blessings/catalogue.json"
CRYSTAL_CHARGED = Path(__file__).with_name("crystal-charged-offers.json")
CRYSTAL_STACKS = Path(__file__).with_name("crystal-stack-offers.json")
CRYSTAL_HOUSE = Path(__file__).with_name("crystal-house-offers.json")
WIKI_MOUNTS = Path(__file__).with_name("wiki-mount-offers.json")
# The prefix tells the Game to deliver each piece inside a decoration kit.
HOUSE_OFFER_PREFIX = "store:house:"
GOLD_POUCH = "oteryn:item.tibia.i23721"
# One fulfilment unit is one stack of the Store Inbox.
LARGEST_STACK = 100
# Platform admits this many grant units in one offer.
MOST_UNITS = 100
CONVERTER_VARIANTS = {"25719", "28526"}


def prey_offer(config: dict, product: str, schema: str) -> dict:
    """Use a sourced positive price for enabled Prey entitlements."""
    if config.get("schema") != schema:
        raise ValueError("invalid Prey offer schema")
    if config.get("key") != f"store:{product}" or config.get("unlock_key") != product:
        raise ValueError("invalid Prey offer identity")
    if config.get("currency") != "TIBIA_COIN" or not isinstance(
        config.get("enabled"), bool
    ):
        raise ValueError("invalid Prey offer currency or enabled flag")
    price = config.get("price")
    if price is not None and (
        isinstance(price, bool)
        or not isinstance(price, int)
        or not 0 < price <= 100_000
    ):
        raise ValueError("invalid Prey offer price")
    if config["enabled"] and (
        price is None or config.get("price_status") != "OWNER_APPROVED"
    ):
        raise ValueError("enabled Prey offer needs an approved positive price")
    return {
        key: config[key]
        for key in (
            "key",
            "category",
            "title",
            "price",
            "enabled",
            "currency",
            "unlock_key",
        )
    } | {"source_line": 0}


def with_prey_offers(catalogue: dict) -> dict:
    authored = {}
    for product, schema in PREY_PRODUCTS.items():
        config = json.loads((STORE / f"{product}.json").read_text(encoding="utf-8"))
        offer = prey_offer(config, product, schema)
        authored[offer["key"]] = offer
    offers = [row for row in catalogue["offers"] if row["key"] not in authored]
    offers.extend(authored.values())
    offers.sort(key=lambda row: row["key"])
    return catalogue | {"offers": offers}


# Canary 52550d5e, data/modules/scripts/gamestore/catalog/extras_extras_services.lua.
CHARACTER_SERVICES = (
    ("store:character-sex-change", "Character Sex Change", 120, 733, 16),
    ("store:character-name-change", "Character Name Change", 250, 740, 8),
)


# Pack sizes: Crystal 201189f8, gamestore.lua:6536. Prices: the global Store (owner, 2026-12-25).
PREY_WILDCARD_PACKS = ((5, 50), (20, 200))

# Crystal gamestore/init.lua ExpBoostValues, with the offer from gamestore.lua:6485.
XP_BOOST_PRICES = (30, 45, 90, 180, 360)


def with_character_services(catalogue: dict) -> dict:
    services = [
        {
            "key": key,
            "category": "extras.extra-services",
            "title": title,
            "price": price,
            "currency": "TIBIA_COIN",
            "offer_order": order,
            "source_line": line,
        }
        for key, title, price, order, line in CHARACTER_SERVICES
    ]
    services.extend(
        {
            "key": f"store:prey-wildcards-{count}",
            "category": "extras.useful-things",
            "title": f"{count} Prey Wildcards",
            "price": price,
            "currency": "TIBIA_COIN",
            "source_line": 6536,
            "service": {"kind": "prey_wildcards", "count": count},
        }
        for count, price in PREY_WILDCARD_PACKS
    )
    services.extend(
        {
            "key": f"store:xp-boost-{tier}",
            "category": "boosts",
            "title": "XP Boost",
            "price": price,
            "currency": "TIBIA_COIN",
            "source_line": 6485,
            "service": {"kind": "xp_boost", "tier": tier},
        }
        for tier, price in enumerate(XP_BOOST_PRICES, start=1)
    )
    keys = {row["key"] for row in services}
    offers = [row for row in catalogue["offers"] if row["key"] not in keys]
    return catalogue | {"offers": sorted(offers + services, key=lambda row: row["key"])}


def crystal_converter_ids(extract: dict) -> set[str]:
    return CONVERTER_VARIANTS | {
        row["item_key"].rsplit(".i", 1)[1]
        for row in extract["offers"]
        if row["title"].endswith("Converter")
    }


def refresh_crystal_extract(lua: Path, items_xml: Path) -> None:
    """Capture the fields Crystal's charged purchase dispatch actually reads."""
    extract = json.loads(CRYSTAL_CHARGED.read_bytes())
    raw = lua.read_bytes()
    if hashlib.sha256(raw).hexdigest() != extract["source"]["sha256"]:
        raise ValueError("Crystal charged offers source digest mismatch")
    lines = raw.decode().splitlines()
    for row in extract["offers"]:
        body = []
        for line in lines[row["source_line"] - 1 :]:
            if line.strip() == "},":
                break
            body.append(line)
        block = "\n".join(body)
        if f'name = "{row["title"]}"' not in block:
            raise ValueError(f"Crystal charged offer source line drift: {row['title']}")
        for field in ("charges", "count"):
            value = re.search(rf"^\s*{field}\s*=\s*(\d+),$", block, re.MULTILINE)
            if value:
                row[field] = int(value[1])
            else:
                row.pop(field, None)
    item_source = runpy.run_path(
        str(
            ROOT / "tools/content-schema/native-gameplay/build_spell_item_identities.py"
        )
    )
    raw = items_xml.read_bytes()
    if (
        extract["source"]["commit"] != item_source["INDEPENDENT_CRYSTAL_PIN"]
        or hashlib.sha256(raw).hexdigest() != item_source["INDEPENDENT_CRYSTAL_XML_SHA"]
    ):
        raise ValueError("Crystal converter item source digest mismatch")
    converter_ids = crystal_converter_ids(extract)
    weights = {}
    for item in ET.fromstring(raw).findall("item"):
        if item.get("id") in converter_ids:
            weight = item.find("attribute[@key='weight']")
            weights[item.get("id")] = (
                int(weight.attrib["value"]) if weight is not None else 0
            )
    if not converter_ids or set(weights) != converter_ids:
        raise ValueError("Crystal converter item definitions missing")
    extract["converter_weights"] = weights
    CRYSTAL_CHARGED.write_text(json.dumps(extract, indent=2) + "\n", encoding="utf-8")


def with_crystal_charged(catalogue: dict, items: dict[str, tuple[str, int]]) -> dict:
    extract = json.loads(CRYSTAL_CHARGED.read_text(encoding="utf-8"))
    source = catalogue["source"].copy()
    previous = set(source.get("crystal_charged_items", {}).get("offer_keys", []))
    offers = [row for row in catalogue["offers"] if row["key"] not in previous]
    keys = {row["key"] for row in offers}
    crystal_keys = []
    for row in extract["offers"]:
        # Crystal's dispatch reads only charges, so its Ultimate Health Keg row with a
        # count cannot be delivered there. The global Store sells that keg.
        charges = row.get("charges", row.get("count"))
        key = "store:" + row["title"].lower().replace(" ", "-")
        item_key = row["item_key"]
        admitted = items.get(item_key)
        if admitted is None or admitted[1] != charges:
            raise ValueError(f"{key}: no admitted item with {charges} charges")
        if key in keys:
            raise ValueError(f"{key}: duplicate Store offer")
        keys.add(key)
        crystal_keys.append(key)
        offers.append(
            {
                "key": key,
                "category": row["category"],
                "title": row["title"],
                "price": row["price"],
                "currency": "TIBIA_COIN",
                "item": {
                    "key": item_key,
                    "revision": admitted[0],
                    "charges": charges,
                },
                "source_line": row["source_line"],
            }
        )
    source["crystal_charged_items"] = extract["source"] | {
        "offer_keys": sorted(crystal_keys)
    }
    offers.sort(key=lambda row: row["key"])
    return catalogue | {"source": source, "offers": offers}


def profile_records() -> list[dict]:
    """The native item profiles of every profile file."""
    records = {}
    for path in PROFILES:
        for record in json.loads(path.read_text(encoding="utf-8"))["records"]:
            key = record["production_definition"]["production_key"]
            if key in records:
                raise ValueError(f"{key}: two native item profiles")
            records[key] = record
    return list(records.values())


def admitted_items() -> dict[str, tuple[str, int]]:
    """Item key -> (revision, default charges) for admitted non-stackable inventory items."""
    items = {}
    for record in profile_records():
        admission = record.get("admission") or {}
        charges = record["semantics"].get("charges", {})
        if (
            admission.get("materializable")
            and admission.get("stack_class") == "NonStackable"
            and "CharacterInventory" in admission.get("legal_destinations", [])
            and charges.get("state") == "KNOWN"
            and charges["value"]["count"].get("state") == "KNOWN"
        ):
            item = record["production_definition"]
            items[item["production_key"]] = (
                item["revision_ref"],
                charges["value"]["count"]["value"],
            )
    return items


def stackable_items() -> dict[str, str]:
    """Item key -> revision for admitted stackable inventory items."""
    items = {}
    for record in profile_records():
        admission = record.get("admission") or {}
        if (
            admission.get("materializable")
            and admission.get("stack_class") == "StackCapable"
            and "CharacterInventory" in admission.get("legal_destinations", [])
        ):
            item = record["production_definition"]
            items[item["production_key"]] = item["revision_ref"]
    return items


def stack_sizes(count: int) -> list[int]:
    """A pack as full stacks and one rest: 250 is 100, 100 and 50."""
    full, rest = divmod(count, LARGEST_STACK)
    return [LARGEST_STACK] * full + ([rest] if rest else [])


def with_stack_offers(catalogue: dict, items: dict[str, str]) -> dict:
    extract = json.loads(CRYSTAL_STACKS.read_text(encoding="utf-8"))
    previous = set(catalogue["source"].get("stack_items", {}).get("offer_keys", []))
    offers = [row for row in catalogue["offers"] if row["key"] not in previous]
    keys = {row["key"] for row in offers}
    stack_keys = []
    for row in extract["offers"]:
        name = row["title"].lower().replace(" ", "-")
        key = f"store:{name}-{row['count']}"
        if row["item_key"] not in items:
            raise ValueError(f"{key}: no admitted stackable item")
        if key in keys:
            raise ValueError(f"{key}: duplicate Store offer")
        keys.add(key)
        stack_keys.append(key)
        first, *more = (
            {
                "key": row["item_key"],
                "revision": items[row["item_key"]],
                "charges": 0,
                "count": count,
            }
            for count in stack_sizes(row["count"])
        )
        offers.append(
            {
                "key": key,
                "category": row["category"],
                "title": f"{row['count']}x {row['title']}",
                "price": row["price"],
                "currency": "TIBIA_COIN",
                "item": first,
                **({"more_items": more} if more else {}),
                "source_line": row["source_line"],
            }
        )
    source = catalogue["source"] | {
        "stack_items": {
            "crystal": extract["source"],
            "wiki": extract["wiki_source"],
            "offer_keys": sorted(stack_keys),
        }
    }
    offers.sort(key=lambda row: row["key"])
    return catalogue | {"source": source, "offers": offers}


def placeable_items() -> dict[str, str]:
    """Item key -> revision for admitted items that can stand on a House floor."""
    items = {}
    for record in profile_records():
        admission = record.get("admission") or {}
        item = record["production_definition"]
        if admission.get("materializable") and (
            "Ground" in admission.get("legal_destinations", [])
            or item["production_key"] == GOLD_POUCH
        ):
            items[item["production_key"]] = item["revision_ref"]
    return items


def with_house_offers(catalogue: dict, items: dict[str, str]) -> dict:
    """House furniture, casks and beds, and the Gold Pouch, which arrives as itself."""
    extract = json.loads(CRYSTAL_HOUSE.read_text(encoding="utf-8"))
    previous = set(catalogue["source"].get("house_items", {}).get("offer_keys", []))
    offers = [row for row in catalogue["offers"] if row["key"] not in previous]
    keys = {row["key"] for row in offers}
    house_keys = []
    for row in extract["offers"]:
        name = row["title"].lower().replace("'", "")
        name = re.sub(r"[^a-z0-9]+", "-", name).strip("-")
        pouch = row["item_keys"] == [GOLD_POUCH]
        key = ("store:" if pouch else HOUSE_OFFER_PREFIX) + name
        if missing := [item for item in row["item_keys"] if item not in items]:
            raise ValueError(f"{key}: no admitted placeable item {missing}")
        if key in keys:
            raise ValueError(f"{key}: duplicate Store offer")
        if not 0 < row["price"] <= 100_000:
            raise ValueError(f"{key}: price")
        keys.add(key)
        house_keys.append(key)
        first, *more = (
            {"key": item, "revision": items[item], "charges": 0}
            for item in row["item_keys"]
        )
        offers.append(
            {
                "key": key,
                "category": row["category"],
                "title": row["title"],
                "price": row["price"],
                "currency": "TIBIA_COIN",
                "item": first,
                **({"more_items": more} if more else {}),
                "source_line": row["source_line"],
            }
        )
    source = catalogue["source"] | {
        "house_items": {
            "crystal": extract["source"],
            "wiki": extract["wiki_source"],
            "offer_keys": sorted(house_keys),
        }
    }
    offers.sort(key=lambda row: row["key"])
    return catalogue | {"source": source, "offers": offers}


def native_mounts() -> dict[str, int]:
    """Mount key -> look type of every mount a character can own."""
    document = json.loads(NATIVE_COSMETICS.read_text(encoding="utf-8"))["document"]
    return {row["key"]: row["look"]["id"] for row in document["mounts"]}


def with_mount_offers(
    cosmetics: dict, cohort: list[dict], mounts: dict[str, int]
) -> tuple[dict, list[dict], list[str]]:
    """Add the mounts of the wiki list, and name those without a native mount."""
    offers = {row["key"]: row for row in cosmetics["offers"]}
    retained = {row["offer_key"]: row for row in cohort}
    looks = dict(cosmetics["source"]["mount_looks"])
    missing = []
    for row in json.loads(WIKI_MOUNTS.read_text(encoding="utf-8")):
        key, mount, look = row["offer_key"], row["cosmetic_key"], row["looks"][0]
        if mounts.get(mount) != look:
            missing.append(key)
            continue
        looks[mount] = look
        retained[key] = {k: v for k, v in row.items() if k != "title"}
        offers[key] = {
            "key": key,
            "category": "cosmetics.mounts",
            "title": row["title"],
            "price": row["price"],
            "currency": "TIBIA_COIN",
            "unlock_key": mount,
            "preview": {"kind": 3, "key": mount},
            "source_line": 0,
        }
    source = cosmetics["source"] | {"mount_looks": dict(sorted(looks.items()))}
    return (
        cosmetics | {"source": source, "offers": [offers[key] for key in sorted(offers)]},
        list(retained.values()),
        missing,
    )


def refreshed_mounts() -> tuple[dict, list[dict], list[str]]:
    return with_mount_offers(
        json.loads(COSMETICS.read_bytes()),
        json.loads(COSMETIC_COHORT.read_bytes()),
        native_mounts(),
    )


def parse_offers(lua: str) -> list[dict]:
    """The offer blocks of one catalogue file, with the line of each offer's name."""
    offers = []
    lines = lua.split("\n")
    for number, line in enumerate(lines, 1):
        name = re.match(r'\s*name = "([^"]+)",$', line)
        if not name or number < 8:
            continue
        block = "\n".join(lines[number - 1 : number + 6])
        fields = {
            k: int(v)
            for k, v in re.findall(r"(price|itemtype|charges) = (\d+),", block)
        }
        if {"price", "itemtype", "charges"} <= fields.keys():
            offers.append({"name": name.group(1), "line": number, **fields})
    return offers


def build(lua: str) -> dict:
    items = admitted_items()
    catalogue = with_crystal_charged(
        {
            "schema": "OTERYN_STORE_RUNTIME_CATALOGUE/v1",
            "source": {
                "repository": "opentibiabr/canary",
                "commit": CANARY_COMMIT,
                "path": SOURCE,
            },
            "offers": [],
        },
        items,
    )
    offers = catalogue["offers"]
    crystal_keys = {offer["key"] for offer in offers}
    for offer in parse_offers(lua):
        offer_key = "store:" + offer["name"].lower().replace(" ", "-")
        if offer_key in crystal_keys:
            continue
        key = f"oteryn:item.tibia.i{offer['itemtype']}"
        admitted = items.get(key)
        if admitted is None or admitted[1] != offer["charges"]:
            continue
        offers.append(
            {
                "key": offer_key,
                "category": CATEGORY,
                "title": offer["name"],
                "price": offer["price"],
                "currency": "TIBIA_COIN",
                "item": {
                    "key": key,
                    "revision": admitted[0],
                    "charges": offer["charges"],
                },
                "source_line": offer["line"],
            }
        )
    catalogue = with_stack_offers(
        with_character_services(with_prey_offers(catalogue)), stackable_items()
    )
    return with_house_offers(catalogue, placeable_items())


def platform_catalogue(catalogue: dict, platform_base: dict | None = None) -> bytes:
    """Project all enabled quotes onto Platform's exact S-5 import shape."""
    blessing_offers = []
    for blessing in json.loads(BLESSINGS.read_bytes())["blessings"]:
        storage_key = blessing["storage_key"]
        prefix = "oteryn:blessing."
        suffix = storage_key.removeprefix(prefix)
        if not suffix or suffix == storage_key:
            raise ValueError(f"invalid blessing storage key: {storage_key}")
        blessing_offers.append(
            {
                "key": f"store:blessing:{suffix}",
                "price": blessing["store_tibia_coins"],
                "unlock_key": f"store-blessing:{storage_key}",
            }
        )
    catalogues = [
        catalogue,
        *(
            json.loads(path.read_bytes())
            for path in (COSMETICS, STORE / "hirelings.json")
        ),
        {"offers": blessing_offers},
    ]
    current_offers = sorted(
        (
            row
            for document in catalogues
            for row in document["offers"]
            if row.get("enabled", True)
        ),
        key=lambda row: row["key"],
    )
    offers = []
    for row in current_offers:
        kind = "SERVICE"
        product = "character_service"
        stacks = None
        grant = row.get("unlock_key", row["key"])
        if item := row.get("item"):
            kind = "ITEM"
            product = "item_grant"
            stacks = [item, *row.get("more_items", [])]
        elif preview := row.get("preview"):
            if preview["kind"] in (2, 3):
                kind = "COSMETIC"
                product = "outfit_unlock" if preview["kind"] == 2 else "mount_unlock"
        units = [(grant, "1", 1)]
        if stacks:
            units = [
                (
                    stack["key"],
                    stack["revision"].removeprefix("definition-r"),
                    stack.get("count", 1),
                )
                for stack in stacks
            ]
        offers.append(
            {
                "offer_key": row["key"],
                "currency": "COINS",
                "unit_price": str(row["price"]),
                "max_quantity": 1,
                "purchasable": True,
                "units": [
                    {
                        "product_id": f"oteryn.store.{product}",
                        "product_version": "1",
                        "unit_kind": kind,
                        "grant_key": unit_grant,
                        "grant_revision": unit_revision,
                        "quantity": quantity,
                    }
                    for unit_grant, unit_revision, quantity in units
                ],
            }
        )
    if platform_base is not None:
        if platform_base["contract_version"] != 1:
            raise ValueError("expected an active Platform S-5 catalogue")
        offers.extend(
            offer
            for offer in platform_base["offers"]
            if offer["units"]
            and all(unit["unit_kind"] == "PREMIUM_TIME" for unit in offer["units"])
        )
    if len({offer["offer_key"] for offer in offers}) != len(offers):
        raise ValueError("duplicate offer across Store catalogues")
    if any(len(offer["units"]) > MOST_UNITS for offer in offers):
        raise ValueError("an offer has more units than Platform admits")
    offers.sort(key=lambda offer: offer["offer_key"])
    return json.dumps(
        {"contract_version": 1, "offers": offers}, separators=(",", ":")
    ).encode()


def active_platform_base() -> dict | None:
    """Without --platform-base the Premium Time offers of the active document stay."""
    return json.loads(PLATFORM_OUT.read_bytes()) if PLATFORM_OUT.is_file() else None


def write_platform_catalogue(document: bytes) -> None:
    if PLATFORM_OUT.is_file():
        previous = PLATFORM_OUT.read_bytes()
        if previous == document:
            return
        archive = PLATFORM_OUT.with_name("platform-predecessors.json")
        retained = json.loads(archive.read_bytes()) if archive.is_file() else []
        snapshot = previous.decode("utf-8")
        if snapshot not in retained:
            retained.append(snapshot)
            archive.write_text(json.dumps(retained, indent=2) + "\n", encoding="utf-8")
    PLATFORM_OUT.write_bytes(document)


def check(platform_base: dict | None = None) -> list[str]:
    platform_base = platform_base or active_platform_base()
    catalogue = json.loads(OUT.read_text(encoding="utf-8"))
    items = admitted_items()
    errors = []
    keys = [offer["key"] for offer in catalogue["offers"]]
    if keys != sorted(set(keys)) or not keys:
        errors.append("offer keys are not unique and sorted")
    expected = with_prey_offers(catalogue)
    if catalogue != expected:
        errors.append("Prey offer needs regeneration")
    if catalogue != with_character_services(catalogue):
        errors.append("Character service offers need regeneration")
    if catalogue != with_crystal_charged(catalogue, items):
        errors.append("Crystal charged offers need regeneration")
    stackable = stackable_items()
    if catalogue != with_stack_offers(catalogue, stackable):
        errors.append("Stack offers need regeneration")
    if catalogue != with_house_offers(catalogue, placeable_items()):
        errors.append("House offers need regeneration")
    cosmetics, cohort, _ = refreshed_mounts()
    if cosmetics != json.loads(COSMETICS.read_bytes()) or cohort != json.loads(
        COSMETIC_COHORT.read_bytes()
    ):
        errors.append("Mount offers need regeneration")
    extract = json.loads(CRYSTAL_CHARGED.read_bytes())
    weights = extract["converter_weights"]
    profiles = {
        row["production_definition"]["production_key"]: row
        for row in profile_records()
    }
    for item_id in sorted(crystal_converter_ids(extract)):
        profile = profiles[f"oteryn:item.tibia.i{item_id}"]
        weight = profile["semantics"]["physical"]["value"]["weight"]
        if item_id not in weights or weight != {
            "state": "KNOWN",
            "value": weights[item_id],
        }:
            errors.append(f"{item_id}: native converter weight differs from Crystal")
    service_keys = {
        row["key"] for row in with_character_services({"offers": []})["offers"]
    }
    for offer in catalogue["offers"]:
        if any(
            offer["key"] in catalogue["source"][source]["offer_keys"]
            for source in ("stack_items", "house_items")
        ):
            continue  # Compared with the extract and the item profiles above.
        if offer["key"] in service_keys:
            continue  # Exact positive prices and coin class were checked against source above.
        if offer.get("unlock_key") in PREY_PRODUCTS:
            continue
        if offer.get("unlock_key") == "charm-expansion":
            if offer.get("item") is not None:
                errors.append(f"{offer['key']}: entitlement cannot deliver an item")
        else:
            item = offer["item"]
            admitted = items.get(item["key"])
            if admitted != (item["revision"], item["charges"]):
                errors.append(f"{offer['key']}: item not admitted with these charges")
        if not 0 < offer["price"] <= 100_000 or offer["currency"] != "TIBIA_COIN":
            errors.append(f"{offer['key']}: price or currency")
    if not errors and (
        not PLATFORM_OUT.is_file()
        or PLATFORM_OUT.read_bytes() != platform_catalogue(catalogue, platform_base)
    ):
        errors.append("Platform active catalogue needs regeneration")
    return errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--canary", type=Path)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--refresh-owner-offers", action="store_true")
    parser.add_argument(
        "--platform-base",
        type=Path,
        help="Platform S-5 import to take Premium Time offers from"
        " (default: the committed Platform catalogue)",
    )
    parser.add_argument("--crystal-extract", nargs=2, type=Path, metavar=("LUA", "XML"))
    args = parser.parse_args()
    if args.crystal_extract:
        refresh_crystal_extract(*args.crystal_extract)
    if args.canary:
        lua = (args.canary / SOURCE).read_text(encoding="utf-8")
        OUT.parent.mkdir(parents=True, exist_ok=True)
        OUT.write_text(json.dumps(build(lua), indent=2) + "\n", encoding="utf-8")
    if args.refresh_owner_offers:
        catalogue = json.loads(OUT.read_text(encoding="utf-8"))
        catalogue = with_crystal_charged(
            with_character_services(with_prey_offers(catalogue)), admitted_items()
        )
        catalogue = with_stack_offers(catalogue, stackable_items())
        catalogue = with_house_offers(catalogue, placeable_items())
        OUT.write_text(json.dumps(catalogue, indent=2) + "\n", encoding="utf-8")
        cosmetics, cohort, missing = refreshed_mounts()
        for path, document in ((COSMETICS, cosmetics), (COSMETIC_COHORT, cohort)):
            path.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
        for key in missing:
            print(f"{key}: not offered, no native mount has this look")
    platform_base = (
        json.loads(args.platform_base.read_bytes())
        if args.platform_base
        else active_platform_base()
    )
    if (
        args.canary
        or args.refresh_owner_offers
        or (args.platform_base and not args.check)
    ):
        write_platform_catalogue(
            platform_catalogue(json.loads(OUT.read_bytes()), platform_base)
        )
    errors = check(platform_base)
    for error in errors:
        print(error, file=sys.stderr)
    print("FAIL" if errors else "PASS")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
