"""Reissue the successor8 admission headers from the qualified ITEMCAP provider."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "9b195d09714e5ca8b142a929013328726f932d2b"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v26.json"
PREDECESSOR_SHA = "5db0ea6b4a0c086888527fa84e664ec3bd6512d91f4e88e114fd3af07cec3952"
ITEMCAP_REPORT = "docs/agents/evidence/ITEMCAP-2026-12-03-outcomes.json"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    _, _, bindings, _, _, definitions, _ = successor.context.current_inputs(root)
    outcomes = json.loads((root / ITEMCAP_REPORT).read_bytes())["outcomes"]
    pin = json.loads((root / "content/spells.manifest.json").read_bytes())[
        "item_profiles"
    ]
    profiles = json.loads(
        successor.base.checked(root, "content/" + pin["path"], pin["sha256"])
    )["records"]
    native = {row["production_definition"]["production_key"]: row for row in profiles}
    headers = {}
    for row in packet["selected_native_definitions"]:
        key = row["item_key"]
        current = definitions[key]
        previous = row["definition"]
        profile = native[key]
        admission = profile["admission"]
        header = {field: current[field] for field in successor.HEADER_KEYS}
        if (
            outcomes[key] != "admitted"
            or bindings[key] != profile["production_binding"]
            or current["identity"] != previous["identity"]
            or current["identity"] != profile["production_binding"]["target"]
            or current["semantics"]["stack"] != profile["semantics"]["stack"]
            or header["kind"] != previous["kind"]
            or header["client_projection"] != previous["client_projection"]
            or header["materializable"] is not True
            or admission["materializable"] is not True
            or header["stack_class"] != "NonStackable"
            or admission["stack_class"] != header["stack_class"]
        ):
            raise ValueError(
                f"successor8 ITEMCAP admission has not been qualified: {key}"
            )
        headers[key] = header
    packet["current_admission_headers"] = headers
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 27),
        packet,
        raw,
        BASE,
        "ITEMCAP admitted the eight Reference Items as non-stackable",
        receipts.HERE + Path(__file__).name,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()
