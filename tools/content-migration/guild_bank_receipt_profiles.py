"""Add the read-only text profile to the existing native Guild Bank papers."""

import json

KEYS = {"oteryn:item.tibia.i21932", "oteryn:item.tibia.i21933"}


def apply(generated, profile_path, canonical):
    profiles = json.loads(generated[profile_path])
    found = set()
    for record in profiles["records"]:
        key = record["production_definition"]["production_key"]
        if key in KEYS:
            record["semantics"]["readable_writeable"] = {
                "state": "KNOWN",
                "value": {
                    "readable": {"state": "KNOWN", "value": True},
                    "writeable": {"state": "UNKNOWN"},
                    "distance_read": {"state": "UNKNOWN"},
                    "max_text_length": {"state": "UNKNOWN"},
                    "write_once_target": {"state": "UNKNOWN"},
                },
            }
            found.add(key)
    if found != KEYS:
        raise ValueError("Guild Bank receipt definitions are incomplete")
    generated[profile_path] = canonical(profiles)
