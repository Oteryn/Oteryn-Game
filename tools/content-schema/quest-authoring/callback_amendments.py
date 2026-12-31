"""Recorded field corrections of generated quest callback documents.

`content/quests/authoring/callback-amendments.json` holds the facts which were corrected
after a generator's donor data was read. Each document names its lists, and each row names
its key with the fields to `set` and `unset`, the `sources` it gains (at their position) or loses, or the whole
new `row` with the key it follows.
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
AMENDMENTS = "content/quests/authoring/callback-amendments.json"


OFFER_FIELDS = ("npc", "keywords", "topic", "next_topic", "storage", "requires")


def row_key(row):
    """Offers carry no key: their speaker, keywords, topic and guards identify them."""
    if "key" in row:
        return row["key"]
    return json.dumps([row.get(field) for field in OFFER_FIELDS])


def amend_row(target, amendment):
    fields = {}
    changed = amendment.get("set", {})
    for name in amendment.get("unset", []):
        if name not in target:
            raise ValueError("callback amendment field: " + name)
    for name, value in target.items():
        if name in amendment.get("unset", []):
            continue
        fields[name] = changed.get(name, value)
    for name, value in changed.items():
        fields.setdefault(name, value)
    if "drop_sources" in amendment or "add_sources" in amendment:
        dropped = amendment.get("drop_sources", [])
        if not set(dropped) <= set(fields["sources"]):
            raise ValueError("callback amendment sources: " + amendment["key"])
        sources = [source for source in fields["sources"] if source not in dropped]
        for addition in amendment.get("add_sources", []):
            sources.insert(addition["position"], addition["source"])
        fields["sources"] = sources
    return fields


def recorded(root=ROOT):
    return json.loads((Path(root) / AMENDMENTS).read_text("utf-8"))["documents"]


def recorded_paths(root=ROOT):
    return list(recorded(root))


def amend(path, document, root=ROOT):
    """Return the document with its recorded amendments applied."""
    recorded_document = recorded(root).get(path)
    if recorded_document is None:
        return document
    document = {**document, **recorded_document.get("set", {})}
    for name, amendments in recorded_document.get("lists", {}).items():
        rows = list(document[name])
        for amendment in amendments:
            keys = [row_key(row) for row in rows]
            if "row" in amendment:
                if row_key(amendment["row"]) in keys:
                    raise ValueError(
                        "callback amendment row: " + row_key(amendment["row"])
                    )
                after = amendment["after"]
                rows.insert(
                    0 if after is None else keys.index(after) + 1, amendment["row"]
                )
            else:
                position = keys.index(amendment["key"])
                rows[position] = amend_row(rows[position], amendment)
        document[name] = rows
    return document
