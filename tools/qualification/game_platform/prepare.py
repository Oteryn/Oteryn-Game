#!/usr/bin/env python3
"""Private per-run input for the upstream harness, never an identity SQL writer."""
import json
import os
import re
import secrets
import shlex
import socket
import sys
from contextlib import ExitStack
from pathlib import Path


PORT_NAMES = (
    "NODE_BOOT_GAME_PORT",
    "NODE_BOOT_PG_PORT",
    "NODE_BOOT_PLATFORM_PORT",
    "GAME_PLATFORM_PLATFORM_PG_PORT",
    "GAME_PLATFORM_HTTP_PORT",
    "GAME_PLATFORM_INTERNAL_PORT",
    "GAME_PLATFORM_ADMISSION_PORT",
    "GAME_PLATFORM_GATEWAY_PORT",
    "GAME_PLATFORM_CALLBACK_PORT",
    "GAME_PLATFORM_NATIVE_PORT",
)


def select_ports(environment, names=PORT_NAMES):
    """Choose distinct loopback TCP ports, preserving caller-supplied values."""
    explicit = {
        name: int(environment[name])
        for name in (*names, "NODE_BOOT_PVP_GAME_PORT")
        if name in environment
    }
    if any(not 1024 <= port <= 65535 for port in explicit.values()):
        raise ValueError("invalid_listener_port")
    used = set(explicit.values())
    if len(used) != len(explicit):
        raise ValueError("duplicate_listener_port")

    ports = {}
    with ExitStack() as probes:
        for name in names:
            if name in explicit:
                ports[name] = explicit[name]
                continue
            while True:
                probe = probes.enter_context(socket.socket())
                probe.bind(("127.0.0.1", 0))
                port = probe.getsockname()[1]
                if port not in used:
                    used.add(port)
                    ports[name] = port
                    break
    return ports


def portal_binary(work):
    metadata = json.loads((work / "portal-meta.json").read_text())
    # The artifact branch writes this path only after exact-producer verification.
    binary = Path(metadata["executable"]) if "executable" in metadata else Path(metadata["target_directory"]) / "debug/oteryn-portal"
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError("real_portal_binary_missing")
    return binary


def launcher_exports(path):
    if not path:
        return ""
    settings = json.loads(Path(path).read_text())
    if not isinstance(settings, dict):
        raise ValueError("invalid_portal_environment")
    for name, value in settings.items():
        if not re.fullmatch(r"(?:OTERYN|PORTAL|PRODUCTS|GAME_AUTH)_[A-Z0-9_]+|SSL_CERT_FILE", name) or not isinstance(value, str) or "\0" in value:
            raise ValueError("invalid_portal_environment")
    return "".join(f"export {name}={shlex.quote(value)}\n" for name, value in settings.items())


def strip_store(path):
    # composition.py emits a regular TOML table. Keep the surrounding tables
    # and existing file permissions when Store is omitted.
    node = Path(path)
    text = node.read_text()
    node.write_text(re.sub(r"(?ms)^\[platform\.store\][ \t]*\n.*?(?=^\[|\Z)", "", text))


def main():
    if sys.argv[1] == "--strip-store":
        strip_store(sys.argv[2])
        return
    work = Path(sys.argv[1])
    account_a, account_b, world, channel, fresh, recovery, fresh_id, recovery_id = sys.argv[2:10]
    platform_revision = sys.argv[10]
    if not re.fullmatch(r"[0-9a-f]{40}", platform_revision):
        raise ValueError("invalid_platform_revision")
    binary = portal_binary(work)
    store = os.environ.get("FULL_STACK_STORE", "1")
    if store not in ("0", "1"):
        raise ValueError("invalid_store_mode")
    character_services = os.environ.get("FULL_STACK_E2E") == "1" and store == "0"
    callback_port = int(os.environ.get("GAME_PLATFORM_CALLBACK_PORT", "18099"))
    if not 1024 <= callback_port <= 65535:
        raise ValueError("invalid_callback_port")
    callback = f"http://127.0.0.1:{callback_port}/callback"
    native_port = int(os.environ.get("GAME_PLATFORM_NATIVE_PORT", "18100"))
    if not 1024 <= native_port <= 65535:
        raise ValueError("invalid_native_port")
    client = "019a0000-0000-7000-8000-0000000c11e7"
    suffix = secrets.token_hex(8)
    accounts = [
        {"accountId": account_a, "email": f"gpe2e-a-{suffix}@example.invalid", "password": secrets.token_urlsafe(48)},
        {"accountId": account_b, "email": f"gpe2e-b-{suffix}@example.invalid", "password": secrets.token_urlsafe(48)},
    ]
    extra_accounts = sys.argv[11:]
    if len(extra_accounts) not in (0, 2):
        raise ValueError("reference_accounts_missing")
    for label, account in zip(("c", "d"), extra_accounts):
        accounts.append({"accountId": account, "email": f"gpe2e-{label}-{suffix}@example.invalid", "password": secrets.token_urlsafe(48)})
    steps = [{"name": name, "entity": "account", "args": args} for name, args in zip(["accountA", "accountB", "accountC", "accountD"], accounts)]
    steps += [
        {"name": "world", "entity": "world", "args": {"worldId": world, "name": "Entry", "region": "local"}},
        {"name": "nativeClient", "entity": "oauth-native-client", "args": {"clientId": client}},
        {"name": "freshTrust", "entity": "signing-trust", "args": {"purpose": "fresh_admission", "keyId": fresh_id, "publicKeyHex": fresh}},
        {"name": "recoveryTrust", "entity": "signing-trust", "args": {"issuer": "urn:oteryn:platform:game-recovery", "purpose": "existing_actor_recovery", "keyId": recovery_id, "publicKeyHex": recovery}},
        {"name": "channel", "entity": "channel", "args": {"worldId": world, "channelId": channel}},
        {"name": "route", "entity": "route", "args": {"worldId": world, "channelId": channel, "host": os.environ.get("NODE_BOOT_PUBLIC_HOST") or "127.0.0.1", "port": int(os.environ["NODE_BOOT_GAME_PORT"]), "tlsServerName": "localhost", "version": 1}},
    ]
    steps.append({"name": "routeReplay", "entity": "route", "args": steps[-1]["args"].copy()})
    (work / "route-input.json").write_text(json.dumps(steps[-1]["args"]))
    if store == "1":
        catalogue = Path(__file__).resolve().parents[3] / "rulesets/economy/store/platform-catalogue.json"
        steps.append({"name": "storeCatalog", "entity": "store-catalog", "args": {"file": str(catalogue)}})
        for index, account in enumerate(accounts, 1):
            steps.append({"name": f"storeCredit{index}", "entity": "coin-credit", "args": {
                "accountId": account["accountId"],
                "operationId": f"019a0000-0000-7000-8000-000000c01{index:03x}", "amount": 1000,
            }})
        # The second reference wallet also buys furniture, a mount, an outfit and a hireling.
        for index, account in enumerate(accounts[3:] * 2):
            steps.append({"name": f"storeWalletTopUp{index + 1}", "entity": "coin-credit", "args": {
                "accountId": account["accountId"],
                "operationId": f"019a0000-0000-7000-8000-000000c02{index:03x}", "amount": 1000,
            }})
    if character_services:
        steps.append({"name": "characterServiceCredit", "entity": "coin-credit", "args": {
            "accountId": account_a,
            "operationId": "019a0000-0000-7000-8000-0000000c1200",
            "amount": 200,
        }})
    (work / "seed-plan.json").write_text(json.dumps({"steps": steps}))
    (work / "identity.json").write_text(json.dumps({"accounts": accounts, "callback": callback, "client": client,
        "native_origin": f"https://127.0.0.1:{native_port}", "portal_binary": str(binary)}))
    (work / "oauth.json").write_text(json.dumps({"enabled": True, "clients": [{"client_id": client, "redirect_uris": [callback]}]}))
    custody = work / "portal" / "secrets" / "admission-custody"
    custody_args = shlex.quote(json.dumps({"directory": str(custody), "purpose": "fresh_admission"}))
    launcher = work / "portal-exec"
    # The native launcher bypasses Compose and the upstream allowlist omits purchase and unit kinds.
    launcher.write_text("#!/usr/bin/env bash\nset -euo pipefail\nset +x\n"
                        "export OTERYN_ACCOUNT_MFA=true APP_ENV=testing\n"
                        "export OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED=true\n"
                        "export OTERYN_NATIVE_DEVICE_PROJECTION_AUTHORITY=oteryn-game-e2e\n"
                        f"export OTERYN_NATIVE_TLS_BIND=127.0.0.1:{native_port}\n"
                        'export OTERYN_NATIVE_TLS_CERT_FILE="$OTERYN_INTERNAL_TLS_CERT_FILE"\n'
                        'export OTERYN_NATIVE_TLS_KEY_FILE="$OTERYN_INTERNAL_TLS_KEY_FILE"\n'
                        f"export PORTAL_OAUTH_CONFIG=\"$(cat {shlex.quote(str(work / 'oauth.json'))})\"\n"
                        f"{launcher_exports(os.environ.get('GAME_PLATFORM_PORTAL_ENV_FILE'))}"
                        'if [[ "${1:-}" == serve ]]; then\n'
                        f"  export PLATFORM_BUILD_REVISION={shlex.quote(platform_revision)}\n"
                        '  export OTERYN_ACCOUNT_LOGIN=true\n'
                        f'  export PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED={"true" if store == "1" else "false"}\n'
                        '  export PRODUCTS_ENTITLEMENTS_STORE_ENABLED_UNIT_KINDS=\'["ITEM","COSMETIC","SERVICE"]\'\n'
                        '  export PORTAL_COIN_MARKET_ENABLED=true PORTAL_COIN_TRANSFERS_ENABLED=true\n'
                        f"  {shlex.quote(str(binary))} seed signing-custody {custody_args} > {shlex.quote(str(work / 'custody-result.json'))}\n"
                        f"  export PORTAL_NATIVE_ADMISSION_KEY_CUSTODY_FILE={shlex.quote(str(custody / 'admission-custody.bin'))}\n"
                        f"  export PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE={shlex.quote(str(custody / 'admission-wrapping.key'))}\n"
                        '  [[ "$(stat -c %s "$PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE")" == 32 ]]\n'
                        '  [[ "$(stat -c %a "$PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE")" == 600 ]]\n'
                        '  export PORTAL_NATIVE_ADMISSION_GRANTS_ENABLED=true\n'
                        'fi\n'
                        f"exec {shlex.quote(str(binary))} \"$@\"\n")
    launcher.chmod(0o700)


if __name__ == "__main__":
    try:
        if sys.argv[1:] == ["--select-ports"]:
            for name, port in select_ports(os.environ).items():
                print(f"{name}={port}")
        else:
            main()
    except (OSError, ValueError, KeyError) as error:
        # Only a fixed internal error may escape; never render input values.
        if isinstance(error, ValueError) and str(error) == "real_portal_binary_missing":
            print("real_portal_binary_missing", file=sys.stderr)
            sys.exit(3)
        print("game_platform_prepare_failed", file=sys.stderr)
        sys.exit(1)
