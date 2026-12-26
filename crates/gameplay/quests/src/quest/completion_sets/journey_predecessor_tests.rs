use crate::quest::{authored_bindings::Bindings, loader, npc_rules, reward_callbacks};
use std::collections::BTreeMap;

#[test]
fn cael_and_eleonore_predecessors_resume_the_authored_routes() -> Result<(), String> {
    let empty = Bindings::parse_documents(&[])?;
    let previous = loader::load_embedded_quest_state_with_bindings("content-1", &empty)
        .map_err(|error| format!("{error:?}"))?;
    let active =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let active = active.catalogue();
    for (quest, transition, saved, now) in [
        (
            "oteryn:quest.the_new_frontier_quest",
            "oteryn:quest-reward/l2-cael-tome-2",
            "oteryn:quest-progress/quest/u8_54/the_new_frontier/tomeof_knowledge",
            72_000,
        ),
        (
            "oteryn:quest.the_shattered_isles_quest",
            "oteryn:quest-callback/authored-shattered-isles-ring",
            "oteryn:quest-progress/quest/u7_8/the_shattered_isles/the_governor_daughter",
            0,
        ),
    ] {
        let pin = previous.catalogue().definition_hash(quest).ok_or(quest)?;
        assert_ne!(active.definition_hash(quest), Some(pin));
        let mut progress = npc_rules::legacy_defaults(active, quest, &pin)
            .ok_or_else(|| format!("published pin for {quest}"))?
            .clone();
        progress.insert(saved.to_owned(), 1);
        let transition = active.transition(transition).ok_or(transition)?;
        if now != 0 {
            assert!(matches!(
                active.evaluate(transition, &progress, now - 1),
                Err(crate::quest::QuestRefusal::TomeDeliveryCooldown)
            ));
        }
        let changes = active
            .evaluate(transition, &progress, now)
            .map_err(|error| format!("{quest}: {error:?}"))?;
        assert!(
            changes
                .iter()
                .any(|change| change.track == saved && change.after == 2)
        );
        assert!(npc_rules::legacy_defaults(active, quest, &[0; 32]).is_none());
    }
    Ok(())
}

#[test]
fn ape_city_restores_amphorae_and_refreshes_an_expired_window() -> Result<(), String> {
    let active =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let active = active.catalogue();
    let prefix = "oteryn:quest-progress/chosen/ape-city/";
    let window = format!("{prefix}amphora-window");
    for number in 1..=4 {
        let key = format!("oteryn:quest-callback/authored-ape-city-amphora-{number}");
        let callback = active
            .authored_bindings()
            .ok_or("authored quests")?
            .world_callbacks()
            .find(|callback| callback.key == key)
            .ok_or_else(|| key.clone())?;
        assert_eq!(callback.effects.reset_after_ms, Some(300_000));
        assert_eq!(callback.effects.transform, Some(4996));
        let transition = active.transition(&key).ok_or(key)?;
        let saved = BTreeMap::from([
            (format!("{prefix}stage"), 11),
            (format!("{prefix}amphora-{number}"), 1),
            (window.clone(), 1000),
        ]);
        let updated = active
            .evaluate(transition, &saved, 1301)
            .map_err(|error| format!("retry: {error:?}"))?;
        assert!(
            updated
                .iter()
                .any(|change| change.track == window && change.after == 1301)
        );
    }
    Ok(())
}

#[test]
fn koshei_tomb_admits_a_character_with_the_pre_journey_quest_pin() -> Result<(), String> {
    let empty = Bindings::parse_documents(&[])?;
    let previous = loader::load_embedded_quest_state_with_bindings("content-1", &empty)
        .map_err(|error| format!("{error:?}"))?;
    let active =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let quest = "oteryn:quest.koshei_the_deathless_quest";
    let pin = previous
        .catalogue()
        .definition_hash(quest)
        .ok_or("old Koshei pin")?;
    let catalogue = active.catalogue();
    assert_ne!(catalogue.definition_hash(quest), Some(pin));
    let published = super::super::published_quest_pins::hash(
        b"1a1c543dbe511c3a5654d1385956224b7323243ace53fa5eb142e676361fc420",
    );
    for predecessor in [pin, published] {
        assert_eq!(
            npc_rules::legacy_defaults(catalogue, quest, &predecessor),
            Some(&BTreeMap::new())
        );
    }
    let transition = catalogue
        .transition("oteryn:quest-callback/koshei/tomb-entry")
        .ok_or("tomb entry")?;
    let stored = BTreeMap::from([
        (
            "oteryn:quest-progress/chosen-source/koshei_the_deathless_quest/s1".into(),
            4,
        ),
        ("oteryn:quest-progress/qnpcfx/koshei/amulet".into(), 2),
    ]);
    assert!(catalogue.evaluate(transition, &stored, 0).is_ok());
    Ok(())
}

#[test]
fn riddler_source_program_is_admitted_with_the_authored_paradox_route() -> Result<(), String> {
    let active =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let source = npc_rules::NpcRuleCatalog::runtime().map_err(|error| error.to_string())?;
    assert!(
        source
            .admitted_for_npc("oteryn:npc.riddler", active.catalogue())
            .map_err(|error| error.to_string())?
            .is_some()
    );
    Ok(())
}

#[test]
fn paradox_story_resumes_when_the_saved_character_has_no_hugo_mirror() -> Result<(), String> {
    let active =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = active.catalogue();
    let callbacks = reward_callbacks::load()?;
    let story = "oteryn:quest-progress/l6/paradox/story";
    let hugo = "oteryn:quest-progress/quest/u7_24/the_paradox_tower/the_feared_hugo";
    for (npc, stage) in [("zoltan", 1), ("padreia", 2), ("lubo", 3)] {
        let key = format!("oteryn:quest-reward/l6-paradox-{npc}");
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or("story NPC")?;
        let transition = catalogue
            .transition(&callback.key)
            .ok_or("story transition")?;
        let stored = BTreeMap::from([(story.into(), stage)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|error| format!("{error:?}"))?;
        assert!(
            changes
                .iter()
                .any(|change| change.track == hugo && change.after == stage + 1)
        );
    }
    Ok(())
}
