"""Player spells and runes: content/abilities/definitions/player-spells.json against Crystal's spell scripts.

The `--` comments and the damage formulas of Crystal are read, never run: a formula is evaluated by
a small interpreter that knows only arithmetic and the helper functions of register_spells.lua.
"""
import ast
import collections
import math
import re

from common import Evidence, Report, fresh, item_id, slug
from lua import Script, Sym, Table, literal

CHANGES = "tools/content-schema/spell-authoring/official-changes.json"
SCHEMA = "docs/architecture/OTERYN_SPELL_AUTHORING_SCHEMA_V1.md"
OURS = "content/abilities/definitions/player-spells.json"
LIBRARY = "data/scripts/lib/register_spells.lua"
# A manifest resolution with one of these rules is a decision about the value; S4 only repeats the source.
DECISION = re.compile(r"(S3|S6|S8|S15|S16|S21|S22|S27|Owner)\b")
RULE = f"no record states this value; {SCHEMA} S14(b) takes effects and areas from the Canary 15.30 branch"
SAMPLES = (
    {"level": 20, "magic_level": 15, "attack_skill": 40, "attack_value": 25, "shielding_skill": 30},
    {"level": 150, "magic_level": 60, "attack_skill": 90, "attack_value": 50, "shielding_skill": 85},
    {"level": 600, "magic_level": 120, "attack_skill": 125, "attack_value": 75, "shielding_skill": 115},
)
# What the engine uses when a script does not call the setter.
SETTINGS = {
    "needtarget": ("targeting", "needs_target", False),
    "needdirection": ("targeting", "needs_direction", False),
    "needcastertargetordirection": ("targeting", "target_or_direction", False),
    "isselftarget": ("targeting", "self_target", False),
    "isaggressive": ("targeting", "aggressive", True),
    "allowonself": ("targeting", "allow_on_self", True),
    "blockwalls": ("targeting", "block_walls", True),
    "needweapon": (None, "needs_weapon", False),
    "setpzlocked": (None, "pz_locks_caster", False),
}
RUNE_SETTINGS = {"charges": ("charges", 0), "magiclevel": ("magic_level", 0), "allowfaruse": ("allow_far_use", False)}


# -- formulas
def base_curve(level):
    step = math.floor((math.sqrt(2 * level + 2025) + 5) / 10)
    return math.floor((level + 1000) / step) + 50 * step - 450


OPERATIONS = {
    "add": lambda a: sum(a), "sub": lambda a: a[0] - sum(a[1:]), "mul": math.prod, "div": lambda a: a[0] / a[1],
    "floor": lambda a: math.floor(a[0]), "ceil": lambda a: math.ceil(a[0]), "sqrt": lambda a: math.sqrt(a[0]),
    "abs": lambda a: abs(a[0]), "neg": lambda a: -a[0], "max": max, "min": min,
}


def evaluate(node, values):
    """One of our expression trees at the given variable values."""
    if "const" in node:
        return float(node["const"])
    if "var" in node:
        return values[node["var"]]
    arguments = [evaluate(argument, values) for argument in node["args"]]
    if "fn" in node:
        if node["fn"] != "level_base_damage_healing":
            raise ValueError(node["fn"])
        return base_curve(arguments[0])
    return OPERATIONS[node["op"]](arguments)


class Formulas:
    """The functions of Lua files that only calculate. Any other statement makes a function unreadable."""

    HEAD = re.compile(r"^(\s*)(?:local )?function (\w+)\(([^)]*)\)[ \t]*\n(.*?)^\1end\b", re.S | re.M)
    MATH = {name: getattr(math, name) for name in ("floor", "ceil", "sqrt")} | {"max": max, "min": min, "abs": abs}

    def __init__(self, text, parent=None):
        text = re.sub(r"--[^\n]*", "", text)
        self.functions = dict(parent.functions) if parent else {}
        self.names = {}
        for name, value in re.findall(r"^local (\w+) = (-?[\d.]+)\s*$", text, re.M):
            self.names[name] = float(value)
        for match in self.HEAD.finditer(text):
            parameters = [part.strip() for part in match[3].split(",") if part.strip()]
            self.functions[match[2]] = (parameters, [line.strip() for line in match[4].splitlines() if line.strip()], self)
        for alias, name in re.findall(r"^(\w+) = (\w+)\s*$", text, re.M):
            if name in self.functions:
                self.functions[alias] = self.functions[name]

    def call(self, name, arguments, depth=0):
        parameters, body, home = self.functions[name]
        scope = dict(home.names) | dict.fromkeys(parameters) | dict(zip(parameters, arguments))
        for line in body:
            match = re.fullmatch(r"(return|(?:local )?[\w, ]+=)\s*(.+?);?", line)
            if not match or depth > 8:
                raise ValueError(line)
            source = re.sub(r"math\.(\w+)", r"\1", match[2])
            source = re.sub(r"\b\w+:(getLevel|getMagicLevel|getEffectiveSkillLevel|getSkillLevel)\(\w*\)", r"\1", source)
            value = self.value(ast.parse(source, mode="eval").body, scope, depth)
            if match[1] == "return":
                return value
            names = [part.strip() for part in match[1].removeprefix("local ").rstrip("=").split(",")]
            scope.update(zip(names, value if isinstance(value, tuple) else (value,)))
        raise ValueError("no result")

    def value(self, node, scope, depth):
        again = lambda child: self.value(child, scope, depth)
        if isinstance(node, ast.Constant) and isinstance(node.value, (int, float)):
            return node.value
        if isinstance(node, ast.Name):
            return scope[node.id] if node.id in scope else self.actor[node.id]
        if isinstance(node, ast.Tuple):
            return tuple(again(child) for child in node.elts)
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.USub):
            return -again(node.operand)
        if isinstance(node, ast.BoolOp) and isinstance(node.op, ast.Or):
            return next((value for value in map(again, node.values) if value is not None), None)
        if isinstance(node, ast.BinOp):
            left, right = again(node.left), again(node.right)
            operation = {ast.Add: "add", ast.Sub: "sub", ast.Mult: "mul", ast.Div: "div"}[type(node.op)]
            return OPERATIONS[operation]([left, right])
        if isinstance(node, ast.Call) and isinstance(node.func, ast.Name):
            arguments = [again(child) for child in node.args]
            if node.func.id in self.MATH:
                return self.MATH[node.func.id](*arguments)
            home = self.functions[node.func.id][2]
            home.actor = self.actor
            return home.call(node.func.id, arguments, depth + 1)
        raise ValueError(ast.dump(node))

    def range(self, name, skill, base_power, sample):
        """(smallest, largest) magnitude of a combat callback, or None when it does more than calculate."""
        self.actor = {
            "getLevel": sample["level"], "getMagicLevel": sample["magic_level"],
            "getEffectiveSkillLevel": sample["shielding_skill"], "getSkillLevel": sample["attack_skill"],
        }
        first = [sample["attack_skill"], sample["attack_value"], 1] if skill else [sample["level"], sample["magic_level"]]
        try:
            result = self.call(name, [None, *first, base_power])
            return tuple(sorted(abs(value) for value in result))
        except (ValueError, KeyError, TypeError, SyntaxError, ZeroDivisionError):
            return None


# -- shapes
def cells(rows, centre, filled):
    """The cells of an area relative to its centre. The centre itself is left out: both sides write it differently."""
    rows = [list(row) for row in rows]
    found = [(x, y) for y, row in enumerate(rows) for x, cell in enumerate(row) if cell in centre]
    if not found:
        return None
    cx, cy = found[0]
    return frozenset((x - cx, y - cy) for y, row in enumerate(rows) for x, cell in enumerate(row) if cell in filled)


def picture(shape):
    if shape is None:
        return None
    xs, ys = zip(*(shape | {(0, 0)}))
    return "/".join(
        "".join("C" if (x, y) == (0, 0) else "x" if (x, y) in shape else "." for x in range(min(xs), max(xs) + 1))
        for y in range(min(ys), max(ys) + 1)
    )


# -- our side
def walk(value):
    """Every dict, list and scalar below `value`."""
    yield value
    for child in value.values() if isinstance(value, dict) else value if isinstance(value, list) else ():
        yield from walk(child)


class Mine:
    def __init__(self, bundle):
        self.spell = bundle["bundle"]["spell"]
        self.parts = bundle["dependencies"]
        self.key = self.spell["identity"]["key"].removeprefix("candidate:")
        self.native = self.spell["execution"].get("native_behavior")
        everything = list(walk([self.spell, self.parts]))
        words = [value for value in everything if isinstance(value, str)]
        self.looks = {
            kind: {value.split(f"{kind}/")[1] for value in words if f"appearance:{kind}/" in value}
            for kind in ("effect", "missile")
        }
        self.formulas = [value for value in everything if isinstance(value, dict) and "minimum" in value and isinstance(value["minimum"], dict)]
        self.areas = [value["north"] for value in everything if isinstance(value, dict) and "north" in value]
        self.areas += [value["orthogonal"] for value in everything if isinstance(value, dict) and "orthogonal" in value]
        for value in everything:
            area = value.get("area") if isinstance(value, dict) else None
            if isinstance(area, list) and area and isinstance(area[0], (str, list)):
                self.areas.append(area)
        self.numbers = {abs(value) for value in everything if isinstance(value, (int, float)) and not isinstance(value, bool)}
        self.numbers |= {abs(float(value)) for value in words if re.fullmatch(r"-?\d+(\.\d+)?", value)}
        self.text = " ".join(words + [key for value in everything if isinstance(value, dict) for key in value]).lower()
        self.elements = {value["damage_type"] for value in everything if isinstance(value, dict) and "damage_type" in value}
        self.elements |= {value["damage_element"] for value in everything if isinstance(value, dict) and isinstance(value.get("damage_element"), str)}
        self.elements |= {value["element"] for value in everything if isinstance(value, dict) and isinstance(value.get("element"), str)}
        self.elements |= {"energy", "earth"} if "elemental_bond" in " ".join(self.elements) else set()
        self.conditions = {value["condition"]["type"]: value for value in self.parts["effects"] if value["operation"] == "condition"}
        self.removed = {value["removed_condition"] for value in self.parts["effects"] if value["operation"] == "remove_condition"}
        self.created = any(value["operation"] == "create_item" for value in self.parts["effects"])

    def shapes(self):
        for area in self.areas:
            shape = cells(area, {"C", 3, 2, "3", "2"}, {"x", 1, "1"})
            if shape:
                yield shape


def decisions(bundles):
    evidence = Evidence()
    for bundle in bundles:
        mine = Mine(bundle)
        for entry in bundle["manifest"]["entries"]:
            target, rule = entry.get("destination") or "", entry["resolution"]
            if entry["status"] != "mapped" or not DECISION.match(rule):
                continue
            value = bundle["bundle"]
            for part in target.strip("/").split("/")[1:]:
                value = value[int(part)] if isinstance(value, list) else value.get(part) if isinstance(value, dict) else None
            value = tuple(value) if isinstance(value, list) else value
            evidence.add(mine.key, target.removeprefix("/spell/spell/"), value, f"{OURS} manifest, {rule[:170]}")
    return evidence


# -- Crystal's side
Script_ = collections.namedtuple("Script_", "path text calls formulas")


def registered(directory, library):
    """One dict per registered spell: setter -> (arguments, line), plus the file it stands in."""
    for path in sorted(directory.rglob("*.lua")):
        if path.name.startswith("#"):
            continue  # The engine skips these files.
        text = path.read_text(encoding="utf-8", errors="replace")
        _, calls = Script(text).scan()
        script = Script_(path, re.sub(r"--[^\n]*", lambda m: " " * len(m[0]), text), calls, Formulas(text, library))
        open_spells = {}
        for call in calls:
            owner, _, setter = call.name.partition(":")
            if call.name == "Spell":
                carrier = literal(call.args[0]) if call.args else None
                open_spells[None] = {"carrier": carrier, "line": call.line, "script": script}
            elif setter and (owner in open_spells or None in open_spells and setter[:2] != "on"):
                if owner not in open_spells:
                    if owner not in re.findall(r"(\w+)\s*=\s*Spell\(", text):
                        continue
                    open_spells[owner] = open_spells.pop(None)
                if setter == "register":
                    yield open_spells.pop(owner)
                else:
                    open_spells[owner][setter.lower()] = (call.args, call.line)


def setting(row, name, default=None):
    if name not in row:
        return default
    arguments = row[name][0]
    return literal(arguments[0]) if arguments else True


def constants(script, prefix):
    return {name.lower() for name in re.findall(rf"\b{prefix}(\w+)", script.text)}


def compare_body(report, mine, row, place, areas):
    """Everything that the cast does: element, looks, area, formula, conditions, created things."""
    script = row["script"]
    note = f"our native behaviour {mine.native['key']} does not show it" if mine.native else ""

    def differ(field, ours, theirs, reason=""):
        gap = not ours and theirs
        reason = reason or note or ("we have no value" if gap else RULE if field in ("effect", "missile", "area") else "no record states our value")
        report.add(kind, mine.key, field, ours, theirs, OURS, place, "gap" if gap and not mine.native else "unclear", reason)

    kind = "rune" if "rune" in mine.spell else "spell"
    parameters = [call for call in script.calls if call.name.endswith(":setParameter") and len(call.args) == 2]
    fixed = collections.defaultdict(list)
    for call in parameters:
        fixed[str(call.args[0])].append((str(call.args[1]), call.line))

    elements = {value.removeprefix("COMBAT_").removesuffix("DAMAGE").lower() for value, _ in fixed["COMBAT_PARAM_TYPE"] if value.startswith("COMBAT_")}
    elements = {{"healing": "healing", "manadrain": "mana_drain", "lifedrain": "life_drain"}.get(value, value) for value in elements}
    ours = {{"heal": "healing"}.get(value, value) for value in mine.elements}
    if elements - ours and (ours or mine.formulas):
        differ("element", ours, elements)
    for field, prefix in (("effect", "CONST_ME_"), ("missile", "CONST_ANI_")):
        theirs = constants(script, prefix) - {"poff", "none"}
        if theirs - mine.looks[field]:
            differ(field, mine.looks[field], theirs)
        elif mine.looks[field] - theirs - {"poff"} and not re.search(r"DISTANCEEFFECT, \d|EFFECT, \d|Combat\(COMBAT_\w+, \d", script.text) and field == "missile":
            differ(field, mine.looks[field], theirs)

    used = set(re.findall(r"createCombatArea\((\w+)", script.text))
    shapes = list(mine.shapes())
    for name in sorted(used):
        shape = areas.get(name)
        if shape is not None and shape not in shapes:
            best = max(shapes, key=lambda other: len(other & shape), default=None)
            differ("area", picture(best), f"{name} {picture(shape)}")

    power = setting(row, "basepower")
    found = []
    for call in script.calls:
        if call.name.endswith(":setCallback") and len(call.args) == 2 and "VALUE" in str(call.args[0]) and isinstance(call.args[1], str):
            found.append((str(call.args[1]), "SKILL" in str(call.args[0])))
    if "onGetFormulaValues" in script.formulas.functions and not any(name == "onGetFormulaValues" for name, _ in found):
        found.append(("onGetFormulaValues", "CALLBACK_PARAM_SKILLVALUE" in script.text))
    found.sort(key=lambda pair: (pair[0] != "onGetFormulaValues", pair[0]))
    curves = [[script.formulas.range(name, skill, power or 0, sample) for sample in SAMPLES] for name, skill in found]
    readable = [curve for curve in curves if None not in curve]
    if found and not mine.formulas:
        report.add(kind, mine.key, "formula", None, found[0][0], OURS, place, "unclear" if mine.native else "gap", note or "we have no formula")
    elif found and not readable:
        report.add(kind, mine.key, "formula", "expression", found[0][0], OURS, place, "unclear", "Crystal's formula does more than calculate; compare by hand")
    elif found:
        ours = []
        for formula in mine.formulas:
            try:
                ours.append([
                    tuple(sorted(abs(evaluate(formula[end], sample | {"base_power": mine.spell.get("base_power", 0)})) for end in ("minimum", "maximum")))
                    for sample in SAMPLES
                ])
            except (KeyError, ValueError):
                continue
        close = lambda a, b: all(abs(x - y) <= 1 + y * 0.005 for left, right in zip(a, b) for x, y in zip(left, right))
        if ours and not any(close(mine_, theirs) for mine_ in ours for theirs in readable):
            at = lambda curve: "; ".join(f"{low:.0f}-{high:.0f}" for low, high in curve)
            report.add(
                kind, mine.key, "formula", at(ours[0]), at(readable[0]), OURS, place, "unclear",
                "min-max at level/magic/skill 20/15/40; 150/60/90; 600/120/125. The manifest calls our formula a proposal, not accepted truth",
            )

    wanted = {name.lower() for name in re.findall(r"\bCondition\(CONDITION_(\w+)", script.text)}
    for name in sorted(wanted - {"spellcooldown", "spellgroupcooldown"}):
        word = {"attributes": "", "outfit": "", "manashield": "shield"}.get(name, name)
        if name not in mine.conditions and word not in mine.text:
            differ("condition", sorted(mine.conditions), name)
    for value, _ in fixed["COMBAT_PARAM_DISPEL"]:
        name = value.removeprefix("CONDITION_").lower()
        if name not in mine.removed and name not in mine.text:
            differ("removes condition", sorted(mine.removed), name)
    if fixed["COMBAT_PARAM_CREATEITEM"] and not mine.created:
        differ("creates item", None, fixed["COMBAT_PARAM_CREATEITEM"][0][0])
    ticks = [tuple(call.args) for call in script.calls if call.name.endswith(":addDamage") and all(isinstance(literal(a), int) for a in call.args)]
    schedules = [value["condition"]["damage_over_time"] for value in mine.conditions.values() if "damage_over_time" in value["condition"]]
    if ticks and schedules:
        ours = [(tick["count"], tick["interval_ms"], tick["amount"]) for tick in schedules[0].get("fixed_ticks", ())]
        theirs = [(count, interval, abs(amount)) for count, interval, amount in ticks]
        if collections.Counter(ours) != collections.Counter(theirs):
            differ("damage over time", ours, theirs, "count, interval in ms, damage")
    elif ticks:
        differ("damage over time", None, ticks)
    for name, entries in fixed.items():
        if not name.startswith("CONDITION_PARAM_") or name.endswith(("SUBID", "DELAYED", "BUFF_SPELL", "OWNER", "FIELD")):
            continue
        for value, line in entries:
            if not re.fullmatch(r"-?\d+(\.\d+)?", value):
                continue
            number = abs(float(value))
            same = {number, number / 1000, abs(number - 100), number / 100}
            if number > 1 and not same & mine.numbers:
                field = "condition " + name.removeprefix("CONDITION_PARAM_").lower()
                report.add(kind, mine.key, field, None, value, OURS, f"{script.path.as_posix()}:{line}", "unclear", "the number stands nowhere in our spell")


def compare(root, crystal, items):
    bundles = fresh(root / OURS)["bundles"]
    report = Report(decisions(bundles))
    library = crystal / LIBRARY
    formulas = Formulas(library.read_text(encoding="utf-8", errors="replace"))
    formulas.actor = {}
    areas = {}
    for name, value, _ in Script(library.read_text(encoding="utf-8", errors="replace")).scan()[0]:
        if isinstance(value, Table) and name.startswith("AREA_"):
            areas[name] = cells([row.array for row in value.tables()], {2, 3}, {1})

    removed = {slug(change["spell"]) for change in fresh(root / CHANGES)["changes"] if change["field"] == "removed"}
    by_name, by_words, by_rune = {}, {}, {}
    everything = [Mine(bundle) for bundle in bundles]
    for mine in everything:
        if "rune" in mine.spell:
            by_rune[item_id(mine.spell["rune"]["item"])] = mine
        else:
            by_name[slug(mine.spell["name"])] = mine
            by_words[mine.spell.get("words")] = mine
    seen = set()
    for folder in ("spells", "runes"):
        for row in registered(crystal / "data/scripts" / folder, formulas):
            path = row["script"].path
            where = path.relative_to(crystal).as_posix()
            row["script"] = row["script"]._replace(path=path.relative_to(crystal))
            line = lambda setter: f"{where}:{row[setter][1] if setter in row else row['line']}"
            title, words = setting(row, "name"), setting(row, "words")
            rune = row["carrier"] == "rune"
            kind = "rune" if rune else "spell"
            mine = by_rune.get(setting(row, "runeid")) if rune else by_name.get(slug(title)) or by_words.get(words)
            if mine is None:
                grade, reason = "gap", "no such spell in our content"
                if slug(title) in removed and not rune:
                    grade, reason = "deliberate", f"{CHANGES} marks it removed; {SCHEMA} S24/S25"
                elif str(words).startswith("###"):
                    grade, reason = "unclear", "the words cannot be typed: only monsters cast it"
                report.add(kind, "crystal:" + slug(title or path.stem), "exists", None, f"{title} ({words})", OURS, line("name"), grade, reason)
                continue
            seen.add(mine.key)
            spell, need = mine.spell, mine.spell["requirements"]

            def check(field, ours, setter, theirs, label):
                if setter in row and theirs is None:
                    return  # The script computes it.
                report.compare(kind, mine.key, field, ours, theirs, OURS, line(setter), label)

            if not rune:
                check("name", slug(spell["name"]), "name", slug(title), "name")
                check("words", spell.get("words"), "words", words, "words")
                check("costs/mana", spell["costs"]["mana"], "mana", setting(row, "mana", 0), "mana")
                check("costs/soul", spell["costs"]["soul"], "soul", setting(row, "soul", 0), "soul")
            check("requirements/level", need["level"], "level", setting(row, "level", 0), "level")
            check("cooldown_ms", spell["cooldown_ms"], "cooldown", setting(row, "cooldown", 0), "cooldown ms")
            check("reference_spell_id", spell.get("reference_spell_id"), "id", setting(row, "id"), "spell id")
            if "basepower" in row:
                check("base_power", spell.get("base_power"), "basepower", setting(row, "basepower"), "base power")
            check("requirements/premium", need["premium"], "ispremium", setting(row, "ispremium", False), "premium")
            reach = setting(row, "range")
            ability = next(iter(mine.parts["abilities"]), {})
            check("targeting/range_tiles", spell["targeting"].get("range_tiles") or (ability.get("range_tiles") if reach else None) or None, "range", reach, "range")
            their_groups = [value for value in row.get("group", ((), 0))[0] if not isinstance(value, Sym)]
            their_times = [literal(value) for value in row.get("groupcooldown", ((), 0))[0]]
            for at in range(max(len(their_groups), len(spell["groups"]))):
                own = spell["groups"][at] if at < len(spell["groups"]) else {}
                check(f"groups/{at}/group", own.get("group"), "group", their_groups[at] if at < len(their_groups) else None, f"group {at + 1}")
                check(f"groups/{at}/cooldown_ms", own.get("cooldown_ms"), "groupcooldown", their_times[at] if at < len(their_times) else None, f"group {at + 1} cooldown ms")
            theirs = tuple(sorted(slug(str(value).split(";")[0]) for value in row.get("vocation", ((), 0))[0]))
            own = tuple(sorted(need["vocations"]))
            if own != theirs and (theirs or not rune):
                reason = report.evidence.known.get((mine.key, "requirements/vocations"))
                report.add(kind, mine.key, "vocations", own, theirs, OURS, line("vocation"), "deliberate" if reason else "unclear", reason[0][1] if reason else "no record states our value")
            for setter, (group, name, default) in SETTINGS.items():
                holder = spell[group] if group else spell
                check(f"{group}/{name}" if group else name, holder.get(name, default), setter, setting(row, setter, default), name.replace("_", " "))
            if rune:
                for setter, (name, default) in RUNE_SETTINGS.items():
                    check(f"rune/{name}", spell["rune"].get(name), setter, setting(row, setter, default), name.replace("_", " "))
                blocked = [literal(value) for value in row.get("isblocking", ((), 0))[0]]
                solid = blocked[0] if blocked else False
                check("rune/blocking", spell["rune"]["blocking"].get("solid"), "isblocking", solid, "blocked by solid")
            made = next((call for call in row["script"].calls if call.name.endswith(":conjureItem")), None)
            conjure = spell["execution"].get("conjure")
            if made:
                numbers = [literal(value) for value in made.args[:3]]
                ours = [item_id(conjure.get("reagent")) or 0, item_id(conjure["result"]), conjure["count"]] if conjure else None
                place = f"{where}:{made.line}"
                if ours is None:
                    report.add(kind, mine.key, "conjures", None, numbers, OURS, place, "gap", "we conjure nothing")
                else:
                    for label, mine_, theirs_ in zip(("reagent", "conjured item", "conjured count"), ours, numbers):
                        report.compare(kind, mine.key, label, mine_, theirs_, OURS, place)
            compare_body(report, mine, row, f"{where}:{row['line']}", areas)
    for mine in everything:
        if mine.key not in seen:
            twin = next((other for other in everything if other.key in seen and other.spell.get("words") == mine.spell.get("words")), None)
            reason = f"ours has two spells with the words of {twin.key}" if twin and mine.spell.get("words") else "Crystal registers no such spell"
            report.add("rune" if "rune" in mine.spell else "spell", mine.key, "exists", mine.spell["name"], None, OURS, "data/scripts/spells", "unclear", reason)
    return report
