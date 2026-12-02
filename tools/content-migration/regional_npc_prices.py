"""Install regional gold prices into the WorldProject."""

import argparse
import json
import sys
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from questpc7_world_seal import refresh

ROOT = Path(__file__).resolve().parents[2]
SOURCE = "tools/content-schema/npc-authoring/regional-offer-prices.json"
QUEST_TRADE_SOURCE = "imports/tibiawiki/npc-trade-prices/quest-shops.json"
QUEST_TRADE_DATA = "content/npcs/farmine-quest-shops.json"


def quest_shops(root: Path, *, check: bool) -> None:
    packet = json.loads((root / QUEST_TRADE_SOURCE).read_bytes())
    path = root / QUEST_TRADE_DATA
    document = json.loads(path.read_bytes())
    callbacks = {
        row["key"]: row
        for row in json.loads((root / packet["npc_callbacks"]).read_bytes())["callbacks"]
    }
    declarations = json.loads(
        (root / "content/world/definitions/declarations.json").read_bytes()
    )
    npcs = {
        row["identity"]["key"]
        for row in declarations["records"]
        if row["kind"] == "NPC"
    }
    reference = json.loads(
        (root / "content/world/definitions/reference.json").read_bytes()
    )
    items = {
        row["identity"]["key"]: row["identity"]
        for row in reference["records"]
        if row["identity"]["family"] == "Item"
    }
    profiles = json.loads(
        (root / "content/items/definitions/spell-native-profiles.json").read_bytes()
    )
    carried_items = {
        (row["production_definition"]["production_key"], row["production_definition"]["revision_ref"])
        for row in profiles["records"]
        if row["admission"]["materializable"]
        and "CharacterInventory" in row["admission"]["legal_destinations"]
        and row["admission"]["stack_class"] != "Unknown"
        and row["semantics"]["physical"].get("value", {}).get("weight", {}).get("state") == "KNOWN"
    }
    authored = {}
    for shop in packet["shops"]:
        npc = shop["npc"]
        if npc not in npcs or npc in authored:
            raise ValueError(f"{npc}: expected a unique NPC declaration")
        callback = callbacks[shop["unlock_callback"]]
        (unlock,) = (
            entry for entry in callback["storage"] if entry["track"] == shop["track"]
        )
        if (
            callback["npc"] != npc
            or unlock.get("preserve")
            or unlock["set"] <= unlock["maximum"]
            or shop["initial"] >= unlock["set"]
        ):
            raise ValueError(f"{npc}: expected a progression unlock from its NPC turn-in")
        requirement = {
            "quest": callback["quest"],
            "track": unlock["track"],
            "initial": shop["initial"],
            "minimum": unlock["set"],
            "maximum": 2**63 - 1,
        }
        offers = []
        sources = [*shop["sources"], f"{packet['npc_callbacks']}#{callback['key']}"]
        seen = set()
        for row in shop["offers"]:
            item = items[row["item"]]
            identity = (row["item"], row["direction"])
            if (
                identity in seen
                or (item["key"], item["revision"]) not in carried_items
                or row["direction"] not in {"BuyFromPlayer", "SellToPlayer"}
                or type(row["price"]) is not int
                or not 0 < row["price"] <= (2**64 - 1) // 100
                or not row["sources"]
            ):
                raise ValueError(f"{npc}: invalid quest shop offer {row}")
            seen.add(identity)
            offers.append({
                "direction": row["direction"],
                "item": item,
                "unit_price": row["price"],
                "requirements": [requirement],
            })
            sources.extend(row["sources"])
        if not 0 < len(offers) <= 128:
            raise ValueError(f"{npc}: quest shop offer count out of range")
        authored[npc] = {
            "npc": npc,
            "service": npc.replace("oteryn:npc.", "oteryn:service.quest_shop.", 1),
            "sources": list(dict.fromkeys(sources)),
            "offers": offers,
        }
    installed = {shop["npc"]: shop for shop in document["shops"]}
    if check:
        for npc, shop in authored.items():
            if installed.get(npc) != shop:
                raise ValueError(f"{npc}: NPC and item references do not resolve to the expected shop")
            print(f"{npc}: resolved {len(shop['offers'])} quest-gated offers")
    else:
        installed.update(authored)
        document["shops"] = [installed[npc] for npc in sorted(installed)]
        path.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def install(root: Path, package: Path, *, check: bool = False) -> None:
    packet = json.loads((root / SOURCE).read_bytes())
    if packet["schema"] != "OTERYN_REGIONAL_OFFER_PRICES/v1":
        raise ValueError("invalid regional NPC price source")

    declarations = package / "definitions/declarations.json"
    document = json.loads(declarations.read_bytes())
    records = {row["identity"]["key"]: row for row in document["records"]}
    for key, evidence in packet["services"].items():
        service = records[key]
        npc = records[evidence["npc"]]
        if service["kind"] != "Service" or not any(
            ref["key"] == key for ref in npc["services"]
        ):
            raise ValueError(f"{key}: source NPC does not own the service")
        if excluded := evidence.get("exclude_items"):
            offers = [
                offer
                for offer in service["offers"]
                if offer["item"]["key"] not in excluded
            ]
            if check and offers != service["offers"]:
                raise ValueError(
                    f"{key}: installed shop includes offers absent from Crystal"
                )
            if len(offers) != len(evidence["prices"]):
                raise ValueError(f"{key}: shop offer count differs from Crystal")
            service["offers"] = offers
        for correction in evidence["prices"]:
            rows = [
                offer
                for offer in service["offers"]
                if offer["item"]["key"] == correction["item"]
                and offer["direction"] == correction["direction"]
                and offer.get("count", 1) == 1
                and offer.get("currency") is None
                and offer.get("sub_type") is None
            ]
            price = correction["price"]
            if len(rows) != 1 or type(price) is not int or price <= 0:
                raise ValueError(
                    f"{key}: expected a unique ordinary gold offer for {correction}"
                )
            if check and rows[0]["unit_price"] != price:
                raise ValueError(f"{key}: installed price differs from {correction}")
            rows[0]["unit_price"] = price

    if not check:
        declarations.write_text(
            json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n",
            encoding="utf-8",
        )
        refresh(root, package)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write-quest-shops", action="store_true")
    args = parser.parse_args()
    if args.write_quest_shops:
        quest_shops(ROOT, check=False)
    else:
        if args.check:
            quest_shops(ROOT, check=True)
        install(ROOT, ROOT / "content/world", check=args.check)
