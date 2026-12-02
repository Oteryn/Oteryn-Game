#!/usr/bin/env python3
"""Export only known diagnostic fields. Private harness directories stay local."""
import json
from pathlib import Path
import re
import sys


def extract(source, target, patterns):
    if not source.is_file():
        return
    lines = []
    for line in source.read_text(errors="replace").splitlines():
        for pattern in patterns:
            match = re.search(pattern, line)
            if match:
                lines.append(match[0])
                break
    target.write_text("".join(f"{line}\n" for line in lines))


def main():
    work, output = map(Path, sys.argv[1:3])
    output.mkdir(mode=0o700, parents=True, exist_ok=True)
    if len(sys.argv) == 4:
        extract(Path(sys.argv[3]), output / "run.log", (
            r"^LOGIN_LOCAL_RESULT=(?:PASS|READY|ADMITTED|FAIL|BLOCKED)(?: reason=[a-z_]{1,60})?$",
            r"^LOGIN_LOCAL_UP=READY$",
            r"^LOGIN_LOCAL_EVIDENCE character=1 source=platform_intent character_id=[0-9a-f-]{36}$",
            r"^LOGIN_LOCAL_EVIDENCE projection snapshot=accepted watermark=accepted$",
            r"^missing node event: (?:awaiting_assignment|event=[a-z_]+|operation=Publish[A-Za-z]+)",
            r"^ERROR (?:E[0-9]{4}|[A-Z_]{3,32})$",
        ))
        return
    extract(work / "node.log", output / "node.log", (
        r'event=character_bootstrap_failure (?:trace=[0-9a-f-]+ )?detail="stage=[a-z_]{1,50} reason=[a-z_]{1,50}\b',
        r'event=readiness (?:trace=[0-9a-f-]+ )?detail="ready=(?:true|false) ownership_generation=[0-9]+\b',
        r"event=(?:awaiting_assignment|content_activated|world_bundle|character_bootstrap)\b",
        r"operation=Publish(?:AccountCharacters|ProjectionWatermark)V1 result=(?:accepted|refused|unavailable)\b",
    ))
    source = work / "portal/report.json"
    if source.is_file():
        try:
            report = json.loads(source.read_text())
            urls = {key: value for key, value in report["baseUrls"].items()
                    if key in ("public", "internal", "nativeAdmission", "gateway")
                    and re.fullmatch(r"https?://127\.0\.0\.1:[0-9]{1,5}", value)}
            (output / "report.json").write_text(json.dumps({
                "status": "ready" if report.get("status") == "ready" else "unknown",
                "baseUrls": urls,
                "seeded": [key for key in ("account", "world", "channel", "route", "nativeClient", "intent")
                           if key in report.get("seed", {})],
            }, indent=2))
        except (ValueError, TypeError, KeyError):
            pass
    extract(work / "portal-harness.log", output / "portal.log", (
        r"^\[harness\] (?:services ready|startup failed [A-Za-z0-9_]+|(?:public|internal mTLS|native admission|gateway) listener not ready)$",
        r"^\[harness\] seed step (?:account|world|channel|route|nativeClient|custody|recoveryTrust|nativeEvidence|intent) failed \([0-3]\)",
    ))


if __name__ == "__main__":
    main()
