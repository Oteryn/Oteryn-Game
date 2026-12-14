import json
import sys
from email.message import EmailMessage
from pathlib import Path
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "portal"))
from evidence import clean_log, trace_actions, verification_link


ORIGIN = "https://localhost:18443"
RECIPIENT = "signup@example.invalid"
LINK = f"{ORIGIN}/en/verify-email?token={'a' * 64}"


def test_mail_uses_exact_recipient_and_local_quoted_printable_link(tmp_path):
    def delivery(recipient, link):
        message = EmailMessage()
        message.set_content(f"Verify your email:\n\n{link}\n", cte="quoted-printable")
        return json.dumps({"to": [recipient], "raw": message.as_string()})

    mailbox = tmp_path / "mail.jsonl"
    assert verification_link(mailbox, RECIPIENT, ORIGIN) is None
    mailbox.write_text("\n".join([
        delivery("other@example.invalid", LINK),
        delivery(RECIPIENT, LINK.replace("localhost", "outside.example.invalid")),
        delivery(RECIPIENT, LINK + "&extra=wrong"),
        '{"to":',  # Incomplete append.
    ]))
    assert verification_link(mailbox, RECIPIENT, ORIGIN) is None
    with mailbox.open("a") as stream:
        stream.write("\n" + delivery(RECIPIENT, LINK))
    assert verification_link(mailbox, RECIPIENT, ORIGIN) == LINK


def test_trace_contains_actions_but_excludes_private_content(tmp_path):
    raw, clean = tmp_path / "raw.zip", tmp_path / "clean.zip"
    events = [
        {"type": "context-options", "version": 8, "options": {"storageState": "cookie"}},
        {"type": "before", "callId": "call@1", "apiName": "locator.fill",
         "params": {"value": "password"}, "stack": [RECIPIENT]},
        {"type": "after", "callId": "call@1", "error": {"message": LINK}, "result": {"url": LINK}},
        {"type": "frame-snapshot", "snapshot": {"dom": "private"}},
    ]
    with ZipFile(raw, "w") as trace:
        trace.writestr("trace.trace", "\n".join(map(json.dumps, events)))
        trace.writestr("trace.network", "cookie")
        trace.writestr("resources/private", LINK)
    trace_actions(raw, clean)
    with ZipFile(clean) as trace:
        assert set(trace.namelist()) == {"trace.trace", "trace.network"}
        assert trace.read("trace.network") == b""
        data = trace.read("trace.trace").decode()
        assert "locator.fill" in data
        assert "Action failed (details redacted)" in data
        for secret in ("password", RECIPIENT, LINK, "private", "storageState"):
            assert secret not in data


def test_logs_mask_literal_credentials_and_database_url(tmp_path):
    (tmp_path / "new-account.json").write_text(json.dumps({"email": RECIPIENT, "password": "short-secret"}))
    raw, clean = tmp_path / "raw.log", tmp_path / "clean.log"
    raw.write_text(f"form filled with {RECIPIENT} short-secret\npostgresql://user:pass@localhost/db\n{LINK}\n")
    clean_log(raw, clean, tmp_path, [])
    data = clean.read_text()
    assert "form filled with [REDACTED] [REDACTED]" in data
    assert "postgresql://" not in data and LINK not in data
