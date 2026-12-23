import unittest

from sanitize_entry_log import HOLDER_NUMBERS, Redactor, legacy_key, parse_holder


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



class HolderLogTest(unittest.TestCase):
    PREFIX = "oteryn-game-server ts=1797000000000 level=info module=durability event="

    def test_rollup_and_caller_are_not_tagged(self):
        row = parse_holder(self.PREFIX + "holder_window window_ms=10000 held_ms=6020 passes=7 refused=8")
        self.assertEqual(row, ("holder_window",
                               {"window_ms": 10000, "held_ms": 6020, "passes": 7, "refused": 8}))
        row = parse_holder(self.PREFIX + "holder_usage passes=1 held_ms=5700 refused=5 "
                           "caller=crates/gameplay/dispatch/src/gameplay_transport/familiar_cast.rs:124:9 "
                           "refused_by=maintenance")
        self.assertEqual(row, ("holder_usage", {"owner_family": "familiar", "blocker_family": "maintenance",
                                               "passes": 1, "held_ms": 5700, "refused": 5}))

    def test_tagging_and_malicious_fields_are_closed(self):
        profile = " ".join(f"{key}=1" for key in HOLDER_NUMBERS["holder_tag_window"])
        prefix = self.PREFIX + "holder_tag_window "
        row = parse_holder(prefix + profile + " tag=admission_journal:crates/gameplay/durability/src/"
                           "durability/admission_journal.rs:9:4 "
                           "trace=5edf672e-cd69-47f1-b382-0c8bfbab293a "
                           'ip=192.0.2.3 token=SECRET detail="tag=secret"')
        self.assertEqual(row, ("holder_tag_window", {
            "tag_family": "admission_journal", "owner_family": "admission_journal",
            **{key: 1 for key in HOLDER_NUMBERS["holder_tag_window"]},
        }))
        row = parse_holder(prefix + profile + " tag=SECRET:/home/private/caller.rs:1:2")
        self.assertEqual(row[1]["tag_family"], "other")
        self.assertNotIn("SECRET", repr(row))
        self.assertNotIn("private", repr(row))
        self.assertNotIn("owner_family", row[1])
        self.assertIsNone(parse_holder(prefix + profile + " tag=secret tag=other"))
        self.assertIsNone(parse_holder(prefix + profile.replace("sql_count=1", "sql_count=18446744073709551616")
                                       + " tag=secret:other"))
        self.assertIsNone(parse_holder(prefix + profile + " " * 33000))
        self.assertIsNone(parse_holder(prefix + "passes=1 tag=secret:other"))
