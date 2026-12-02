#!/usr/bin/env python3
"""Prepare and consume private inputs for the pinned portal-rs harness."""
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import subprocess
import sys
import time
from urllib.parse import urlsplit
from uuid import UUID


def uuid7():
    random_bits = secrets.randbits(76)
    return UUID(int=((time.time_ns() // 1_000_000) << 80)
                | (7 << 76) | ((random_bits >> 64) << 64)
                | (2 << 62) | (random_bits & ((1 << 62) - 1)))


def prepare(work, binary, account, email, world, channel, port, client, operation, name, *revisions):
    binary = Path(binary)
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError("invalid portal executable")
    custody = work / "portal/secrets/admission-custody"
    custody_args = {"directory": str(custody), "purpose": "fresh_admission"}
    recovery = subprocess.check_output(["openssl", "genpkey", "-algorithm", "ED25519"])
    public = subprocess.check_output(["openssl", "pkey", "-pubout", "-outform", "DER"], input=recovery)
    route = dict(worldId=world, channelId=channel, host="127.0.0.1",
                 port=int(port), tlsServerName="localhost", version=1)
    intent = dict(zip(("profileRevision", "rulesetRevision", "contentRevision",
                       "starterTemplateRevision"), revisions, strict=True))
    intent.update(accountId=account, targetWorldId=world, operationId=operation,
                  requestedName=name, requestedSex="Female", requestedVocation="Knight")
    steps = [
        ("account", "account", dict(accountId=account, email=email, password=os.environ["ACCOUNT_PASSWORD"])),
        ("world", "world", dict(worldId=world, name="Local", region="local")),
        ("channel", "channel", dict(worldId=world, channelId=channel)),
        ("route", "route", route),
        ("nativeClient", "oauth-native-client", dict(clientId=client)),
        ("custody", "signing-custody", custody_args),
        ("recoveryTrust", "signing-trust", dict(
            issuer="urn:oteryn:platform:game-recovery", purpose="existing_actor_recovery",
            keyId="login-local-recovery", publicKeyHex=public[-32:].hex())),
        ("nativeEvidence", "native-evidence", {}),
        ("intent", "bootstrap-intent", intent),
    ]
    (work / "seed-plan.json").write_text(json.dumps({"steps": [
        dict(name=label, entity=entity, args=args) for label, entity, args in steps
    ]}))
    oauth = dict(enabled=True, clients=[dict(client_id=client,
                  redirect_uris=["http://127.0.0.1:18099/callback"])])
    q = shlex.quote
    # Upstream starts serve before applying the plan. Provision the same custody
    # first so serve can open it. Return that real seed result when the plan
    # reaches the same step, since the running issuer holds the custody lock.
    launcher = work / "portal-exec"
    launcher.write_text(f'''#!/usr/bin/env bash
set -euo pipefail
set +x
export PORTAL_OAUTH_CONFIG={q(json.dumps(oauth))}
if [[ "${{1:-}}" == serve ]]; then
  # Browser login is served here. Enabling it for Worker requires SMTP.
  export OTERYN_ACCOUNT_LOGIN=true
  {q(str(binary))} seed signing-custody {q(json.dumps(custody_args, separators=(",", ":")))} > {q(str(work / "custody-result.json"))}
  export PORTAL_NATIVE_ADMISSION_GRANTS_ENABLED=true
  export PORTAL_NATIVE_ADMISSION_KEY_CUSTODY_FILE={q(str(custody / "admission-custody.bin"))}
  export PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE={q(str(custody / "admission-wrapping.key"))}
elif [[ "${{1:-}}" == seed && "${{2:-}}" == signing-custody ]]; then
  [[ "${{3:-}}" == {q(json.dumps(custody_args, separators=(",", ":")))} ]]
  exec cat {q(str(work / "custody-result.json"))}
fi
exec {q(str(binary))} "$@"
''')
    launcher.chmod(0o700)


def validate_report(report, work):
    root = (work / "portal").resolve()
    if report["status"] != "ready" or Path(report["outputDirectory"]).resolve() != root:
        raise ValueError("unexpected portal output")
    urls = report["baseUrls"]
    for kind, scheme in (("public", "http"), ("internal", "https"), ("gateway", "http")):
        url = urlsplit(urls[kind])
        if url.scheme != scheme or not url.port or url.netloc != f"127.0.0.1:{url.port}" or url.path or url.query or url.fragment:
            raise ValueError("invalid portal listener")
    if report["internalServerName"] != "localhost":
        raise ValueError("invalid portal TLS server name")
    clients = report["clients"]
    roles = ("native-evidence", "bootstrap-intents", "runtime-status", "scope-assignment", "lcfa")
    identities = [clients[role]["san"] for role in roles]
    if len(set(identities)) != len(roles) or not all(
            re.fullmatch(r"[a-z0-9.-]+", san) and san.startswith(role + ".")
            for role, san in zip(roles, identities, strict=True)):
        raise ValueError("invalid portal identities")
    paths = [report["caFile"]]
    paths += [clients[role][kind] for role in roles for kind in ("cert", "key")]
    resolved = [Path(p).resolve() for p in paths]
    if len(set(resolved)) != len(resolved) or not all(p.is_relative_to(root) and p.is_file() for p in resolved):
        raise ValueError("missing or overlapping portal certificates")
    plan = {s["name"]: s["args"] for s in json.loads((work / "seed-plan.json").read_text())["steps"]}
    seed = report["seed"]
    for name, fields in {
        "account": ("accountId", "email"), "world": ("worldId",), "channel": ("worldId", "channelId"),
        "route": tuple(plan["route"]), "nativeClient": ("clientId",), "custody": ("purpose",),
        "recoveryTrust": ("purpose", "keyId"), "intent": ("operationId", "accountId", "targetWorldId"),
    }.items():
        if any(seed[name][field] != plan[name][field] for field in fields):
            raise ValueError("portal seed binding mismatch")
    if [(s["step"], s["error"]) for s in report["pending"]] != [("nativeEvidence", "not_applicable")]:
        raise ValueError("unexpected pending portal seed")
    if not re.fullmatch(r"rt\.1\.[0-9a-f]{32}", seed["route"]["routeRevision"]):
        raise ValueError("invalid portal route revision")
    return roles


def configure(work, base, uid):
    report = json.loads((work / "portal/report.json").read_text())
    roles = validate_report(report, work)

    def install(source, dest, owner):
        subprocess.run(["sudo", "install", "-o", owner, "-m", "0600", str(source), str(dest)],
                       check=True, capture_output=True)

    node = base / "node/secrets"
    ops = base / "ops"
    for role in roles:
        client = report["clients"][role]
        dest, owner = (ops, "root") if role == "scope-assignment" else (node, uid)
        for key, suffix in (("cert", "crt"), ("key", "key")):
            install(client[key], dest / f"{role}.{suffix}", owner)
    for directory, owner in ((node, uid), (ops, "root")):
        install(report["caFile"], directory / "platform-roots.pem", owner)
    for role in ("runtime-status", "bootstrap-intents", "lcfa"):
        install(report["clients"][role]["cert"], ops / f"{role}.crt", "root")
    route = report["seed"]["route"]
    identity = report["clients"]["runtime-status"]["san"]
    endpoint = urlsplit(report["baseUrls"]["internal"]).netloc
    peer = report["internalServerName"]
    report_config = work / "report.toml"
    report_config.write_text(f'''endpoint = "{endpoint}"
peer_name = "{peer}"
trust_roots_file = "{ops}/platform-roots.pem"
client_certificate_file = "{ops}/scope-assignment.crt"
client_key_file = "{ops}/scope-assignment.key"
assignment_epoch = 1
other_producer_certificate_files = ["{ops}/lcfa.crt", "{ops}/bootstrap-intents.crt"]
[node_certificate_files]
"{identity}" = "{ops}/runtime-status.crt"
[[scope]]
world_id = "{route['worldId']}"
channel_id = "{route['channelId']}"
node_identities = ["{identity}"]
''')
    install(report_config, ops / "report.toml", "root")
    values = dict(PLATFORM_ENDPOINT=endpoint, PLATFORM_PEER=peer, RUNTIME_IDENTITY=identity,
                  ROUTE_REVISION=route["routeRevision"], LL_PLATFORM_URL=report["baseUrls"]["public"],
                  LL_GATEWAY_URL=report["baseUrls"]["gateway"])
    (work / "portal.vars").write_text("".join(f"{k}={shlex.quote(v)}\n" for k, v in values.items()))


def main():
    command, *args = sys.argv[1:]
    if command == "ids":
        for _ in range(5):
            print(uuid7())
    elif command == "binary":
        print(Path(json.loads(Path(args[0]).read_text())["target_directory"]) / "debug/oteryn-portal")
    elif command == "prepare":
        prepare(Path(args[0]), *args[1:])
    elif command == "report":
        configure(Path(args[0]), Path(args[1]), args[2])
    else:
        raise ValueError("unknown command")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.SubprocessError):
        sys.exit("login-local portal preparation or report validation failed")
