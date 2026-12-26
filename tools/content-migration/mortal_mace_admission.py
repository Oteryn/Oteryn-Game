"""Replay the Global mortal mace correction over the sealed legacy definition."""

import json

PACKET = "tools/content-schema/native-gameplay/mortal-mace-skill-correction.json"


def load(root):
    return json.loads((root / PACKET).read_bytes())


def apply(definition, capture, correction):
    if definition["identity"]["key"] != correction["item"]:
        return
    if "Skill Boost" in capture["basic"]:
        raise ValueError("Mortal mace Global skill correction is stale")
    modifiers = definition["semantics"]["skill_modifiers"]["value"]["modifiers"][
        "value"
    ]
    modifiers[:] = [
        modifier
        for modifier in modifiers
        if modifier["kind"] != correction["remove_modifier"]
    ]
