#!/usr/bin/env python3
"""Exercise the required Merge Queue contract and its credibility controls."""
from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
GATE = ROOT / ".github/workflows/merge-group-gate.yml"
LIFECYCLE = ROOT / "tools/agents/tests/test_governance_lifecycle_discovery.py"
APPROVED = "9a2b9c55bb596417d92f7467eba57078ef6a0cd0"
LIFECYCLE_COMMAND = "python tools/agents/tests/test_governance_lifecycle_discovery.py"
REGISTERED_POSTGRES_TARGETS = (
    ("durability_postgres", "apps/game-server/tests/durability_postgres.rs"),
    ("character_authority_postgres", "apps/game-server/tests/character_authority_postgres.rs"),
    ("runtime_scope_assignment_postgres", "apps/game-server/tests/runtime_scope_assignment_postgres.rs"),
    ("native_admission_source_postgres", "apps/game-server/tests/native_admission_source_postgres.rs"),
)
NATIVE_POLICY = (
    "$ErrorActionPreference = 'Stop'",
    "$PSNativeCommandUseErrorActionPreference = $true",
)
WINDOWS_REQUIRED_FRAGMENTS = (
    "cargo +1.100.1 build --locked --release -p oteryn-client --target x86_64-pc-windows-msvc",
    "cargo +1.100.1 clippy --locked -p oteryn-client --all-targets --target x86_64-pc-windows-msvc -- -D warnings",
    '$client = ".\\target\\x86_64-pc-windows-msvc\\release\\oteryn-client.exe"',
    "Test-Path -LiteralPath $client -PathType Leaf",
    "& $client --smoke",
    "cargo +1.100.1 run --locked -p oteryn-synthetic-client-harness --target x86_64-pc-windows-msvc",
    "cargo +1.100.1 test --locked -p oteryn-input-platform --target x86_64-pc-windows-msvc",
)


def _powershell_native_canaries() -> None:
    """Prove Stop + native-error policy prevents later command masking."""
    pwsh = shutil.which("pwsh")
    assert pwsh is not None, "pwsh is required for WP1 native failure-propagation qualification"
    executable = sys.executable.replace("'", "''")

    def run_case(failure_position: int | None) -> tuple[int, list[bool]]:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            lines = [*NATIVE_POLICY]
            for index in range(4):
                marker = str(root / f"command-{index}.hit").replace("'", "''")
                lines.append(f"Set-Content -LiteralPath '{marker}' -Value hit")
                code = 7 if failure_position == index else 0
                lines.append(f"& '{executable}' -c 'import sys; sys.exit({code})'")
            result = subprocess.run(
                [pwsh, "-NoProfile", "-NonInteractive", "-Command", "; ".join(lines)],
                cwd=ROOT,
                text=True,
                capture_output=True,
                timeout=30,
                check=False,
            )
            markers = [(root / f"command-{index}.hit").exists() for index in range(4)]
            return result.returncode, markers

    result, markers = run_case(None)
    assert result == 0 and markers == [True] * 4, (result, markers)
    for position in range(4):
        result, markers = run_case(position)
        assert result != 0, (position, result)
        assert markers[: position + 1] == [True] * (position + 1), (position, markers)
        assert markers[position + 1 :] == [False] * (3 - position), (position, markers)


def _queue_lane_routing_canaries(candidate: str) -> None:
    """Execute the workflow's consumer-routing block, including fallback cases."""
    start = candidate.index("          if result['surface'] == 'full'")
    end = candidate.index("          with open(os.environ['GITHUB_OUTPUT']", start)
    source = textwrap.dedent(candidate[start:end])
    server = dict(
        rust=True, windows=False, surface="server",
        reason="server-only-exact-consumer-closure",
    )
    client = dict(rust=True, windows=True, surface="client", reason="windows-consumer-affected")
    cases = (
        (dict(client, postgres=False), ("true", "true", "full")),
        (client, ("true", "true", "full")),  # older protected classifier lacks the PG decision
        (dict(client, postgres="false"), ("true", "true", "full")),
        (dict(client, postgres=False, reason="unresolved-input"), ("true", "true", "full")),
        (server, ("true", "false", "server")),
        (dict(server, surface="durability"), ("true", "false", "durability")),
        (dict(rust=False, windows=False, surface="auxiliary"), ("false", "false", "auxiliary")),
        (dict(rust=False, windows=False, surface="atlas-fullworld"), ("false", "false", "atlas-fullworld")),
        (dict(server, windows=True), ("true", "true", "full")),
        (dict(server, rust=False, windows=True), ("true", "true", "full")),
        (dict(server, reason="unmodelled-input"), ("true", "true", "full")),
        (dict(server, reason="server-only-exact-consumer-closure-plus-atlas-fullworld"), ("true", "true", "full")),
        (dict(server, surface="shared"), ("true", "true", "full")),
        (dict(server, surface="server\nwindows=false"), ("true", "true", "full")),
        (dict(server, rust="true"), ("true", "true", "full")),
        (dict(server, windows="false"), ("true", "true", "full")),
        (dict(server, rust=1), ("true", "true", "full")),
        (dict(server, windows=0), ("true", "true", "full")),
        ({}, ("true", "true", "full")),
        (None, ("true", "true", "full")),
    )
    records = [{"filename": "docs/contracts/server-input.md"}]
    head = "a" * 40
    with tempfile.TemporaryDirectory() as directory:
        metadata_path = Path(directory) / "queue-metadata.json"
        metadata_path.write_text('{"packages": []}', encoding="utf-8")
        for routed, expected in cases:
            classify_calls = []

            def classify(*args, **kwargs):
                classify_calls.append((args, kwargs))
                assert args == (records, 1, {"packages": []})
                assert kwargs == dict(candidate_modes_verified=True, candidate_sha=head)
                return routed

            namespace = dict(
                os=os, json=json, re=re, records=records, head=head,
                module=SimpleNamespace(classify=classify, candidate_modes_safe=lambda sha: sha == head),
                result=dict(rust="true", windows="true", surface="full"),
            )
            with patch.dict(os.environ, RUNNER_TEMP=directory):
                exec(compile(source, "<queue consumer routing>", "exec"), namespace)
            actual = namespace["result"]
            assert tuple(actual[key] for key in ("rust", "windows", "surface")) == expected, (routed, actual)
            if routed == dict(client, postgres=False):
                assert actual.get("postgres") == "false"
            else:
                assert actual.get("postgres", actual["rust"]) == actual["rust"]
            assert len(classify_calls) == 1

        # Unreadable/malformed metadata never deselects Windows.
        for metadata in (None, "not json"):
            if metadata is None:
                metadata_path.unlink()
            else:
                metadata_path.write_text(metadata, encoding="utf-8")
            namespace["result"] = dict(rust="true", windows="true", surface="full")
            with patch.dict(os.environ, RUNNER_TEMP=directory):
                exec(compile(source, "<queue consumer routing>", "exec"), namespace)
            assert namespace["result"] == dict(rust="true", windows="true", surface="full")


def _postgres_cache_consumer_regressions() -> None:
    # The PostgreSQL harness executes only in MQ; main is a cache producer.
    for filename, job in (("merge-group-gate.yml", "durability_postgres_build"),):
        text = (ROOT / ".github/workflows" / filename).read_text(encoding="utf-8")
        block = text.split("  " + job + ":\n", 1)[1]
        block = re.split(r"^  [A-Za-z_][A-Za-z_0-9-]*:\n", block, maxsplit=1, flags=re.M)[0]
        assert "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9" in block
        assert "actions/cache/save@" not in block
        assert "key: rust-linux-v2-1.100.1-${{ hashFiles('Cargo.lock') }}-${{ github.sha }}" in block
        assert "            rust-linux-v2-1.100.1-${{ hashFiles('Cargo.lock') }}-\n" in block
        assert block.index("Restore trimmed Cargo cache") < block.index("Verify locked metadata")
        assert block.index("Verify locked metadata") < block.index("Archive registered PostgreSQL E2E targets")
    # The PostgreSQL partitions only download and run the archives: no toolchain, cache or compile.
    text = (ROOT / ".github/workflows/merge-group-gate.yml").read_text(encoding="utf-8")
    block = text.split("  durability_postgres:\n", 1)[1]
    block = re.split(r"^  [A-Za-z_][A-Za-z_0-9-]*:\n", block, maxsplit=1, flags=re.M)[0]
    assert "    needs: [candidate, durability_postgres_build]\n" in block
    for forbidden in ("rustup ", "cargo +", "cargo build", "cargo test", "actions/cache/"):
        assert forbidden not in block, forbidden
    assert block.count('--workspace-remap "$GITHUB_WORKSPACE" --tool-config-file') == 2
    assert block.count('--no-fail-fast "${filters[@]}"') == 2


def _atlas_queue_canaries(original: str, core) -> None:
    """Execute protected routing and prove Atlas cannot be skipped after selection."""
    candidate = core.indented_yaml_mapping_block(original, "candidate", 2)
    start = candidate.index("          atlas_fullworld = 'true'")
    end = candidate.index("          # Use protected-base exact-consumer routing", start)
    source = textwrap.dedent(candidate[start:end])
    spec = importlib.util.spec_from_file_location(
        "atlas_lanes", ROOT / "tools/repository/classify_pr_test_lanes.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    atlas = "tools/game-atlas-fullworld-source/producer.py"
    cases = (
        ([{"filename": atlas, "status": "modified"}], "true"),
        ([{"filename": atlas, "status": "removed"}], "true"),
        ([{"filename": "docs/a.md", "previous_filename": atlas, "status": "renamed"}], "true"),
        ([{"filename": "docs/a.md"}], "false"),
        ([{"filename": "docs/a.md"}, {"filename": atlas}], "true"),
        ([{"filename": "../a"}], "true"),
        ([], "true"),
        (None, "true"),
    )
    for records, expected in cases:
        namespace = {"module": module, "records": records}
        exec(compile(source, "<queue Atlas routing>", "exec"), namespace)
        assert namespace["atlas_fullworld"] == expected, (records, namespace)
    for returned in (None, "false", 0, True):
        namespace = dict(records=[{"filename": "docs/a.md"}], module=SimpleNamespace(
            atlas_fullworld_required=lambda *args: returned,
        ))
        exec(compile(source, "<queue Atlas routing>", "exec"), namespace)
        assert namespace["atlas_fullworld"] == "true", returned
    namespace = dict(records=[{"filename": "docs/a.md"}], module=SimpleNamespace())
    exec(compile(source, "<queue Atlas routing>", "exec"), namespace)
    assert namespace["atlas_fullworld"] == "true"

    job = core.indented_yaml_mapping_block(original, "atlas_fullworld", 2)
    assert "    if: needs.candidate.outputs.atlas_fullworld != 'false'\n" in job
    assert "ref: ${{ github.event.merge_group.head_sha || github.sha }}" in job
    gate = core.indented_yaml_mapping_block(original, "game_gate", 2)
    assert "codeql, atlas_fullworld, world_bundle, rust_linux" in gate
    assert "ATLAS_FULLWORLD: ${{ needs.atlas_fullworld.result }}" in gate
    script = textwrap.dedent(gate.split("        run: |\n", 1)[1])
    base = dict(os.environ, **dict.fromkeys((
        "CANDIDATE", "DEPENDENCY_REVIEW", "CODEQL", "RUST_LINUX", "RUST_DISPATCH",
        "DURABILITY_POSTGRES", "RUST_WINDOWS", "RUST_LINUX_CLIENT", "RUST_SUPPLY_CHAIN",
        "NODE_BOOT", "SERVER_SEAM", "WORLD_BUNDLE",
    ), "success"))
    for required in ("true", "", "invalid", "False", "0", "false"):
        for result in ("success", "skipped", "failure", "cancelled", ""):
            env = dict(base, ATLAS_FULLWORLD_REQUIRED=required, ATLAS_FULLWORLD=result)
            actual = subprocess.run(["bash", "-c", script], env=env, capture_output=True).returncode == 0
            expected = result == "success" or (required == "false" and result == "skipped")
            assert actual == expected, (required, result, actual)
    base.pop("ATLAS_FULLWORLD_REQUIRED", None)
    base.pop("ATLAS_FULLWORLD", None)
    assert subprocess.run(["bash", "-c", script], env=base, capture_output=True).returncode != 0
    atlas_only = dict(base, RUST_REQUIRED="false", WINDOWS_REQUIRED="false",
        SERVER_QUALIFICATION_REQUIRED="false", ATLAS_FULLWORLD_REQUIRED="true",
        RUST_LINUX="skipped", RUST_DISPATCH="skipped", DURABILITY_POSTGRES="skipped", RUST_WINDOWS="skipped", RUST_LINUX_CLIENT="skipped",
        RUST_SUPPLY_CHAIN="skipped", NODE_BOOT="skipped", SERVER_SEAM="skipped",
        WORLD_BUNDLE_REQUIRED="false", WORLD_BUNDLE="skipped")
    for result in ("success", "skipped"):
        env = dict(atlas_only, ATLAS_FULLWORLD=result)
        actual = subprocess.run(["bash", "-c", script], env=env, capture_output=True).returncode == 0
        assert actual == (result == "success"), ("atlas-only", result)
    print("Atlas MQ PASS: protected routing, exact synthetic checkout and 32 fail-closed fan-in cases")


def _world_bundle_queue_canaries(original: str, core) -> None:
    """Execute the protected routing and prove the World bundle lane cannot be skipped once selected."""
    candidate = core.indented_yaml_mapping_block(original, "candidate", 2)
    start = candidate.index("          world_bundle = 'true'")
    end = candidate.index("          # Use protected-base exact-consumer routing", start)
    source = textwrap.dedent(candidate[start:end])
    spec = importlib.util.spec_from_file_location(
        "world_bundle_lanes", ROOT / "tools/repository/classify_pr_test_lanes.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    cases = (
        ([{"filename": "content/world/pins/oteryn.json", "status": "modified"}], "true"),
        ([{"filename": "Cargo.lock", "status": "modified"}], "true"),
        ([{"filename": "rust-toolchain.toml", "status": "removed"}], "true"),
        ([{"filename": "docs/a.md", "previous_filename": ".cargo/config.toml", "status": "renamed"}], "true"),
        ([{"filename": "docs/a.md"}], "false"),
        ([{"filename": "docs/a.md"}, {"filename": "crates/world-bundle/src/lib.rs"}], "true"),
        ([{"filename": "../a"}], "true"),
        ([], "true"),
        (None, "true"),
    )
    for records, expected in cases:
        namespace = {"module": module, "records": records}
        exec(compile(source, "<queue World bundle routing>", "exec"), namespace)
        assert namespace["world_bundle"] == expected, (records, namespace)
    for returned in (None, "false", 0, True):
        namespace = dict(records=[{"filename": "docs/a.md"}], module=SimpleNamespace(
            world_bundle_required=lambda *args: returned,
        ))
        exec(compile(source, "<queue World bundle routing>", "exec"), namespace)
        assert namespace["world_bundle"] == "true", returned
    namespace = dict(records=[{"filename": "docs/a.md"}], module=SimpleNamespace())
    exec(compile(source, "<queue World bundle routing>", "exec"), namespace)
    assert namespace["world_bundle"] == "true"

    job = core.indented_yaml_mapping_block(original, "world_bundle", 2)
    assert "    if: needs.candidate.outputs.world_bundle != 'false' || needs.candidate.outputs.rust == 'true' || needs.candidate.outputs.server_qualification != 'false'\n" in job
    assert "        if: needs.candidate.outputs.world_bundle != 'false'\n" in job
    assert 'prebuilt.py build world-compiler "$RUNNER_TEMP/world-compiler-build"' in job
    assert 'pin-check . "$RUNNER_TEMP/world-bundle"' in job
    assert "ref: ${{ github.event.merge_group.head_sha || github.sha }}" in job
    gate = core.indented_yaml_mapping_block(original, "game_gate", 2)
    assert "world_bundle, rust_linux" in gate
    assert "WORLD_BUNDLE: ${{ needs.world_bundle.result }}" in gate
    script = textwrap.dedent(gate.split("        run: |\n", 1)[1])
    base = dict(os.environ, **dict.fromkeys((
        "CANDIDATE", "DEPENDENCY_REVIEW", "CODEQL", "ATLAS_FULLWORLD", "RUST_LINUX", "RUST_DISPATCH",
        "DURABILITY_POSTGRES", "RUST_WINDOWS", "RUST_LINUX_CLIENT", "RUST_SUPPLY_CHAIN",
        "NODE_BOOT", "SERVER_SEAM",
    ), "success"))
    base.pop("WORLD_BUNDLE_REQUIRED", None)
    for required in ("true", "", "invalid", "False", "0", "false"):
        for result in ("success", "skipped", "failure", "cancelled", ""):
            env = dict(base, WORLD_BUNDLE_REQUIRED=required, WORLD_BUNDLE=result)
            actual = subprocess.run(["bash", "-c", script], env=env, capture_output=True).returncode == 0
            expected = result == "success" or (required == "false" and result == "skipped")
            assert actual == expected, ("world-bundle", required, result, actual)
    base.pop("WORLD_BUNDLE", None)
    assert subprocess.run(["bash", "-c", script], env=base, capture_output=True).returncode != 0
    print("World bundle MQ PASS: protected routing, exact synthetic checkout and fail-closed fan-in cases")


def test_cargo_deny_install_fallback_preserves_findings():
    spec = importlib.util.spec_from_file_location("deny_policy_core", ROOT / "tools/repository/validate_repository_policy_core.py")
    core = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(core)
    for filename in ("merge-gate.yml", "merge-group-gate.yml"):
        workflow = (ROOT / ".github/workflows" / filename).read_text()
        job = core.indented_yaml_mapping_block(workflow, "rust_supply_chain", 2)
        step = job.split("      - name: Check advisories licenses bans and sources\n", 1)[1]
        script = textwrap.dedent(step.split("        run: |\n", 1)[1].split("\n      - name:", 1)[0])
        assert "continue-on-error:" not in workflow
        assert "steps.deny.outcome" not in workflow
        for download, checksum, install, finding in ((0, 0, 0, 0), (1, 0, 0, 0),
                                                    (0, 1, 0, 0), (1, 0, 1, 0),
                                                    (0, 0, 0, 1), (1, 0, 0, 1)):
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                binary = root / "cargo-deny"
                binary.write_text('#!/bin/bash\necho check >> "$CALLS"\nexit "$FINDING"\n')
                binary.chmod(0o755)
                for command, body in {
                    "rustup": 'exit 0',
                    "curl": 'exit "$DOWNLOAD"',
                    "sha256sum": 'cat >/dev/null; exit "$CHECKSUM"',
                    "tar": 'cp "$BINARY" "$RUNNER_TEMP/deny-root/bin/cargo-deny"',
                    "cargo": 'echo install >> "$CALLS"; test "$*" = "+1.100.1 install --locked --quiet cargo-deny --version =0.20.2 --root $RUNNER_TEMP/deny-root" || exit 90; test "$INSTALL" = 0 || exit 1; cp "$BINARY" "$RUNNER_TEMP/deny-root/bin/cargo-deny"',
                }.items():
                    tool = root / command
                    tool.write_text("#!/bin/bash\n" + body + "\n")
                    tool.chmod(0o755)
                result = subprocess.run(["bash", "-c", script], env=dict(
                    os.environ, PATH=directory + os.pathsep + os.environ["PATH"],
                    RUNNER_TEMP=directory, BINARY=str(binary), CALLS=str(root / "calls"),
                    DOWNLOAD=str(download), CHECKSUM=str(checksum), INSTALL=str(install),
                    FINDING=str(finding)), capture_output=True, text=True)
                calls = (root / "calls").read_text().splitlines() if (root / "calls").exists() else []
                fallback = bool(download or checksum)
                assert calls.count("install") == int(fallback), (filename, calls, result.stderr)
                assert calls.count("check") == int(not (fallback and install)), (filename, calls)
                assert (result.returncode == 0) == (not finding and not (fallback and install)), result.stderr


def main() -> int:
    test_cargo_deny_install_fallback_preserves_findings()
    _postgres_cache_consumer_regressions()
    spec = importlib.util.spec_from_file_location(
        "queue_policy_core", Path(__file__).with_name("validate_repository_policy_core.py")
    )
    assert spec is not None and spec.loader is not None
    core = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(core)
    original = GATE.read_text(encoding="utf-8")
    assert core.git_blob_sha(original.encode()) == APPROVED, "queue protected blob pin drifted"
    assert "  push:\n    branches: [main]\n" in original, "post-merge push to main trigger missing"
    assert "concurrency:\n  group: game-merge-group-${{ github.event_name == 'push' && format('push-{0}', github.ref) || github.event.merge_group.head_sha }}\n" in original
    # Post-merge push runs must finish; only merge-group runs supersede each other.
    assert "  cancel-in-progress: ${{ github.event_name != 'push' }}\n" in original
    assert core.main() == 0, "approved queue workflow must pass full policy"
    _atlas_queue_canaries(original, core)
    _world_bundle_queue_canaries(original, core)

    candidate = core.indented_yaml_mapping_block(original, "candidate", 2)
    assert candidate is not None
    _queue_lane_routing_canaries(candidate)
    assert LIFECYCLE_COMMAND in candidate, "required MQ candidate does not execute lifecycle discovery"
    for fragment in (
        "      rust: ${{ steps.lanes.outputs.rust }}",
        "      windows: ${{ steps.lanes.outputs.windows }}",
        "      - name: Check out protected-base classifier input",
        "          ref: ${{ steps.base.outputs.sha }}",
        "      - name: Classify trusted merge-group lanes",
        "path.startswith('docs/architecture/') and path.endswith('.md')",
        "result = {'rust': 'false', 'windows': 'false', 'surface': 'architecture-docs'}",
        "cargo +1.100.1 metadata --locked --no-deps --all-features --format-version 1 > \"$RUNNER_TEMP/queue-metadata.json\"",
        "if result['surface'] == 'full' and isinstance(records, list) and records:",
        "candidate_modes_verified=module.candidate_modes_safe(head),",
        "if routed.get('rust') is False and routed.get('windows') is False:",
        "                  result = {'rust': 'true', 'windows': 'true', 'surface': 'full'}",
    ):
        assert fragment in candidate, f"Merge Queue trusted docs classifier missing: {fragment}"

    for job, condition in (
        ("rust_linux", "if: needs.candidate.outputs.rust == 'true'"),
        ("rust_dispatch", "if: needs.candidate.outputs.rust == 'true'"),
        ("durability_postgres_build", "if: needs.candidate.outputs.rust == 'true'"),
        ("durability_postgres", "if: needs.candidate.outputs.rust == 'true' && needs.candidate.outputs.postgres != 'false'"),
        ("rust_windows", "if: needs.candidate.outputs.windows == 'true'"),
        ("rust_supply_chain", "if: needs.candidate.outputs.rust == 'true'"),
        ("node_boot_plan", "if: needs.candidate.outputs.server_qualification != 'false'"),
        ("node_boot_platform_build", "if: needs.candidate.outputs.server_qualification != 'false'"),
        ("server_seam_build", "if: needs.candidate.outputs.server_qualification != 'false'"),
        ("node_boot_shard", "!cancelled() && needs.candidate.outputs.server_qualification != 'false'"),
        ("node_boot", "if: always() && needs.candidate.outputs.server_qualification != 'false'"),
        ("server_seam", "!cancelled() && needs.candidate.outputs.server_qualification != 'false'"),
    ):
        block = core.indented_yaml_mapping_block(original, job, 2)
        assert block is not None and condition in block, (job, condition)

    postgres = core.indented_yaml_mapping_block(original, "durability_postgres_build", 2)
    assert postgres is not None
    for fragment in (
        "          BASE_SHA: ${{ needs.candidate.outputs.base_sha }}",
        "          HEAD_SHA: ${{ github.event.merge_group.head_sha || github.sha }}",
        '            if git cat-file -e "$BASE_SHA:$path" 2>/dev/null; then',
        '            if git cat-file -e "$HEAD_SHA:$path" 2>/dev/null; then',
        '            if [[ "$base_present" == true && "$head_present" == false ]]; then',
        "          verify_registered_target_binding() {",
        '          cargo +1.100.1 metadata --locked --no-deps --format-version 1 > "$metadata"',
        "              owners = [package for package in packages if package.get('name') == 'oteryn-game-server']",
        "              expected_manifest = (pathlib.Path.cwd() / 'apps/game-server/Cargo.toml').resolve(strict=True)",
        "              observed_manifest = pathlib.Path(owners[0]['manifest_path']).resolve(strict=True)",
        "              if observed_manifest != expected_manifest:",
        "              matches = [target for target in targets if target.get('name') == name]",
        "              if len(matches) != 1 or matches[0].get('kind') != ['test']:",
        "              expected = (pathlib.Path.cwd() / registered_path).resolve(strict=True)",
        "              observed = pathlib.Path(matches[0]['src_path']).resolve(strict=True)",
        '              verify_registered_target_binding "$name" "$path"',
        '              archived_targets+=(--test "$name")',
        '          cargo +1.100.1 nextest archive --locked --workspace "${archived_targets[@]}" --archive-file "$RUNNER_TEMP/pg-archives/pg-e2e.tar.zst"',
    ):
        assert fragment in postgres, f"Merge Queue PostgreSQL routing missing: {fragment}"
    for name, target in REGISTERED_POSTGRES_TARGETS:
        marker = f"          run_registered_target {name} {target}"
        assert postgres.count(marker) == 1, marker
    # The trusted layout step supplies the archive roles. E2E custody and
    # route-less unit consumers remain in every producer matrix.
    trusted_matrix = "fromJSON(needs.candidate.outputs.builds)"
    layout = candidate.split("      - name: Select PostgreSQL shard layout\n", 1)[1]
    script = textwrap.dedent(layout.split("        run: |\n", 1)[1])
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        checker = root / "tools/repository/check_dispatch_pg_shards.py"
        checker.parent.mkdir(parents=True)
        output = root / "outputs"
        for count, source in ((3, "legacy checker"), (4, "--units-separate"),
                              (5, "DEFAULT_FAMILY_SHARDS = 4\n--units-separate"),
                              (7, "DEFAULT_FAMILY_SHARDS = 6\n--units-separate")):
            checker.write_text(source)
            roles = [f"lib-{shard}" for shard in range(1, count + 1)]
            for pg in ("true", "false"):
                output.write_text("")
                env = dict(os.environ, EXPECTED_SHA="f" * 40, POSTGRES=pg, GITHUB_OUTPUT=str(output))
                git = 'git() { [[ "$*" == "rev-parse HEAD" ]] && printf "%s\\n" "$EXPECTED_SHA"; }\n'
                subprocess.run(["bash", "-c", git + script], cwd=root, env=env, check=True)
                values = dict(line.split("=", 1) for line in output.read_text().splitlines())
                assert values["shards"] == str(count)
                assert json.loads(values["archives"]) == ["e2e", "lib", *roles]
                assert json.loads(values["dispatch"]) == list(range(1, count + 1))
                assert json.loads(values["builds"]) == (["e2e", "lib", *roles] if pg == "true" else ["e2e", *roles])
    assert postgres.count(trusted_matrix) == 1
    target_routing = postgres.replace(trusted_matrix, "")
    for forbidden in ("glob(", "rglob(", "fnmatch", "TARGETS_JSON", "fromJSON(", "postgres-target-manifest"):
        assert forbidden not in target_routing, f"Merge Queue PostgreSQL routing is PR/data controlled: {forbidden}"

    marker = '            python - "$metadata" "$name" "$path" <<\'PY\'\n'
    verifier = textwrap.dedent(postgres.split(marker, 1)[1].split("          PY\n", 1)[0])
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        target = REGISTERED_POSTGRES_TARGETS[0]
        expected = root / target[1]
        expected.parent.mkdir(parents=True)
        expected.write_text("// registered\n", encoding="utf-8")
        remapped = expected.with_name("remapped.rs")
        remapped.write_text("// remapped\n", encoding="utf-8")
        expected_manifest = root / "apps/game-server/Cargo.toml"
        expected_manifest.write_text("[package]\nname = \"fixture\"\n", encoding="utf-8")
        wrong_manifest = root / "other/Cargo.toml"
        wrong_manifest.parent.mkdir(parents=True)
        wrong_manifest.write_text("[package]\nname = \"wrong\"\n", encoding="utf-8")
        metadata = root / "metadata.json"

        def package(manifest_path: object = expected_manifest, src_path: Path = expected):
            return {
                "name": "oteryn-game-server",
                "manifest_path": str(manifest_path) if isinstance(manifest_path, Path) else manifest_path,
                "targets": [{"name": target[0], "kind": ["test"], "src_path": str(src_path)}],
            }

        def verify(packages: list[dict[str, object]]) -> subprocess.CompletedProcess[str]:
            metadata.write_text(json.dumps({"packages": packages}), encoding="utf-8")
            return subprocess.run(
                [sys.executable, "-c", verifier, str(metadata), target[0], target[1]],
                cwd=root,
                text=True,
                capture_output=True,
                check=False,
            )

        assert verify([package()]).returncode == 0
        shadow = dict(package(), name="other-workspace-package")
        assert verify([package(), shadow]).returncode != 0, "workspace target shadow must fail"
        rejected = verify([package(wrong_manifest)])
        assert rejected.returncode != 0 and "package manifest is" in rejected.stderr, rejected
        for packages in (
            [{key: value for key, value in package().items() if key != "manifest_path"}],
            [package(True)],
            [package(), package()],
        ):
            assert verify(packages).returncode != 0, packages
        rejected = verify([package(src_path=remapped)])
        assert rejected.returncode != 0 and "target source is" in rejected.stderr, rejected

    windows = core.indented_yaml_mapping_block(original, "rust_windows", 2)
    assert windows is not None
    for policy in NATIVE_POLICY:
        assert policy in windows, f"Merge Queue Windows block lacks fail-closed policy: {policy}"
    for fragment in WINDOWS_REQUIRED_FRAGMENTS:
        assert windows.count(fragment) == 1, f"required Windows fragment missing or duplicated: {fragment}"
    assert "cargo +1.100.1 run --locked -p oteryn-client --target x86_64-pc-windows-msvc -- --smoke" not in windows
    # Release identity must be embedded before compiling the exact queue client;
    # installer lifecycle runs after that production build, never just on the PR.
    assert windows.index("- name: Derive release identity") < windows.index("- name: Build lint and smoke production client")
    assert windows.index("- name: Build lint and smoke production client") < windows.index("- name: Build and test unsigned installer")
    assert windows.count("TARGET_SHA: ${{ github.event.merge_group.head_sha || github.sha }}") == 2
    installer_fragments = (
        '"OTERYN_RELEASE_ID=$version+dev.ci.g$($env:TARGET_SHA.Substring(0, 12))" >> $env:GITHUB_ENV',
        "INNO_SETUP_SHA256: 9c73c3bae7ed48d44112a0f48e66742c00090bdb5bef71d9d3c056c66e97b732",
        "Inno Setup download SHA-256 mismatch",
        "Inno Setup install failed with exit code",
        r".\apps\client\installer\ci-installer.ps1",
        "-GameCommit $env:TARGET_SHA",
        "          if-no-files-found: error",
    )
    for fragment in installer_fragments:
        assert windows.count(fragment) == 1, fragment

    lifecycle = subprocess.run(
        [sys.executable, str(LIFECYCLE)],
        cwd=ROOT,
        text=True,
        capture_output=True,
        timeout=60,
        check=False,
    )
    assert lifecycle.returncode == 0, lifecycle.stdout + lifecycle.stderr
    assert "Ran 2 tests" in lifecycle.stderr and "OK" in lifecycle.stderr, lifecycle.stderr
    _powershell_native_canaries()

    read_text = Path.read_text

    def validate(text: str) -> int:
        def read(path: Path, *args, **kwargs):
            return text if path == GATE else read_text(path, *args, **kwargs)
        with patch.object(Path, "read_text", read), contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            return core.main()

    mutations = 0
    for job in ("durability_postgres_build", "durability_postgres", "rust_dispatch", "rust_windows"):
        for key in ("if: false", "continue-on-error: true", '"continue-on-error": true'):
            changed = original.replace(f"  {job}:\n", f"  {job}:\n    {key}\n", 1)
            assert changed != original and validate(changed) != 0, (job, key)
            mutations += 1
    for command in (
        '          cargo +1.100.1 nextest archive --locked --workspace "${archived_targets[@]}" --archive-file "$RUNNER_TEMP/pg-archives/pg-e2e.tar.zst"',
        '          cargo +1.100.1 nextest archive --locked -p oteryn-gameplay-durability -p oteryn-game-server',
        "        run: cargo +1.100.1 test --locked -p oteryn-input-platform --target x86_64-pc-windows-msvc",
        "        run: cargo +1.100.1 test --locked -p oteryn-simulation-determinism --target x86_64-pc-windows-msvc",
    ):
        assert command in original
        for replacement in (
            command.replace("cargo", "echo cargo", 1),
            (command.replace("oteryn-", "mutated-", 1) if "oteryn-" in command else command.replace("--workspace", "-p oteryn-game-server", 1)),
        ):
            assert replacement != command
            assert validate(original.replace(command, replacement, 1)) != 0
            mutations += 1

    for name, target in REGISTERED_POSTGRES_TARGETS:
        marker = f"          run_registered_target {name} {target}"
        assert original.count(marker) == 1
        assert validate(original.replace(marker, "", 1)) != 0
        mutations += 1

    for archive in ("pg-e2e", "$archive"):
        run = f'cargo-nextest nextest run --archive-file "$RUNNER_TEMP/pg-archives/{archive}.tar.zst"'
        plan = f'mapfile -t filters < "$RUNNER_TEMP/pg-plan/{archive}.filters"'
        assert original.count(run) == 1, run
        assert original.count(plan) == 1, plan
        for replacement in ("", run.replace("cargo-nextest", "echo cargo-nextest", 1)):
            assert validate(original.replace(run, replacement, 1)) != 0, (archive, replacement)
        mutations += 2
        assert validate(original.replace(plan, "", 1)) != 0, (archive, plan)
        mutations += 1
    for verification in (
        'python3 tools/ci/pg_archive_affinity.py route "$PG_ARCHIVES" "$JOB_INDEX" "$JOB_TOTAL"',
        '          name: mq-postgres-test-archives-${{ steps.affinity.outputs.archive }}',
        'python3 tools/ci/pg_archive_affinity.py verify "$RUNNER_TEMP" mq',
        'unset OTERYN_TEST_POSTGRES_ADMIN_URL',
    ):
        assert original.count(verification) == 1, verification
        assert validate(original.replace(verification, "", 1)) != 0, verification
        mutations += 1
    for compile_step in ("        run: rustup toolchain install 1.100.1 --profile minimal\n",):
        partitions = core.indented_yaml_mapping_block(original, "durability_postgres", 2)
        marker = "      - name: Install pinned cargo-nextest\n"
        changed = original.replace(partitions, partitions.replace(marker, "      - name: Install Rust toolchain\n" + compile_step + "\n" + marker, 1), 1)
        assert changed != original and validate(changed) != 0
        mutations += 1

    for fragment in installer_fragments:
        assert validate(original.replace(fragment, "", 1)) != 0, fragment
        mutations += 1

    deletion_guard = '            if [[ "$base_present" == true && "$head_present" == false ]]; then'
    assert original.count(deletion_guard) == 1
    assert validate(original.replace(deletion_guard, '            if [[ "$base_present" == false && "$head_present" == false ]]; then', 1)) != 0
    mutations += 1

    early_exit = original.replace(
        "          run_registered_target() {",
        "          exit 0\n          run_registered_target() {",
        1,
    )
    assert early_exit != original and validate(early_exit) != 0
    mutations += 1

    binding_fragments = (
        '          cargo +1.100.1 metadata --locked --no-deps --format-version 1 > "$metadata"',
        "              expected_manifest = (pathlib.Path.cwd() / 'apps/game-server/Cargo.toml').resolve(strict=True)",
        "              observed_manifest = pathlib.Path(owners[0]['manifest_path']).resolve(strict=True)",
        "              if observed_manifest != expected_manifest:",
        "              if len(matches) != 1 or matches[0].get('kind') != ['test']:",
        "              observed = pathlib.Path(matches[0]['src_path']).resolve(strict=True)",
        '              verify_registered_target_binding "$name" "$path"',
    )
    for fragment in binding_fragments:
        assert original.count(fragment) == 1, fragment
        assert validate(original.replace(fragment, "", 1)) != 0, fragment
        mutations += 1

    for fragment in (LIFECYCLE_COMMAND, *NATIVE_POLICY):
        assert original.count(fragment) >= 1
        assert validate(original.replace(fragment, "", 1)) != 0, fragment
        mutations += 1

    block = core.indented_yaml_mapping_block(original, "game_gate", 2)
    assert block is not None
    script = textwrap.dedent(block.split("        run: |\n", 1)[1])
    predicates = (
        "CANDIDATE", "DEPENDENCY_REVIEW", "CODEQL", "ATLAS_FULLWORLD", "WORLD_BUNDLE",
        "RUST_LINUX", "RUST_DISPATCH", "DURABILITY_POSTGRES", "RUST_WINDOWS", "RUST_LINUX_CLIENT", "RUST_SUPPLY_CHAIN",
        "NODE_BOOT", "SERVER_SEAM",
    )
    env = dict(os.environ, **dict.fromkeys(predicates, "success"))
    env.pop("SERVER_QUALIFICATION_REQUIRED", None)
    assert subprocess.run(["bash", "-c", script], env=env, check=False).returncode == 0
    # The desktop result is required even if its environment binding is missing.
    missing = dict(env)
    missing.pop("RUST_LINUX_CLIENT")
    omitted = subprocess.run(["bash", "-c", script], env=missing, capture_output=True)
    assert omitted.returncode != 0 and b"unbound variable" not in omitted.stderr
    for predicate in predicates:
        for failure in ("failure", "skipped", "cancelled", ""):
            assert subprocess.run(
                ["bash", "-c", script], env=dict(env, **{predicate: failure}), check=False
            ).returncode != 0, (predicate, failure)

    docs_env = dict(
        env,
        RUST_REQUIRED="false",
        WINDOWS_REQUIRED="false",
        RUST_LINUX="skipped", RUST_DISPATCH="skipped",
        DURABILITY_POSTGRES="skipped",
        RUST_WINDOWS="skipped",
        RUST_LINUX_CLIENT="skipped",
        RUST_SUPPLY_CHAIN="skipped",
        SERVER_QUALIFICATION_REQUIRED="false",
        NODE_BOOT="skipped",
        SERVER_SEAM="skipped",
        ATLAS_FULLWORLD_REQUIRED="false",
        ATLAS_FULLWORLD="skipped",
        WORLD_BUNDLE_REQUIRED="false",
        WORLD_BUNDLE="skipped",
    )
    assert subprocess.run(["bash", "-c", script], env=docs_env, check=False).returncode == 0
    client_env = dict(env, RUST_REQUIRED="true", WINDOWS_REQUIRED="true", PG_REQUIRED="false")
    for result in ("success", "skipped", "failure", "cancelled", ""):
        rc = subprocess.run(["bash", "-c", script], env=dict(client_env, DURABILITY_POSTGRES=result)).returncode
        assert (rc == 0) == (result in {"success", "skipped"}), result
    server_env = dict(env, RUST_REQUIRED="true", WINDOWS_REQUIRED="false", RUST_WINDOWS="skipped", RUST_LINUX_CLIENT="skipped")
    assert subprocess.run(["bash", "-c", script], env=server_env, check=False).returncode == 0
    for predicate in predicates:
        failures = ("failure", "cancelled", "") if predicate in {"RUST_WINDOWS", "RUST_LINUX_CLIENT"} else ("failure", "skipped", "cancelled", "")
        for failure in failures:
            assert subprocess.run(
                ["bash", "-c", script], env=dict(server_env, **{predicate: failure}), check=False
            ).returncode != 0, ("server-only", predicate, failure)
    # Missing or malformed flags cannot turn a required lane into an optional one.
    for flag in ("RUST_REQUIRED", "WINDOWS_REQUIRED"):
        for value in ("", "invalid", "False", "0"):
            assert subprocess.run(
                ["bash", "-c", script], env=dict(server_env, **{flag: value}), check=False
            ).returncode != 0, (flag, value)
    # Physical qualifications fail closed unless explicitly deselected.
    for predicate in ("NODE_BOOT", "SERVER_SEAM"):
        for required in ("true", ""):
            assert subprocess.run(
                ["bash", "-c", script],
                env=dict(docs_env, SERVER_QUALIFICATION_REQUIRED=required),
                check=False,
            ).returncode != 0, (predicate, required)
        for failure in ("failure", "cancelled", ""):
            assert subprocess.run(
                ["bash", "-c", script], env=dict(docs_env, **{predicate: failure}), check=False
            ).returncode != 0, (predicate, failure)
    for predicate in ("RUST_LINUX", "RUST_DISPATCH", "DURABILITY_POSTGRES", "RUST_WINDOWS", "RUST_LINUX_CLIENT", "RUST_SUPPLY_CHAIN"):
        for failure in ("failure", "cancelled", ""):
            assert subprocess.run(
                ["bash", "-c", script], env=dict(docs_env, **{predicate: failure}), check=False
            ).returncode != 0, (predicate, failure)
    assert subprocess.run(
        ["bash", "-c", script],
        env=dict(docs_env, RUST_REQUIRED="false", WINDOWS_REQUIRED="true"),
        check=False,
    ).returncode != 0

    print(
        "Queue credibility regressions PASS: approved blob, protected-base exact-consumer routing, "
        f"4 native failure positions, {mutations} workflow mutations, full fan-in failures, "
        "docs-only skipped-lane success and fail-closed docs negatives"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
