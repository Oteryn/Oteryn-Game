#!/usr/bin/env bash
# Run qualification stages and collect their evidence.

# Every stage runs to a recorded outcome, so one run reports every failing
# stage instead of stopping at the first one. A stage whose prerequisite did
# not pass is recorded as SKIP. State shared between stages lives in $VARS.
VARS="$WORK/vars"
: > "$VARS"
declare -A STATUS=()
ORDER=()
remember() { printf '%s=%q\n' "$1" "$2" >> "$VARS"; }
durability_report_lines() {
  # Keep the report's legacy selectors while preserving the raw node log.
  sed -E \
    -e 's/^oteryn-game-server ts=[0-9]+ level=(error|warn|info|debug) module=durability event=holder_window /DURABILITY_HOLDER_WINDOW /' \
    -e 's/^oteryn-game-server ts=[0-9]+ level=(error|warn|info|debug) module=durability event=holder_usage /DURABILITY_HOLDER_USAGE /' \
    -e 's/^oteryn-game-server ts=[0-9]+ level=(error|warn|info|debug) module=durability event=pass_dropped /DURABILITY_PASS_DROPPED /'
}
report_character_authority_failures() {
  # Startup runs outside the seam monitor. Export only the closed check names
  # from the current log snapshot, never identifiers, SQL, or stored payloads.
  python3 - "$node_log" "$1" "$NODE_BOOT_WORLD" <<'PY_CHARACTER_AUTHORITY'
import os, re, sys

path, stage, world = sys.argv[1:]
checks = {'recovery_fence', 'offline_training', 'npc_purchase', 'creation',
          'bazaar', 'revision_chain', 'appearance', 'build_chain',
          'proficiency_history', 'familiar_chain', 'spell_familiar_group',
          'spell_item_chain', 'audit_payload'}
reported = set()
try:
    with open(path, 'rb') as stream:
        remaining = os.fstat(stream.fileno()).st_size
        oversized = False
        while remaining > 0 and len(reported) < len(checks):
            piece = stream.readline(min(4097, remaining))
            if not piece:
                break
            remaining -= len(piece)
            complete = piece.endswith(b'\n')
            if oversized or len(piece) > 4096 or not complete:
                oversized = not complete
                continue
            line = piece.decode('utf-8', errors='replace')
            if not line.startswith('oteryn-game-server '):
                continue
            fields = dict(re.findall(r'\b([a-z_]+)=([^\s]+)', line))
            check = fields.get('stage')
            if (fields.get('module') == 'durability'
                    and fields.get('event') == 'character_authority_check_failed'
                    and check in checks and check not in reported):
                print(f'NODE_BOOT_CHARACTER_AUTHORITY_CHECK stage={stage} '
                      f'world_bundle={world} check={check}')
                reported.add(check)
except FileNotFoundError:
    pass
PY_CHARACTER_AUTHORITY
}
start_runtime_diagnostics() {
  # Read the regular file independently: neither a slow log consumer nor a stalled
  # qualification pipeline can hold up the server's stderr. No raw error text is copied.
  local offset=0 log="${2:-$node_log}"
  [[ ! -f "$log" ]] || offset=$(stat -c '%s' "$log")
  python3 -u - "$log" "$1" "$NODE_BOOT_WORLD" "$offset" <<'PY_RUNTIME_DIAGNOSTICS' &
import collections, os, re, signal, sys, time

path, stage, world, initial_offset = sys.argv[1:]
stopping = False
def stop(_signal, _frame):
    global stopping
    stopping = True
signal.signal(signal.SIGINT, stop)
signal.signal(signal.SIGTERM, stop)
events = {'serve_end', 'serve_command_end', 'command_guard_failed',
          'join_prepare_failed', 'listener_poll_slow', 'listener_connection_poll_slow',
          'pass_dropped', 'step_rejected_dawnport', 'step_rejected_source_map',
          'step_rejected_source_boss_publication',
          'step_rejected_dead', 'step_rejected_lane', 'step_rejected_pvp_locks',
          'step_rejected_stale_position', 'step_rejected_pending_spell',
          'step_rejected_drome', 'step_rejected_movement', 'step_rejected_holder_busy',
          'session_durability_failed', 'logout_unknown', 'logout_busy',
          'control_loss_reconcile_pending', 'control_loss_result',
          'control_loss_publication', 'control_loss_grace', 'character_authority_check_failed',
          'appearance_initial_failed', 'appearance_observation_failed', 'qualification_fixture_refused',
          'qualification_spawn_refused', 'join_progress', 'fresh_admission_pending',
          'admission_entry_decision'}
held_join_phases = {'held_unplayable', 'held_no_baseline'}
spell_repair_phases = {'spell_repair_returned_false', 'spell_repair_deadline_expired'}
entry_phases = {'resolve_session', 'reserve_precondition', 'conditions', 'gourmet',
                'daily_streak', 'cast_facts', 'known_spells', 'monk', 'build', 'stamina',
                'stance', 'equipment', 'familiar_group', 'spell_lane', 'revalidate_character',
                'revalidate_session', 'authority_guard', 'death_items', 'home_town',
                'tutorial_position', 'premium_temple', 'equipment_effects', 'channel_owner',
                'premium_relocation', 'party_presence', 'progression', 'familiar_login',
                'interpretation', 'starter_backpack', 'starter_kit', 'starting_loadout',
                'hazard', 'newhaven_arrival', 'loop_training', 'prey'}
legacy = {'DURABILITY_PASS_SLOW', 'DURABILITY_PASS_RETIRED',
          'DURABILITY_HOLDER_STUCK', 'DURABILITY_ROOT_REESTABLISHED'}
labels = {
    'kind': {'Actor', 'SnapshotMismatch', 'ContextMismatch', 'ScopeMismatch',
             'CoordinateOverflow', 'Cell', 'Blocked', 'CapacityExceeded', 'NotQualified',
             'holder_busy', 'storage', 'deadline', 'commit_unknown', 'authority',
             'invalid_state', 'unavailable', 'unknown', 'recorded', 'resumed_history',
             'terminal', 'not_applicable', 'refused', 'pending'},
    'class': {'observation', 'mappings', 'attach', 'encode', 'content', 'fence',
              'revision', 'state', 'visibility', 'conditions'},
    'failure_stage': {'account_closure', 'activity_destination', 'activity_loss_session',
                      'activity_publish', 'activity_return', 'activity_scope',
                      'activity_successor', 'activity_view', 'actor_unreserved',
                      'admitted_binding', 'appearance_observation', 'familiar_cast',
                      'combat_hold', 'condition_save', 'death_save', 'drome_cube_commit', 'drome_cube_inventory',
                      'drome_cube_receipt', 'drome_cube_reconcile', 'entry', 'familiar_save',
                      'foreground_demand', 'gourmet_checkpoint', 'hunting_stamina_readback',
                      'item_effects', 'kill_rewards', 'logout_settle', 'loss_activity_origin',
                      'loss_readback', 'monk_save', 'native_publication',
                      'loss_resumed_history', 'loss_session', 'loss_session_time',
                      'loss_transferred_history', 'native_cast', 'newhaven_travel',
                      'parameters', 'pending_spell_commit', 'prey_checkpoint_fence',
                      'prey_checkpoint_session', 'proficiency_character', 'proficiency_fence',
                      'proficiency_readback', 'proficiency_snapshot', 'pvp_refresh',
                      'release_attempt', 'release_commit', 'release_fence',
                      'release_not_applicable', 'release_not_expired', 'release_retry_lifted',
                      'release_settle',
                      'release_drome_sync', 'release_death_save', 'release_item_effects',
                      'release_timed_equipment', 'release_fence_wait',
                      'release_wheel_or_monk_save', 'release_spell_training',
                      'release_gourmet_checkpoint', 'release_condition_save',
                      'release_kill_rewards', 'release_familiar_save',
                      'release_offline_training', 'release_commit_holder',
                      'release_retry_unfenced',
                      'resting_stamina_readback', 'retire', 'retire_session',
                      'soul_war_source_use', 'spell_reconcile', 'staff_release',
                      'stamina_character', 'stamina_session',
                      'terminal_session', 'training_character', 'training_readback',
                      'training_save', 'training_session', 'wheel_gift', 'world_items',
                      'zones_after_reconcile', 'zones_before_reconcile',
                      'recovery_fence', 'offline_training', 'npc_purchase', 'creation',
                      'bazaar', 'revision_chain', 'appearance', 'build_chain',
                      'proficiency_history', 'familiar_chain', 'spell_familiar_group',
                      'spell_item_chain', 'audit_payload'},
    'reason': {'transferred', 'disconnected', 'control_lost', 'logged_out',
               'protocol_error', 'commit_outcome_unknown', 'closed', 'no_evidence',
               'fence', 'no_free_tile', 'session_unknown', 'unknown_creature',
               'stale_authority', 'entry_unavailable', 'channel_refused', 'runtime_actor_missing',
               'baseline_unavailable', 'spell_repair_actor_missing', 'repair_returned_false',
               'repair_deadline_expired'},
    'entry_phase': entry_phases,
    'entry_stage': entry_phases | {'spell_repair'},
    'cause': {'repair_returned_false', 'repair_deadline_expired', 'RootNotReady'},
    'outcome': {'playable', 'retries_exhausted', 'unplayable'},
    'first_entry': {'NotApplicable', 'Positioned', 'Reconciled', 'RefusedStaleAuthority',
                    'RefusedUnavailable', 'AwaitingSpellRepair', 'RefusedByChannel'},
    'path': {'server_message_timeout', 'liveness_missed', 'probe_write_timeout',
             'updates_timeout', 'activity_transfer', 'house_transfer'},
    'guard': {'house_transfer_input', 'activity_transfer_input'},
    'phase': {'activity_scope', 'initial', 'items', 'sessions', 'world',
              'trade_open', 'trade_observation', 'inventory', 'visibility', 'appearances',
              'frame', 'frame_error', 'held', 'step_due', 'probe', 'server_message',
              'serene', 'quest_log', 'chat', 'combat', 'chase', 'target_move', 'npc',
              'baseline', 'snapshot_encode', 'snapshot_write', 'snapshot_flushed',
              'live_sounds', 'live_movement_effects', 'live_ready', 'automatic_spells',
              'spell_facts'} | entry_phases | held_join_phases | spell_repair_phases,
    'deadline_exceeded': {'true', 'false'},
    'ready': {'true', 'false'},
}
authority_stages = {'recovery_fence', 'offline_training', 'npc_purchase', 'creation',
                    'bazaar', 'revision_chain', 'appearance', 'build_chain',
                    'proficiency_history', 'familiar_chain', 'spell_familiar_group',
                    'spell_item_chain', 'audit_payload'}
provision_steps = {'admission', 'interpretation', 'build', 'inventory', 'backpack_recovery',
                   'Item_reserve', 'Item_commit'}
provision_reasons = {'fixture_disabled', 'native_unavailable', 'malformed_request',
                     'qualification_scope_mismatch', 'qualification_progression_unavailable',
                     'qualification_interpretation_unavailable', 'qualification_Item_absent',
                     'qualification_Item_index_missing', 'qualification_backpack_missing_after_recovery',
                     'qualification_backpack_recovery_was_not_admitted',
                     'qualification_level_absent_from_the_served_progression_policy',
                     'spell_fixture_progression_level_or_XP_is_not_initial',
                     'spell_fixture_vocation_is_set', 'spell_fixture_build_is_not_initial',
                     'qualification_fixture_XP_checkpoint_has_changed', 'redacted_sensitive_error'}
provision_error = re.compile(
    r'(?:Unavailable_)?(RootUnavailable|RootPassDeadlineExceeded|CommitTransactionTimeout|'
    r'CommitOutcomeUnknown|CommitRejected|AuthorityRejected|InvalidStoredState|'
    r'InvalidInput|CapacityExceeded|ConflictingCause|ConflictingCandidate|Unavailable)_?')
numbers = {'ts', 'next_command_id', 'server_sequence', 'command_type', 'command_id',
           'ms', 'connections', 'lifecycles', 'held_ms', 'attempts', 'elapsed_ms'}
counts = collections.Counter()
event_counts = collections.Counter()
emitted = 0
limited = set()
started = time.monotonic()

def report(line):
    global emitted
    fields = dict(re.findall(r'\b([a-z_]+)=([^\s]+)', line))
    # Keep the qualification stage and the session failure stage distinct.
    fields['failure_stage'] = fields.get('stage', '')
    event = fields.get('event') if line.startswith('oteryn-game-server ') else None
    marker = line.split(' ', 1)[0]
    if marker in legacy:
        event = marker.lower()
    signature = ('permission_denied' if 'permission denied' in line else
                 'root_not_ready' if 'root is not ready' in line else None)
    if event not in events and marker not in legacy:
        if not signature:
            return
        event = 'runtime_failure'
    safe = [('event', event)]
    for key, allowed in labels.items():
        if fields.get(key) in allowed:
            safe.append((key, fields[key]))
    if event == 'character_authority_check_failed' and fields.get('stage') in authority_stages:
        safe.append(('check_stage', fields['stage']))
    if event == 'qualification_fixture_refused':
        reason = fields.get('reason', '')
        step, separator, detail = reason.partition(':_')
        if separator and step.removeprefix('qualification_') in provision_steps:
            safe.append(('provision_step', step.removeprefix('qualification_')))
            reason = detail
        error = provision_error.fullmatch(reason)
        safe.append(('reason', error[1] if error else reason if reason in provision_reasons else 'unclassified'))
        if fields.get('profile') in {'explorer', 'knight', 'druid', 'paladin', 'sorcerer', 'monk', 'knight-underlevel'}:
            safe.append(('profile', fields['profile']))
    for key in ('source', 'caller'):
        value = fields.get(key, '')
        if value in {'maintenance', 'none'} or re.fullmatch(
                r'(?:crates|apps)/[A-Za-z0-9_./-]{1,220}\.rs:[0-9]{1,6}:[0-9]{1,6}', value):
            safe.append((key, value))
    if signature:
        safe.append(('signature', signature))
    identity = tuple(safe)
    if counts[identity] >= 2:
        return
    # Reserve room for terminal failures even if many different slow callers recur.
    limit = {'serve_end': 32, 'durability_pass_slow': 16,
             'logout_busy': 16, 'control_loss_reconcile_pending': 16,
             'control_loss_grace': 16,
             'character_authority_check_failed': 16}.get(event, 8)
    # Successful joins and ordinary closes can fill their event quotas before a refusal.
    phase = fields.get('phase')
    held_close = event == 'serve_end' and phase in held_join_phases
    join_refusal = event == 'join_progress' and phase in held_join_phases | spell_repair_phases
    terminal_join = held_close or join_refusal
    bucket = (event, phase) if terminal_join else event
    # Each terminal phase has at most eight records even after the normal global cap.
    if terminal_join:
        limit = 8
    if event_counts[bucket] >= limit or (
            emitted >= 128 and not terminal_join and event != "qualification_fixture_refused"
    ):
        if bucket not in limited:
            print(f'NODE_BOOT_RUNTIME_LIMIT stage={stage} world_bundle={world} '
                  f'event={event} records={event_counts[bucket]}')
            limited.add(bucket)
        return
    counts[identity] += 1
    event_counts[bucket] += 1
    for key in sorted(numbers):
        if re.fullmatch(r'[0-9]{1,20}', fields.get(key, '')):
            safe.append((key, fields[key]))
    print(f'NODE_BOOT_RUNTIME stage={stage} world_bundle={world} '
          + ' '.join(f'{key}={value}' for key, value in safe)
          + f' observed_ms={int((time.monotonic() - started) * 1000)}')
    emitted += 1

print(f'NODE_BOOT_RUNTIME_MONITOR state=watching stage={stage} world_bundle={world}')
stream = None
pending = b''
oversized = False
try:
    while True:
        final_pass = stopping
        try:
            if stream is None:
                stream = open(path, 'rb')
                stream.seek(int(initial_offset))
            if os.fstat(stream.fileno()).st_size < stream.tell():
                stream.seek(0)
                pending, oversized = b'', False
            # A final flush is also bounded; it never waits for PostgreSQL or Docker.
            for _ in range(1024):
                piece = stream.readline(4097)
                if not piece:
                    break
                if not oversized:
                    pending += piece
                    oversized = len(pending) > 4096
                if piece.endswith(b'\n'):
                    if not oversized:
                        report(pending.decode('utf-8', errors='replace').rstrip('\n'))
                    pending, oversized = b'', False
        except FileNotFoundError:
            pass
        if final_pass:
            break
        if not stopping:
            time.sleep(0.25)
finally:
    pending_bytes = max(0, os.fstat(stream.fileno()).st_size - stream.tell()) if stream else 0
    if stream:
        stream.close()
    print(f'NODE_BOOT_RUNTIME_MONITOR state=stopped stage={stage} world_bundle={world} '
          f'records={emitted} pending_bytes={pending_bytes}')
PY_RUNTIME_DIAGNOSTICS
  if [[ $# == 2 ]]; then
    PVP_RUNTIME_DIAGNOSTICS_PID=$!
  else
    RUNTIME_DIAGNOSTICS_PID=$!
  fi
}
# Scenario ids of the e2e rows with the given status in a stage log, one per line.
stage_rows() { local event=e2e_all; [[ $2 != CAPTURED ]] || event='e2e_(all|capture)'; grep -oE "$event scenario=[^ ]+ status=$2( |$)" "$1" | sed -E 's/e2e_(all|capture) scenario=([^ ]+) .*/\2/' | sort -u || true; }
# Row ids listed in the known-failure file (first field, comments skipped); a missing file lists none.
known_rows() { [[ -f $1 ]] && grep -vE '^[[:space:]]*(#|$)' "$1" | awk '{print $1}' || true; }

# Match the recorded failure, not every later failure of the same scenario: the cause, the root and
# the first failing assertion (the text after `;`, or none) must all equal the row's verdict.
stage_fail_rows() { # log known-failure-file new|known
  python3 - "$1" "$2" "$3" <<'PY_KNOWN_FAIL_ROWS'
from pathlib import Path
import re
import sys

log_path, known_path, mode = sys.argv[1:]
if mode not in ("new", "known"):
    raise SystemExit("invalid known-failure classification mode")
known = {}
path = Path(known_path)
for line in path.read_text().splitlines() if path.is_file() else ():
    line = line.strip()
    if not line or line.startswith("#"):
        continue
    match = re.fullmatch(r"([A-Za-z0-9_.-]+) ([a-z-]+) at ([^;\s]+)(?:;\s*(.*))?", line)
    if match is None or match[1] in known:
        raise SystemExit("invalid or duplicate known-failure entry")
    known[match[1]] = (match[2], match[3], match[4] or "")

def words(text):
    # The list was seeded with punctuation written as "-"; every letter and digit still counts.
    return re.sub(r"[^A-Za-z0-9]+", "-", text).strip("-")

def recorded(entry, observed):
    if observed is None or entry[:2] != observed[:2]:
        return False
    # The list was seeded with the first 140 characters of each assertion.
    limit = 140
    wanted, seen = entry[2], observed[2]
    return words(wanted) == words(seen[:limit] if len(wanted) == limit else seen)

failures = {}
for line in Path(log_path).read_text(errors="replace").splitlines():
    row = re.search(r"e2e_all scenario=([^ ]+) status=FAIL(?: |$)", line)
    if row is None:
        continue
    payload = line[row.end():]
    # Cause::suffix appends the only cause/root pair at the end of the verdict.
    # Conflicting, incomplete or prefixed metadata must never grant an exception.
    fields = re.findall(r"(?:^|\s)(cause|root)=", payload)
    suffix = re.search(r"(?:^| )cause=([a-z-]+) root=(\S+)$", payload)
    assertion = re.search(r"(?:^|\s)evidence=(.*?)(?: cause=[a-z-]+ root=\S+)?$", payload)
    signature = ((*suffix.groups(), assertion[1] if assertion else "")
                 if fields == ["cause", "root"] and suffix else None)
    failures.setdefault(row[1], set()).add(signature)
matching = {row for row, signatures in failures.items()
            if row in known and all(recorded(known[row], seen) for seen in signatures)}
selected = failures.keys() - matching if mode == "new" else matching
print(",".join(sorted(selected)))
PY_KNOWN_FAIL_ROWS
}



w19a_rows() {
  [[ "$NODE_BOOT_WORLD" == 1 && "${NODE_BOOT_D150_LEGACY:-0}" == 0 ]] || return 0
  node_boot_row_selection w19a
}

# Throwaway diagnosis: sample the serving node while the seam stage runs.
start_node_profile() {
  local pid perf
  sudo apt-get install -y "linux-tools-$(uname -r)" linux-tools-generic >"$WORK/perf-install.log" 2>&1 ||
    { sudo apt-get update >/dev/null 2>&1; sudo apt-get install -y linux-tools-generic >>"$WORK/perf-install.log" 2>&1; } || true
  perf=$(ls /usr/lib/linux-tools/*/perf /usr/lib/linux-tools-*/perf 2>/dev/null | tail -n 1)
  pid=$(pgrep -x oteryn-game-ser | tail -n 1)
  echo "NODE_PROFILE perf=${perf:-none} pid=${pid:-none}"
  [[ -n "$perf" && -n "$pid" ]] || { tail -n 5 "$WORK/perf-install.log"; return 0; }
  NODE_PERF=$perf
  sudo "$perf" record -F 99 --call-graph dwarf,32768 -p "$pid" -o "$WORK/perf.data" -- sleep 100 \
    >"$WORK/perf-record.log" 2>&1 < /dev/null &
}
report_node_profile() {
  [[ -n "${NODE_PERF:-}" ]] || return 0
  sudo pkill -INT -f '[p]erf record -F 99' || true
  sleep 5
  tail -n 3 "$WORK/perf-record.log" || true
  sudo timeout 900 "$NODE_PERF" script --no-inline -F comm,tid,time,ip,sym -i "$WORK/perf.data" 2>/dev/null |
    python3 "$GAME_SOURCE/tools/qualification/node_boot/profile_node.py" || true
  sudo rm -f "$WORK/perf.data"
}

# Later probes start new server incarnations and truncate node_log. Preserve the first failed
# incarnation, so cleanup uploads the log that explains the failure and not a later clean shutdown.
save_failed_node_log() {
  [[ -f "$failed_node_log" || ! -f "$node_log" ]] || cp "$node_log" "$failed_node_log"
}

stage() { # name prerequisite... -- function
  local name=$1; shift
  local prerequisites=()
  while [[ $1 != -- ]]; do prerequisites+=("$1"); shift; done
  shift
  ORDER+=("$name")
  local missing
  for missing in "${prerequisites[@]}"; do
    if [[ ${STATUS[$missing]:-} != PASS ]]; then
      STATUS[$name]="SKIP(needs $missing)"
      return 0
    fi
  done
  local groups=",${NODE_BOOT_E2E_ONLY:-}," capture_dir="" capture_output="${E2E_ALL_CAPTURE_DIR:-}"
  groups=${groups//[[:space:]]/}
  if [[ "$name" == seam_stages && "$NODE_BOOT_WORLD" == 1 ]] &&
    [[ "$groups" == *,rows,* || "$groups" == ,, ]]; then
    capture_dir=$(mktemp -d "$WORK/captures.XXXXXX")
    local -x E2E_ALL_CAPTURE_DIR="$capture_dir" M01_CAPTURE_RUN="${capture_dir##*/}"
    if [[ -n "${S16A_CAPTURE_FILE:-}" ]]; then
      cp -- "$S16A_CAPTURE_FILE" "$capture_dir/" || return 1
    fi
  fi
  ACTIVE_STAGE=$name
  echo "::group::stage $name"
  evidence "stage=$name state=start world_bundle=$NODE_BOOT_WORLD spells=$NODE_BOOT_SPELLS"
  case "$name" in
    seam_stages|spell_scenarios) start_runtime_diagnostics "$name" ;;
  esac
  if [[ "$name" == seam_stages ]] && declare -F start_node_profile >/dev/null; then start_node_profile; fi
  if [[ "$name" == seam_stages && ${STATUS[pvp_world_ready]:-} == PASS ]]; then
    start_runtime_diagnostics "${name}_pvp" "$WORK/pvp-node.log"
  fi
  set +e
  ( set -Eeuo pipefail; source "$VARS"; "$@" ) 2>&1 | tee "$WORK/stage-$name.log"
  local rc=${PIPESTATUS[0]}
  if [[ "$name" == seam_stages ]] && declare -F report_node_profile >/dev/null; then report_node_profile; fi
  stop_runtime_diagnostics
  # The separate e2e_all runner also consumes these captures after node boot.
  if [[ -n "$capture_dir" && -n "$capture_output" ]] &&
    ! cp -R -- "$capture_dir/." "$capture_output/"; then
    rc=1
  fi
  case "$name" in
    seam_stages|spell_scenarios)
      echo "--- holder phases and Soulpit retries by tag"
      grep -oE 'event=holder_tag_window .*' "$node_log" 2>/dev/null || true
      ;;
  esac
  pg_observability_dump "$name" "$rc"
  set -e
  evidence "stage=$name state=finish world_bundle=$NODE_BOOT_WORLD exit=$rc"
  echo "::endgroup::"
  if [[ $rc == 0 ]]; then
    STATUS[$name]=PASS
    local replay="$GAME_SOURCE/tools/qualification/node_boot/client_replay.py"
    local stage_log="$WORK/stage-$name.log"
    if [[ -n "$capture_dir" ]]; then
      local -x NODE_BOOT_LIBTEST="${NODE_BOOT_LIBTEST:-}"
      if ! python3 "$replay" --validate "$stage_log"; then
        STATUS[$name]="FAIL(row batch)"
      elif ! python3 "$replay" "$stage_log"; then
        STATUS[$name]="FAIL(replay)"
      fi
    fi
    # The journey groups run with or without the indexed rows, so their rows are checked here.
    if [[ "$name" == seam_stages && "$NODE_BOOT_WORLD" == 1 && "${NODE_BOOT_D150_LEGACY:-0}" == 0 ]] &&
      ! python3 "$replay" --validate-groups "$stage_log"; then
      [[ ${STATUS[$name]} != PASS ]] || STATUS[$name]="FAIL(group rows)"
    fi
    if [[ ${STATUS[$name]} != PASS ]]; then save_failed_node_log; fi
    # A FAIL row fails its stage even when the stage process exits 0, unless the signature is
    # listed in known_fail_rows.txt (debt that every run prints).
    local known_fail="$GAME_SOURCE/tools/qualification/node_boot/known_fail_rows.txt" new_rows known_hit stale_rows
    new_rows=$(stage_fail_rows "$WORK/stage-$name.log" "$known_fail" new) || return 1
    known_hit=$(stage_fail_rows "$WORK/stage-$name.log" "$known_fail" known) || return 1
    stale_rows=$(stage_rows "$WORK/stage-$name.log" PASS | grep -xFf <(known_rows "$known_fail") | paste -sd, - || true)
    [[ -z $known_hit ]] || echo "NODE_BOOT_KNOWN_FAIL $name rows=$known_hit"
    [[ -z $stale_rows ]] || echo "NODE_BOOT_KNOWN_FAIL_STALE $name rows=$stale_rows"
    if [[ -n $new_rows ]]; then
      STATUS[$name]="FAIL(rows)"
      save_failed_node_log
      echo "NODE_BOOT_STAGE_FAILED $name rows=$new_rows"
    fi
    if [[ "$name" == seam_stages ]]; then
      local row expected w19a
      w19a="$(w19a_rows)"
      for row in $w19a; do
        case "$row" in W19a.full) expected=PASS ;; W19a.client) expected=CAPTURED ;; esac
        if ! stage_rows "$WORK/stage-$name.log" "$expected" | grep -Fx "$row" >/dev/null; then
          # Keep an earlier row batch or replay failure as the stage's cause.
          [[ ${STATUS[$name]} != PASS ]] || STATUS[$name]="FAIL(rows)"
          save_failed_node_log
          echo "NODE_BOOT_STAGE_FAILED $name row=$row required_status=$expected"
        fi
      done
    fi
    if grep -q 'e2e_all scenario=.* status=FAIL' "$WORK/stage-$name.log"; then
      echo "--- session close events behind failed e2e rows"
      grep -E 'event=(serve_end|serve_command_end|command_guard_failed|join_prepare_failed|connection_[a-z_]+)( |$)' "$node_log" 2>/dev/null | tail -n 120 || true
    fi
  else
    STATUS[$name]="FAIL(exit $rc)"
    save_failed_node_log
    echo "NODE_BOOT_STAGE_FAILED $name exit=$rc"
    report_character_authority_failures "$name"
    echo "--- session close events"
    grep -E 'event=(serve_end|serve_command_end|command_guard_failed|join_prepare_failed)( |$)' "$node_log" 2>/dev/null | tail -n 40 || true
    echo "--- last node events"; durability_report_lines < "$node_log" 2>/dev/null | grep -v 'DURABILITY_' | tail -n 40 || true
    # Repeated background-pass retries hide the event that took the root down.
    echo "--- node events without background retries"
    durability_report_lines < "$node_log" 2>/dev/null | grep -vE 'statistics_retention|audit_collector|corpse_decay_read_deferred|server_save_countdown_read_deferred|_world_pass state=retry|admission_refused|DURABILITY_' | tail -n 150 || true
    echo "--- first root-not-ready"
    grep -n -m 1 -B 40 'root is not ready' "$node_log" 2>/dev/null | tail -n 41 || true
    # Which node events dominate, and what admission reported, beyond the tail above.
    echo "--- node event counts"
    grep -oE 'event=[a-z_]+' "$node_log" 2>/dev/null | sort | uniq -c | sort -rn | head -n 40 || true
    # Which semantic passes kept the single holder long or retired it (NBDIAG-3).
    echo "--- durability holder reports"
    durability_report_lines < "$node_log" 2>/dev/null | grep -oE 'DURABILITY_[A-Z_]+( caller=[^ ]+)?( reason=[a-z_]+)?' | sort | uniq -c | sort -rn | head -n 40 || true
    echo "--- slowest durability passes"
    grep -oE 'DURABILITY_PASS_SLOW caller=[^ ]+ held_ms=[0-9]+ deadline_exceeded=[a-z]+' "$node_log" 2>/dev/null | sort -t= -k3 -n -r | head -n 25 || true
    echo "--- holder kept or dropped by a pass"
    durability_report_lines < "$node_log" 2>/dev/null | grep -oE 'DURABILITY_(HOLDER_STUCK|PASS_DROPPED) caller=[^ ]+( held_ms=[0-9]+)?' | head -n 25 || true
    # How busy the single holder was and who kept it (NBDIAG-5).
    echo "--- holder usage windows"
    durability_report_lines < "$node_log" 2>/dev/null | grep -oE 'DURABILITY_HOLDER_WINDOW .*' | head -n 60 || true
    echo "--- holder usage by caller over the run"
    durability_report_lines < "$node_log" 2>/dev/null | grep -oE 'DURABILITY_HOLDER_USAGE caller=[^ ]+ passes=[0-9]+ held_ms=[0-9]+ refused=[0-9]+' \
        | awk '{split($2,c,"=");split($3,p,"=");split($4,h,"=");split($5,r,"=");P[c[2]]+=p[2];H[c[2]]+=h[2];R[c[2]]+=r[2]} END {for (k in H) print H[k], P[k], R[k], k}' \
        | sort -rn | head -n 30 || true
    echo "--- node message kinds"
    sed -E 's/ts=[0-9]+ //; s/trace=[0-9a-f-]+ //; s/[0-9]+/N/g' "$node_log" 2>/dev/null | cut -c1-140 | sort | uniq -c | sort -rn | head -n 40 || true
    echo "--- node admission and session events"
    durability_report_lines < "$node_log" 2>/dev/null | grep -iE 'admission|admit|refus|serve_|session_' | grep -vE 'quest_log_excluded|DURABILITY_' | tail -n 60 || true
    # How each gameplay connection entered and ended, and whether the shared listener task
    # was kept by one poll (NBDIAG-6).
    echo "--- connection entry and admission outcomes"
    grep -oE 'event=(connection_[a-z_]+|listener_[a-z_]+)( [a-z_]+=[a-z_]+)*' "$node_log" 2>/dev/null | sort | uniq -c | sort -rn | head -n 30 || true
    echo "--- connection and listener events"
    grep -E 'event=(connection_|listener_)' "$node_log" 2>/dev/null | sed -E 's/^.*(event=)/\1/' | head -n 80 || true
    echo "--- postgres sessions"
    echo "SELECT pid, usename, application_name, state, wait_event_type, wait_event, now() - backend_start, now() - xact_start, now() - state_change, left(regexp_replace(query, '\\s+', ' ', 'g'), 160) FROM pg_stat_activity WHERE datname = 'oteryn_node_boot' AND pid <> pg_backend_pid() ORDER BY backend_start" \
      | psql_admin oteryn_node_boot 2>&1 | tail -n 30 || true
    # The holder is alive but always busy: show which statements and tables keep it so.
    echo "--- postgres statements on the holder (200 samples)"
    for _ in $(seq 1 200); do
      echo "SELECT state || ' ' || left(regexp_replace(query, '\\s+', ' ', 'g'), 200) FROM pg_stat_activity WHERE datname = 'oteryn_node_boot' AND usename <> 'oteryn_node_boot_admin'" \
        | psql_admin oteryn_node_boot 2>/dev/null || true
      sleep 0.02
    done | sort | uniq -c | sort -rn | head -n 25
    echo "--- postgres table writes and scans over 10 s"
    psql_admin oteryn_node_boot 2>&1 <<'SQL' | tail -n 30 || true
CREATE TEMP TABLE node_boot_stat_before AS
  SELECT relid, n_tup_ins + n_tup_upd + n_tup_del AS writes, coalesce(seq_scan, 0) + coalesce(idx_scan, 0) AS scans
  FROM pg_stat_user_tables;
SELECT pg_sleep(10);
SELECT pg_stat_clear_snapshot();
SELECT s.relname, (s.n_tup_ins + s.n_tup_upd + s.n_tup_del) - b.writes AS writes, (coalesce(s.seq_scan, 0) + coalesce(s.idx_scan, 0)) - b.scans AS scans
  FROM pg_stat_user_tables s JOIN node_boot_stat_before b USING (relid)
  WHERE (s.n_tup_ins + s.n_tup_upd + s.n_tup_del) - b.writes + (coalesce(s.seq_scan, 0) + coalesce(s.idx_scan, 0)) - b.scans > 0
  ORDER BY 2 DESC, 3 DESC LIMIT 25;
SQL
    echo "--- postgres"; docker logs --tail 40 "$PG_CONTAINER" 2>&1 | grep -E 'ERROR|FATAL|STATEMENT' || true
    echo "--- platform"; compose logs --no-color --tail 40 platform nginx 2>&1 || true
  fi
}
node_field() { # log field
  sed -n "s/.*awaiting_assignment.*$2=\([^ \"]*\).*/\1/p" "$1" | tail -n 1
}
