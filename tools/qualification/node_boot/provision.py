"""Root-only node-boot control request; carries no proof or database credential."""

import argparse
import json
import re
import socket
import time
import uuid


NAMED_ITEM = re.compile(r"item-([1-9][0-9]{0,9})-(?:[1-9]|1[0-9]|20)")
PROFILES = (
    "house-g01",
    "house-g01-build",
    "c05-exiva",
    "c10-sorcerer",
    "c17b-sorcerer",
    "c11-knight",
    "c11-unassigned",
    "c12-monk",
    "c16c-sorcerer",
    "c20c-gold",
    "c20c-knight",
    "c20c-sorcerer",
    "druid",
    "explorer",
    "f5-c13",
    "f5-c17a",
    "f5-c17c",
    "f5-c17d",
    "f5-c18a",
    "i12",
    "knight",
    "knight-underlevel",
    "levitate",
    "magic-rope",
    "monk",
    "paladin",
    "premium",
    "s08-knight",
    "s08-sorcerer",
    "s13-party",
    "sorcerer",
    "w10-primal",
    "g35-knight",
    "w11-boss-chains",
    "w20b-light",
)
CREATURE_KEY = re.compile(r"[A-Za-z0-9:._/-]{1,128}")
SPAWNED = re.compile(rb"spawned [0-9a-f]{32} [0-9]+\n")
FORGE_SPAWN = re.compile(
    r"[A-Za-z0-9:._/-]{1,128} -?[0-9]{1,10} -?[0-9]{1,10} -?[0-9]{1,5}"
    r" (?:influenced [1-5]|fiendish)"
)


def _request(socket_path, line, limit):
    """One control exchange; returns up to `limit` answer bytes plus one overflow-detecting byte."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as control:
        deadline = time.monotonic() + 20
        control.settimeout(20)
        control.connect(socket_path)
        control.sendall(line.encode("ascii"))
        control.shutdown(socket.SHUT_WR)
        answer = bytearray()
        while len(answer) <= limit:
            control.settimeout(max(0.001, deadline - time.monotonic()))
            if time.monotonic() >= deadline:
                raise TimeoutError("qualification provisioning deadline exceeded")
            chunk = control.recv(limit + 1 - len(answer))
            if not chunk:
                break
            answer.extend(chunk)
        return answer


def provision(socket_path, session, profile):
    identifier = uuid.UUID(session)
    item = NAMED_ITEM.fullmatch(profile)
    valid_profile = (profile in PROFILES or profile == "item-3031-100"
                     or (item is not None and int(item[1]) <= 0xFFFFFFFF))
    if identifier.version != 7 or str(identifier) != session or not valid_profile:
        raise ValueError("invalid qualification request")
    answer = _request(socket_path, f"qualify {session} {profile}\n", 64)
    if answer != b"qualified\n":
        # repr escapes control/non-ASCII bytes; the 65th byte only detects overflow.
        raise RuntimeError(
            "node refused qualification provisioning: "
            f"node_answer={bytes(answer[:64])!r} truncated={len(answer) > 64}"
        )


def spawn(socket_path, session, creature_key):
    """Places one creature next to the session's actor; only a qualification-mode node serves it.

    Returns the node answer `spawned <entity identity hex> <generation>`; a refusal raises with
    the exact `rejected reason=<token>` answer.
    """
    if not CREATURE_KEY.fullmatch(creature_key):
        raise ValueError("invalid qualification spawn request")
    return _spawn(socket_path, session, "spawn", creature_key)


def spawn_at(socket_path, session, arguments):
    tile, _, key = arguments.partition(":")
    if not re.fullmatch(r"-?[0-9]{1,10},-?[0-9]{1,10},-?[0-9]{1,5}", tile) or not re.fullmatch(r"[a-zA-Z0-9:._/-]{1,128}", key):
        raise ValueError("invalid qualification spawn tile or creature")
    return _spawn(socket_path, session, "spawn-at", f"{tile} {key}")


def spawn_forge(socket_path, session, arguments):
    """Place a classified creature at the requested local x, y, floor."""
    if not FORGE_SPAWN.fullmatch(arguments):
        raise ValueError("invalid qualification Forge spawn request")
    _, x, y, floor, *_ = arguments.split(" ")
    if not (
        -(2**31) <= int(x) < 2**31
        and -(2**31) <= int(y) < 2**31
        and -(2**15) <= int(floor) < 2**15
    ):
        raise ValueError("invalid qualification Forge spawn position")
    return _spawn(socket_path, session, "spawn-forge", arguments)


def _spawn(socket_path, session, command, arguments):
    identifier = uuid.UUID(session)
    if (
        identifier.version != 7
        or str(identifier) != session
    ):
        raise ValueError("invalid qualification spawn request")
    answer = bytes(_request(socket_path, f"{command} {session} {arguments}\n", 128))
    if not SPAWNED.fullmatch(answer):
        raise RuntimeError(
            f"node refused qualification spawn: node_answer={answer[:128]!r} "
            f"truncated={len(answer) > 128}"
        )
    return answer.decode("ascii").rstrip("\n")


def inspect_damage(socket_path, session, target):
    identifier = uuid.UUID(session)
    if identifier.version != 7 or str(identifier) != session or not re.fullmatch(r"[0-9a-f]{32} [1-9][0-9]{0,19}", target):
        raise ValueError("invalid qualification damage inspection")
    answer = bytes(_request(socket_path, f"inspect-damage {session} {target}\n", 128))
    if not re.fullmatch(rb"damage [0-9]{1,20} [0-9a-f]{32}\n", answer):
        raise RuntimeError(f"node refused qualification damage inspection: {answer[:128]!r}")
    return answer.decode("ascii").rstrip("\n")


def inspect_forge(socket_path, session):
    identifier = uuid.UUID(session)
    if identifier.version != 7 or str(identifier) != session:
        raise ValueError("invalid qualification Forge census session")
    limit = 128 * 1024
    answer = _request(socket_path, f"inspect-forge {session}\n", limit)
    if len(answer) > limit:
        raise RuntimeError("qualification Forge census exceeded response limit")
    if answer.startswith(b"rejected "):
        raise RuntimeError(f"node refused qualification Forge census: {bytes(answer[:128])!r}")
    census = json.loads(answer)
    if not isinstance(census, list):
        raise RuntimeError("qualification Forge census is not an array")
    return census


def arm_taming_draw(socket_path, session, command):
    identifier = uuid.UUID(session)
    if identifier.version != 7 or str(identifier) != session or not 0 < command < 2**64:
        raise ValueError("invalid qualification taming draw request")
    answer = bytes(_request(socket_path, f"qualify-taming-draw {session} {command}\n", 64))
    if answer != b"armed\n":
        raise RuntimeError(f"node refused qualification taming draw: {answer[:64]!r}")
    return "armed"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", required=True)
    parser.add_argument("--session", required=True)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--profile", choices=PROFILES)
    group.add_argument("--spawn", metavar="CREATURE_KEY")
    group.add_argument("--spawn-at", metavar="X,Y,Z:CREATURE_KEY")
    group.add_argument("--spawn-forge", metavar='"KEY X Y FLOOR {influenced STACKS|fiendish}"')
    group.add_argument("--taming-draw", type=int, metavar="COMMAND_ID")
    group.add_argument("--inspect-damage", metavar="TARGET")
    group.add_argument("--inspect-forge", action="store_true")
    args = parser.parse_args()
    if args.spawn is not None:
        print(spawn(args.socket, args.session, args.spawn))
    elif args.spawn_at is not None:
        print(spawn_at(args.socket, args.session, args.spawn_at))
    elif args.spawn_forge is not None:
        print(spawn_forge(args.socket, args.session, args.spawn_forge))
    elif args.taming_draw is not None:
        print(arm_taming_draw(args.socket, args.session, args.taming_draw))
    elif args.inspect_damage is not None:
        print(inspect_damage(args.socket, args.session, args.inspect_damage))
    elif args.inspect_forge:
        print(json.dumps(inspect_forge(args.socket, args.session), separators=(",", ":")))
    else:
        provision(args.socket, args.session, args.profile)
