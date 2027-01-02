"""Rows, evidence and readers shared by every area of the Crystal comparison.

A row is one difference: kind, key, field, ours, Crystal, our file, Crystal file:line, class, reason.

Class rule:
- deliberate: a decision record states exactly the value we have. The record is named in the reason.
- gap:        Crystal has it and we do not (missing, held back or empty).
- unclear:    both have a value, they differ and no record states ours; or only we have it.
"""
import collections
import functools
import json
import re
import unicodedata
import xml.etree.ElementTree as ET
from fractions import Fraction

COLUMNS = ("kind", "key", "field", "ours", "crystal", "our_file", "crystal_file", "class", "reason")
Row = collections.namedtuple("Row", [*COLUMNS[:7], "grade", "reason"])
REGISTER = "docs/architecture/OTERYN_GLOBAL_DEVIATIONS.md (source order: tibia.com, TibiaWiki, Crystal)"
MONSTER_RULES = "docs/architecture/OTERYN_MONSTER_AUTHORING_SCHEMA_V1.md"


def slug(name):
    text = unicodedata.normalize("NFKD", str(name)).encode("ascii", "ignore").decode().lower()
    return re.sub(r"[^a-z0-9]+", "_", text).strip("_")


def show(value):
    if value is None:
        return "-"
    if isinstance(value, bool):
        return str(value).lower()
    if isinstance(value, Fraction):
        value = float(value)
    if isinstance(value, float):
        return f"{value:.6g}"
    if isinstance(value, (list, tuple, set, frozenset)):
        return "; ".join(show(v) for v in (sorted(value, key=str) if isinstance(value, (set, frozenset)) else value)) or "-"
    return " ".join(str(value).split())


def write(path, rows):
    with path.open("w", encoding="utf-8") as out:
        out.write("\t".join(COLUMNS) + "\n")
        for row in rows:
            out.write("\t".join(show(value) for value in row) + "\n")


@functools.lru_cache(maxsize=None)
def load(path):
    return json.loads(path.read_bytes())


def fresh(path):
    """A large document that only one caller needs; it is not kept in memory."""
    return json.loads(path.read_bytes())


def records(directory, prefix):
    for path in sorted(directory.glob(prefix + "-[0-9]*.json")):
        for record in fresh(path)["records"]:
            yield path, record


def item_id(reference):
    """The Tibia item id of an item reference or key, else None."""
    key = reference.get("key") if isinstance(reference, dict) else reference
    match = re.search(r"(?:(?:item|world-object)\.tibia\.i|item/)(\d+)$", key or "")
    if match:
        return int(match[1])
    return {"oteryn:item.currency.gold_coin": 3031}.get(key)


def ratio(value):
    return None if value is None else Fraction(value["numerator"], value["denominator"])


class Items:
    """Crystal's items.xml: id -> (name, attributes, line)."""

    def __init__(self, path):
        self.by_id, self.by_name = {}, collections.defaultdict(list)
        parser = ET.XMLPullParser(("start", "end"))
        current = None
        for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(True), 1):
            parser.feed(line)
            for event, node in parser.read_events():
                if node.tag != "item":
                    continue
                if event == "start":
                    current = number
                    continue
                first = int(node.get("id") or node.get("fromid"))
                last = int(node.get("id") or node.get("toid"))
                for key in range(first, last + 1):
                    self.by_id[key] = (node, current)
                    if node.get("name"):
                        self.by_name[node.get("name").lower()].append(key)
                if event == "end":
                    current = number

    def name(self, key):
        found = self.by_id.get(key)
        return found[0].get("name") if found else None

    def label(self, key):
        return f"{self.name(key) or '?'} ({key})"

    def ids(self, name):
        return self.by_name.get(str(name).lower(), [])


class Evidence:
    """Values that a decision record states: (key, field) -> [(value, reason)]."""

    def __init__(self):
        self.known = collections.defaultdict(list)

    def add(self, key, field, value, reason):
        self.known[key, field].append((value, reason))

    def reason(self, key, field, ours):
        for value, reason in self.known.get((key, field), ()):
            if value == ours:
                return reason
        return None


class Report:
    """Collects the differences of one area."""

    def __init__(self, evidence=None):
        self.rows, self.evidence, self.compared = [], evidence or Evidence(), collections.Counter()

    def compare(self, kind, key, field, ours, crystal, our_file, crystal_file, label=None, note=""):
        """One fact. `label` is the field as printed when it differs from the evidence field."""
        self.compared[kind, field] += 1
        if ours == crystal:
            return True
        reason = self.evidence.reason(key, field, ours)
        if reason:
            grade = "deliberate"
        elif missing(ours) and not missing(crystal):
            grade, reason = "gap", note or "we have no value"
        else:
            grade, reason = "unclear", note or "no record states our value"
        self.add(kind, key, label or field, ours, crystal, our_file, crystal_file, grade, reason)
        return False

    def add(self, kind, key, field, ours, crystal, our_file, crystal_file, grade, reason):
        self.rows.append(Row(kind, key, field, ours, crystal, our_file, crystal_file, grade, reason))


def missing(value):
    return value is None or isinstance(value, (list, tuple, set, frozenset, str)) and not value
