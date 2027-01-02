#!/usr/bin/env python3
"""Build a36.tsv: quest objects and effects that no sweep reaches.

Run: python3 -I build_a36.py <crystal tree>

Every expected text, effect, item, teleport and progress value is what the Crystal script does
when a36_sim.lua runs it. This repository's catalogues only join a callback key to its place.
Needs liblua5.4 and libzstd. A case the simulation cannot run is written as `blocked` with the
Crystal file:line, never dropped."""
import collections, ctypes, glob, json, os, re, struct, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(HERE + "/../../..") + "/"
CRYSTAL = os.path.abspath(sys.argv[1]) + "/"
META = ROOT + "qlane-meta/"
NOW = 1800000000  # os.time() of the simulation; the test shifts such values to its own clock
LIMIT = 400  # simulated runs for one place
VARIANTS = 4

lua = ctypes.CDLL("liblua5.4.so.0")
V, S, I, N = ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int, ctypes.c_size_t
lua.luaL_newstate.restype = V
lua.luaL_openlibs.argtypes = [V]
lua.luaL_loadbufferx.argtypes = [V, S, N, S, S]
lua.lua_pcallk.argtypes = [V, I, I, I, ctypes.c_ssize_t, V]
lua.lua_tolstring.argtypes = [V, I, ctypes.POINTER(N)]
lua.lua_tolstring.restype = S
lua.lua_settop.argtypes = [V, I]
STATE = lua.luaL_newstate()
lua.luaL_openlibs(STATE)


def run(source, name="@x"):
    source = source.encode() if isinstance(source, str) else source
    bad = lua.luaL_loadbufferx(STATE, source, len(source), name.encode(), b"t")
    bad = bad or lua.lua_pcallk(STATE, 0, 1, 0, 0, None)
    text = lua.lua_tolstring(STATE, -1, None)
    lua.lua_settop(STATE, 0)
    return bad, (text or b"").decode("utf-8", "replace")


def quote(text):
    return json.dumps(str(text), ensure_ascii=False).replace("\\/", "/")


def setup():
    bad, error = run(open(HERE + "/a36_sim.lua", "rb").read(), "@sim")
    assert not bad, error
    constants = {}
    headers = glob.glob(META + "questpc7/sources/crystal/src/**/*.hpp", recursive=True)
    for path in headers + sorted(glob.glob(CRYSTAL + "src/**/*.hpp", recursive=True)):
        body = open(path, errors="replace").read()
        for enum in re.finditer(r"enum\s+(?:class\s+)?\w*\s*(?::\s*[\w:]+\s*)?\{(.*?)\}", body, re.S):
            value = 0
            for entry in re.sub(r"//.*|/\*.*?\*/", "", enum[1]).split(","):
                found = re.match(r"^\s*(\w+)\s*(?:=\s*(.+?))?\s*$", entry, re.S)
                if not found:
                    continue
                if found[2]:
                    try:
                        value = int(eval(found[2], {"__builtins__": {}}, constants))
                    except Exception:
                        value += 1
                        continue
                if re.match(r"[A-Z]", found[1]):
                    constants.setdefault(found[1], value)
                value += 1
    assert constants["CONST_ME_TELEPORT"] == 11 and constants["CONST_ME_POFF"] == 3
    run("\n".join(f"{k}={v}" for k, v in constants.items() if re.match(r"^[A-Z][A-Z0-9_]+$", k)))
    names, articles, stack = [], [], []
    xml = open(CRYSTAL + "data/items/items.xml", encoding="utf-8", errors="replace").read()
    for tag in re.finditer(r"<item ([^>]*)>", xml):
        attrs = dict(re.findall(r'(\w+)="([^"]*)"', tag[1]))
        ids = [attrs["id"]] if "id" in attrs else range(int(attrs["fromid"]), int(attrs["toid"]) + 1)
        for item in ids:
            names.append(f"[{item}]={quote(attrs.get('name', ''))}")
            articles.append(f"[{item}]={quote(attrs.get('article', ''))}")
    run("NAMES={" + ",".join(names) + "}")
    run("ARTICLES={" + ",".join(articles) + "} STACK={}")
    run("KINDS={[MESSAGE_EVENT_ADVANCE or 0]='advance'}")
    libs = []
    for part in ("functions", "systems", "tables"):
        loader = open(CRYSTAL + f"data/libs/{part}/load.lua").read()
        libs += ["data/libs/" + x for x in re.findall(r"libs/(\S+\.lua)", loader)]
    libs = ["data/libs/core/global_storage.lua", "data/libs/compat/compat.lua"] + libs
    run("NORTH,EAST,SOUTH,WEST,SOUTHWEST,SOUTHEAST,NORTHWEST,NORTHEAST=0,1,2,3,4,5,6,7")
    run("for n,k in ipairs{'ACTIONID','UNIQUEID','DESCRIPTION','TEXT','DATE','WRITER','NAME'} do rawset(_G,'ITEM_ATTRIBUTE_'..k,1<<(n-1)) end")
    for tree in ("data", "data-global"):
        libs += sorted(os.path.relpath(p, CRYSTAL) for p in glob.glob(CRYSTAL + tree + "/scripts/lib/*.lua"))
    for path in ["data/global.lua"] + libs:
        load(path)
    bad, error = run("restore()")
    assert not bad, error
    files = []
    for tree in ("data/scripts", "data-global/scripts"):
        for path in sorted(glob.glob(CRYSTAL + tree + "/**/*.lua", recursive=True)):
            path = os.path.relpath(path, CRYSTAL)
            if "/lib/" not in path and not os.path.basename(path).startswith("#"):
                files.append(path)
    errors = {path: error for path in files if (error := load(path))}
    return errors


def load(path):
    try:
        source = open(CRYSTAL + path, "rb").read()
    except OSError:
        return "absent"
    run(f"FILE={quote(path)}")
    bad, error = run(source.removeprefix(b"\xef\xbb\xbf"), "@" + path)
    return error if bad else ""


class Map:
    """Top-level items of every tile, with the ids that the server start tables add."""

    def __init__(self):
        index = json.load(open(ROOT + "content/world/placements/index.json"))
        self.palette = [p.get("source_item_id", 0) for p in index["palette"]]
        self.zstd = ctypes.CDLL("libzstd.so.1")
        self.zstd.ZSTD_decompress.restype = N
        self.zstd.ZSTD_decompress.argtypes = [V, N, S, N]
        self.tiles = {}
        self.action, self.unique, self.item = (collections.defaultdict(list) for _ in range(3))
        for path in sorted(glob.glob(ROOT + "content/world/placements/*.b3")):
            self.read(open(path, "rb").read())
        self.startup()
        for at, items in self.tiles.items():
            for entry in items:
                self.index(at, entry)

    def index(self, at, entry):
        if entry[1]:
            self.action[entry[1]].append(at)
        if entry[2]:
            self.unique[entry[2]].append(at)
        if len(self.item[entry[0]]) < 400:
            self.item[entry[0]].append(at)

    def read(self, data):
        level = data[5]
        rx, ry, count = struct.unpack_from("<HHH", data, 6)
        buffer = ctypes.create_string_buffer(16 << 20)
        for index in range(count):
            head = 12 + 9 * index
            offset, length = struct.unpack_from("<II", data, head + 1)
            size = self.zstd.ZSTD_decompress(buffer, 16 << 20, data[offset : offset + length], length)
            body = buffer.raw[:size]
            sx, sy, p = rx * 8 + data[head] % 8, ry * 8 + data[head] // 8, 0

            def number():
                nonlocal p
                value, shift = 0, 0
                while True:
                    byte = body[p]
                    p += 1
                    value |= (byte & 127) << shift
                    shift += 7
                    if byte < 128:
                        return value

            cell = -1
            for _ in range(number()):
                cell += 1 + number()
                code = number()
                for bit in (1, 2):
                    if code & bit:
                        number()
                if code & 4:
                    for _ in range(number()):
                        number()
                items = []
                for _ in range(code >> 3):
                    word = number()
                    depth = action = unique = 0
                    if word & 1:
                        mask = number()
                        for bit in (1, 2, 4, 8, 16, 32, 64, 128, 256, 512):
                            if not mask & bit:
                                continue
                            if bit in (1, 2, 16):
                                if bit == 1:
                                    depth = body[p]
                                p += 1
                            elif bit in (32, 128):
                                size_of_text = number()
                                p += size_of_text
                            elif bit == 256:
                                number(), number()
                                p += 1
                            else:
                                value = number()
                                action = value if bit == 4 else action
                                unique = value if bit == 8 else unique
                    if not depth:
                        items.append([self.palette[word >> 1] or 0, action, unique])
                self.tiles[(sx * 32 + (cell & 31), sy * 32 + (cell >> 5), level)] = items

    def startup(self):
        """data-global/startup/tables of the same Crystal revision, kept under qlane-meta."""
        dump = """local out={} local function one(id,e,slot)
          local list=e.itemPos or {} if list.x then list={list} end
          for _,p in ipairs(list) do if type(p)=='table' and p.x then
            out[#out+1]=table.concat({slot,id,tostring(e.itemId or 0),p.x,p.y,p.z},' ') end end end
        for _,t in ipairs{{ItemAction,1},{ChestAction,1},{LevelDoorAction,1},{TilePickAction,1},{ItemUnique,2},{ChestUnique,2}} do
          for id,e in pairs(t[1] or {}) do if type(e)=='table' then
            if e.itemPos then one(id,e,t[2]) else for _,x in pairs(e) do if type(x)=='table' then one(id,x,t[2]) end end end
          end end end table.sort(out) return table.concat(out,'\\n')"""
        for path in sorted(glob.glob(META + "questpc2/reference/data-global/startup/tables/*.lua")):
            bad, error = run(open(path, "rb").read(), "@" + path)
            assert not bad, error
        bad, rows = run(dump)
        assert not bad, rows
        for row in rows.split("\n"):
            slot, number, item, x, y, z = row.split(" ")
            at = (int(x), int(y), int(z))
            item = 0 if item in ("false", "nil") else int(item)
            stack = self.tiles.get(at, [])
            entry = next((e for e in stack if e[0] == item), None) if item else stack[:1] and stack[0]
            if entry and not entry[int(slot)]:
                entry[int(slot)] = int(number)


def place(position):
    return (position["x"], position["y"], abs(position["floor"]))


def callbacks():
    probes = set()
    for line in open(HERE + "/quest_cues.tsv"):
        if line.startswith("probe\t"):
            probes.add(line.split("\t")[2].split("@")[0])
    found = []
    for path in sorted(glob.glob(ROOT + "content/quests/world-callbacks/*.json")):
        document = json.load(open(path))
        rows = document.get("callbacks") if isinstance(document, dict) else document
        for row in rows or []:
            if isinstance(row, dict) and isinstance(row.get("selector"), dict) and row["key"] not in probes:
                found.append(row)
    return found


def tracks():
    """Every progress track of this game with the quest that owns it."""
    document = json.load(open(ROOT + "content/quests/missions/quest-state.json"))
    return {t["key"]: t["quest"] for quest in document["quests"] for t in quest["tracks"]}


TRACKS = {}


def track_of(storage):
    """The track that carries this Crystal storage, or None when this game has none."""
    if not TRACKS:
        TRACKS.update(tracks())
    if not storage.startswith("Storage.") or "+" in storage:
        return None
    words = "/".join(re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "_", w).lower() for w in storage.split(".")[1:])
    names = ("oteryn:quest-progress/" + words, "oteryn:quest-progress/crystalserver/" + words)
    return next((name for name in names if name in TRACKS), None)


class Registration:
    def __init__(self, row):
        number, self.kind, self.file, self.source, first, last, selectors = row.split("\t")
        self.number, self.first, self.last = int(number), int(first), int(last)
        self.select = collections.defaultdict(set)
        for entry in filter(None, selectors.split(";")):
            name, _, value = entry.partition("=")
            self.select[name].add(value)

    def line(self):
        return f"{self.source}:{self.first}"

    def rank(self, at, entry, tool):
        """How closely this registration names the object, as the reference looks it up."""
        if entry and entry[2] and str(entry[2]) in self.select["uid"]:
            return 4
        if entry and entry[1] and str(entry[1]) in self.select["aid"]:
            return 3
        if ",".join(map(str, at)) in self.select["position"]:
            return 2
        item = tool or (entry and entry[0])
        return 1 if item and str(item) in self.select["id"] else 0


SOURCES = {}


def literals(reg, storage, clock):
    """Values that the script compares this storage with: the progress steps worth trying."""
    slot = (reg.file, storage, clock)
    if slot not in SOURCES:
        text = re.sub(r"--.*", "", open(CRYSTAL + reg.file, errors="replace").read())
        last = re.escape(re.split(r"[./]", storage)[-1])
        alias = re.findall(rf"(\w+)\s*=[^=\n]*\b{last}\b", text)
        near = re.compile(rf"\b(?:{'|'.join([last] + alias)})\b")
        lines = text.split("\n")
        close = "\n".join(l + "\n" + (lines[n + 1] if n + 1 < len(lines) else "") for n, l in enumerate(lines) if near.search(l))
        pattern = r"(?:[=<>]|,)\s*(-?\d{1,3})\b(?![\d.]*\s*[,}]\s*[yz]\b)"
        values = [int(x) for x in re.findall(pattern, close)] or [int(x) for x in re.findall(pattern, text)]
        steps = {1, 2} | {v + d for v, _ in collections.Counter(values).most_common(8) for d in (-1, 0, 1)}
        found = sorted((v for v in steps if 0 <= v <= 300), key=lambda v: (v > 30, v))[:20]
        SOURCES[slot] = found + ([NOW + 3600, NOW - 3600] if clock else [])
    return SOURCES[slot]


def simulate(world, reg, stand, at, index, tool, state):
    storage, items, level, dice = state
    wanted = {at, stand}
    for _ in range(600):
        tiles = []
        for tile in sorted(wanted):
            stack = world.tiles.get(tile)
            body = " ".join("/".join(map(str, e)) for e in stack) if stack else "void"
            tiles.append(",".join(map(str, tile)) + "=" + body)
        arguments = [reg.number, quote(",".join(map(str, stand))), quote(",".join(map(str, at))), index, tool, level, dice]
        arguments += [quote(";".join(f"{k}={v}" for k, v in storage)), quote(";".join(f"{k}:{v}" for k, v in items)), quote("|".join(tiles))]
        bad, text = run(f"return play({','.join(map(str, arguments))})")
        if bad:
            return {"status": "UNRESOLVED simulation " + text[:160]}
        status, result, end, reads, wants, uses, world_reads, log = text.split("\1")
        need = re.search(r"NEEDTILE (-?\d+),(-?\d+),(-?\d+)", status)
        if not need:
            break
        # An area scan asks tile by tile: hand over the whole neighbourhood at once.
        x, y, z = map(int, need.groups())
        wanted |= {(x + dx, y + dy, z) for dx in range(0, 12) for dy in range(0, 12)} | {(x, y, z)}
    if status != "ok":
        found = re.search(r"UNRESOLVED.*", status)
        return {"status": found[0] if found else "UNRESOLVED " + status[:200]}
    return {
        "status": "ok", "result": result, "end": end,
        "reads": [x for x in reads.split(";") if x],
        "wants": {int(a): int(b) for a, b in (x.split(":") for x in wants.split(";") if x)},
        "uses": uses.split(";"), "world": [x for x in world_reads.split(";") if x],
        "log": [tuple(line.split("\t")) for line in log.split("\n") if line],
    }


def outcome(trace, stand):
    """The comparable result: what the player gets, without what the script only reads."""
    give, seen = collections.Counter(), []
    for delay, kind, *rest in trace["log"]:
        if kind in ("give", "take") and len(rest) == 2:
            give[int(rest[0])] += int(rest[1]) * (1 if kind == "give" else -1)
        else:
            seen.append([int(float(delay)), kind, *rest])
    end = tuple(int(float(v)) for v in trace["end"].split(","))
    return {"items": {k: v for k, v in sorted(give.items()) if v}, "events": seen, "end": end, "result": trace["result"]}


def score(result, stand):
    value = 0
    for _, kind, *rest in result["events"]:
        value += {"storage": 5, "give": 4, "transform": 2, "vanish": 2, "appear": 2, "monster": 2, "outfit": 4, "mount": 4, "experience": 3, "global": 1, "text": 1, "achievement": 2}.get(kind, 0)
    return value + 4 * len(result["items"]) + (2 if result["end"] != stand else 0)


def explore(world, reg, stand, at, index, tool, limit=LIMIT):
    """Breadth first over progress, items and level, starting from a character that has nothing."""
    start = ((), (), 1000, 0)
    queue, known = collections.deque([start]), {start}
    found, problems, runs = {}, collections.Counter(), 0
    while queue and runs < limit:
        state = queue.popleft()
        trace = simulate(world, reg, stand, at, index, tool, state)
        runs += 1
        if trace["status"] != "ok":
            problems[trace["status"]] += 1
            continue
        result = outcome(trace, stand)
        random = "random" in trace["uses"]
        if random:
            others = [simulate(world, reg, stand, at, index, tool, state[:3] + (d,)) for d in (1, 2)]
            runs += 2
            events = [outcome(t, stand) for t in others if t["status"] == "ok"]
            result["random"] = True
            result["also"] = [[e["items"], e["end"]] for e in events if e["items"] != result["items"] or e["end"] != result["end"]]
            result["events"] = [e for e in result["events"] if all(e in o["events"] for o in events)]
        result["clock"] = "clock" in trace["uses"]
        result["calendar"] = "calendar" in trace["uses"]
        result["world"] = trace["world"]
        signature = json.dumps([result["items"], result["events"], result["end"]], sort_keys=True)
        found.setdefault(signature, (state, result))
        storage, items = dict(state[0]), dict(state[1])
        if len(storage) + len(items) >= 5:
            continue
        steps = []
        for item, count in trace["wants"].items():
            if items.get(item, 0) < count:
                steps.append((storage, {**items, item: count}, state[2]))
        for name in trace["reads"]:
            if name not in storage:
                steps += [({**storage, name: v}, items, state[2]) for v in literals(reg, name, result["clock"])]
        if len(trace["reads"]) > 1:
            values = {v for name in trace["reads"] for v in literals(reg, name, False)}
            steps += [({**storage, **{name: v for name in trace["reads"]}}, items, state[2]) for v in sorted(values)]
        if "level" in trace["uses"] and state[2] == 1000:
            steps.append((storage, items, 8))
        for s, i, level in steps:
            following = (tuple(sorted(s.items())), tuple(sorted(i.items())), level, 0)
            if following not in known:
                known.add(following)
                queue.append(following)
    return found, problems


def choose(found, stand):
    """The untouched character first, then the richest different results with the least progress."""
    rows = list(found.values())
    if not rows:
        return []
    fresh = [r for r in rows if r[0] == ((), (), 1000, 0)]
    rest = [r for r in rows if r not in fresh]
    rest.sort(key=lambda r: (-score(r[1], stand), len(r[0][0]) + len(r[0][1]), sum(v for _, v in r[0][0])))
    low = [r for r in rest if r[0][2] != 1000][:1]
    picked, texts = fresh + low, set()
    for row in rest:
        label = json.dumps([[e[1:] for e in row[1]["events"] if e[1] == "text"], sorted(row[1]["items"]), row[1]["end"]])
        if label not in texts and row not in picked:
            texts.add(label)
            picked.append(row)
    return picked[:VARIANTS]


def stand_for(world, at, entry):
    """Only the simulation's start tile; the test finds the real one in the served world."""
    return (at[0], at[1] + 1, at[2])


def stand_ins(reg, key, entry):
    """The same object with an id that the served map does not carry, as the script names it."""
    digits = re.findall(r"\d+", key)
    for action in sorted(reg.select["aid"]):
        if action in digits:
            yield [entry[0], int(action), entry[2]]
    for unique in sorted(reg.select["uid"])[:80]:
        if unique.isdigit():
            yield [entry[0], entry[1], int(unique)]
    text = open(CRYSTAL + reg.file, errors="replace").read()
    for item in list(dict.fromkeys(re.findall(r"(?<![\w.])(\d{4,5})(?![\w.])", text)))[:40]:
        yield [int(item), entry[1], entry[2]]


def encode(key, reg, at, entry, tool, state, result, owner, sites):
    """One table row; a storage without a track of this game is named, not guessed."""
    seeds, lost = [], []
    for name, value in state[0]:
        track = track_of(name)
        if track:
            seeds.append([owner[track], track, value])
        else:
            lost.append(f"{name}={value}")
    if result["calendar"]:
        lost.append("the server calendar (os.date)")
    cues, progress, untracked = [], [], []
    for delay, kind, *rest in result["events"]:
        if kind == "storage":
            track = track_of(rest[0])
            (progress if track else untracked).append([owner.get(track, ""), track or rest[0], rest[1]])
        else:
            # A value that the script leaves nil ends the line early: nothing to compare.
            if len(rest) >= {"effect": 2, "missile": 3, "sound": 2, "transform": 3, "appear": 2, "vanish": 2, "text": 2, "monster": 2}.get(kind, 0):
                cues.append([delay, kind, *rest])
    final = {}
    for quest, track, value in progress:
        final[track] = [quest, track, int(float(value))] if re.match(r"^-?[\d.]+$", value) else [quest, track, None]
    end = list(result["end"]) if result["end"] != state_stand(at, reg) else None
    return {
        "level": state[2], "seeds": seeds, "lost": lost, "items": [[i, n] for i, n in state[1]],
        "cues": cues, "give": [[i, n] for i, n in result["items"].items()], "end": end,
        "progress": list(final.values()), "untracked": [f"{s}={v}" for _, s, v in untracked],
        "random": bool(result.get("random")), "also": result.get("also", []),
        "clock": result["clock"], "world": result["world"], "result": result["result"], "sites": sites,
    }


def state_stand(at, reg):
    return at if reg.kind == "step_in" else (at[0], at[1] + 1, at[2])


def main():
    errors = setup()
    bad, rows = run("return registrations()")
    assert not bad, rows
    regs = [Registration(row) for row in rows.split("\n")]
    by_file = collections.defaultdict(list)
    for reg in regs:
        by_file[reg.file].append(reg)
    world, owner = Map(), tracks()
    out, cache, seen_script = [], {}, collections.Counter()
    covered = set()
    everything = ""
    for path in sorted(glob.glob(ROOT + "content/quests/**/*.json", recursive=True)):
        if os.path.getsize(path) < 40_000_000 and "world-callbacks-held" not in path:
            everything += "\n".join(set(re.findall(r"scripts/[^\"':]+?\.lua", open(path).read()))) + "\n"
    covered = {"data-global/" + line for line in set(everything.split("\n")) if line}

    def add(key, quest, kind, reg, at, entry, tool, why, sites=1):
        line = reg.line() if reg else why[1]
        where = "," .join(map(str, at)) if at else "-"
        shown = "/".join(map(str, entry)) if entry else "-"
        order = seen_script[line]
        seen_script[line] += 1
        if reg and why is None:
            index = world.tiles.get(at, []).index(entry) + 1 if entry in world.tiles.get(at, []) else 0
            slot = (reg.number, at, index, tool)
            if slot not in cache:
                stand = (at[0], at[1] + 1, at[2])
                found, problems = explore(world, reg, stand, at, index, tool)
                picked = choose(found, state_stand(at, reg))
                other = None
                if index and picked and not any(score(r, state_stand(at, reg)) for _, r in picked):
                    for other in stand_ins(reg, key, entry):
                        if other == entry:
                            continue
                        world.tiles[at][index - 1] = other
                        again, _ = explore(world, reg, stand, at, index, tool, 60)
                        world.tiles[at][index - 1] = entry
                        again = choose(again, state_stand(at, reg))
                        if any(score(r, state_stand(at, reg)) for _, r in again):
                            picked = again
                            break
                    else:
                        other = None
                cache[slot] = (picked, problems, other)
            picked, problems, other = cache[slot]
            if picked:
                for number, (state, result) in enumerate(picked):
                    row = encode(key, reg, at, entry, tool, state, result, owner, sites)
                    row["as"] = other
                    out.append((order, number, key, quest, kind, where, shown, tool, line, "case", json.dumps(row, ensure_ascii=False, separators=(",", ":"))))
                return
            why = ("simulation", line, "; ".join(k for k, _ in problems.most_common(2)))
        out.append((order, 0, key, quest, kind, where, shown, tool, line, "blocked", json.dumps({"why": why[2] or why[0]}, ensure_ascii=False)))

    for row in callbacks():
        key, kind = row["key"], row.get("trigger") or "-"
        selector, native = row["selector"], row["selector"].get("native") or {}
        effects = row.get("effects") if isinstance(row.get("effects"), dict) else {}
        on_target = row.get("item_on_target") or {}
        tool = int(re.search(r"(\d+)$", on_target["item"])[1]) if on_target.get("item") else 0
        source = next((s for s in row.get("sources") or [] if s.startswith("crystal:") and "scripts/" in s), "")
        script = re.search(r"(data(?:-global)?/scripts/.*?\.lua)(?::(\d+))?", source)
        blocked = lambda why, line=None: add(key, row["quest"], kind, None, None, None, tool, ("x", line or (script and script[0]) or "-", why))
        if effects.get("encounter"):
            blocked("boss room: boss rows own it")
            continue
        if kind not in ("use", "step_in"):
            blocked(f"trigger {kind} is not a use or a step")
            continue
        action, unique, appearance = selector.get("action"), selector.get("unique"), selector.get("appearance") or native.get("appearance")
        point = selector.get("position") or native.get("position")
        spots = [place(point)] if point else world.unique.get(unique, []) if unique else world.action.get(action, []) if action else []
        if not spots:
            blocked(f"no admitted position: action {action} unique {unique} is on no map or start table")
            continue
        def pick(at):
            stack = world.tiles.get(at, [])
            tests = [lambda e: unique and e[2] == unique, lambda e: action and e[1] == action, lambda e: appearance and e[0] == appearance]
            return next((e for t in tests for e in stack if t(e)), None) or (stack[-1] if stack else None)
        at = next((s for s in spots if appearance is None or any(e[0] == appearance for e in world.tiles.get(s, []))), spots[0])
        entry = pick(at)
        if entry is None:
            blocked(f"no admitted position: {at} is not on the map")
            continue
        candidates = [r for r in by_file.get(script[1], []) if r.kind == kind] if script else []
        pool = candidates or [r for r in regs if r.kind == kind]
        ranked = sorted(pool, key=lambda r: -r.rank(at, entry, tool))
        reg = ranked[0] if ranked and (ranked[0].rank(at, entry, tool) or len(candidates) == 1) else None
        if reg is None:
            blocked(f"no Crystal registration names {at} {entry}" + (f"; {errors.get(script[1], '')}" if script else ""))
            continue
        if reg.source.endswith("boss_lever.lua"):
            blocked("boss lever: boss rows own it", reg.line())
            continue
        add(key, row["quest"], kind, reg, at, entry, tool, None, len(spots))

    # Crystal quest scripts that no quest catalogue of this repository names.
    for reg in regs:
        if "/scripts/quests/" not in reg.file or reg.file in covered or reg.source.endswith("boss_lever.lua"):
            continue
        spots = [tuple(map(int, p.split(","))) for p in sorted(reg.select["position"])]
        for name, table in (("aid", world.action), ("uid", world.unique)):
            for value in sorted(reg.select[name]):
                spots += table.get(int(value), []) if value.lstrip("-").isdigit() else []
        spots = [s for s in dict.fromkeys(spots) if world.tiles.get(s)]
        items = sorted(int(v) for v in reg.select["id"] if v.isdigit())
        tool = 0
        if not spots:
            placed = [(i, world.item[i]) for i in items if world.item.get(i)]
            if placed:
                spots = placed[0][1][:1]
        if not spots:
            names = ";".join(f"{k}={','.join(sorted(v)[:4])}" for k, v in reg.select.items() if v)
            add("-", "-", reg.kind, None, None, None, tool, ("x", reg.line(), f"no admitted position for {names}"))
            continue
        for at in spots[:6]:
            entry = max(world.tiles[at], key=lambda e: reg.rank(at, e, 0))
            add("-", "-", reg.kind, reg, at, entry, 0, None, len(spots))

    out.sort(key=lambda r: (r[9] != "case", r[0], r[8], r[2], r[5], r[1]))
    with open(HERE + "/a36.tsv", "w", encoding="utf-8") as table:
        table.write("site\tvariant\tkey\tquest\ttrigger\tposition\tobject\ttool\tcrystal\tstatus\texpected\n")
        for row in out:
            table.write("\t".join(str(v).replace("\t", " ").replace("\n", " ") for v in row) + "\n")
    print(collections.Counter(r[9] for r in out), len({(r[2], r[5]) for r in out if r[9] == "case"}), "places")
    causes = collections.Counter(re.sub(r"\d+", "#", json.loads(r[10])["why"])[:90] for r in out if r[9] == "blocked")
    for cause, count in causes.most_common(60):
        print(count, cause)


if __name__ == "__main__":
    main()
