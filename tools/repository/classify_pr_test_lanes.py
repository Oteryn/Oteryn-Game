#!/usr/bin/env python3
"""Select product CI lanes from the exact candidate tree.

Cargo metadata owns package dependency closure. Reviewed non-Cargo roots are
auxiliary unless the exact candidate's product/build sources reference them.
Unknown roots and canonical routing/build controls remain conservative FULL
inputs. This avoids historical snapshot repins while keeping real non-Cargo
product inputs attached to their consuming packages.
"""
from __future__ import annotations

import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]

SERVER = "oteryn-game-server"
WINDOWS = {"oteryn-client", "oteryn-synthetic-client-harness", "oteryn-simulation-determinism"}
CONTROL_CONSUMER = "__canonical_routing_control__"
REQUIRED = {
    SERVER: "apps/game-server",
    "oteryn-client": "apps/client",
    "oteryn-synthetic-client-harness": "tools/synthetic-client-harness",
    "oteryn-simulation-determinism": "crates/simulation-determinism",
}
BUILD_INPUTS = {
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "rustfmt.toml",
    "deny.toml", "workspace-boundaries.toml", ".gitattributes", ".gitmodules",
}
CANONICAL_CONTROL_PATHS = {
    ".github/workflows/merge-gate.yml",
    ".github/workflows/merge-group-gate.yml",
    ".github/workflows/rust-fast-archive.yml",
    ".github/workflows/rust.yml",
}
MERGE_AUTHORITY_AUDIT_PATH = ".github/workflows/merge-authority-audit.yml"
# Workflows that build or test product code for a gate without being named by a
# canonical workflow (reusable-workflow callees, the PostgreSQL harness and the
# node boot). They stay FULL like the canonical workflows, and the merge authority
# audit stays FULL unless it is a pin-only rotation; every other workflow is routed
# by its exact-candidate consumers.
GATE_WORKFLOW_PATHS = frozenset({
    ".github/workflows/integration-shards-dispatch.yml",
    ".github/workflows/gameplay-server-seam.yml",
    ".github/workflows/node-boot-build.yml",
    ".github/workflows/node-boot-qualification.yml",
    ".github/workflows/postgres-test-partitions.yml",
    ".github/workflows/pr-postgres-harness.yml",
})
# Explicit tool roles. New/unreviewed repository tools remain FULL until classified.
REPOSITORY_CONTROL_TOOLS = frozenset({
    "tools/repository/" + name for name in (
        "classify_pr_test_lanes.py", "apply_github_settings.py",
        "validate_repository_policy.py", "validate_repository_policy_core.py",
        "validate_pr_gate_pg_sim.py", "validate_pr_routing_contract.py",
        "test_validate_pr_gate_pg_sim.py", "test_validate_merge_group_pg_sim.py",
        "test_classify_pr_test_lanes.py", "test_classify_post_merge_lanes.py",
        "test_classify_content_routing.py",
    )
})
REPOSITORY_AUXILIARY_TOOLS = frozenset({
    "tools/repository/test_validate_game_atlas_semantic_search_triggers.py",
})
ROUTING_ONLY_CONTROL_DIRECTORY_PREDICATES = {
    # The trusted-base verifier sparse-checks out the base workflows as data.
    (".github/workflows/merge-gate.yml", ".github/workflows"):
        b".github/workflows\n            tools/repository",
    # The merge queue pins and calls exactly node-boot-build.yml, which is FULL itself.
    (".github/workflows/merge-group-gate.yml", ".github/workflows"):
        b".github/workflows/node-boot-build.yml",
    (".github/workflows/merge-group-gate.yml", "docs/architecture"):
        b"path.startswith('docs/architecture/')",
}
ATLAS_FULLWORLD_PATHS = {
    "tools/game-atlas-fullworld-source/producer.py",
    "tools/game-atlas-fullworld-source/self_test.py",
}
ATLAS_INTENTIONALLY_FULL_PATHS = {
    "tools/game-atlas-fullworld-source/README.md",
    "tools/game-atlas-fullworld-source/animated.py",
    "tools/game-atlas-fullworld-source/animated_self_test.py",
}
ATLAS_INTENTIONALLY_FULL_PREFIXES = (
    "tools/game-atlas-appearances/",
    "tools/game-atlas-outfit-spatial/",
    "tools/game-atlas-creature-gameplay/",
    "tools/game-atlas-creatures/",
    "tools/game-atlas-profile-spike/",
    "tools/game-atlas-semantic-search/",
    "tools/game-atlas-thais-fixture/",
)
# Physical server qualifications (node boot and Server Seam against the real
# Platform) exercise the shipped game server's boot, admission, transport,
# durability and reconnect paths. They run only when a change can reach those
# paths; unrelated gameplay, content authoring and test-only changes skip them.
SERVER_QUALIFICATION_PREFIXES = (
    "apps/game-server/src/",
    "apps/game-server/migrations/",
    # Direct local production dependencies in apps/game-server/Cargo.toml can
    # change boot, wire validation and simulation without touching the app.
    "crates/foundation/",
    "crates/protocol-oteryn/",
    "crates/simulation-determinism/",
    # Gameplay crates carved out of apps/game-server/src keep the routing they had there.
    "crates/gameplay/",
    "tools/qualification/",
    "vendor/",
)
SERVER_QUALIFICATION_FILES = {
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "apps/game-server/Cargo.toml",
    "apps/game-server/build.rs",
    ".github/workflows/merge-gate.yml",
}
SERVER_QUALIFICATION_EXCLUDED_PREFIXES = (
    "apps/game-server/src/ability/",
    "apps/game-server/src/ai/",
    "apps/game-server/src/interaction/",
    "apps/game-server/src/content/",
    # The Content module carved into the gameplay content crate keeps its routing.
    "crates/gameplay/content/src/content/",
    # The item promotion and CW2 import modules carved into content-promotion keep it too.
    "crates/gameplay/content-promotion/src/content/",
    # The ability, AI and interaction modules carved into the L3 gameplay crates keep theirs.
    "crates/gameplay/combat/src/ability/",
    "crates/gameplay/monster-ai/src/ai/",
    "crates/gameplay/social/src/interaction/",
)
SERVER_QUALIFICATION_EXCLUDED_FILES = {
    "apps/game-server/src/combat.rs",
    "apps/game-server/src/combat/mod.rs",
    "crates/gameplay/combat/src/combat/mod.rs",
}
# The native entry room and its activation are the Content the qualifications serve.
SERVER_QUALIFICATION_CONTENT = (
    "apps/game-server/src/content/mod.rs",
    "apps/game-server/src/content/activation.rs",
    "apps/game-server/src/content/digest.rs",
    "apps/game-server/src/content/model.rs",
    "apps/game-server/src/content/production.rs",
    "apps/game-server/src/content/project.rs",
    "apps/game-server/src/content/static_cell_engine.rs",
    "apps/game-server/src/content/reference_static_cell.rs",
    "apps/game-server/src/content/project/native_entry",
    # The native entry room parses and validates through the WorldProject/v2 model.
    "apps/game-server/src/content/project/v2",
    # The same Content at its carved gameplay content crate path.
    "crates/gameplay/content/src/content/mod.rs",
    "crates/gameplay/content/src/content/activation.rs",
    "crates/gameplay/content/src/content/digest.rs",
    "crates/gameplay/content/src/content/model.rs",
    "crates/gameplay/content/src/content/production.rs",
    "crates/gameplay/content/src/content/project.rs",
    "crates/gameplay/content/src/content/static_cell_engine.rs",
    "crates/gameplay/content/src/content/reference_static_cell.rs",
    "crates/gameplay/content/src/content/project/native_entry",
    "crates/gameplay/content/src/content/project/v2",
)
DEGRADED_ROUTING_REASONS = {
    "classifier-input-failure",
    "classifier-or-metadata-failure",
    "incomplete-enumeration",
    "invalid-file-record",
    "missing-rename-source",
    "invalid-rename-source",
    "unverified-or-special-candidate-modes",
    "unverified-reference-consumers",
}
UNMODELLED_ROUTING_REASONS = {
    "mixed-or-unowned-surface",
    "unmodelled-input",
}
# Content-only PRs can defer the fast Rust lanes. Integration tests use the
# product routing decision before this deferral. Main repeats qualification
# after merge on the composed tree.
CONTENT_DEFERRAL_PREFIX = "content/"
CONTENT_DEFERRED_REASON = "content-consumers-deferred-to-merge-queue"
CONTENT_DEFERRABLE_REASONS = frozenset({
    "server-only-exact-consumer-closure",
    "windows-consumer-affected",
    "mixed-or-unowned-surface",
})


def full(reason: str, surface: str = "unknown") -> dict:
    return dict(rust=True, windows=True, surface=surface, reason=reason)


def routing_health(result: dict) -> str:
    reason = result.get("reason")
    if reason in DEGRADED_ROUTING_REASONS:
        return "degraded"
    if reason in UNMODELLED_ROUTING_REASONS:
        return "unmodelled"
    return "modelled"


def valid_path(value) -> bool:
    return (
        isinstance(value, str)
        and bool(value)
        and not any(c in value for c in "\x00\n\r\\")
        and not value.startswith("/")
        and ".." not in value.split("/")
        and str(PurePosixPath(value)) == value
    )


def neutral(path: str) -> bool:
    if PurePosixPath(path).name in {"AGENTS.md", "AGENTS.override.md"} or path.startswith("docs/migration/"):
        return False
    return path in {"README.md", "CHANGELOG.md", "CONTRIBUTING.md"} or (
        path.startswith("docs/") and path.endswith(".md")
    )


def documentation_path(path: str) -> bool:
    """Prose documentation: Markdown under docs/ or a root project document.

    Agent instructions, migration controls and evidence data are excluded.
    """
    return neutral(path) and not path.startswith("docs/agents/evidence/")


def agent_governance(path: str) -> bool:
    if PurePosixPath(path).name in {"AGENTS.md", "AGENTS.override.md"}:
        return True
    if path.startswith("tools/agents/"):
        return True
    return path.startswith("docs/agents/") and not path.startswith("docs/agents/evidence/")


def deferrable_content_path(path: str) -> bool:
    name = PurePosixPath(path).name
    return (
        path.startswith(CONTENT_DEFERRAL_PREFIX)
        and not name.endswith(".rs")
        and name not in BUILD_INPUTS | {"build.rs"}
        and not canonical_control(path)
    )


def canonical_control(path: str) -> bool:
    return (
        path in CANONICAL_CONTROL_PATHS
        or path in GATE_WORKFLOW_PATHS
        or path.startswith(".github/actions/")
        or path in REPOSITORY_CONTROL_TOOLS
        or (path.startswith("tools/repository/") and path not in REPOSITORY_AUXILIARY_TOOLS)
        or path.startswith("docs/migration/")
    )


def atlas_fullworld_path(path: str) -> bool:
    return path in ATLAS_FULLWORLD_PATHS


def atlas_path_disposition(path: str) -> str | None:
    if path in ATLAS_FULLWORLD_PATHS:
        return "atlas-fullworld"
    if path in ATLAS_INTENTIONALLY_FULL_PATHS or path.startswith(ATLAS_INTENTIONALLY_FULL_PREFIXES):
        return "full"
    return None


def atlas_fullworld_required(files, changed_count, complete=True) -> bool:
    """Select the bounded Atlas producer lane, failing closed on malformed evidence."""
    try:
        if complete is not True or type(changed_count) is not int or not isinstance(files, list) or len(files) != changed_count or not files:
            return True
        for item in files:
            if not isinstance(item, dict):
                return True
            path = item.get("filename")
            previous = item.get("previous_filename")
            if not valid_path(path):
                return True
            if atlas_fullworld_path(path):
                return True
            if previous is not None:
                if not valid_path(previous):
                    return True
                if atlas_fullworld_path(previous):
                    return True
        return False
    except (TypeError, ValueError, AttributeError):
        return True


def graph(metadata: dict):
    workspace = PurePosixPath(metadata["workspace_root"])
    if not workspace.is_absolute():
        raise ValueError("relative workspace")
    packages = metadata["packages"]
    members = metadata["workspace_members"]
    if not isinstance(packages, list) or not isinstance(members, list) or not packages or len(set(members)) != len(members):
        raise ValueError("invalid workspace")
    roots, ids = {}, set()
    for package in packages:
        name, ident = package["name"], package["id"]
        manifest = PurePosixPath(package["manifest_path"])
        root = str(manifest.parent.relative_to(workspace))
        if not isinstance(name, str) or not name or name in roots or ident in ids or manifest.name != "Cargo.toml" or not valid_path(root) or root == ".":
            raise ValueError("ambiguous package")
        roots[name] = root
        ids.add(ident)
    if ids != set(members) or any(roots.get(name) != root for name, root in REQUIRED.items()):
        raise ValueError("unresolved workspace roots")
    if len(set(roots.values())) != len(roots) or any(a != b and a.startswith(b + "/") for a in roots.values() for b in roots.values()):
        raise ValueError("overlapping package roots")
    by_path = {str(workspace / path): name for name, path in roots.items()}
    reverse = {name: set() for name in roots}
    for package in packages:
        dependencies = package["dependencies"]
        if not isinstance(dependencies, list):
            raise ValueError("invalid dependencies")
        for dependency in dependencies:
            if not isinstance(dependency.get("name"), str) or dependency.get("kind") not in {None, "dev", "build"}:
                raise ValueError("unknown dependency")
            path = dependency.get("path")
            if path is not None:
                if path not in by_path:
                    raise ValueError("unresolved local dependency")
                # Deliberately union optional, dev/build and every target condition.
                reverse[by_path[path]].add(package["name"])
    return roots, reverse



def package_owner(roots: dict[str, str], path: str) -> str | None:
    owners = [name for name, root in roots.items() if path == root or path.startswith(root + "/")]
    if len(owners) > 1:
        raise ValueError("overlapping package ownership")
    return owners[0] if owners else None


def auxiliary_path(roots: dict[str, str], path: str) -> bool:
    if package_owner(roots, path) is not None:
        return False
    if canonical_control(path):
        return False
    if path.startswith("tools/game-atlas-"):
        return False
    if (
        # deploy/ holds operator deployment scripts and templates: auxiliary unless the
        # exact candidate's product/build sources reference them.
        path.startswith((
            "docs/", ".github/", "tools/", "content/", "imports/", "deploy/", ".claude/", ".agents/",
        ))
        or PurePosixPath(path).name in {
            "AGENTS.md", "AGENTS.override.md", "README.md", "CHANGELOG.md",
            "CONTRIBUTING.md", "SECURITY.md", "LICENSE", "LICENSE-ASSETS.md",
            "TRADEMARKS.md", ".editorconfig", ".gitignore",
        }
    ):
        return True
    return False


def routing_surface(roots: dict[str, str], path: str) -> str:
    if canonical_control(path) or path.startswith(".cargo/") or PurePosixPath(path).name in BUILD_INPUTS | {"build.rs"}:
        return "control"
    disposition = atlas_path_disposition(path)
    if disposition is not None:
        return "atlas"
    if package_owner(roots, path) is not None:
        return "product"
    if auxiliary_path(roots, path):
        return "auxiliary"
    return "unknown"


def file_reference_patterns(path: str) -> tuple[str, ...]:
    """Return the repository-rooted literal for an exact file consumer.

    Basename and short-suffix matching conflates unrelated auxiliary files such
    as authoring samples named ``manifest.json`` with product-owned files that
    happen to use the same conventional name. References that cross from a
    Cargo package into an auxiliary top-level root retain this repository path
    after any leading ``../`` components, so the rooted literal is sufficient.
    """
    return (path,)


def directory_reference_patterns(path: str) -> tuple[str, ...]:
    """Return non-top-level ancestor paths that may be consumed as directories."""
    parts = PurePosixPath(path).parts[:-1]
    patterns = {
        "/".join(parts[:length])
        for length in range(2, len(parts) + 1)
    }
    return tuple(sorted(patterns, key=lambda value: (-len(value), value)))


def directory_reference_occurrences(
    content: bytes,
    pattern: str,
    *,
    include_descendants: bool = False,
) -> list[int]:
    """Return precise package literals or every raw canonical-workflow occurrence."""
    needle = pattern.encode("utf-8")
    start = 0
    matches: list[int] = []
    while True:
        index = content.find(needle, start)
        if index < 0:
            return matches
        if include_descendants:
            # Canonical workflow routing is fail-closed: any additional raw
            # occurrence outside the explicitly audited predicate can represent
            # a shell path, glob, dynamic selector, action input or future syntax.
            matches.append(index)
            start = index + 1
            continue
        end = index + len(needle)
        tail = content[end:]
        bounded = (
            not tail
            or tail[:1] in {b'"', b"'", b" ", b"\t", b"\r", b"\n"}
            or (
                tail[:1] == b"/"
                and (
                    len(tail) == 1
                    or tail[1:2] in {b'"', b"'", b" ", b"\t", b"\r", b"\n"}
                )
            )
        )
        # A package literal starts at a quote, a `/` join or the start of the file; prose
        # that merely names a directory ("... content or docs/reference") is not a consumer.
        if bounded and (index == 0 or content[index - 1:index] in {b'"', b"'", b"/"}):
            matches.append(index)
        start = index + 1


def standalone_directory_reference(
    content: bytes,
    pattern: str,
    *,
    include_descendants: bool = False,
) -> bool:
    """Require a bounded directory literal, with conservative workflow descendants."""
    return bool(
        directory_reference_occurrences(
            content,
            pattern,
            include_descendants=include_descendants,
        )
    )


def quoted_directory_reference(content: bytes, pattern: str) -> bool:
    """Require a directory literal that ends a quoted string, not prose."""
    needle = pattern.encode("utf-8")
    start = 0
    while True:
        index = content.find(needle, start)
        if index < 0:
            return False
        tail = content[index + len(needle):]
        if tail[:1] == b"/":
            tail = tail[1:]
        if tail[:1] in {b'"', b"'"}:
            return True
        start = index + 1


def workflow_directory_reference_is_routing_only(
    consumer_path: str,
    content: bytes,
    pattern: str,
) -> bool:
    """Accept only an explicitly audited canonical routing-only predicate."""
    literal = ROUTING_ONLY_CONTROL_DIRECTORY_PREDICATES.get((consumer_path, pattern))
    if literal is None:
        return False
    occurrences = directory_reference_occurrences(
        content,
        pattern,
        include_descendants=True,
    )
    if not occurrences:
        return False

    allowed_indices: set[int] = set()
    start = 0
    needle = pattern.encode("utf-8")
    while True:
        predicate_index = content.find(literal, start)
        if predicate_index < 0:
            break
        path_index = content.find(needle, predicate_index, predicate_index + len(literal))
        if path_index < 0:
            return False
        allowed_indices.add(path_index)
        start = predicate_index + 1

    if consumer_path == ".github/workflows/merge-gate.yml" and pattern == ".github/workflows":
        # These complete lines name fixed workflows rather than consuming the
        # directory. Exact-file references remain consumers in the caller.
        fixed_workflow_lines = (
            b"uses: ./.github/workflows/integration-shards-dispatch.yml",
            b"uses: ./.github/workflows/rust-fast-archive.yml",
            b"|| contains(needs.scope.outputs.file_records, "
            b"'.github/workflows/native-entry-room-qualification.yml')",
            b"|| contains(needs.scope.outputs.file_records, "
            b"'.github/workflows/rust-fast-archive.yml')",
        )
        offset = 0
        for line in content.splitlines(keepends=True):
            if line.strip() in fixed_workflow_lines:
                allowed_indices.add(offset + line.index(needle))
            offset += len(line)

    return bool(allowed_indices) and set(occurrences) == allowed_indices


def consumer_pathspecs(roots: dict[str, str]) -> list[str]:
    """Scan Cargo packages plus canonical workflows that select product CI."""
    return sorted(set(roots.values())) + sorted(CANONICAL_CONTROL_PATHS)


def candidate_reference_consumers(
    metadata: dict,
    sha: str,
    paths: list[str],
) -> dict[str, set[str]]:
    """Map changed non-Cargo files to exact-candidate product/control consumers.

    Candidate content is read as data only. Cargo-package matching keeps
    bounded parent-directory literals, while canonical workflow matching treats
    any raw directory occurrence as conservative consumer evidence except an
    explicitly audited routing-only predicate. False positives only allocate
    broader lanes; malformed or unavailable evidence fails closed.
    """
    if re.fullmatch(r"[0-9a-f]{40}", sha or "") is None:
        raise ValueError("invalid candidate SHA")
    roots, _ = graph(metadata)
    unique = sorted(set(paths))
    if not unique or any(not valid_path(path) for path in unique):
        raise ValueError("invalid candidate reference path")
    reverse_files: dict[str, set[str]] = {}
    reverse_directories: dict[str, set[str]] = {}
    for path in unique:
        for value in file_reference_patterns(path):
            reverse_files.setdefault(value, set()).add(path)
        for value in directory_reference_patterns(path):
            reverse_directories.setdefault(value, set()).add(path)

    command = ["git", "grep", "-l", "-z", "-F"]
    for pattern in sorted(set(reverse_files) | set(reverse_directories)):
        command.extend(["-e", pattern])
    command.extend([sha, "--", *consumer_pathspecs(roots)])
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    if result.returncode not in {0, 1}:
        raise ValueError("candidate reference scan failed")
    raw_matches = [item for item in result.stdout.split(b"\0") if item]
    consumers: dict[str, set[str]] = {path: set() for path in unique}
    prefix = f"{sha}:"
    for raw in raw_matches:
        rendered = raw.decode("utf-8")
        if not rendered.startswith(prefix):
            raise ValueError("candidate reference scan returned an unbound path")
        consumer_path = rendered[len(prefix):]
        if not valid_path(consumer_path):
            raise ValueError("invalid consumer path")
        content = subprocess.check_output(["git", "show", f"{sha}:{consumer_path}"])
        owner = package_owner(roots, consumer_path)
        control = consumer_path in CANONICAL_CONTROL_PATHS
        if owner is None and not control:
            continue
        selected: set[str] = set()
        for pattern, targets in reverse_files.items():
            if pattern.encode("utf-8") in content:
                selected.update(targets)
        # Directory references stay conservative for both package and workflow
        # consumers. Only explicitly audited canonical routing-only predicates
        # may be omitted; every other directory predicate/reference remains FULL.
        for pattern, targets in reverse_directories.items():
            if not standalone_directory_reference(
                content,
                pattern,
                include_descendants=control,
            ):
                continue
            if (
                control
                and workflow_directory_reference_is_routing_only(
                    consumer_path,
                    content,
                    pattern,
                )
            ):
                continue
            # A package names a documentation directory only through a quoted
            # literal; doc-comment prose citing that directory is not a consumer.
            if not control and not quoted_directory_reference(content, pattern):
                targets = {target for target in targets if not documentation_path(target)}
            selected.update(targets)
        for target in selected:
            consumers[target].add(owner if owner is not None else CONTROL_CONSUMER)
    return consumers


def expand_reverse_closure(affected: set[str], reverse: dict[str, set[str]]) -> set[str]:
    pending = list(affected)
    while pending:
        for consumer in reverse[pending.pop()] - affected:
            affected.add(consumer)
            pending.append(consumer)
    return affected


def auxiliary_result(paths: list[str]) -> dict:
    governance = any(agent_governance(path) for path in paths)
    docs = any(neutral(path) for path in paths)
    workflows = any(path.startswith(".github/") for path in paths)
    if governance and not docs and not workflows:
        surface = "agent-governance"
    elif docs and not governance and not workflows:
        surface = "docs"
    else:
        surface = "auxiliary"
    return dict(rust=False, windows=False, surface=surface, reason="unconsumed-auxiliary-inputs")


def candidate_modes_safe(sha: str) -> bool:
    if re.fullmatch(r"[0-9a-f]{40}", sha) is None:
        return False
    rows = subprocess.check_output(["git", "ls-tree", "-r", "-z", sha]).split(b"\0")
    entries = [row for row in rows if row]
    return bool(entries) and all(row.split(b"\t", 1)[0].split()[0] in {b"100644", b"100755"} for row in entries)


def git_diff_records(before: str, after: str) -> list[dict]:
    """Enumerate the complete immutable tree delta for two exact commits."""
    if any(re.fullmatch(r"[0-9a-f]{40}", sha or "") is None for sha in (before, after)) or before == after:
        raise ValueError("invalid-or-empty-git-range")
    raw = subprocess.check_output(
        ["git", "diff", "--no-ext-diff", "--no-textconv", "--find-renames",
         "--name-status", "-z", before, after, "--"]
    )
    if not raw or not raw.endswith(b"\0"):
        raise ValueError("empty-or-incomplete-git-diff")
    fields = raw[:-1].split(b"\0")
    files = []
    index = 0
    while index < len(fields):
        code = fields[index]
        index += 1
        if code in {b"A", b"M", b"D"}:
            if index >= len(fields):
                raise ValueError("malformed-git-diff")
            status = {b"A": "added", b"M": "modified", b"D": "removed"}[code]
            files.append({"filename": fields[index].decode("utf-8"), "status": status})
            index += 1
            continue
        if code[:1] in {b"R", b"C"} and code[1:].isdigit():
            if index + 1 >= len(fields):
                raise ValueError("malformed-git-diff")
            previous = fields[index].decode("utf-8")
            current = fields[index + 1].decode("utf-8")
            files.append({
                "filename": current,
                "status": "renamed" if code.startswith(b"R") else "copied",
                "previous_filename": previous,
            })
            index += 2
            continue
        raise ValueError("unsupported-git-diff-status")
    return files


def pr_file_records() -> tuple[list[dict], int, bool]:
    """Use transported records when complete, otherwise recover from exact Git trees."""
    completeness = os.environ["ENUMERATION_COMPLETE"]
    if completeness == "true":
        files = json.loads(os.environ["CHANGED_FILE_RECORDS"])
        return files, int(os.environ["CHANGED_FILE_COUNT"]), True
    if completeness != "false":
        raise ValueError("invalid-enumeration-state")
    count_text = os.environ["CHANGED_FILE_COUNT"]
    if re.fullmatch(r"[1-9][0-9]*", count_text) is None:
        raise ValueError("invalid-transported-file-count")
    expected_head = os.environ["EXPECTED_HEAD"].strip().lower()
    base = subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip().lower()
    files = git_diff_records(base, expected_head)
    return files, len(files), True


def exact_git_object(revision: str, kind: bytes) -> bytes:
    response = subprocess.check_output(
        ["git", "--no-replace-objects", "cat-file", "--batch"],
        input=revision.encode("ascii") + b"\n",
    )
    header, _, payload = response.partition(b"\n")
    _, actual_kind, size = header.split()
    if actual_kind != kind or len(payload) != int(size) + 1 or not payload.endswith(b"\n"):
        raise ValueError("invalid-git-object")
    return payload[:-1]


def audit_tree_entry(tree: str, name: bytes, mode: bytes) -> tuple[str, tuple[bytes, bytes]]:
    """Return the unique entry's object ID and the tree bytes around that ID."""
    raw = exact_git_object(tree, b"tree")
    matches = []
    offset = 0
    while offset < len(raw):
        separator = raw.index(b"\0", offset)
        entry_mode, entry_name = raw[offset:separator].split(b" ", 1)
        oid_start = separator + 1
        offset = oid_start + 20  # Raw SHA-1 object IDs occupy exactly 20 bytes.
        if offset > len(raw):
            raise ValueError("incomplete-git-tree-entry")
        if entry_name == name:
            if entry_mode != mode:
                raise ValueError("unexpected-audit-tree-mode")
            matches.append(oid_start)
    [oid_start] = matches
    oid_end = oid_start + 20
    return raw[oid_start:oid_end].hex(), (raw[:oid_start], raw[oid_end:])


def merge_authority_audit_pin_only(head: str) -> bool:
    """Prove the exact PR tree differs from the protected checkout only in the pin."""
    try:
        # The lane job verifies HEAD against the protected base SHA before running
        # this entry point. Compare roots directly, including paths absent from a PR diff.
        before, after = "HEAD^{tree}", f"{head}^{{tree}}"
        components = MERGE_AUTHORITY_AUDIT_PATH.encode("ascii").split(b"/")
        for name, mode in zip(components, (b"40000", b"40000", b"100644"), strict=True):
            before, base_tree = audit_tree_entry(before, name, mode)
            after, candidate_tree = audit_tree_entry(after, name, mode)
            if base_tree != candidate_tree or before == after:
                return False

        base = exact_git_object(before, b"blob")
        candidate = exact_git_object(after, b"blob")
        for name in (b"EXPECTED_MERGE_GROUP_GATE_BLOB", b"EXPECTED_MERGE_GATE_BLOB"):
            # An extra mention could make an otherwise well-formed assignment ambiguous.
            if base.replace(b"os.environ['" + name + b"']", b"", 1).count(name) != 1:
                continue
            assignment = re.search(rb'(?m)^      ' + name + rb': "([0-9a-f]{40})"$', base)
            if assignment is None:
                continue
            start, end = assignment.span(1)
            new_pin = candidate[start:end]
            if (
                new_pin != assignment[1]
                and re.fullmatch(rb"[0-9a-f]{40}", new_pin) is not None
                and candidate == base[:start] + new_pin + base[end:]
            ):
                return True
        return False
    except (OSError, ValueError, subprocess.SubprocessError):
        return False


def classify(
    files,
    changed_count,
    metadata,
    complete=True,
    *,
    candidate_modes_verified=False,
    candidate_sha=None,
    reference_consumers=None,
    defer_content_consumers=False,
    report_doc_packages=False,
) -> dict:
    try:
        if candidate_modes_verified is not True:
            return full("unverified-or-special-candidate-modes")
        if (
            complete is not True
            or type(changed_count) is not int
            or not isinstance(files, list)
            or len(files) != changed_count
            or not files
        ):
            return full("incomplete-enumeration")

        roots, reverse = graph(metadata)
        records: list[tuple[str, str, str | None]] = []
        paths: list[str] = []
        filenames: set[str] = set()
        added_surfaces: set[str] = set()
        removed_surfaces: set[str] = set()

        for item in files:
            if not isinstance(item, dict):
                return full("invalid-file-record")
            path = item.get("filename")
            status = item.get("status")
            previous = item.get("previous_filename")
            if (
                not valid_path(path)
                or path in filenames
                or status not in {
                    "added", "modified", "removed", "renamed",
                    "copied", "changed", "unchanged",
                }
            ):
                return full("invalid-file-record")
            filenames.add(path)
            if status == "renamed" and not previous:
                return full("missing-rename-source")
            if previous is not None and not valid_path(previous):
                return full("invalid-rename-source")

            current_surface = routing_surface(roots, path)
            if status == "added":
                added_surfaces.add(current_surface)
            elif status == "removed":
                removed_surfaces.add(current_surface)
            if previous is not None:
                previous_surface = routing_surface(roots, previous)
                if current_surface != previous_surface:
                    return full("cross-surface-rename")
                paths.append(previous)
            paths.append(path)
            records.append((path, status, previous))

        if added_surfaces and removed_surfaces and any(
            added != removed for added in added_surfaces for removed in removed_surfaces
        ):
            return full("possible-cross-surface-rename")

        for path in paths:
            if path.startswith(".cargo/") or PurePosixPath(path).name in BUILD_INPUTS | {"build.rs"}:
                return full("explicit-build-or-dependency-input", "dependencies-build")
            if canonical_control(path):
                return full("explicit-build-or-control-input", "control-plane")
            if path == MERGE_AUTHORITY_AUDIT_PATH:
                # FULL, narrowed afterwards only for an exact pin rotation.
                return full("canonical-control-consumer-affected", "control-plane")
            if atlas_path_disposition(path) == "full":
                return full("explicit-atlas-non-cargo-full", "atlas")

        scan_paths = sorted(set(paths))
        if reference_consumers is None:
            reference_consumers = {path: set() for path in scan_paths}
            auxiliary_scan_paths = [
                path
                for path in scan_paths
                if package_owner(roots, path) is None
                and atlas_path_disposition(path) is None
            ]
            if auxiliary_scan_paths:
                if re.fullmatch(r"[0-9a-f]{40}", candidate_sha or "") is None:
                    return full("unverified-reference-consumers")
                reference_consumers.update(
                    candidate_reference_consumers(metadata, candidate_sha, auxiliary_scan_paths)
                )
        if (
            not isinstance(reference_consumers, dict)
            or any(path not in reference_consumers for path in scan_paths)
        ):
            return full("unverified-reference-consumers")

        affected: set[str] = set()
        auxiliary: list[str] = []
        unknown: list[str] = []
        deferred: list[str] = []
        atlas_fullworld = False

        for path in scan_paths:
            disposition = atlas_path_disposition(path)
            if disposition == "atlas-fullworld":
                atlas_fullworld = True
                continue

            owner = package_owner(roots, path)
            if owner is not None:
                affected.add(owner)
            elif auxiliary_path(roots, path):
                auxiliary.append(path)
            else:
                unknown.append(path)

            consumers = reference_consumers.get(path)
            if not isinstance(consumers, (set, list, tuple)):
                return full("unverified-reference-consumers")
            if (
                defer_content_consumers is True
                and consumers
                and owner is None
                and deferrable_content_path(path)
                and CONTROL_CONSUMER not in consumers
                and all(consumer in roots for consumer in consumers)
            ):
                deferred.append(path)
                continue
            for consumer in consumers:
                if consumer == CONTROL_CONSUMER:
                    return full("canonical-control-consumer-affected", "control-plane")
                if consumer not in roots:
                    return full("unverified-reference-consumers")
                affected.add(consumer)

        unresolved = [
            path for path in unknown
            if not reference_consumers.get(path)
        ]
        if unresolved:
            return full("unmodelled-input")

        expand_reverse_closure(affected, reverse)
        # Only a positive, modelled decision below can export this PR-only proof.
        # Moves/deletions, mixed inputs and an incomplete transport stay conservative.
        doc_packages = {}
        if (report_doc_packages and affected and all(documentation_path(path) for path in paths)
                and all(status in {"added", "modified"} and previous is None
                        for _, status, previous in records)):
            doc_packages["doc_packages"] = sorted(affected)

        if affected & WINDOWS:
            surface = (
                "simulation" if "oteryn-simulation-determinism" in affected
                else "shared" if SERVER in affected
                else "client"
            )
            result = full("windows-consumer-affected", surface) | doc_packages
            # Only client product sources with a known Cargo graph can omit
            # the server PG suite. Fixtures, manifests and mixed diffs stay full.
            pg_owners = {SERVER, "oteryn-gameplay-dispatch", "oteryn-gameplay-durability"}
            if (surface == "client" and pg_owners <= roots.keys() and affected.isdisjoint(pg_owners)
                    and all(re.fullmatch(r"(?:apps/client|crates/client-(?:ui|ui-bevy|runtime|play|kit|character|cyclopedia|hud|items|options|trade))/src/.+\.rs", path)
                            and "migrations" not in PurePosixPath(path).parts for path in paths)):
                result["postgres"] = False
            return result

        if affected:
            if affected != {SERVER}:
                return full("mixed-or-unowned-surface")
            material = scan_paths
            surface = "durability" if any(
                any(token in path for token in ("/durability/", "/migrations/", "postgres", "reconnect"))
                for path in material
            ) else "server"
            reason = "server-only-exact-consumer-closure"
            if atlas_fullworld:
                reason += "-plus-atlas-fullworld"
            return dict(rust=True, windows=False, surface=surface, reason=reason) | doc_packages

        if atlas_fullworld:
            return dict(
                rust=False,
                windows=False,
                surface="atlas-fullworld",
                reason="audited-atlas-fullworld-source",
            )

        if auxiliary and len(auxiliary) == len(scan_paths):
            if deferred:
                return dict(
                    rust=False,
                    windows=False,
                    surface="content",
                    reason=CONTENT_DEFERRED_REASON,
                )
            return auxiliary_result(auxiliary)

        return full("mixed-or-unowned-surface")
    except (
        OSError,
        KeyError,
        TypeError,
        ValueError,
        AttributeError,
        subprocess.SubprocessError,
        UnicodeError,
    ):
        return full("classifier-input-failure")


def server_qualification_path(path: str) -> bool:
    if path in SERVER_QUALIFICATION_FILES:
        return True
    if path.startswith(SERVER_QUALIFICATION_CONTENT):
        return True
    if path in SERVER_QUALIFICATION_EXCLUDED_FILES or path.startswith(SERVER_QUALIFICATION_EXCLUDED_PREFIXES):
        return False
    return path.startswith(SERVER_QUALIFICATION_PREFIXES)


def server_qualification_required(files, changed_count, complete=True) -> bool:
    """Select the physical server qualification lanes, failing closed on malformed evidence."""
    try:
        if complete is not True or type(changed_count) is not int or not isinstance(files, list) or len(files) != changed_count or not files:
            return True
        for item in files:
            if not isinstance(item, dict):
                return True
            for key in ("filename", "previous_filename"):
                path = item.get(key)
                if path is None and key == "previous_filename":
                    continue
                if not valid_path(path) or server_qualification_path(path):
                    return True
        return False
    except (TypeError, ValueError, AttributeError):
        return True


# WORLD-BUNDLE-CI-1: the compiler inputs of the World Bundle (ARCH-WORLD-CONTENT-SERVE-1 §1.2).
# `tools/world-bundle-compiler/src/main.rs` lists the same paths (`INPUT_PATHS`) for the
# `inputs_digest`; `test_classify_pr_test_lanes.py` keeps the two equal. `vendor/` is excluded.
WORLD_BUNDLE_INPUT_FILES = frozenset({
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
    "tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json",
    "content/encounters/world-changes/layers.json",
    "content/encounters/world-changes/runtime.json",
})
WORLD_BUNDLE_INPUT_PREFIXES = (
    "content/world/",
    "content/cyclopedia/",
    "content/assets/files/",
    "imports/cipsoft-staticdata/map/subareas/",
    "content/houses/",
    "content/creatures/definitions/",
    "content/items/definitions/",
    "content/npcs/definitions/",
    "content/dialogues/definitions/",
    "content/services/",
    "tools/world-bundle-compiler/",
    "crates/world-bundle/",
    ".cargo/",
)


def world_bundle_path(path: str) -> bool:
    return path in WORLD_BUNDLE_INPUT_FILES or path.startswith(WORLD_BUNDLE_INPUT_PREFIXES)


def world_bundle_required(files, changed_count, complete=True) -> bool:
    """Select the World Bundle lane, failing closed on malformed evidence."""
    try:
        if complete is not True or type(changed_count) is not int or not isinstance(files, list) or len(files) != changed_count or not files:
            return True
        for item in files:
            if not isinstance(item, dict):
                return True
            for key in ("filename", "previous_filename"):
                path = item.get(key)
                if path is None and key == "previous_filename":
                    continue
                if not valid_path(path) or world_bundle_path(path):
                    return True
        return False
    except (TypeError, ValueError, AttributeError):
        return True


def classify_post_merge(event, metadata) -> dict:
    """Apply the same exact-candidate routing semantics to protected-main pushes."""
    try:
        if (
            os.environ.get("GITHUB_EVENT_NAME") != "push"
            or os.environ.get("GITHUB_REF") != "refs/heads/main"
            or os.environ.get("GITHUB_REF_PROTECTED") != "true"
            or os.environ.get("GITHUB_REPOSITORY") != "Oteryn/Oteryn-Game"
            or event["repository"]["full_name"] != "Oteryn/Oteryn-Game"
            or event["ref"] != "refs/heads/main"
            or any(event[key] is not False for key in ("forced", "created", "deleted"))
        ):
            return full("not-a-normal-protected-main-push")
        before, after = event["before"], event["after"]
        if any(
            not isinstance(sha, str)
            or re.fullmatch(r"[0-9a-f]{40}", sha) is None
            or sha == "0" * 40
            for sha in (before, after)
        ):
            return full("invalid-push-range")
        if before == after or after != os.environ.get("GITHUB_SHA"):
            return full("push-identity-mismatch")
        actual = subprocess.check_output(["git", "rev-parse", "HEAD"]).decode().strip()
        if (
            actual != after
            or subprocess.check_output(["git", "rev-parse", "--is-shallow-repository"]).strip() != b"false"
        ):
            return full("unverified-or-incomplete-protected-checkout")
        subprocess.check_output(["git", "merge-base", "--is-ancestor", before, after], stderr=subprocess.PIPE)
        files = git_diff_records(before, after)
        return classify(
            files,
            len(files),
            metadata,
            candidate_modes_verified=candidate_modes_safe(after),
            candidate_sha=after,
        )
    except (
        OSError,
        ValueError,
        KeyError,
        IndexError,
        TypeError,
        AttributeError,
        subprocess.SubprocessError,
    ):
        return full("post-merge-input-or-git-failure")


def main() -> int:
    post_merge = False
    integration = True
    atlas_fullworld = True
    server_qualification = True
    world_bundle = True
    try:
        post_merge = sys.argv[1] == "--post-merge"
        metadata = json.loads(
            Path(sys.argv[2] if post_merge else sys.argv[1]).read_text(encoding="utf-8")
        )
        if post_merge:
            result = classify_post_merge(
                json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8")),
                metadata,
            )
        else:
            files, changed_count, complete = pr_file_records()
            atlas_fullworld = atlas_fullworld_required(files, changed_count, complete)
            server_qualification = server_qualification_required(files, changed_count, complete)
            world_bundle = world_bundle_required(files, changed_count, complete)
            expected_head = os.environ["EXPECTED_HEAD"].strip().lower()
            modes_verified = candidate_modes_safe(expected_head)
            result = classify(
                files,
                changed_count,
                metadata,
                complete=complete,
                candidate_modes_verified=modes_verified,
                candidate_sha=expected_head,
                report_doc_packages=(os.environ.get("GITHUB_EVENT_NAME") == "pull_request"
                                     and os.environ.get("ENUMERATION_COMPLETE") == "true"),
            )
            # Only narrow the established FULL decision after its mode and
            # enumeration checks and an independent proof over both Git trees.
            if (
                os.environ.get("GITHUB_EVENT_NAME") == "pull_request"
                and result.get("reason") == "canonical-control-consumer-affected"
                and files == [{"filename": MERGE_AUTHORITY_AUDIT_PATH, "status": "modified"}]
                and merge_authority_audit_pin_only(expected_head)
            ):
                result = dict(
                    rust=False, windows=False, surface="control-plane",
                    reason="merge-authority-audit-pin-only",
                )
            # Runtime directory scans can consume Content without naming each file.
            integration = result["rust"] or any(
                record.get(key, "").startswith(CONTENT_DEFERRAL_PREFIX)
                for record in files for key in ("filename", "previous_filename")
            )
            # Keep pre-merge integration coverage for deferred Content consumers.
            if (
                os.environ.get("GITHUB_EVENT_NAME") == "pull_request"
                and result.get("reason") in CONTENT_DEFERRABLE_REASONS
            ):
                deferred = classify(
                    files,
                    changed_count,
                    metadata,
                    complete=complete,
                    candidate_modes_verified=modes_verified,
                    candidate_sha=expected_head,
                    defer_content_consumers=True,
                )
                if deferred.get("reason") == CONTENT_DEFERRED_REASON:
                    result = deferred
    except (
        OSError,
        ValueError,
        KeyError,
        IndexError,
        TypeError,
        AttributeError,
        subprocess.SubprocessError,
    ):
        result = full("classifier-or-metadata-failure")
        integration = True

    health = routing_health(result)
    print(json.dumps(result | {"routing_health": health}, sort_keys=True))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"rust={str(result['rust']).lower()}\n")
        output.write(f"windows={str(result['windows']).lower()}\n")
        if not post_merge:
            output.write(f"integration={str(integration).lower()}\n")
            output.write(f"atlas_fullworld={str(atlas_fullworld).lower()}\n")
            output.write(f"server_qualification={str(server_qualification).lower()}\n")
            output.write(f"world_bundle={str(world_bundle).lower()}\n")
            output.write(f"surface={result['surface']}\n")
            output.write(f"reason={result['reason']}\n")
            output.write(f"routing_health={health}\n")
            if "doc_packages" in result:
                output.write(f"doc_packages={json.dumps(result['doc_packages'])}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
