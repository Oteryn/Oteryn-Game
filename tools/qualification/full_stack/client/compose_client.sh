#!/usr/bin/env bash
set +x
set -euo pipefail
umask 077
work=$1 here=$2 game_source=$3
[[ -x "$FULL_STACK_CLIENT_BINARY" && -d "${OTERYN_ASSET_DIR:?Set the pinned client asset root}" ]]
[[ "$FULL_STACK_CHARACTER_ID" =~ ^[0-9a-f-]{36}$ ]]
export OTERYN_CHARACTER_ID="$FULL_STACK_CHARACTER_ID"
export OTERYN_DEV_ROOT="$work/config/ca.pem"
export SSL_CERT_FILE="$work/config/ca.pem"
export FULL_STACK_BROWSER_PIN
FULL_STACK_BROWSER_PIN="$(openssl x509 -in "$work/config/localhost.pem" -pubkey -noout |
  openssl pkey -pubin -outform DER | openssl dgst -sha256 -binary | openssl base64 -A)"
export BROWSER="$here/client/browser_shim.py"
export WGPU_BACKEND=vulkan
export OTERYN_CLIENT_SCENARIO="$work/native.scenario.toml"
cat "$here/client/login.scenario.toml" >"$OTERYN_CLIENT_SCENARIO"
cat >>"$OTERYN_CLIENT_SCENARIO" <<'TOML'

[[steps]]
kind = "await_snapshot"
timeout_seconds = 60

[[steps]]
kind = "move_one_tile"
timeout_seconds = 30

[[steps]]
kind = "logout"
timeout_seconds = 30
TOML

# Exec with private fixture values in the environment, never shell arguments.
for attempt in login relogin; do
  export XDG_CONFIG_HOME="$work/client-$attempt" OTERYN_CLIENT_EVENT_LOG="$work/client-$attempt.jsonl"
  mkdir -m 0700 "$XDG_CONFIG_HOME"
  python3 - "$work" "$FULL_STACK_CLIENT_BINARY" "$game_source" <<'PY' >"$work/client-$attempt.log" 2>&1
import json
import os
import sys
from pathlib import Path

work, binary, game = map(Path, sys.argv[1:])
identity = json.loads((work / "identity.json").read_text())
report = json.loads((work / "portal-report.json").read_text())
account = identity["accounts"][1]
route = report["seed"]["route"]
os.environ.update(
    FSE2E_ACCOUNT_EMAIL=account["email"], FSE2E_ACCOUNT_PASSWORD=account["password"],
    OTERYN_OAUTH_CLIENT_ID=identity["client"], OTERYN_WORLD=route["worldId"],
    OTERYN_CHANNEL=route["channelId"], OTERYN_GATEWAY_URL=report["baseUrls"]["gateway"],
    OTERYN_PLATFORM_URL=json.loads((work / "portal-extra.json").read_text())["OTERYN_PUBLIC_ORIGIN"],
)
os.execvp("xvfb-run", ["xvfb-run", "-a", str(binary.resolve()),
                       "--ui-assets", str(game / "apps/client/installer/ui-assets")])
PY
  python3 - "$OTERYN_CLIENT_EVENT_LOG" "$attempt" <<'PY'
import json
import sys
from pathlib import Path
records = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines()]
events = [record["event"] for record in records]
assert events.count("admitted") == 1 and events.count("logged_out") == 1
assert events.count("move_accepted") == 1
assert (events.index("admitted") < events.index("snapshot_committed")
        < events.index("move_accepted") < events.index("logged_out"))
# The receipt is the server's step result as the play view received it, not a local prediction.
receipt = records[events.index("move_accepted")]["receipt"]
assert receipt["accepted"] is True and receipt["moved"] is True, receipt
assert receipt["reply_count"] >= 1, receipt
assert all(type(receipt[key]) is int for key in ("command_id", "result_server_sequence")), receipt
# The logout step passes only on the server's accepted logout, which ends the session.
assert {"event": "step_ok", "index": 6, "step": "logout"} in records
print(f"Native {sys.argv[2]}: admitted, snapshot committed, move {receipt['command_id']} "
      f"accepted at server sequence {receipt['result_server_sequence']}, logged out")
PY
done
