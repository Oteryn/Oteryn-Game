"""Render the disposable Compose topology using the existing node TOML renderer."""
import hashlib
import ipaddress
import json
import os
import re
import secrets
import subprocess
import sys
import tomllib
from pathlib import Path
from time import time

from node_config import base_documents, quote, service_overlay
from portal_settings import portal_settings

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "game_platform"))
sys.path.insert(0, str(HERE.parent / "node_boot"))
from composition import node_documents  # noqa: E402
from prepare import strip_store  # noqa: E402
from world_config import render_world_config  # noqa: E402

CLIENT = "019a0000-0000-7000-8000-0000000c11e7"
INTERPRETATION = ("nb-profile-1", "nb-ruleset-1", "s3b-content-1", "newhaven-starter-r1")
GAME_PATH = Path("/qualification/config")
GAME_STATE = Path("/qualification/state")
IDENTITIES = {
    "native-evidence": "GAME_AUTH_NATIVE_EVIDENCE_MTLS_CLIENT_IDENTITY",
    "runtime-status": "GAME_AUTH_NATIVE_RUNTIME_STATUS_IDENTITIES",
    "scope-assignment": "GAME_AUTH_NATIVE_SCOPE_ASSIGNMENT_IDENTITIES",
    "bootstrap-intents": "GAME_AUTH_CHARACTER_BOOTSTRAP_INTENT_MTLS_CLIENT_IDENTITY",
    "lcfa": "PORTAL_LCFA_INTERNAL_IDENTITY",
    "journal-items": "PORTAL_PLAYERDATA_JOURNAL_ITEMS_SAN",
    "journal-progress": "PORTAL_PLAYERDATA_JOURNAL_PROGRESS_SAN",
    "character-commands": "PORTAL_CHARACTER_COMMAND_IDENTITIES",
    "character-services": "PORTAL_CHARACTER_SERVICES_IDENTITY",
    "restore-notice": "PORTAL_GAME_RESTORE_NOTICE_IDENTITY",
    "store": "PRODUCTS_ENTITLEMENTS_STORE_MTLS_CLIENT_IDENTITY",
    "premium": "PRODUCTS_ENTITLEMENTS_PREMIUM_SNAPSHOT_MTLS_CLIENT_IDENTITY",
    "loyalty-snapshot": "PRODUCTS_ENTITLEMENTS_LOYALTY_SNAPSHOT_MTLS_CLIENT_IDENTITY",
    "loyalty-stream": "PRODUCTS_ENTITLEMENTS_LOYALTY_STREAM_MTLS_CLIENT_IDENTITY",
    "coins": "PORTAL_GAME_COINS_IDENTITIES",
    "sanctions": "PORTAL_SANCTION_EXPORT_IDENTITY",
    "security-revocations": "PORTAL_SECURITY_REVOCATION_EXPORT_IDENTITY",
    "public-projections": "PORTAL_PUBLIC_PROJECTIONS_SAN",
}


def private_write(path, text):
    path.write_text(text)
    path.chmod(0o600)


def openssl(*args):
    return subprocess.check_output(["openssl", *map(str, args)], stderr=subprocess.DEVNULL)


def certificates(work):
    config = work / "config"
    config.mkdir()
    (config / "admission").mkdir(mode=0o700)
    (work / "portal-state").mkdir()
    (work / "edge").mkdir()
    key, ca = work / "ca.key", config / "ca.pem"
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-nodes", "-days", "2", "-subj", "/CN=Full-Stack-Local-CA",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign", "-keyout", key, "-out", ca)
    for role in ("localhost", *IDENTITIES):
        server = role == "localhost"
        san = "DNS:localhost,DNS:edge,IP:127.0.0.1" if server else f"DNS:{identity(role)}"
        leaf_key = config / f"{role}.key"
        csr, ext = work / "tls.csr", work / "tls.ext"
        openssl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                "-nodes", "-subj", f"/CN={role}", "-keyout", leaf_key, "-out", csr)
        ext.write_text(f"subjectAltName={san}\nbasicConstraints=critical,CA:FALSE\n"
                       f"keyUsage=critical,digitalSignature\nextendedKeyUsage={'serverAuth' if server else 'clientAuth'}\n")
        openssl("x509", "-req", "-in", csr, "-CA", ca, "-CAkey", key, "-CAcreateserial",
                "-days", "2", "-extfile", ext, "-out", config / f"{role}.pem")
    for name in ("portal-pg", "game-pg", "game-runtime", "game-control", "gateway"):
        private_write(config / f"{name}-password", secrets.token_hex(32))
    token = (config / "gateway-password").read_bytes()
    private_write(config / "gateway-hash", hashlib.sha256(token).hexdigest() + "\n")


def identity(role):
    return f"{role}.game.e2e.oteryn.test"


def read_test_env(work):
    return dict(line.split("=", 1) for line in (work / "platform-e2e/test.env").read_text().splitlines()
                if line and not line.startswith("#") and "=" in line)


def write_env(path, settings):
    if any(not value.isascii() or "\n" in value or "\r" in value for value in settings.values()):
        raise ValueError("invalid container environment value")
    private_write(path, "".join(f"{name}={value}\n" for name, value in settings.items()))


def capacity_settings(environ):
    """Settings of a disposable load-test stack. Every other stack keeps the Platform defaults."""
    project = environ.get("COMPOSE_PROJECT_NAME", "")
    if not environ.get("FULL_STACK_CAPACITY_ACCOUNTS") or not project.startswith("ofs-capacity-"):
        return {}
    settings = {}
    budget = environ.get("CAPACITY_PLATFORM_ADMISSIONS_PER_MINUTE")
    if budget:
        if not budget.isascii() or not budget.isdigit() or not 1 <= int(budget) <= 600:
            raise ValueError("invalid capacity admission budget")
        settings["PORTAL_NATIVE_ADMISSION_REQUESTS_PER_MINUTE"] = budget
    peers = environ.get("FULL_STACK_CAPACITY_TRUSTED_PEERS")
    if peers:
        trusted = ",".join(str(ipaddress.IPv4Address(peer)) for peer in peers.split(","))
        settings["TRUSTED_PROXIES"] = settings["GATEWAY_TRUSTED_PROXIES"] = trusted
    return settings


def portal_config(work, origin, callback, world, channel, database, account_a, account_b):
    files = work / "config"
    settings = portal_settings(origin, "/fixture/ca.pem")
    settings.update({
        "OTERYN_SMTP_HOST": "edge",
        "OTERYN_SMTP_PORT": "18465",
    })
    private_write(work / "portal-extra.json", json.dumps(settings))
    bindings = {
        "runtime-status": [f"{world}/{channel}"],
        "scope-assignment": [f"{world}/{channel}"],
        "character-commands": [],
        "coins": [],
    }
    peers = {name: json.dumps({identity(role): bindings[role]}) if role in bindings else identity(role)
             for role, name in IDENTITIES.items()}
    config = read_test_env(work)
    config.update(settings)
    config.update(peers)
    password = (files / "portal-pg-password").read_text()
    config.update({
        "OTERYN_DATABASE_URL": f"postgresql://game_platform_admin:{password}@platform-pg/{database}",
        "OTERYN_ACCOUNT_LOGIN": "true",
        "OTERYN_STATIC_DIR": "/app/static",
        "OTERYN_BIND": "0.0.0.0:18080",
        "OTERYN_INTERNAL_TLS_BIND": "0.0.0.0:18543",
        "OTERYN_INTERNAL_TLS_CERT_FILE": "/fixture/localhost.pem",
        "OTERYN_INTERNAL_TLS_KEY_FILE": "/fixture/localhost.key",
        "OTERYN_INTERNAL_TLS_CLIENT_CA_FILE": "/fixture/ca.pem",
        "GAME_AUTH_NATIVE_EVIDENCE_HIGH_WATER_DIRECTORY": "/portal-state/witness",
        "PORTAL_NATIVE_PROTOCOL3_ENABLED": "true",
        "PORTAL_NATIVE_ADMISSION_BIND": "127.0.0.1:18091",
        "PORTAL_NATIVE_ADMISSION_GRANTS_ENABLED": "true",
        "PORTAL_GATEWAY_TOKEN_SHA256_FILE": "/fixture/gateway-hash",
        "OTERYN_PLATFORM_BASE_URL": "http://127.0.0.1:18091",
        "OTERYN_PLATFORM_SERVICE_TOKEN_FILE": "/fixture/gateway-password",
        "GATEWAY_LISTEN_ADDR": "0.0.0.0:18090",
        "GATEWAY_NATIVE_LOGIN_ENABLED": "true",
        "GATEWAY_NATIVE_PROTOCOL3_ENABLED": "true",
        "GATEWAY_RELEASE_PORT": "18092",
        "PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED": "false",
        "OTERYN_MFA_KEY": secrets.token_hex(32),
        "PORTAL_OAUTH_CONFIG": json.dumps({
            "enabled": True, "clients": [{"client_id": CLIENT, "redirect_uris": [callback]}],
        }),
    })
    config.update(capacity_settings(os.environ))
    (work / "portal-state/witness").mkdir()
    write_env(files / "portal.env", config)
    accounts = [{"accountId": account, "email": f"fse-{secrets.token_hex(8)}@example.invalid",
                 "password": secrets.token_urlsafe(48)} for account in (account_a, account_b)]
    private_write(work / "identity.json", json.dumps({"accounts": accounts, "client": CLIENT}))
    signup = {"email": f"fse-{secrets.token_hex(12)}@example.invalid", "password": secrets.token_urlsafe(48)}
    private_write(work / "new-account.json", json.dumps(signup))
    digest = hashlib.sha1(signup["password"].encode(), usedforsecurity=False).hexdigest()
    private_write(work / "signup-prefix", digest[:5].upper())
    ready = work / "edge/portal-extra.tmp"
    private_write(ready, json.dumps(settings))
    ready.replace(work / "edge/portal-extra.json")


def bootstrap_intent(account, world, operation, name):
    profile, ruleset, content, starter = INTERPRETATION
    return {
        "accountId": account, "targetWorldId": world, "operationId": operation,
        "profileRevision": profile, "rulesetRevision": ruleset, "contentRevision": content,
        "starterTemplateRevision": starter, "requestedName": name,
        "requestedSex": "Female", "requestedVocation": "Knight",
    }


def validate_bootstrap_intent(args, result):
    if any(result.get(key) != args[key] for key in ("operationId", "accountId", "targetWorldId")):
        raise ValueError("Platform bootstrap intent binding mismatch")


def verify_route(work, seed):
    expected = json.loads((work / "route-input.json").read_text())
    route = json.loads((work / "seed/route.json").read_text())
    if any(route.get(key) != value for key, value in expected.items()):
        raise ValueError("Platform route identity differs from the requested scope or endpoint")
    if not re.fullmatch(r"rt\.1\.[0-9a-f]{32}", route.get("routeRevision", "")):
        raise ValueError("Platform route revision has an unexpected format")
    status, result = seed(expected)
    if status != 0 or result != route:
        raise ValueError("Platform route replay changed the record")
    conflict = {**expected, "port": expected["port"] % 65535 + 1}
    status, result = seed(conflict)
    if status != 2 or result.get("error") != "conflict":
        raise ValueError("Platform accepted a conflicting route port")
    status, result = seed(expected)
    if status != 0 or result != route:
        raise ValueError("Platform route changed after the conflict")


def verify_compose_route(work, compose):
    def seed(args):
        reply = subprocess.run(
            [*compose, "run", "--rm", "--no-deps", "-T", "platform-init", "seed", "route", json.dumps(args)],
            stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=15, check=False,
        )
        return reply.returncode, json.loads(reply.stdout)

    verify_route(work, seed)


def seed_plan(work, world, channel, game_port):
    accounts = json.loads((work / "identity.json").read_text())["accounts"]
    route = {"worldId": world, "channelId": channel, "host": "127.0.0.1",
             "port": int(game_port), "tlsServerName": "localhost", "version": 1}
    private_write(work / "route-input.json", json.dumps(route))
    return [
        ("accountA", "account", accounts[0]),
        ("accountB", "account", accounts[1]),
        ("world", "world", {"worldId": world, "name": "Entry", "region": "local"}),
        ("nativeClient", "oauth-native-client", {"clientId": CLIENT}),
        ("channel", "channel", {"worldId": world, "channelId": channel}),
        # The client directory lists only channels with display metadata.
        ("channelDirectory", "channel-directory", {
            "worldId": world, "channelId": channel, "name": "Entry-1", "pvpType": "OPTIONAL_PVP",
            "region": "local",
        }),
        ("route", "route", route),
        ("characterServiceCredit", "coin-credit", {
            "accountId": accounts[0]["accountId"], "operationId": "019a0000-0000-7000-8000-0000000c1200",
            "amount": 200,
        }),
        ("admission", "signing-custody", {"directory": "/portal-state/admission", "purpose": "fresh_admission"}),
    ]


def seed_report(work, database, internal, gateway):
    files = work / "config"
    results = work / "seed"
    seed = {file.stem: json.loads(file.read_text()) for file in sorted(results.glob("*.json"))}
    custody = seed.pop("admission")["env"]
    keys = ("PORTAL_NATIVE_ADMISSION_KEY_CUSTODY_FILE", "PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE")
    for name, filename in zip(keys, ("admission-custody.bin", "admission-wrapping.key"), strict=True):
        if custody[name] != f"/portal-state/admission/{filename}":
            raise ValueError("unexpected custody path")
        # Platform opens its lock for writing in the parent directory.
        (work / "portal-state/admission" / filename).replace(files / "admission" / filename)
    with (files / "portal.env").open("a") as output:
        for name in keys:
            output.write(f"{name}={custody[name]}\n")
    report = {
        "database": database, "baseUrls": {"internal": f"https://127.0.0.1:{internal}",
                                           "gateway": f"http://127.0.0.1:{gateway}"},
        "caFile": str(files / "ca.pem"), "seed": seed,
        "clients": {role: {"san": identity(role), "cert": str(files / f"{role}.pem"),
                           "key": str(files / f"{role}.key")} for role in IDENTITIES},
    }
    private_write(work / "portal-report.json", json.dumps(report))


def report_endpoints(work, internal, gateway):
    path = work / "portal-report.json"
    report = json.loads(path.read_text())
    report["baseUrls"] = {"internal": f"https://127.0.0.1:{int(internal)}",
                          "gateway": f"http://127.0.0.1:{int(gateway)}"}
    private_write(path, json.dumps(report))


def game_config(work, portal_ip, pg_ip, pin_path):
    report = json.loads((work / "portal-report.json").read_text())
    # The shared composition uses the report's internal address for the operator.
    report["baseUrls"]["internal"] = f"https://{portal_ip}:18543"
    route = report["seed"]["route"]
    pin = json.loads(pin_path.read_text())
    text, ops = base_documents(
        GAME_PATH, 1001, 5432, 17181, route["worldId"], route["channelId"], INTERPRETATION[2],
        int(time()), f"{portal_ip}:18543",
        listener_host="0.0.0.0", database_ip=pg_ip, required_capabilities=(11, 18, 21, 30),
    )
    text, assignment = node_documents(report, text, GAME_PATH)
    assignment = assignment.replace('endpoint = "127.0.0.1:18543"', f'endpoint = "{portal_ip}:18543"')
    config = work / "config"
    node = config / "node.toml"
    for directory in ("run", "audit", "character", "state"):
        replacement = GAME_STATE / directory if directory != "state" else GAME_STATE / "operator"
        text = text.replace(f"{GAME_PATH}/{directory}/", f"{replacement}/").replace(
            f'{GAME_PATH}/{directory}"', f'{replacement}"')
        ops = ops.replace(f'{GAME_PATH}/{directory}"', f'{replacement}"')
    private_write(node, text)
    strip_store(node)
    settings = json.loads((work / "portal-extra.json").read_text())
    text = node.read_text()
    roster = tomllib.loads(text)["platform"]["account_characters"]
    text = text.replace('map_revision = "map-s3b-1"', f'map_revision = {quote(pin["digest"])}')
    start = pin["entry_start"]
    bundle = render_world_config(pin, "/opt/oteryn-game/world.otbundle", start["x"], start["y"], start["floor"])
    private_write(node, text + "\n" + bundle + service_overlay(
        GAME_PATH, settings["PORTAL_CHARACTER_COMMAND_SOURCE_AUTHORITY"],
        settings["PORTAL_CHARACTER_SERVICES_PROJECTION_AUTHORITY"], roster["epoch_fence_file"],
    ))
    private_write(config / "ops.toml", ops)
    private_write(config / "assignment-report.toml", assignment)
    password = (config / "game-pg-password").read_text()
    private_write(config / "game-migration-url", f"postgresql://game_admin:{password}@game-pg/oteryn_node_boot")


def main():
    mode, raw_work, *args = sys.argv[1:]
    work = Path(raw_work)
    if mode == "certificates":
        certificates(work)
    elif mode == "portal":
        portal_config(work, *args)
    elif mode == "bootstrap":
        print(json.dumps(bootstrap_intent(*args)))
    elif mode == "check-bootstrap":
        validate_bootstrap_intent(json.loads(args[0]), json.load(sys.stdin))
    elif mode == "check-route":
        verify_compose_route(work, args)
    elif mode == "seed":
        for label, entity, value in seed_plan(work, *args):
            print(label, entity, json.dumps(value, separators=(",", ":")), sep="\t")
    elif mode == "report":
        seed_report(work, *args)
    elif mode == "endpoints":
        report_endpoints(work, *args)
    elif mode == "game":
        game_config(work, *args[:2], Path(args[2]))
    else:
        raise ValueError("unknown fixture step")


if __name__ == "__main__":
    os.umask(0o077)
    try:
        main()
    except (KeyError, OSError, ValueError, subprocess.SubprocessError):
        sys.exit("Full-stack Compose fixture rendering failed")
