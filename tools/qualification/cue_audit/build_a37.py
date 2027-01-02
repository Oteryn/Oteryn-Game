"""Tables of row A37, from data of this repository; run from any directory: python3 -I build_a37.py

a37_log.tsv: every fixed quest log text with its Crystal line. The texts are the capture of
data-global/lib/core/quests.lua (crystalserver 9f5a72c6) in quest-authoring/samples/source_texts.
a37_ways.tsv: every quest object of a36.tsv that carries the player away, and where to.
"""
import json
import pathlib

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
SAMPLES = ROOT / "tools/content-schema/quest-authoring/samples"
# Farther than this is travel and not a door or a step of one room.
FAR = 25


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def crystal_line(text):
    for source in text.get("sources", []):
        if source["source"] == "crystalserver":
            return f"{source['path']}:{source['line']}"
    return None


def log_rows():
    state = read(ROOT / "content/quests/missions/quest-state.json")
    owners = {t["key"]: t["quest"] for q in state["quests"] for t in q["tracks"]}
    texts = {t["reference"]["sha256"]: t for t in read(SAMPLES / "source_texts/source_texts.json")["texts"]}
    for quest in read(SAMPLES / "questlog/quests.json")["quests"]:
        start = quest.get("start")
        if not quest["shown_in_quest_log"] or not start:
            continue
        key = quest["identity"]["key"].replace("canary:quest/", "oteryn:quest.")
        first = start["progress"].replace("canary:", "oteryn:", 1)
        for mission in quest["missions"]:
            track = mission["progress"].replace("canary:", "oteryn:", 1)
            journal = mission["journal"]
            low, high = mission["start_value"], mission["end_value"]
            if journal["kind"] == "fixed":
                stages = [{"value": v, "text_ref": journal["text_ref"]} for v in sorted({low, high})]
            else:
                stages = journal.get("stages", [{"value": low}])
            for stage in stages:
                if not low <= stage["value"] <= high:
                    continue
                found = texts.get(stage.get("text_ref", {}).get("sha256"), {})
                line = crystal_line(found)
                if "text_ref" not in stage or stage["text_ref"]["placeholders"]:
                    why = "the text holds a counter"
                elif line is None:
                    why = "no Crystal line in the capture"
                elif track not in owners or first not in owners:
                    why = "no such progress in this game"
                else:
                    why = "case"
                yield [key, first, owners.get(first, "-"), start["at_least"], mission["name"], track,
                       owners.get(track, "-"), low, high, stage["value"], line or "-", why,
                       json.dumps(found.get("text", ""), ensure_ascii=False)]


def way_rows():
    seen = set()
    for line in (HERE / "a36.tsv").read_text(encoding="utf-8").splitlines()[1:]:
        _, _, key, _, trigger, at, _, _, crystal, status, expected = line.split("\t")
        if status != "case" or key == "-":
            continue
        end = json.loads(expected)["end"]
        if not end or end[0] == 0:
            continue
        x, y, z = map(int, at.split(","))
        if max(abs(x - end[0]), abs(y - end[1])) <= FAR and abs(z - end[2]) <= 1:
            continue
        row = (key, trigger, at, ",".join(map(str, end)), crystal)
        if row not in seen:
            seen.add(row)
            yield row


def write(name, head, rows):
    rows = list(rows)
    lines = ["\t".join(map(str, row)) for row in [head, *rows]]
    (HERE / name).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(name, len(rows))
    return rows


if __name__ == "__main__":
    log = write("a37_log.tsv", ["quest", "start_track", "start_owner", "at_least", "mission", "track",
                                "owner", "low", "high", "value", "crystal", "status", "text"], log_rows())
    for why in sorted({row[11] for row in log}):
        print(why, sum(row[11] == why for row in log))
    write("a37_ways.tsv", ["key", "trigger", "position", "landing", "crystal"], way_rows())
