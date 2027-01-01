"""Reissue the successor8 receipt pins after qualifying quest route terrain."""

import json
from pathlib import Path

import lower_wiki_stack_default_successor8_packet as successor
import refresh_spkg2_qualification_receipts as receipts
from refresh_blood_vestibule_qualification_receipt import rebuild_promotion

BASE = "5a4f03f1099511a80f13193e1666f9bb3a1f94c9"
PREDECESSOR = "docs/agents/evidence/OTV2-20261003-item-stack-default-successor8-current-parent-receipt-v32.json"
PREDECESSOR_SHA = "515c54803cd9e809f0934103f3a6222ae39fbe9df6eb69547ca246a39c708ab0"


def main():
    root = successor.ROOT
    raw = successor.base.checked(root, PREDECESSOR, PREDECESSOR_SHA)
    packet = json.loads(raw)
    # Validate reviewed input changes against the existing receipt policy.
    receipts.refresh_list(root, packet["source_dependency_pins"])
    receipts.write_successor(
        root,
        (successor.__name__, "RECEIPT", PREDECESSOR, PREDECESSOR_SHA, 33),
        packet,
        raw,
        BASE,
        "Quest route ground and border extend the verified world owner inputs",
        receipts.HERE + Path(__file__).name,
        regenerate_owned_successor=True,
    )
    rebuild_promotion()


if __name__ == "__main__":
    main()
