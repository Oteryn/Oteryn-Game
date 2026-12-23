"""Reconcile Crystal prices and item identities in the staged WorldProject."""

import argparse
import json
import sys
from pathlib import Path

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))

from questpc7_world_seal import refresh

ROOT = Path(__file__).resolve().parents[2]
REGIONAL_SOURCE = "imports/crystalserver/npc-trade-prices/regional-additions.json"
REGIONAL_TRADES = "content/npcs/regional-trade.json"


def regional_additions(root, records):
    path = root / REGIONAL_SOURCE
    if not path.is_file():
        return {}
    source = json.loads(path.read_bytes())
    if source["revision"] != "201189f871d23597b82caf88fd611454a2ddefb8":
        raise ValueError("unexpected Crystal NPC shop revision")
    by_key = {row["identity"]["key"]: row for row in records}
    additions = {}
    for key, shop in source["services"].items():
        service = by_key[key]
        npc = by_key[shop["npc"]]
        if service["kind"] != "Service" or npc["kind"] != "NPC" or not any(
            reference["key"] == key for reference in npc["services"]
        ):
            raise ValueError(f"{key}: source NPC does not own the service")
        offers = []
        identities = set()
        for row in shop["offers"]:
            subtype = row.get("sub_type")
            identity = row["item"], row["direction"], subtype
            if (
                identity in identities
                or row["direction"] not in {"BuyFromPlayer", "SellToPlayer"}
                or type(row["price"]) is not int
                or row["price"] <= 0
                or (subtype is not None and (type(subtype) is not int or not 0 <= subtype <= 65535))
                or not row["sources"]
            ):
                raise ValueError(f"{key}: invalid regional addition {row}")
            identities.add(identity)
            offer = {
                "item": {"family": "Item", "key": row["item"], "revision": "definition-r1"},
                "direction": row["direction"],
                "unit_price": row["price"],
            }
            if subtype is not None:
                offer["count"] = 1
                offer["sub_type"] = subtype
            offers.append(offer)
        if not offers:
            raise ValueError(f"{key}: no regional offers")
        additions[key] = {
            "source_path": shop["source_path"],
            "source_sha256": shop["source_sha256"],
            "source_lines": [row["line"] for row in shop["offers"]],
            "offers": offers,
        }
    return additions


def offer_key(offer):
    return (
        offer["item"]["key"],
        offer["direction"],
        offer.get("count", 1),
        offer.get("sub_type"),
        offer.get("currency", {}).get("key"),
    )


def merge_offers(current, additions):
    updated = {offer_key(offer): offer for offer in additions}
    return [offer for offer in current if offer_key(offer) not in updated] + additions


def install_crystal_npc_trade(root, package):
    source = json.loads(
        (root / "content/services/trade/crystal-npc-trade.authoring.json").read_bytes()
    )
    path = package / "definitions/declarations.json"
    document = json.loads(path.read_bytes())
    records = document["records"]
    services = {
        row["identity"]["key"]: row for row in records if row["kind"] == "Service"
    }
    additions = regional_additions(root, records)
    for shop in source["shops"]:
        service = services[f"oteryn:service.trade.{shop['npc']}"]
        corrected = {}
        replaced = set()
        for row in shop["offers"]:
            key = f"oteryn:item.tibia.i{row['item']}"
            direction = row["direction"]
            offer = {
                "item": {"family": "Item", "key": key, "revision": "definition-r1"},
                "direction": direction,
                "unit_price": row["unit_price"],
            }
            if "sub_type" in row:
                offer["sub_type"] = row["sub_type"]
            if "service" in row:
                # WorldProject admits one price per item row in each Service.
                # The NPC's shop combines its linked services in offer-index order.
                variant_key = row["service"]
                identity = {
                    "key": variant_key,
                    "revision": service["identity"]["revision"],
                }
                variant = {
                    "kind": "Service",
                    "identity": identity,
                    "offers": [offer],
                    "fields": [],
                }
                if previous := services.get(variant_key):
                    records[records.index(previous)] = variant
                else:
                    index = next(
                        (
                            i
                            for i, record in enumerate(records)
                            if record["kind"] == "Service"
                            and record["identity"]["key"] > variant_key
                        ),
                        records.index(service) + 1,
                    )
                    records.insert(index, variant)
                npc_key = f"oteryn:npc.{shop['npc']}"
                npc = next(
                    record for record in records if record["identity"]["key"] == npc_key
                )
                reference = {"family": "Service", **identity}
                if reference not in npc["services"]:
                    npc["services"].append(reference)
                    npc["services"].sort(
                        key=lambda ref: (ref["family"], ref["key"], ref["revision"])
                    )
            else:
                assert (key, direction) not in corrected, "duplicate Crystal offer"
                corrected[key, direction] = offer
            replaced.add((key, direction))
            if "replaces_item" in row:
                replaced.add((f"oteryn:item.tibia.i{row['replaces_item']}", direction))
        # Donor rows the shop does not sell; the official row stands beside them.
        for row in shop.get("removed", []):
            replaced.add((f"oteryn:item.tibia.i{row['item']}", row["direction"]))
        service["offers"] = [
            row
            for row in service.get("offers", [])
            if (row["item"]["key"], row["direction"]) not in replaced
        ] + list(corrected.values())
    for key, shop in additions.items():
        service = services[key]
        service["offers"] = merge_offers(service.get("offers", []), shop["offers"])
    for key in {f"oteryn:service.trade.{shop['npc']}" for shop in source["shops"]} | additions.keys():
        # Match ProjectV2ServiceOffer's derived order before the typed reader.
        services[key]["offers"].sort(key=lambda row: (
            row["item"]["key"],
            row["item"]["revision"],
            row["direction"],
            row["unit_price"],
            row.get("currency", {}).get("key", ""),
            row.get("currency", {}).get("revision", ""),
            row.get("count", -1),
            row.get("sub_type", -1),
            row.get("parity_pending", False),
        ))

    path.write_text(
        json.dumps(document, ensure_ascii=False, separators=(",", ":")) + "\n",
        encoding="utf-8",
    )
    refresh(root, package)


def write_regional(root, *, check):
    project = root / "content/world/definitions"
    records = json.loads((project / "declarations.json").read_bytes())["records"]
    items = {
        row["identity"]["key"]: row["identity"]
        for row in json.loads((project / "reference.json").read_bytes())["records"]
        if row["identity"]["family"] == "Item"
    }
    additions = regional_additions(root, records)
    if not additions:
        raise ValueError("no authored regional shop additions")
    path = root / REGIONAL_TRADES
    document = json.loads(path.read_bytes())
    services = document["services"]
    offer_count = 0
    for key, shop in additions.items():
        for offer in shop["offers"]:
            if items.get(offer["item"]["key"]) != offer["item"]:
                raise ValueError(f"{key}: unresolved regional item {offer['item']}")
        if key in services:
            shop = {**shop, "offers": merge_offers(services[key]["offers"], shop["offers"])}
        if check and services.get(key) != shop:
            raise ValueError(f"{key}: generated regional shop is stale")
        services[key] = shop
        offer_count += len(additions[key]["offers"])
    if not check:
        document["services"] = dict(sorted(services.items()))
        path.write_text(json.dumps(document, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"{len(additions)} regional shops, {offer_count} additional offers")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write-regional", action="store_true")
    args = parser.parse_args()
    write_regional(ROOT, check=args.check)
