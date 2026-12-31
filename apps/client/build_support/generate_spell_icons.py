"""Generate the action-bar icon table from the pinned OTClient spell index.

Pass a local copy of modules/gamelib/spells.lua from the revision below.
The repository's OTClient parity audit cites this revision, and its
data/images/game/spells/spell-icons-32x32.png matches the installer PNG byte for byte.
"""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import struct

CLIENT = Path(__file__).resolve().parents[1]
ROOT = CLIENT.parents[1]
REVISION = "245549611949c294a6b307604dfb69ffa9037936"
INDEX_SHA = "292c5754a6917ad20e67f16450056acfa8a9491ae973a4542189ceb0b6aff484"
SHEET_SHA = "1b648d30278633f85c9a5a15814965ab030dd6ed187bd63d2dee1b0be34daa0d"
INDEX = f"opentibiabr/otclient@{REVISION}:modules/gamelib/spells.lua"
CAPTURES = "tools/content-schema/spell-authoring/samples/client-reference-catalogue-2026-10-09.jsonl"
SPELL = re.compile(
    r"\bid\s*=\s*(\d+), name = (.*?), words = '([^']*)', type = '[^']*',.*?clientId = (\d+)"
)
RUNE = re.compile(r"\s*\[(\d+)\] = \{id = (\d+), group = \d+, name = '([^']*)'")


def verified_bytes(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"{path} differs from the pinned source")
    return data


def generate(index_path):
    source = verified_bytes(index_path, INDEX_SHA).decode()
    sheet = verified_bytes(
        CLIENT / "installer/ui-assets/images/game/spells/spell-icons-32x32.png", SHEET_SHA
    )
    width, height = struct.unpack(">II", sheet[16:24])
    if height != 32 or width % 32:
        raise ValueError("expected one row of 32px spell cells")

    spoken = {}
    by_id = {}
    rune_index = {}
    cell_uses = Counter()
    for line_num, line in enumerate(source.splitlines(), 1):
        if match := SPELL.search(line):
            spell_id, quoted_name, words, cell = match.groups()
            name = quoted_name[1:-1].lower()
            cell = int(cell)
            description = (name, words.lower())
            if description in spoken:
                raise ValueError(f"duplicate source spell at line {line_num}: {description}")
            spoken[description] = (cell, line_num)
            by_id.setdefault(int(spell_id), []).append(description)
            cell_uses[cell] += 1
        if match := RUNE.match(line):
            item, spell_id, name = match.groups()
            rune_index[int(item)] = (int(spell_id), name.lower(), line_num)

    evidence = {}
    for line_num, line in enumerate((ROOT / CAPTURES).read_text().splitlines(), 1):
        row = json.loads(line)
        if row["capture_identity_status"] == "CAPTURE_IDENTITY_LINKED":
            description = (row["name"], row["words"], row["reference_spell_id"])
            evidence[row["identity_key"], row["carrier"], description] = line_num

    catalog = json.loads((ROOT / "content/abilities/definitions/player-spells.json").read_text())
    mapped_spoken = {}
    mapped_runes = {}
    unmapped = []
    for bundle in catalog["bundles"]:
        spell = bundle["bundle"]["spell"]
        key = spell["identity"]["key"]
        name = spell["name"].lower()
        description = (spell["name"], spell.get("words"), spell.get("reference_spell_id"))
        capture_line = evidence.get((key, spell["carrier"], description))
        rune_line = None
        corroborated_alias = False
        if spell["carrier"] == "rune":
            item_key = spell["rune"]["item"]["key"]
            item = int(item_key.removeprefix("candidate:item/").removeprefix("oteryn:item.tibia.i"))
            spell_id, source_name, rune_line = rune_index.get(item, (None, None, None))
            candidates = by_id.get(spell_id, [])
            match = (
                spoken[candidates[0]] if len(candidates) == 1 and source_name == name else None
            )
        else:
            words = spell["words"].lower()
            match = spoken.get((name, words))
            if match is None and capture_line:
                spell_id = spell.get("reference_spell_id")
                # Allow a changed name or incantation when the capture
                # independently identifies the catalogue spell.
                candidates = by_id.get(spell_id, [])
                if len(candidates) == 1:
                    source_name, source_words = candidates[0]
                    if name == source_name or words == source_words:
                        match = spoken[source_name, source_words]
                        corroborated_alias = True

        # Some donor rows reuse another spell's cell. Require independent
        # capture evidence for the identity in those cases. The capture uses
        # a different atlas, so its coordinates are never used here.
        if (
            match is None
            or match[0] >= width // 32
            or (cell_uses[match[0]] > 1 and not capture_line)
        ):
            unmapped.append((key, spell["carrier"], spell["name"]))
            continue

        cell, index_line = match
        citation = f"spells.lua:{index_line}"
        if rune_line:
            citation += f", spells.lua:{rune_line}"
        if cell_uses[cell] > 1 or corroborated_alias:
            citation += f", client-reference-catalogue-2026-10-09.jsonl:{capture_line}"
        if rune_line:
            if item in mapped_runes:
                raise ValueError(f"duplicate catalogue rune item: {item}")
            mapped_runes[item] = (cell, citation, key)
        else:
            if (name, words) in mapped_spoken:
                raise ValueError(f"duplicate catalogue spell: {key}")
            mapped_spoken[name, words] = (cell, citation, key)

    lines = [
        "// Generated by build_support/generate_spell_icons.py.",
        f"// Source: {INDEX}",
        f"// Capture corroboration: {CAPTURES}",
        "",
        "#[cfg(test)]",
        "pub(super) const SHEET_SHA256: &str =",
        f'    "{SHEET_SHA}";',
        "",
        "pub(super) fn spoken_cell(name: &str, words: &str) -> Option<u8> {",
        "    Some(match (name, words) {",
    ]
    for (name, words), (cell, source_path, key) in sorted(mapped_spoken.items()):
        lines += [
            f"        // {key} — {source_path}",
            f"        ({json.dumps(name)}, {json.dumps(words)}) => {cell},",
        ]
    lines += [
        "        _ => return None,",
        "    })",
        "}",
        "",
        "pub(super) fn rune_cell(item: u32) -> Option<u8> {",
        "    Some(match item {",
    ]
    for item, (cell, source_path, key) in sorted(mapped_runes.items()):
        lines += [f"        // {key} — {source_path}", f"        {item} => {cell},"]
    lines += [
        "        _ => return None,",
        "    })",
        "}",
        "",
        "#[cfg(test)]",
        "pub(super) const UNMAPPED: &[(&str, &str)] = &[",
    ]
    for key, carrier, name in sorted(unmapped):
        lines += [f"    // {name}", f"    ({json.dumps(key)}, {json.dumps(carrier)}),"]
    lines += ["];", ""]
    print(f"{len(mapped_spoken) + len(mapped_runes)}/{len(catalog['bundles'])} mapped")
    for _, carrier, name in unmapped:
        print(f"{carrier}: {name}")
    return "\n".join(lines)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("spell_index", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    output = ROOT / "crates/client-play/src/spell/icon_cells.rs"
    generated = generate(args.spell_index)
    if args.check:
        if output.read_text() != generated:
            raise SystemExit(f"{output} is out of date")
    else:
        output.parent.mkdir(exist_ok=True)
        output.write_text(generated)
