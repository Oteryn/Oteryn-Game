"""Crystal's ordered Roshamuul bucket conversions."""
REVISION = "201189f871d23597b82caf88fd611454a2ddefb8"
SOURCES = {
    "mixture": (21, "71951cd4e67cf0ceedbe90dc218d6159eaefc59d374b0265bfdee40af951edc2"),
    "mortar": (15, "06df8b396370395c7d52cee142d85a117fdfebafbed50cf2c1f84c89b6fe237c"),
}


def rows(item, operand, fixed, messages):
    for name, used, target, result, fluid in (
        ("mixture", 20053, 20054, 20169, None),
        ("mixture-reverse", 20054, 20053, 20169, None),
        ("mortar", 20169, 2873, 20170, 1),
    ):
        script = "mortar" if fluid else "mixture"
        lines, digest = SOURCES[script]
        yield {
            "kind": "item_conversion",
            "identity": {"key": f"oteryn:item-conversion.roshamuul-{name}", "revision": "craft-r1"},
            "recipe": {
                "input_item": item(used),
                "target": {"kind": "carried"},
                "operands": [
                    operand("USED", used, "TRANSFORM_TO", output=2873),
                    operand("TARGET", target, "TRANSFORM_TO", sub_type=fluid, output=result),
                ],
                "outputs": fixed(),
                "tool": "none",
                "capacity_check": True,
                "result_message": messages,
                "source": {
                    "repository": "zimbadev/crystalserver",
                    "revision": REVISION,
                    "path": f"data-global/scripts/quests/roshamuul_quest/actions_{script}.lua",
                    "sha256": digest,
                    "lines": lines,
                    "line_start": 1,
                    "line_end": lines,
                    "evidence": "OtsHypothesisOnly",
                    "differences": [],
                },
            },
            "fields": [],
        }
