"""Export compact S-5 artifacts for a Game Store scope."""

import argparse
import hashlib
import json
from pathlib import Path

from jsonschema import Draft202012Validator


FIXTURES = Path(__file__).resolve().parent
MAX_BYTES = 16 * 1024 * 1024


def compact(document):
    return json.dumps(document, ensure_ascii=False, separators=(",", ":")).encode()


def load_schema(path):
    return json.loads(path.read_bytes())


def semantic_checks(document):
    offers = document["offers"]
    return (
        len({offer["offer_key"] for offer in offers}) == len(offers)
        and all(int(offer["unit_price"]) <= 2**63 - 1 for offer in offers)
        and all(
            max(int(unit["product_version"]), int(unit["grant_revision"])) <= 2**64 - 1
            for offer in offers
            for unit in offer["units"]
        )
    )


def check_order(document, schema):
    if isinstance(document, dict):
        if list(document) != schema["required"]:
            raise ValueError("Noncanonical S-5 member order")
        for key, value in document.items():
            check_order(value, schema["properties"][key])
    elif isinstance(document, list):
        for row in document:
            check_order(row, schema["items"])
    elif schema.get("type") == "integer" and type(document) is not int:
        raise ValueError("Expected integer S-5 member")


def paired_price_lists(v1_bytes, *, prey_purchasable=False):
    """Keep the original v1 bytes and add the Prey offers to the v2 artifact."""
    if len(v1_bytes) > MAX_BYTES or b"\\" in v1_bytes:
        raise ValueError("Invalid S-5 size or escaped content")
    v1 = json.loads(v1_bytes)
    schema_v1 = load_schema(FIXTURES.with_name("store-price-list-v1") / "price-list.schema.json")
    Draft202012Validator(schema_v1).validate(v1)
    check_order(v1, schema_v1)
    if type(v1["contract_version"]) is not int or compact(v1) != v1_bytes or not semantic_checks(v1):
        raise ValueError("Expected canonical S-5 v1 input")

    schema_v2 = load_schema(FIXTURES / "price-list.schema.json")
    prey = []
    for binding in schema_v2["$defs"].values():
        fields = binding["properties"]
        prey.append({
            "offer_key": fields["offer_key"]["const"],
            "currency": "COINS",
            "unit_price": fields["unit_price"]["const"],
            "max_quantity": 1,
            "purchasable": prey_purchasable,
            "units": fields["units"]["const"],
        })
    v2 = {"contract_version": 2, "offers": v1["offers"] + prey}
    Draft202012Validator(schema_v2).validate(v2)
    check_order(v2, schema_v2)
    v2_bytes = compact(v2)
    if len(v2_bytes) > MAX_BYTES or not semantic_checks(v2):
        raise ValueError("S-5 v2 pair exceeds bounds or duplicates a Prey offer")
    return v1_bytes, v2_bytes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("v1_catalogue", type=Path)
    parser.add_argument("output_directory", type=Path)
    parser.add_argument("--prey-purchasable", action="store_true")
    args = parser.parse_args()

    with args.v1_catalogue.open("rb") as source:
        artifacts = paired_price_lists(
            source.read(MAX_BYTES + 1), prey_purchasable=args.prey_purchasable,
        )
    args.output_directory.mkdir()
    for version, raw in enumerate(artifacts, start=1):
        path = args.output_directory / f"store-price-list-v{version}.json"
        path.write_bytes(raw)
        print(f"{hashlib.sha256(raw).hexdigest()}  {path}")


if __name__ == "__main__":
    main()
