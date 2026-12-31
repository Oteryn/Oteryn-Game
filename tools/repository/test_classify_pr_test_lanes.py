#!/usr/bin/env python3
"""Behavioral regressions for exact-candidate impact routing."""
from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import textwrap
from pathlib import Path, PurePosixPath
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
MODULE = Path(__file__).with_name("classify_pr_test_lanes.py")


def load_module():
    spec = importlib.util.spec_from_file_location("risk_classifier", MODULE)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# Under pytest the `module` argument of the test functions is this fixture; the plain
# script runner (CI has no pytest) passes the loaded module explicitly from main().
try:
    import pytest
except ImportError:  # pragma: no cover - CI runs these regressions without pytest
    pytest = None

if pytest is not None and __name__ != "__main__":

    @pytest.fixture
    def module():
        return load_module()


def fixture(workspace_root="/repo"):
    roots = {
        "oteryn-game-server": "apps/game-server",
        "oteryn-client": "apps/client",
        "oteryn-synthetic-client-harness": "tools/synthetic-client-harness",
        "oteryn-simulation-determinism": "crates/simulation-determinism",
        "oteryn-foundation": "crates/foundation",
    }
    edges = {
        "oteryn-game-server": ["oteryn-foundation", "oteryn-simulation-determinism"],
        "oteryn-client": ["oteryn-foundation"],
        "oteryn-synthetic-client-harness": ["oteryn-foundation"],
    }
    return {
        "workspace_root": workspace_root,
        "workspace_members": list(roots),
        "packages": [
            {
                "id": name,
                "name": name,
                "manifest_path": f"{workspace_root}/{path}/Cargo.toml",
                "dependencies": [
                    {
                        "name": dep,
                        "path": f"{workspace_root}/{roots[dep]}",
                        "kind": None,
                        "target": None,
                        "optional": False,
                    }
                    for dep in edges.get(name, [])
                ],
            }
            for name, path in roots.items()
        ],
    }


def classify(module, paths, *, consumers=None):
    records = []
    normalized = []
    for item in paths:
        if isinstance(item, dict):
            records.append(item)
            normalized.append(item["filename"])
            if item.get("previous_filename"):
                normalized.append(item["previous_filename"])
        else:
            records.append({"filename": item, "status": "modified"})
            normalized.append(item)
    if consumers is None:
        consumers = {path: set() for path in normalized}
    return module.classify(
        records,
        len(records),
        fixture(),
        candidate_modes_verified=True,
        reference_consumers=consumers,
    )


def test_routing_matrix(module):
    server = "apps/game-server/src/lib.rs"
    client = "apps/client/src/lib.rs"
    foundation = "crates/foundation/src/lib.rs"

    result = classify(module, [server])
    assert result == {
        "rust": True,
        "windows": False,
        "surface": "server",
        "reason": "server-only-exact-consumer-closure",
    }, result

    result = classify(module, [client])
    assert result["rust"] is True and result["windows"] is True, result
    assert result["surface"] == "client", result

    for path in ("apps/client/installer/ci-installer.ps1", "apps/client/installer/oteryn-client.iss"):
        result = classify(module, [path])
        assert result["rust"] is True and result["windows"] is True, (path, result)

    result = classify(module, [foundation])
    assert result["rust"] is True and result["windows"] is True, result

    for path in (
        "Cargo.lock",
        "apps/game-server/Cargo.toml",
        ".cargo/config.toml",
        ".github/workflows/merge-gate.yml",
        ".github/workflows/merge-group-gate.yml",
        ".github/workflows/rust.yml",
        ".github/actions/custom/action.yml",
        "tools/repository/classify_pr_test_lanes.py",
        "docs/migration/input.json",
    ):
        result = classify(module, [path])
        assert result["rust"] is True and result["windows"] is True, (path, result)

    auxiliary = (
        "README.md",
        "AGENTS.md",
        "docs/architecture/example.md",
        "docs/agents/PROJECT_LANES.json",
        "docs/agents/tasks/active/task.md",
        "docs/agents/evidence/unconsumed.json",
        "tools/agents/probe.py",
        "tools/reference-world-corridor-census/offline.py",
        ".github/workflows/content-census.yml",
        ".claude/skills/oteryn-dev/SKILL.md",
        ".claude/agents/oteryn-impl-worker.md",
        ".agents/skills/README.md",
    )
    for path in auxiliary:
        result = classify(module, [path])
        assert result["rust"] is False and result["windows"] is False, (path, result)
        assert result["reason"] == "unconsumed-auxiliary-inputs", (path, result)

    incident = [
        ".github/workflows/item-wiki-first-census.yml",
        "docs/agents/evidence/OTV2-20260923-item-wiki-first-census.json",
        "docs/agents/tasks/active/OTV2-20260923-item-wiki-first-census.md",
        "tools/reference-world-corridor-census/item_wiki_first_census.py",
        "tools/reference-world-corridor-census/item_wiki_first_census_self_test.py",
    ]
    result = classify(module, incident)
    assert result["rust"] is False and result["windows"] is False, result
    assert result["reason"] == "unconsumed-auxiliary-inputs", result

    evidence = "docs/agents/evidence/runtime.json"
    result = classify(module, [evidence], consumers={evidence: {"oteryn-game-server"}})
    assert result["rust"] is True and result["windows"] is False, result
    assert result["reason"] == "server-only-exact-consumer-closure", result

    dynamic = "docs/runtime/generated/item.json"
    result = classify(module, [dynamic], consumers={dynamic: {"oteryn-game-server"}})
    assert result["rust"] is True and result["windows"] is False, result

    helper = "tools/content/helper.py"
    result = classify(module, [helper], consumers={helper: {module.CONTROL_CONSUMER}})
    assert result["rust"] is True and result["windows"] is True, result
    assert result["reason"] == "canonical-control-consumer-affected", result

    governance = "AGENTS.md"
    result = classify(module, [governance], consumers={governance: {"oteryn-client"}})
    assert result["rust"] is True and result["windows"] is True, result

    mixed_consumers = {server: set(), evidence: set()}
    result = classify(module, [server, evidence], consumers=mixed_consumers)
    assert result["rust"] is True and result["windows"] is False, result

    unknown = "unowned/runtime-input.bin"
    result = classify(module, [unknown], consumers={unknown: set()})
    assert result["rust"] is True and result["windows"] is True, result
    assert result["reason"] == "unmodelled-input", result

    result = classify(module, [unknown], consumers={unknown: {"oteryn-game-server"}})
    assert result["rust"] is True and result["windows"] is False, result

    cross = [{
        "filename": "docs/agents/tasks/archive/task.md",
        "status": "renamed",
        "previous_filename": server,
    }]
    result = classify(module, cross)
    assert result["rust"] is True and result["windows"] is True, result
    assert result["reason"] == "cross-surface-rename", result

    atlas = sorted(module.ATLAS_FULLWORLD_PATHS)[0]
    result = classify(module, [atlas])
    assert result == {
        "rust": False,
        "windows": False,
        "surface": "atlas-fullworld",
        "reason": "audited-atlas-fullworld-source",
    }, result

    for path in (
        "tools/game-atlas-fullworld-source/animated.py",
        "tools/game-atlas-creatures/export.py",
    ):
        result = classify(module, [path])
        assert result["rust"] is True and result["windows"] is True, (path, result)

    assert module.routing_health(module.full("classifier-input-failure")) == "degraded"
    assert module.routing_health(module.full("unmodelled-input")) == "unmodelled"
    assert module.routing_health(result) == "modelled"
    print("Routing matrix PASS: product, auxiliary, exact consumers, controls, Atlas and fail-closed cases")


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def test_exact_candidate_reference_scan(module):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        metadata = fixture()
        metadata_root = PurePosixPath(metadata["workspace_root"])

        for package in metadata["packages"]:
            relative_manifest = PurePosixPath(package["manifest_path"]).relative_to(metadata_root)
            manifest = root.joinpath(*relative_manifest.parts)
            package_root = manifest.parent
            package_root.mkdir(parents=True, exist_ok=True)
            manifest.write_text("[package]\n", encoding="utf-8")

        server = root / "apps/game-server/src/lib.rs"
        server.parent.mkdir(parents=True, exist_ok=True)
        server.write_text(
            'const DATA: &[u8] = include_bytes!("../../../docs/agents/evidence/server.json");\n'
            'fn policy() { let _ = std::fs::read_to_string("AGENTS.md"); }\n'
            'fn generated() { let _ = std::fs::read_dir("../../../docs/runtime/generated"); }\n'
            'fn exact_manifest() { let _ = std::fs::read_to_string("docs/agents/evidence/runtime/manifest.json"); }\n'
            'fn unrelated_names() { let _ = "manifest.json"; let _ = "assets/catalog.json"; }\n',
            encoding="utf-8",
        )
        client = root / "apps/client/src/lib.rs"
        client.parent.mkdir(parents=True, exist_ok=True)
        client.write_text(
            'fn theme() { let _ = std::fs::read_to_string("docs/client-theme.json"); }\n',
            encoding="utf-8",
        )
        merge_gate = root / ".github/workflows/merge-gate.yml"
        merge_gate.parent.mkdir(parents=True, exist_ok=True)
        merge_gate.write_text("run: python tools/content/helper.py\n", encoding="utf-8")
        for control_name in ("merge-group-gate.yml", "rust.yml"):
            (root / ".github/workflows" / control_name).write_text("name: control\n", encoding="utf-8")
        for path in (
            "docs/agents/evidence/server.json",
            "AGENTS.md",
            "docs/client-theme.json",
            "docs/runtime/generated/item.json",
            "tools/content/helper.py",
            "docs/unconsumed.json",
            "docs/agents/evidence/runtime/manifest.json",
            "tools/content-schema/monster-authoring/samples/rat/manifest.json",
            "tools/content-schema/monster-authoring/samples/rat/catalog.json",
        ):
            target = root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("{}\n", encoding="utf-8")

        git(root, "add", ".")
        git(root, "commit", "-qm", "fixture")
        sha = git(root, "rev-parse", "HEAD")
        old_cwd = os.getcwd()
        os.chdir(root)
        try:
            found = module.candidate_reference_consumers(
                metadata,
                sha,
                [
                    "docs/agents/evidence/server.json",
                    "AGENTS.md",
                    "docs/client-theme.json",
                    "docs/runtime/generated/item.json",
                    "tools/content/helper.py",
                    "docs/unconsumed.json",
                    "docs/agents/evidence/runtime/manifest.json",
                    "tools/content-schema/monster-authoring/samples/rat/manifest.json",
                    "tools/content-schema/monster-authoring/samples/rat/catalog.json",
                ],
            )
        finally:
            os.chdir(old_cwd)

        assert found["docs/agents/evidence/server.json"] == {"oteryn-game-server"}, found
        assert found["AGENTS.md"] == {"oteryn-game-server"}, found
        assert found["docs/client-theme.json"] == {"oteryn-client"}, found
        assert found["docs/runtime/generated/item.json"] == {"oteryn-game-server"}, found
        assert found["tools/content/helper.py"] == {module.CONTROL_CONSUMER}, found
        assert found["docs/unconsumed.json"] == set(), found
        assert found["docs/agents/evidence/runtime/manifest.json"] == {"oteryn-game-server"}, found
        assert found["tools/content-schema/monster-authoring/samples/rat/manifest.json"] == set(), found
        assert found["tools/content-schema/monster-authoring/samples/rat/catalog.json"] == set(), found
    print("Exact candidate reference scan PASS: file, directory, package and canonical-control consumers")


def test_workflow_routing(module):
    """Auxiliary workflows route by consumers; gate workflows and dynamic selectors stay FULL."""
    merge_gate_base = (
        "      - uses: actions/checkout@v7\n"
        "        with:\n"
        "          sparse-checkout: |\n"
        "            .github/workflows\n"
        "            tools/repository\n"
        "    uses: ./.github/workflows/integration-shards-dispatch.yml\n"
    )
    merge_group_gate = (
        '          echo "abc  .github/workflows/node-boot-build.yml" | sha256sum -c -\n'
        "    uses: ./.github/workflows/node-boot-build.yml\n"
    )
    changed = [
        ".github/workflows/codeql.yml",
        ".github/workflows/integration-regressions.yml",
        ".github/workflows/node-boot-build.yml",
    ]
    for extra, auxiliary in (("", set()), ("run: ls .github/workflows/*.yml\n", {module.CONTROL_CONSUMER})):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            git(root, "init", "-q")
            git(root, "config", "user.email", "ci@example.invalid")
            git(root, "config", "user.name", "CI")
            metadata = fixture()
            metadata_root = PurePosixPath(metadata["workspace_root"])
            for package in metadata["packages"]:
                relative_manifest = PurePosixPath(package["manifest_path"]).relative_to(metadata_root)
                manifest = root.joinpath(*relative_manifest.parts)
                manifest.parent.mkdir(parents=True, exist_ok=True)
                manifest.write_text("[package]\n", encoding="utf-8")
            workflows = root / ".github/workflows"
            workflows.mkdir(parents=True, exist_ok=True)
            (workflows / "merge-gate.yml").write_text(merge_gate_base + extra, encoding="utf-8")
            (workflows / "merge-group-gate.yml").write_text(merge_group_gate, encoding="utf-8")
            (workflows / "rust.yml").write_text("name: control\n", encoding="utf-8")
            for path in changed:
                (root / path).write_text("name: workflow\n", encoding="utf-8")
            git(root, "add", ".")
            git(root, "commit", "-qm", "fixture")
            sha = git(root, "rev-parse", "HEAD")
            old_cwd = os.getcwd()
            os.chdir(root)
            try:
                found = module.candidate_reference_consumers(metadata, sha, changed)
            finally:
                os.chdir(old_cwd)
            codeql = ".github/workflows/codeql.yml"
            assert found[codeql] == auxiliary, found
            if not extra:
                assert not classify(module, [codeql], consumers=found)["rust"]
            assert found[".github/workflows/integration-regressions.yml"] == auxiliary, (extra, found)
            assert found[".github/workflows/node-boot-build.yml"] == {module.CONTROL_CONSUMER}, found

    for path in module.GATE_WORKFLOW_PATHS | module.CANONICAL_CONTROL_PATHS:
        assert module.canonical_control(path), path
    assert not module.canonical_control(".github/workflows/integration-regressions.yml")

    # Every reusable workflow called from the repository's workflows is a gate workflow.
    callees = set()
    for workflow in (ROOT / ".github/workflows").glob("*.yml"):
        for match in re.finditer(r"uses:\s*\./(\.github/workflows/[A-Za-z0-9_.-]+\.ya?ml)",
                                 workflow.read_text(encoding="utf-8")):
            callees.add(match.group(1))
    assert callees, "no reusable workflow calls found"
    for callee in sorted(callees):
        assert module.canonical_control(callee), callee
    print("Workflow routing PASS: auxiliary workflows narrow, gate workflows and selectors stay FULL")


def test_documentation_fast_path(module):
    """Docs-only candidates skip product lanes; anything else stays conservative."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        metadata = fixture()
        metadata_root = PurePosixPath(metadata["workspace_root"])
        for package in metadata["packages"]:
            relative_manifest = PurePosixPath(package["manifest_path"]).relative_to(metadata_root)
            manifest = root.joinpath(*relative_manifest.parts)
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text("[package]\n", encoding="utf-8")
        files = {
            # Doc-comment prose citing documentation directories (the #1636 shape).
            "apps/game-server/src/lib.rs": (
                "//! Decision (`docs/architecture/reviews/\n"
                "//! OTERYN_GAME_EXAMPLE.md`) and docs/architecture/ index.\n"
                "//! See docs/agents/tasks/archive/ for task records.\n"
            ),
            # A quoted directory literal and an exact Markdown file remain consumers.
            "apps/client/src/lib.rs": (
                'fn guides() { let _ = std::fs::read_dir("../../docs/guides"); }\n'
                'const NOTE: &str = include_str!("../../../docs/contracts/NOTE.md");\n'
            ),
            "docs/architecture/reviews/OTERYN_GAME_EXAMPLE.md": "# old\n",
            "docs/guides/old.md": "# old\n",
            "docs/contracts/NOTE.md": "# old\n",
        }
        for control_name in sorted(module.CANONICAL_CONTROL_PATHS):
            files[control_name] = "name: control\n"
        for path, text in files.items():
            target = root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "base")
        base = git(root, "rev-parse", "HEAD")

        def candidate(changes):
            git(root, "checkout", "-q", "--detach", base)
            for path, text in changes.items():
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(text, encoding="utf-8")
            git(root, "add", ".")
            git(root, "commit", "-qm", "candidate")
            head = git(root, "rev-parse", "HEAD")
            old_cwd = os.getcwd()
            os.chdir(root)
            try:
                records = module.git_diff_records(base, head)
                return module.classify(
                    records,
                    len(records),
                    metadata,
                    candidate_modes_verified=module.candidate_modes_safe(head),
                    candidate_sha=head,
                    report_doc_packages=True,
                )
            finally:
                os.chdir(old_cwd)

        docs_only = {
            "docs/architecture/reviews/OTERYN_GAME_NEW_DECISION.md": "# decision\n",
            "docs/agents/tasks/archive/OTV2-example.md": "# task\n",
            "README.md": "# readme\n",
        }
        result = candidate(docs_only)
        assert result["rust"] is False and result["windows"] is False, result
        assert result["reason"] == "unconsumed-auxiliary-inputs", result
        assert "doc_packages" not in result, result

        # Mixed documentation and code never takes the documentation skip.
        result = candidate(docs_only | {"apps/game-server/src/lib.rs": "//! changed\n"})
        assert result["rust"] is True and result["reason"] != "unconsumed-auxiliary-inputs", result
        result = candidate(docs_only | {"apps/client/src/main.rs": "fn main() {}\n"})
        assert result["rust"] is True and result["windows"] is True, result
        assert "doc_packages" not in result, result

        # Canonical workflow, composite action and classifier changes run FULL.
        for control in (
            ".github/workflows/merge-group-gate.yml",
            ".github/workflows/merge-gate.yml",
            ".github/actions/setup/action.yml",
            "tools/repository/classify_pr_test_lanes.py",
        ):
            result = candidate(docs_only | {control: "changed\n"})
            assert result["rust"] is True and result["windows"] is True, (control, result)

        # Unknown roots stay FULL even next to documentation.
        result = candidate(docs_only | {"unowned/input.bin": "x\n"})
        assert result["rust"] is True and result["windows"] is True, result
        assert result["reason"] == "unmodelled-input", result

        # Documentation a package really consumes keeps its consumer lanes.
        for consumed in ("docs/guides/new.md", "docs/contracts/NOTE.md"):
            result = candidate({consumed: "# changed\n"})
            assert result["rust"] is True and result["windows"] is True, (consumed, result)
            assert "oteryn-client" in result["doc_packages"], result

    for path in (
        "docs/architecture/reviews/X.md", "docs/agents/tasks/archive/T.md",
        "README.md", "CONTRIBUTING.md",
    ):
        assert module.documentation_path(path), path
    for path in (
        "docs/agents/evidence/E.md", "docs/migration/M.md", "docs/AGENTS.md",
        "AGENTS.md", "docs/contracts/R.json", ".github/workflows/x.md",
        ".github/pull_request_template.md", "apps/client/README.md", "tools/x/README.md",
    ):
        assert not module.documentation_path(path), path
    assert module.quoted_directory_reference(b'read_dir("../docs/guides")', "docs/guides")
    assert module.quoted_directory_reference(b"'docs/guides/'", "docs/guides")
    assert not module.quoted_directory_reference(b"//! see docs/guides/\n", "docs/guides")
    assert not module.quoted_directory_reference(b"`docs/guides`", "docs/guides")
    print("Documentation fast path PASS: docs-only skip, mixed/control/unknown/consumed FULL")


def test_candidate_modes(module):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        (root / "regular.txt").write_text("ok\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "regular")
        regular = git(root, "rev-parse", "HEAD")
        old_cwd = os.getcwd()
        os.chdir(root)
        try:
            assert module.candidate_modes_safe(regular) is True
            link_blob = subprocess.check_output(
                ["git", "-C", str(root), "hash-object", "-w", "--stdin"],
                input="regular.txt",
                text=True,
            ).strip()
            subprocess.check_call([
                "git", "-C", str(root), "update-index", "--add", "--cacheinfo",
                "120000", link_blob, "link.txt",
            ])
            git(root, "commit", "-qm", "symlink")
            special = git(root, "rev-parse", "HEAD")
            assert module.candidate_modes_safe(special) is False
        finally:
            os.chdir(old_cwd)
    print("Candidate mode PASS: regular trees accepted, special modes fail closed")


def test_pr_audit_blob_rotation():
    group_pin = b"EXPECTED_MERGE_GROUP_GATE_BLOB"
    pr_pin = b"EXPECTED_MERGE_GATE_BLOB"
    for pin, other_pin in ((group_pin, pr_pin), (pr_pin, group_pin)):
        check_pr_audit_blob_rotation(pin, other_pin)


def check_pr_audit_blob_rotation(pin, other_pin):
    audit_path = ".github/workflows/merge-authority-audit.yml"
    old, new = b"a" * 40, b"b" * 40
    audit = (
        b'    env:\n      ' + pin + b': "' + old + b'"\n'
        b'      ' + other_pin + b': "' + b"c" * 40 + b'"\n'
        b'      EXPECTED_AGENT_GOVERNANCE_BLOB: "' + b"e" * 40 + b'"\n'
        b"    run: |\n      pin = os.environ['" + pin + b"']\n"
    )
    rotated = audit.replace(old, new)
    audit_record = {"filename": audit_path, "status": "modified"}

    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        path = root / audit_path
        path.parent.mkdir(parents=True)
        path.with_name("merge-gate.yml").write_text(f"run: test -f {audit_path}\n", encoding="utf-8")
        path.write_bytes(audit)
        git(root, "add", ".github")
        git(root, "commit", "-qm", "protected base")
        base = git(root, "rev-parse", "HEAD")
        metadata = root / "metadata.json"
        output = root / "output"
        metadata.write_text(json.dumps(fixture()), encoding="utf-8")

        def candidate(content, *, before=base, mode="100644", other_path=None):
            git(root, "checkout", "-q", "--detach", before)
            if content is None:
                git(root, "rm", "-q", audit_path)
            else:
                blob = subprocess.check_output(
                    ["git", "-C", str(root), "hash-object", "-w", "--stdin"], input=content
                ).decode().strip()
                target = other_path or audit_path
                git(root, "update-index", "--add", "--cacheinfo", mode, blob, target)
                git(root, "checkout-index", "-f", "--", target)
                if other_path is not None:
                    git(root, "rm", "-q", audit_path)
            git(root, "commit", "-qm", "candidate")
            return git(root, "rev-parse", "HEAD")

        def route(head, *, before=base, post_merge=False, **overrides):
            git(root, "checkout", "-q", "--detach", head if post_merge else before)
            output.write_text("", encoding="utf-8")
            env = dict(
                os.environ, GITHUB_EVENT_NAME="pull_request", GITHUB_OUTPUT=str(output),
                EXPECTED_HEAD=head, ENUMERATION_COMPLETE="true", CHANGED_FILE_COUNT="1",
                CHANGED_FILE_RECORDS=json.dumps([audit_record]),
            )
            flags = []
            if post_merge:
                event = root / "push.json"
                event.write_text(json.dumps(dict(
                    before=before, after=head, ref="refs/heads/main",
                    repository={"full_name": "Oteryn/Oteryn-Game"},
                    forced=False, created=False, deleted=False,
                )), encoding="utf-8")
                env.update(
                    GITHUB_EVENT_NAME="push", GITHUB_EVENT_PATH=str(event), GITHUB_SHA=head,
                    GITHUB_REF="refs/heads/main", GITHUB_REF_PROTECTED="true",
                    GITHUB_REPOSITORY="Oteryn/Oteryn-Game",
                )
                flags.append("--post-merge")
            result = subprocess.check_output(
                [sys.executable, "-I", "-B", str(MODULE.resolve()), *flags, str(metadata)],
                cwd=root, env=env | overrides,
            )
            wire = dict(line.split("=", 1) for line in output.read_text(encoding="utf-8").splitlines())
            return json.loads(result), wire

        def assert_full(head, **kwargs):
            result, _ = route(head, **kwargs)
            assert result["rust"] is True and result["windows"] is True, (kwargs, result)
            return result

        exact = candidate(rotated)
        for transport in ("true", "false"):
            result, wire = route(exact, ENUMERATION_COMPLETE=transport)
            assert result == dict(
                rust=False, windows=False, surface="control-plane",
                reason="merge-authority-audit-pin-only", routing_health="modelled",
            ), result
            assert wire == dict(
                rust="false", windows="false", integration="false", atlas_fullworld="false",
                server_qualification="false", world_bundle="false", surface=result["surface"],
                reason=result["reason"], routing_health="modelled",
            ), wire

        for content in (
            rotated.replace(b"c" * 40, b"d" * 40),
            rotated.replace(b': "', b':  "', 1),
            rotated + b"\n",
            rotated.replace(new, b"G" * 40),
            rotated.replace(new, new[:-1]),
            audit.replace(b"e" * 40, b"d" * 40),
        ):
            assert_full(candidate(content))
        for invalid_base, base_pin in (
            (audit.replace(old, b"G" * 40), b"G" * 40),
            (audit + b'      "' + pin + b'" : "' + old + b'"\n', old),
        ):
            before = candidate(invalid_base)
            head = candidate(invalid_base.replace(base_pin, new, 1), before=before)
            assert_full(head, before=before)
        assert_full(candidate(rotated, mode="100755"))
        executable_base = candidate(audit, mode="100755")
        assert_full(candidate(rotated, before=executable_base), before=executable_base)
        assert_full(candidate(b"merge-gate.yml", mode="120000"))
        assert_full(candidate(None))
        assert_full(candidate(rotated, other_path=audit_path + ".renamed"))

        git(root, "checkout", "-q", "--detach", exact)
        (root / "unknown.bin").write_bytes(b"extra")
        git(root, "add", "unknown.bin")
        git(root, "commit", "-qm", "mixed")
        mixed = git(root, "rev-parse", "HEAD")
        assert_full(mixed)  # Even when the transported enumeration claims the one allowed path.
        assert_full(mixed, ENUMERATION_COMPLETE="false")

        empty_tree = subprocess.check_output(
            ["git", "-C", str(root), "mktree"], input="", text=True,
        ).strip()
        tree = subprocess.check_output(
            ["git", "-C", str(root), "mktree"],
            input=git(root, "ls-tree", exact) + f"\n040000 tree {empty_tree}\tempty\n",
            text=True,
        ).strip()
        tree_only_extra = git(root, "commit-tree", tree, "-p", base, "-m", "extra empty tree")
        assert git(root, "diff", "--name-only", base, tree_only_extra) == audit_path
        assert_full(tree_only_extra, ENUMERATION_COMPLETE="false")

        git(root, "checkout", "-q", "--detach", base)
        (root / "base-only.bin").write_bytes(b"base moved")
        git(root, "add", "base-only.bin")
        git(root, "commit", "-qm", "advanced protected base")
        assert_full(exact, before=git(root, "rev-parse", "HEAD"))

        assert_full(exact, CHANGED_FILE_COUNT="2")
        assert_full(exact, ENUMERATION_COMPLETE="unknown")
        assert_full(exact, CHANGED_FILE_RECORDS=json.dumps([dict(audit_record, previous_filename=audit_path)]))
        assert_full(exact, GITHUB_EVENT_NAME="merge_group")
        assert_full(base)
        assert_full("0" * 40)
        assert assert_full(exact, post_merge=True)["reason"] == "canonical-control-consumer-affected"
        metadata.write_text("{}", encoding="utf-8")
        assert_full(exact)
    print("Audit rotation PASS: exact PR pin replacement only, full routing for all other cases")


def test_large_pr_fallback(module):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        base = root / "base.txt"
        base.write_text("base\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "base")
        before = git(root, "rev-parse", "HEAD")
        for index in range(301):
            target = root / f"docs/generated/{index}.md"
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("x\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "large")
        after = git(root, "rev-parse", "HEAD")
        git(root, "checkout", "-q", before)
        old_cwd = os.getcwd()
        os.chdir(root)
        try:
            with patch.dict(
                os.environ,
                {
                    "ENUMERATION_COMPLETE": "false",
                    "CHANGED_FILE_COUNT": "301",
                    "EXPECTED_HEAD": after,
                },
                clear=False,
            ):
                files, count, complete = module.pr_file_records()
        finally:
            os.chdir(old_cwd)
        assert complete is True and count == 301 and len(files) == 301, (count, len(files))
        assert before != after
    print("Large PR fallback PASS: exact Git trees recover complete changed-file evidence")


def scope_pull(count, head="a" * 40, base="b" * 40):
    return {
        "state": "open",
        "head": {"sha": head, "repo": {"full_name": "Oteryn/Oteryn-Game"}},
        "base": {"ref": "main", "sha": base},
        "changed_files": count,
    }


def run_scope(before, after, records=(), *, expected_head="a" * 40, event_base="main", base_from=""):
    """Execute the production scope body; replace only its API and output boundary."""
    import urllib.request

    gate = (ROOT / ".github/workflows/merge-gate.yml").read_text(encoding="utf-8")
    block = gate.split("  scope:\n", 1)[1].split("      - name: Check out protected-base classifier and inputs\n", 1)[0]
    script = textwrap.dedent(block.split("python - <<'PY'\n", 1)[1].rsplit("          PY", 1)[0])
    pull_url = "https://api.github.com/repos/Oteryn/Oteryn-Game/pulls/42"
    compare_url = (
        "https://api.github.com/repos/Oteryn/Oteryn-Game/compare/"
        f"{before['base']['sha']}...{expected_head}?per_page=1"
    )
    pulls = iter((before, after))
    requests = []

    def response(request, *, timeout):
        assert timeout == 30
        requests.append(request.full_url)
        if request.full_url == pull_url:
            return io.StringIO(json.dumps(next(pulls)))
        assert request.full_url == compare_url, request.full_url
        return io.StringIO(json.dumps({"files": records}))

    with tempfile.TemporaryDirectory() as directory:
        output = Path(directory) / "output"
        env = {
            "REPOSITORY": "Oteryn/Oteryn-Game", "EVENT_PR_NUMBER": "42",
            "EVENT_PR_HEAD_SHA": expected_head, "EVENT_PR_BASE_REF": event_base,
            "EVENT_BASE_FROM": base_from, "GH_TOKEN": "fixture", "GITHUB_OUTPUT": str(output),
        }
        errors = io.StringIO()
        code = 0
        with patch.dict(os.environ, env, clear=True), patch.object(
            urllib.request, "urlopen", side_effect=response,
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(errors):
            try:
                exec(compile(script, "merge-gate:scope", "exec"), {})
            except SystemExit as error:
                code = error.code
        wire = output.read_text(encoding="utf-8") if output.exists() else ""
    return code, wire, errors.getvalue(), requests


def test_scope_stable_small_pr():
    pull = scope_pull(1)
    records = [{"filename": "docs/note.md", "status": "modified"}]
    code, wire, errors, requests = run_scope(pull, pull, records)
    assert code == 0 and not errors, (code, errors)
    outputs = dict(line.split("=", 1) for line in wire.splitlines())
    assert outputs == {
        "pr_number": "42", "target_sha": "a" * 40, "base_sha": "b" * 40, "base_ref": "main",
        "file_count": "1", "file_records": json.dumps(records, separators=(",", ":")),
        "complete": "true",
    }, outputs
    assert len(requests) == 3 and requests[0] == requests[2], requests
    assert f"/compare/{'b' * 40}...{'a' * 40}?per_page=1" in requests[1], requests
    print("Scope stable small PR PASS: exact immutable comparison records remain complete")


def test_scope_file_count_drift(module):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        (root / "README.md").write_text("base\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "base")
        base = git(root, "rev-parse", "HEAD")
        for name in (".github/workflows/merge-gate.yml", "docs/note.md"):
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("changed\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "candidate")
        head = git(root, "rev-parse", "HEAD")
        git(root, "checkout", "-q", base)
        old_cwd = os.getcwd()
        os.chdir(root)
        try:
            for first, second in ((2974, 2975), (2975, 2974), (1, 2), (2, 1),
                                  (300, 301), (301, 300), (0, 2), (2, 0)):
                records = [{"filename": f"docs/api-only-{index}.md", "status": "modified"}
                           for index in range(first if first <= 300 else 0)]
                code, wire, errors, requests = run_scope(
                    scope_pull(first, head, base), scope_pull(second, head, base), records,
                    expected_head=head,
                )
                assert code == 0, (first, second, errors)
                outputs = dict(line.split("=", 1) for line in wire.splitlines())
                assert outputs["complete"] == "false" and outputs["file_records"] == "[]", outputs
                assert outputs["target_sha"] == head and outputs["base_sha"] == base, outputs
                assert outputs["file_count"] == str(first), outputs
                assert requests[0] == requests[-1] and len(requests) == (3 if first <= 300 else 2), requests
                if first == 0:
                    metadata = root / "zero-count-metadata.json"
                    metadata.write_text(json.dumps(fixture()), encoding="utf-8")
                    lane_output = root / "zero-count-lanes-output"
                    lane_output.write_text("", encoding="utf-8")
                    env = {
                        "ENUMERATION_COMPLETE": outputs["complete"],
                        "CHANGED_FILE_RECORDS": outputs["file_records"],
                        "CHANGED_FILE_COUNT": outputs["file_count"],
                        "EXPECTED_HEAD": outputs["target_sha"],
                        "GITHUB_OUTPUT": str(lane_output),
                        "GITHUB_EVENT_NAME": "pull_request",
                    }
                    run = subprocess.run(
                        [sys.executable, str(MODULE), str(metadata)], cwd=root,
                        env=dict(os.environ, **env), capture_output=True, text=True, check=False,
                    )
                    assert run.returncode == 0, run
                    lanes = dict(line.split("=", 1) for line in lane_output.read_text().splitlines())
                    assert lanes == {
                        "rust": "true", "windows": "true", "integration": "true", "atlas_fullworld": "true",
                        "server_qualification": "true", "world_bundle": "true",
                        "surface": "unknown", "reason": "classifier-or-metadata-failure",
                        "routing_health": "degraded",
                    }, lanes
                    continue
                with patch.dict(os.environ, {
                    "ENUMERATION_COMPLETE": outputs["complete"],
                    "CHANGED_FILE_RECORDS": outputs["file_records"],
                    "CHANGED_FILE_COUNT": outputs["file_count"],
                    "EXPECTED_HEAD": outputs["target_sha"],
                }):
                    files, count, complete = module.pr_file_records()
                assert complete is True and count == 2, (files, count, complete)
                assert {item["filename"] for item in files} == {
                    ".github/workflows/merge-gate.yml", "docs/note.md",
                }, files
                result = classify(module, files)
                assert result["rust"] is True and result["windows"] is True, result
        finally:
            os.chdir(old_cwd)
    print("Scope count drift PASS: seven positive-first transitions recover exact Git; zero-first selects FULL")


def test_scope_invalid_file_counts():
    invalid = (-1, None, "1", 1.5, True, False)
    records = [{"filename": "docs/note.md", "status": "modified"}]
    for phase in ("before", "after"):
        for value in invalid:
            before, after = scope_pull(1), scope_pull(1)
            target = before if phase == "before" else after
            target["changed_files"] = value
            code, wire, errors, _ = run_scope(before, after, records)
            assert code == 1 and wire == "", (phase, value, code, wire, errors)
            assert "invalid" in errors, (phase, value, errors)
        before, after = scope_pull(1), scope_pull(1)
        del (before if phase == "before" else after)["changed_files"]
        code, wire, errors, _ = run_scope(before, after, records)
        assert code == 1 and wire == "" and "invalid" in errors, (phase, code, wire, errors)
    print("Scope invalid counts PASS: both reads reject negative/missing/null/string/float/bool without outputs")


def test_scope_identity_drift():
    records = [{"filename": "docs/note.md", "status": "modified"}]
    changes = (
        {"state": "closed"},
        {"head": {"sha": "c" * 40, "repo": {"full_name": "Oteryn/Oteryn-Game"}}},
        {"head": {"sha": "a" * 40, "repo": {"full_name": "fork/Game"}}},
        {"base": {"ref": "main", "sha": "c" * 40}},
        {"base": {"ref": "other", "sha": "b" * 40}},
    )
    for second_count in (1, 2):
        for change in changes:
            after = dict(scope_pull(second_count), **change)
            code, wire, errors, _ = run_scope(scope_pull(1), after, records)
            assert code == 1 and wire == "", (second_count, change, code, wire, errors)
    print("Scope identity fences PASS: five identity changes fail with stable or drifting counts and no outputs")


def test_scope_event_base_binding():
    """A rerun after a main <-> staging retarget must not qualify the other base."""
    records = [{"filename": "docs/note.md", "status": "modified"}]
    staging = scope_pull(1)
    staging["base"] = {"ref": "staging", "sha": "b" * 40}
    code, wire, errors, _ = run_scope(staging, staging, records, event_base="staging")
    assert code == 0 and not errors, (code, errors)
    assert dict(line.split("=", 1) for line in wire.splitlines())["base_ref"] == "staging", wire
    for event_base, live in (("main", staging), ("staging", scope_pull(1)), ("", scope_pull(1)),
                             ("other", dict(scope_pull(1), base={"ref": "other", "sha": "b" * 40}))):
        code, wire, errors, _ = run_scope(live, live, records, event_base=event_base)
        assert code == 1 and wire == "" and ("base ref" in errors or "targeting" in errors), (event_base, code, wire, errors)
    # A retarget (staging -> main or back) fails until a new push qualifies the new base,
    # so the old base's game-gate success cannot stand for it.
    for event_base, live, base_from in (("main", scope_pull(1), "staging"), ("staging", staging, "main")):
        code, wire, errors, requests = run_scope(live, live, records, event_base=event_base, base_from=base_from)
        assert code == 1 and wire == "" and f"retargeted from {base_from}" in errors and requests == [], (
            event_base, code, wire, errors, requests)
    print("Scope base binding PASS: only the event's base ref (main or staging) qualifies; retargets fail")


def test_scope_count_drift(module):
    """Mutable counts cannot block exact heads or authorize stale narrowed lanes."""
    import urllib.request
    gate = (ROOT / ".github/workflows/merge-gate.yml").read_text(encoding="utf-8")
    block = gate.split("  scope:\n", 1)[1].split("      - name: Check out protected-base classifier and inputs\n", 1)[0]
    script = textwrap.dedent(block.split("python - <<'PY'\n", 1)[1].rsplit("          PY", 1)[0])
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        server = root / "apps/game-server/src/lib.rs"
        server.parent.mkdir(parents=True)
        server.write_text("// before\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "base")
        base = git(root, "rev-parse", "HEAD")
        server.write_text("// after\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "candidate")
        head = git(root, "rev-parse", "HEAD")
        git(root, "checkout", "-q", base)
        live = {"state": "open", "changed_files": 1,
                "head": {"sha": head, "repo": {"full_name": "Oteryn/Oteryn-Game"}},
                "base": {"ref": "main", "sha": base}}

        def scope(before=live, after=live):
            output = root / "scope-output"
            output.write_text("", encoding="utf-8")
            pulls = iter((before, after))
            def urlopen(request, timeout):
                if "/compare/" in request.full_url:
                    assert request.full_url.endswith(f"/compare/{base}...{head}?per_page=1")
                    # This apparently auxiliary record must be discarded on count drift.
                    value = {"files": [{"filename": "README.md", "status": "modified"}]}
                else:
                    value = next(pulls)
                return io.StringIO(json.dumps(value))
            env = {"REPOSITORY": "Oteryn/Oteryn-Game", "EVENT_PR_NUMBER": "3042",
                   "EVENT_PR_HEAD_SHA": head, "EVENT_PR_BASE_REF": "main", "GH_TOKEN": "fixture",
                   "GITHUB_OUTPUT": str(output)}
            errors = io.StringIO()
            with patch.dict(os.environ, env), patch.object(urllib.request, "urlopen", side_effect=urlopen), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(errors):
                try:
                    exec(compile(script, "merge-gate:scope", "exec"), {})
                except SystemExit as error:
                    assert error.code == 1 and not output.read_text(), error
                    return None, errors.getvalue()
            return dict(line.split("=", 1) for line in output.read_text().splitlines()), errors.getvalue()

        stable, errors = scope()
        assert not errors and stable["complete"] == "true", (stable, errors)
        assert json.loads(stable["file_records"])[0]["filename"] == "README.md"
        for before_count, after_count in ((1, 2), (2, 1), (1, 301), (301, 1), (2507, 2508), (0, 1)):
            result, errors = scope(dict(live, changed_files=before_count), dict(live, changed_files=after_count))
            assert result is not None and not errors, (before_count, after_count, errors)
            assert result["target_sha"] == head and result["base_sha"] == base, result
            assert result["complete"] == "false" and result["file_records"] == "[]", result
            assert result["file_count"] == str(before_count), result

        # All exact-candidate fences still reject, even when the count also drifts.
        for changes in (
            {"state": "closed"},
            {"head": {"sha": "d" * 40, "repo": {"full_name": "Oteryn/Oteryn-Game"}}},
            {"head": {"sha": head, "repo": {"full_name": "fork/Game"}}},
            {"base": {"ref": "main", "sha": "c" * 40}},
            {"base": {"ref": "stack", "sha": base}},
        ):
            result, errors = scope(after=dict(live, changed_files=2, **changes))
            assert result is None and errors, changes
        for count in (True, False, -1, "1", 1.0, None, [], {}):
            invalid = dict(live, changed_files=count)
            for before, after in ((invalid, live), (live, invalid)):
                result, errors = scope(before, after)
                assert result is None and "count is invalid" in errors, (count, result, errors)

        result, errors = scope(after=dict(live, changed_files=2))
        metadata = root / "metadata.json"
        metadata.write_text(json.dumps(fixture()), encoding="utf-8")
        def lanes(cwd):
            output = root / "lanes-output"
            output.write_text("", encoding="utf-8")
            env = {"CHANGED_FILE_RECORDS": result["file_records"], "CHANGED_FILE_COUNT": result["file_count"],
                   "ENUMERATION_COMPLETE": result["complete"], "EXPECTED_HEAD": result["target_sha"],
                   "GITHUB_OUTPUT": str(output), "GITHUB_EVENT_NAME": "pull_request"}
            run = subprocess.run([sys.executable, str(MODULE), str(metadata)], cwd=cwd,
                                 env=dict(os.environ, **env), capture_output=True, text=True, check=False)
            assert run.returncode == 0, run
            return dict(line.split("=", 1) for line in output.read_text().splitlines())
        recovered = lanes(root)
        assert recovered["reason"] == "server-only-exact-consumer-closure", recovered
        assert recovered["rust"] == "true" and recovered["server_qualification"] == "true", recovered
        assert recovered["windows"] == "false" and recovered["world_bundle"] == "false", recovered
        unavailable = root / "unavailable"
        unavailable.mkdir()
        git(unavailable, "init", "-q")
        fallback = lanes(unavailable)
        assert fallback["routing_health"] == "degraded", fallback
        for lane in ("rust", "windows", "atlas_fullworld", "server_qualification", "world_bundle"):
            assert fallback[lane] == "true", (lane, fallback)
    print("Scope count drift PASS: immutable recovery or FULL fallback; authority and count validity stay strict")


def test_hosted_rust_edit_receipt():
    import qualified_rust_edit as proof

    repo, head, pr, stamp = "org/repo", "a" * 40, "38", "b" * 64
    run = {"id": 7, "run_attempt": 1, "display_title": "Merge gate • pull_request • 38",
           "status": "completed", "conclusion": "success", "event": "pull_request", "head_sha": head,
           "path": ".github/workflows/merge-gate.yml", "head_repository": {"full_name": repo}}
    jobs = [{"name": "game-gate", "conclusion": "success"},
            {"name": "Merge gate / validate", "conclusion": "success", "steps": [
                {"name": "Qualified hosted Rust inputs " + stamp, "conclusion": "success"}]}]

    def check(runs, listed=jobs, wanted=stamp, live=None, extra_pages=False):
        history = iter([runs, runs if live is None else live])
        def fetch(path):
            if path.startswith("actions/workflows/merge-gate.yml/runs?"):
                rows = next(history)
                return {"total_count": len(rows) + int(extra_pages), "workflow_runs": rows}
            assert path == "actions/runs/7/attempts/1/jobs?per_page=100"
            return {"total_count": len(listed), "jobs": listed}
        return proof.reusable(fetch, repo, pr, head, 8, wanted)

    assert check([run | {"id": 8, "status": "in_progress"}, run]) == "7/1"
    assert not check([])
    assert not check([run], wanted="different base, image or selection")
    assert not check([run], listed=jobs[1:])
    assert not check([run], listed=[jobs[0], jobs[1] | {"conclusion": "skipped"}])
    assert not check([run], live=[run | {"run_attempt": 2}])
    assert not check([run], extra_pages=True)
    older = run | {"id": 6}
    assert check([older, run])
    for change in ({"run_attempt": 2}, {"run_attempt": 2, "conclusion": "failure"},
                   {"status": "queued", "conclusion": None}, {"status": "in_progress", "conclusion": None},
                   {"conclusion": "cancelled"}, {"conclusion": "failure"}):
        assert not check([older | change, run])
        assert not check([older, run], live=[older | change, run])
    for changed in ({"display_title": "Merge gate • pull_request • 39"}, {"id": 9},
                    {"run_attempt": 2}, {"status": "in_progress"}, {"conclusion": "failure"},
                    {"conclusion": "cancelled"}, {"event": "push"}, {"head_sha": "c" * 40},
                    {"head_repository": {"full_name": "another/repo"}}, {"path": "some-other-workflow"}):
        assert not check([run | changed]), changed
    assert not check([run | {"id": 5}, run | {"conclusion": "failure"}])

    from hashlib import sha1
    content = (ROOT / proof.WORKFLOW).read_bytes()
    blob = sha1(f"blob {len(content)}\0".encode() + content).hexdigest()
    execution_sha, event_base = "d" * 40, "c" * 40
    def contents(path):
        assert path == f"contents/{proof.WORKFLOW}?ref={execution_sha}"
        return {"type": "file", "sha": blob}
    assert proof.protected_workflow(contents, execution_sha, event_base, event_base) == blob
    assert not proof.protected_workflow(contents, execution_sha, event_base, "e" * 40)
    assert not proof.protected_workflow(lambda _: {"type": "file", "sha": "f" * 40},
                                        execution_sha, event_base, event_base)

    with tempfile.TemporaryDirectory() as tmp:
        event_path = Path(tmp) / "event.json"
        out = Path(tmp) / "out"
        env = {"GITHUB_EVENT_PATH": str(event_path), "GITHUB_OUTPUT": str(out),
               "GITHUB_REPOSITORY": repo, "GITHUB_RUN_ID": "8", "GITHUB_RUN_ATTEMPT": "1",
               "PR_NUMBER": pr, "HEAD_SHA": head, "BASE_SHA": "c" * 40, "ImageVersion": "20261120",
               "RUNNER_OS": "Linux", "RUNNER_ARCH": "X64", "ROUTING": "full", "FILE_RECORDS": "[]",
               "MOLEHILL_MODE": "off", "GITHUB_WORKFLOW_SHA": execution_sha, "GH_TOKEN": "test"}
        def execute(action, changes, *, final=False, source="7/1", **updates):
            event_path.write_text(json.dumps({"action": action, "changes": changes,
                                              "pull_request": {"base": {"sha": event_base}}}))
            out.write_text("")
            with (patch.dict(os.environ, env | updates), patch.object(proof, "reusable", return_value=source),
                  patch.object(proof.request, "urlopen", return_value=response(contents(
                      f"contents/{proof.WORKFLOW}?ref={execution_sha}")))):
                proof.main(final=final)
            return dict(line.split("=", 1) for line in out.read_text().splitlines())

        def response(data):
            return io.BytesIO(json.dumps(data).encode())

        initial = execute("opened", {})
        assert initial["reuse"] == "false" and initial["stamp"]
        for changes in ({"title": {}}, {"body": {}}, {"title": {}, "body": {}}):
            rpt = execute("edited", changes)
            assert rpt["reuse"] == "true" and rpt["stamp"] == initial["stamp"]
        for changes in ({}, {"base": {}}, {"body": {}, "base": {}}, {"unknown": {}}):
            assert execute("edited", changes)["reuse"] == "false"
        assert execute("edited", {"body": {}}, GITHUB_RUN_ATTEMPT="2")["reuse"] == "false"
        assert execute("edited", {"title": {}}, MOLEHILL_MODE="auto")["stamp"] == ""
        for key in ("BASE_SHA", "HEAD_SHA", "ImageVersion", "RUNNER_ARCH", "ROUTING", "FILE_RECORDS"):
            assert execute("opened", {}, **{key: "e" * 40})["stamp"] != initial["stamp"]

        # A partial rerun can retain the planning job's outputs. The authoritative
        # check must use the same source even when the upstream jobs did not rerun.
        final_env = {"GITHUB_RUN_ATTEMPT": "2", "EXPECTED_SOURCE": "7/1", "EXPECTED_STAMP": initial["stamp"]}
        execute("edited", {"body": {}}, final=True, **final_env)
        for changed in ({"source": None}, {"source": "6/1"}, {"EXPECTED_SOURCE": "7/2"},
                        {"EXPECTED_STAMP": "expired"}, {"BASE_SHA": "e" * 40}):
            try:
                execute("edited", {"body": {}}, final=True, **(final_env | changed))
            except SystemExit:
                continue
            raise AssertionError(f"invalid retained proof authorized publication: {changed}")


def test_metadata_events():
    """PR edits must qualify normally without cancelling the product run."""
    core_path = ROOT / "tools/repository/validate_repository_policy_core.py"
    spec = importlib.util.spec_from_file_location("metadata_policy_core", core_path)
    core = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(core)
    gate = (ROOT / ".github/workflows/merge-gate.yml").read_text(encoding="utf-8")
    assert "      - edited\n" in gate, "base retargets must retain native qualification"
    assert "classify_event" not in gate and "metadata_only" not in gate
    scope = core.indented_yaml_mapping_block(gate, "scope", 2)
    main_guard = (
        "github.event.pull_request.base.ref == 'main' || "
        "github.event.pull_request.base.ref == 'staging' || !github.event.pull_request.base.ref"
    )
    assert f"    if: {main_guard}\n" in scope
    assert not re.search(r"^    needs:", scope, flags=re.MULTILINE)
    aggregate = core.indented_yaml_mapping_block(gate, "validate", 2)
    final = core.indented_yaml_mapping_block(gate, "game_gate", 2)
    aggregate_guard = f"    if: always() && ({main_guard})\n"
    assert aggregate_guard in aggregate and aggregate_guard in final
    assert "    name: game-gate\n" in final and "    needs: [scope, rust_fast_build, validate]\n" in final
    assert '          test "$LEGACY_VALIDATE" = "success" &&\n' in final
    assert '            [[ "$RUST_FAST_BUILD" == success || "$RUST_FAST_BUILD" == skipped ]]\n' in final

    # Evaluate the exact hosted concurrency expressions for overlapping runs.
    # A burst of edits must not replace the pending product run for this PR.
    def expression_of(prefix):
        line = next(line for line in gate.splitlines() if line.startswith(prefix))
        return line, line.split("${{", 1)[1].rsplit("}}", 1)[0].strip()
    group_line, group_expression = expression_of("  group:")
    cancel_line, cancel_expression = expression_of("  cancel-in-progress:")
    assert group_line == "  group: ${{ github.event.action == 'edited' && github.event.changes.base == null && format('merge-gate-{0}-edits', github.event.pull_request.number) || format('merge-gate-{0}', github.event.pull_request.number) }}"
    assert cancel_line == "  cancel-in-progress: ${{ !(github.event.action == 'edited' && github.event.changes.base == null) }}"
    def evaluate(expression, action, base_changed, number, run_id):
        expression = expression.replace("github.event.action", "action")
        expression = expression.replace("github.event.changes.base", "base")
        expression = expression.replace("github.event.pull_request.number", "number")
        expression = expression.replace("github.run_id", "run_id")
        expression = expression.replace("&&", " and ").replace("||", " or ").replace("null", "None")
        expression = expression.replace("!(", "not (").replace("==", " == ")
        return eval(expression, {"__builtins__": {}}, {
            "action": action, "base": {"ref": {"from": "other"}} if base_changed else None,
            "number": number, "run_id": run_id,
            "format": lambda template, *args: template.format(*args),
        })
    def group(action, base_changed, number, run_id):
        return evaluate(group_expression, action, base_changed, number, run_id)
    def cancels(action, base_changed):
        return evaluate(cancel_expression, action, base_changed, 42, 1)
    product = group("synchronize", False, 42, 1)
    assert product == "merge-gate-42"
    for action, base_changed in (("edited", True), ("synchronize", False),
                                 ("opened", False), ("reopened", False)):
        assert group(action, base_changed, 42, 9) == product
    assert group("edited", False, 42, 7) != product
    assert group("edited", False, 42, 7) == group("edited", False, 42, 8)
    assert group("synchronize", False, 43, 6) != product
    for action in ("synchronize", "opened", "reopened"):
        assert cancels(action, False) is True
    assert cancels("edited", True) is True
    assert cancels("edited", False) is False
    # Execute the actual final fence with fresh/retargeted live responses. A
    # returning main with a newer base must never publish the old edit's gate,
    # and a retargeted head stays tainted until a push.
    import urllib.request
    script = textwrap.dedent(final.split("python - <<'PY'\n", 1)[1].rsplit("          PY", 1)[0])
    expected_head, expected_base = "a" * 40, "b" * 40
    live = {"number": 42, "state": "open", "head": {
        "sha": expected_head, "repo": {"full_name": "Oteryn/Oteryn-Game"}},
        "base": {"ref": "main", "sha": expected_base}}
    clean_run = {"display_title": "Merge gate • pull_request • 42"}
    def accepts_live(pull, *, isolated=True, runs=None, base_ref="main"):
        pages = runs if runs is not None else [{"workflow_runs": [clean_run]}]
        calls = []
        def respond(request, timeout):
            assert timeout == 30
            calls.append(request.full_url)
            prefix = "https://api.github.com/repos/Oteryn/Oteryn-Game/"
            if request.full_url == prefix + "pulls/42":
                return io.StringIO(json.dumps(pull))
            page = len(calls) - 1
            assert request.full_url == (prefix + "actions/workflows/merge-gate.yml/runs?head_sha="
                                        f"{expected_head}&per_page=100&page={page}"), request.full_url
            body = pages[page - 1]
            if isinstance(body, dict) and "workflow_runs" in body and "total_count" not in body:
                body = dict(body, total_count=sum(len(item.get("workflow_runs") or []) for item in pages))
            return io.StringIO(json.dumps(body))
        env = {"REPOSITORY": "Oteryn/Oteryn-Game", "PR_NUMBER": "42",
               "ISOLATED_EDIT": "true" if isolated else "false",
               "EXPECTED_HEAD": expected_head, "EXPECTED_BASE": expected_base,
               "EXPECTED_BASE_REF": base_ref, "GH_TOKEN": "fixture"}
        with patch.dict(os.environ, env), patch.object(urllib.request, "urlopen", side_effect=respond), contextlib.redirect_stdout(io.StringIO()):
            try:
                exec(compile(script, "live-target-fence", "exec"), {})
                return True
            except (SystemExit, AttributeError, TypeError, ValueError, IndexError):
                return False
    assert accepts_live(live)
    assert accepts_live(live, isolated=False)
    for changed in (
        {"number": 43}, {"state": "closed"},
        {"base": {"ref": "stack", "sha": expected_base}},
        {"base": {"ref": "staging", "sha": expected_base}},
        {"base": {"ref": "main", "sha": "c" * 40}},
        {"head": {"sha": "d" * 40, "repo": {"full_name": "Oteryn/Oteryn-Game"}}},
        {"head": {"sha": expected_head, "repo": {"full_name": "fork/Game"}}},
        {"base": None}, {"head": None},
    ):
        assert not accepts_live(dict(live, **changed)), changed
    assert not accepts_live({}) and not accepts_live(None)
    # Every attempt checks the live base ref; only an isolated edit pins the base SHA.
    staging_live = dict(live, base={"ref": "staging", "sha": expected_base})
    assert not accepts_live(staging_live, isolated=False)
    assert accepts_live(staging_live, isolated=False, base_ref="staging")
    assert accepts_live(dict(live, base={"ref": "main", "sha": "c" * 40}), isolated=False)
    # A retargeted head stays tainted (edits, reruns and job retries), across pages.
    tainted = {"display_title": "Merge gate • pull_request • 42 • retargeted"}
    assert not accepts_live(live, runs=[{"workflow_runs": [clean_run, tainted]}])
    assert not accepts_live(live, isolated=False, runs=[{"workflow_runs": [clean_run] * 100},
                                                        {"workflow_runs": [tainted]}])
    assert accepts_live(live, runs=[{"workflow_runs": [clean_run] * 100}, {"workflow_runs": []}])
    assert accepts_live(live, runs=[{"workflow_runs": [{"display_title": "Merge gate • pull_request • 43 • retargeted"}]}])
    # The filtered listing is capped at 1000 runs: a longer or uncounted history fails closed.
    assert accepts_live(live, runs=[{"workflow_runs": [clean_run], "total_count": 1000}])
    assert not accepts_live(live, runs=[{"workflow_runs": [clean_run], "total_count": 1001}])
    assert not accepts_live(live, runs=[{"workflow_runs": [clean_run], "total_count": "1"}])
    for broken in ({}, {"workflow_runs": None}, {"workflow_runs": ["x"]}):
        assert not accepts_live(live, runs=[broken]), broken
    assert "        if: github.event.action == 'edited' && github.event.changes.base == null\n" not in final
    assert "          ISOLATED_EDIT: ${{ github.event.action == 'edited' && github.event.changes.base == null }}\n" in final
    assert "          EXPECTED_BASE: ${{ needs.scope.outputs.base_sha }}\n" in final
    assert "          EXPECTED_BASE_REF: ${{ needs.scope.outputs.base_ref }}\n" in final
    assert "      pull-requests: read\n" in final
    assert "      actions: read\n" in final
    assert gate.startswith("name: Merge gate\n\nrun-name: Merge gate • pull_request • "
                           "${{ github.event.pull_request.number }}${{ github.event.changes.base && ' • retargeted' || '' }}\n")
    integration = (ROOT / ".github/workflows/integration-shards-dispatch.yml").read_text()
    assert "group: integration-shards-${{ github.workflow }}-${{ github.event.pull_request.number }}-${{ inputs.ref }}${{ (github.event.action == 'edited' && github.event.changes.base == null) && '-edits' || '' }}" in integration
    assert "cancel-in-progress: ${{ !(github.event.action == 'edited' && github.event.changes.base == null) }}" in integration
    print("Metadata concurrency PASS: isolated edits, retarget cancellation and canonical full game-gate")


def test_aggregate():
    gate = (ROOT / ".github/workflows/merge-gate.yml").read_text(encoding="utf-8")
    block = gate.split("  validate:\n", 1)[1].split("  game_gate:\n", 1)[0]
    script = textwrap.dedent(block.split("python - <<'PY'\n", 1)[1].rsplit("          PY", 1)[0])
    mandatory = ("SCOPE", "GOVERNANCE", "DEPENDENCY_REVIEW", "ROUTING_CONTRACT")
    fast_rust = ("RUST_POLICY", "RUST_FAST", "RUST_CLIPPY", "RUST_SUPPLY_CHAIN")
    env = dict.fromkeys(mandatory + fast_rust, "success")
    env.update(INTEGRATION_REQUIRED="true", INTEGRATION="success")
    env.update(WORLD_BUNDLE="success", RUST_REQUIRED="true", WINDOWS_REQUIRED="true")
    env.update(RUST_CLIENT_UI_REQUIRED="true", RUST_CLIENT_UI="success")
    env.update(RUST_FAST_BUILD_REQUIRED="true", RUST_FAST_BUILD="success")

    def accepts(changes):
        with patch.dict(os.environ, dict(env, **changes)), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            try:
                exec(compile(script, "merge-gate:aggregate", "exec"), {})
                return True
            except SystemExit:
                return False

    assert accepts({})
    assert accepts({"INTEGRATION_REQUIRED": "false", "INTEGRATION": "skipped"})
    for result in ("skipped", "cancelled", "failure"):
        assert not accepts({"INTEGRATION": result})
    reused = {"REUSE_RUST": "true", "RUST_ROUTE": "skipped", "RUST_FAST": "skipped", "RUST_CLIPPY": "skipped",
              "RUST_FAST_BUILD": "skipped", "RUST_CLIENT_UI": "skipped"}
    assert accepts(reused)
    for result in ("skipped", "failure", "cancelled", ""):
        assert not accepts({"RUST_CLIPPY": result})
    for name in reused.keys() - {"REUSE_RUST"}:
        assert not accepts(reused | {name: "failure"})
    for name in ("SCOPE", "GOVERNANCE", "DEPENDENCY_REVIEW", "RUST_SUPPLY_CHAIN", "RUST_POLICY"):
        assert not accepts(reused | {name: "failure"})
    assert accepts({"RUST_FAST_BUILD_REQUIRED": "false", "RUST_FAST_BUILD": "skipped"})
    for result in ("skipped", "failure", "cancelled", ""):
        assert not accepts({"RUST_FAST_BUILD": result})
    for result in ("success", "failure", "cancelled", ""):
        assert not accepts({"RUST_FAST_BUILD_REQUIRED": "false", "RUST_FAST_BUILD": result})
    for flag in ("", "maybe"):
        assert not accepts({"RUST_FAST_BUILD_REQUIRED": flag, "RUST_FAST_BUILD": "skipped"})
    for result in ("skipped", "failure", "cancelled", ""):
        assert not accepts({"RUST_CLIENT_UI": result})
    for flag in ("", "maybe"):
        assert not accepts({"RUST_CLIENT_UI_REQUIRED": flag})
    assert accepts({"RUST_CLIENT_UI_REQUIRED": "false", "RUST_CLIENT_UI": "skipped"})
    for result in ("failure", "cancelled", ""):
        assert not accepts({"RUST_CLIENT_UI_REQUIRED": "false", "RUST_CLIENT_UI": result})
    # Labels cannot demand a heavyweight PR qualification anymore.
    assert "full_ci" not in gate and "full-ci" not in gate
    for name in ("codeql", "atlas_fullworld", "rust_linux", "rust_windows", "node_boot", "server_seam"):
        assert not re.search(r"^  " + name + r":$", gate, re.MULTILINE), name
        assert "needs." + name + ".result" not in block, name
    assert accepts(dict.fromkeys(fast_rust, "skipped") | {
        "RUST_REQUIRED": "false", "WINDOWS_REQUIRED": "false",
        "RUST_CLIENT_UI_REQUIRED": "", "RUST_CLIENT_UI": "skipped",
        "RUST_FAST_BUILD_REQUIRED": "", "RUST_FAST_BUILD": "skipped",
    })
    assert not accepts({"RUST_REQUIRED": "false", "WINDOWS_REQUIRED": "true"})
    for flag in ("RUST_REQUIRED", "WINDOWS_REQUIRED"):
        for value in ("", "maybe"):
            assert not accepts({flag: value}), (flag, value)
    for name in mandatory + fast_rust:
        for result in ("failure", "cancelled", "skipped", ""):
            assert not accepts({name: result}), (name, result)
    for flag in ("true", "", "maybe"):
        for result in ("skipped", "cancelled", "failure"):
            assert not accepts({"WORLD_BUNDLE": result, "WORLD_BUNDLE_REQUIRED": flag}), (flag, result)
    assert accepts({"WORLD_BUNDLE": "skipped", "WORLD_BUNDLE_REQUIRED": "false"})
    assert not accepts({"WORLD_BUNDLE": "failure", "WORLD_BUNDLE_REQUIRED": "false"})
    print("Aggregate PASS: only fast PR lanes, required failures/cancellations/skips and invalid routing fail closed")


def test_server_qualification(module):
    def required(*paths, previous=None):
        files = [{"filename": path} for path in paths]
        if previous is not None:
            files[0]["previous_filename"] = previous
        return module.server_qualification_required(files, len(files))

    for path in (
        "apps/game-server/src/gameplay_transport/resume.rs",
        "crates/gameplay/dispatch/src/gameplay_transport/resume.rs",
        "apps/game-server/src/durability/fresh_admission.rs",
        "apps/game-server/src/foundation/protocol.rs",
        "apps/game-server/src/node/serve.rs",
        "apps/game-server/src/main.rs",
        "apps/game-server/src/content/activation.rs",
        "apps/game-server/src/content/project/native_entry.rs",
        "apps/game-server/src/content/project/native_entry_room.json",
        "apps/game-server/src/content/project/v2.rs",
        "apps/game-server/src/content/project/v2/creature.rs",
        "crates/gameplay/content/src/content/activation.rs",
        "crates/gameplay/content/src/content/project/native_entry.rs",
        "crates/gameplay/content/src/content/project/native_entry_room.json",
        "crates/gameplay/content/src/content/project/v2.rs",
        "crates/gameplay/content/src/content/project/v2/creature.rs",
        "crates/gameplay/content/Cargo.toml",
        "crates/gameplay/durability/src/durability/fresh_admission.rs",
        "crates/gameplay/foundation/src/foundation/protocol.rs",
        "apps/game-server/migrations/0009_character_progression.sql",
        "apps/game-server/Cargo.toml",
        "crates/foundation/src/lib.rs",
        "crates/protocol-oteryn/src/lib.rs",
        "crates/simulation-determinism/src/lib.rs",
        "crates/foundation/Cargo.toml",
        "crates/protocol-oteryn/Cargo.toml",
        "crates/simulation-determinism/Cargo.toml",
        "crates/gameplay/weather/src/lib.rs",
        "crates/gameplay/source-critical-baseline/src/lib.rs",
        "crates/gameplay/character-recovery-fence/src/lib.rs",
        "crates/gameplay/admission-evidence/src/lib.rs",
        "Cargo.lock",
        "vendor/tokio-1.53.1/src/lib.rs",
        "tools/qualification/node_boot/run.sh",
        "tools/qualification/wp5_s3a/compose.yml",
        ".github/workflows/merge-gate.yml",
    ):
        assert required(path) is True, path
    for path in (
        "apps/game-server/src/combat.rs",
        "apps/game-server/src/ability/mod.rs",
        "apps/game-server/src/ai/mod.rs",
        "apps/game-server/src/interaction/mod.rs",
        "apps/game-server/src/content/cw2_b1_import.rs",
        "apps/game-server/src/content/reference_playable.rs",
        "apps/game-server/src/combat/mod.rs",
        "crates/gameplay/content/src/content/cw2_b1_import.rs",
        "crates/gameplay/content/src/content/reference_playable.rs",
        "crates/gameplay/combat/src/ability/mod.rs",
        "crates/gameplay/combat/src/combat/mod.rs",
        "crates/gameplay/monster-ai/src/ai/mod.rs",
        "crates/gameplay/social/src/interaction/mod.rs",
        "apps/game-server/tests/durability_postgres.rs",
        "apps/game-server/examples/materialize_content_world_project_v2.rs",
        "apps/client/src/main.rs",
        "docs/architecture/FND-04B_RECONNECT_RECOVERY_CONTINUITY_CONTRACT.md",
        "tools/content/quests.py",
        "crates/input-platform/src/lib.rs",
    ):
        assert required(path) is False, path
    assert required("docs/a.md", "apps/game-server/src/ai/mod.rs") is False
    assert required("docs/a.md", previous="apps/game-server/src/durability/mod.rs") is True
    # Both sides of a rename and removals can change the shipped dependency.
    for crate in ("foundation", "protocol-oteryn", "simulation-determinism"):
        path = f"crates/{crate}/src/lib.rs"
        assert required("docs/removed.md", previous=path) is True, path
        assert required(path, previous="docs/added.md") is True, path
        assert module.server_qualification_required([
            {"filename": path, "status": "removed"},
        ], 1) is True, path
        assert required("docs/a.md", path) is True, path
    # Fail closed on incomplete or malformed enumeration.
    assert module.server_qualification_required([], 0) is True
    assert module.server_qualification_required([{"filename": "docs/a.md"}], 2) is True
    assert module.server_qualification_required([{"filename": "docs/a.md"}], 1, complete=False) is True
    assert module.server_qualification_required([{"filename": "../x"}], 1) is True
    assert module.server_qualification_required(["docs/a.md"], 1) is True
    print("Server qualification PASS: boot/transport/durability paths select it, unrelated paths skip, malformed input fails closed")


def test_world_bundle(module):
    def required(*paths, previous=None):
        files = [{"filename": path} for path in paths]
        if previous is not None:
            files[0]["previous_filename"] = previous
        return module.world_bundle_required(files, len(files))

    for path in (
        "content/world/project.json",
        "content/world/pins/oteryn.json",
        "content/world/pins/oteryn.ruleset.json",
        "content/houses/houses-00000-00000.json",
        "content/creatures/definitions/creatures-00000-00000.json",
        "content/items/definitions/items-00000-00000.json",
        "tools/world-bundle-compiler/src/main.rs",
        "crates/world-bundle/src/bundle.rs",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
    ):
        assert required(path) is True, path
        assert required("docs/removed.md", previous=path) is True, path
        assert required("docs/a.md", path) is True, path
    for path in (
        "docs/architecture/a.md",
        "vendor/tokio-1.53.1/src/lib.rs",
        "content/creatures/spawns/a.json",
        "content/items/other/a.json",
        "apps/game-server/src/main.rs",
        "crates/world-bundle-extra/src/lib.rs",
        "tools/world-bundle-compiler-extra/a.rs",
        "apps/game-server/Cargo.toml",
        ".github/workflows/merge-gate.yml",
    ):
        assert required(path) is False, path
    assert required("docs/a.md", previous="docs/b.md") is False
    # Fail closed on incomplete or malformed enumeration.
    assert module.world_bundle_required([], 0) is True
    assert module.world_bundle_required([{"filename": "docs/a.md"}], 2) is True
    assert module.world_bundle_required([{"filename": "docs/a.md"}], 1, complete=False) is True
    assert module.world_bundle_required([{"filename": "../x"}], 1) is True
    assert module.world_bundle_required([{"filename": "docs/a.md", "previous_filename": "../x"}], 1) is True
    assert module.world_bundle_required(["docs/a.md"], 1) is True
    # The compiler lists the same inputs for its inputs_digest.
    source = (ROOT / "tools/world-bundle-compiler/src/main.rs").read_text(encoding="utf-8")
    listed = re.search(r"const INPUT_PATHS: &\[&str\] = &\[(.*?)\];", source, re.S)
    assert listed, "INPUT_PATHS missing"
    rust = set(re.findall(r'"([^"]+)"', listed.group(1)))
    python = set(module.WORLD_BUNDLE_INPUT_FILES) | set(module.WORLD_BUNDLE_INPUT_PREFIXES)
    assert rust == python, (rust ^ python)
    print("World bundle PASS: each compiler input selects the lane, a docs-only change skips, malformed input fails closed")


def test_cli_fallback(module):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        invalid = root / "metadata.json"
        invalid.write_text("{}", encoding="utf-8")
        output = root / "output"
        result = subprocess.run(
            [sys.executable, str(MODULE), str(invalid)],
            env=dict(os.environ, GITHUB_OUTPUT=str(output), EXPECTED_HEAD="0" * 40),
            capture_output=True,
            text=True,
            check=False,
        )
        assert result.returncode == 0, result
        wire = output.read_text(encoding="utf-8")
        assert "rust=true\n" in wire and "windows=true\n" in wire, wire
        assert "routing_health=degraded\n" in wire, wire
        assert "server_qualification=true\n" in wire, wire
        assert "world_bundle=true\n" in wire, wire
    print("CLI fallback PASS: malformed classifier inputs remain conservative FULL")


def test_repository_tool_dependencies(module):
    path = "tools/repository/test_validate_game_atlas_semantic_search_triggers.py"
    result = classify(module, [path])
    assert not result["rust"] and not result["windows"], result
    for consumer in (module.CONTROL_CONSUMER, "oteryn-client"):
        result = classify(module, [path], consumers={path: {consumer}})
        assert result["rust"] and result["windows"], result
    result = classify(module, [path], consumers={path: {module.SERVER}})
    assert result["rust"] and not result["windows"], result
    for control in (
        "classify_pr_test_lanes.py", "apply_github_settings.py",
        "validate_repository_policy.py", "validate_repository_policy_core.py",
        "validate_pr_gate_pg_sim.py", "validate_pr_routing_contract.py",
        "test_validate_pr_gate_pg_sim.py", "test_validate_merge_group_pg_sim.py",
        "test_classify_pr_test_lanes.py", "test_classify_post_merge_lanes.py",
        "test_classify_content_routing.py", "future_unknown_controller.py",
    ):
        result = classify(module, ["tools/repository/" + control])
        assert result["rust"] and result["windows"], (control, result)
    result = module.classify([{"filename": path}], 1, fixture(), candidate_modes_verified=False)
    assert result["rust"] and result["windows"], result
    print("Repository tool dependencies PASS: auxiliary case, consumer promotion, security and unknown FULL")


def test_directory_reference_left_boundary(module):
    """Prose naming a directory is not a consumer (#3243, #3236, #3211, #3197, #3192,
    #3177, #3143); quoted, `/`-joined and exact-file references still are."""
    prose = b'"source": "no pinned spawn chance in content or docs/reference"\n'
    assert module.directory_reference_occurrences(prose, "docs/reference") == [], prose
    for content in (b'"docs/reference"', b"'docs/reference'", b'"/../../docs/reference/"', b"docs/reference\n"):
        assert module.directory_reference_occurrences(content, "docs/reference"), content

    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        metadata = fixture()
        metadata_root = PurePosixPath(metadata["workspace_root"])
        for package in metadata["packages"]:
            relative = PurePosixPath(package["manifest_path"]).relative_to(metadata_root)
            manifest = root.joinpath(*relative.parts)
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text("[package]\n", encoding="utf-8")
        files = {
            # tools/world-bundle-compiler/held-boss-chances.json:12
            "crates/foundation/held-boss-chances.json":
                '{"source": "BOSS-SPAWN-1 owner decision 2026-11-05; no pinned spawn chance in content or docs/reference"}\n',
            # apps/game-server/src/node/serve/bundle_npcs.rs:799
            "apps/game-server/src/bundle_npcs.rs":
                'const E: &str = include_str!(concat!(\n    env!("CARGO_MANIFEST_DIR"),\n'
                '    "/../../docs/reference/content-prep/season-20261107/seasonal-calendar-source.json"\n));\n',
            # crates/gameplay/content/src/content/character_progression_content/tests.rs:138
            "crates/foundation/src/tests.rs":
                'const T: &[u8] = include_bytes!(\n'
                '    "../../../../../../docs/reference/experience-table-20261005/evidence.json"\n);\n',
            "apps/client/src/lib.rs": 'fn d() { let _ = std::fs::read_dir("/../../docs/reference/quoted"); }\n',
        }
        changed = (
            "docs/reference/content-prep/season-20261107/seasonal-calendar-source.json",
            "docs/reference/experience-table-20261005/evidence.json",
            "docs/reference/parity/damage.md",
            "docs/reference/global-test-server/batch-summary.json",
            "docs/reference/quoted/data.json",
        )
        for path, text in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text(text, encoding="utf-8")
        for path in changed:
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_text("{}\n", encoding="utf-8")
        workflows = root / ".github/workflows"
        workflows.mkdir(parents=True, exist_ok=True)
        for name in ("merge-gate.yml", "merge-group-gate.yml", "rust.yml"):
            (workflows / name).write_text("name: control\n", encoding="utf-8")
        git(root, "add", ".")
        git(root, "commit", "-qm", "fixture")
        sha = git(root, "rev-parse", "HEAD")
        old_cwd = os.getcwd()
        os.chdir(root)
        try:
            found = module.candidate_reference_consumers(metadata, sha, list(changed))
        finally:
            os.chdir(old_cwd)
    assert found["docs/reference/parity/damage.md"] == set(), found
    assert found["docs/reference/global-test-server/batch-summary.json"] == set(), found
    assert found[changed[0]] == {module.SERVER}, found
    assert found[changed[1]] == {"oteryn-foundation"}, found
    assert found["docs/reference/quoted/data.json"] == {"oteryn-client"}, found
    print("Directory reference left boundary PASS: prose ignored; quoted, joined and exact-file consumers kept")


def test_client_only_pg_scope(module):
    metadata = fixture()
    for suffix in ("dispatch", "durability"):
        name = "oteryn-gameplay-" + suffix
        metadata["workspace_members"].append(name)
        metadata["packages"].append({
            "name": name, "id": name, "dependencies": [],
            "manifest_path": f"/repo/crates/gameplay/{suffix}/Cargo.toml",
        })

    client_parts = ("play", "kit", "character", "cyclopedia", "hud", "items", "options", "trade")
    for part in client_parts:
        name = "oteryn-client-" + part
        metadata["workspace_members"].append(name)
        metadata["packages"].insert(0, {
            "name": name, "id": name, "dependencies": [],
            "manifest_path": f"/repo/crates/client-{part}/Cargo.toml",
        })
        next(package for package in metadata["packages"] if package["name"] == "oteryn-client")[
            "dependencies"].append({"name": name, "path": f"/repo/crates/client-{part}"})

    def needs_pg(*paths):
        return module.classify(
            [{"filename": path, "status": "modified"} for path in paths],
            len(paths), metadata, candidate_modes_verified=True,
            reference_consumers={path: set() for path in paths},
        ).get("postgres", True)

    client = "apps/client/src/about.rs"
    assert not needs_pg(client)
    for part in client_parts:
        assert not needs_pg(f"crates/client-{part}/src/lib.rs"), part
        assert needs_pg(f"crates/client-{part}/Cargo.toml"), part
    assert needs_pg(client, "apps/game-server/src/lib.rs")
    assert needs_pg("apps/client/Cargo.toml")
    assert needs_pg("apps/client/src/migrations/schema.rs")
    assert needs_pg("apps/client/src/world.json")
    # A new optional/build/dev dependency of a PG owner must widen coverage.
    metadata["packages"][-1]["dependencies"].append({
        "name": "oteryn-client", "kind": "dev", "path": "/repo/apps/client",
    })
    assert needs_pg(client)


def main() -> int:
    module = load_module()
    test_hosted_rust_edit_receipt()
    test_metadata_events()
    test_repository_tool_dependencies(module)
    test_routing_matrix(module)
    test_client_only_pg_scope(module)
    test_exact_candidate_reference_scan(module)
    test_directory_reference_left_boundary(module)
    test_workflow_routing(module)
    test_documentation_fast_path(module)
    test_candidate_modes(module)
    test_pr_audit_blob_rotation()
    test_large_pr_fallback(module)
    test_scope_file_count_drift(module)
    test_scope_count_drift(module)
    test_scope_identity_drift()
    test_scope_event_base_binding()
    test_scope_invalid_file_counts()
    test_scope_stable_small_pr()
    test_aggregate()
    test_server_qualification(module)
    test_world_bundle(module)
    test_cli_fallback(module)
    print("Exact-candidate PR routing regressions PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
