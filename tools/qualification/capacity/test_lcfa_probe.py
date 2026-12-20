import json
import unittest

import lcfa_probe


class LcfaProbe(unittest.TestCase):
    def stub(self, bad=False):
        calls = []
        def run(args, sql=None):
            calls.append(args[0])
            if args[0] == "ps":
                return ("a" if args[-1].endswith("platform-pg") else "b") * 64
            if args[0] == "inspect":
                if args[-1].endswith("fullstack-lock"):
                    return "project|nonce"
                service = "platform-pg" if args[-1][0] == "a" else "game-pg"
                return f"project|{'bad' if bad else 'nonce'}|{service}|true"
            self.assertIn("BEGIN READ ONLY;", sql)
            self.assertIn("statement_timeout = '2s'", sql)
            self.assertIn("/var/run/postgresql", args)
            if args[2][0] == "a":
                self.assertIn("account_character_feed", sql)
                return json.dumps(dict(feed_present=True, epoch_matches=True, cut_age_s=37,
                                       feed_update_age_s=1, snapshots=10, invalid_snapshots=0))
            self.assertIn("min(created_at)/1000.0", sql)
            return json.dumps(dict(outbox=4, oldest_age_s=36))
        return run, calls

    def test_backlog_and_cut_aggregates_remain_distinct(self):
        data = lcfa_probe.probe("project", "nonce", self.stub()[0])
        self.assertEqual(data["platform"]["cut_age_s"], 37)
        self.assertEqual(data["platform"]["feed_update_age_s"], 1)
        self.assertEqual(data["game"]["oldest_age_s"], 36)

    def test_owner_failure_blocks_sql(self):
        run, calls = self.stub(bad=True)
        with self.assertRaises(lcfa_probe.Refused):
            lcfa_probe.probe("project", "nonce", run)
        self.assertNotIn("exec", calls)
