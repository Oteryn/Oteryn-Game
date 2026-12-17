#!/usr/bin/env python3
"""Exercise the actual run.sh stage, traps and monitor with disposable commands."""

import os
import re
import selectors
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

# The workflows run this file only; it carries the node boot tool tests with it.
from test_node_boot_tools import (  # noqa: F401
    FailureSummaryTests,
    KnobTests,
    PgObserveTests,
    PremiumFixtureTests,
    ReadyActivationTests,
    ReuseTests,
    SeamPassThroughTests,
    StageDumpTests,
    TimelineTests,
)

SOURCE = Path(__file__).resolve().with_name("run.sh")
# An explicit source path also runs the same fixture against a saved baseline.
if len(sys.argv) > 1 and sys.argv[1].endswith("run.sh"):
    SOURCE = Path(sys.argv.pop(1))
TEXT = SOURCE.read_text()


def function(name):
    ending = (
        r"^PY_RUNTIME_DIAGNOSTICS\n.*?^}"
        if name == "start_runtime_diagnostics"
        else r"^}"
    )
    found = re.search(rf"(?ms)^{name}\(\).*?{ending}", TEXT)
    return found.group(0) if found else ""


class RuntimeEvidenceTests(unittest.TestCase):
    def test_served_content_revision_is_the_characters_interpretation(self):
        # NBSEAM: the quest and Task Board owners refuse a Character whose stored progression
        # content differs from the served readiness.content_revision (ProgressionContextMismatch).
        interpretation = (
            re.search(r"^readonly INTERPRETATION=\(([^)]*)\)$", TEXT, re.MULTILINE)
            .group(1)
            .split()
        )
        readiness = TEXT.split("[readiness]\n", 1)[1].split("\n[", 1)[0]
        served = re.search(
            r'^content_revision = "([^"]*)"$', readiness, re.MULTILINE
        ).group(1)
        self.assertEqual(
            served.replace("${INTERPRETATION[2]}", interpretation[2]), interpretation[2]
        )
        harness = SOURCE.parents[3].joinpath("apps/game-server/src/qualification.rs")
        if harness.exists():
            rust = harness.read_text()
            content = re.search(
                r'const INTERPRETATION: \[&str; 4\] = \[\s*"[^"]*",\s*"[^"]*",\s*"([^"]*)"',
                rust,
            ).group(1)
            self.assertEqual(content, interpretation[2])
            self.assertNotRegex(rust, r'content_revision"?: "')

    def test_bootstrap_close_keeps_only_safe_refusal_fields(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        lines = [
            "oteryn-game-server event=transport_close outcome=protocol_violation "
            "served=false reason_code=1051 trace=hidden session=hidden ticket=hidden",
            "oteryn-game-server event=transport_close outcome=refused_classified "
            "served=false reason_code=65536 payload=hidden",
            "oteryn-game-server event=transport_close outcome=refused_classified "
            "served=false reason_code=12x",
            "oteryn-game-server event=transport_close outcome=admitted_then_closed "
            "served=true reason_code=999",
            "oteryn-game-server event=transport_close outcome=hidden "
            "served=false reason_code=999",
        ]
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        self.assertEqual(result.stdout.count("event=transport_close"), 3)
        self.assertIn("outcome=protocol_violation served=false reason_code=1051", result.stdout)
        self.assertEqual(result.stdout.count("reason_code="), 1)
        self.assertNotIn("hidden", result.stdout)

    def test_logout_failures_keep_only_closed_schema_stage_and_kind(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        lines = [
            (
                "oteryn-game-server event=session_durability_failed stage=logout_settle kind=holder_busy "
                "database_url=secret character=secret payload=secret"
            ),
            "oteryn-game-server event=logout_unknown stage=pvp_refresh kind=unknown",
            "oteryn-game-server event=session_durability_failed stage=secret kind=secret",
        ]
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        self.assertIn(
            "event=session_durability_failed kind=holder_busy failure_stage=logout_settle",
            result.stdout,
        )
        self.assertIn(
            "event=logout_unknown kind=unknown failure_stage=pvp_refresh", result.stdout
        )
        self.assertNotIn("secret", result.stdout)

    def test_loss_blockers_keep_closed_stages_without_sensitive_fields(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        expected = [
            ("logout_busy", "foreground_demand"),
            ("logout_busy", "admitted_binding"),
            ("logout_busy", "activity_scope"),
            ("logout_busy", "zones_before_reconcile"),
            ("logout_busy", "newhaven_travel"),
            ("logout_busy", "spell_reconcile"),
            ("logout_busy", "zones_after_reconcile"),
            ("logout_busy", "release_fence"),
            ("logout_busy", "release_not_applicable"),
            ("logout_busy", "release_retry_lifted"),
            ("control_loss_reconcile_pending", "item_effects"),
            ("control_loss_reconcile_pending", "gourmet_checkpoint"),
            ("control_loss_reconcile_pending", "native_cast"),
            ("control_loss_reconcile_pending", "soul_war_source_use"),
            ("control_loss_reconcile_pending", "familiar_cast"),
            ("control_loss_reconcile_pending", "world_items"),
            ("control_loss_reconcile_pending", "parameters"),
            ("control_loss_reconcile_pending", "training_save"),
            ("control_loss_reconcile_pending", "pending_spell_commit"),
            ("control_loss_reconcile_pending", "actor_unreserved"),
            ("control_loss_reconcile_pending", "newhaven_travel"),
            ("session_durability_failed", "loss_session"),
            ("session_durability_failed", "loss_session_time"),
            ("session_durability_failed", "training_session"),
            ("session_durability_failed", "training_readback"),
            ("session_durability_failed", "stamina_session"),
            ("session_durability_failed", "hunting_stamina_readback"),
            ("session_durability_failed", "proficiency_readback"),
            ("session_durability_failed", "appearance_observation"),
            ("character_authority_check_failed", "recovery_fence"),
            ("character_authority_check_failed", "offline_training"),
            ("character_authority_check_failed", "npc_purchase"),
            ("character_authority_check_failed", "creation"),
            ("character_authority_check_failed", "bazaar"),
            ("character_authority_check_failed", "revision_chain"),
            ("character_authority_check_failed", "appearance"),
            ("character_authority_check_failed", "build_chain"),
            ("character_authority_check_failed", "proficiency_history"),
            ("character_authority_check_failed", "familiar_chain"),
            ("character_authority_check_failed", "spell_familiar_group"),
            ("character_authority_check_failed", "spell_item_chain"),
            ("character_authority_check_failed", "audit_payload"),
        ]
        lines = [
            f"oteryn-game-server event={event} stage={stage} "
            "account=secret transport=secret receipt=secret"
            for event, stage in expected
        ]
        lines.append("oteryn-game-server event=logout_busy stage=secret")
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        for event, stage in expected:
            self.assertIn(f"event={event} failure_stage={stage}", result.stdout)
        self.assertNotIn("secret", result.stdout)

    def test_logout_retry_leaves_survive_bounded_monitor(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        expected = [
            ("logout_busy", "release_retry_lifted"),
            ("logout_busy", "release_drome_sync"),
            ("logout_busy", "release_death_save"),
            ("logout_busy", "release_timed_equipment"),
            ("logout_busy", "release_item_effects"),
            ("logout_busy", "release_fence_wait"),
            ("logout_busy", "release_wheel_or_monk_save"),
            ("logout_busy", "release_spell_training"),
            ("logout_busy", "release_gourmet_checkpoint"),
            ("logout_busy", "release_condition_save"),
            ("logout_busy", "release_kill_rewards"),
            ("logout_busy", "release_familiar_save"),
            ("logout_busy", "release_offline_training"),
            ("logout_busy", "release_commit_holder"),
            ("logout_busy", "release_retry_unfenced"),
        ]
        lines = [
            f"oteryn-game-server event={event} stage={stage} account=secret"
            for event, stage in expected
        ]
        lines.append("oteryn-game-server event=logout_busy stage=unexpected_release_secret")
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        for event, stage in expected:
            self.assertIn(f"event={event} failure_stage={stage}", result.stdout)
        self.assertNotIn("secret", result.stdout)

    def test_loss_publication_and_grace_keep_only_fixed_results_and_stages(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        expected = [
            f"event=control_loss_result kind={kind}"
            for kind in (
                "recorded",
                "resumed_history",
                "terminal",
                "unknown",
                "not_applicable",
                "refused",
            )
        ]
        expected.extend(
            [
                "event=control_loss_publication stage=entry",
                "event=control_loss_publication kind=pending stage=loss_readback",
                "event=control_loss_publication kind=pending stage=native_publication",
                "event=control_loss_grace stage=entry",
            ]
        )
        expected.extend(
            f"event=control_loss_grace kind=pending stage={stage}"
            for stage in (
                "activity_successor",
                "staff_release",
                "terminal_session",
                "combat_hold",
                "foreground_demand",
                "death_save",
                "activity_return",
                "activity_publish",
                "item_effects",
                "release_fence",
                "familiar_save",
                "training_save",
                "wheel_gift",
                "monk_save",
                "gourmet_checkpoint",
                "condition_save",
                "kill_rewards",
                "release_not_applicable",
                "release_not_expired",
                "release_settle",
                "release_commit",
                "retire",
            )
        )
        # Separate schema coverage from the per-event cap exercised below.
        for offset in range(0, len(expected), 8):
            batch = expected[offset : offset + 8]
            lines = [
                f"oteryn-game-server {fields} account=secret character=secret "
                "transport=secret receipt=secret connection_generation=secret "
                "lease_generation=secret state=secret database_url=secret payload=secret"
                for fields in batch
            ]
            lines.append(
                "oteryn-game-server event=control_loss_grace stage=secret kind=secret"
            )
            script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
            result = subprocess.run(
                [sys.executable, "-c", script, "unused", "test", "1", "0"],
                capture_output=True,
                text=True,
                check=True,
            )
            for fields in batch:
                self.assertIn(fields.replace("stage=", "failure_stage="), result.stdout)
            self.assertNotIn("secret", result.stdout)

    def test_grace_deduplicates_before_numbers_and_keeps_event_and_total_caps(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        lines = [
            f"oteryn-game-server event=control_loss_grace stage=combat_hold kind=pending "
            f"ts={index} ms={index} server_sequence={index}"
            for index in range(200)
        ]
        lines.extend(
            f"oteryn-game-server event=control_loss_grace stage={stage} kind=pending"
            for stage in (
                "foreground_demand",
                "death_save",
                "activity_return",
                "activity_publish",
                "item_effects",
                "release_fence",
                "familiar_save",
                "training_save",
                "wheel_gift",
                "monk_save",
                "gourmet_checkpoint",
                "condition_save",
                "kill_rewards",
                "release_commit",
                "retire",
            )
        )
        # Exhausting grace's own budget leaves space for the lifecycle result.
        lines.append("oteryn-game-server event=control_loss_result kind=recorded")
        for event in (
            "serve_end",
            "serve_command_end",
            "command_guard_failed",
            "join_prepare_failed",
            "listener_poll_slow",
            "listener_connection_poll_slow",
            "pass_dropped",
            "step_rejected_dawnport",
            "step_rejected_source_map",
            "step_rejected_dead",
            "step_rejected_lane",
            "step_rejected_pvp_locks",
            "step_rejected_stale_position",
            "step_rejected_pending_spell",
            "step_rejected_drome",
            "step_rejected_movement",
        ):
            lines.extend(
                f"oteryn-game-server event={event} "
                f"source=crates/gameplay/example_{index}.rs:1:1"
                for index in range(32)
            )
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        records = [
            line
            for line in result.stdout.splitlines()
            if line.startswith("NODE_BOOT_RUNTIME ")
        ]
        grace = [line for line in records if "event=control_loss_grace " in line]
        self.assertEqual(len(records), 128)
        self.assertEqual(len(grace), 16)
        self.assertEqual(sum("failure_stage=combat_hold " in line for line in grace), 2)
        self.assertIn("event=control_loss_grace records=16", result.stdout)
        self.assertIn("event=control_loss_result kind=recorded", result.stdout)

    def test_appearance_failures_keep_only_closed_classes(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        for event, classes in (
            (
                "appearance_initial_failed",
                ("observation", "mappings", "attach", "encode"),
            ),
            (
                "appearance_observation_failed",
                ("content", "fence", "revision", "state", "visibility", "conditions"),
            ),
        ):
            lines = [
                f"oteryn-game-server event={event} class={kind} "
                "account=secret character=secret session=secret role=secret "
                "error=secret payload=secret"
                for kind in classes
            ]
            lines.append(f"oteryn-game-server event={event} class=secret")
            script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
            result = subprocess.run(
                [sys.executable, "-c", script, "unused", "test", "1", "0"],
                capture_output=True,
                text=True,
                check=True,
            )
            for kind in classes:
                self.assertIn(f"event={event} class={kind}", result.stdout)
            self.assertNotIn("secret", result.stdout)

    def test_startup_integrity_failure_reports_only_closed_check_once(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            log = root / "node.log"
            lines = [
                (
                    "oteryn-game-server module=durability "
                    "event=character_authority_check_failed stage=creation "
                    "account=secret error=secret sql=secret"
                ),
                (
                    "oteryn-game-server module=durability "
                    "event=character_authority_check_failed stage=secret"
                ),
                (
                    "oteryn-game-server module=other "
                    "event=character_authority_check_failed stage=bazaar"
                ),
                "oteryn-game-server module=durability event=other stage=build_chain",
            ]
            log.write_text(
                "\n".join(lines * 30)
                + "\n"
                + ("x" * 4097)
                + lines[0]
                + "\n"
                + "oteryn-game-server module=durability "
                "event=character_authority_check_failed stage=audit_payload\n"
            )
            script = (
                f"node_log={log}\nNODE_BOOT_WORLD=1\n"
                + function("report_character_authority_failures")
                + "\nreport_character_authority_failures superseding_replacement\n"
            )
            result = subprocess.run(
                ["bash", "-c", script], capture_output=True, text=True, check=True
            )
            self.assertEqual(
                result.stdout.splitlines(),
                [
                    (
                        "NODE_BOOT_CHARACTER_AUTHORITY_CHECK stage=superseding_replacement "
                        "world_bundle=1 check=creation"
                    ),
                    (
                        "NODE_BOOT_CHARACTER_AUTHORITY_CHECK stage=superseding_replacement "
                        "world_bundle=1 check=audit_payload"
                    ),
                ],
            )
            self.assertNotIn("secret", result.stdout)

    def test_step_rejections_keep_only_closed_schema_fields(self):
        monitor = function("start_runtime_diagnostics").split(
            "<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1
        )[1]
        prefix = monitor.split("print(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        events = [
            f"step_rejected_{branch}"
            for branch in (
                "dawnport",
                "source_map",
                "dead",
                "lane",
                "pvp_locks",
                "stale_position",
                "pending_spell",
                "drome",
                "movement",
                "holder_busy",
            )
        ]
        lines = [
            f"oteryn-game-server event={event} kind=Actor character=secret "
            "position=secret database_url=secret"
            for event in events
        ]
        lines.append("oteryn-game-server event=step_rejected_movement kind=secret")
        script = prefix + "\n" + "\n".join(f"report({line!r})" for line in lines)
        result = subprocess.run(
            [sys.executable, "-c", script, "unused", "test", "1", "0"],
            capture_output=True,
            text=True,
            check=True,
        )
        for event in events:
            self.assertIn(f"event={event} ", result.stdout)
        self.assertIn("kind=Actor", result.stdout)
        self.assertNotIn("secret", result.stdout)

    def exercise(self, signum):
        inbound_phases = (
            "frame",
            "frame_error",
            "held",
            "step_due",
            "probe",
            "server_message",
            "serene",
            "quest_log",
            "chat",
            "visibility",
            "combat",
            "chase",
            "target_move",
            "npc",
        )
        authority_stages = (
            "recovery_fence",
            "offline_training",
            "npc_purchase",
            "creation",
            "bazaar",
            "revision_chain",
            "appearance",
            "build_chain",
            "proficiency_history",
            "familiar_chain",
            "spell_familiar_group",
            "spell_item_chain",
            "audit_payload",
        )
        # Cover every label across both signal fixtures without exceeding the
        # monitor's limit of sixteen records for this event.
        authority_stages = (
            authority_stages[::2]
            if signum == signal.SIGTERM
            else authority_stages[1::2]
        )
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            work = root / "work"
            work.mkdir()
            (work / "vars").touch()
            (work / "node.log").touch()
            definitions = "\n".join(
                function(name)
                for name in [
                    "start_runtime_diagnostics",
                    "stop_runtime_diagnostics",
                    "stop_pg_sampler",
                    "pg_observability_dump",
                    "interrupted",
                    "cleanup",
                    "report_join_diagnostics",
                    "stage",
                ]
            )
            trap_lines = "\n".join(re.findall(r"^trap .+$", TEXT, re.MULTILINE))
            script = f"""#!/usr/bin/env bash
set -Eeuo pipefail
WORK={work}
BASE={root / "base"}
VARS="$WORK/vars"
node_log="$WORK/node.log"
NODE_PID=""
RUNTIME_DIAGNOSTICS_PID=""
PG_SAMPLER_PID=""
ACTIVE_STAGE=setup
NODE_BOOT_WORLD=1
NODE_BOOT_SPELLS=0
NODE_BOOT_PROFILE=sorcerer
SERVICE_USER=fixture
PG_CONTAINER=fixture
result=NODE_BOOT_FAIL
declare -A STATUS=()
ORDER=()
evidence() {{ printf 'NODE_BOOT_EVIDENCE %s\\n' "$*"; }}
compose() {{ :; }}
docker() {{ :; }}
sudo() {{ :; }}
{definitions}
{trap_lines}
blocked() {{
  printf 'FIXTURE_RUNNING\\n'
  while [[ ! -e "$WORK/release" ]]; do sleep 1; done
}}
echo 'NODE_BOOT_RESULT=NODE_BOOT_PASS'
stage seam_stages -- blocked
"""
            harness = root / "harness.sh"
            harness.write_text(script)
            output = bytearray()
            process = subprocess.Popen(
                ["bash", str(harness)],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                start_new_session=True,
            )
            selector = selectors.DefaultSelector()
            selector.register(process.stdout, selectors.EVENT_READ)

            def until(marker, seconds):
                deadline = time.monotonic() + seconds
                while marker not in output and time.monotonic() < deadline:
                    for key, _ in selector.select(max(0, deadline - time.monotonic())):
                        block = os.read(key.fd, 65536)
                        if not block:
                            return False
                        output.extend(block)
                return marker in output

            try:
                self.assertTrue(until(b"FIXTURE_RUNNING", 3), output.decode())
                # On the old script this is deliberately absent; the later assertions
                # then demonstrate the lost diagnostics rather than a fixture failure.
                until(b"NODE_BOOT_RUNTIME_MONITOR state=watching", 2)
                with (work / "node.log").open("a") as log:
                    # Slow-pass noise must not consume the slots for the later cause.
                    for index in range(2000):
                        log.write(
                            f"DURABILITY_PASS_SLOW caller=crates/gameplay/caller_{index}.rs:1:1 "
                            "held_ms=6000 deadline_exceeded=false\n"
                        )
                    log.write(
                        "DURABILITY_PASS_RETIRED caller=crates/gameplay/example.rs:7:2 reason=no_evidence\n"
                    )
                    log.write(
                        "oteryn-game-server event=listener_connection_poll_slow ms=5650 ready=false\n"
                    )
                    log.write(
                        "oteryn-game-server event=serve_end reason=control_lost path=liveness_missed "
                        "source=crates/gameplay/serve.rs:8:3 next_command_id=17 server_sequence=23 "
                        "password=do-not-print-this-secret\n"
                    )
                    for phase in inbound_phases:
                        log.write(
                            f"oteryn-game-server event=serve_end reason=disconnected phase={phase} "
                            "source=crates/gameplay/serve.rs:9:3 next_command_id=18 server_sequence=24\n"
                        )
                    log.write(
                        "oteryn-game-server event=serve_end reason=disconnected "
                        "phase=unapproved-phase-secret "
                        "source=crates/gameplay/serve.rs:10:3 next_command_id=19 server_sequence=25\n"
                    )
                    for stage in authority_stages:
                        log.write(
                            "oteryn-game-server ts=2 level=warn module=durability "
                            f"event=character_authority_check_failed stage={stage}\n"
                        )
                    log.write(
                        "oteryn-game-server ts=3 level=warn module=durability "
                        "event=character_authority_check_failed stage=unapproved-stage-secret\n"
                    )
                    log.write(
                        "oteryn-game-server ts=1 level=error module=test event=admission_refused "
                        'error="permission denied for table secret-table" '
                        "database_url=postgres://fixture:do-not-print-this-secret@db/fixture\n"
                    )
                # Deliver INT/TERM to the fixture group while its stage waits on tee.
                # GitHub entry-shell cancellation is a separate signal boundary.
                until(b"NODE_BOOT_RUNTIME_LIMIT", 3)
                os.killpg(process.pid, signum)
                remainder, _ = process.communicate(timeout=5)
                output.extend(remainder)
            finally:
                selector.close()
                if process.poll() is None:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
            text = output.decode()
            self.assertEqual(process.returncode, 128 + signum, text)
            self.assertEqual(text.count("cleanup=complete"), 1, text)
            self.assertIn(
                "event=serve_end reason=control_lost path=liveness_missed", text
            )
            for phase in inbound_phases:
                self.assertIn(
                    f"event=serve_end reason=disconnected phase={phase} ", text
                )
            self.assertIn(
                "event=serve_end reason=disconnected source=crates/gameplay/serve.rs:10:3 ",
                text,
            )
            self.assertNotIn("unapproved-phase-secret", text)
            for stage in authority_stages:
                self.assertIn(
                    "event=character_authority_check_failed "
                    f"failure_stage={stage} check_stage={stage} ",
                    text,
                )
            self.assertIn("event=character_authority_check_failed ts=3 ", text)
            self.assertNotIn("unapproved-stage-secret", text)
            self.assertIn("event=durability_pass_retired", text)
            self.assertIn(
                "event=listener_connection_poll_slow ready=false ms=5650", text
            )
            self.assertIn("signature=permission_denied", text)
            self.assertNotIn("do-not-print-this-secret", text)
            self.assertNotIn("secret-table", text)
            self.assertLess(
                text.index("event=serve_end"), text.index("cleanup=complete")
            )
            results = re.findall(r"^NODE_BOOT_RESULT=(.+)$", text, re.MULTILINE)
            self.assertEqual(results, ["NODE_BOOT_PASS", "NODE_BOOT_FAIL"], text)
            records = [
                line
                for line in text.splitlines()
                if line.startswith("NODE_BOOT_RUNTIME ")
            ]
            self.assertLessEqual(len(records), 128, text)
            self.assertIn("NODE_BOOT_RUNTIME_LIMIT", text)
            self.assertIn("world_bundle=1", text)
            self.assertFalse(work.exists(), text)

    def test_term_preserves_bounded_safe_evidence_before_cleanup(self):
        self.exercise(signal.SIGTERM)

    def test_int_preserves_bounded_safe_evidence_before_cleanup(self):
        self.exercise(signal.SIGINT)


class TargetMoveEvidenceTests(unittest.TestCase):
    def test_target_move_keeps_closed_causes_without_private_tails(self):
        monitor = function("start_runtime_diagnostics").split("<<'PY_RUNTIME_DIAGNOSTICS' &\n", 1)[1]
        prefix = monitor.split("\nprint(f'NODE_BOOT_RUNTIME_MONITOR", 1)[0]
        trace = "01a28151-9eef-73b5-bece-bd4b1f3aebfc"
        game = "oteryn-game-server "
        inputs = (
            f"{game}event=target_move_tick_end cause=step_effect trace={trace} detail=PRIVATE_TAIL",
            f"{game}event=target_move_tick_end cause=step_effect_spatial trace={trace} detail=PRIVATE_TAIL",
            f"{game}event=target_move_tick_end cause=step_effect_vitals trace={trace} detail=PRIVATE_TAIL",
            f"{game}event=target_move_tick_end cause=step_effect_inventory trace={trace} detail=PRIVATE_TAIL",
            f"{game}event=target_move_tick_end cause=step_effect_tutorial trace={trace} detail=PRIVATE_TAIL",
            f"{game}event=target_move_route_end cause=repath_refused trace={trace}",
            f"{game}event=target_move_tick_end cause=repath_refused trace=PRIVATE_TRACE",
            f"{game}event=target_move_route_end cause=PRIVATE_CAUSE trace=invalid",
            f"{game}event=serve_end phase=target_move trace={trace}",
            f"{game}event=serve_end phase=frame trace={trace}",
        )
        run = subprocess.run(
            [sys.executable, "-c", prefix + f"\nfor case in {inputs!r}: report(case)",
             "unused", "seam_stages", "1", "0"], capture_output=True, text=True, check=True,
        )
        self.assertNotIn("PRIVATE", run.stdout)
        self.assertEqual(
            [line.split(" world_bundle=1 ", 1)[1].split(" observed_ms=", 1)[0]
             for line in run.stdout.splitlines()],
            [
                f"event=target_move_tick_end cause=step_effect trace={trace}",
                f"event=target_move_tick_end cause=step_effect_spatial trace={trace}",
                f"event=target_move_tick_end cause=step_effect_vitals trace={trace}",
                f"event=target_move_tick_end cause=step_effect_inventory trace={trace}",
                f"event=target_move_tick_end cause=step_effect_tutorial trace={trace}",
                f"event=target_move_route_end cause=repath_refused trace={trace}",
                "event=target_move_tick_end",
                "event=target_move_route_end",
                f"event=serve_end phase=target_move trace={trace}",
                "event=serve_end phase=frame",
            ],
        )



class NativeProbeScopeTests(unittest.TestCase):
    def probe_guard(self, group="core", knob="1", spells="0", reuse="0", solo="0", store="0", store_enabled="1", matched=""):
        start = TEXT.index("# A fresh, deliberately partial native probe.")
        end = TEXT.index('if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0', start)
        setup = r"""
set -Eeuo pipefail
blocked() { printf '%s\n' "$1"; exit 2; }
NODE_BOOT_LIFECYCLE=native_reference
NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=$3; NODE_BOOT_D150_LEGACY=0
NODE_BOOT_KEEP_STACK=0; NODE_BOOT_REUSE_STACK=$4; NODE_BOOT_ISOLATE_ENTRY=0
NODE_BOOT_E2E_ONLY=$1; NODE_BOOT_M01_AUTOWALK_PROBE=$2; NODE_BOOT_SKIP_BASIC=1
NODE_BOOT_M01_SOLO_TARGET_MOVE_PROBE=$5; NODE_BOOT_STORE_PLATFORM_PROBE=$6; FULL_STACK_STORE=$7
NODE_BOOT_ADMISSION_MATCHED_PROBE=$8
"""
        return subprocess.run(["bash", "-c", setup + TEXT[start:end], "probe", group, knob, spells, reuse, solo, store, store_enabled, matched],
                              capture_output=True, text=True)

    def test_only_fresh_native_sole_core_probe_is_allowed(self):
        self.assertEqual(self.probe_guard().returncode, 0)
        for group, knob, spells, reuse in [
            ("", "1", "0", "0"), ("core,f6", "1", "0", "0"),
            ("rows", "1", "0", "0"), ("core", "1", "1", "0"),
            ("core", "1", "0", "1"), ("core", "invalid", "0", "0"),
        ]:
            with self.subTest(group=group, knob=knob, spells=spells, reuse=reuse):
                self.assertEqual(self.probe_guard(group, knob, spells, reuse).returncode, 2)
        self.assertEqual(self.probe_guard("f6", "0").returncode, 0)
        self.assertEqual(self.probe_guard(knob="0", solo="1").returncode, 0)
        self.assertEqual(self.probe_guard(knob="1", solo="1").returncode, 2)
        self.assertEqual(self.probe_guard("core,f6", "0", solo="1").returncode, 2)
        self.assertEqual(self.probe_guard(knob="0", reuse="1", solo="1").returncode, 2)
        self.assertEqual(self.probe_guard(knob="0", store="1").returncode, 0)
        for kwargs in (
            {"knob": "1"}, {"solo": "1"}, {"spells": "1"}, {"reuse": "1"},
            {"group": "core,f6"}, {"store_enabled": "0"},
        ):
            with self.subTest(store=kwargs):
                self.assertEqual(self.probe_guard(**({"knob": "0", "store": "1"} | kwargs)).returncode, 2)

    def test_matched_admission_scope_and_receipt(self):
        for mode in ("solo", "peer"):
            self.assertEqual(self.probe_guard(knob="0", matched=mode).returncode, 0)
            for overrides in (
                {"knob": "1"}, {"solo": "1"}, {"store": "1"},
                {"spells": "1"}, {"reuse": "1"}, {"group": "rows"},
            ):
                with self.subTest(mode=mode, overrides=overrides):
                    opts = {"knob": "0", "matched": mode} | overrides
                    self.assertEqual(self.probe_guard(**opts).returncode, 2)
        self.assertEqual(self.probe_guard(knob="0", matched="invalid").returncode, 2)
        start = TEXT.rindex('if [[ $failures == 0 ]]; then')
        setup = r"""
set -Eeuo pipefail
fail() { printf '%s\n' "$1"; exit 1; }
WORK=$1; failures=0; NODE_BOOT_D150_LEGACY=0
NODE_BOOT_ADMISSION_MATCHED_PROBE=$2
trap 'echo result=$result' EXIT
result=NODE_BOOT_FAIL
"""
        def receipt(mode):
            return (f"SEAM_EVIDENCE ADMISSION_MATCHED_PROBE status=PASS mode={mode} "
                    "journey=native_platform_postgres action=turn durable_logout=confirmed")

        with tempfile.TemporaryDirectory() as work:
            log = Path(work, "stage-seam_stages.log")
            for mode in ("solo", "peer"):
                other = "peer" if mode == "solo" else "solo"
                for lines, rc in (
                    ([receipt(mode)], 3), ([], 1), ([receipt(other)], 1),
                    ([receipt(mode), receipt(mode)], 1), ([receipt(mode), receipt(other)], 1),
                    ([receipt(mode) + " extra=forbidden"], 1),
                ):
                    with self.subTest(mode=mode, lines=lines):
                        log.write_text("\n".join(lines) + "\n")
                        run = subprocess.run(["bash", "-c", setup + TEXT[start:], "probe", work, mode],
                                             capture_output=True, text=True)
                        self.assertEqual(run.returncode, rc, run.stdout + run.stderr)
                        self.assertIn("result=NODE_BOOT_PARTIAL" if rc == 3 else "result=NODE_BOOT_FAIL", run.stdout)

    def test_probe_never_sets_full_pass_and_requires_native_receipt(self):
        start = TEXT.rindex('if [[ $failures == 0 ]]; then')
        setup = r"""
set -Eeuo pipefail
fail() { printf '%s\n' "$1"; exit 1; }
WORK=$1; failures=0; NODE_BOOT_D150_LEGACY=0; NODE_BOOT_M01_AUTOWALK_PROBE=$2
NODE_BOOT_M01_SOLO_TARGET_MOVE_PROBE=$3; NODE_BOOT_STORE_PLATFORM_PROBE=$4
trap 'echo result=$result' EXIT
result=NODE_BOOT_FAIL
"""
        with tempfile.TemporaryDirectory() as work:
            log = Path(work, "stage-seam_stages.log")
            coupled = "SEAM_EVIDENCE M01_AUTOWALK_PROBE status=PASS journey=native_postgres durable_logout=confirmed"
            solo = "SEAM_EVIDENCE M01_SOLO_TARGET_MOVE_PROBE status=PASS journey=native_postgres live_peer=absent durable_logout=confirmed"
            store = ("SEAM_EVIDENCE STORE_PLATFORM_PROBE status=PASS journey=native_platform_postgres "
                     "order_debit_delivery=confirmed durable_logout=confirmed")
            for line, coupled_knob, solo_knob, store_knob, rc, result in [
                ("NODE_BOOT_PASS", "1", "0", "0", 1, "NODE_BOOT_FAIL"),
                (coupled, "1", "0", "0", 3, "NODE_BOOT_PARTIAL"),
                (coupled + "\n" + coupled, "1", "0", "0", 1, "NODE_BOOT_FAIL"),
                (solo, "0", "1", "0", 3, "NODE_BOOT_PARTIAL"),
                (solo + "\n" + solo, "0", "1", "0", 1, "NODE_BOOT_FAIL"),
                (solo + "\n" + coupled, "0", "1", "0", 1, "NODE_BOOT_FAIL"),
                (coupled, "0", "1", "0", 1, "NODE_BOOT_FAIL"),
                (solo, "1", "0", "0", 1, "NODE_BOOT_FAIL"),
                (solo, "1", "1", "0", 1, "NODE_BOOT_FAIL"),
                (store, "0", "0", "1", 3, "NODE_BOOT_PARTIAL"),
                ("", "0", "0", "1", 1, "NODE_BOOT_FAIL"),
                (coupled, "0", "0", "1", 1, "NODE_BOOT_FAIL"),
                (store + "\n" + store, "0", "0", "1", 1, "NODE_BOOT_FAIL"),
                (store + "\n" + solo, "0", "0", "1", 1, "NODE_BOOT_FAIL"),
                (store, "1", "0", "1", 1, "NODE_BOOT_FAIL"),
                (store, "0", "1", "1", 1, "NODE_BOOT_FAIL"),
                ("", "0", "0", "0", 0, "NODE_BOOT_PASS"),
            ]:
                with self.subTest(line=line, coupled_knob=coupled_knob, solo_knob=solo_knob, store_knob=store_knob):
                    log.write_text(line + "\n")
                    run = subprocess.run(["bash", "-c", setup + TEXT[start:], "probe", work,
                                          coupled_knob, solo_knob, store_knob], capture_output=True, text=True)
                    self.assertEqual(run.returncode, rc, run.stdout + run.stderr)
                    self.assertIn(f"result={result}", run.stdout)


class JoinDiagnosticsTests(unittest.TestCase):
    def test_only_closed_canonical_fields_are_emitted(self):
        trace = "01a27f9b-67bb-78e6-b0b9-2fc47a3ca566"
        warn = "oteryn-game-server ts=1797437225831 level=warn module=gameplay_transport"
        info = warn.replace("level=warn", "level=info")
        accepted = (
            f"{warn} event=join_sessions_refused trace={trace} stage=prepare_chat holder_deadline_elapsed=true",
            f"{warn} event=join_chat_refused trace={trace} stage=speaker_unavailable cause=root_not_ready holder_deadline_elapsed=true",
            f"{info} event=join_phase_timing trace={trace} phase=initial_vitals elapsed_ms=98",
            *(f"{info} event=join_phase_timing trace={trace} phase={phase} elapsed_ms=120"
              for phase in ("join_native_scope", "join_staff_refresh", "join_admitted_premium",
                            "join_premium_snapshot", "join_premium_market_gate", "join_premium_spell_apply")),
            *(f"{info} event=join_phase_timing trace={trace} phase=first_entry_{leaf} elapsed_ms=125"
              for leaf in ("session_guard", "conditions", "character_facts", "native_durability",
                           "position_revalidation", "publish", "positioned_progression")),
            *(f"{info} event=join_phase_timing trace={trace} phase=post_entry_{leaf} elapsed_ms=410"
              for leaf in ("hazard", "arrival", "training", "prey", "quest", "charm",
                           "spell_facts", "automatic_spells")),
            f"{info} event=join_phase_timing trace={trace} phase=familiar_owner_locks elapsed_ms=824",
            f"{info} event=join_phase_timing trace={trace} phase=familiar_login_restore elapsed_ms=975",
            f"{warn} event=familiar_finish_deadline trace={trace} stage=before_finish retained_receipt=false",
        )
        with tempfile.TemporaryDirectory() as work:
            log = Path(work, "node.log")
            log.write_text("\n".join(
                [line + " detail=not-for-public-log" for line in accepted]
                + [
                    f"{warn} event=join_sessions_refused trace={trace} stage=unexpected holder_deadline_elapsed=true",
                    f"{warn} event=join_sessions_refused trace=not-a-trace stage=quest_log holder_deadline_elapsed=true",
                    f"{info} event=join_phase_timing trace={trace} phase=initial_tracker elapsed_ms=12extra",
                    f"{info} event=join_phase_timing trace={trace} phase=join_premium_unapproved elapsed_ms=120",
                    f"{info} event=join_phase_timing trace={trace} phase=familiar_login_restore_unapproved elapsed_ms=975",
                    f"{info} event=join_phase_timing trace={trace} phase=first_entry_unknown elapsed_ms=125",
                    f"{info} event=join_phase_timing trace={trace} phase=first_entry_publish_private elapsed_ms=125",
                    f"{info} event=join_phase_timing trace={trace} phase=first_entry_publish elapsed_ms=12extra",
                    f"{info} event=join_phase_timing trace={trace} phase=post_entry_unknown elapsed_ms=410",
                    f"{info} event=join_phase_timing trace={trace} phase=post_entry_prey elapsed_ms=12extra",
                    f"{warn} event=join_sessions_refused trace={trace} stage=quest_log holder_deadline_elapsed=true-extra",
                ]
            ) + "\n")
            run = subprocess.run(
                ["bash", "-c", "set -Eeuo pipefail\n" + function("report_join_diagnostics")
                 + '\nreport_join_diagnostics "$1"\nreport_join_diagnostics "$1.missing"', "x", str(log)],
                capture_output=True, text=True, check=True,
            )
        emitted = tuple(line.rstrip() for line in run.stdout.splitlines()[1:])
        self.assertEqual(emitted, accepted)

    def test_row_and_process_failures_emit_the_same_join_leaf(self):
        definitions = "\n".join(
            function(name) for name in (
                "node_boot_row_selection", "w19a_rows", "report_join_diagnostics", "stage",
            )
        )
        inline = "\n".join(
            re.search(rf"(?m)^{name}\(\).*$", TEXT).group(0)
            for name in ("stage_rows", "known_rows")
        ) + "\n" + function("classified_stage_failures")
        leaf = (
            "oteryn-game-server ts=1797437225831 level=warn module=gameplay_transport"
            " event=join_sessions_refused trace=01a27f9b-67bb-78e6-b0b9-2fc47a3ca566"
            " stage=prepare_chat holder_deadline_elapsed=true"
        )
        script = r"""
set -Eeuo pipefail
WORK=$1; VARS="$WORK/vars"; GAME_SOURCE=$WORK; node_log="$WORK/node.log"
failed_node_log="$WORK/failed-node.log"; PG_CONTAINER=unused
NODE_BOOT_WORLD=0; NODE_BOOT_SPELLS=0
declare -A STATUS=(); ORDER=()
evidence() { :; }
start_runtime_diagnostics() { :; }
stop_runtime_diagnostics() { :; }
pg_observability_dump() { :; }
report_character_authority_failures() { :; }
durability_report_lines() { cat >/dev/null; }
psql_admin() { echo mock; }
sleep() { :; }
docker() { :; }
compose() { :; }
emit() {
  printf '%s\n' 'SEAM_EVIDENCE e2e_all scenario=C19a.client status=FAIL'
  return "$1"
}
"""
        with tempfile.TemporaryDirectory() as work:
            Path(work, "node.log").write_text(leaf + "\n")
            Path(work, "vars").touch()
            for rc, verdict in ((0, "FAIL(rows)"), (7, "FAIL(exit 7)")):
                with self.subTest(rc=rc):
                    run = subprocess.run(
                        ["bash", "-c", "\n".join((
                            script, inline, definitions, 'stage seam_stages -- emit "$2"',
                            'printf "stage-verdict=%s\n" "${STATUS[seam_stages]}"',
                        )), "x", work, str(rc)],
                        capture_output=True, text=True, check=True,
                    )
                    self.assertIn("--- classified join failures and phase timing", run.stdout)
                    self.assertIn(leaf, run.stdout)
                    self.assertIn(f"stage-verdict={verdict}", run.stdout)


class KnownFailRowsTests(unittest.TestCase):
    """Only an exact known failure signature may be accepted."""

    def rows(self, log, known):
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "stage.log").write_text(log)
            if known is not None:
                Path(tmp, "known.txt").write_text(known)
            script = "\n".join((
                function("classified_stage_failures"),
                'classified_stage_failures "$1/stage.log" "$1/known.txt" new | paste -sd, -',
                'classified_stage_failures "$1/stage.log" "$1/known.txt" known | paste -sd, -',
            ))
            out = subprocess.run(
                ["bash", "-c", "set -Eeuo pipefail\n" + script, "x", tmp],
                capture_output=True, text=True, check=True,
            ).stdout.split("\n")
        return out[0], out[1]

    def test_only_exact_known_failure_is_listed(self):
        known = "# comment\n\nC01.full assertion at C01.full/admission; old note\n"
        log = (
            "SEAM_EVIDENCE e2e_all scenario=C01.full status=FAIL seconds=1"
            " cause=assertion root=C01.full/admission\n"
            "SEAM_EVIDENCE e2e_all scenario=Q01a.full status=FAIL seconds=1"
            " cause=assertion root=C01.full/admission\n"
            "SEAM_EVIDENCE e2e_all scenario=C03.full status=PASS seconds=1\n"
        )
        self.assertEqual(self.rows(log, known), ("Q01a.full", "C01.full"))

    def test_changed_or_missing_signature_is_new(self):
        seeded = SOURCE.with_name("known_fail_rows.txt").read_text()
        line = "SEAM_EVIDENCE e2e_all scenario=S13a.full status=FAIL seconds=1"
        for suffix in (
            " cause=transport root=S13a/two-admissions",
            " cause=transport root=S13a/solo-refusal",
            " cause=assertion root=S13a/two-admissions",
            " cause=assertion",
            " root=S13a/solo-refusal",
            "",
            " cause=assertion root=S13a/solo-refusal root=S13a/other",
        ):
            with self.subTest(suffix=suffix):
                self.assertEqual(self.rows(line + suffix + "\n", seeded), ("S13a.full", ""))
        known = line + " cause=assertion root=S13a/solo-refusal\n"
        self.assertEqual(self.rows(known, seeded), ("", "S13a.full"))
        self.assertEqual(self.rows(known + line + "\n", seeded), ("S13a.full", ""))

    def test_missing_list_hides_nothing(self):
        log = "SEAM_EVIDENCE e2e_all scenario=C01.full status=FAIL seconds=1\n"
        self.assertEqual(self.rows(log, None), ("C01.full", ""))

    def test_w19a_actor_failure_fails_the_seam_stage(self):
        log = (
            "e2e_all scenario=W19a.full status=FAIL evidence=Messenger_absent\n"
            "e2e_all scenario=W19a.client status=FAIL evidence=Messenger_absent\n"
        )
        known = SOURCE.with_name("known_fail_rows.txt").read_text()
        self.assertEqual(self.rows(log, known), ("W19a.client,W19a.full", ""))

    def test_w19a_shards_require_the_expected_live_verdict(self):
        helpers = "\n".join(
            re.search(rf"(?m)^{name}\(\).*$", TEXT).group(0)
            for name in ("stage_rows", "known_rows")
        ) + "\n" + function("classified_stage_failures")
        script = "\n".join(
            (
                "set -Eeuo pipefail",
                "WORK=$1; VARS=/dev/null; GAME_SOURCE=$2",
                "OTERYN_E2E_ROW_BATCH=$3; NODE_BOOT_E2E_ONLY=rows",
                "NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0",
                "declare -A STATUS=(); ORDER=()",
                "evidence() { :; }; start_runtime_diagnostics() { :; }",
                "stop_runtime_diagnostics() { :; }; pg_observability_dump() { :; }",
                # The client replay gate has its own tests; this one covers the W19a check.
                'python3() { [[ "${1:-}" == */client_replay.py || "${2:-}" == */client_replay.py ]] '
                '|| command python3 "$@"; }',
                helpers,
                function("node_boot_row_selection"),
                function("w19a_rows"),
                function("report_join_diagnostics"),
                function("stage"),
                "stage seam_stages -- printf '%s\\n' \"$4\"",
                'echo "verdict=${STATUS[seam_stages]}"',
            )
        )
        full = "e2e_all scenario=W19a.full status=PASS"
        client = "e2e_all scenario=W19a.client status=CAPTURED"
        cases = (
            ("12:1", full, "PASS"),
            ("12:1", client, "FAIL(rows)"),
            ("216:1", client, "PASS"),
            ("216:1", full, "FAIL(rows)"),
            ("+12:1", "", "FAIL(rows)"),
            ("+12:+1", full, "PASS"),
            ("0:18446744073709551615", "", "FAIL(rows)"),
            ("0:18446744073709551615", full, "FAIL(rows)"),
            ("0:18446744073709551615", full + "\n" + client, "PASS"),
            ("18446744073709551628:1", "", "PASS"),
            ("0:18446744073709551616", "", "PASS"),
            ("all", full + "\n" + client, "PASS"),
            ("all", full, "FAIL(rows)"),
            ("13:1", "", "PASS"),
        )
        with tempfile.TemporaryDirectory() as work:
            for batch, log, verdict in cases:
                with self.subTest(batch=batch, log=log):
                    result = subprocess.run(
                        [
                            "bash",
                            "-c",
                            script,
                            "w19a",
                            work,
                            Path(__file__).resolve().parents[3],
                            batch,
                            log,
                        ],
                        capture_output=True,
                        text=True,
                        check=True,
                    )
                    self.assertEqual(
                        result.stdout.splitlines()[-1], f"verdict={verdict}"
                    )

    def test_seed_list_has_one_reason_per_row(self):
        listed = SOURCE.with_name("known_fail_rows.txt").read_text().splitlines()
        rows = [
            line.split(None, 1)
            for line in listed
            if line.strip() and not line.startswith("#")
        ]
        self.assertTrue(all(len(row) == 2 and row[0].endswith(".full") for row in rows))
        self.assertEqual(len({row[0] for row in rows}), len(rows))


class ChristmasFixtureTests(unittest.TestCase):
    def test_world_seam_passes_normalized_row_batch_to_journeys(self):
        script = r"""
set -Eeuo pipefail
GAME_SOURCE=$PWD; NODE_BOOT_LIBTEST=$1
node_log=$PWD/node.log
export OTERYN_E2E_ROW_BATCH=$2
NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0; NODE_BOOT_LIFECYCLE=native_reference
NODE_BOOT_ISOLATE_ENTRY=0
BASE=/x; MAP_REVISION=m; WP5_PKI=/x; ADMIN_URL=u; WORLD_ID=w; CHANNEL_ID=c; WP5_PORT=1
ACCOUNT_ID=a; SECOND_ACCOUNT_ID=b; FRESH_KEY_ID=f; FRESH_SEED_HEX=s
RECOVERY_KEY_ID=r; RECOVERY_SEED_HEX=t
PACKET_ACCOUNT_ID=p; SECOND_PACKET_ACCOUNT_ID=q; LIGHT_ACCOUNT_ID=l
W10_ACCOUNT_ID=w10; C16C_ACCOUNT_ID=c16c; G17_ACCOUNT=g17; G01_ACCOUNT=g01; G23_ACCOUNT=g23
EXTRA_WORLD_ACCOUNTS=(e); NODE_GAMEPLAY_ENV=(); NODE_CLOCK_FEATURES=(); NODE_SPAWN_FEATURES=()
declare -A STATUS=()
# run.sh sets w11_rows before seam_stages; this fixture selects no W11 row.
w11_rows=""
sleep() { :; }
"""
        script += function("node_boot_row_selection") + "\n" + function("seam_stages")
        script += "\nseam_stages\n"
        with tempfile.TemporaryDirectory() as work:
            package = Path(work, "apps", "game-server")
            package.mkdir(parents=True)
            executable = Path(work, "test-binary")
            executable.write_text(
                '#!/bin/bash\ncase "$1" in\n'
                '  *qualification_spawn_transaction*) echo "test result: ok. 1 passed; 0 failed; 0 ignored;" ;;\n'
                '  *) echo "batch=${OTERYN_E2E_ROW_BATCH-unset} g23=${NODE_BOOT_G23_ACCOUNT-unset}" ;;\nesac\n'
            )
            executable.chmod(0o700)
            for batch, expected in (
                ("+12:+1", "12:1"),
                ("0:18446744073709551615", "0:18446744073709551615"),
            ):
                with self.subTest(batch=batch):
                    result = subprocess.run(
                        ["bash", "-c", script, "w19a", executable, batch],
                        cwd=work,
                        capture_output=True,
                        text=True,
                        check=False,
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertIn(
                        "test result: ok. 1 passed; 0 failed; 0 ignored;",
                        result.stdout.splitlines(),
                    )
                    self.assertEqual(
                        result.stdout.splitlines()[-1], f"batch={expected} g23=g23"
                    )

    def test_assignment_waits_for_rendered_christmas_epoch(self):
        script = r"""
set -Eeuo pipefail
GAME_SOURCE=$1; node_log=$2
NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0; NODE_BOOT_UNPRIVILEGED=0
NODE_BOOT_E2E_ONLY=rows; OTERYN_E2E_ROW_BATCH=12:1
BASE=$GAME_SOURCE; SERVICE_UID=123; WORLD_ID=world; CHANNEL_ID=channel
WORLD_DIGEST=digest; MAP_REVISION=revision; NODE_ACTIVATION_WAIT_SECONDS=1
# Log and database responses are prewritten; keep the Bash test clock fixed.
unset SECONDS
SECONDS=0
node_field() { echo value; }
remember() { printf '%s=%s\n' "$1" "$2"; }
ops() { case "$*" in *ungranted.json*|*content-stale.json*) return 6 ;; esac; }
node_deployment_grants() { :; }
assignment_report_args() { :; }
psql_admin() {
    case "$(cat)" in
        "PREPARE node_boot_christmas"*) echo 1 ;;
        "PREPARE node_boot_world_epoch"*) printf 'f\nf\n' ;;
        "SELECT EXISTS ("*) echo t ;;
        "SELECT count(*)"*) echo 1 ;;
        *) return 1 ;;
    esac
}
sudo() { echo '123 600'; }
evidence() { :; }
fail() { echo "$1" >&2; return 1; }
seq() { echo 1; }
sleep() { :; }
"""
        # Captured from oteryn_error_codes::Line::render with and without a boot trace.
        calendar = (
            "oteryn-game-server ts=0 level=info module=node event=seasonal_calendar "
        )
        christmas = r'detail="reset_epoch=1 active=[\"christmas\"]"'
        script += "\n".join(
            function(name)
            for name in (
                "node_boot_row_selection",
                "w19a_rows",
                "await_log",
                "assert_ready_activation",
                "node_complete_assignment",
            )
        )
        script += '\nnode_complete_assignment "$SECONDS"\n'
        with tempfile.TemporaryDirectory() as work:
            log = Path(work, "node.log")
            for detail, ready in (
                (christmas, True),
                ("trace=1234 " + christmas, True),
                (r'detail="reset_epoch=0 active=[]"', False),
                (r'detail="reset_epoch=1 active=[\"not_christmas\"]"', False),
            ):
                with self.subTest(detail=detail):
                    log.write_text(
                        "event=content_activated detail=activation_sequence=1 \n"
                        "event=readiness detail=ready=true\n" + calendar + detail + "\n"
                    )
                    result = subprocess.run(
                        [
                            "bash",
                            "-c",
                            script,
                            "w19a",
                            Path(__file__).resolve().parents[3],
                            log,
                        ],
                        capture_output=True,
                        text=True,
                        check=False,
                    )
                    self.assertEqual(
                        result.returncode, 0 if ready else 1, result.stderr
                    )
                    if ready:
                        self.assertIn(
                            "node_seasonal_fixture=christmas_epoch_1", result.stdout
                        )
                    else:
                        self.assertIn("missing node event", result.stderr)
                        self.assertNotIn("node_seasonal_fixture=", result.stdout)

    def test_reused_world_checks_christmas_before_running_seam(self):
        dispatch = re.search(
            r"(?ms)^seam_stage_name=seam_stages\n.*?(?=^else\n)", TEXT
        ).group(0)
        script = "\n".join(
            (
                "set -Eeuo pipefail",
                "NODE_BOOT_WORLD=1; NODE_BOOT_SPELLS=0; NODE_BOOT_REUSE_STACK=1",
                "NODE_BOOT_E2E_ONLY=rows; OTERYN_E2E_ROW_BATCH=$1",
                '[[ -z "$2" ]] || kept_seasonal_fixture=$2',
                "trap 'echo \"${result:-}\"' EXIT",
                'stage() { echo "ran $1"; }',
                function("node_boot_row_selection"),
                function("w19a_rows"),
                dispatch,
                "fi",
            )
        )
        for batch, fixture, allowed in (
            ("0:1", "", True),
            ("13:1", "", True),
            ("12:1", "", False),
            ("216:1", "", False),
            ("+12:1", "", False),
            ("0:18446744073709551615", "", False),
            ("12:1", "christmas_epoch_1", True),
            ("216:1", "christmas_epoch_1", True),
        ):
            with self.subTest(batch=batch, fixture=fixture):
                result = subprocess.run(
                    ["bash", "-c", script, "w19a", batch, fixture],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(
                    result.returncode,
                    0 if allowed else 2,
                    result.stdout + result.stderr,
                )
                if allowed:
                    self.assertIn("ran seam_stages", result.stdout)
                else:
                    self.assertEqual(
                        result.stdout.strip(),
                        "BLOCKED reason=kept_stack_requires_christmas_epoch_1",
                    )


if __name__ == "__main__":
    unittest.main()
