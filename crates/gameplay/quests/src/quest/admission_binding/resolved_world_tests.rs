use super::*;

#[test]
fn exact_journey_callbacks_share_published_tracks_under_world_admission() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [
        "oteryn:quest-callback/alawars-vault-cross-open-magic-wall",
        "oteryn:quest-callback/authored-bewitched/daily-restart",
        "oteryn:quest-callback/authored-bewitched/finish",
        "oteryn:quest-callback/authored-bewitched/ward",
        "oteryn:quest-callback/paradox-tower/native-skulls",
        "oteryn:quest-callback/koshei/tomb-entry",
    ] {
        let operation = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, operation, true, &callbacks)?;
        assert!(validate_resolved_world(catalogue, operation, false, &callbacks).is_err());
        let mut alias = operation.clone();
        alias.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &alias, true, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn threatened_dreams_preserves_the_exact_couple_and_treasure_openings() -> Result<(), String> {
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [
        "oteryn:quest-transition/threatened-dreams/aurita-start",
        "oteryn:quest-transition/threatened-dreams/cloak-offer",
        "oteryn:quest-transition/threatened-dreams/fairy-spell",
        "oteryn:quest-transition/threatened-dreams/maelyrra-fairies",
        "oteryn:quest-transition/threatened-dreams/maelyrra-fairies-report",
        "oteryn:quest-transition/threatened-dreams/maelyrra-vessels",
        "oteryn:quest-transition/threatened-dreams/taegen-start",
        "oteryn:quest-transition/threatened-dreams/tree-start",
        "oteryn:quest-transition/threatened-dreams/stone-start",
    ] {
        let transition = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, transition, false, &callbacks)?;

        let mut renamed = transition.clone();
        renamed.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &renamed, false, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn jack_retains_exact_npc_writes_to_the_zelos_passage_track() -> Result<(), String> {
    use crate::quest::{QuestComparison, grave_danger, loader};

    let source =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [grave_danger::START, grave_danger::ACCESS] {
        let transition = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, transition, false, &callbacks)?;

        let mut renamed = transition.clone();
        renamed.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &renamed, false, &callbacks).is_err());

        let mut modified = transition.clone();
        modified.effects[0].from = QuestComparison::Any;
        assert!(validate_resolved_world(catalogue, &modified, false, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn published_registry_does_not_exhaust_the_resolved_source_bound() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let base = world_callbacks::load()?;
    let bindings = catalogue.authored_bindings().ok_or("authored bindings")?;
    let callbacks = world_callbacks::load_for(catalogue)?;
    let door_routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-callbacks/cwdoor-world-routes.json"
    ))
    .map_err(|error| error.to_string())?;
    let door_routes = door_routes["callbacks"].as_array().ok_or("door routes")?;
    assert!(!door_routes.is_empty());
    for route in door_routes {
        assert!(base.iter().any(|callback| route["key"] == callback.key));
    }
    for key in [
        "oteryn:quest-callback/authored-quarry-survey/entry",
        "oteryn:quest-callback/authored-quarry-survey/inspect",
    ] {
        assert!(base.iter().any(|callback| callback.key == key));
    }
    // The train 8 registry (including both Gnomebase portals and the Marapur ramp)
    // also publishes train 9's skull pickup, twelve Unnatural Selection viewpoints
    // and train 5's World callbacks, including the Pocaro approach, plus Kroazur's entry
    // and Q03's three Insectoid costume claims, plus the four
    // Podzilla room actions, the four Sea Serpent and sixteen Spirithunters callbacks.
    // Poacher Caves and the Oramond survey add two callbacks each,
    // Wrath of the Emperor Payback adds its entrance, exit and lever,
    // Liquid Black adds the seashell, the east shortcut and three stairs,
    // the q115 integration 6 batch adds its own callbacks, and the
    // Q115 Tinder Box Chyllfroest and Pits of Inferno and Dreamer riddle and Spirit Grounds callbacks.
    // The seasonal Tinder Box summit entry (Crystal movements_prohibit_entry.lua, action 50000)
    // adds one more.
    // Against origin/staging ccf78b095d (2_261) the q115 train 2 merge adds ten: the
    // Machinery of War plans, three Hive insectoid claims,
    // the Liquid Black coordinates notes, the Kroazur entry, the Nightmare Isles
    // hunt start and three Nightmare Isles entries (Ankrahmun north, Darashia north and west).
    // q115 train 3 merged with origin/staging 1ba2acf1cc measures 2_431: train 3's own
    // Kroazur entry moved to train 4, so the train 2 entry is the only one.
    // q115 train 4 merged with origin/staging 80f20ad88d measures 2_451: the First
    // Dragon source callbacks (chests, treasure and annual-window entries) add 20.
    // q115 train 5 adds six: the three New Frontier prison callbacks and the three
    // Skeleton Decoration and Wedding Ring chest journey entries. q115 train 6 adds nine.
    // q116 adds the Krailos Floating Green Flask callback.
    // The Dream Courts additions, including the nexus portals, total 144: fifteen gates and
    // barriers without a safe release are withheld.
    // Gnome dailies add six and Forgotten Knowledge adds 68 authored callbacks.
    // Ferumbras' Ascension adds thirty elemental riddle callbacks (three gems, 24 lever
    // branches, three seal guards). Its blood well adds eleven (eight offerings, the statue,
    // the gate and the signet ring dig).
    // The four Grave Danger boss levers and the crackler room lever add five, the
    // Scarlett alcove wall one. The Grave Danger ways back on the city graves add thirteen.
    // Ferumbras adds sixteen basin phases and one bone flute callback.
    // The per-entry World documents are counted from their files.
    // Cults of Tibia adds twelve investigation and vortex callbacks.
    let entry_rows = crate::r4_entries::rows("world-callbacks", "callbacks")?.len();
    assert_eq!(base.len(), 2_768 + entry_rows);
    for key in [
        "oteryn:quest-callback/authored-make-believe-pocaro-approach",
        "oteryn:quest-callback/authored-windward-survey-entry",
        "oteryn:quest-callback/authored-windward-survey-inspect",
        "oteryn:quest-callback/authored-windward-survey-return",
        "oteryn:quest-callback/m01b/skeleton-decoration/s1/entry",
        "oteryn:quest-callback/m01b/skeleton-decoration/s2/entry",
        "oteryn:quest-callback/m01b/wedding-ring/s1/entry",
    ] {
        assert!(base.iter().any(|callback| callback.key == key));
    }
    // The authored bindings also admit train 9's two Temporal Tides lion statues,
    // the Small Ruby fire field, the lake panpipes, three present deliveries, five
    // sentient stones, the fly agaric, the fairy rescues, the light vessels,
    // the twelve swan pond placements and the eleven Podzilla journey callbacks.
    // Against origin/staging (148) the q115 train 2 merge adds 256: Within the Tides
    // 75, Threatened Dreams 69, Shards of a Broken Moon 42, Make Believe 35, 20 Years
    // a Cook 18, A Pirate's Death to Me 8, Annual Autumn Vintage 6, Bewitched 2 and
    // the Small Ruby 1. Awash adds three authored pump callbacks.
    // Kissing a Pig adds three authored World callbacks. q115 train 5 adds the six
    // Secret Service map-use and step-in stages (s2, s4, s5, s6, s7 and the
    // Technomancer lever). q115 train 6 adds fourteen. The binding entries are
    // counted from their files; a conversation or collection stage has no World row.
    let bound_rows = crate::r4_entries::rows("authored-bindings", "quests")?
        .iter()
        .filter_map(|quest| quest["stages"].as_array())
        .flatten()
        .filter(|stage| {
            matches!(
                stage["trigger"]["kind"].as_str(),
                Some("map_use" | "step_in")
            )
        })
        .count();
    // Bewitched adds one daily restart and Forgotten Knowledge adds seven map uses.
    assert_eq!(bindings.world_callbacks().count(), 441 + bound_rows);
    // The composed runtime registry returned by world_callbacks::load_for().
    // Poacher Caves, the Oramond survey, Payback Time and Liquid Black add
    // twelve callbacks; the q115 integration 2 and 6 batches add their own. q115
    // train 3's fifteen Kroazur entry callbacks moved to train 4. q115 train 4 adds
    // the 20 First Dragon source callbacks. Awash adds three. q115 train 5 adds six
    // base and six authored callbacks. q115 train 6 adds 22. q116 adds the Krailos
    // Floating Green Flask callback. Dream Courts, Gnome dailies, Forgotten Knowledge
    // and Bewitched add the shared and bound rows counted above. The four
    // Grave Danger boss levers and the crackler room lever add five, the Scarlett
    // alcove wall one, the Grave Danger ways back thirteen.
    assert_eq!(callbacks.len(), 3_208 + entry_rows + bound_rows);
    assert!(base.len() <= MAX_RESOLVED_CALLBACKS);
    assert!(bindings.world_callbacks().next().is_some());
    // The authored ring reset replaces its base callback in the composed registry.
    let base_reset = crate::quest::dreamer_death_ring::RESET;
    assert!(base.iter().any(|callback| callback.key == base_reset));
    assert!(!callbacks.iter().any(|callback| callback.key == base_reset));
    assert_eq!(
        callbacks.len(),
        base.iter()
            .filter(|callback| callback.key != base_reset)
            .count()
            + bindings.world_callbacks().count()
    );
    // The restored Twenty Miles routes remain part of the published set.
    assert_eq!(
        base.iter()
            .filter(|callback| callback.quest == "oteryn:quest.twenty_miles_beneath_the_sea_quest")
            .count(),
        44 + 30
    );
    let expected: BTreeSet<_> = base
        .iter()
        .filter(|callback| callback.key != base_reset)
        .chain(bindings.world_callbacks())
        .map(|callback| &callback.key)
        .collect();
    let keys: BTreeSet<_> = callbacks.iter().map(|callback| &callback.key).collect();
    assert_eq!(keys.len(), callbacks.len());
    assert_eq!(keys, expected);
    let transition = catalogue
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    validate_resolved_world(catalogue, transition, false, &callbacks)?;
    let mut substituted = callbacks.clone();
    substituted[0] = callbacks[1].clone();
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &substituted),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn embedded_fallback_rejects_a_duplicate_callback() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let transition = source
        .catalogue()
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|error| format!("{error:?}"))?;
    let mut callbacks = world_callbacks::load_for(&catalogue)?;
    validate_resolved_world(&catalogue, transition, false, &callbacks)?;

    callbacks[0] = callbacks[1].clone();
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &callbacks),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn resolved_source_and_combined_registry_keep_their_separate_bounds() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    let transition = catalogue
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let callback = callbacks.first().ok_or("published callback")?;
    let additional: Vec<_> = (0..=world_callbacks::MAX_CALLBACKS)
        .map(|index| {
            let mut callback = callback.clone();
            callback.key = format!("oteryn:quest-callback/resolved-bound-{index}");
            callback
        })
        .collect();
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &additional),
        Err("resolved World source bounds".into())
    );
    let mut oversized = world_callbacks::load()?;
    let existing: BTreeSet<_> = oversized.iter().map(|row| row.key.clone()).collect();
    let required = MAX_RESOLVED_CALLBACKS + 1 - oversized.len();
    let published = registry()?;
    oversized.extend(
        reward_callbacks::load()?
            .into_iter()
            .filter(|row| published.owners.contains_key(&row.key) && !existing.contains(&row.key))
            .take(required)
            .map(|row| {
                let mut extra = callback.clone();
                extra.key = row.key;
                extra
            }),
    );
    assert_eq!(oversized.len(), MAX_RESOLVED_CALLBACKS + 1);
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &oversized),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn embedded_fallback_accepts_the_registry_and_keeps_the_resolved_bounds() -> Result<(), String> {
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|error| format!("{error:?}"))?;
    assert!(catalogue.authored_world_callbacks().is_none());
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let transition = source
        .catalogue()
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let callbacks = world_callbacks::load_for(&catalogue)?;
    assert_eq!(callbacks, world_callbacks::load()?);
    validate_resolved_world(&catalogue, transition, false, &callbacks)?;

    let mut substituted = callbacks.clone();
    substituted[0].quest.push_str("-substituted");
    // The embedded loader caps the total length, so exercise the duplicate-key guard.
    substituted[0].key = callbacks[1].key.clone();
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &substituted),
        Err("resolved World source bounds".into())
    );
    let oversized = vec![callbacks[0].clone(); MAX_RESOLVED_CALLBACKS + 1];
    assert!(oversized.len() > MAX_RESOLVED_CALLBACKS);
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &oversized),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn resolved_world_owner_preserves_exact_binding_and_rejects_weaker_aliases() -> Result<(), String> {
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|e| format!("{e:?}"))?;
    let mut source = world_callbacks::load()?
        .into_iter()
        .find(|c| !c.storage.is_empty())
        .ok_or("fixture")?;
    source.key = "oteryn:quest-callback/m02-resolved-owner".into();
    source.quest = "oteryn:quest.m02_resolved_owner".into();
    source.native_rule = None;
    source.state_ops.clear();
    source.requires_world_admission = true;
    source.storage = vec![world_callbacks::Storage {
        add: None,
        read_only: false,
        set_if: None,
        track: "oteryn:quest-progress/m02-resolved-owner/stage".into(),
        minimum: 0,
        maximum: 1,
        set: 1,
        preserve: false,
        increment: false,
        at_least: false,
    }];
    let operation = world_callbacks::primary_transition(&source)?;
    assert!(
        validate(&operation, true).is_err(),
        "unknown bound operations remain closed by default"
    );
    validate_resolved_world(&catalogue, &operation, true, std::slice::from_ref(&source))?;
    assert!(
        validate_resolved_world(&catalogue, &operation, false, std::slice::from_ref(&source))
            .is_err()
    );
    let mut stripped = operation.clone();
    stripped.effects[0].effect = QuestEffectKind::Set(1);
    assert!(
        validate_resolved_world(&catalogue, &stripped, true, std::slice::from_ref(&source))
            .is_err()
    );
    stripped.key.push_str("-alias");
    assert!(
        validate_resolved_world(&catalogue, &stripped, true, std::slice::from_ref(&source))
            .is_err()
    );
    assert!(
        validate_resolved_world(
            &catalogue,
            &operation,
            true,
            &[source.clone(), source.clone()]
        )
        .is_err()
    );
    let published = registry()?;
    let protected = published
        .protected_tracks
        .iter()
        .next()
        .ok_or("published protected track")?;
    source.storage[0].track = protected.clone();
    assert!(
        validate_resolved_world(
            &catalogue,
            &world_callbacks::primary_transition(&source)?,
            true,
            &[source]
        )
        .is_err()
    );
    Ok(())
}
use super::*;

#[test]
fn exact_journey_callbacks_share_published_tracks_under_world_admission() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [
        "oteryn:quest-callback/alawars-vault-cross-open-magic-wall",
        "oteryn:quest-callback/authored-bewitched/daily-restart",
        "oteryn:quest-callback/authored-bewitched/finish",
        "oteryn:quest-callback/authored-bewitched/ward",
        "oteryn:quest-callback/paradox-tower/native-skulls",
        "oteryn:quest-callback/koshei/tomb-entry",
    ] {
        let operation = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, operation, true, &callbacks)?;
        assert!(validate_resolved_world(catalogue, operation, false, &callbacks).is_err());
        let mut alias = operation.clone();
        alias.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &alias, true, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn threatened_dreams_preserves_the_exact_couple_and_treasure_openings() -> Result<(), String> {
    let source = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [
        "oteryn:quest-transition/threatened-dreams/aurita-start",
        "oteryn:quest-transition/threatened-dreams/cloak-offer",
        "oteryn:quest-transition/threatened-dreams/fairy-spell",
        "oteryn:quest-transition/threatened-dreams/maelyrra-fairies",
        "oteryn:quest-transition/threatened-dreams/maelyrra-fairies-report",
        "oteryn:quest-transition/threatened-dreams/maelyrra-vessels",
        "oteryn:quest-transition/threatened-dreams/taegen-start",
        "oteryn:quest-transition/threatened-dreams/tree-start",
        "oteryn:quest-transition/threatened-dreams/stone-start",
    ] {
        let transition = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, transition, false, &callbacks)?;

        let mut renamed = transition.clone();
        renamed.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &renamed, false, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn jack_retains_exact_npc_writes_to_the_zelos_passage_track() -> Result<(), String> {
    use crate::quest::{QuestComparison, grave_danger, loader};

    let source =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    for key in [grave_danger::START, grave_danger::ACCESS] {
        let transition = catalogue.transition(key).ok_or(key)?;
        validate_resolved_world(catalogue, transition, false, &callbacks)?;

        let mut renamed = transition.clone();
        renamed.key.push_str("-alias");
        assert!(validate_resolved_world(catalogue, &renamed, false, &callbacks).is_err());

        let mut modified = transition.clone();
        modified.effects[0].from = QuestComparison::Any;
        assert!(validate_resolved_world(catalogue, &modified, false, &callbacks).is_err());
    }
    Ok(())
}

#[test]
fn published_registry_does_not_exhaust_the_resolved_source_bound() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let base = world_callbacks::load()?;
    let bindings = catalogue.authored_bindings().ok_or("authored bindings")?;
    let callbacks = world_callbacks::load_for(catalogue)?;
    let door_routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/world-callbacks/cwdoor-world-routes.json"
    ))
    .map_err(|error| error.to_string())?;
    let door_routes = door_routes["callbacks"].as_array().ok_or("door routes")?;
    assert!(!door_routes.is_empty());
    for route in door_routes {
        assert!(base.iter().any(|callback| route["key"] == callback.key));
    }
    for key in [
        "oteryn:quest-callback/authored-quarry-survey/entry",
        "oteryn:quest-callback/authored-quarry-survey/inspect",
    ] {
        assert!(base.iter().any(|callback| callback.key == key));
    }
    // The train 8 registry (including both Gnomebase portals and the Marapur ramp)
    // also publishes train 9's skull pickup, twelve Unnatural Selection viewpoints
    // and train 5's World callbacks, including the Pocaro approach, plus Kroazur's entry
    // and Q03's three Insectoid costume claims, plus the four
    // Podzilla room actions, the four Sea Serpent and sixteen Spirithunters callbacks.
    // Poacher Caves and the Oramond survey add two callbacks each,
    // Wrath of the Emperor Payback adds its entrance, exit and lever,
    // Liquid Black adds the seashell, the east shortcut and three stairs,
    // the q115 integration 6 batch adds its own callbacks, and the
    // Q115 Tinder Box Chyllfroest and Pits of Inferno and Dreamer riddle and Spirit Grounds callbacks.
    // The seasonal Tinder Box summit entry (Crystal movements_prohibit_entry.lua, action 50000)
    // adds one more.
    // Against origin/staging ccf78b095d (2_261) the q115 train 2 merge adds ten: the
    // Machinery of War plans, three Hive insectoid claims,
    // the Liquid Black coordinates notes, the Kroazur entry, the Nightmare Isles
    // hunt start and three Nightmare Isles entries (Ankrahmun north, Darashia north and west).
    // q115 train 3 merged with origin/staging 1ba2acf1cc measures 2_431: train 3's own
    // Kroazur entry moved to train 4, so the train 2 entry is the only one.
    // q115 train 4 merged with origin/staging 80f20ad88d measures 2_451: the First
    // Dragon source callbacks (chests, treasure and annual-window entries) add 20.
    // q115 train 5 adds six: the three New Frontier prison callbacks and the three
    // Skeleton Decoration and Wedding Ring chest journey entries. q115 train 6 adds nine.
    // q116 adds the Krailos Floating Green Flask callback.
    // The Dream Courts additions, including the nexus portals, total 159.
    // Gnome dailies add six and Forgotten Knowledge adds 68 authored callbacks.
    // Ferumbras' Ascension adds thirty elemental riddle callbacks (three gems, 24 lever
    // branches, three seal guards). Its blood well adds eleven (eight offerings, the statue,
    // the gate and the signet ring dig).
    // The four Grave Danger boss levers and the crackler room lever add five, the
    // Scarlett alcove wall one. The Grave Danger ways back on the city graves add thirteen.
    // Ferumbras adds sixteen basin phases and one bone flute callback.
    // The per-entry World documents are counted from their files.
    let entry_rows = crate::r4_entries::rows("world-callbacks", "callbacks")?.len();
    assert_eq!(base.len(), 2_771 + entry_rows);
    for key in [
        "oteryn:quest-callback/authored-make-believe-pocaro-approach",
        "oteryn:quest-callback/authored-windward-survey-entry",
        "oteryn:quest-callback/authored-windward-survey-inspect",
        "oteryn:quest-callback/authored-windward-survey-return",
        "oteryn:quest-callback/m01b/skeleton-decoration/s1/entry",
        "oteryn:quest-callback/m01b/skeleton-decoration/s2/entry",
        "oteryn:quest-callback/m01b/wedding-ring/s1/entry",
    ] {
        assert!(base.iter().any(|callback| callback.key == key));
    }
    // The authored bindings also admit train 9's two Temporal Tides lion statues,
    // the Small Ruby fire field, the lake panpipes, three present deliveries, five
    // sentient stones, the fly agaric, the fairy rescues, the light vessels,
    // the twelve swan pond placements and the eleven Podzilla journey callbacks.
    // Against origin/staging (148) the q115 train 2 merge adds 256: Within the Tides
    // 75, Threatened Dreams 69, Shards of a Broken Moon 42, Make Believe 35, 20 Years
    // a Cook 18, A Pirate's Death to Me 8, Annual Autumn Vintage 6, Bewitched 2 and
    // the Small Ruby 1. Awash adds three authored pump callbacks.
    // Kissing a Pig adds three authored World callbacks. q115 train 5 adds the six
    // Secret Service map-use and step-in stages (s2, s4, s5, s6, s7 and the
    // Technomancer lever). q115 train 6 adds fourteen. The binding entries are
    // counted from their files; a conversation or collection stage has no World row.
    let bound_rows = crate::r4_entries::rows("authored-bindings", "quests")?
        .iter()
        .filter_map(|quest| quest["stages"].as_array())
        .flatten()
        .filter(|stage| {
            matches!(
                stage["trigger"]["kind"].as_str(),
                Some("map_use" | "step_in")
            )
        })
        .count();
    // Bewitched adds one daily restart and Forgotten Knowledge adds seven map uses.
    assert_eq!(bindings.world_callbacks().count(), 441 + bound_rows);
    // The composed runtime registry returned by world_callbacks::load_for().
    // Poacher Caves, the Oramond survey, Payback Time and Liquid Black add
    // twelve callbacks; the q115 integration 2 and 6 batches add their own. q115
    // train 3's fifteen Kroazur entry callbacks moved to train 4. q115 train 4 adds
    // the 20 First Dragon source callbacks. Awash adds three. q115 train 5 adds six
    // base and six authored callbacks. q115 train 6 adds 22. q116 adds the Krailos
    // Floating Green Flask callback. Dream Courts, Gnome dailies, Forgotten Knowledge
    // and Bewitched add the shared and bound rows counted above. The four
    // Grave Danger boss levers and the crackler room lever add five, the Scarlett
    // alcove wall one, the Grave Danger ways back thirteen.
    assert_eq!(callbacks.len(), 3_211 + entry_rows + bound_rows);
    assert!(base.len() <= MAX_RESOLVED_CALLBACKS);
    assert!(bindings.world_callbacks().next().is_some());
    // The authored ring reset replaces its base callback in the composed registry.
    let base_reset = crate::quest::dreamer_death_ring::RESET;
    assert!(base.iter().any(|callback| callback.key == base_reset));
    assert!(!callbacks.iter().any(|callback| callback.key == base_reset));
    assert_eq!(
        callbacks.len(),
        base.iter()
            .filter(|callback| callback.key != base_reset)
            .count()
            + bindings.world_callbacks().count()
    );
    // The restored Twenty Miles routes remain part of the published set.
    assert_eq!(
        base.iter()
            .filter(|callback| callback.quest == "oteryn:quest.twenty_miles_beneath_the_sea_quest")
            .count(),
        44 + 30
    );
    let expected: BTreeSet<_> = base
        .iter()
        .filter(|callback| callback.key != base_reset)
        .chain(bindings.world_callbacks())
        .map(|callback| &callback.key)
        .collect();
    let keys: BTreeSet<_> = callbacks.iter().map(|callback| &callback.key).collect();
    assert_eq!(keys.len(), callbacks.len());
    assert_eq!(keys, expected);
    let transition = catalogue
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    validate_resolved_world(catalogue, transition, false, &callbacks)?;
    let mut substituted = callbacks.clone();
    substituted[0] = callbacks[1].clone();
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &substituted),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn embedded_fallback_rejects_a_duplicate_callback() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let transition = source
        .catalogue()
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|error| format!("{error:?}"))?;
    let mut callbacks = world_callbacks::load_for(&catalogue)?;
    validate_resolved_world(&catalogue, transition, false, &callbacks)?;

    callbacks[0] = callbacks[1].clone();
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &callbacks),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn resolved_source_and_combined_registry_keep_their_separate_bounds() -> Result<(), String> {
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = source.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    let transition = catalogue
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let callback = callbacks.first().ok_or("published callback")?;
    let additional: Vec<_> = (0..=world_callbacks::MAX_CALLBACKS)
        .map(|index| {
            let mut callback = callback.clone();
            callback.key = format!("oteryn:quest-callback/resolved-bound-{index}");
            callback
        })
        .collect();
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &additional),
        Err("resolved World source bounds".into())
    );
    let mut oversized = world_callbacks::load()?;
    let existing: BTreeSet<_> = oversized.iter().map(|row| row.key.clone()).collect();
    let required = MAX_RESOLVED_CALLBACKS + 1 - oversized.len();
    let published = registry()?;
    oversized.extend(
        reward_callbacks::load()?
            .into_iter()
            .filter(|row| published.owners.contains_key(&row.key) && !existing.contains(&row.key))
            .take(required)
            .map(|row| {
                let mut extra = callback.clone();
                extra.key = row.key;
                extra
            }),
    );
    assert_eq!(oversized.len(), MAX_RESOLVED_CALLBACKS + 1);
    assert_eq!(
        validate_resolved_world(catalogue, transition, false, &oversized),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn embedded_fallback_accepts_the_registry_and_keeps_the_resolved_bounds() -> Result<(), String> {
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|error| format!("{error:?}"))?;
    assert!(catalogue.authored_world_callbacks().is_none());
    let source = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let transition = source
        .catalogue()
        .transition("oteryn:quest-transition/kv/bear_chest3/chest")
        .ok_or("bear claim transition")?;
    let callbacks = world_callbacks::load_for(&catalogue)?;
    assert_eq!(callbacks, world_callbacks::load()?);
    validate_resolved_world(&catalogue, transition, false, &callbacks)?;

    let mut substituted = callbacks.clone();
    substituted[0].quest.push_str("-substituted");
    // The embedded loader caps the total length, so exercise the duplicate-key guard.
    substituted[0].key = callbacks[1].key.clone();
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &substituted),
        Err("resolved World source bounds".into())
    );
    let oversized = vec![callbacks[0].clone(); MAX_RESOLVED_CALLBACKS + 1];
    assert!(oversized.len() > MAX_RESOLVED_CALLBACKS);
    assert_eq!(
        validate_resolved_world(&catalogue, transition, false, &oversized),
        Err("resolved World source bounds".into())
    );
    Ok(())
}

#[test]
fn resolved_world_owner_preserves_exact_binding_and_rejects_weaker_aliases() -> Result<(), String> {
    let catalogue =
        super::super::super::QuestStateCatalogue::new("resolved-fixture", vec![], vec![])
            .map_err(|e| format!("{e:?}"))?;
    let mut source = world_callbacks::load()?
        .into_iter()
        .find(|c| !c.storage.is_empty())
        .ok_or("fixture")?;
    source.key = "oteryn:quest-callback/m02-resolved-owner".into();
    source.quest = "oteryn:quest.m02_resolved_owner".into();
    source.native_rule = None;
    source.state_ops.clear();
    source.requires_world_admission = true;
    source.storage = vec![world_callbacks::Storage {
        add: None,
        read_only: false,
        set_if: None,
        track: "oteryn:quest-progress/m02-resolved-owner/stage".into(),
        minimum: 0,
        maximum: 1,
        set: 1,
        preserve: false,
        increment: false,
        at_least: false,
    }];
    let operation = world_callbacks::primary_transition(&source)?;
    assert!(
        validate(&operation, true).is_err(),
        "unknown bound operations remain closed by default"
    );
    validate_resolved_world(&catalogue, &operation, true, std::slice::from_ref(&source))?;
    assert!(
        validate_resolved_world(&catalogue, &operation, false, std::slice::from_ref(&source))
            .is_err()
    );
    let mut stripped = operation.clone();
    stripped.effects[0].effect = QuestEffectKind::Set(1);
    assert!(
        validate_resolved_world(&catalogue, &stripped, true, std::slice::from_ref(&source))
            .is_err()
    );
    stripped.key.push_str("-alias");
    assert!(
        validate_resolved_world(&catalogue, &stripped, true, std::slice::from_ref(&source))
            .is_err()
    );
    assert!(
        validate_resolved_world(
            &catalogue,
            &operation,
            true,
            &[source.clone(), source.clone()]
        )
        .is_err()
    );
    let published = registry()?;
    let protected = published
        .protected_tracks
        .iter()
        .next()
        .ok_or("published protected track")?;
    source.storage[0].track = protected.clone();
    assert!(
        validate_resolved_world(
            &catalogue,
            &world_callbacks::primary_transition(&source)?,
            true,
            &[source]
        )
        .is_err()
    );
    Ok(())
}
