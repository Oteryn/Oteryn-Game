"""Redact the default oteryn_error_codes::Line output of a dedicated Game node."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys


def words(s):
    return frozenset(s.split())


PHASE = words("""
    baseline held_no_baseline held_unplayable activity_scope initial items sessions
    world trade_open trade_observation snapshot_encode snapshot_write snapshot_flushed
    live_sounds live_movement_effects live_ready cast_chat appearances visibility quest_callbacks
""")
ENTRY = words("""
    authority_guard build cast_facts channel_owner conditions daily_streak death_items equipment
    equipment_effects familiar_group familiar_login final_session gourmet home_town interpretation
    known_spells monk party_presence premium_relocation premium_temple progression reserve_precondition
    resolve_session restore_conditions resume_spell_lane revalidate_character revalidate_session
    spell_lane stamina stance tutorial_position wheel_vitals resolve_actor first_entry post_entry
    quest_callbacks automatic_spells spell_facts training prey promotion appearance appearance_observation
    callback_source_boss callback_grizzly_boss callback_receipts callback_dawnport quest_dialogue_resume grizzly_resume
""")
END = words("""
    protocol_violation refused_unavailable refused_rejected refused_classified refused_queued
    admitted_then_closed admitted_then_frame_read_failed admitted_then_disconnected
    admitted_then_logged_out transport_failed
""")
REFUSAL = words("""
    RootNotReady RootPassDeadlineExceeded Unavailable CommitOutcomeUnknown InvalidStoredState
    AuthorityRejected CharacterRevisionMismatch refused RespawnPending unavailable busy_holder
    refused_unavailable deadline join_deadline_elapsed holder_busy root_not_ready missing_root
    rejected disconnected queued classified
""")
# Closed post-admission fields from 9101ad61's existing operator events.
SERVE_PHASE = words("""
    prepare frame frame_error held step_due probe server_message party_notice party_icons
    serene quest_log chat chat_lines visibility combat combat_unlock chase target_move npc
""")
READ_ERROR = words("""
    UnexpectedEof ConnectionReset ConnectionAborted BrokenPipe InvalidData TimedOut
    WouldBlock InvalidInput Interrupted NotConnected Other
""")
SERVE_VALUES = {
    "serve_end": {
        "reason": words("transferred disconnected frame_read_failed command_recovery "
                        "control_lost logged_out protocol_error"),
        "phase": SERVE_PHASE,
        "path": words("command_receipt_unresolved liveness_missed"),
    },
    "serve_command_close": {
        "kind": READ_ERROR | words("OutcomeUnavailable ControlLost none unresolved"),
        "command": words("1 unknown"),
    },
    "serve_read_failed": {"phase": SERVE_PHASE, "error": READ_ERROR},
    "visibility_refresh_refused": {
        "step": words("entity_names cyclopedia_tracker sounds inventory_pending newhaven_inventory "
                      "player_trade container_views party_skull world_map world_map_write "
                      "cyclopedia_tracker_write world_clock weather appearances"),
    },
}
SERVE_REQUIRED = {
    "serve_end": ("reason",),
    "serve_command_close": ("kind", "command", "stage_family"),
    "serve_read_failed": ("phase", "error"),
    "visibility_refresh_refused": ("step",),
}
SERVE_STAGE_FAMILIES = {
    "command": "command",
    "command_receipt_unresolved": "receipt_unresolved",
    "command.execute.receipt_read": "receipt_read",
    "command.execute.buffer_step": "step_buffer",
    "command.execute.quest_callback": "quest_callback",
    "refresh.visibility_inner.world_map_update": "map_update",
    "refresh.visibility_inner.write_world_map": "map_write",
    "liveness_missed": "liveness_missed",
}
SERVE_COUNT = (0, 999999)
SERVE_MAX_ROWS = 64

VALUES = {
    **SERVE_VALUES,
    "admission_refused": {"kind": REFUSAL | words(
        "channel_full channel_cooldown channel_combat channel_skull channel_transition "
        "channel_locked recovery_capability"
    )},
    "admission_entry_decision": {"phase": ENTRY, "outcome": words("playable retries_exhausted unplayable")},
    "familiar_login_failure": {
        "stage": words("access config current_owner equipment equipment_speed fence final_fence "
                       "fixture_checkout group lifecycle_snapshot owned_facts premium vocation write progression"),
        "kind": REFUSAL,
    },
    "join_read_refused": {
        "phase": PHASE, "outcome": REFUSAL, "holder_deadline_set": words("true false"),
        "holder_deadline_elapsed": words("true false"),
        "leaf": words("source_boss boss_entry receipt_domain quest_log_encode chat_owner guild_chat_encode "
                      "npc_encode expert_modes combat_encode world_map transfer_recovery "
                      "container_views_encode chat_revision npc_revision expert_revision combat_owner"),
    },
    "join_snapshot_refused": {"phase": PHASE, "cause": PHASE | REFUSAL, "outcome": REFUSAL},
    "join_prepare_failed": {"phase": PHASE, "cause": PHASE | REFUSAL},
    "join_preparation_refused": {"cause": PHASE | REFUSAL},
    "promotion_login_snapshot_unavailable": {"kind": REFUSAL, "outcome": REFUSAL, "reason": REFUSAL},
    "connection_admit_failed": {"outcome": END | REFUSAL, "end": END, "cause": REFUSAL},
    "connection_admitted": {},
    "join_progress": {
        "phase": PHASE, "first_entry": words("Positioned Reconciled RefusedUnavailable RefusedStaleAuthority "
                                             "RefusedRejected NotRequired Skipped"), "entry_stage": ENTRY,
        "cause": REFUSAL,
    },
    "transport_close": {"outcome": END, "end": END, "served": words("true false")},
}
MS = (0, 120000)
CODE = {"reason_code": (1000, 1299), "code": (1000, 1299)}
NUMBERS = {
    "serve_end": {"next_command_id": SERVE_COUNT, "server_sequence": SERVE_COUNT},
    "serve_command_close": {"next_command_id": SERVE_COUNT},
    "serve_read_failed": {"command_id": SERVE_COUNT},
    "admission_refused": CODE | {"wait_ms": MS},
    "admission_entry_decision": {"attempts": (1, 64), "elapsed_ms": MS, "held_ms": MS},
    "familiar_login_failure": {"attempt": (1, 64)},
    "join_read_refused": {"elapsed_ms": MS, "holder_remaining_ms": MS},
    "join_snapshot_refused": CODE,
    "join_prepare_failed": CODE,
    "join_preparation_refused": CODE,
    "promotion_login_snapshot_unavailable": {"elapsed_ms": MS},
    "connection_admit_failed": CODE | {"elapsed_ms": MS},
    "connection_admitted": {"elapsed_ms": MS, "ms": MS},
    "transport_close": CODE | {"elapsed_ms": MS, "ms": MS},
}
HEADER = re.compile(
    r"oteryn-game-server ts=[0-9]{1,20} level=(?:debug|info|warn|error|trace) "
    r"module=(?:gameplay_transport|admission|transport) event=([a-z_]{1,48})(?: |$)"
)
FIELD = re.compile(r"([a-z_][a-z0-9_]{0,47})=([A-Za-z0-9._:/+\-]{1,256})")
TRACE = re.compile(r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}")
DECIMAL = re.compile(r"[0-9]{1,6}")
MAX_ROWS = 4096
MAX_TRACES = 512


class Redactor:
    def __init__(self):
        self.ordinals = {}

    def parse(self, raw):
        if len(raw) > 32768:
            return None
        # The renderer appends detail last; its contents are never fields.
        line = raw.rstrip("\n").partition(' detail="')[0]
        if not line.isascii() or any(ord(char) < 32 or ord(char) == 127 for char in line):
            return None
        header = HEADER.match(line)
        if header is None or header[1] not in VALUES:
            return None
        fields = {}
        for field in line[header.end():].split():
            pair = FIELD.fullmatch(field)
            if pair is None or pair[1] in fields or pair[1] in {"event", "module", "ts", "level"}:
                return None
            fields[pair[1]] = pair[2]
        event = header[1]
        row = {key: fields[key] for key, allowed in VALUES[event].items()
               if fields.get(key) in allowed}
        for key, (low, high) in NUMBERS.get(event, {}).items():
            value = fields.get(key, "")
            if DECIMAL.fullmatch(value) and low <= int(value) <= high:
                row[key] = int(value)
        if event == "serve_command_close":
            stage_family = SERVE_STAGE_FAMILIES.get(fields.get("stage"))
            if stage_family is not None:
                row["stage_family"] = stage_family
        if event in SERVE_REQUIRED and not all(key in row for key in SERVE_REQUIRED[event]):
            return None
        trace = fields.get("trace", "")
        if TRACE.fullmatch(trace):
            if trace not in self.ordinals and len(self.ordinals) < MAX_TRACES:
                self.ordinals[trace] = len(self.ordinals) + 1
            if trace in self.ordinals:
                row["attempt_ordinal"] = self.ordinals[trace]
        return event, row


def legacy_key(event, row):
    result = row.get("end", row.get("outcome"))
    key = event + (":" + result if result in END else "")
    if "reason_code" in row:
        key += ":" + str(row["reason_code"])
    return key


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--summary-file", type=Path)
    args = parser.parse_args()
    redactor = Redactor()
    counts = Counter()
    emitted = 0
    serve_emitted = 0
    for raw in sys.stdin.buffer:
        parsed = redactor.parse(raw.decode("ascii", errors="replace"))
        if parsed is None:
            continue
        event, row = parsed
        key = legacy_key(event, row)
        counts[key if len(counts) < 127 or key in counts else "overflow"] += 1
        if event in SERVE_REQUIRED:
            if serve_emitted < SERVE_MAX_ROWS:
                print(" ".join((event, *(f"{k}={v}" for k, v in row.items()))))
                serve_emitted += 1
            else:
                counts["serve_rows_truncated"] += 1
            continue
        if emitted < MAX_ROWS:
            print(" ".join((event, *(f"{k}={v}" for k, v in row.items()))))
            emitted += 1
    if args.summary_file is not None:
        args.summary_file.write_text(json.dumps(dict(counts), sort_keys=True) + "\n", encoding="ascii")


if __name__ == "__main__":
    main()
