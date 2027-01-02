#!/usr/bin/env python3
"""Let the registries that name source files by path or path:line follow code that moved.

    move_registry_paths.py --base REV [--map MOVES.tsv] [--write]

MOVES.tsv has one move per line, `old path<TAB>new path`. A file that was split has one line per
new file. A file without a line stays where it is; its lines may still have shifted.

The old text comes from REV, the new text from the working tree. An entry follows the same code:
the same line in the same function, at the same place among equal lines. An entry whose code
changed, is gone or stands at two places is an error, and then nothing is written. The tool never
adds an entry, and it never looks for new findings: that stays the work of each check.

Without --write it only says what it would change. Exit code 1 means errors.
"""

import argparse
import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path, PurePosixPath

CHECK = "tools/architecture-check"
PARITY = "tools/qualification/parity"
DISPATCH = "crates/gameplay/dispatch"
POSTGRES_TESTS = f"{DISPATCH}/src/gameplay_transport/postgres_tests"

BASELINES = (f"{CHECK}/logging-eprintln-baseline.json", f"{CHECK}/logging-raw-spawn-baseline.json")
# What makes a line an entry of a baseline. The ratchet compares only counts, so the line of an
# old entry may name other code by now; such an entry is refused, not guessed.
BASELINE_CODE = (r"\be?print(ln)?!\(", r"\bspawn(_blocking)?\(|thread::Builder::new\(")
DETECTORS = ("formulas", "refusal", "sql_reads", "ui")
INVENTORY = f"{PARITY}/allowlist-inventory.tsv"
INVENTORY_DIGEST = f"{CHECK}/src/qualification/mod.rs"
LIVENESS_TSV = (f"{POSTGRES_TESTS}/support/worker_liveness_allowlist.tsv",
                f"{POSTGRES_TESTS}/support/worker_liveness_coverage_allowlist.tsv")
LIVENESS_INVENTORY = f"{POSTGRES_TESTS}/worker_liveness_inventory.rs"
SEALED = "apps/game-server/tests/sealed_impl_allowlist.txt"

# Registries that name a whole file, in a string literal. A trailing "*" means a directory of JSON.
PATH_LITERALS = (
    f"{CHECK}/src/lib.rs",
    f"{PARITY}/registry.toml",
    "apps/game-server/tests/integration_rest/spell_lane_key33_pin.rs",
    "crates/gameplay/durability/src/durability/db/serial_sites_tests.rs",
    "docs/contracts/resource-limits/entries/*",
    LIVENESS_INVENTORY,
)
# Registries of the dispatch packages that name a file by its path below `src`; the second one
# leaves out `gameplay_transport/` and may put `dispatch/` before the rest.
BELOW_SRC = f"{DISPATCH}/src/gameplay_transport/bundle_gates_tests.rs"
BELOW_TRANSPORT = f"{DISPATCH}/src/gameplay_transport/item_writer_contract_tests.rs"
# Where a path that no registry above holds is reported, for a person to follow.
MENTIONS = ("apps", "crates", "docs/contracts", "tools", ".github", ".claude", ".codex")


class Refused(Exception):
    """An entry that this tool must not follow."""


def blank_literals(source):
    """The source with comments, strings and characters blanked; lines and columns stay."""
    pattern = re.compile(
        r'//[^\n]*|/\*.*?\*/|\bb?r(#*)".*?"\1|b?"(?:\\.|[^"\\])*"'
        r"|b?'(?:\\(?:x..|u\{[^}]*\}|.)|[^'\\\n])'", re.S)
    return pattern.sub(lambda match: re.sub(r"[^\n]", " ", match[0]), source)


def plain(line):
    """A line without what a move changes: indentation and visibility."""
    line = line.strip()
    code, kept, at = blank_literals(line), [], 0
    for word in re.finditer(r"\bpub(\([^)]*\))?\s+", code):
        kept.append(line[at:word.start()])
        at = word.end()
    return "".join(kept) + line[at:]


class Source:
    """The functions of one file and the place of every line in them."""

    def __init__(self, text):
        self.lines = text.split("\n")
        self.owner = [None] * (len(self.lines) + 1)  # the innermost function of each line
        self.functions = []  # (name, first line, last line), lines from 1
        code = blank_literals(text)
        stack, pending, line = [], None, 1
        for token in re.finditer(r"\n|\bfn\s+(\w+)|[{};]|[(\[]|[)\]]", code):
            text_ = token[0]
            if text_ == "\n":
                line += 1
            elif token[1]:
                pending = [token[1], line, 0]
                line += text_.count("\n")
            elif text_ in "([":
                if pending:
                    pending[2] += 1
            elif text_ in ")]":
                if pending:
                    pending[2] -= 1
            elif text_ == ";":
                if pending and pending[2] <= 0:
                    pending = None  # a declaration without a body
            elif text_ == "{":
                stack.append(pending if pending and pending[2] <= 0 else None)
                if stack[-1]:
                    pending = None
            elif stack and (function := stack.pop()):
                self.functions.append((function[0], function[1], line))
        # An inner function ends first, so the first owner that is set is the innermost one.
        for index, (_, first, last) in enumerate(self.functions):
            for number in range(first, last + 1):
                if self.owner[number] is None:
                    self.owner[number] = index

    def body(self, index):
        _, first, last = self.functions[index]
        return [plain(line) for line in self.lines[first - 1:last]]


class Moves:
    def __init__(self, root, old_text, pairs):
        self.root, self.old_text = root, old_text
        self.targets = defaultdict(list)
        for old, new in pairs:
            if new in self.targets[old]:
                raise Refused(f"repeated move {old} -> {new}")
            self.targets[old].append(new)
        self.sources = {}

    def new_paths(self, path):
        return self.targets.get(path) or [path]

    def source(self, side, path):
        if (side, path) not in self.sources:
            if side == "old":
                text = self.old_text(path)
            else:
                file = self.root / path
                text = file.read_text(encoding="utf-8") if file.is_file() else None
            self.sources[side, path] = None if text is None else Source(text)
        return self.sources[side, path]

    def touched(self, path):
        """Whether the file moved or changed; an entry of any other file stays as it is."""
        old, new = self.source("old", path), self.source("new", path)
        return path in self.targets or old is None or new is None or old.lines != new.lines

    def line(self, path, number):
        """The new (path, line) of the code at `path:number` of the base."""
        if not self.touched(path):
            return path, number
        old = self.source("old", path)
        if old is None or not 0 < number <= len(old.lines):
            raise Refused(f"{path}:{number} is not in the base")
        text = plain(old.lines[number - 1])
        if not text:
            raise Refused(f"{path}:{number} is an empty line in the base")
        owner = old.owner[number]
        found = []
        for target in self.new_paths(path):
            new = self.source("new", target)
            if new is None:
                raise Refused(f"{path}:{number}: {target} does not exist")
            if owner is None:
                found += self.loose(old, new, number, text, target)
            else:
                found += self.in_function(old, new, owner, number, text, target)
        if not found:
            raise Refused(f"{path}:{number}: its code changed or is gone: {text}")
        exact = [place for same, place in found if same]
        places = exact or [place for _, place in found]
        if len(places) != 1:
            raise Refused(f"{path}:{number}: its code stands at {len(places)} places: "
                          + ", ".join(f"{file}:{line}" for file, line in places))
        return places[0]

    @staticmethod
    def loose(old, new, number, text, target):
        """A line outside every function."""
        def equal(source):
            return [index + 1 for index, line in enumerate(source.lines)
                    if plain(line) == text and source.owner[index + 1] is None]
        before, after = equal(old), equal(new)
        if len(before) != len(after):
            return []
        return [(True, (target, after[before.index(number)]))]

    @staticmethod
    def in_function(old, new, owner, number, text, target):
        name, first, _ = old.functions[owner]
        body = old.body(owner)
        equal = [index for index, line in enumerate(body) if line == text]
        place = equal.index(number - first)
        namesakes = [index for index, function in enumerate(old.functions) if function[0] == name]
        found = []
        for index, (other, start, _) in enumerate(new.functions):
            if other != name:
                continue
            after = new.body(index)
            lines = [at for at, line in enumerate(after) if line == text]
            same = after == body
            # A function that changed elsewhere is still the same one only when its name is
            # unique, and the line only when no equal line came or went.
            if len(lines) == len(equal) and (same or len(namesakes) == 1):
                found.append((same, (target, start + lines[place])))
        # Equal functions of one file, such as two `fmt` impls, keep their order.
        twins = [index for index in namesakes if old.body(index) == body]
        exact = [entry for entry in found if entry[0]]
        if len(twins) > 1 and len(twins) == len(exact):
            return [exact[twins.index(owner)]]
        return found

    def whole(self, path):
        """The new path of a file that is named without a line."""
        targets = self.new_paths(path)
        if len(targets) != 1:
            raise Refused(f"{path} was split into {', '.join(targets)}: name the part by hand")
        if path in self.targets and not (self.root / targets[0]).is_file():
            raise Refused(f"{path}: {targets[0]} does not exist")
        return targets[0]


def package(path):
    """The owner of a baseline entry, as `owner_for_path` in logging.rs."""
    parts = path.split("/")
    if parts[0] == "crates" and parts[1] == "gameplay":
        return "/".join(parts[:3])
    return "/".join(parts[:2])


def source_key(name, path):
    """The path as the registry `name` writes it."""
    key = path.split("/src/", 1)[-1]
    return key if name == BELOW_SRC else key.removeprefix("gameplay_transport/")


class Registries:
    def __init__(self, root, moves):
        self.root, self.moves = root, moves
        self.errors, self.followed, self.new_text = [], [], {}

    def read(self, name):
        if name in self.new_text:
            return self.new_text[name]
        file = self.root / name
        return file.read_text(encoding="utf-8") if file.is_file() else None

    def follow(self, name, entry, step):
        """The new form of one entry; an entry that cannot follow stays and is an error."""
        try:
            new = step()
        except Refused as refusal:
            self.errors.append(f"{name}: {refusal}")
            return entry
        if new != entry:
            self.followed.append(f"{name}: {entry} -> {new}")
        return new

    def site(self, name, site, code=""):
        """The new `path:line`. `code` is what the line of the base must hold to be this entry."""
        path, _, number = site.rpartition(":")

        def step():
            if self.moves.touched(path):
                old = self.moves.source("old", path)
                if old and not re.search(code, "\n".join(old.lines[int(number) - 1:int(number)])):
                    raise Refused(f"{site} names other code already in the base; correct it first")
            return "{}:{}".format(*self.moves.line(path, int(number)))

        return self.follow(name, site, step)

    def baseline(self, name, code):
        text = self.read(name)
        if text is None:
            return
        entries = json.loads(text)
        result = defaultdict(list)
        for owner, sites in entries.items():
            for site in sites:
                path, _, number = site.rpartition(":")
                new = site
                if self.moves.touched(path):
                    old = self.moves.source("old", path)
                    line = old.lines[int(number) - 1] if old and int(number) <= len(old.lines) else ""
                    if re.search(code, line):
                        new = self.site(name, site)
                    elif path in self.moves.targets:
                        self.errors.append(f"{name}: {site} names other code already in the base; "
                                           "refresh the baseline before the move")
                    # A drifted entry of a file that stays counts as before.
                result[owner if new == site else package(new.rpartition(":")[0])].append(new)
        self.new_text[name] = json.dumps(
            {owner: sorted(sites) for owner, sites in sorted(result.items())}, indent=2) + "\n"

    def parity(self):
        """The active allowlists, the approved inventory and its digest move together."""
        inventory = self.read(INVENTORY)
        if inventory is None:
            return
        moved = {}
        for detector in DETECTORS:
            name = f"{PARITY}/{detector}.allowlist"
            lines = (self.read(name) or "").split("\n")
            for index, line in enumerate(lines):
                record, bar, behaviour = line.partition(" | ")
                if not bar or line.startswith("#"):
                    continue
                identity, lane, site, subject = record.split()
                new = f"{identity} {lane} {self.site(name, site)} {subject}"
                if new != record:
                    moved[f"{detector}\t{record}"] = f"{detector}\t{new}"
                    lines[index] = f"{new} | {behaviour}"
            if self.read(name) is not None:
                self.new_text[name] = "\n".join(lines)
        if not moved:
            return
        # A resolved exception stays as history: only active rows follow their code.
        lines = [moved.pop(line, line) for line in inventory.split("\n")]
        for row in moved:
            self.errors.append(f"{INVENTORY}: no approved row for {row}")
        digest = hashlib.sha256(inventory.encode()).hexdigest()
        check = self.read(INVENTORY_DIGEST)
        if check.count(f'"{digest}"') != 1:
            self.errors.append(f"{INVENTORY_DIGEST}: does not approve the inventory of the base")
            return
        text = "\n".join(lines)
        self.new_text[INVENTORY] = text
        self.new_text[INVENTORY_DIGEST] = check.replace(
            digest, hashlib.sha256(text.encode()).hexdigest())

    def liveness(self):
        for name in LIVENESS_TSV:
            text = self.read(name)
            if text is None:
                continue
            rows = [row.split("\t") for row in text.split("\n")]
            for row in rows:
                if len(row) > 1:
                    # A covered worker is named by the line of its function.
                    row[1] = self.site(name, row[1], r"\bfn " if name == LIVENESS_TSV[1] else "")
            self.new_text[name] = "\n".join("\t".join(row) for row in rows)
        text = self.read(LIVENESS_INVENTORY)
        if text is None:
            return

        def worker(match):
            path, _, number = self.site(LIVENESS_INVENTORY, f"{match[3]}:{match[5]}",
                                        rf"\bfn {match[2]}\b").rpartition(":")
            return f"{match[1]}{path}{match[4]}{number}"

        self.new_text[LIVENESS_INVENTORY] = re.sub(
            r'(\bowner:\s*"([^"]+)",\s*source:\s*")([^"]+)(",\s*line:\s*)(\d+)', worker, text)

    def sealed(self):
        text = self.read(SEALED)
        if text is None:
            return
        rows = text.split("\n")
        for index, row in enumerate(rows):
            if row.count(" | ") == 2 and not row.startswith("#"):
                rows[index] = self.follow(SEALED, row, lambda row=row: self.sealed_row(row))
        self.new_text[SEALED] = "\n".join(rows)

    def sealed_row(self, row):
        path, seal, owner = row.split(" | ")
        if path not in self.moves.targets:
            return row
        pattern = re.compile(r"\bimpl\b[^{;]*?\b" + re.escape(seal).replace("::", r"\s*::\s*")
                             + r"\s+for\s+" + r"\s+".join(map(re.escape, owner.split())) + r"\s*[{\n]")
        found = [target for target in self.moves.new_paths(path)
                 if (new := self.moves.source("new", target))
                 and pattern.search(blank_literals("\n".join(new.lines)))]
        if len(found) != 1:
            raise Refused(f"{row}: the impl stands in {len(found)} of the new files")
        return f"{found[0]} | {seal} | {owner}"

    def literals(self):
        old_paths = sorted(self.moves.targets, key=len, reverse=True)
        files = []
        for name in PATH_LITERALS:
            if name.endswith("/*"):
                files += sorted(str(PurePosixPath(name).parent / file.name)
                                for file in (self.root / name[:-2]).glob("*.json"))
            else:
                files.append(name)
        for name in files:
            text = self.read(name)
            if text is None:
                continue
            news = {}
            for old in old_paths:
                if re.search(r'(?<=["/])' + re.escape(old) + r'(?=[":])', text):
                    news[old] = self.follow(name, old, lambda old=old: self.moves.whole(old))
            # All at once: the new path of one move may be the old path of another.
            if news:
                olds = "|".join(map(re.escape, news))
                text = re.sub(rf'(?<=["/])({olds})(?=[":])', lambda match: news[match[1]], text)
            self.new_text[name] = text
        for name in (BELOW_SRC, BELOW_TRANSPORT):
            text = self.read(name)
            if text is None:
                continue
            news = {}
            prefix = r"(?:src/)?" if name == BELOW_SRC else r"(?:dispatch/)?"
            for old in old_paths:
                if not old.startswith(DISPATCH):
                    continue
                key = source_key(name, old)
                if re.search(f'"{prefix}{re.escape(key)}"', text):
                    news[key] = self.follow(name, key,
                                            lambda old=old: source_key(name, self.moves.whole(old)))
            if news:
                keys = "|".join(map(re.escape, news))
                text = re.sub(f'"({prefix})({keys})"',
                              lambda match: f'"{match[1]}{news[match[2]]}"', text)
            self.new_text[name] = text

    def run(self):
        for name, code in zip(BASELINES, BASELINE_CODE):
            self.baseline(name, code)
        self.parity()
        self.liveness()
        self.sealed()
        self.literals()
        return {name: text for name, text in self.new_text.items()
                if text != (self.root / name).read_text(encoding="utf-8")}


def mentions(root, moves, handled):
    """Every other place that names a moved file: scripts, workflows, pins and include macros."""
    found = []
    old_names = {PurePosixPath(old).name: old for old in moves.targets}
    for top in MENTIONS:
        for file in sorted((root / top).rglob("*")) if (root / top).is_dir() else ():
            name = file.relative_to(root).as_posix()
            if (file.suffix not in (".rs", ".py", ".sh", ".yml", ".yaml", ".json", ".toml", ".tsv",
                                    ".txt", ".md") or name in handled or "/target/" in name
                    or not file.is_file()):
                continue
            text = file.read_text(encoding="utf-8", errors="replace")
            for old in moves.targets:
                if old in text:
                    line = text[:text.index(old)].count("\n") + 1
                    found.append(f"{name}:{line}: names {old}")
            if file.suffix != ".rs":
                continue
            for match in re.finditer(r'(?:include(?:_str|_bytes)?!\(\s*|#\[path\s*=\s*)"([^"]+)"', text):
                if PurePosixPath(match[1]).name in old_names:
                    path = (file.parent / match[1]).resolve()
                    if not path.is_file() and path.is_relative_to(root.resolve()):
                        line = text[:match.start()].count("\n") + 1
                        found.append(f"{name}:{line}: includes {match[1]}, which is gone")
    return found


def read_moves(path):
    pairs = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            old, tab, new = line.partition("\t")
            if not tab or not old or not new or "\t" in new:
                raise Refused(f"expected old<TAB>new: {line}")
            pairs.append((old, new))
    return pairs


def git_text(root, revision):
    def text(path):
        shown = subprocess.run(["git", "show", f"{revision}:{path}"], cwd=root,
                               capture_output=True, check=False)
        return shown.stdout.decode("utf-8") if shown.returncode == 0 else None
    return text


def follow(root, old_text, pairs, write):
    """Returns (errors, followed entries, changed registries, other mentions)."""
    moves = Moves(root, old_text, pairs)
    registries = Registries(root, moves)
    changed = registries.run()
    if write and not registries.errors:
        for name, text in changed.items():
            (root / name).write_text(text, encoding="utf-8")
    handled = set(registries.new_text) | {f"{CHECK}/scripts/move_registry_paths.py"}
    return registries.errors, registries.followed, sorted(changed), mentions(root, moves, handled)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", maxsplit=1)[0])
    parser.add_argument("--base", required=True, help="revision that the registries describe")
    parser.add_argument("--map", type=Path, help="old<TAB>new, one move per line")
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument("--write", action="store_true", help="write the registries")
    options = parser.parse_args()
    try:
        pairs = read_moves(options.map) if options.map else []
        errors, followed, changed, others = follow(
            options.root, git_text(options.root, options.base), pairs, options.write)
    except Refused as refusal:
        errors, followed, changed, others = [str(refusal)], [], [], []
    for line in followed:
        print(f"follows: {line}")
    for name in changed:
        print(f"{'written' if options.write and not errors else 'would change'}: {name}")
    for line in others:
        print(f"by hand: {line}")
    for line in errors:
        print(f"error: {line}", file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
