"""Offline evidence join for the server's closed native TALK binding registry."""
import hashlib
import json
from functools import lru_cache
from pathlib import Path, PurePosixPath

import world_contribution_bindings
from jsonschema import Draft202012Validator, ValidationError

# These runtime journeys have their own stages in addition to the chosen
# recipe steps. Only overlapping non-terminal TALK steps belong to this plan.
NATIVE_JOURNEY_OWNERS = {
    "20_years_a_cook_journey.json": "oteryn:quest.authored.20_years_a_cook_quest",
    "dreamers_challenge_journey.json": "oteryn:quest.dreamer_s_challenge_quest",
    "kissing_a_pig_journey.json": "oteryn:quest.authored.kissing_a_pig_quest",
    "m01a-a-pirates-death-to-me.json": "oteryn:quest.authored.a_pirate_s_death_to_me",
    "m01a-starter-talk-routes.json": "oteryn:quest.authored.annual_autumn_vintage",
    "make_believe_journey.json": "oteryn:quest.authored.make_believe_quest",
    "pick_quest_journey.json": "oteryn:quest.pick_quest",
    "podzilla.json": "oteryn:quest.authored.podzilla_quest",
    "r4_d06_bored_mini_world_change.json": "oteryn:quest.bored_mini_world_change",
    "r4_d07_swamp_fever_world_change.json": "oteryn:quest.swamp_fever_world_change",
    "secret-service-tbi.json": "oteryn:quest.secret_service_quest",
    "shards_of_a_broken_moon_journey.json": "oteryn:quest.authored.shards_of_a_broken_moon_quest",
    "the-ape-city.json": "oteryn:quest.the_ape_city_quest",
    "the-explorer-society.json": "oteryn:quest.the_explorer_society_quest",
    "the-new-frontier.json": "oteryn:quest.the_new_frontier_quest",
    "the-shattered-isles.json": "oteryn:quest.the_shattered_isles_quest",
    "the_scatterbrained_sorcerer_quest.json": "oteryn:quest.the_scatterbrained_sorcerer_quest",
    "threatened_dreams_journey.json": "oteryn:quest.threatened_dreams_quest",
    "to-blind-the-enemy.json": "oteryn:quest.to_blind_the_enemy_quest",
    "within_the_tides_journey.json": "oteryn:quest.within_the_tides_quest",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


@lru_cache(maxsize=1)
def callback_schema():
    schema = json.loads(Path(__file__).with_name("shared-reward-callbacks.schema.json").read_text())
    return Draft202012Validator(schema)


def verify_talk_binding(root, definition, stage_key, reference, *, recipe_stage_key=None):
    """Verify an exact registered callback; a runtime flag grants no authority."""
    require(isinstance(reference, dict) and set(reference) in (
            {"kind", "document", "stage", "callback"},
            {"kind", "document", "stage", "callbacks"}), "TALK reference shape")
    require(reference["kind"] == "npc_dialogue" and reference["stage"] == stage_key,
            "TALK reference stage or kind")
    require(isinstance(reference["document"], str), "TALK document path type")
    path = PurePosixPath(reference["document"])
    require(len(path.parts) == 4 and path.parts[:3] ==
            ("content", "quests", "authored-bindings") and path.suffix == ".json"
            and all(c.isascii() and (c.islower() or c.isdigit() or c in "-_.")
                    for c in path.name), "TALK document is outside the compiled registry")
    file = root / str(path)
    require(file.is_file() and not file.is_symlink(), "TALK registry document is missing")
    document = json.loads(file.read_text(encoding="utf-8"))
    require(document.get("schema") == 1, "TALK registry schema")
    owner = definition["identity"]["key"]
    selected = definition.get("oteryn_recipe", {})
    if definition.get("definition_profile") == "oteryn_authored_v1":
        recipe = definition.get("recipe")
        complete = definition.get("data_complete")
    else:
        require(selected.get("profile") == "chosen_source_completion_v1",
                "TALK recipe profile")
        payload = selected.get("payload", {})
        require(payload.get("identity") == definition["identity"], "TALK selected recipe owner")
        recipe = payload.get("recipe")
        complete = selected.get("chosen_data_complete")
    require(complete is True and isinstance(recipe, dict), "TALK recipe is incomplete")
    allowed_holds = {"quest_native_lowering_missing", "authored_trigger_and_delivery_bindings_missing"}
    if definition.get("definition_profile") != "oteryn_authored_v1":
        allowed_holds.add("reported_source_gap")
    missing = definition.get("missing_data")
    require(isinstance(missing, list) and all(isinstance(m, dict) and m.get("code") in allowed_holds
                                            for m in missing), "TALK recipe has unresolved DATA holds")
    digest = hashlib.sha256(json.dumps(recipe, sort_keys=True, ensure_ascii=False,
                                      separators=(",", ":")).encode()).hexdigest()
    quests = [q for q in document.get("quests", []) if q.get("quest") == owner]
    require(len(quests) == 1 and quests[0].get("recipe_sha256") == digest,
            "TALK registry owner or recipe digest")
    recipe_stage_key = recipe_stage_key or stage_key
    chosen_stages = [s for s in recipe.get("stages", []) if s.get("key") == recipe_stage_key]
    require(len(chosen_stages) == 1 and chosen_stages[0].get("kind") == "talk",
            "TALK stage is absent from the selected recipe")
    stages = [s for s in quests[0].get("stages", []) if s.get("key") == stage_key]
    require(len(stages) == 1, "TALK registry stage is missing or duplicated")
    require(stages[0].get("completes") is False, "TALK stage cannot certify whole-quest completion")
    trigger = stages[0].get("trigger", {})
    callbacks = [trigger.get("callback", {})] + trigger.get("alternatives", [])
    expected = reference.get("callbacks", [reference.get("callback")])
    require(isinstance(expected, list) and 1 <= len(expected) <= 32
            and all(isinstance(key, str) and key for key in expected)
            and len(set(expected)) == len(expected), "TALK callback group reference")
    require(trigger.get("kind") == "npc_dialogue" and len(callbacks) == len(expected)
            and sorted(callback.get("key", "") for callback in callbacks) == sorted(expected),
            "TALK registry callback group differs")
    declared = quests[0].get("tracks", [])
    require(isinstance(declared, list) and declared, "TALK binding has no track declarations")
    tracks = {track["key"]: track for track in declared}
    require(len(tracks) == len(declared), "TALK track declarations are duplicated")
    for callback in callbacks:
        try:
            callback_schema().validate({"schema": 1, "callbacks": [callback]})
        except ValidationError as error:
            raise ValueError(f"TALK callback schema: {error.message}") from error
        for storage in callback["storage"]:
            track = tracks.get(storage["track"])
            require(track is not None and track["minimum"] <= storage["minimum"] <= storage["maximum"] <= track["maximum"]
                    and track["minimum"] <= storage["set"] <= track["maximum"], "TALK storage is foreign or unbounded")
        for operation in callback.get("state_ops", []):
            require(operation["track"] in tracks, "TALK state operation is foreign")
        require(callback.get("quest") == owner and callback.get("carried_item") is None,
                "TALK registry callback owner or trigger differs")
        require(isinstance(callback.get("npc"), str) and callback["npc"].startswith("oteryn:npc.")
                and callback.get("keywords") and callback.get("storage"),
                "TALK callback has no exact NPC, dialogue or state binding")
    return callbacks


def original_definitions(root, indexed):
    directory = PurePosixPath("content/quests/original-definitions")
    index_path = root / directory / "index.json"
    if not index_path.exists():
        return {}
    index = json.loads(index_path.read_bytes())
    require(index.get("schema") == "OTERYN_FAMILY_INDEX/v1" and index.get("family") == "Quest",
            "Original Quest definition index")
    originals = {}
    for locator in index["shards"]:
        path = PurePosixPath(locator)
        require(path.parent == directory and path.suffix == ".json" and path.name != "index.json",
                "Original Quest definition shard is outside its index")
        document = json.loads((root / path).read_bytes())
        require(document.get("family") == "Quest", "Original Quest definition shard family")
        for row in document["records"]:
            definition = row["definition"]
            key = definition["identity"]["key"]
            require(key not in indexed and key not in originals, "Duplicate original Quest owner")
            require(definition.get("definition_profile") == "oteryn_authored_v1"
                    and definition.get("classification") == "ORIGINAL_OTERYN",
                    "Original Quest definition classification")
            originals[key] = definition
    require(len(originals) == index["record_count"], "Original Quest definition count")
    return originals


def verify_original_journey(quest, definition):
    recipe = definition["recipe"]
    digest = hashlib.sha256(json.dumps(recipe, sort_keys=True, ensure_ascii=False,
                                      separators=(",", ":")).encode()).hexdigest()
    require(definition.get("data_complete") is True and not definition.get("missing_data")
            and quest.get("recipe_sha256") == digest,
            "Original Quest registry owner or recipe digest")
    require([stage["key"] for stage in quest["stages"]] == [stage["key"] for stage in recipe["stages"]],
            "Original Quest registry stage order differs")
    lowering = definition["native_lowering"]
    callbacks = [
        callback["key"]
        for stage in quest["stages"]
        for callback in (stage["trigger"]["callback"], *stage["trigger"].get("alternatives", []))
    ]
    require(lowering.get("state") == "READY"
            and callbacks == lowering["canonical_interaction_refs"],
            "Original Quest registry interaction identities differ")


def planned_talk_bindings(root, stages, definitions):
    """Select chosen TALK evidence from the same registry as the Rust consumer."""
    originals = original_definitions(root, definitions)
    result = {}
    owners = set()
    seen = set()
    recovery = None
    recovery_quest = "oteryn:quest.authored.top_of_the_city_quest"
    for path in sorted((root / "content/quests/authored-bindings").glob("*.json")):
        require(path.is_file() and not path.is_symlink(), "Native binding registry file type")
        document = json.loads(path.read_text(encoding="utf-8"))
        require(document.get("schema") == 1, "Native binding registry schema")
        relative = path.relative_to(root).as_posix()
        contribution = relative == world_contribution_bindings.BINDINGS_PATH
        if contribution:
            require(document == world_contribution_bindings.build(root)[relative],
                    "Shared World contribution registry differs from the generator")
        for quest in document["quests"]:
            require(quest["quest"] not in owners, "Duplicate native binding quest owner")
            owners.add(quest["quest"])
            if quest["quest"] in originals:
                # Original journeys are checked against their own canonical index.
                # The chosen completion plan only projects the main Quest index.
                verify_original_journey(quest, originals[quest["quest"]])
                continue
            for stage in quest["stages"]:
                trigger = stage["trigger"]
                if trigger["kind"] != "npc_dialogue" or contribution:
                    continue
                key = (quest["quest"], stage["key"])
                require(key not in seen, "Duplicate registered TALK stage")
                seen.add(key)
                planned = stages.get(key)
                require(key[0] in definitions, "Registered TALK stage has no canonical quest owner")
                callbacks = [trigger["callback"]["key"]] + [c["key"] for c in trigger.get("alternatives", [])]
                reference = {"kind": "npc_dialogue", "document": relative,
                             "stage": stage["key"]}
                reference["callback" if len(callbacks) == 1 else "callbacks"] = callbacks[0] if len(callbacks) == 1 else callbacks
                if key == (recovery_quest, "restart-pursuit"):
                    recovery = reference
                    continue
                native_journey = NATIVE_JOURNEY_OWNERS.get(path.name) == key[0]
                if native_journey and (planned is None or stage["completes"] is True):
                    continue
                require(planned is not None, "Registered TALK stage has no canonical plan owner")
                if planned["event_identity_associations"]["kind"] != "talk":
                    continue  # Completion/other trigger consumers retain their own policy.
                result[key] = reference
    if recovery is not None:
        require((recovery_quest, "s1") in result,
                "Top of the City recovery has no canonical start dialogue")
        verify_talk_binding(
            root, definitions[recovery_quest], "restart-pursuit", recovery, recipe_stage_key="s1"
        )
    return result


def canonical_definitions(root):
    index = json.loads((root / "content/quests/definitions/index.json").read_text())
    return {row["definition"]["identity"]["key"]: row["definition"]
            for path in index["shards"]
            for row in json.loads((root / path).read_text())["records"]}


def apply_native_talk_bindings(root, plan, definitions):
    stages = {(record["quest"], stage["stage_key"]): stage
              for record in plan["records"] for stage in record["stages"]}
    paths = set()
    for (quest, key), reference in planned_talk_bindings(root, stages, definitions).items():
        stage = stages[(quest, key)]
        verify_talk_binding(root, definitions[quest], key, reference)
        stage["native_dispatch_binding"] = reference
        stage["runtime_enabled"] = True
        paths.add(reference["document"])
    return sorted(paths)
