"""Refresh or verify all ported OTClient Lua modules, then check OTUI geometry."""
import argparse
from pathlib import Path
import subprocess
import sys

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, help="Local MIT OTClient 4.2 source checkout")
    parser.add_argument("--check", action="store_true", help="Compare without writing generated tables")
    args = parser.parse_args()
    base = Path(__file__).resolve().parent
    opts = ["--check"] if args.check else []
    if args.root:
        opts += ["--root",str(args.root.resolve())]
        for name in ("actionbar.otui","sideactionbar.otui"):
            original = args.root/"modules/game_actionbar/otui"/name
            if original.read_text(encoding="utf-8-sig") != (base/name).read_text(encoding="utf-8"):
                raise SystemExit(f"{name} differs from the reference checkout")
    for module in ("", "battle", "console", "hotkeys"):
        generator = base/module/"generate.py"
        subprocess.run([sys.executable,str(generator),*opts],check=True)
    subprocess.run([sys.executable,"build_support/test_import_otui.py"],cwd=base.parents[1],check=True)

if __name__=="__main__":
    main()
