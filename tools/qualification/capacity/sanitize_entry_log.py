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
VALUES = {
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


# Tagged metrics are a subset, not additive to global caller/window counts.
HOLDER_HEADER = re.compile(
    r"oteryn-game-server ts=[0-9]{1,20} level=info module=durability "
    r"event=(holder_window|holder_usage|holder_tag_window)(?: |$)"
)
HOLDER_TOTAL = ("passes", "held_ms", "refused")
HOLDER_NUMBERS = {
    "holder_window": ("window_ms", *HOLDER_TOTAL),
    "holder_usage": HOLDER_TOTAL,
    "holder_tag_window": (*HOLDER_TOTAL, *("""
        window_ms max_ms wait_for_holder_ms sql_ms sql_count other_await_ms
        return_ms dispatch_ms work_ms refused_queue_lock refused_older_ticket
        refused_foreground_priority refused_deadline refused_holder_busy
        refused_no_live_holder retried_passes retries_on_passes max_retries_per_pass
        retry_intervals retry_delay_ms retry_delay_min_us retry_delay_max_us
    """.split())),
}
HOLDER_TAGS = {
    "admission_journal": "admission_journal",
    "observe_current_gameplay_fence": "character_fence_observation",
    "read_current_gameplay_fence": "character_fence_read",
    "active_soulpits": "active_soulpits",
}
HOLDER_SITE = re.compile(
    r"(crates/gameplay/(?:durability|dispatch)/src|apps/game-server/src)"
    r"/((?:[A-Za-z0-9_]+/)*[A-Za-z0-9_]+)\.rs:[0-9]{1,10}:[0-9]{1,10}"
)
HOLDER_OWNERS = {
    "admission_journal": "admission_journal", "projection": "projection",
    "account_characters_projection": "projection",
    "character_authority": "character_authority", "progression": "progression",
    "character_progression": "progression", "character_chat_name": "chat",
    "chat_intent": "chat", "world_party": "party", "cake_event": "world_event",
    "source_death": "world_event", "premium_fence": "premium",
    "grizzly_boss": "quest", "quest_admission": "quest", "raid_schedule": "raid",
    "familiar_cast": "familiar", "familiar_lifecycle": "familiar",
}


def owner_family(value):
    if value in ("maintenance", "none"):
        return value
    match = HOLDER_SITE.fullmatch(value)
    if match is None:
        return "other"
    for component in reversed(match[2].split("/")):
        if component in HOLDER_OWNERS:
            return HOLDER_OWNERS[component]
    return {
        "crates/gameplay/durability/src": "durability_other",
        "crates/gameplay/dispatch/src": "dispatch_other",
        "apps/game-server/src": "server_other",
    }[match[1]]


def parse_holder(line):
    if len(line) > 32768:
        return None
    line = line.rstrip("\n").partition(' detail="')[0]
    if not line.isascii() or any(ord(char) < 32 or ord(char) == 127 for char in line):
        return None
    header = HOLDER_HEADER.match(line)
    if header is None:
        return None
    event = header[1]
    fields = {}
    for field in line[header.end():].split():
        pair = FIELD.fullmatch(field)
        if pair is None or pair[1] in fields or pair[1] in {"event", "module", "ts", "level"}:
            return None
        fields[pair[1]] = pair[2]
    row = {}
    if event == "holder_usage":
        if "caller" not in fields:
            return None
        row["owner_family"] = owner_family(fields["caller"])
        if "refused_by" in fields:
            row["blocker_family"] = owner_family(fields["refused_by"])
    elif event == "holder_tag_window":
        tag, sep, suffix = fields.get("tag", "").partition(":")
        if not sep or not suffix:
            return None
        row["tag_family"] = HOLDER_TAGS.get(tag, "other")
        if tag in HOLDER_TAGS and tag != "active_soulpits":
            row["owner_family"] = owner_family(suffix)
    for key in HOLDER_NUMBERS[event]:
        value = fields.get(key, "")
        if re.fullmatch(r"[0-9]{1,20}", value) is None or int(value) > (1 << 64) - 1:
            return None
        row[key] = int(value)
    return event, row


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
    holders_emitted = 0
    for raw in sys.stdin.buffer:
        line = raw.decode("ascii", errors="replace")
        holder = parse_holder(line)
        if holder is not None:
            event, row = holder
            counts[event] += 1
            if holders_emitted < 8192:
                print(" ".join((event, *(f"{k}={v}" for k, v in row.items()))))
                holders_emitted += 1
            else:
                counts["holder_rows_truncated"] += 1
            continue
        parsed = redactor.parse(line)
        if parsed is None:
            continue
        event, row = parsed
        key = legacy_key(event, row)
        counts[key if len(counts) < 127 or key in counts else "overflow"] += 1
        if emitted < MAX_ROWS:
            print(" ".join((event, *(f"{k}={v}" for k, v in row.items()))))
            emitted += 1
    if args.summary_file is not None:
        args.summary_file.write_text(json.dumps(dict(counts), sort_keys=True) + "\n", encoding="ascii")


if __name__ == "__main__":
    main()
