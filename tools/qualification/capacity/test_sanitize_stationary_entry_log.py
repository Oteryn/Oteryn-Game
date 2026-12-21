import unittest

from sanitize_stationary_entry_log import Redactor, legacy_key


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
