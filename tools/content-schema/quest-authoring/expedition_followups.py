"""Generate the personal Bewitched collections and Chakoya Iceberg patrol."""
import hashlib
import json

from engenc_asura_entry import DEFINITIONS, ROOT, read
from questpc_native_anchors import NativeAnchors


def bound(root, slug, sources, tracks, stages, **fields):
    quest = f"oteryn:quest.authored.{slug}"
    recipe = next(
        row["definition"]["recipe"] for row in read(root, DEFINITIONS)["records"]
        if row["definition"]["identity"]["key"] == quest
    )
    digest = hashlib.sha256(json.dumps(
        recipe, sort_keys=True, ensure_ascii=False, separators=(",", ":")
    ).encode()).hexdigest()
    return dict(quest=quest, recipe_sha256=digest, sources=sources, tracks=tracks,
                stages=stages, **fields)


def track(key, maximum):
    return dict(key=key, initial=0, minimum=0, maximum=maximum)


def state(key, before, after, **flags):
    return dict(track=key, minimum=before, maximum=before, set=after, **flags)


def stage(key, kind, field, value, *, completes=False):
    return dict(key=key, completes=completes, trigger={"kind": kind, field: value})


def bewitched(root):
    slug = "bewitched"
    prefix = "oteryn:quest-progress/authored/bewitched"
    survey, fangs, wood = (f"{prefix}/s{index}" for index in range(1, 4))
    source = "https://tibia.fandom.com/index.php?curid=50859&oldid=1190948"

    def collection(key, name, item, prior, progress):
        return stage(key, "collect", "collection", dict(
            key=f"oteryn:quest-collection/bewitched/{name}",
            items=[dict(item=f"oteryn:item.tibia.i{item}", count=3)],
            storage=[state(prior, 1, 1, preserve=True), state(progress, 0, 1)],
            sources=[source],
        ))

    armed, defended, claimed = (f"{prefix}/{suffix}" for suffix in ("armed", "s5", "s6"))
    clock = "oteryn:quest-progress/qready1-clock/qready1-bewitched-contribution"
    stages = [
        collection("s2", "spider-fangs", 8031, survey, fangs),
        collection("s3", "dry-wood", 11982, fangs, wood),
    ]
    result = bound(root, slug, [source], [
        *[track(k, 1) for k in (survey, fangs, wood, armed, defended, claimed)],
        dict(key=clock, initial=-1, minimum=-1, maximum=2**63 - 1),
    ], stages)

    def use(key, x, y, stack, guards, reply, **reward):
        position = dict(x=x, y=y, floor=-12)
        NativeAnchors(root).require(position, stack)
        appearance = stack[-1]
        return dict(
            key=f"oteryn:quest-callback/bewitched/{key}", quest=result["quest"], trigger="use",
            selector=dict(position=position, appearance=appearance, unique=None, action=None,
                          native=dict(position=position, ordinal=len(stack) - 1, appearance=appearance)),
            lever=None, reversible=False, passages=[], teleport=None, storage=guards,
            offerings=[], return_on_failure=False, failure_message=None,
            requires_world_admission=True, success_message=reply,
            sources=[source, f"canonical:{DEFINITIONS}:sha256:{result['recipe_sha256']}"],
            **reward,
        )

    witness = state(clock, 1, 1, preserve=True)
    witness["maximum"] = 2**63 - 1
    stages.extend([
        stage("s4-defense", "map_use", "callback", use(
            "defend-cauldron", 32732, 31935, [7272, 12023],
            [state(wood, 1, 1, preserve=True), witness, state(armed, 0, 1)],
            "The brew is ready. Defeat a Bane Bringer in the caves below.",
        )),
        stage("s5", "kill", "counter", dict(
            key="oteryn:quest-transition/native-kills/bewitched/bane-bringer",
            creature="oteryn:creature.bane_bringer", track=defended, gate=armed,
            gate_value=1, maximum=1,
            death_area=dict(minimum=[32718, 31940, 13], maximum=[32746, 31964, 13]),
        )),
        stage("s6", "map_use", "callback", use(
            "report-defense", 32732, 31934, [7272, 12120],
            [state(defended, 1, 1, preserve=True), state(claimed, 0, 1)],
            "You defended the brew. Your contribution has been recorded.",
            completes=True, experience=1000,
        ), completes=True),
    ])
    return result


def iceberg(root):
    slug = "chakoya_iceberg_mini_world_change"
    quest = f"oteryn:quest.authored.{slug}"
    prefix = f"oteryn:quest-progress/authored/{slug}"
    first, kills, chamber, finish = (f"{prefix}/s{index}" for index in range(1, 5))
    source = "https://tibia.fandom.com/index.php?curid=76213&oldid=887139"
    sources = [source, f"{DEFINITIONS}#/records/92/definition/recipe"]
    stages = [
        stage(f"s2-{species}", "kill", "counter", dict(
            key=f"oteryn:quest-transition/native-kills/iceberg/{species}",
            creature=f"oteryn:creature.chakoya_{species}",
            track=kills, gate=first, gate_value=1, maximum=3,
            death_area=dict(minimum=[32606, 32546, 5], maximum=[32643, 32574, 7]),
        ))
        for species in ("toolshaper", "tribewarden", "windcaller")
    ]
    # Inspect the existing igloo furniture after entering the chamber.
    position = dict(x=32620, y=32554, floor=-6)
    NativeAnchors(root).require(position, [799, 7107, 7163])
    result = bound(root, slug, sources, [track(first, 1), track(kills, 3),
                                        track(chamber, 1), track(finish, 1)], stages,
                   admission=dict(minimum_level=0, premium=True))
    callback = dict(
        key="oteryn:quest-callback/iceberg/patrol-report", quest=quest, trigger="use",
        selector=dict(position=position, appearance=7163, unique=None, action=None,
                      native=dict(position=position, ordinal=2, appearance=7163)),
        lever=None, reversible=False, passages=[], teleport=None,
        storage=[state(chamber, 1, 1, preserve=True), state(finish, 0, 1)],
        offerings=[], return_on_failure=False, failure_message=None,
        requires_world_admission=True, admission=dict(premium=True),
        completes=True, experience=500, success_message="You record the completed iceberg patrol.",
        sources=[*sources, f"canonical:{DEFINITIONS}:sha256:{result['recipe_sha256']}"],
    )
    stages.append(stage("s4", "map_use", "callback", callback, completes=True))
    return result


if __name__ == "__main__":
    for name, build in [("bewitched", bewitched), ("chakoya-iceberg", iceberg)]:
        path = ROOT / f"content/quests/authored-bindings/{name}.json"
        path.write_text(json.dumps(dict(schema=1, quests=[build(ROOT)]), indent=2) + "\n")
