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
                    })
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
fn lantern_standard_requires_inspection_and_keeps_its_completed_journal() {
    use crate::quest::{loader, reward_callbacks, world_callbacks};
    use std::collections::BTreeMap;

    let lowered = loader::load_embedded_quest_state("content-1").expect("state catalogue");
    let catalogue = lowered.catalogue();
    let callbacks = reward_callbacks::offered_for(catalogue).expect("NPC callbacks");
    let world = world_callbacks::load_for(catalogue).expect("World callbacks");
    let quest = "oteryn:quest.authored.lantern_standard";
    let track = "oteryn:quest-progress/lantern-standard/stage";
    let assign = "oteryn:quest-reward/lantern-standard/assign";
    let inspect = "oteryn:quest-callback/authored-lantern-standard/inspect";
    let report = "oteryn:quest-reward/lantern-standard/report";
    for key in [assign, report] {
        let callback = callbacks.iter().find(|row| row.key == key).expect(key);
        assert_eq!(callback.npc, "oteryn:npc.zella_fenwick");
    }
    let marker = world.iter().find(|row| row.key == inspect).expect(inspect);
    assert_eq!(marker.trigger, world_callbacks::Trigger::StepIn);
    assert_eq!(
        marker.selector.position,
        Some(world_callbacks::Position {
            x: 32555,
            y: 32490,
            floor: -7,
        })
    );

    for (stage, allowed) in [
        (0, Some(assign)),
        (1, Some(inspect)),
        (2, Some(report)),
        (3, None),
    ] {
        let state = BTreeMap::from([(track.to_owned(), stage)]);
        for key in [assign, inspect, report] {
            let transition = catalogue.transition(key).expect(key);
            assert_eq!(transition.quest, quest);
            assert_eq!(transition.completes, key == report);
            let decision = catalogue.evaluate(transition, &state, 0);
            assert_eq!(decision.is_ok(), allowed == Some(key), "{stage}: {key}");
            if let Ok(changes) = decision {
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].after, stage + 1);
            }
        }
    }

    let loaded = load_embedded_quest_log(&lowered).expect("production journal");
    let journal = loaded
        .content
        .active()
        .quests()
        .iter()
        .find(|row| row.key == quest)
        .expect("Lantern Standard journal");
    assert_eq!(journal.start, Some((track.into(), 1)));
    assert_eq!(journal.missions[0].end_value, 3);
    assert!(!journal.hide_when_completed);
}
