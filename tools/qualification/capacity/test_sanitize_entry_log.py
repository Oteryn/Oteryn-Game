import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from sanitize_entry_log import Redactor, SERVE_MAX_ROWS, legacy_key


HEADER = "oteryn-game-server ts=1797000000000 level=warn module=gameplay_transport event="
TRACE = "01a27f45-dec5-739e-9f8d-8576a2aa05d8"
OTHER = "01a27f45-dec5-739e-9f8d-8576a2aa05d9"


class EntryLogTest(unittest.TestCase):
    def test_interleaved_real_format_has_only_run_local_ordinal(self):
        r = Redactor()
        self.assertEqual(r.parse(HEADER + f"connection_admitted trace={TRACE} elapsed_ms=5321"),
                         ("connection_admitted", {"elapsed_ms": 5321, "attempt_ordinal": 1}))
        self.assertEqual(r.parse(HEADER + f"join_progress trace={OTHER} phase=sessions first_entry=Positioned"),
                         ("join_progress", {"phase": "sessions", "first_entry": "Positioned",
                                            "attempt_ordinal": 2}))
        self.assertEqual(r.parse(HEADER + f"familiar_login_failure trace={TRACE} stage=equipment "
                                 "kind=RootNotReady attempt=1"),
                         ("familiar_login_failure", {"stage": "equipment", "kind": "RootNotReady",
                                                     "attempt": 1, "attempt_ordinal": 1}))
        self.assertEqual(Redactor().parse(HEADER + f"join_prepare_failed trace={OTHER} phase=sessions code=1051"),
                         ("join_prepare_failed", {"phase": "sessions", "code": 1051, "attempt_ordinal": 1}))

    def test_detail_and_non_allowlisted_values_never_participate(self):
        r = Redactor()
        row = r.parse(HEADER + "join_progress phase=SECRET_001 first_entry=Positioned "
                      f"caller=src/node.rs:99 character={TRACE} elapsed_ms=1100 "
                      f'detail="forged trace={TRACE} phase=world token=T0 cóż"')
        self.assertEqual(row, ("join_progress", {"first_entry": "Positioned"}))
        self.assertEqual(r.parse(HEADER + "familiar_login_failure stage=equipment "
                                 "kind=Database:ABC attempt=000000001 access_token=PRIVATE"),
                         ("familiar_login_failure", {"stage": "equipment"}))
        self.assertIsNone(r.parse("other-service " + HEADER + "join_progress phase=world"))
        self.assertIsNone(r.parse(HEADER + "join_progress phase=world phase=sessions"))
        self.assertIsNone(r.parse(HEADER + "join_progress event=transport_close phase=world"))

    def test_bounds_and_previous_close_count(self):
        r = Redactor()
        row = r.parse(HEADER + "transport_close outcome=admitted_then_closed served=false "
                      "reason_code=1051 elapsed_ms=120001 id=169600")
        self.assertEqual(row, ("transport_close", {"outcome": "admitted_then_closed",
                                                   "served": "false", "reason_code": 1051}))
        self.assertEqual(legacy_key(*row), "transport_close:admitted_then_closed:1051")
        self.assertEqual(r.parse(HEADER + "join_prepare_failed phase=activity_scope "
                                 "trace=arbitrary-private-identifier code=4321"),
                         ("join_prepare_failed", {"phase": "activity_scope"}))
        self.assertIsNone(r.parse(HEADER + "join_progress phase=world " + "x" * 32769))



class LiveCloseLogTest(unittest.TestCase):
    def test_exact_wire_close_preserves_closed_values_not_source(self):
        r = Redactor()
        line = HEADER + f"serve_end trace={TRACE} reason=disconnected phase=visibility " \
               'source=/host/private/credentials.rs:30:1 next_command_id=2 server_sequence=18 ' \
               'ip=192.0.2.9 detail="token=NEVER_EMIT"'
        self.assertEqual(r.parse(line), ("serve_end", {
            "reason": "disconnected", "phase": "visibility", "next_command_id": 2,
            "server_sequence": 18, "attempt_ordinal": 1,
        }))
        cmd = HEADER + "serve_command_close stage=command.execute.buffer_step kind=none command=1 next_command_id=2"
        self.assertEqual(r.parse(cmd), ("serve_command_close", {
            "kind": "none", "command": "1", "next_command_id": 2, "stage_family": "step_buffer",
        }))
        self.assertIsNone(r.parse(cmd.replace("command=1", "command=3000")))
        self.assertIsNone(r.parse(cmd.replace("kind=none", "kind=secret")))
        self.assertIsNone(r.parse(cmd.replace("stage=command.execute.buffer_step", "stage=/private/file")))
        self.assertIsNone(r.parse(line.replace("reason=disconnected", "reason=secret")))
        self.assertIsNone(r.parse(HEADER + "visibility_refresh_refused step=secret"))
        self.assertIsNone(r.parse(HEADER + "serve_read_failed phase=frame_error error=secret"))
        self.assertEqual(r.parse(HEADER + "serve_read_failed phase=frame_error error=ConnectionReset "
                                 "os_error=104 command_id=1000000"),
                         ("serve_read_failed", {"phase": "frame_error", "error": "ConnectionReset"}))

    def test_closed_event_cap_counts_truncation_and_keeps_regular_events(self):
        line = HEADER + "visibility_refresh_refused step=world_map"
        bogus = HEADER + "serve_end reason=private"
        with tempfile.TemporaryDirectory() as work:
            summary = Path(work) / "summary.json"
            proc = subprocess.run(
                [sys.executable, "-B", str(Path(__file__).with_name("sanitize_entry_log.py")),
                 "--summary-file", str(summary)],
                input="\n".join([line] * (SERVE_MAX_ROWS + 2)
                                + [bogus, HEADER + "transport_close outcome=admitted_then_disconnected"]),
                text=True, capture_output=True, check=True,
            )
            self.assertEqual(proc.stdout.splitlines(), ["visibility_refresh_refused step=world_map"]
                             * SERVE_MAX_ROWS + ["transport_close outcome=admitted_then_disconnected"])
            self.assertEqual(json.loads(summary.read_text()), {
                "visibility_refresh_refused": SERVE_MAX_ROWS + 2, "serve_rows_truncated": 2,
                "transport_close:admitted_then_disconnected": 1,
            })
