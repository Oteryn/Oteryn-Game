"""Check the installed supervisor socket route or exercise its preflight locally."""

import argparse
import configparser
import json
import os
from pathlib import Path
import shlex
import socket
import subprocess
import tempfile


def dry_run():
    directory = Path(__file__).resolve().parent
    unit = configparser.ConfigParser(interpolation=None)
    unit.read(directory / "oteryn-host-supervisor@.service")
    service = unit["Service"]
    if service.get("PrivateTmp") != "yes":
        raise SystemExit("FAIL: supervisor must retain PrivateTmp=yes")
    preflight = service.get("ExecStartPre")
    if not preflight:
        raise SystemExit("FAIL: supervisor starts without checking postgres_socket in its namespace")
    python, isolated, helper, installed_config = shlex.split(preflight)
    if installed_config != "/etc/oteryn/host-lifecycle.toml":
        raise SystemExit("FAIL: preflight must use the supervisor's installed config")

    # An existing directory with no visible endpoint models PrivateTmp's /tmp.
    with tempfile.TemporaryDirectory(prefix="adm03-", dir="/tmp") as work:
        route = Path(work)
        config = route / "host-lifecycle.toml"
        config.write_text(f'postgres_socket = "{route}"\n', encoding="utf-8")
        cmd = [python, isolated, directory / Path(helper).name, config]
        env = {**os.environ, "PGPORT": "55432"}
        missing = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=5)
        if (
            missing.returncode != 1
            or "not reachable from the supervisor service" not in missing.stderr
            or str(route / ".s.PGSQL.55432") not in missing.stderr
        ):
            raise SystemExit(f"FAIL: expected a socket visibility error, got {missing.stderr!r}")
        print("PASS: existing directory with a hidden or missing socket is rejected")

        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as listener:
            listener.bind(str(route / ".s.PGSQL.55432"))
            listener.listen()
            subprocess.run(cmd, env=env, check=True, timeout=5)
            listener.settimeout(1)
            peer, _ = listener.accept()
            peer.close()
        print("PASS: visible Unix socket is connected using the service port")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument(
        "relay", nargs=argparse.REMAINDER,
        help="command that submits one signed status preview and prints its verified receipt",
    )
    args = parser.parse_args()
    if args.dry_run and not args.relay:
        dry_run()
        return
    if not args.dry_run and args.relay[:1] == ["--"] and len(args.relay) > 1:
        result = subprocess.run(args.relay[1:], stdout=subprocess.PIPE, timeout=100)
        if result.returncode:
            raise SystemExit(f"FAIL: status preview relay exited {result.returncode}")
        try:
            receipt = json.loads(result.stdout)
        except ValueError:
            raise SystemExit("FAIL: relay did not return a JSON receipt") from None
        if not isinstance(receipt, dict):
            raise SystemExit("FAIL: relay did not return a JSON receipt object")
        if receipt.get("status") != "succeeded" or not isinstance(receipt.get("impact"), dict):
            raise SystemExit(
                "FAIL: expected a successful status preview with impact, "
                f"got status={receipt.get('status')!r}, error={receipt.get('error')!r}"
            )
        print("PASS: installed supervisor returned status preview impact")
        return
    parser.error("use --dry-run or -- RELAY_COMMAND [ARGS...]")


if __name__ == "__main__":
    main()
