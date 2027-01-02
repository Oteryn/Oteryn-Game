"""Reissue the successor8 receipt pins over the qualified Item capacity promotion."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "810d2cb9878a05ad1eea9de1904350c8c152da65"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v30.json"
PREDECESSOR_SHA = "b3fbdfdef03ca5f4bcf481ce4e410bdeac7e711ee54a45084529acd1f6948572"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Every changed pin must replay to its frozen bytes (source_relocations).
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 31),
        packet,
        raw,
        BASE,
        "Item 49160 gained a source binding and left the capacity holds",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()
