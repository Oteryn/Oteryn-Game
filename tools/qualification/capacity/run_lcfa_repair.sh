#!/usr/bin/env bash
# One authorized hosted receipt; no production, registry writes, or build fallback.
set +x
set -Eeuo pipefail
umask 077
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
harness="$here/../full_stack/docker.sh"
driver="${1:?missing validated native client}"
out="${2:?missing private receipt directory}"
base=ca4a171c35e4e3715a3048a95e7ea4a5ac605b92

[[ "${GITHUB_ACTIONS:-}" == true && "${GITHUB_REF:-}" == refs/heads/capacity-lcfa-fix-20261220 ]]
[[ "$GAME_SOURCE_SHA" =~ ^[0-9a-f]{40}$ && "$GAME_SOURCE_SHA" == "${GAME_FIX_SHA:?}" && "$GAME_SOURCE_SHA" != "$base" && "$GAME_SOURCE_SHA" != "$GITHUB_SHA" ]]
[[ "$(git rev-parse HEAD)" == "$GITHUB_SHA" && "$out" == "$RUNNER_TEMP/lcfa-report" && -d "$out" ]]
[[ -x "$driver" && "${FULL_STACK_PREBUILT:-}" == 1 && -z "${FULL_STACK_IMAGES:-}" ]]
[[ "$GAME_PLATFORM_REF" == 615f3adaf8009f19eef4594fc3cf46f6cb91aca2 ]]
[[ "${COMPOSE_PROJECT_NAME:?missing project}" =~ ^ofs-capacity-lcfa-[0-9]+-[0-9]+$ ]]
[[ -z "$(docker ps -aq --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME")" ]]
game_tag="oteryn-full-stack-game:$GAME_SOURCE_SHA"
portal_tag="oteryn-full-stack-portal:$GAME_PLATFORM_REF"
image_label() { docker image inspect -f "{{index .Config.Labels \"$2\"}}" "$1"; }
[[ "$(image_label "$game_tag" org.opencontainers.image.revision)" == "$GAME_SOURCE_SHA" ]]
[[ "$(image_label "$game_tag" com.oteryn.diagnostic.assets-revision)" == "$base" ]]
[[ "$(image_label "$portal_tag" org.opencontainers.image.revision)" == "$GAME_PLATFORM_REF" ]]

export FULL_STACK_CAPACITY_ACCOUNTS=10
state_root="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)"
work="$state_root/$COMPOSE_PROJECT_NAME"
[[ ! -e "$work" ]]
raw_stage_errors="$(mktemp "$RUNNER_TEMP/lcfa-stage-private.XXXXXXXX")"
started=0
sampler=""
cleanup() {
  local status=$?
  trap - EXIT
  if [[ -n "$sampler" ]]; then kill "$sampler" 2>/dev/null || :; wait "$sampler" 2>/dev/null || :; fi
  if (( started == 1 )); then bash "$harness" down || status=1; fi
  rm -f -- "$raw_stage_errors"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
printf 'phase=setup\nstage=10\n' >"$out/result.txt"
if ! bash "$harness" up; then
  printf 'phase=setup_failed\nstage=10\n' >"$out/result.txt"
  exit 1
fi
started=1
nonce="$(<"$work/run-nonce")"
[[ "$nonce" =~ ^[a-f0-9]{32}$ ]]
game_id="$(docker ps -q --no-trunc --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
  --filter "label=com.oteryn.fullstack.run=$nonce" --filter "label=com.docker.compose.service=game")"
[[ "$game_id" =~ ^[a-f0-9]{64}$ ]]
started_at="$(docker inspect -f '{{.State.StartedAt}}' "$game_id")"
[[ "$started_at" =~ ^[0-9T:.-]+Z$ ]]
sample() {
  local timestamp data
  timestamp="$(date +%s%3N)"
  if ! data="$(timeout 10s env FULL_STACK_WORK="$work" FULL_STACK_RUN_NONCE="$nonce" FULL_STACK_E2E=1 \
    python3 "$here/lcfa_probe.py" --work "$work")"; then
    printf '%s,%s,probe_unavailable\n' "$timestamp" "$1" >>"$out/lcfa-aggregate.txt"
    return 1
  fi
  printf '%s,%s,%s\n' "$timestamp" "$1" "$data" >>"$out/lcfa-aggregate.txt"
}
printf 'phase=preauth_lcfa\nstage=10\n' >"$out/result.txt"
sample preauth
(
  while :; do sleep 5; sample during || :; done
) &
sampler=$!
status=0
# Same protected identity pace and deadline as the narrower one-worker PC comparison.
python3 "$here/stage.py" --work "$work" --driver "$driver" --stage 10 \
  --auth-workers 1 --auth-spacing-ms 3300 --admission-timeout 290 --measured-seconds 120 \
  >"$out/stage.json" 2>"$raw_stage_errors" || status=$?
kill "$sampler" 2>/dev/null || :
wait "$sampler" 2>/dev/null || :
sampler=""
sample terminal || status=1
# Persist fixed labels/counts only, never raw stage stderr or Portal responses.
python3 - "$raw_stage_errors" >"$out/stage-issuance.json" <<'PY'
import json, re, sys
from pathlib import Path
allowed = {"issued", "admission_cancelled_or_deadline", "character_roster_empty"}
issuance = {}
safe_status = re.compile(r"(sign_in|authorize|approve|exchange|roster|ticket|gateway):[45][0-9]{2}\Z")
for raw in Path(sys.argv[1]).read_text()[:65536].splitlines():
    try:
        row = json.loads(raw)
    except ValueError:
        continue
    for label, count in row.get("issuance", {}).items():
        if isinstance(label, str) and (label in allowed or safe_status.fullmatch(label)) and type(count) is int and 0 <= count <= 10:
            issuance[label] = count
print(json.dumps({"issuance": issuance}, sort_keys=True))
PY
# Scope from the exact start of the owned Game container. Fixed event names and bounded
# aggregate counts only, never event payload, messages, credentials, IDs, or traces.
if ! timeout 30s docker logs --since "$started_at" "$game_id" 2>&1 | timeout 32s python3 -c '
import collections,json,re,sys
keys=r"connection_admit_failed|connection_admitted|admission_refused|admission_entry_decision|join_read_refused|join_snapshot_refused|promotion_login_snapshot_unavailable|join_progress|transport_close"
outcomes={"protocol_violation","refused_unavailable","refused_rejected","refused_classified","refused_queued","admitted_then_closed","admitted_then_frame_read_failed","admitted_then_disconnected","admitted_then_logged_out","transport_failed"}
counts=collections.Counter()
for line in sys.stdin.buffer:
    if len(line)>32768:
        continue
    s=line.decode("utf-8",errors="replace")
    m=re.search(r"\bevent=("+keys+r")\b",s)
    if not m:
        continue
    event=m[1]
    result=re.search(r"\b(?:end|outcome)=([a-z_]{1,48})\b",s)
    code=re.search(r"\breason_code=([0-9]{4})\b",s)
    if result and result[1] in outcomes:
        event+=":"+result[1]
    if code and 1000<=int(code[1])<=1299:
        event+=":"+code[1]
    counts[event if len(counts)<127 or event in counts else "overflow"]+=1
print(json.dumps(dict(counts),sort_keys=True))
' >"$out/game-events.txt"; then
  printf 'event_capture_incomplete\n' >>"$out/game-events.txt"
fi
printf 'phase=stage\nstage=10\nexit_code=%s\ncapacity_certified=false\n' "$status" >"$out/result.txt"
exit "$status"
