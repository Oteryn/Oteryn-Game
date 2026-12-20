import os
from pathlib import Path
import tempfile
import unittest
import uuid

import stage


class StageTest(unittest.TestCase):
    def test_only_exact_loopback_origins(self):
        self.assertEqual(stage.origin("https://localhost:5000", "https"), "https://localhost:5000")
        for value in ("https://localhost.example:4", "https://localhost:4/../",
                      "https://attacker@localhost:4", "https://127.0.0.1:4?x=3"):
            with self.subTest(value=value), self.assertRaises(stage.Refused):
                stage.origin(value, "https")

    def test_no_cross_origin_credentials(self):
        with self.assertRaises(stage.Refused):
            stage.local_url("https://localhost:4000", "https://127.0.0.1:5000/oauth/authorize")

    def test_only_form_with_expected_action(self):
        body = b'<form action="/en/login" method="post"><input type="hidden" name="_csrf" value="c"></form>'
        self.assertEqual(stage.form(body, "https://localhost:4/en/login", "https://localhost:4", "/en/login"),
                         ("https://localhost:4/en/login", {"_csrf": "c"}))
        bad = body.replace(b'action="/', b'action="https://invalid.example/')
        with self.assertRaises(stage.Refused):
            stage.form(bad, "https://localhost:4/en/login", "https://localhost:4", "/en/login")

    def test_callback_matches_state_and_port_and_is_not_followed(self):
        redirect = "http://127.0.0.1:4101/callback"
        self.assertEqual(stage.oauth_callback(redirect, "state", redirect + "?state=state&code=c"), "c")
        for suffix in ("?state=bad&code=c", "?state=state&code=a&code=b", "?state=state&code=a#spoof"):
            with self.assertRaises(stage.Refused):
                stage.oauth_callback(redirect, "state", redirect + suffix)
        with self.assertRaises(stage.Refused):
            stage.oauth_callback(redirect, "state", redirect.replace("4101", "4102") + "?state=state&code=a")

    def test_attempt_ref_is_v7(self):
        value = stage.attempt_ref()
        self.assertEqual(uuid.UUID(value).version, 7)
        self.assertNotEqual(value, stage.attempt_ref())

    def test_grant_must_match_scope_and_loopback_route(self):
        data = {"protocol_version": 2, "attempt_ref": "x", "world_id": "w", "channel_id": "c",
                "endpoint": {"host": "127.0.0.1", "port": 8, "tls_server_name": "localhost",
                             "alpn": stage.GAME_ALPN, "protocol_major": 1, "transport_profile": 1},
                "grant": {"profile": "oteryn-pre-admission-v1", "token": "one.two.three",
                          "valid_for_seconds": 30}}
        self.assertEqual(stage.checked_grant(data, "x", "w", "c", 8), "one.two.three")
        with self.assertRaises(stage.Refused):
            stage.checked_grant(data, "x", "w", "different", 8)
        data["endpoint"]["host"] = "8.8.8.8"
        with self.assertRaises(stage.Refused):
            stage.checked_grant(data, "x", "w", "c", 8)

    def test_private_grant_replaced_atomically_with_private_mode(self):
        with tempfile.TemporaryDirectory() as work:
            p = Path(work) / "grant"
            stage.private_write(p, "test token")
            self.assertEqual(p.read_text(), "test token")
            self.assertEqual(p.stat().st_mode & 0o777, 0o600)
            self.assertEqual(os.listdir(work), ["grant"])


if __name__ == "__main__":
    unittest.main()
