#!/usr/bin/env python3
"""Regenerate every derived content file and resolve merge conflicts in them.

After `git merge origin/main` stops on conflicts, run:

    python3 tools/content-migration/regenerate_content.py --resolve

Every file below is derived from committed inputs, so a conflict in it is never a decision: take
either side, regenerate, and the result is exact. A conflict in any other path stops the script,
because that one needs a person. So does a conflict in a file the steps rewrite but that also
holds hand-maintained rows (`imports/**`, `content/interactions/index.json`): taking one side
would drop the other side's rows.

Steps: the legacy WorldProject package (content/world, from the materializer), the Rust
inventory pins in content_world_project_repository.rs, the content tree (world_project_v2_to_tree),
the Charm, Proficiency, RewardClaim and StarterKit registrations, then the validators. The script never
commits; review `git status` and commit the merge yourself.

Use `--resolve --no-stage` for a worker that must leave the Git index untouched.
This requires a conflict-free worktree; it refreshes the bundle pins without staging.

With `--resolve` it finally runs `world-bundle-compiler pin-refresh` on the staged merge, so the
World pins (`content/world/pins/<slug>.json` and `.identity.json`) and the preproduction
manifest's `[world_bundle]` table follow the merged inputs; a pin conflict is derived too, unless
the two sides moved the reviewed `entry_start` differently.

`content/spells.manifest.json` is one canonical JSON line whose entries pin the bytes of the
files they name, and no step below rewrites it, so taking one side would drop the other side's
pins. It is merged key by key against the merge base instead, and every `{path, sha256}` entry
is re-hashed from the merged file it names. Both sides changing one key differently (other than
its digest) needs a person.

Scope: the command regenerates only the content tree, `content/world` and the Rust package pins.
It does not regenerate other Item-derived artifacts (the weapon proficiency sample, the TibiaWiki
snapshot re-key and promotion packet, the pins in `item_stats_promotion.rs`, the Crystal binding
output); where a `--check` exists it runs it, and a failure there needs a manual regeneration.
The native catalogue source budgets and World/NPC cohort fixtures are refreshed from the
normal canonical package by refresh_source_cohort_extent. The NPC service model count pins
are captured from the final production catalogue by refresh_npc_service_counts.py.
Other derived count pins require their corresponding source authoring tool.
Thaian completion always runs the native WorldProject writer before source measurement and pins;
its standalone entry point and the G4 fresh-output comparison use that same completed producer.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

from item_tree_index import item_index_fields

ROOT = Path(__file__).resolve().parents[2]
WORLD = ROOT / "content/world"
PIN_PATH = "apps/game-server/tests/content_world_project_repository.rs"
PIN_TEST = ROOT / PIN_PATH
CLIENT_WORLD = "crates/client-assets/src/world.rs"
WORLD_BASE_CAPTURE = "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
NOMADS_WINDOW = "docs/reference/content-prep/qmech/nomads-land-window.json"
NOMADS_WINDOW_REPORTS = (
    ("docs/reference/content-prep/SRVWLD-M02.md", "Region SHA256"),
    (
        "docs/reference/content-prep/engnpc2-m02/nomads-window.md",
        "Current region SHA-256",
    ),
)

REGISTRY = (
    "content/project.json",
    "content/manifest.json",
    "content/content.lock.json",
)
# Written by the authoring tools but not listed in the content manifest.
EXTRA_DERIVED = (
    "content/dialogues/quest-rules-supplemental/q115-kilmaresh-investigation.json",
    "content/encounters/bosses/kilmaresh-urmahlullu.json",
    "content/encounters/world-changes/nomads-camps.json",
    "content/world/placements/index.json",
    "content/world/spawns/held-bosses.json",
    "content/world/spawns/index.json",
    "content/world/terrain/index.json",
    "content/world/terrain/terrain-08751-08793.json",
    "content/world/terrain/terrain-08794-08845.json",
    "content/world/terrain/terrain-08846-08885.json",
    "content/interactions/index.json",
    "content/quests/grizzly-boss-rooms.json",
    "content/quests/last-creep-native.json",
    "tools/world-bundle-compiler/scoped-spawn-ground.json",
    WORLD_BASE_CAPTURE,
    "tools/content-schema/native-gameplay/prey-model-results.json",
    "tools/content-schema/native-gameplay/questpc8-equipment-custody-census.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/index.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/npc/authored68-npc-links.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/npc/quest-npc-dialogue-links.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/recipes/supplementary-index.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/rewards/chosen-reward-item-candidates.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/rewards/perquest-352.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/rewards/requirement-choices.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/rewards/reward-holds.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/rewards/reward-only-105.json",
    "tools/content-schema/quest-authoring/samples/binding_packets/source/crosswalk.json",
    "tools/content-schema/quest-authoring/samples/rollout/quest-rollout.json",
    "tools/content-schema/quest-authoring/samples/server-completion/collect-claim-candidates.json",
    "tools/content-schema/quest-authoring/samples/server-completion/reward-only-completion/candidates.json",
    "tools/content-schema/quest-authoring/samples/server-completion/use-trigger-candidates.json",
)
WORLD_LAYER_OUTPUTS = (
    ":(glob)content/world/placements/region-*.b3",
    ":(glob)content/world/spawns/spawns-*.json",
)
# The final world and quest producers refresh these records or their source digests.
# Keep them out of the conflict inventory: a digest refresh cannot rebuild conflicting rows.
WORLD_FINAL_OUTPUTS = {
    "content/quests/missions/quest-state.json",
    "content/quests/native-death-bindings/qmech-m24-targuna-herald.json",
    "content/quests/questpc7-world-callbacks.json",
    "content/world/areas/islands/index.json",
    "content/world/placements/authored-kilmaresh.json",
    "content/world/placements/authored-questpc7-smith.json",
    "content/world/placements/authored-questpc7.json",
    "content/world/placements/index.json",
    "content/world/transitions/index.json",
    "tools/content-schema/world-authoring/samples/islands-capture-v1.json",
    "tools/content-schema/world-authoring/samples/source-capture-v1.json",
    "tools/content-schema/quest-authoring/samples/server-completion/explore-area-candidates.json",
    *(
        f"tools/content-schema/quest-authoring/samples/donor-source/{path}"
        for path in (
            "components248/crosswalk.json",
            "components248/dialogue.json.gz",
            "components248/summary.json",
            "coverage.json",
            "npc-dependencies.json",
            "npc-index.json",
            "npc.json.gz",
        )
    ),
}
WORLD_FINAL_SHARD = re.compile(
    r"content/world/(?:transitions/teleports|npc-placements/placements)-[0-9]{5}-[0-9]{5}\.json"
)
# Rewritten by the steps below but holding hand-maintained rows: the TibiaWiki import-only
# sources and batches (read back by world_project_v2_to_tree), hand-captured import records, and
# the hand-written fields of the interactions index. A conflict here needs a person.
HAND_MAINTAINED_PREFIXES = ("imports/",)
HAND_MAINTAINED = (
    "content/interactions/index.json",
    "content/world/terrain/index.json",
    CLIENT_WORLD,
)
# World pins and their identity files (`<slug>.ruleset.json` is hand-written), rewritten by
# `world-bundle-compiler pin-refresh` from the staged inputs; the manifest follows the pin.
WORLD_PINS = "content/world/pins/"
PREPROD_MANIFEST = "deploy/synology-game/preprod-topology.toml"
# Merged key by key with its digests re-hashed; see the module docstring.
SPELLS_MANIFEST = "content/spells.manifest.json"

AUTHORING_TOOLS = (
    "tools/content-schema/world-authoring/questl2_chest_bindings.py",
    "tools/content-migration/qengine_equipment_audit.py",
    "tools/content-migration/raid_catalogue.py",
    "tools/content-schema/craft-authoring/craft_authoring.py",
    "tools/content-schema/quest-authoring/questpc3_collectors.py",
    "tools/content-schema/imbuement-authoring/imbuement_content.py",
    "tools/content-schema/charm-authoring/charm_authoring.py",
    "tools/content-schema/proficiency-authoring/proficiency_authoring.py",
    "tools/content-schema/reward-claim-authoring/reward_claim_authoring.py",
    "tools/content-schema/encounters/kilmaresh_activity.py",
    "tools/content-schema/quest-authoring/kilmaresh_investigation.py",
    "tools/content-schema/quest-authoring/first_dragon_activity.py",
    "tools/content-schema/starter-kit-authoring/starter_kit_authoring.py",
    "tools/content-migration/qengine_equipment_audit.py",
)

NOMADS_CAMPS_GENERATOR = "tools/content-schema/world-authoring/build_nomads_camps.py"

CHECKS = (
    ["python3", "tools/content-schema/world-object-authoring/activity_static.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/crystal_traversal.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/quest_door_bindings.py", "--apply", "--check"],
    ["python3", "tools/content-migration/build_floor_catalogue.py", "--check"],
    ["python3", "tools/content-migration/build_ladder_catalogue.py", "--check"],
    ["python3", NOMADS_CAMPS_GENERATOR, "--check"],
    ["python3", "tools/content-migration/regional_npc_prices.py", "--check"],
    [
        "python3",
        "tools/content-schema/world-authoring/fathers_burden_containers.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-authoring/classic_quest_placements.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-authoring/convert_world_metadata.py",
        "--classic-quest-overlay",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/classic_quest_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/quest-authoring/questpc3_native_entries.py",
        "content",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-authoring/quest_access_bindings.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/spawn_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-authoring/scoped_spawn_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/spawn_map_ground.py",
        "--check",
    ],
    ["python3", "tools/content-schema/world-object-authoring/crystal_delta_ground.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/last_creep_arena.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/drift_watch_warrens.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/drift_watch_quarry.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/test_banner_survey_room.py"],
    ["python3", "tools/content-schema/world-authoring/quest_key_door_bindings.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/qh_jimmy_stub.py", "--check"],
    ["python3", "tools/content-schema/world-authoring/spirit_will_pickups.py", "--check"],
    ["python3", "tools/content-schema/world-object-authoring/crystal_ground.py", "--check"],
    ["python3", "tools/content-schema/world-object-authoring/crystal_npc_ground.py", "--check"],
    ["python3", "tools/world-bundle-compiler/convert_spawns.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/inquisition_wards.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/last_creep_native.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/ice_islands_ritual.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/native_scene_callbacks.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/targuna_arrival.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/too_hot_finale.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/qengine_access.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/measuring_tibia_rules.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/cartography_101.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/qengine_rewards.py", "--check"],
    [
        "python3",
        "tools/content-migration/refresh_season_creature_inventory.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-authoring/quest_chest_bindings.py",
        "--apply",
        "--check",
    ],
    ["python3", "tools/content-migration/refresh_equipment_profile_pin.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/arena_completion.py", "--check"],
    ["python3", "tools/content-schema/quest-authoring/grizzly_rooms.py", "--check"],
    ["python3", "tools/content-schema/world-object-authoring/alawar_static.py", "--check"],
    [
        "python3",
        "tools/content-schema/world-object-authoring/blood_vestibule_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/cradle_arena_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/quest_transform_ground.py",
        "--check",
    ],
    [
        "python3",
        "tools/content-schema/world-object-authoring/feroxa_static.py",
        "--check",
    ],
    ["python3", "tools/content-schema/world-object-authoring/crystal_spawn_ground.py", "--check"],
    ["python3", "tools/content-migration/reward_bag_catalogue.py", "--check"],
    ["python3", "tools/content-schema/npc-authoring/convert_placements.py", "--check"],
    [
        "python3",
        "tools/content-schema/quest-authoring/quest_batch4.py",
        "--available",
        "--check",
    ],
    ["python3", "tools/content-migration/ordinary_corpse_profiles.py", "--check"],
    ["python3", "tools/content-migration/prey_difficulty.py", "--check"],
    ["python3", "tools/content-migration/test_prey_difficulty.py"],
    [
        "python3",
        "tools/content-schema/store-authoring/build_runtime_catalogue.py",
        "--check",
    ],
    ["python3", "tools/content-migration/imbuement_catalogue.py", "--check"],
    ["python3", "tools/content-migration/register_spell_families.py", "--check"],
    ["python3", "tools/content-migration/test_import_spell_families.py"],
    ["python3", "tools/content-migration/validate_world_project_v2_to_tree.py"],
    ["python3", "tools/content-migration/test_world_project_v2_to_tree.py"],
    ["python3", "tools/content-schema/validate_materialized_game_tree.py"],
    ["python3", "tools/content-schema/test_materialized_authored_props.py"],
    ["python3", "tools/content-census/item_key_references.py"],
    ["python3", "tools/world-bundle-compiler/convert_spawns.py", "--check"],
    *(["python3", tool, "content", "--check"] for tool in AUTHORING_TOOLS),
    ["python3", "tools/content-schema/item-authoring/test_engine_items.py"],
    [
        "python3",
        "tools/content-schema/item-authoring/item_weapon_proficiency.py",
        "--check",
    ],
    ["python3", "tools/content-census/g4_item_crystal_binding_generator.py", "--check"],
    [
        "cargo",
        "test",
        "--locked",
        "-q",
        "-p",
        "oteryn-game-server",
        "--test",
        "content_world_project_repository",
    ],
)


def run(command: list[str]) -> None:
    print("+", " ".join(command), flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def refresh_starter_attack_profiles(*, defer_item_tree=False) -> None:
    run(["python3", "tools/content-schema/native-gameplay/build_newhaven_starter_profiles.py"])
    command = ["python3", "tools/content-migration/ranged_item_profiles.py"]
    if defer_item_tree:
        command.append("--report-only")
    run(command)


def refresh_world_metadata() -> None:
    """Recount final overlays using the already committed, hash-pinned XML."""
    donor = ROOT / "tools/content-schema/quest-authoring/samples/donor-source"
    declaration = json.loads((donor / "corpus-input.json").read_bytes())
    archive = donor / declaration["path"]
    if hashlib.sha256(archive.read_bytes()).hexdigest() != declaration["sha256"]:
        raise SystemExit("World metadata source archive digest differs")
    summary = json.loads(
        (
            ROOT / "tools/content-schema/world-authoring/samples/world-base-capture-v1.json"
        ).read_bytes()
    )
    expected = next(
        row["sha256"] for row in summary["source"]["files"] if row["path"] == "data/items/items.xml"
    )
    with tarfile.open(archive, "r:gz") as stream:
        manifest_raw = stream.extractfile("corpus-manifest.json").read()
        if hashlib.sha256(manifest_raw).hexdigest() != declaration["manifest_sha256"]:
            raise SystemExit("World metadata source manifest digest differs")
        rows = [
            row
            for row in json.loads(manifest_raw)["files"]
            if row["source"] == "crystal-summer" and row["path"] == "data/items/items.xml"
        ]
        if len(rows) != 1 or rows[0]["sha256"] != expected:
            raise SystemExit("World metadata requires the exact qualified source XML")
        xml = stream.extractfile(rows[0]["cache_path"]).read()
    if hashlib.sha256(xml).hexdigest() != expected:
        raise SystemExit("World metadata source XML digest differs")
    with tempfile.TemporaryDirectory() as directory:
        source = Path(directory)
        path = source / "data/items/items.xml"
        path.parent.mkdir(parents=True)
        path.write_bytes(xml)
        run(
            [
                "python3",
                "tools/content-schema/world-authoring/refresh_palette_capture.py",
                "--items-xml",
                str(path),
                "--summary",
            ]
        )
        run(
            [
                "python3",
                "tools/content-schema/world-authoring/convert_appearance_only_ids.py",
                "--crystal-root",
                str(source),
            ]
        )
    for name in ("convert_islands.py", "convert_world_record.py"):
        run(["python3", "tools/content-schema/world-authoring/" + name])


def quest_donor_feedback_inputs() -> dict[str, str]:
    """Verify the donor evidence already pinned by the current Quest tree."""
    index = json.loads((ROOT / "content/quests/definitions/index.json").read_bytes())
    sources = index.get("authoring_sources")
    if not isinstance(sources, list):
        raise TypeError("Quest donor feedback source inventory is missing")
    prefix = "tools/content-schema/quest-authoring/samples/donor-source/"
    inputs = {}
    for descriptor in sources:
        if not isinstance(descriptor, dict) or not isinstance(descriptor.get("path"), str):
            raise ValueError("Quest donor feedback source descriptor is invalid")
        relative = descriptor["path"]
        if not relative.startswith(prefix):
            continue
        path = Path(relative)
        digest = descriptor.get("sha256")
        if (
            path.is_absolute()
            or ".." in path.parts
            or path.as_posix() != relative
            or not (ROOT / path).resolve().is_relative_to(ROOT.resolve())
            or relative in inputs
            or not isinstance(digest, str)
            or re.fullmatch(r"[0-9a-f]{64}", digest) is None
        ):
            raise ValueError("Quest donor feedback source is invalid or duplicated: " + relative)
        if hashlib.sha256((ROOT / path).read_bytes()).hexdigest() != digest:
            raise ValueError("Quest donor feedback digest differs: " + relative)
        inputs[relative] = digest
    if not inputs:
        raise ValueError("Quest donor feedback source inventory is empty")
    return inputs


def refresh_quest_donor_capture() -> None:
    # Whole-Quest capture pins may advance; evidence consumed by that Quest
    # tree must remain unchanged. A changed feedback input needs explicit review.
    before = quest_donor_feedback_inputs()
    run(
        [
            "python3",
            "tools/content-schema/quest-authoring/quest_donor_source_authoring.py",
        ]
    )
    if quest_donor_feedback_inputs() != before:
        raise ValueError("Quest donor feedback source inventory changed during capture")


def git(*args: str) -> str:
    """Run git and fail closed: any error stops the script instead of reading as "nothing"."""
    result = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed: {result.stderr.strip()}")
    return result.stdout


def show(stage: str, path: str) -> str | None:
    """The file at an index stage (":1:", ":2:", ":3:") or "HEAD:"; None when it has none."""
    if stage == "HEAD:":
        present = bool(git("ls-tree", "HEAD", "--", path))
    else:
        entries = (
            entry.partition("\t")
            for entry in git("ls-files", "-z", "--stage", "--", path).split("\0")
        )
        present = any(
            name == path and info.split()[2] == stage.strip(":") for info, _, name in entries
        )
    return git("show", f"{stage}{path}") if present else None


def prey_report_paths() -> set[str]:
    """Only the active authoring date's reports are rewritten by regeneration."""
    try:
        date = json.loads((ROOT / "rulesets/prey/difficulty.json").read_text(encoding="utf-8"))[
            "model"
        ]["date"]
        if re.fullmatch(r"\d{4}-\d{2}-\d{2}", date) is None:
            return set()
    except (OSError, ValueError, KeyError, TypeError):
        # A conflicting or invalid authoring file remains a human-owned input.
        return set()
    return {
        f"docs/balance/PREY-TIME-SIM-{date}.md",
        f"docs/balance/PREY-SLOT-VALUE-{date}.md",
    }


def derived_paths() -> set[str]:
    """Every path the steps below write: the managed files of both merge sides, and the rest."""
    managed = set()
    for stage in (":2:", ":3:", "HEAD:", ""):
        text = (
            show(stage, "content/manifest.json")
            if stage
            else (ROOT / "content/manifest.json").read_text(encoding="utf-8")
        )
        if text is None:
            continue  # no merge in progress, so that stage does not exist
        try:
            managed.update(row["path"] for row in json.loads(text)["managed_files"])
        except ValueError:
            continue  # the working-tree copy holds conflict markers
    world = {
        f"content/world/{locator}" for locator in document_locators(git("show", f"HEAD:{PIN_PATH}"))
    }
    # Include new and removed shards as well as paths still present in the tree.
    world.update(
        git(
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            *WORLD_LAYER_OUTPUTS,
        ).splitlines()
    )
    return (
        managed | world | set(REGISTRY) | set(EXTRA_DERIVED) | prey_report_paths() | {CLIENT_WORLD}
    )


def is_world_pin(path: str) -> bool:
    name = path.removeprefix(WORLD_PINS)
    return (
        path.startswith(WORLD_PINS)
        and "/" not in name
        and name.endswith(".json")
        and not name.endswith(".ruleset.json")
    )


def entry_start_agrees(path: str) -> bool:
    """Both sides of a conflicted pin keep one reviewed `entry_start` (identity files have none)."""
    if path.endswith(".identity.json"):
        return True
    sides = [show(stage, path) for stage in (":2:", ":3:")]
    if None in sides:
        return False
    try:
        return (
            len({json.dumps(json.loads(side)["entry_start"], sort_keys=True) for side in sides})
            == 1
        )
    except (ValueError, KeyError):
        return False


# Stands in for a file pin's digest until the merged file is hashed.
REHASH = "<rehash>"


def is_file_pin(value: object) -> bool:
    return isinstance(value, dict) and "path" in value and "sha256" in value


def spells_manifest_keys() -> dict | None:
    """Three-way merge of the conflicted spells manifest by top-level key, digests left out.

    None when a side does not parse or both sides changed one key differently."""
    sides = [show(stage, SPELLS_MANIFEST) for stage in (":1:", ":2:", ":3:")]
    if sides[1] is None or sides[2] is None:
        return None
    try:
        base, ours, theirs = (json.loads(side) if side is not None else {} for side in sides)
    except ValueError:
        return None
    if not all(isinstance(side, dict) for side in (base, ours, theirs)):
        return None
    absent = object()

    def comparable(side: dict, key: str) -> object:
        if key not in side:
            return absent
        value = side[key]
        if is_file_pin(value):
            return {**value, "sha256": REHASH}
        return value

    merged = {}
    for key in sorted(set(base) | set(ours) | set(theirs)):
        was, mine, other = (comparable(side, key) for side in (base, ours, theirs))
        if mine == other or other == was:
            chosen = mine
        elif mine == was:
            chosen = other
        else:
            return None
        if chosen is not absent:
            merged[key] = chosen
    return merged


def pinned_file(entry: dict) -> Path:
    return (ROOT / "content" / entry["path"]).resolve()


def merge_spells_manifest(keys: dict) -> None:
    """Write the merged manifest, each file pin re-hashed from the merged file it names."""
    manifest = {}
    for key, value in keys.items():
        if is_file_pin(value) and value["sha256"] == REHASH:
            value = {
                **value,
                "sha256": hashlib.sha256(pinned_file(value).read_bytes()).hexdigest(),
            }
        manifest[key] = value
    text = json.dumps(manifest, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    (ROOT / SPELLS_MANIFEST).write_text(text + "\n", encoding="utf-8")


def stage_generated_outputs(conflicted: list[str]) -> None:
    outputs = derived_paths() | WORLD_FINAL_OUTPUTS | {
        PIN_PATH,
        NOMADS_WINDOW,
        *(path for path, _ in NOMADS_WINDOW_REPORTS),
        "apps/game-server/tests/content_npc_catalogue.rs",
        "apps/game-server/tests/content_npc_service_model.rs",
    }
    changed = git("ls-files", "-z", "--modified", "--others", "--exclude-standard").split("\0")
    stage_paths = sorted(
        set(conflicted)
        | {path for path in changed if path in outputs or WORLD_FINAL_SHARD.fullmatch(path)}
    )
    if stage_paths:
        run(["git", "add", "-A", "--", *stage_paths])


def needs_person(path: str, derived: set[str]) -> bool:
    if path.startswith(HAND_MAINTAINED_PREFIXES) or path in HAND_MAINTAINED:
        return True
    # The placement overlays only patch selected cells and palette entries.
    if path.startswith("content/world/placements/"):
        return True
    if is_world_pin(path):
        return not entry_start_agrees(path)
    return path not in derived and path != PIN_PATH


def resolve_conflicts(
    *, write: bool = True, preserve_quarry_capture: bool = False
) -> list[str]:
    conflicted = git("diff", "--name-only", "--diff-filter=U").splitlines()
    derived = derived_paths()
    manual = [path for path in conflicted if needs_person(path, derived)]
    spells_keys = None
    if SPELLS_MANIFEST in conflicted and SPELLS_MANIFEST not in manual:
        spells_keys = spells_manifest_keys()
        missing = [
            value["path"]
            for value in (spells_keys or {}).values()
            if is_file_pin(value) and not pinned_file(value).is_file()
        ]
        if spells_keys is None or missing:
            manual.append(SPELLS_MANIFEST)
    # Check everything before writing anything, so a stop leaves the merge untouched.
    if not manual and PIN_PATH in conflicted and not merge_pin_test(write=False):
        manual = [PIN_PATH]
    if manual:
        print(
            "These conflicts need a person; resolve them first:",
            file=sys.stderr,
        )
        for path in manual:
            print(f"  {path}", file=sys.stderr)
        sys.exit(2)
    if not write:
        return conflicted
    for path in conflicted:
        if preserve_quarry_capture and path == WORLD_BASE_CAPTURE:
            continue  # The Quarry receipt verified and restored this capture.
        if path == SPELLS_MANIFEST:
            continue  # hashed below, once the files it names are resolved
        if path == PIN_PATH:
            merge_pin_test(write=True)
        elif path in (
            "content/items/definitions/spell-native-profiles.json",
            "content/items/definitions/srx1-item-updates.json",
        ) and show(":2:", path) is not None:
            # Early reward authoring consumes the branch's native Item baseline
            # before register_spell_families composes both sides' source inputs.
            run(["git", "checkout", "--ours", "--", path])
        elif show(":3:", path) is not None:
            # Use a parseable seed until the owning generator rewrites it.
            run(["git", "checkout", "--theirs", "--", path])
        elif show(":2:", path) is not None:
            run(["git", "checkout", "--ours", "--", path])
        else:
            (ROOT / path).unlink(missing_ok=True)
    if spells_keys is not None:
        merge_spells_manifest(spells_keys)
    return conflicted


PIN_VALUE = re.compile(
    r'(\(\s*"[^"]+",\s*)[\d_]+(,\s*")[0-9a-f]{64}(")|(const TREE_SHA256: &str = ")[0-9a-f]{64}(";)'
)


def merge_pin_test(*, write: bool) -> bool:
    """Merge the Rust test with its generated pins masked; True when only the pins conflicted.

    The rest of the file is hand-written, so it is merged, never replaced by one side.
    """

    def masked(stage: str) -> str:
        return PIN_VALUE.sub(
            lambda m: (
                f"{m.group(1)}0{m.group(2)}{'0' * 64}{m.group(3)}"
                if m.group(1)
                else f"{m.group(4)}{'0' * 64}{m.group(5)}"
            ),
            show(stage, PIN_PATH) or "",
        )

    with tempfile.TemporaryDirectory() as temp:
        paths = []
        for name, stage in (("ours", ":2:"), ("base", ":1:"), ("theirs", ":3:")):
            path = Path(temp) / name
            path.write_text(masked(stage), encoding="utf-8")
            paths.append(str(path))
        merged = subprocess.run(
            ["git", "merge-file", "-p", *paths],
            capture_output=True,
            text=True,
            check=False,
        )
    if merged.returncode != 0:
        return False
    if write:
        PIN_TEST.write_text(merged.stdout, encoding="utf-8", newline="\n")
    return True


def document_locators(text: str | None = None) -> list[str]:
    text = PIN_TEST.read_text(encoding="utf-8") if text is None else text
    block = re.search(
        r"const DOCUMENTS: \[\(&str, usize, &str\); \d+\] = \[(.*?)\n\];",
        text,
        re.DOTALL,
    )
    if not block:
        raise SystemExit(f"DOCUMENTS table not found in {PIN_TEST}")
    return re.findall(r'\(\s*"([^"]+)",', block.group(1))


# The from-scratch materializer chain cannot produce the #1807 monster/spell delta or the D3-7
# corpse admission, so the package is reproduced from this pinned predecessor (the parent of #1830;
# the materializer digest-verifies it). Keep in step with g4-canonical-worldproject-package-seed.yml.
PREDECESSOR_PIN = "d78f0c80e6efe7b5d2fea6dae010eaf236ccd7a1"
PREDECESSOR_DOCUMENTS = (
    "project.json",
    "manifest.json",
    "content.lock.json",
    "assets/catalog.json",
    "definitions/declarations.json",
    "definitions/reference.json",
    "editor/author.json",
    "presentations/bindings.json",
    "provenance/imports.json",
    "provenance/sources.json",
    "worlds/world.json",
)


def export_predecessor(destination: Path) -> None:
    """Write exactly the pinned predecessor's package documents; tracked content/world is never an input."""
    if subprocess.run(
        ["git", "cat-file", "-e", f"{PREDECESSOR_PIN}^{{commit}}"],
        cwd=ROOT,
        capture_output=True,
        check=False,
    ).returncode:
        run(["git", "fetch", "--no-tags", "--depth=1", "origin", PREDECESSOR_PIN])
    for locator in PREDECESSOR_DOCUMENTS:
        target = destination / locator
        target.parent.mkdir(parents=True, exist_ok=True)
        blob = subprocess.run(
            ["git", "show", f"{PREDECESSOR_PIN}:content/world/{locator}"],
            cwd=ROOT,
            capture_output=True,
            check=True,
        ).stdout
        target.write_bytes(blob)


def bootstrap_item_index() -> None:
    """Repair derived inventory metadata before the materializer reads Item shards."""
    path = ROOT / "content/items/index.json"
    original = path.read_bytes()
    index = json.loads(original)
    if (
        not isinstance(index, dict)
        or index.get("schema") != "OTERYN_FAMILY_INDEX/v1"
        or index.get("family") != "Item"
    ):
        raise ValueError("ITEM_INDEX_SCHEMA")
    # Keep every source pin and overlay registration. Only the inventory fields
    # come from the complete, validated existing shard set, without rewriting it.
    index.update(item_index_fields(ROOT))
    encoded = (
        json.dumps(index, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    ).encode("utf-8")
    if encoded != original:
        path.write_bytes(encoded)


def materialize_world() -> None:
    if "OTERYN_STAGED_ITEM_ROOT" not in os.environ:
        bootstrap_item_index()
    with tempfile.TemporaryDirectory() as temp:
        output = Path(temp) / "world"
        predecessor = Path(temp) / "predecessor"
        export_predecessor(predecessor)
        run(
            [
                "cargo",
                "run",
                "--locked",
                "-p",
                "oteryn-game-server",
                "--example",
                "materialize_content_world_project_v2",
                "--",
                "--output-root",
                str(output),
                "--predecessor-root",
                str(predecessor),
            ]
        )
        produced = sorted(
            p.relative_to(output).as_posix() for p in output.rglob("*") if p.is_file()
        )
        if produced != sorted(document_locators()):
            raise SystemExit(
                f"materializer produced {produced}, pins list {sorted(document_locators())}"
            )
        for locator in produced:
            shutil.copyfile(output / locator, WORLD / locator)


def literal(length: int, previous: str) -> str:
    """Keep the pinned literal when its value holds; otherwise follow its digit grouping."""
    if previous.replace("_", "") == str(length):
        return previous
    return f"{length:_}" if "_" in previous or length >= 10_000 else str(length)


def refresh_nomads_window(*, check: bool) -> None:
    profile_path = ROOT / NOMADS_WINDOW
    profile = json.loads(profile_path.read_bytes())
    placement = profile["map"]
    digest = hashlib.sha256((ROOT / placement["path"]).read_bytes()).hexdigest()
    placement["sha256"] = digest
    outputs = {profile_path: json.dumps(profile, ensure_ascii=False, indent=2) + "\n"}
    for path, label in NOMADS_WINDOW_REPORTS:
        target = ROOT / path
        text, count = re.subn(
            rf"({re.escape(label)}: `)[0-9a-f]{{64}}(?=`)",
            lambda match: match[1] + digest,
            target.read_text(encoding="utf-8"),
        )
        if count != 1:
            raise SystemExit(f"{path}: expected one {label} field")
        outputs[target] = text
    for target, text in outputs.items():
        if target.read_text(encoding="utf-8") != text:
            if check:
                raise SystemExit(f"stale Nomads window evidence: {target.relative_to(ROOT)}")
            target.write_text(text, encoding="utf-8")


def repin_rust_inventory() -> None:
    """Rewrite byte lengths and SHA-256 pins so the test pins exactly the regenerated package."""
    text = PIN_TEST.read_text(encoding="utf-8")
    tree = hashlib.sha256()
    for locator in document_locators():
        data = (WORLD / locator).read_bytes()
        tree.update(
            len(locator).to_bytes(8, "big") + locator.encode() + len(data).to_bytes(8, "big") + data
        )
        entry = re.compile(
            r'(\(\s*"' + re.escape(locator) + r'",\s*)([\d_]+)(,\s*")[0-9a-f]{64}(")'
        )
        text, count = entry.subn(
            lambda m, data=data: (
                f"{m.group(1)}{literal(len(data), m.group(2))}{m.group(3)}"
                f"{hashlib.sha256(data).hexdigest()}{m.group(4)}"
            ),
            text,
        )
        if count != 1:
            raise SystemExit(
                f"{PIN_TEST.name}: expected one DOCUMENTS entry for {locator}, found {count}"
            )
    text, count = re.subn(
        r'(const TREE_SHA256: &str = ")[0-9a-f]{64}(";)',
        lambda m: m.group(1) + tree.hexdigest() + m.group(2),
        text,
    )
    if count != 1:
        raise SystemExit(f"{PIN_TEST.name}: TREE_SHA256 not found")
    PIN_TEST.write_text(text, encoding="utf-8", newline="\n")
    # The NPC catalogue proves that it loaded this same complete package.
    npc_test = ROOT / "apps/game-server/tests/content_npc_catalogue.rs"
    npc_text, count = re.subn(
        r'(catalogue\.source_tree_digest\(\),\s*")[0-9a-f]{64}(")',
        lambda match: match.group(1) + tree.hexdigest() + match.group(2),
        npc_test.read_text(encoding="utf-8"),
    )
    if count != 1:
        raise SystemExit(f"{npc_test.name}: source_tree_digest pin not found")
    declarations = json.loads((WORLD / "definitions/declarations.json").read_bytes())
    services = sum(row["kind"] == "Service" for row in declarations["records"])
    npc_text, count = re.subn(
        r"assert_eq!\(catalogue\.service_count\(\), [\d_]+\);",
        f"assert_eq!(catalogue.service_count(), {services:_});",
        npc_text,
    )
    if count != 1:
        raise SystemExit(f"{npc_test.name}: service count pin not found")
    npc_test.write_text(npc_text, encoding="utf-8", newline="\n")
    # The inert raw intake must retain every normal non-raw batch, including
    # separately qualified source successors. Its historical cohort assertions
    # remain authored tests; only this exact measured extent is generated.
    raw_test = ROOT / "apps/game-server/tests/integration_rest/content_item_fx_audio_raw.rs"
    if raw_test.is_file():
        imports = json.loads((WORLD / "provenance/imports.json").read_bytes())["batches"]
        raw_id = "g4-item-fx-audio295-raw-evidence-r1"
        if sum(batch["batch_id"] == raw_id for batch in imports) != 1:
            raise SystemExit("raw import fixture requires exactly one unchanged raw cohort")
        raw_text, count = re.subn(
            r"assert_eq!\(batches\.len\(\), [\d_]+\);",
            f"assert_eq!(batches.len(), {len(imports) - 1});",
            raw_test.read_text(encoding="utf-8"),
        )
        if count != 1:
            raise SystemExit(f"{raw_test.name}: expected one generated source extent")
        raw_test.write_text(raw_text, encoding="utf-8", newline="\n")
    # Client map loading pins the same index that the canonical World tooling writes.
    client = ROOT / CLIENT_WORLD
    placement_digest = hashlib.sha256((WORLD / "placements/index.json").read_bytes()).hexdigest()
    client_text, count = re.subn(
        r'(pub const PLACEMENT_INDEX_SHA256: &str =\s*")[0-9a-f]{64}(";)',
        lambda match: match.group(1) + placement_digest + match.group(2),
        client.read_text(encoding="utf-8"),
    )
    if count != 1:
        raise SystemExit("client World placement index pin not found")
    client.write_text(client_text, encoding="utf-8", newline="\n")


def source_cohort_extent(world: Path) -> dict[str, int | str]:
    """Measure only the normal, already admitted WorldProject source documents."""
    reference = json.loads((world / "definitions/reference.json").read_bytes())
    declarations = json.loads((world / "definitions/declarations.json").read_bytes())
    provenance = json.loads((world / "provenance/sources.json").read_bytes())
    imports = json.loads((world / "provenance/imports.json").read_bytes())
    project = json.loads((world / "project.json").read_bytes())
    records = reference["records"]
    profiles = declarations["authoring_profiles"]
    npcs = [row for row in declarations["records"] if row["kind"] == "NPC"]
    npc_profiles = {
        (row[field]["family"], row[field]["key"], row[field]["revision"])
        for row in npcs
        for field in ("presentation", "behavior")
        if row.get(field) is not None
    }
    profile_id = lambda row: (
        row["target"]["family"],
        row["target"]["key"],
        row["target"]["revision"],
    )
    reference_id = lambda row: (
        row["identity"]["family"],
        row["identity"]["key"],
        row["identity"]["revision"],
    )
    known_profiles = {profile_id(row) for row in profiles}
    known_references = {reference_id(row) for row in records}
    if (
        len(known_references) != len(records)
        or not npc_profiles <= known_profiles
        or not npc_profiles <= known_references
    ):
        raise SystemExit("source cohort contains duplicate references or missing NPC profiles")
    return {
        "references": len(records),
        "sources": len(provenance["sources"]),
        "imports": len(imports["batches"]),
        "creatures": sum(row["kind"] == "Creature" for row in records),
        "creature_bindings": sum(
            row["target"]["family"] == "Creature" for row in provenance["source_identity_bindings"]
        ),
        "creature_records": sum(
            row["kind"] != "Item" and reference_id(row) not in npc_profiles for row in records
        ),
        "creature_profiles": sum(profile_id(row) not in npc_profiles for row in profiles),
        "npc_records": len(npc_profiles),
        "project_revision": project["project_revision"],
    }


def rewrite_source_cohort_field(path: Path, pattern: str, replacement: str) -> None:
    text, count = re.subn(pattern, replacement, path.read_text(encoding="utf-8"))
    if count != 1:
        raise SystemExit(f"{path.name}: expected one source-cohort field, found {count}")
    path.write_text(text, encoding="utf-8", newline="\n")


def refresh_source_catalogue_limits(world: Path = WORLD, root: Path = ROOT) -> dict[str, int | str]:
    """Size the typed writer for the exact staged cohort."""
    measured = source_cohort_extent(world)
    catalogue = root / "crates/gameplay/content/src/content/npc_catalogue.rs"
    catalogue_text = catalogue.read_text(encoding="utf-8")
    catalogue_text = re.sub(r"\bCW2_B1_FULL_ITEM_FAMILY_COUNT,\s*", "", catalogue_text, count=1)
    catalogue_text = re.sub(
        r"            // #1807 monster source mechanics.*?            max_import_records: [^\n]+",
        "            // Generated source-cohort bounds: regenerate_content.py measures the\n            // already admitted normal World package; limit+1 remains rejected.\n            max_reference_records: "
        + f"{measured['references']:_},"
        + "\n            max_import_records: "
        + f"{measured['sources']:_},",
        catalogue_text,
        count=1,
        flags=re.DOTALL,
    )
    catalogue.write_text(catalogue_text, encoding="utf-8", newline="\n")
    rewrite_source_cohort_field(
        catalogue,
        r"max_reference_records: [^,\n]+,",
        f"max_reference_records: {measured['references']:_},",
    )
    rewrite_source_cohort_field(
        catalogue, r"max_import_records: [^,\n]+,", f"max_import_records: {measured['sources']:_},"
    )
    return measured


def refresh_source_cohort_extent(world: Path = WORLD, root: Path = ROOT) -> None:
    """Keep the repository fixtures at the canonicalized source cohort."""
    measured = refresh_source_catalogue_limits(world, root)
    pin_test = root / PIN_PATH
    for name, key in (
        ("CREATURES", "creatures"),
        ("CREATURE_RECORDS", "creature_records"),
        ("CREATURE_PROFILES", "creature_profiles"),
        ("NPC_RECORDS", "npc_records"),
    ):
        rewrite_source_cohort_field(
            pin_test, rf"const {name}: usize = [\d_]+;", f"const {name}: usize = {measured[key]:_};"
        )
    rewrite_source_cohort_field(
        pin_test, r"max_import_records: [^,\n]+,", f"max_import_records: {measured['sources']:_},"
    )
    shared_bindings = measured["creature_bindings"] - measured["creatures"]
    rewrite_source_cohort_field(
        pin_test,
        r"const CREATURE_SOURCE_BINDINGS: usize = CREATURES \+ [\d_]+;",
        f"const CREATURE_SOURCE_BINDINGS: usize = CREATURES + {shared_bindings:_};",
    )
    rewrite_source_cohort_field(
        pin_test,
        r"assert_eq!\(project\.imports\(\)\.len\(\), [\d_]+\);",
        f"assert_eq!(project.imports().len(), {measured['imports']});",
    )
    rewrite_source_cohort_field(
        pin_test,
        r"assert_eq!\(v2\.sources\.len\(\), [\d_]+\);",
        f"assert_eq!(v2.sources.len(), {measured['sources']});",
    )
    for path, receiver in (
        (pin_test, "project"),
        (root / "apps/game-server/tests/content_npc_catalogue.rs", "catalogue"),
    ):
        rewrite_source_cohort_field(
            path,
            rf'({receiver}\.project_revision\(\),\s*")[^"]+("\s*\))',
            rf"\g<1>{measured['project_revision']}\g<2>",
        )


def unresolved_worktree_paths() -> list[str]:
    """Workers resolve files without staging the coordinator's pending merge."""
    return [
        path
        for path in git("diff", "--name-only", "--diff-filter=U").splitlines()
        if not (ROOT / path).is_file()
        or re.search(
            rb"^(?:<<<<<<<|\|\|\|\|\|\|\||=======|>>>>>>>)",
            (ROOT / path).read_bytes(),
            re.MULTILINE,
        )
    ]


def refresh_quest_callback_proof() -> None:
    """Re-pin merged compiler/callback inputs without changing reviewed snapshots."""
    directory = ROOT / "tools/content-schema/quest-authoring/samples/completion242"
    approval_path = directory / "source-fix-approval.json"
    receipt_path = directory / "source-fix-receipt.json"
    if not approval_path.is_file() or not receipt_path.is_file():
        return
    approval = json.loads(approval_path.read_bytes())
    receipt = json.loads(receipt_path.read_bytes())
    if approval["compiler_inputs"] != receipt["compiler_inputs"]:
        raise ValueError("source approval/receipt compiler inventory differs")
    sys.path.insert(0, str(directory.parents[1]))
    from source_fix_guard import WORLD_CALLBACKS, frozen_compiler_path, verify_file

    for document in (approval, receipt):
        for descriptor in document["compiler_inputs"]:
            relative = Path(descriptor["path"])
            compiler_path = Path(frozen_compiler_path(ROOT, relative.as_posix()))
            source = (ROOT / compiler_path).resolve()
            if relative.is_absolute() or ".." in relative.parts or not source.is_relative_to(ROOT):
                raise ValueError("source compiler input escapes repository")
            digest = hashlib.sha256(source.read_bytes()).hexdigest()
            if compiler_path != relative and digest != descriptor["sha256"]:
                raise ValueError(f"frozen source compiler input drift: {compiler_path}")
            descriptor["sha256"] = digest
    callback_path = frozen_compiler_path(ROOT, WORLD_CALLBACKS)
    for document in (approval, receipt):
        for descriptor in document["proof_inputs"]:
            if descriptor["path"] == WORLD_CALLBACKS:
                if callback_path == WORLD_CALLBACKS:
                    descriptor["sha256"] = hashlib.sha256((ROOT / WORLD_CALLBACKS).read_bytes()).hexdigest()
                else:
                    verify_file(ROOT, descriptor)
    approval_path.write_text(
        json.dumps(approval, ensure_ascii=False, sort_keys=True, indent=2) + "\n",
        encoding="utf-8",
    )
    receipt["approval"]["sha256"] = hashlib.sha256(approval_path.read_bytes()).hexdigest()
    receipt_path.write_text(
        json.dumps(receipt, ensure_ascii=False, sort_keys=True, indent=2) + "\n",
        encoding="utf-8",
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--resolve",
        action="store_true",
        help="after a stopped git merge: resolve derived conflicts, regenerate and stage",
    )
    parser.add_argument(
        "--no-stage",
        action="store_true",
        help="leave the git index untouched, including with --resolve",
    )
    parser.add_argument("--skip-checks", action="store_true", help="regenerate only")
    parser.add_argument(
        "--check",
        action="store_true",
        help="run the registered content checks without writing",
    )
    parser.add_argument(
        "--capability-golden",
        help="regenerate only the named runtime capability golden",
    )
    parser.add_argument(
        "--native-only",
        action="store_true",
        help="regenerate native providers and their registry pins without rebuilding the unchanged World package",
    )
    args = parser.parse_args()
    if args.capability_golden:
        if args.check or args.resolve or args.skip_checks or args.no_stage:
            parser.error("--capability-golden cannot be combined with content options")
        run(
            [
                "python3",
                "tools/contracts/update_capability_golden.py",
                args.capability_golden,
                "--client-registrations",
            ]
        )
        return 0
    if args.native_only:
        run(["python3", "tools/content-schema/quest-authoring/arena_completion.py"])
        run(["python3", "tools/content-schema/quest-authoring/world_contribution_bindings.py"])
        if args.resolve or args.no_stage or args.check:
            parser.error("--native-only cannot be combined with --resolve, --no-stage or --check")
        refresh_starter_attack_profiles()
        run(
            [
                "python3",
                "tools/content-schema/quest-authoring/questpc3_collectors.py",
                "content",
            ]
        )
        run(
            [
                "python3",
                "tools/content-schema/quest-authoring/questpc3_native_entries.py",
                "content",
            ]
        )
        run(["python3", "tools/content-schema/world-object-authoring/feroxa_static.py"])
        run(["python3", "tools/content-schema/quest-authoring/measuring_tibia_rules.py"])
        run(["python3", "tools/content-schema/quest-authoring/cartography_101.py"])
        run(["python3", "tools/content-schema/quest-authoring/qengine_rewards.py"])
        refresh_quest_callback_proof()
        run(["python3", "tools/content-migration/register_spell_families.py"])
        run(["python3", "tools/content-migration/qengine_equipment_audit.py", "content"])
        # The pin validates the freshly generated identity union against this
        # census owner's exact source inputs and added-key inventory.
        run(["python3", "tools/contracts/refresh_quest_custody_equipment.py"])
        run(["python3", "tools/content-migration/refresh_equipment_profile_pin.py"])
        run(["python3", "tools/content-schema/quest-authoring/grizzly_rooms.py"])
        run(
            [
                "python3",
                "tools/content-schema/quest-authoring/first_dragon_activity.py",
                "content",
            ]
        )
        run(["python3", "tools/content-schema/encounters/kilmaresh_activity.py"])
        run(["python3", "tools/content-schema/quest-authoring/kilmaresh_investigation.py"])
        run(["python3", "tools/content-migration/raid_catalogue.py", "content"])
        run(["python3", "tools/content-migration/refresh_season_creature_inventory.py"])
        for census in ("equipment", "audit_sites", "room_sites"):
            run(["python3", "tools/contracts/refresh_quest_custody_" + census + ".py"])
        run(["python3", "tools/content-migration/refresh_equipment_profile_pin.py"])
        run(["python3", "tools/content-migration/qengine_equipment_audit.py", "content"])
        if not args.skip_checks:
            run(
                [
                    "python3",
                    "tools/content-migration/register_spell_families.py",
                    "--check",
                ]
            )
        return 0
    from travel_route_corrections import project_routes

    if args.check:
        if args.resolve or args.skip_checks or args.no_stage:
            parser.error("--check cannot be combined with mutation options")
        refresh_nomads_window(check=True)
        project_routes(ROOT, WORLD, check=True)
        for command in CHECKS:
            if command[0] != "python3" or (ROOT / command[1]).is_file():
                run(command)
        return 0
    receipt = ROOT / "tmp/drift-watch-quarry-recovery.json"
    pending = receipt.exists()
    if (args.no_stage or (args.resolve and pending)) and unresolved_worktree_paths():
        if args.no_stage:
            raise SystemExit("--no-stage requires a conflict-free worktree")
        raise SystemExit("Quarry recovery requires a conflict-free worktree")
    conflicted = []
    resolve = args.resolve and not args.no_stage
    if resolve:
        # Check resolver ownership before changing any pending publication bytes.
        conflicted = resolve_conflicts(write=not pending)
    # Earlier placement producers also read the index and base capture.
    if pending or receipt.with_suffix(".stage").exists():
        run(
            [
                "python3",
                "tools/content-schema/world-authoring/drift_watch_quarry.py",
                "--recover",
            ]
        )
    if resolve and pending:
        # The receipt covers the base capture, and other paths still need resolution.
        conflicted = resolve_conflicts(preserve_quarry_capture=True)
    bootstrap_item_index()
    refresh_starter_attack_profiles(defer_item_tree=True)
    run(["python3", "tools/content-schema/quest-authoring/arena_completion.py"])
    run(["python3", "tools/content-schema/quest-authoring/world_contribution_bindings.py"])
    run(["python3", "tools/content-schema/quest-authoring/cartography_101.py"])
    run(["python3", "tools/content-schema/quest-authoring/qengine_rewards.py"])
    run(["python3", "tools/content-schema/world-authoring/classic_quest_placements.py"])
    run(
        [
            "python3",
            "tools/content-schema/world-authoring/convert_world_metadata.py",
            "--classic-quest-overlay",
        ]
    )
    run(
        [
            "python3",
            "tools/content-schema/world-object-authoring/classic_quest_ground.py",
        ]
    )
    run(["python3", "tools/content-schema/world-authoring/quest_access_bindings.py"])
    run(
        [
            "python3",
            "tools/content-schema/world-authoring/quest_chest_bindings.py",
            "--apply",
        ]
    )
    run(["python3", "tools/content-schema/quest-authoring/ice_islands_ritual.py"])
    run(["python3", "tools/content-schema/quest-authoring/inquisition_wards.py"])
    run(["python3", "tools/content-schema/quest-authoring/native_scene_callbacks.py"])
    run(["python3", "tools/content-schema/quest-authoring/targuna_arrival.py"])
    run(["python3", "tools/content-schema/quest-authoring/q115_tibia_tales.py"])
    run(
        [
            "python3",
            "tools/content-schema/quest-authoring/quest_batch4.py",
            "--available",
        ]
    )
    run(["python3", NOMADS_CAMPS_GENERATOR])
    refresh_quest_callback_proof()
    # Source-backed field regeneration uses the same explicit source root as its tests.
    # Without local donor checkouts the committed, pinned source catalogue is retained.
    if sources := os.environ.get("OTERYN_SPELL_SOURCE_ROOT"):
        run(
            [
                "python3",
                "tools/content-schema/spell-authoring/build_field_profiles.py",
                "--sources",
                sources,
            ]
        )
    run(["python3", "tools/content-schema/quest-authoring/last_creep_native.py"])
    run(
        [
            "python3",
            "tools/content-schema/imbuement-authoring/imbuement_authoring.py",
            "build",
        ]
    )
    # The materializer validates ranged facts against the complete Item tree.
    # Repair that derived prerequisite through its normal owner before reading it.
    with tempfile.TemporaryDirectory(prefix="oteryn-item-prerequisites-") as stage:
        previous = os.environ.get("OTERYN_STAGED_ITEM_ROOT")
        os.environ["OTERYN_STAGED_ITEM_ROOT"] = stage
        try:
            run([
                "python3", "tools/content-migration/world_project_v2_to_tree.py",
                "--items-only",
            ])
            materialize_world()
        finally:
            if previous is None:
                del os.environ["OTERYN_STAGED_ITEM_ROOT"]
            else:
                os.environ["OTERYN_STAGED_ITEM_ROOT"] = previous
    run(["python3", "tools/content-schema/world-object-authoring/feroxa_static.py"])
    run(["python3", "tools/content-schema/world-object-authoring/spawn_ground.py"])
    run(["python3", "tools/content-schema/world-authoring/scoped_spawn_ground.py"])
    run(
        ["python3", "tools/content-schema/world-authoring/fathers_burden_containers.py"]
    )
    run(["python3", "tools/content-schema/world-object-authoring/spawn_map_ground.py"])
    run(["python3", "tools/content-schema/world-authoring/banner_survey_room.py", "--apply"])
    run(["python3", "tools/content-schema/world-authoring/drift_watch_warrens.py"])
    run(["python3", "tools/content-schema/world-authoring/drift_watch_quarry.py"])
    run(["python3", "tools/world-bundle-compiler/convert_spawns.py"])
    refresh_source_cohort_extent()
    repin_rust_inventory()
    run(["python3", "tools/content-migration/import_cyclopedia_global.py", "--defer-item-tree"])
    run(["python3", "tools/content-migration/world_project_v2_to_tree.py"])
    run(["python3", "tools/content-schema/npc-authoring/convert_placements.py"])
    # Native policies seal the complete regenerated creature root. Keep their
    # bounded, independently reviewed source witnesses in the same generation.
    native = "tools/content-schema/native-gameplay/"
    for name in (
        "build_srx3_soul_war_witness.py",
        "build_srx3_primal_witness.py",
        "build_srx3_soul_war_attacks.py",
        "build_srx3_omrafir_attacks.py",
        "build_srx3_w01_prepare_death.py",
    ):
        run(["python3", native + name])
    run(["python3", native + "build_srx3_soul_war_death_events.py", "--refresh-native-pin"])
    run(["python3", "tools/content-schema/world-object-authoring/crystal_delta_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/crystal_spawn_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/alawar_static.py"])
    run(["python3", "tools/content-schema/world-object-authoring/blood_vestibule_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/cradle_arena_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/quest_transform_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/crystal_ground.py"])
    run(["python3", "tools/content-schema/world-object-authoring/activity_static.py"])
    run(["python3", "tools/content-schema/world-authoring/quest_startup_bindings.py", "--apply"])
    run(["python3", "tools/content-schema/world-authoring/m01c_key_doors.py"])
    run(["python3", "tools/content-schema/world-authoring/quest_key_door_bindings.py"])
    run(["python3", "tools/content-schema/world-authoring/last_creep_arena.py"])
    run(["python3", "tools/content-schema/world-authoring/qh_jimmy_stub.py"])
    run(["python3", "tools/content-schema/world-authoring/quest_door_bindings.py", "--apply"])
    run(["python3", "tools/content-schema/world-authoring/spirit_will_pickups.py"])
    for tool in AUTHORING_TOOLS:
        if tool.endswith("/reward_claim_authoring.py"):
            run(
                [
                    "python3",
                    "tools/content-migration/refresh_reward_stack_weight_proof.py",
                ]
            )
        if (ROOT / tool).is_file():
            run(["python3", tool, "content"])
    # Lower the final Quest tree before its kill bindings and container closure
    # are consumed by native qualification. Completion evidence must see the
    # branch-owned chest transitions in the resulting Claim bodies.
    quest_tree = [
        "python3",
        "tools/content-schema/quest-authoring/quest_tree_authoring.py",
        "content",
        "--source-packet",
        "tools/content-schema/quest-authoring/samples/migration/quest-source-packet.json",
    ]
    run(quest_tree)
    run(
        [
            "python3",
            "tools/content-schema/quest-authoring/questpc3_native_entries.py",
            "content",
        ]
    )
    # The Kilmaresh props pin the final Quest shard and the placement index pins them.
    run(["python3", "tools/content-schema/quest-authoring/kilmaresh_props.py"])
    # Callback witnesses pin the final Quest shards and update authored props.
    # Materialize them before refreshing the room provenance.
    run(["python3", "tools/content-schema/quest-authoring/qengine_rewards.py"])
    run(["python3", "tools/content-schema/world-object-authoring/feroxa_static.py"])
    run(["python3", "tools/content-schema/quest-authoring/quest_state_lowering.py"])
    run(["python3", "tools/content-schema/quest-authoring/measuring_tibia_rules.py"])
    run(
        [
            "python3",
            "tools/content-schema/reward-claim-authoring/reward_claim_authoring.py",
            "content",
        ]
    )
    # These standalone compilers consume the final Quest and placement inputs;
    # native qualification and its censuses must see their registered bindings.
    run(["python3", "tools/content-schema/quest-authoring/qengine_access.py"])
    run(["python3", "tools/content-schema/quest-authoring/too_hot_finale.py"])
    # M24 pins the candidate's bytes, and the completion matrix reads its receipt.
    run(["python3", "tools/content-schema/quest-authoring/quest_completion_import.py"])
    run(["python3", "tools/content-schema/quest-authoring/qmech_m24_kill_bindings.py"])
    # Claims above may add complete native container recipes. Rebuild their
    # Item closure only after those final claims exist, before census and pins.
    run(["python3", "tools/content-migration/register_spell_families.py", "--finalise-items"])
    # Store admission checks the regenerated native Item profiles.
    run(
        [
            "python3",
            "tools/content-schema/store-authoring/build_runtime_catalogue.py",
            "--refresh-owner-offers",
        ]
    )
    # W01 binds the same final native root as the complete callback witness.
    # Requalify both source bodies before their downstream consumers.
    run(["python3", native + "build_native_callback_witness.py"])
    run(
        [
            "python3",
            native + "build_native_death_event_witness.py",
            "--refresh-native-pin",
        ]
    )
    # Both Rotten witnesses bind the final Creature root and retain their
    # reviewed source-body guards; this refresh does not recapture donor source.
    run(["python3", native + "build_srx3_rotten_blood_witness.py"])
    run(
        [
            "python3",
            native + "build_srx3_rotten_death_events.py",
            "--refresh-native-pin",
        ]
    )
    run(["python3", "tools/content-schema/world-authoring/crystal_traversal.py"])
    run(["python3", "tools/content-migration/build_floor_catalogue.py"])
    run(["python3", "tools/content-migration/build_ladder_catalogue.py"])
    refresh_world_metadata()
    # The palette refresh can change the placement index after the scenery pass.
    run(["python3", "tools/content-schema/world-object-authoring/feroxa_static.py"])
    # Reward callback citations include the final placement index.
    run(["python3", "tools/content-schema/quest-authoring/qengine_rewards.py"])
    # Room provenance includes the native Item provider, including NPC inputs.
    # Refresh after all native/map producers, before freshness checks and staging.
    run(["python3", "tools/content-schema/quest-authoring/grizzly_rooms.py"])
    for census in ("equipment", "audit_sites", "room_sites"):
        run(["python3", "tools/contracts/refresh_quest_custody_" + census + ".py"])
    run(["python3", "tools/content-migration/refresh_equipment_profile_pin.py"])
    # The Stampede collector reads the earlier raid catalogue. Refresh it again
    # from the final placement regions before the seasonal inventory checks its pins.
    run(["python3", "tools/content-migration/raid_catalogue.py", "content"])
    run(["python3", "tools/content-migration/refresh_season_creature_inventory.py"])
    # Variant evidence pins the final Claim, Item and Achievement inventories.
    run(
        [
            "python3",
            "tools/content-schema/reward-claim-authoring/reward_claim_variant_migration.py",
        ]
    )
    run(quest_tree)
    for script in (
        "quest_rollout_authoring",
        "quest_binding_authoring",
        "quest_completion_matrix",
        "quest_v2_export",
        "source_lowered_binding_plan",
        "collect_claim_candidates",
        "use_trigger_candidates",
        "quest_explore_area_candidates",
        "quest_talk_npc_candidates",
        "quest_native_binding_preflight",
        "quest_reward_only_binding_candidates",
    ):
        run(["python3", f"tools/content-schema/quest-authoring/{script}.py"])
    refresh_quest_donor_capture()
    run(["python3", "tools/contracts/refresh_npc_service_counts.py"])
    refresh_nomads_window(check=False)
    if not args.skip_checks:
        for command in CHECKS:
            if command[0] != "python3" or (ROOT / command[1]).is_file():
                run(command)
    if args.resolve:
        if not args.no_stage:
            stage_generated_outputs(conflicted)
        # Refresh the bundle pin last; the input digest is a staged-tree diagnostic only.
        run(
            [
                "cargo",
                "+1.100.1",
                "run",
                "--locked",
                "--release",
                "-p",
                "oteryn-world-bundle-compiler",
                "--",
                "pin-refresh",
                ".",
            ]
        )
        if not args.no_stage:
            run(["git", "add", "--", WORLD_PINS, PREPROD_MANIFEST, CLIENT_WORLD])
    print("Derived content regenerated. Review `git status` and commit.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
