"""Reissue the successor8 receipt pins over the qualified Cradle arena ground."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "32de1b163a84a3388edaea0857a975ebf5a19f80"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v27.json"
PREDECESSOR_SHA = "874f0e721325f95d078452225a6645e23b6b15574f3aed38ee5f7bb2c81d61e8"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Every changed pin must replay to its frozen bytes (source_relocations).
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 28),
        packet,
        raw,
        BASE,
        "Train 5 admitted the appearance-only Cradle arena ground",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()
