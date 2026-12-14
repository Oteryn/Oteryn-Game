"""Keep mail private and export a Playwright trace containing only action timings."""
import json
import re
import sys
from email import policy
from email.parser import Parser
from pathlib import Path
from urllib.parse import urlsplit
from zipfile import ZIP_DEFLATED, ZipFile


def verification_link(messages, recipient, origin):
    """Find the delivered English verification link for this envelope recipient."""
    if not messages.is_file():
        return None
    for line in messages.read_text().splitlines():
        try:
            delivery = json.loads(line)
        except json.JSONDecodeError:
            # The mail sink may still be appending a delivery.
            continue
        if recipient not in delivery["to"]:
            continue
        message = Parser(policy=policy.default).parsestr(delivery["raw"])
        body = message.get_body(preferencelist=("plain",))
        if body is None:
            continue
        for link in re.findall(r'https://[^\s<>"\']+', body.get_content()):
            url = urlsplit(link)
            if (
                f"{url.scheme}://{url.netloc}" == origin
                and url.path == "/en/verify-email"
                and not url.fragment
                and re.fullmatch(r"token=[0-9a-f]{64}", url.query)
            ):
                return link
    return None


ACTION_KEYS = {
    "context-options": ("version", "browserName", "wallTime", "monotonicTime", "sdkLanguage"),
    "before": ("callId", "startTime", "apiName", "class", "method", "pageId", "parentId"),
    "after": ("callId", "endTime"),
}


def trace_actions(raw_path, output_path):
    """Copy only Playwright action metadata. Drop content, URLs, errors and network."""
    with ZipFile(raw_path) as raw, ZipFile(output_path, "w", ZIP_DEFLATED) as safe:
        for name in raw.namelist():
            if not re.fullmatch(r"(?:\d+-)?trace\.trace", name):
                continue
            actions = []
            for line in raw.read(name).splitlines():
                event = json.loads(line)
                kind = event["type"]
                if kind not in ACTION_KEYS:
                    continue
                record = {"type": kind}
                for key in ACTION_KEYS[kind]:
                    if key in event:
                        record[key] = event[key]
                if kind == "context-options":
                    record["origin"] = "library"
                    record["options"] = {}
                if kind == "before":
                    record["params"] = {}
                if kind == "after" and event.get("error"):
                    record["error"] = {"name": "Error", "message": "Action failed (details redacted)"}
                actions.append(json.dumps(record))
            safe.writestr(name, "\n".join(actions) + "\n")
            safe.writestr(name.replace(".trace", ".network"), "")


def clean_log(source, destination, work, revisions):
    sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "game_platform"))
    from redact import redact

    secrets = []
    for name, fields in (
        ("identity.json", ("email", "password")),
        ("new-account.json", ("email", "password")),
        ("portal-extra.json", ("OTERYN_SMTP_PASSWORD", "OTERYN_RESET_DELIVERY_KEY")),
    ):
        path = work / name
        if path.is_file():
            entry = json.loads(path.read_text())
            for account in entry.get("accounts", [entry]):
                secrets.extend(account[key] for key in fields)
    for secret in (work / "config").glob("*-password"):
        value = secret.read_text().strip()
        if value:
            secrets.append(value)
    contents = source.read_text(errors="replace")
    for value in sorted(secrets, key=len, reverse=True):
        contents = contents.replace(value, "[REDACTED]")
    destination.write_text(redact(contents, revisions))


if __name__ == "__main__":
    source, destination, work, *revisions = sys.argv[1:]
    try:
        clean_log(Path(source), Path(destination), Path(work), revisions)
    except (OSError, ValueError, KeyError):
        sys.exit("Full-stack diagnostic redaction failed")
