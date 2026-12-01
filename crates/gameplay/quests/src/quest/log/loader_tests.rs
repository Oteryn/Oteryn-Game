#![allow(clippy::expect_used)]

use super::*;

#[test]
fn quest_log_content_loads_real_journals_and_records_unbound_entries() {
    let lowered =
        super::super::super::loader::load_embedded_quest_state("content-1").expect("state");
    let loaded = load_embedded_quest_log(&lowered).expect("real journal catalogue");
    assert!(loaded.content.active().quests().len() > 80);
    assert!(
        loaded
            .exclusions
            .iter()
            .all(|entry| entry.reason == "no admitted progress track")
    );
    // W15c now binds the Grizzly points/counters to the existing source missions.
    assert!(
        loaded
            .exclusions
            .iter()
            .all(|entry| entry.mission.as_deref() != Some("paw_and_fur_hunting_elite"))
    );
    // M03 admits the anniversary journal ahead of the existing alphabetical entries.
    assert_eq!(
        loaded.content.active().quests()[0].key,
        "oteryn:quest.25_years_of_tibia_quest"
    );
    let first = loaded
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == "oteryn:quest.a_father_s_burden_quest")
        .expect("existing birthday journal");
    assert_eq!(first.missions[0].name, "The Birthday Presents");
    assert!(
        matches!(&first.missions[0].journal, super::super::QuestJournal::PerStage(entries) if entries.len() == 2)
    );
    let source: serde_json::Value = serde_json::from_str(QUESTS).expect("source");
    // Source missions retain their order, except for the native Monk pilgrimage journal.
    for quest in source["quests"].as_array().expect("quests") {
        let key = quest["identity"]["key"]
            .as_str()
            .expect("key")
            .split_once(":quest/")
            .map(|(_, key)| format!("oteryn:quest.{key}"))
            .expect("source key");
        let Some(admitted) = loaded
            .content
            .active()
            .quests()
            .iter()
            .find(|q| q.key == key)
        else {
            assert!(
                loaded
                    .exclusions
                    .iter()
                    .any(|entry| entry.quest == key && entry.mission.is_none())
            );
            continue;
        };
        let expected: Vec<_> = if key == super::super::super::monk_shrines::QUEST {
            // The native Monk journal replaces The Invitation and Dawnport Shrines with
            // The Three-Fold Path plus the ten mainland shrines, in pilgrimage order.
            vec![
                "The Three-Fold Path",
                "Shrine of Guidance",
                "Shrine of Tranquility",
                "Shrine of Respect",
                "Shrine of Legacy",
                "Shrine of Empathy",
                "Shrine of Harmony",
                "Shrine of Power",
                "Shrine of Knowledge",
                "Shrine of Serenity",
                "Shrine of Eternity",
            ]
        } else if key == super::super::super::sea_serpent::QUEST {
            vec!["Fish for a Serpent", "The hunt for the Sea Serpent"]
        } else if key == "oteryn:quest.to_blind_the_enemy_quest" {
            // The donor has no journal mission for the independently bound Eroth route.
            assert!(admitted.shown_in_quest_log);
            assert_eq!(
                admitted.missions[0].track,
                "oteryn:quest-progress/to-blind-the-enemy/mission"
            );
            vec!["To Blind the Enemy"]
        } else if matches!(
            key.as_str(),
            "oteryn:quest.fury_gates_mini_world_change" | "oteryn:quest.grimvale_mini_world_change"
        ) {
            assert!(admitted.shown_in_quest_log);
            assert_eq!(admitted.kind, super::super::QuestLogKind::Storyline);
            vec![
                quest["display_name"]
                    .as_str()
                    .expect("personal programme title"),
            ]
        } else {
            quest["missions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|mission| {
                    !loaded.exclusions.iter().any(|entry| {
                        entry.quest == key && entry.mission.as_deref() == mission["key"].as_str()
                    }) && !(key == "oteryn:quest.tibia_tales"
                        && matches!(
                            mission["key"].as_str(),
                            Some("fish_for_a_serpent" | "the_hunt_for_the_sea_serpent")
                        ))
                })
                .map(|mission| mission["name"].as_str().expect("name"))
                .collect()
        };
        assert_eq!(
            admitted
                .missions
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn quest_log_content_rejects_corrupt_captured_prose() {
    let lowered =
        super::super::super::loader::load_embedded_quest_state("content-1").expect("state");
    let mut texts: serde_json::Value = serde_json::from_str(TEXTS).expect("texts");
    texts["texts"][0]["text"] = "corrupted".into();
    assert!(parse(QUESTS, &texts.to_string(), &lowered).is_err());
}

#[test]
fn nomads_cache_journey_registers_ordered_progress_rewards_and_journal() -> Result<(), String> {
    use super::super::super::{loader::load_embedded_quest_state, world_callbacks};
    let lowered = load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let quest = "oteryn:quest.authored.nomads_mini_world_change";
    let mut callbacks: Vec<_> = world_callbacks::load_for(lowered.catalogue())?
        .into_iter()
        .filter(|row| row.quest == quest)
        .collect();
    callbacks.sort_by_key(|row| row.storage[0].set);
    let log = load_embedded_quest_log(&lowered)?;
    let mission = &log
        .content
        .active()
        .quests()
        .iter()
        .find(|entry| entry.key == quest)
        .ok_or("Nomads journal")?
        .missions[0];
    let QuestJournal::PerStage(journal) = &mission.journal else {
        return Err("Nomads stage descriptions".into());
    };
    assert_eq!(journal.len(), callbacks.len());
    for (stage, row) in callbacks.iter().enumerate() {
        let stage = i64::try_from(stage).map_err(|e| e.to_string())?;
        assert_eq!(row.storage[0].track, mission.track);
        assert_eq!(
            (
                row.storage[0].minimum,
                row.storage[0].maximum,
                row.storage[0].set
            ),
            (stage - 1, stage - 1, stage)
        );
        assert!(
            row.world_change
                .as_deref()
                .is_some_and(|key| key.starts_with("nomads/"))
        );
        assert!(row.selector.action.is_some() && row.premium_required);
        assert_eq!(row.item_reward.is_some(), stage % 2 == 1);
        assert_eq!(row.completes, stage == mission.end_value);
    }
    let terminal = callbacks.last().ok_or("terminal callback")?;
    assert_eq!(terminal.achievements, ["oteryn:achievement/chest_robber"]);
    assert!(
        lowered
            .catalogue()
            .transition(&terminal.key)
            .ok_or("terminal transition")?
            .completes
    );
    Ok(())
}

#[test]
fn measuring_tibia_journal_uses_the_admitted_charos_report_track() -> Result<(), String> {
    use super::super::QuestJournal;

    let lowered = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let loaded = load_embedded_quest_log(&lowered)?;
    let journal = loaded
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == "oteryn:quest.authored.measuring_tibia_quest")
        .ok_or("missing Charos journal")?;
    assert!(journal.shown_in_quest_log);
    let mission = &journal.missions[0];
    assert_eq!(journal.start.as_ref(), Some(&(mission.track.clone(), 1)));
    assert!(matches!(&mission.journal, QuestJournal::PerStage(stages)
        if stages.keys().copied().eq(1..=4)));
    Ok(())
}

#[test]
fn arena_journal_admits_all_three_retained_missions() -> Result<(), String> {
    let lowered = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let loaded = load_embedded_quest_log(&lowered)?;
    let journal = loaded
        .content
        .active()
        .quests()
        .iter()
        .find(|quest| quest.key == "oteryn:quest.the_ultimate_challenges")
        .ok_or("missing arena journal")?;
    assert_eq!(journal.missions.len(), 3);
    assert_eq!(
        journal.start.as_ref(),
        Some(&(journal.missions[0].track.clone(), 1))
    );
    let mut progress = crate::quest::barbarian_arena::journal::RankProgress::default();
    for (index, mission) in journal.missions.iter().enumerate() {
        let rank = u8::try_from(index + 1).map_err(|error| error.to_string())?;
        assert_eq!(progress.track_value(&mission.track), Some(0));
        progress.observe(rank, rank - 1);
        assert_eq!(
            progress.track_value(&mission.track),
            Some(mission.start_value)
        );
        progress.observe(rank, rank);
        assert_eq!(
            progress.track_value(&mission.track),
            Some(mission.end_value)
        );
        assert!(matches!(&mission.journal, QuestJournal::PerStage(stages) if stages.len() == 2));
    }
    Ok(())
}
