"""Reissue the successor8 receipt pins after the Global client wiki re-key."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "cf1a45158f4653dfd1b9574bc7c1b30694a18cc0"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v31.json"
PREDECESSOR_SHA = "1cdcb14a5d1b5690eb2268bfcd1e5217712621e5f2e7757d4df95dd3eddef65c"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Every changed pin must replay to its frozen bytes (source_relocations).
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 32),
        packet,
        raw,
        BASE,
        "Global client re-keyed four wiki records",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()
