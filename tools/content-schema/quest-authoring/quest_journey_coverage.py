"""Generate the W15d catalogue census from the Quest definition index."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[3]
CONTENT = Path("content/quests")
TESTS = Path("crates/gameplay/dispatch/src/gameplay_transport/postgres_tests")
MANIFEST = Path("docs/reference/quest-journey-coverage.md")
EVIDENCE = Path(__file__).with_name("quest-journey-evidence.tsv")
JOURNEYS = Path("tools/content-schema/quest-authoring/journeys")


def catalog(root):
    definitions = root / CONTENT / "definitions"
    index = json.loads((definitions / "index.json").read_bytes())
    shards = {root / path for path in index["shards"]}
    if shards != set(definitions.glob("quests-*.json")):
        raise ValueError("Quest definition index and shard files disagree")

    quests = {}
    for shard in sorted(shards):
        document = json.loads(shard.read_bytes())
        if document["family"] != "Quest":
            raise ValueError(f"Wrong family in {shard}")
        for row in document["records"]:
            quest = row["definition"]
            key = quest["identity"]["key"]
            if key in quests:
                raise ValueError(f"Duplicate quest {key}")
            quests[key] = quest
    if len(quests) != index["record_count"]:
        raise ValueError("Quest definition index record count is stale")
    return quests


def quest_references(value):
    if isinstance(value, dict):
        key = value.get("quest")
        if isinstance(key, str) and key.startswith("oteryn:quest."):
            yield key
        for child in value.values():
            yield from quest_references(child)
    elif isinstance(value, list):
        for child in value:
            yield from quest_references(child)


def unindexed_references(root, documents, quests):
    references = defaultdict(list)
    for path in documents:
        relative = path.relative_to(root)
        if relative.parent == CONTENT / "definitions":
            continue
        keys = set(quest_references(json.loads(path.read_bytes())))
        for key in keys.difference(quests):
            references[key].append(relative)
    return references


def evidence(root, known_keys):
    entries = {}
    for row in EVIDENCE.read_text().splitlines()[1:]:
        suffix, status, reference, scope = row.split("\t")
        key = f"oteryn:quest.{suffix}"
        if key not in known_keys or key in entries:
            raise ValueError(f"Unknown or duplicate coverage entry for {key}")
        if status not in {"Journey", "Slice", "Other lane"} or not scope:
            raise ValueError(f"Invalid coverage status or scope for {key}")
        *modules, function = reference.split("::")
        if not modules or any(not re.fullmatch(r"[a-z][a-z0-9_]*", mod) for mod in modules):
            raise ValueError(f"Expected a path under an auto-mounted module, got {reference}")
        for depth, child in enumerate(modules[1:], 1):
            parent = TESTS.joinpath(*modules[:depth]).with_suffix(".rs")
            if not re.search(rf"(?m)^(?:pub(?:\([^\n]*\))? )?mod {child};", (root / parent).read_text()):
                raise ValueError(f"{parent} does not mount {child}")
        path = TESTS.joinpath(*modules).with_suffix(".rs")
        source = (root / path).read_text()
        pattern = rf"(?m)^#\[test\]\s*\n(?:#\[(?!ignore\b)[^\n]+\]\s*\n)*fn {re.escape(function)}\("
        declaration = re.search(pattern, source)
        if not declaration:
            raise ValueError(f"{reference} is missing a test declaration")
        line = source.count("\n", 0, declaration.end()) + 1
        entries[key] = (status, f"[`{reference}`](../../{path}#L{line})", scope)
    for path in sorted((root / JOURNEYS).glob("*.json")):
        document = json.loads(path.read_bytes())
        key, scope = document["quest"], document["scope"]
        if key not in known_keys or key in entries:
            raise ValueError(f"Unknown or duplicate coverage entry for {key} in {path.name}")
        status = {"journey": "Journey", "slice": "Slice"}[document["coverage"]]
        entries[key] = (status, f"[`{path.name}`](../../{JOURNEYS}/{path.name})", scope)
    return entries


def missing(quest):
    readiness = quest["readiness"]
    if readiness == "waiting_native_bindings":
        return "Definition awaits native bindings and has no catalogued journey case."
    if readiness == "waiting_data":
        return "Definition carries source data holds and has no catalogued journey case."
    if quest["kind"] == "reward_only":
        return "No catalogued journey from reward access to the chosen claim."
    return "No catalogued entry-to-finish case linked to this definition."


def render(root=ROOT):
    quests = catalog(root)
    documents = sorted((root / CONTENT).rglob("*.json"))
    references = unindexed_references(root, documents, quests)
    entries = evidence(root, quests.keys() | references.keys())
    counts = Counter(entries[key][0] if key in entries else "Unmapped" for key in quests)
    lines = [
        "# Quest journey coverage",
        "",
        "Generated by `python3 tools/content-schema/quest-authoring/quest_journey_coverage.py`.",
        "",
        f"The {len(documents)} JSON documents under `content/quests` include {len(quests)}",
        "indexed Quest definitions. The other documents include mission, reward,",
        "placement and callback inputs. Rows follow the canonical Quest keys.",
        "",
        f"Server evidence covers {counts['Journey']} selected journeys, {counts['Slice']}",
        f"slices and {counts['Other lane']} quests assigned to other lanes.",
        f"The remaining {counts['Unmapped']} definitions have no linked server evidence in this census.",
        "A source hold describes definition data and may coexist with an admitted",
        "Oteryn route. Unmapped rows can have implementation or component tests.",
        "This census records test scope from source. PostgreSQL execution and",
        "native-client journey coverage require separate evidence. The existing",
        "[native-client Quest Log tests](../../crates/client-play/src/features/0016-quest-log/tests/play.rs)",
        "exercise journal behavior.",
        "",
        "The [Summer 2026 Radiant run](../../"
        f"{TESTS}/summer_radiant_full_run.rs) belongs to its event lane, outside",
        "the indexed Quest definitions.",
        "",
        "| Quest key | Name | Server coverage | Test | Scope or gap |",
        "| --- | --- | --- | --- | --- |",
    ]
    for key, quest in sorted(quests.items()):
        status, reference, scope = entries.get(key, ("Unmapped", "", missing(quest)))
        title = quest["display_name"].replace("|", r"\|")
        lines.append(f"| `{key}` | {title} | {status} | {reference} | {scope} |")
    lines.extend([
        "",
        "## Quest references outside the definition index",
        "",
        "Callback and helper keys can carry quest state independently of the indexed",
        "definitions. These references have their own coverage notes.",
        "",
        "| Quest key | Content input | Coverage | Test | Scope or gap |",
        "| --- | --- | --- | --- | --- |",
    ])
    for key, paths in sorted(references.items()):
        inputs = ", ".join(f"[{path.name}](../../{path})" for path in paths)
        status, test, scope = entries.get(
            key, ("Unmapped", "", "No separate journey is mapped to this key.")
        )
        lines.append(f"| `{key}` | {inputs} | {status} | {test} | {scope} |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    path = ROOT / MANIFEST
    expected = render()
    if args.check:
        if not path.is_file() or path.read_text() != expected:
            parser.exit(1, f"{MANIFEST} is stale. Run {Path(__file__).name} to regenerate.\n")
    else:
        path.write_text(expected)


if __name__ == "__main__":
    main()
