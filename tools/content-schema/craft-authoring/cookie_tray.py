"""Global's cookie tray fill. TibiaWiki, Lump of Cake Dough, revision 1013648."""


def row(item, operand, fixed, messages):
    return {
        "kind": "item_conversion",
        "identity": {"key": "oteryn:item-conversion.fill-cookie-tray", "revision": "craft-r1"},
        "recipe": {
            "input_item": item(6276),
            "target": {"kind": "carried"},
            "operands": [
                operand("USED", 6276, "CONSUME"),
                operand("TARGET", 3464, "TRANSFORM_TO", output=8020),
            ],
            "outputs": fixed(),
            "tool": "none",
            "capacity_check": True,
            "result_message": messages,
            "source": {
                "repository": "zimbadev/crystalserver",
                "revision": "201189f871d23597b82caf88fd611454a2ddefb8",
                "path": "data-global/scripts/actions/other/baking.lua",
                "sha256": "d777b7ca7bfa08f2ebb89bfd4d22e52f9df8c2b2e4e6c6e0472755d7a3604883",
                "lines": 73,
                "line_start": 35,
                "line_end": 37,
                "evidence": "OtsHypothesisOnly",
                "differences": [
                    "Global uses cake dough 6276 (TibiaWiki Lump of Cake Dough, revision 1013648). "
                    "Crystal uses bread dough 3604."
                ],
            },
        },
        "fields": [],
    }
