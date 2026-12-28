"""The outfit commission and the Roshamuul milestones that qualify it."""

OUTFIT_QUEST = "outfit_and_addon_quests"
QUEST = "roshamuul_quest"
PREFIX = "oteryn:quest-progress/roshamuul/dream-warden/"
OUTFIT = "oteryn:outfit.dream_warden"
OPENING_RAID = "raid:roshamuul.gaz_haragoth_opening"
OUTFIT_SOURCE = "https://www.tibiawiki.com.br/index.php?oldid=377767"
TASK_SOURCE = "https://www.tibiawiki.com.br/index.php?oldid=428136"

FANDOM = "https://tibia.fandom.com/wiki/Roshamuul_Quest/Spoiler#"
TEA_SOURCE = FANDOM + "A_Cup_of_Tea"
MEND_SOURCE = FANDOM + "Mend_What%27s_Broken"
OUTFIT_ORDER = "https://tibia.fandom.com/wiki/Dream_Warden_Outfits_Quest/Spoiler#Requirements"
SPOILER = "https://web.archive.org/web/20251001000000id_/https://tibia.fandom.com/wiki/Roshamuul_Quest/Spoiler"

PREREQUISITES = ("waters-of-life", "private-investigator", "mend-broken-dreams", "ancient-dreams")


def track(name):
    return PREFIX + name


def document_state(name, owner, source):
    return dict(key=track(name), quest="oteryn:quest." + owner, initial=0,
                min=0, max=1, writable=True, sources=[source])


def requirements(names):
    return [dict(track=track(name), minimum=1, maximum=1) for name in names]


TEA = (
    ("tea-cup", (33682, 32264, 9), 20186, 20094),
    ("tea-leaves", (33601, 32390, 7), 20186, 20190),
    ("tea-spoon", (33663, 32421, 7), 20186, 20189),
)
FACES = (
    ((33585, 32348, 7), 20032),
    ((33593, 32374, 7), 20044),
    ((33659, 32387, 7), 20041),
)
TRACES = ((33678, 32349, 8), (33698, 32351, 8), (33708, 32349, 8))
ITEM_IDS = {20029, 20047, 20062, 20094, 20138, 20139, 20189, 20190, 20210}


def npc_rows(declarations, callbacks, add, storage):
    # Both carried gestures consume the selected pair. The same Filled Cup
    # identity represents the blend before and after stirring.
    for name, source, target, witnesses, reply in (
        ("blend", 20190, 20094, [], "You put the tea leaves in the cup."),
        ("stir", 20189, 20210, ["blend", "spring-water"], "You stir the tea."),
    ):
        declarations.append(document_state(name, QUEST, TEA_SOURCE))
        add("q115-" + name, QUEST, "morax", [name], [storage(track(name), 0, 1)],
            take=[(source, 1), (target, 1)], give=(20210, 1),
            requires=requirements(witnesses), source=TEA_SOURCE)
        callbacks[-1].update(carried_item=f"oteryn:item.tibia.i{source}",
                             carried_target=f"oteryn:item.tibia.i{target}",
                             requires_premium=True, reply=[reply])

    for name, npc, words, witnesses, take, give, reply, source in (
        ("waters-of-life", "morax", ["guardian"], ["cistern-entrance", "cistern-exit"], [],
         None, ["The waters can flow again. Thank you."], TASK_SOURCE),
        ("private-investigator", "morax", ["parched"], ["stir", "pillow"], [(20210, 1)],
         (20062, 1), ["That tea has finally woken me up."], TEA_SOURCE),
        ("mend-broken-dreams", "dream_butterfly", ["mend"], [f"face-{i}" for i in range(1, 4)], [],
         None, ["Some brethren free, I thank thee! Nightmares, too, oh phoo, oh phoo. Oh well. Go to the southernmost here pond ...",
                "Use it to look beyond... take from the chest the essence and be blest!"], MEND_SOURCE),
        ("ancient-dreams", "morax", ["ancient"], [], [(20047, 3)],
         (20138, 1), ["These ancient dreams will help rebuild the city."], FANDOM + "Ancient_Dreams"),
    ):
        declarations.append(document_state(name, QUEST, TASK_SOURCE))
        ancient = name == "ancient-dreams"
        add("q115-" + name, QUEST, npc, words, [storage(track(name), 0, 1, maximum=int(ancient))],
            requires=requirements(witnesses), take=take, give=give, source=TASK_SOURCE)
        if source != TASK_SOURCE:
            callbacks[-1]["sources"].append(source)
        callbacks[-1].update(requires_premium=True, reply=reply, failure_reply=[
            "I still need your help with that task."
        ])

        if reward:
            source = SPOILER + ("#Ancient_Dreams" if ancient else "#A_Cup_of_Tea")
            callbacks[-1]["sources"].append(source)
        if ancient:
            stamp = document_state("ancient-dreams-reported", QUEST, source)
            stamp["max"] = 2**63 - 1
            declarations.append(stamp)
            callbacks[-1].update(per_occurrence_mint=True, state_ops=[{
                "track": stamp["key"],
                "from": {"kind": "elapsed_at_least", "seconds": 3 * 3600},
                "effect": {"kind": "set_now"},
            }])

    name = "base-outfit"
    declarations.append(document_state(name, OUTFIT_QUEST, OUTFIT_SOURCE))
    add("q115-dream-warden-base", OUTFIT_QUEST, "eruaran", ["base"],
        [storage(track(name), 0, 1)], outfit=("dream_warden", 0),
        requires=requirements(PREREQUISITES), source=OUTFIT_SOURCE)
    callbacks[-1].update(
        requires_premium=True,
        forbids_outfits=[OUTFIT],
        requires_raid_reset={"raid_key": OPENING_RAID},
        reply=["You have earned the Dream Warden outfit."],
        failure_reply=["Finish helping Morax and the Dream Butterfly, then return after the first defeat of Gaz'Haragoth and the following server save."],
    )


def world_rows(access, storage):
    rows = []

    def bind(name, at, appearance=None, item=None, tool=None, step=False):
        callback = access.callback(
            "authored-q115-" + name, QUEST, "step_in" if step else "use", "",
            at=access.position(*at), appearance=appearance,
        )
        callback["sources"] = ["oteryn-authored:q115-dream-warden/roshamuul-milestones", TASK_SOURCE]
        callback["storage"] = [storage(track(name), 0, 1)]
        callback["track_initials"] = {track(name): 0}
        if item is not None:
            callback["item_reward"] = dict(item=f"oteryn:item.tibia.i{item}", count=1, contents=[])
        if tool is not None:
            callback["requires_world_admission"] = True
            callback["item_on_target"] = dict(
                item=f"oteryn:item.tibia.i{tool}", count=1, replacement=None,
                target_replacement=None, selected_instance=True,
            )
        rows.append(callback)

    for name, at, appearance, item in TEA:
        bind(name, at, appearance, item=item)
    for i, (at, appearance) in enumerate(FACES, 1):
        bind(f"face-{i}", at, appearance, tool=20029)
    for i, at in enumerate(TRACES, 1):
        bind(f"trace-{i}", at, 20051, item=20047)
    # The retained cistern route provides entrance and guardian-exit witnesses.
    bind("cistern-entrance", (33666, 32273, 7), step=True)
    bind("cistern-exit", (33676, 32305, 7), step=True)
    bind("spring-water", (33733, 32287, 6), 20137, tool=20210)
    rows[-1]["item_on_target"]["reusable"] = True
    rows[-1]["sources"].extend([TEA_SOURCE, "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data/items/items.xml:40704"])
    return rows
