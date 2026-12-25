#!/usr/bin/env python3
"""Capture pinned BossLever candidates without evaluating arbitrary Lua.

This tool emits source facts, including explicit incomplete/unknown closures.
Only the existing ContentActivationController can qualify a runtime template.
Run with the exact Crystal checkout and the existing compiled creature profile
document; generated candidates never insert a gameplay catalogue row.
"""
import argparse
import ast
import hashlib
import json
import re
import sys
from pathlib import Path

REPOSITORY_ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPOSITORY_ROOT / "tools/content-migration"))
import boss_reward_item_profiles
import m26_endgame_capture

PIN = "201189f871d23597b82caf88fd611454a2ddefb8"
POSITION = r"Position\(\s*(-?\d+)\s*,\s*(-?\d+)\s*,\s*(-?\d+)\s*\)"

def sha(value):
    return hashlib.sha256(value).hexdigest()

def number(expression):
    if (duration := m26_endgame_capture.duration_ratio(expression)) is not None:
        return duration
    node = ast.parse(expression.strip(), mode="eval").body
    def visit(value):
        if isinstance(value, ast.Constant) and type(value.value) is int:
            return value.value
        if isinstance(value, ast.BinOp) and isinstance(value.op, ast.Mult):
            return visit(value.left) * visit(value.right)
        raise ValueError("only literal integers and source multiplication are admitted")
    result = visit(node)
    if not 0 <= result <= 2**32 - 1:
        raise ValueError("source integer outside supported bounds")
    return result

def table(text, marker):
    match = re.search(marker + r"\s*=\s*\{", text)
    if not match:
        return None
    start = match.end() - 1
    depth, quote, escaped = 0, None, False
    for index in range(start, len(text)):
        char = text[index]
        if quote:
            if escaped: escaped = False
            elif char == "\\": escaped = True
            elif char == quote: quote = None
            continue
        if char in "\"'": quote = char
        elif char == "{": depth += 1
        elif char == "}":
            depth -= 1
            if not depth: return text[start:index+1]
    return None

def position(text, marker):
    found = re.search(marker + r"\s*=\s*" + POSITION, text or "")
    return [int(value) for value in found.groups()] if found else None

def policy(config, name, default):
    return m26_endgame_capture.last_policy(config, name, default, number)

def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()

def native_callback_closure(key, profiles):
    """Only a complete pinned native donor capture can close an empty hook set.

    Canary47df sugar_daddy.lua:97-132 has only native attacks/defenses and no
    event scripts or summons. Crystal boss_lever.lua:241 always installs the
    implemented BossLeverOnDeath callback; a missing native hook is not ignored.
    """
    raw = (REPOSITORY_ROOT / boss_reward_item_profiles.PATH).read_bytes()
    if sha(raw) != boss_reward_item_profiles.CAPTURE_SHA256:
        raise ValueError("BOSS_NATIVE_CALLBACK_CAPTURE_DRIFT")
    closure = json.loads(raw)["callback_closure"]
    if (key != closure["creature_key"] or key not in profiles
            or sha(canonical(profiles[key])) != closure["native_profile_sha256"]):
        return [], False
    if (closure["source_events"] != [] or closure["source_summons"] is not False
            or closure["required_callbacks"] != ["BossLeverOnDeath"]):
        raise ValueError("BOSS_NATIVE_CALLBACK_CLOSURE")
    return closure["required_callbacks"], True


PALE_WORM_LEVER = "data-global/scripts/actions/bosses_levers/the_pale_worm.lua"
PALE_WORM_WITNESSES = {
    PALE_WORM_LEVER: "d26c37627eaf922735cbe96dea69b5c9aa5a3e49e7cd752071ead44d88ffdd65",
    "data-global/monster/quests/feaster_of_souls/the_pale_worm.lua":
        "4ff8b78b833cd5423dbb55b6345a5782b99a4dd91aeb1eb61d80aa5124ac038b",
    "data-global/scripts/quests/feaster_of_souls/creaturescripts_pale_worm_death.lua":
        "3e4946ec861f3476c843976b296f51068923891454a75f63708c6f9b53c550a1",
}


def pale_worm_callback_closure(root, path, key, profiles):
    """Select the Poltergeist encounter and its outfit callback on the pinned lever."""
    return (path.relative_to(root).as_posix() == PALE_WORM_LEVER
            and key == "oteryn:creature.the_pale_worm"
            and key in profiles and all(
                (root / name).is_file() and sha((root / name).read_bytes()) == digest
                for name, digest in PALE_WORM_WITNESSES.items()
            ))


# Exact selected Crystal source bodies. Canary's dangling iksupanBossesDeath
# attachment is not a selected Crystal callback and grants no extra consumer.
GALTHEN_CLOSURES = {
    "oteryn:creature.ahau": (
        "data-global/scripts/quests/adventures_of_galthen/actions_ahau.lua",
        "637e8b3bac91884d5fc64be387847de05c5ad5fdaa2283134fd6f5777777911d",
        "data-global/monster/bosses/ahau.lua",
        "7cadc3ac4adc02a216df390e566704317470fc359c895de735041c296368e8c6",
        "bcbcb86ca93364c98266cadf211cc5db18492ead42df59a04b57fe412e24f2c2",
        [34002, 31706, 10],
    ),
    "oteryn:creature.mitmah_vanguard": (
        "data-global/scripts/quests/adventures_of_galthen/actions_mitmah_vanguard.lua",
        "47896b61cb0b2d1a4f04c72c9330cce5a4e3a885a1069117eeab5cf5150c170a",
        "data-global/monster/bosses/mitmah_vanguard.lua",
        "bb631589f2d316ad907ed3a2fa0bdfacbae29d0fe9ab1909805e39e6c0e8855e",
        "3d929403724200e6852bf8013f3bfc4aa6c73fb7b940f872fc260aa12143e6fa",
        None,
    ),
}


def galthen_callback_closure(root, path, key, profiles):
    proof = GALTHEN_CLOSURES.get(key)
    if proof is None:
        return None
    lever, lever_hash, monster, monster_hash, profile_hash, trigger = proof
    monster_path = root / monster
    if (path.relative_to(root).as_posix() != lever
            or sha(path.read_bytes()) != lever_hash
            or not monster_path.is_file()
            or sha(monster_path.read_bytes()) != monster_hash
            or key not in profiles or sha(canonical(profiles[key])) != profile_hash):
        return None
    return {"monster_path": monster, "monster_sha256": monster_hash}, trigger


# Crystal 201189f the_primal_menace.lua:66-69,339-347 and the two
# death handlers: the_primal_ordeal/creaturescripts_the_primal_menace_killed.lua:1-3,21
# and primal_ordeal_quest/bosses_killed.lua:6-7,18. These are source facts, not native support.
PRIMAL_HOOK_BLOBS = {
    "data-global/monster/quests/primal_ordeal_quest/the_primal_menace.lua": "76adae125dd1f8eb099878b6fa5f8b96f91445e8",
    "data-global/scripts/quests/the_primal_ordeal/creaturescripts_the_primal_menace_killed.lua": "3cafb041e31f9f068b2ec118af2b5575aee6d2bc",
    "data-global/scripts/quests/primal_ordeal_quest/bosses_killed.lua": "cb0c34b64010470546b125959f2a63690bedb64b",
}


def capture_primal_hooks(root):
    sources = []
    for name, expected in PRIMAL_HOOK_BLOBS.items():
        path = root / name
        if not path.is_file():
            return [], False
        raw = path.read_bytes()
        actual = hashlib.sha1(b"blob " + str(len(raw)).encode() + b"\0" + raw).hexdigest()
        if actual != expected:
            return [], False
        clean = re.sub(r"--\[\[.*?\]\]", "", raw.decode(), flags=re.DOTALL)
        sources.append(re.sub(r"--[^\n]*", "", clean))
    monsters = [text for text in sources if table(text, r"\bmonster\.events") is not None]
    if len(monsters) != 1:
        return [], False
    events = re.findall(r'"([^"\n]+)"', table(monsters[0], r"\bmonster\.events"))
    declared = {name for text in sources for name in re.findall(r'CreatureEvent\("([^"\n]+)"\)', text)}
    think = re.search(r"\bmType\.onThink\s*=\s*function", monsters[0]) is not None
    hooks = sorted(set(events) | ({"mType.onThink"} if think else set()))
    return hooks, bool(events) and set(events).issubset(declared) and think


LORD_RETRO_LEVER = "data-global/scripts/quests/25_years_of _tibia_quest/lever_lord_retro.lua"
LORD_RETRO_CLOSURE = {
    LORD_RETRO_LEVER: "b3e08d16e0fa5fb52c83825dcdaa4e3cd20d6f26305d339f32cbd7ead43e38d1",
    "data-global/monster/bosses/lord_retro.lua": "82f6409daf1b48e7f9b751463e301cb29e09e0bb7265f21a74147cd26c2493bc",
    "data-global/scripts/quests/25_years_of _tibia_quest/lord_retro_death.lua": "019afff6aac0e7ad9bd6e53edfb60ecf79094ab5a8393594238ac37c5ae78545",
}


def lord_retro_callbacks(root):
    # Exact Crystal bodies bind the monster's sole custom event to the native outfit consumer.
    if all((root / path).is_file() and sha((root / path).read_bytes()) == digest
           for path, digest in LORD_RETRO_CLOSURE.items()):
        return ["BossLeverOnDeath", "LordRetroMonsterDeath"], True
    return [], False


HERALD_LEVER = "data-global/scripts/quests/targuna/actions_herald_lever.lua"
HERALD_LEVER_SHA256 = "8fef4f405b5b497c9c1dbc50326e5169f876545107108beee324005f370412db"
HERALD_CALLBACK_SOURCES = {
    "data-global/monster/targuna/bosses/herald_of_fire.lua":
        "38bf20dc215b1711707694b2a099120bd0e39ab79fbf073fa17e0cbeded51162",
    "data-global/scripts/quests/targuna/creaturescripts_herald_of_fire.lua":
        "901ad3192582e0a4237d321b774dfbf8bf8fca4892a262a4fb23684a8d43e534",
}


def herald_callback_facts(root):
    for name, digest in HERALD_CALLBACK_SOURCES.items():
        file = root / name
        if not file.is_file() or sha(file.read_bytes()) != digest:
            return [], False
    return ["TargunaHeraldDeath", "TargunaHeraldImmunity"], True


def capture(root, path, profiles, defaults, *, configuration=None):
    raw = path.read_bytes()
    text = raw.decode()
    # Comments carry examples and cannot define gameplay candidates.
    clean = re.sub(r"--\[\[.*?\]\]", "", text, flags=re.DOTALL)
    clean = re.sub(r"--[^\n]*", "", clean)
    if not re.search(r"\bBossLever\s*\(", clean):
        return None
    config = table(clean, r"\blocal\s+config") if configuration is None else configuration[1]
    boss = table(config or "", r"\bboss")
    name = re.search(r'\bname\s*=\s*"([^"\n]+)"', boss or "")
    key = "oteryn:creature." + re.sub(r"[^a-z0-9]+", "_", name.group(1).lower()).strip("_") if name else None
    players = table(config or "", r"\bplayerPositions")
    pairs = re.findall(r"\{\s*pos\s*=\s*"+POSITION+r"\s*,\s*teleport\s*=\s*"+POSITION, players or "")
    lever = [[int(v) for v in pair[:3]] for pair in pairs]
    entry = [[int(v) for v in pair[3:]] for pair in pairs]
    area = table(config or "", r"\bspecPos")
    blockers = []
    if not config: blockers.append("nonliteral_or_multiple_configuration")
    for hook in ["createFunction", "onUseExtra", "encounter", "exitTeleporter"]:
        if re.search(r"\b"+hook+r"\s*=", config or ""): blockers.append("config."+hook)
    # Crystal 201189f actions/bosses_levers/the_primal_manace.lua:19 explicitly
    # retains the default cooldown. Only that literal is a qualified no-op.
    disabled = re.search(r"\bdisableCooldown\s*=\s*([^,\n}]+)", config or "")
    if disabled and disabled.group(1).strip() != "false":
        blockers.append("config.disableCooldown")
    if not m26_endgame_capture.empty_monsters(table(config or "", r"\bmonsters")): blockers.append("extra_monster_closure")
    if "zone:addArea" in (clean if configuration is None else config): blockers.append("additional_zone_closure")
    if configuration is None and len(re.findall(r"\bBossLever\s*\(",clean)) != 1: blockers.append("multiple_lever_constructors")
    hooks, callbacks_known = native_callback_closure(key, profiles)
    if pale_worm_callback_closure(root, path, key, profiles):
        # FeasterOfSoulsBossDeath is the sibling quest's storage callback.
        # This projection selects the Poltergeist reward and lever lifecycle.
        hooks, callbacks_known = ["BossLeverOnDeath", "paleWormDeath"], True
    galthen = galthen_callback_closure(root, path, key, profiles)
    if galthen is not None:
        hooks, callbacks_known = ["BossLeverOnDeath"], True
        # Only the pinned, typed Ahau SimpleTeleport is supported, never a
        # general exitTeleporter expression or another custom configuration.
        if galthen[1] is not None:
            blockers.remove("config.exitTeleporter")

    if path.relative_to(root).as_posix() == LORD_RETRO_LEVER:
        hooks, callbacks_known = lord_retro_callbacks(root)
    if key == "oteryn:creature.faceless_bane":
        monster = root/"data-global/monster/quests/the_dream_courts/bosses/faceless_bane.lua"
        callbacks = root/"data-global/scripts/quests/the_dream_courts/creaturescripts_faceless_bane.lua"
        if monster.exists() and callbacks.exists():
            events = table(monster.read_text(), r"\bmonster\.events") or ""
            hooks = sorted(set(re.findall(r'"([^"\n]+)"',events)+re.findall(r'(?:CreatureEvent|registerEvent)\("([^"\n]+)"\)',callbacks.read_text())))
            callbacks_known = True
    if key == "oteryn:creature.the_primal_menace":
        hooks, callbacks_known = capture_primal_hooks(root)
    if key == "oteryn:creature.goshnar_s_spite" and configuration is not None:
        hooks, callbacks_known = m26_endgame_capture.spite_hooks(root, table)
    boss_position = position(boss, r"\bposition")
    herald = path.relative_to(root).as_posix() == HERALD_LEVER and sha(raw) == HERALD_LEVER_SHA256
    if herald:
        # The pinned createFunction only returns Game.createMonster with this
        # literal local, using the same extended and force flags as BossLever.
        boss_position = position(clean, r"\blocal\s+HERALD_SPAWN")
        blockers.remove("config.createFunction")
        hooks, callbacks_known = herald_callback_facts(root)
    row = {
        "path":path.relative_to(root).as_posix(),"sha256":sha(raw),
        "line":text.count("\n",0,text.find("local config") if configuration is None else
            re.search(r"\b"+re.escape(configuration[0])+r"\s*=\s*\{",text).start())+1,
        "boss_name":name.group(1) if name else None,"creature_key":key,
        "boss_position":boss_position,"lever_positions":lever,"entry_positions":entry,
        "zone_from":position(area,r"\bfrom"),"zone_to":position(area,r"\bto"),
        "exit_position":position(config,r"\bexit"),"blockers":blockers,
        "required_callbacks":hooks,"callbacks_known":callbacks_known,
        "native_profile_sha256":sha(canonical(profiles[key])) if key in profiles else None,
    }
    if galthen is not None:
        row["source_callback_closure"] = galthen[0]
        row["source_exit_teleporter"] = galthen[1]
    if herald and callbacks_known:
        # creaturescripts_herald_of_fire.lua:5-7,51-58. The exit exists only
        # after the actual source boss dies.
        monster_path = "data-global/monster/targuna/bosses/herald_of_fire.lua"
        row["source_callback_closure"] = {
            "monster_path": monster_path,
            "monster_sha256": HERALD_CALLBACK_SOURCES[monster_path],
        }
        row["source_exit_teleporter"] = [32496, 32661, 15]
    for target, source, default in [
        ("minimum_players","minPlayers",1),("minimum_level","requiredLevel",0),
        ("cooldown_seconds","timeToFightAgain",defaults["cooldown"]),
        ("time_limit_seconds","timeToDefeat",defaults["timeout"]),("after_kill_seconds","timeAfterKill",60),
    ]:
        try: row[target] = policy(config or "",source,default)
        except (ValueError,SyntaxError): row[target]=None;blockers.append("nonliteral."+source)
    if herald:
        # The custom createFunction bypasses BossLeverOnDeath registration.
        row["after_kill_seconds"] = 0
    row["complete_literal_layout"] = bool(name and row["boss_position"] and lever and row["zone_from"] and row["zone_to"] and row["exit_position"])
    return row

def capture_records(root, path, profiles, defaults):
    if path.relative_to(root).as_posix() in m26_endgame_capture.ENDGAME_PATHS:
        m26_endgame_capture.verify_source_file(path.relative_to(root).as_posix(), path.read_bytes())
    if path.relative_to(root).as_posix() == m26_endgame_capture.SOUL_PATH:
        configurations = m26_endgame_capture.soul_configurations(path.read_bytes(), table)
        return [capture(root, path, profiles, defaults, configuration=configuration)
                for configuration in configurations]
    row = capture(root, path, profiles, defaults)
    return [row] if row else []

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--source-root",type=Path,required=True)
    parser.add_argument("--native-profiles",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--update-endgame",action="store_true",
                        help="replace only the seven SHA-verified M26 source files in an existing capture")
    parser.add_argument("--update-galthen",action="store_true",
                        help="replace only the two pinned Galthen source files in an existing capture")
    parser.add_argument("--update-lord-retro", action="store_true",
                        help="replace only the pinned Lord Retro candidate")
    parser.add_argument("--update-herald",action="store_true",
                        help="replace only the pinned Herald lever capture")
    parser.add_argument("--update-pale-worm",action="store_true",
                        help="regenerate the exact pinned Poltergeist encounter candidate")
    args=parser.parse_args()
    config=(args.source_root/"config.lua.dist").read_text()
    defaults={key:number(re.search(r"^"+name+r"\s*=\s*([^\n-]+)",config,re.MULTILINE).group(1))
        for key,name in [("cooldown","bossDefaultTimeToFightAgain"),("timeout","bossDefaultTimeToDefeat")]}
    profiles={r["profile"]["target"]["key"]:r for r in json.loads(args.native_profiles.read_bytes())["records"]}
    records=[]
    paths=sorted(args.source_root.rglob("*.lua"))
    if args.update_endgame or args.update_galthen or args.update_lord_retro or args.update_herald or args.update_pale_worm:
        existing=json.loads(args.output.read_bytes())
        if (existing["schema"] != "OTERYN_CRYSTAL_BOSS_LEVER_CANDIDATES/v1"
                or existing["source_repository"] != "zimbadev/crystalserver"
                or existing["source_revision"] != PIN):
            raise ValueError("M26_CAPTURE_SOURCE_MISMATCH")
        selected=set(m26_endgame_capture.ENDGAME_PATHS) if args.update_endgame else set()
        if args.update_galthen:
            selected.update(proof[0] for proof in GALTHEN_CLOSURES.values())
        if args.update_lord_retro:
            if ("oteryn:creature.lord_retro" not in profiles
                    or not lord_retro_callbacks(args.source_root)[1]):
                raise ValueError("LORD_RETRO_CALLBACK_SOURCE_MISMATCH")
            selected.add(LORD_RETRO_LEVER)
        if args.update_herald:
            if not herald_callback_facts(args.source_root)[1]:
                raise ValueError("HERALD_CALLBACK_SOURCE_MISMATCH")
            selected.add(HERALD_LEVER)
        if args.update_pale_worm:
            selected.add(PALE_WORM_LEVER)
            if not pale_worm_callback_closure(args.source_root, args.source_root / PALE_WORM_LEVER,
                                              "oteryn:creature.the_pale_worm", profiles):
                raise ValueError("PALE_WORM_SOURCE_MISMATCH")
        paths=[args.source_root/name for name in sorted(selected)]
        for path in paths:
            if not any(row["path"] == path.relative_to(args.source_root).as_posix()
                       and row["sha256"] == sha(path.read_bytes()) for row in existing["records"]):
                raise ValueError("M26_SOURCE_SUBSTITUTION:"+str(path))
        records=[row for row in existing["records"] if row["path"] not in selected]
    for path in paths:
        records.extend(capture_records(args.source_root,path,profiles,defaults))
    records.sort(key=lambda row:(row["path"],row["line"]))
    if len({(row["path"],row["line"]) for row in records}) != len(records):
        raise ValueError("BOSS_DUPLICATE_SOURCE_CAPTURE")
    output={"schema":"OTERYN_CRYSTAL_BOSS_LEVER_CANDIDATES/v1","source_repository":"zimbadev/crystalserver","source_revision":PIN,
        "defaults_source":"config.lua.dist:658-659;data/libs/functions/boss_lever.lua:63-76","records":records}
    args.output.parent.mkdir(parents=True,exist_ok=True)
    args.output.write_bytes(canonical(output)+b"\n")
    print(json.dumps({"records":len(records),"complete_literal_layouts":sum(r["complete_literal_layout"] for r in records),"output_sha256":sha(args.output.read_bytes())}))

if __name__ == "__main__": main()
