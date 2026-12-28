"""Lane-only chosen programmes extend the adopted main QENGINE2 producer."""


def extend(root, callbacks, offers, inputs, pin, load_module):
    programmes = load_module(
        "questpc7_source_programmes",
        "tools/content-schema/quest-authoring/questpc7_outfit_programmes.py",
    )
    lane_callbacks = []
    selected = load_module(
        "questpc7_selected_rewards",
        "tools/content-schema/quest-authoring/questpc7_selected_rewards.py",
    )
    selected.append_golden(root, lane_callbacks, offers, inputs, pin)
    selected.append_friends(root, lane_callbacks, offers, inputs, pin)
    goblin = load_module(
        "questpc7_goblin_programme",
        "tools/content-schema/quest-authoring/questpc7_goblin_programme.py",
    )
    programme_tracks = goblin.append(root, lane_callbacks, inputs, pin, offers)
    selected.append_tokens(root, lane_callbacks, offers, inputs)
    selected.append_eligibility_starts(root, lane_callbacks, offers, inputs, pin)
    programmes.append(root, lane_callbacks, inputs, pin)
    formal_worlds = programmes.append_formal(root, lane_callbacks, inputs, pin)
    hidden = load_module(
        "questpc7_hidden_threats",
        "tools/content-schema/quest-authoring/questpc7_hidden_threats.py",
    )
    formal_worlds.extend(hidden.build(root))
    signs = load_module(
        "questpc7_goblin_signs",
        "tools/content-schema/quest-authoring/questpc7_goblin_signs.py",
    )
    formal_worlds.extend(signs.build(root))
    pond = load_module(
        "questpc7_goblin_pond",
        "tools/content-schema/quest-authoring/questpc7_goblin_pond.py",
    )
    formal_worlds.extend(pond.build(root))
    trunks = load_module(
        "questpc7_goblin_trunks",
        "tools/content-schema/quest-authoring/questpc7_goblin_trunks.py",
    )
    formal_worlds.extend(trunks.build(root))
    stalkers = load_module(
        "questpc7_goblin_stalkers",
        "tools/content-schema/quest-authoring/questpc7_goblin_stalkers.py",
    )
    stalker_objectives = stalkers.build(root)
    blood_brothers = load_module(
        "questpc7_blood_brothers",
        "tools/content-schema/quest-authoring/questpc7_blood_brothers.py",
    )
    blood_brothers_pin = "201189f871d23597b82caf88fd611454a2ddefb8"
    formal_worlds.extend(blood_brothers.build(root, blood_brothers_pin))
    lane_callbacks.extend(blood_brothers.reports(blood_brothers_pin))
    lane_callbacks.extend(blood_brothers.ashes(blood_brothers_pin))
    lane_callbacks.extend(blood_brothers.supplies(blood_brothers_pin))
    programme_tracks.extend(blood_brothers.tracks(blood_brothers_pin))
    offers.extend(blood_brothers.report_offers())
    encounters = load_module(
        "questpc7_encounters",
        "tools/content-schema/quest-authoring/questpc7_encounters.py",
    )
    formal_worlds.extend(encounters.worlds(root))
    hoist = load_module(
        "questpc7_hoist_programme",
        "tools/content-schema/quest-authoring/questpc7_hoist_programme.py",
    )
    hoist_worlds, hoist_bindings = hoist.build(root)
    formal_worlds.extend(hoist_worlds)
    hydra = load_module(
        "questpc7_hydra_programme",
        "tools/content-schema/quest-authoring/questpc7_hydra_programme.py",
    )
    hydra_worlds, hydra_objectives = hydra.build(root)
    formal_worlds.extend(hydra_worlds)
    hero = load_module(
        "questpc7_hero_programme",
        "tools/content-schema/quest-authoring/questpc7_hero_programme.py",
    )
    hero_worlds, hero_objectives = hero.build(root)
    formal_worlds.extend(hero_worlds)
    hero_shared = load_module(
        "questpc7_hero_shared",
        "tools/content-schema/quest-authoring/questpc7_hero_shared.py",
    )
    formal_worlds.extend(hero_shared.build(root, load_module))
    ferumbras = load_module(
        "questpc7_ferumbras_programme",
        "tools/content-schema/quest-authoring/questpc7_ferumbras_programme.py",
    )
    ferumbras_worlds, ferumbras_objectives = ferumbras.build(root)
    formal_worlds.extend(ferumbras_worlds)
    grave = load_module(
        "questpc7_grave_programme",
        "tools/content-schema/quest-authoring/questpc7_grave_programme.py",
    )
    grave_worlds, grave_objectives = grave.build(root)
    formal_worlds.extend(grave_worlds)
    grimvale = load_module(
        "questpc7_grimvale_programme",
        "tools/content-schema/quest-authoring/questpc7_grimvale_programme.py",
    )
    grimvale_worlds, grimvale_objectives, grimvale_callbacks = grimvale.build(root)
    formal_worlds.extend(grimvale_worlds)
    lane_callbacks.extend(grimvale_callbacks)
    heart = load_module(
        "questpc7_heart_programme",
        "tools/content-schema/quest-authoring/questpc7_heart_programme.py",
    )
    heart_worlds, heart_objectives, heart_callbacks = heart.build(root, inputs, pin)
    formal_worlds.extend(heart_worlds)
    lane_callbacks.extend(heart_callbacks)
    forgotten = load_module(
        "questpc7_forgotten_programme",
        "tools/content-schema/quest-authoring/questpc7_forgotten_programme.py",
    )
    forgotten_worlds, forgotten_objectives, forgotten_callbacks = forgotten.build(
        root, inputs, pin
    )
    formal_worlds.extend(forgotten_worlds)
    lane_callbacks.extend(forgotten_callbacks)
    smith = load_module(
        "questpc7_smith_programme",
        "tools/content-schema/quest-authoring/questpc7_smith_programme.py",
    )
    smith_worlds, smith_objectives = smith.build(root)
    formal_worlds.extend(smith_worlds)
    feaster = load_module(
        "questpc7_feaster_programme",
        "tools/content-schema/quest-authoring/questpc7_feaster_programme.py",
    )
    feaster_worlds, _, feaster_callbacks = feaster.build(root)
    formal_worlds.extend(feaster_worlds)
    lane_callbacks.extend(feaster_callbacks)
    offers.append(feaster.mission_offer())
    from questpc7_feaster_encounters import build as feaster_encounters, chapter_dialogue

    _, report, _ = feaster_encounters(root)
    lane_callbacks.extend(chapter_dialogue())
    lane_callbacks.append(report)
    main_keys = {row["key"] for row in callbacks}
    callbacks.extend(row for row in lane_callbacks if row["key"] not in main_keys)
    for row in formal_worlds:
        if row.get("outfit_reward") is not None:
            row.setdefault("effects", {})["outfit_reward"] = row.pop("outfit_reward")
    objectives = (
        encounters.objectives(root)
        + hydra_objectives
        + hero_objectives
        + ferumbras_objectives
        + grave_objectives
        + grimvale_objectives
        + heart_objectives
        + forgotten_objectives
        + stalker_objectives
        + smith_objectives
    )
    return formal_worlds, objectives, hoist_bindings, programme_tracks


def outputs(root, inputs, pin, load_module, lane):
    import json
    import sys

    from questpc7_feaster_encounters import outputs as feaster_outputs
    from questpc7_feaster_programme import PHASE_ROUTE_KEYS
    from questpc7_forgotten_programme import shared_deaths
    from questpc7_hidden_threats import fragment_alias

    encoded = lambda value: (
        json.dumps(value, ensure_ascii=False, indent=2) + "\n"
    ).encode()
    worlds, objectives, bindings, _ = lane
    phase_routes = [row for row in worlds if row["key"] in PHASE_ROUTE_KEYS]
    if (
        len(phase_routes) != 2
        or {row["key"] for row in phase_routes} != PHASE_ROUTE_KEYS
    ):
        raise ValueError("QUESTPC7_FEASTER_PHASE_OWNERSHIP_DRIFT")
    main_worlds = [row for row in worlds if row["key"] not in PHASE_ROUTE_KEYS]
    knowledge = load_module(
        "questpc7_knowledge",
        "tools/content-schema/quest-authoring/questpc7_knowledge.py",
    )
    props = load_module(
        "questpc7_props", "tools/content-schema/quest-authoring/questpc7_props.py"
    )
    planned_props = props.outputs(root)
    smith = load_module(
        "questpc7_smith_programme",
        "tools/content-schema/quest-authoring/questpc7_smith_programme.py",
    )
    smith.placements(root, planned_props)
    from questpc7_index_witness import rebind

    rebind(root, worlds, planned_props)
    sys.path.insert(0, str(root / "tools/content-migration"))
    from source_relocations import retain_quest_plan_citations

    main_worlds = retain_quest_plan_citations(main_worlds)
    objectives = retain_quest_plan_citations(objectives)
    return {
        **{path: encoded(data) for path, data in feaster_outputs(root).items()},
        "content/quests/native-reward-placement-aliases/r4_q115_hidden_threats.json": encoded(
            fragment_alias()
        ),
        "content/quests/questpc7-world-callbacks.json": encoded(
            {"schema": 1, "callbacks": main_worlds}
        ),
        "content/quests/world-callbacks/feaster-phase-routes.json": encoded(
            {"schema": 1, "callbacks": phase_routes}
        ),
        "content/quests/questpc7-death-objectives.json": encoded(
            {"schema": 1, "objectives": objectives, "shared": shared_deaths()}
        ),
        "content/quests/native-world-callback-bindings.json": encoded(
            {"schema": 1, "bindings": bindings}
        ),
        "content/quests/imbuement-knowledge.json": encoded(
            knowledge.build(root, inputs, pin)
        ),
        **planned_props,
    }
