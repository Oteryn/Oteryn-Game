"""Generate battle row click transitions using the MIT OTClient 4.2 callback."""
import argparse
from pathlib import Path

from lupa.lua54 import LuaRuntime

folder = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true")
parser.add_argument("--root", type=Path, help="Check callback against local OTClient 4.2 checkout")
args = parser.parse_args()
source = (folder / "battle.lua").read_text(encoding="utf-8")
if args.root:
    full = (args.root / "modules/game_battle/battle.lua").read_text(encoding="utf-8-sig")
    excerpt = full[full.index("function onBattleButtonMouseRelease("):
                   full.index("\nfunction updateStaticSquare(")]
    if source != excerpt:
        raise SystemExit("OTClient battle callback differs from the reviewed Lua subset")
vm = LuaRuntime(encoding=None, register_eval=False, register_builtins=False)
adapter = (folder / "widget_adapter.lua").read_text(encoding="utf-8")
run = vm.execute((source + "\n" + adapter).encode())
data = run()
if len(data) != 16 or data != run():
    raise SystemExit("Unexpected or non-deterministic battle transition table")
path = folder / "release.table"
if args.check:
    if data != path.read_bytes():
        raise SystemExit("Stale release.table")
else:
    path.write_bytes(data)
print("Verified 32 battle release cases using OTClient Lua 5.4")
