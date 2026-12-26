#!/usr/bin/env python3
"""Protected-main regressions for exact-candidate impact routing."""
from __future__ import annotations

import importlib.util
import os
from pathlib import Path
import re
import subprocess
import tempfile
from unittest.mock import patch

MODULE = Path(__file__).with_name("classify_pr_test_lanes.py")
SPEC = importlib.util.spec_from_file_location("post_merge_classifier", MODULE)
assert SPEC is not None and SPEC.loader is not None
lanes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lanes)


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args], text=True).strip()


def metadata(root: Path):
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
        "workspace_root": str(root),
        "workspace_members": list(roots),
        "packages": [
            {
                "id": name,
                "name": name,
                "manifest_path": str(root / path / "Cargo.toml"),
                "dependencies": [
                    {
                        "name": dep,
                        "path": str(root / roots[dep]),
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


def event(before, after):
    return {
        "before": before,
        "after": after,
        "ref": "refs/heads/main",
        "forced": False,
        "created": False,
        "deleted": False,
        "repository": {"full_name": "Oteryn/Oteryn-Game"},
    }


def classify(root, meta, before, after, extra_env=None):
    env = {
        "GITHUB_EVENT_NAME": "push",
        "GITHUB_REF": "refs/heads/main",
        "GITHUB_REF_PROTECTED": "true",
        "GITHUB_SHA": after,
        "GITHUB_REPOSITORY": "Oteryn/Oteryn-Game",
    }
    if extra_env:
        env.update(extra_env)
    old_cwd = os.getcwd()
    os.chdir(root)
    try:
        with patch.dict(os.environ, env, clear=False):
            return lanes.classify_post_merge(event(before, after), meta)
    finally:
        os.chdir(old_cwd)


def commit_change(root: Path, path: str, content: str, message: str):
    target = root / path
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(content, encoding="utf-8")
    git(root, "add", ".")
    git(root, "commit", "-qm", message)
    return git(root, "rev-parse", "HEAD")


def shared_cache_completion_regressions() -> None:
    root = MODULE.parents[2]
    spec = importlib.util.spec_from_file_location(
        "cache_policy_core", MODULE.with_name("validate_repository_policy_core.py")
    )
    assert spec is not None and spec.loader is not None
    core = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(core)
    source = (root / ".github/workflows/rust.yml").read_text(encoding="utf-8")
    linux = core.indented_yaml_mapping_block(source, "linux", 2)
    assert linux is not None
    steps = re.split(r"(?m)^      - name: ", linux)[1:]
    names = [step.splitlines()[0] for step in steps]
    trim = names.index("Bound the Cargo cache and record its source snapshot")
    save = names.index("Save trimmed cache from protected main after compilation")
    for name in (
        "Build workspace", "Check dependencies for pull-request Clippy",
        "Compile workspace tests without executing them",
        "Build synthetic harness and native game-server",
    ):
        assert names.index(name) < trim < save, name
    # The package-scoped dependency graphs for MQ build-smoke, node_boot and server_seam
    # stay warm; running the harness and the smoke stays in MQ on the same SHA.
    package_build = steps[names.index("Build synthetic harness and native game-server")]
    assert "cargo +1.100.1 build --locked -p oteryn-synthetic-client-harness\n" in package_build
    assert "cargo +1.100.1 build --locked -p oteryn-game-server --bin oteryn-game-server\n" in package_build
    assert "cargo +1.100.1 run" not in linux
    assert save == len(steps) - 1
    # Strict Clippy has its own job, so losing its runner cannot lose the finished cache.
    clippy = core.indented_yaml_mapping_block(source, "clippy", 2)
    assert clippy is not None
    assert "cargo +1.100.1 clippy --locked --workspace --all-targets -- -D warnings\n" in clippy
    assert "actions/cache/save@" not in clippy and "continue-on-error" not in clippy
    assert "Strict Clippy\n" not in linux and "clippy" not in re.search(r"(?m)^    needs: .*$", linux).group()
    assert "timeout-minutes: 90\n" in linux
    # Main can stand still for longer than the shared cache store keeps an entry.
    assert "  schedule:\n    - cron: '17 2 */3 * *'\n" in source
    fence = "if: github.ref == 'refs/heads/main' && github.ref_protected\n"
    assert fence in steps[trim] and fence in steps[save]
    assert "python3 tools/repository/normalize_cargo_mtimes.py --record" in steps[trim]
    assert ".oteryn-cache-source-sha" not in linux
    assert "tools/repository/trim_cargo_cache.py --workspace . --target target" in steps[trim]
    assert "--max-bytes 4294967296 --check-only" in steps[trim]
    # Main pushes keep the active warmup and coalesce the pending run into the latest one.
    assert "concurrency:\n  group: rust-protected-main-cache-${{ github.ref }}\n  cancel-in-progress: false\n" in source
    key = re.search(r"(?m)^          key: (.+)$", steps[save]).group(1)
    prefix = key.rsplit("-", 1)[0] + "-"
    # The producer must remain readable by every existing canonical consumer.
    consumers = (
        ("rust.yml", ("clippy", "linux")),
        ("merge-gate.yml", ("rust_fast",)),
        ("merge-group-gate.yml", ("rust_linux", "durability_postgres_build")),
        ("g4-canonical-worldproject-package-seed.yml", ("qualify",)),
    )
    for filename, jobs in consumers:
        text = (root / ".github/workflows" / filename).read_text(encoding="utf-8")
        for job in jobs:
            block = core.indented_yaml_mapping_block(text, job, 2)
            assert block is not None
            assert f"          key: {key}\n" in block, (filename, job)
            assert f"            {prefix}\n" in block, (filename, job)
        if filename != "rust.yml":
            saves = re.findall(r"(?m)^( *)- name: [^\n]*\n(?:\1  [^\n]*\n)*?\1  uses: actions/cache/save@[^\n]*\n((?:\1  [^\n]*\n)*)", text)
            # Only the merge gate's per-pull-request job-result markers and the rust_fast
            # ledger may be saved outside the protected-main producer: tiny files under
            # their own `jobresult-v1-` / `job-result-ledger-v1-` keys that never share a
            # key or path with the Cargo cache.
            if filename == "merge-gate.yml":
                markers = text.count("name: Save job-result marker\n")
                ledgers = text.count("name: Save job-result ledger\n")
                assert text.count("actions/cache/save@") == len(saves) == markers + ledgers, filename
                assert ledgers == 1, filename
                for _indent, body in saves:
                    assert "path: ${{ runner.temp }}/jobresult\n" in body, filename
                    assert ("key: ${{ steps.jr_key.outputs.key }}\n" in body
                            or "key: job-result-ledger-v1-rust_fast-${{ matrix.slug }}-${{ github.run_id }}-${{ github.run_attempt }}\n" in body), filename
                    assert "target/" not in body and ".cargo" not in body, filename
            else:
                assert "actions/cache/save@" not in text, filename
    assert core.validate_post_merge_rust(source) == []
    # Warm only library-test dependencies here; integration executables would be
    # discarded by trimming. Full test execution remains exact-candidate MQ work.
    test_commands = re.findall(r"(?m)^        run: (cargo .+ test .+)$", source)
    assert test_commands == [
        "cargo +1.100.1 test --locked --workspace --exclude oteryn-gameplay-dispatch "
        "--features oteryn-gameplay-quests/test-support --lib --no-run"
    ]
    assert "services:" not in source and "runs-on: windows" not in source
    assert not re.search(r"(?m)^  (durability-postgres|windows):$", source)
    assert "github.ref == 'refs/heads/main' && github.ref_protected" in linux
    # Broadening the writer, executing tests or publishing before compilation
    # must still fail the reviewed workflow pin.
    save_step = "      - name: " + steps[save]
    early_save = source.replace(save_step, "").replace(
        "      - name: Build workspace\n", save_step + "      - name: Build workspace\n"
    )
    for mutation in (
        early_save,
        source.replace(" --no-run", ""),
        source.replace("  cancel-in-progress: false\n", "  cancel-in-progress: true\n"),
        source.replace(fence.strip(), "if: always()"),
        source.replace("      - name: Strict Clippy\n", "      - name: Removed Clippy\n"),
        source.replace("    timeout-minutes: 90\n", "    timeout-minutes: 45\n"),
        source.replace("          key: " + key, "          key: incompatible-cache"),
    ):
        assert mutation != source
        assert core.validate_post_merge_rust(mutation), "unsafe cache mutation accepted"


def main() -> int:
    shared_cache_completion_regressions()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git(root, "init", "-q")
        git(root, "config", "user.email", "ci@example.invalid")
        git(root, "config", "user.name", "CI")
        meta = metadata(root)

        for package in meta["packages"]:
            manifest = Path(package["manifest_path"])
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text("[package]\n", encoding="utf-8")

        server = root / "apps/game-server/src/lib.rs"
        server.parent.mkdir(parents=True, exist_ok=True)
        server.write_text(
            'const EVIDENCE: &[u8] = include_bytes!("../../../docs/runtime/server.json");\n',
            encoding="utf-8",
        )
        client = root / "apps/client/src/lib.rs"
        client.parent.mkdir(parents=True, exist_ok=True)
        client.write_text(
            'const THEME: &str = include_str!("../../../docs/runtime/client.json");\n',
            encoding="utf-8",
        )
        for path in ("docs/runtime/server.json", "docs/runtime/client.json"):
            target = root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("{}\n", encoding="utf-8")

        control = root / ".github/workflows"
        control.mkdir(parents=True, exist_ok=True)
        (control / "merge-gate.yml").write_text("run: python tools/control/helper.py\n", encoding="utf-8")
        (control / "merge-group-gate.yml").write_text("name: merge-group\n", encoding="utf-8")
        (control / "rust.yml").write_text("name: rust\n", encoding="utf-8")
        helper = root / "tools/control/helper.py"
        helper.parent.mkdir(parents=True, exist_ok=True)
        helper.write_text("print('helper')\n", encoding="utf-8")

        git(root, "add", ".")
        git(root, "commit", "-qm", "base")
        base = git(root, "rev-parse", "HEAD")

        # Pure auxiliary changes use no product runtime lanes.
        aux_cases = (
            ("docs/architecture/note.md", "note\n"),
            ("AGENTS.md", "policy\n"),
            (".github/workflows/offline-census.yml", "name: offline\n"),
            ("tools/reference-world-corridor-census/offline.py", "print('offline')\n"),
        )
        for index, (path, value) in enumerate(aux_cases):
            git(root, "checkout", "-q", base)
            head = commit_change(root, path, value, f"aux-{index}")
            result = classify(root, meta, base, head)
            assert result["rust"] is False and result["windows"] is False, (path, result)
            assert result["reason"] == "unconsumed-auxiliary-inputs", (path, result)

        # Real auxiliary inputs inherit the consuming package's lane.
        git(root, "checkout", "-q", base)
        head = commit_change(root, "docs/runtime/server.json", '{"v":1}\n', "server evidence")
        result = classify(root, meta, base, head)
        assert result["rust"] is True and result["windows"] is False, result
        assert result["reason"] == "server-only-exact-consumer-closure", result

        git(root, "checkout", "-q", base)
        head = commit_change(root, "docs/runtime/client.json", '{"v":1}\n', "client evidence")
        result = classify(root, meta, base, head)
        assert result["rust"] is True and result["windows"] is True, result

        # Canonical workflow consumers remain FULL even when the helper is non-Cargo.
        git(root, "checkout", "-q", base)
        head = commit_change(root, "tools/control/helper.py", "print('changed')\n", "control helper")
        result = classify(root, meta, base, head)
        assert result["rust"] is True and result["windows"] is True, result
        assert result["reason"] == "canonical-control-consumer-affected", result

        # Direct package changes still route through Cargo reverse closure.
        git(root, "checkout", "-q", base)
        head = commit_change(root, "apps/game-server/src/lib.rs",
                             server.read_text(encoding="utf-8") + "// server\n", "server source")
        result = classify(root, meta, base, head)
        assert result["rust"] is True and result["windows"] is False, result

        git(root, "checkout", "-q", base)
        head = commit_change(root, "apps/client/src/lib.rs",
                             client.read_text(encoding="utf-8") + "// client\n", "client source")
        result = classify(root, meta, base, head)
        assert result["rust"] is True and result["windows"] is True, result

        # Canonical routing controls and Cargo/build inputs remain FULL.
        for index, (path, value) in enumerate((
            (".github/workflows/rust.yml", "name: rust-changed\n"),
            ("tools/repository/probe.py", "print('control')\n"),
            ("Cargo.lock", "changed\n"),
        )):
            git(root, "checkout", "-q", base)
            head = commit_change(root, path, value, f"control-{index}")
            result = classify(root, meta, base, head)
            assert result["rust"] is True and result["windows"] is True, (path, result)

        # Invalid event/protection identity always fails closed.
        git(root, "checkout", "-q", base)
        head = commit_change(root, "docs/note.md", "note\n", "invalid-event-probe")
        result = classify(root, meta, base, head, {"GITHUB_REF_PROTECTED": "false"})
        assert result["rust"] is True and result["windows"] is True, result
        assert result["reason"] == "not-a-normal-protected-main-push", result

        # Special candidate modes remain conservative FULL.
        if hasattr(os, "symlink"):
            git(root, "checkout", "-q", base)
            os.symlink("docs/runtime/server.json", root / "link.json")
            git(root, "add", ".")
            git(root, "commit", "-qm", "special mode")
            special = git(root, "rev-parse", "HEAD")
            result = classify(root, meta, base, special)
            assert result["rust"] is True and result["windows"] is True, result
            assert result["reason"] == "unverified-or-special-candidate-modes", result

    print("Post-merge exact-candidate routing regressions PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
