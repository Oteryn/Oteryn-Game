"""Generate Bevy scroll transitions from MIT OTClient 4.2 (Python + lupa.lua54)."""
import argparse
from pathlib import Path
from lupa.lua54 import LuaRuntime

folder = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true")
parser.add_argument("--root", type=Path, help="Compare the ported functions to the original checkout")
args = parser.parse_args()
source = (folder/"ActionBarOptions.lua").read_text(encoding="utf-8")
if args.root:
    full = (args.root/"modules/game_actionbar/logics/ActionBarOptions.lua").read_text(encoding="utf-8-sig")
    excerpt = (full[full.index("local function getFirstVisibleButton("):full.index("function resizeLockButtons(")]
               + full[full.index("function moveActionButtons("):full.index("function changeLockStatus(")])
    if excerpt != source:
        raise SystemExit("OTClient action bar source differs from the reviewed Lua subset")
vm = LuaRuntime(encoding=None, register_eval=False, register_builtins=False)
adapter = (folder/"widget_adapter.lua").read_text(encoding="utf-8")
run = vm.execute((source+"\n"+adapter).encode())
slots = 50
data = run(slots)
if len(data) != slots*(slots+1)*(slots+2)//6*4:
    raise SystemExit("Unexpected number of transitions")
path = folder/"actionbar.table"
if args.check:
    if data != path.read_bytes():
        raise SystemExit("Stale actionbar.table")
else:
    path.write_bytes(data)
print(f"Verified {len(data)} transitions on both axes with the OTClient Lua functions")
