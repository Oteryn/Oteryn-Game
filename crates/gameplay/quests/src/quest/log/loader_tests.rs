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
    let entries: Vec<_> = crate::r4_entries::rows("journals", "journals")
        .expect("journal entries")
        .iter()
        .map(|row| row["key"].as_str().expect("journal key").to_owned())
        .collect();
    assert_eq!(
        loaded
            .content
            .active()
            .quests()
            .iter()
            .map(|quest| &quest.key)
            .find(|key| !entries.contains(key))
            .map(String::as_str),
        Some("oteryn:quest.25_years_of_tibia_quest")
    );
    assert!(
        loaded
            .content
            .active()
            .quests()
            .is_sorted_by(|left, right| left.key < right.key)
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
    let chest_journals: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/chest-journey-journals.json"
    ))
    .expect("chest journey journals");
    let replacing: Vec<_> = crate::r4_entries::rows("journals", "journals")
        .expect("journal entries")
        .into_iter()
        .filter(|row| row["replaces_source"] == true)
        .collect();
    // Source missions retain their order, except where an entry journal replaces them.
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
            // The entry journal (r4_way_of_the_monk.json) replaces The Invitation and Dawnport
            // Shrines with The Three-Fold Path plus the ten mainland shrines, in pilgrimage order.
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
            // The source files both missions under Tibia Tales; the entry journal
            // (r4_sea_serpent.json) owns them.
            vec!["Fish for a Serpent", "The hunt for the Sea Serpent"]
        } else if key == "oteryn:quest.the_spirit_will_get_you_quest" {
            assert!(admitted.shown_in_quest_log);
            vec!["The Crone's Wills"]
        } else if key == "oteryn:quest.twenty_miles_beneath_the_sea_quest" {
            assert!(admitted.shown_in_quest_log);
            vec!["Mr Brandon's Request"]
        } else if key == "oteryn:quest.warmaster_outfits_quest" {
            assert!(admitted.shown_in_quest_log);
            vec!["Warmaster Outfit", "Nobori Addon", "Kabuto Addon"]
        } else if key == "oteryn:quest.wayfarer_outfits_quest" {
            assert!(admitted.shown_in_quest_log);
            vec!["Wayfarer Outfit", "Cape Addon", "Sedge Hat Addon"]
        } else if key == "oteryn:quest.liquid_black_quest" {
            // q115 train 2: the entry journal (r4_liquid_black.json) shows Visitor.
            vec!["Visitor"]
        } else if key == "oteryn:quest.machinery_of_war_quest" {
            // q115 train 2: the entry journal (r4_machinery_of_war.json) shows War Plans.
            vec!["War Plans"]
        } else if key == "oteryn:quest.between_the_lines_quest" {
            // q115 train 2: the entry journal (r4_between_the_lines.json) shows Inkwing.
            vec!["Inkwing"]
        } else if key == "oteryn:quest.feral_trappers_quest" {
            // q115 train 2: the entry journal (r4_feral_trappers.json) shows the Crocodile
            // Hunt.
            vec!["Crocodile Hunt"]
        } else if key == "oteryn:quest.within_the_tides_quest" {
            // q115 train 2: the entry journal (r4_within_the_tides.json) binds the authored
            // missions; the source has none.
            vec![
                "The Moonlight Aster's Letter",
                "Of Feathers and Flowers",
                "Coastal Concerns",
                "Timira the Many-Headed",
                "Candra's Wedding Omens",
                "Nihaka's Wedding Omens",
                "Star-Crossed Lovers",
                "Mountainous Matters",
                "The Moonfall Observatory",
                "The Moonlight Aster",
                "The Winter Bloom",
            ]
        } else if key == "oteryn:quest.nightmare_isles_mini_world_change" {
            // q115 train 2: the entry journal (r4_nightmare_isles.json) binds the three entrance
            // tracks and the island kill goal; the source has no missions.
            vec![
                "Nightmare River",
                "Nightmare Coast",
                "Nightmare in the Tar Pits",
                "Creatures of the Nightmare Isles",
            ]
        } else if key == "oteryn:quest.crystal_warlord_outfits_quest" {
            assert!(admitted.shown_in_quest_log);
            assert_eq!(admitted.kind, super::super::QuestLogKind::Storyline);
            vec![
                "Crystal Warlord Base Outfit",
                "Cape and Mask",
                "Shield and Club",
            ]
        } else if key == "oteryn:quest.pick_quest" {
            assert!(admitted.shown_in_quest_log);
            assert_eq!(admitted.kind, super::super::QuestLogKind::Storyline);
            assert_eq!(
                admitted.missions[0].track,
                super::super::super::pick_quest::TRACK
            );
            vec!["Al Dee's Pick"]
        } else if key == "oteryn:quest.to_blind_the_enemy_quest" {
            // The donor has no journal mission for the independently bound Eroth route.
            assert!(admitted.shown_in_quest_log);
            assert_eq!(
                admitted.missions[0].track,
                "oteryn:quest-progress/to-blind-the-enemy/mission"
            );
            vec!["To Blind the Enemy"]
        } else if let Some(journal) = chest_journals
            .as_array()
            .expect("chest journeys")
            .iter()
            .find(|journal| journal["quest"] == key.as_str())
        {
            // q115 train 5: the chest journey journal (log/loader.rs append_chest_journals)
            // replaces the source missions with its authored missions, in order.
            assert!(admitted.shown_in_quest_log);
            journal["missions"]
                .as_array()
                .expect("chest journey missions")
                .iter()
                .map(|mission| mission["name"].as_str().expect("mission name"))
                .collect()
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
        } else if key == "oteryn:quest.berserker_treasure_quest" {
            vec!["Orc Berserkers"]
        } else if key == "oteryn:quest.black_knight_quest" {
            vec!["Black Knight Villa", "Black Knight"]
        } else if key == "oteryn:quest.formal_dress_outfits_quest" {
            vec!["The Anniversary Exhibition"]
        } else if key == "oteryn:quest.cradle_of_monsters" {
            vec!["Access to the Laboratory", "Rhindeers"]
        } else if key == "oteryn:quest.the_ape_city_quest" {
            // Saves of the authored route and of the donor route each show their own mission.
            vec!["Hairycles' Missions", "Hairycles' Missions"]
        } else if key == "oteryn:quest.hidden_threats_quest" {
            vec!["Concealed Corym Chamber"]
        } else if key == "oteryn:quest.makeshift_warrior_outfits_quest" {
            vec!["Makeshift Warrior Outfit"]
        } else if let Some(journal) = replacing
            .iter()
            .find(|journal| journal["key"] == key.as_str())
        {
            // The entry journal replaces the source missions with its own, in order.
            journal["missions"]
                .as_array()
                .expect("entry journal missions")
                .iter()
                .map(|mission| mission["name"].as_str().expect("mission name"))
                .collect()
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
                // The Sea Serpent entry journal takes these two Tibia Tales missions.
                .filter(|mission| {
                    key != "oteryn:quest.tibia_tales"
                        || !mission["progress"].as_str().is_some_and(|progress| {
                            progress.ends_with("/the_hunt_for_the_sea_serpent/fish_for_aserpent")
                                || progress.ends_with("/the_hunt_for_the_sea_serpent/quest_line")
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
    assert!(
        parse(
            QUESTS,
            &texts.to_string(),
            crate::r4_entries::R4_JOURNALS,
            &lowered
        )
        .is_err()
    );
}

#[test]
fn quest_log_content_names_the_entry_document_of_a_refused_journal() {
    const NAME: &str = "r4_refused.json";
    let lowered =
        super::super::super::loader::load_embedded_quest_state("content-1").expect("state");
    let valid = json_file("r4_quarry_survey.json");
    let load = |document: &serde_json::Value| {
        parse(QUESTS, TEXTS, &[(NAME, &document.to_string())], &lowered)
    };
    let loaded = load(&valid).expect("unchanged entry journal");
    let quests = loaded.content.active().quests();
    assert!(quests.iter().any(|quest| {
        quest.key == "oteryn:quest.authored.quarry_survey" && quest.title == "Quarry Survey"
    }));
    for (pointer, bytes) in [
        ("/journals/0/title", 0),
        ("/journals/0/title", 129),
        ("/journals/0/missions/0/name", 0),
        ("/journals/0/missions/0/name", 129),
        ("/journals/0/missions/0/stages/1/text", 1025),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(pointer).expect(pointer) = "x".repeat(bytes).into();
        let error = load(&bad).err().unwrap_or_default();
        assert!(error.starts_with(NAME), "{pointer} {bytes}: {error}");
    }
}

fn json_file(name: &str) -> serde_json::Value {
    let (_, text) = crate::r4_entries::R4_JOURNALS
        .iter()
        .find(|(entry, _)| *entry == name)
        .expect("journal entry");
    serde_json::from_str(text).expect("journal document")
}

#[test]
fn quarry_survey_preserves_drift_watch_and_completed_journal() {
    use crate::quest::log::{QuestLogFacts, QuestLogState};
    use crate::quest::{loader, reward_callbacks, world_callbacks};
    use std::collections::BTreeMap;

    struct QuarryFacts<'a> {
        quest: &'a str,
        track: &'a str,
        stage: i64,
    }

    impl QuestLogFacts for QuarryFacts<'_> {
        fn track_value(&self, track: &str) -> Option<i64> {
            (track == self.track && self.stage > 0).then_some(self.stage)
        }

        fn quest_state(&self, quest: &str) -> Option<QuestLogState<'_>> {
            (quest == self.quest && self.stage > 0).then_some(QuestLogState {
                pinned_content_revision: "content-1",
                completed: self.stage == 3,
            })
        }
    }

    let lowered = loader::load_embedded_quest_state("content-1").expect("state catalogue");
    let catalogue = lowered.catalogue();
    let callbacks = reward_callbacks::offered_for(catalogue).expect("NPC callbacks");
    let world = world_callbacks::load_for(catalogue).expect("World callbacks");
    let quest = "oteryn:quest.authored.quarry_survey";
    let track = "oteryn:quest-progress/quarry-survey/stage";
    let assign = "oteryn:quest-reward/quarry-survey/accept";
    let inspect = "oteryn:quest-callback/authored-quarry-survey/inspect";
    let report = "oteryn:quest-reward/quarry-survey/report";
    for key in [assign, report] {
        let callback = callbacks.iter().find(|row| row.key == key).expect(key);
        assert_eq!(callback.npc, "oteryn:npc.neris_vale");
    }
    for (keyword, expected) in [
        ("survey", "oteryn:quest-reward/drift-watch-start"),
        ("survey report", "oteryn:quest-reward/drift-watch-report"),
        ("quarry survey", assign),
        ("quarry report", report),
    ] {
        let selected = callbacks
            .iter()
            .filter(|row| {
                row.npc == "oteryn:npc.neris_vale" && row.topic == 0 && row.matches_keyword(keyword)
            })
            .map(|row| row.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(selected, [expected]);
    }
    let entry = "oteryn:quest-callback/authored-quarry-survey/entry";
    let gate = world.iter().find(|row| row.key == entry).expect(entry);
    assert!(gate.is_read_only());
    assert_eq!(
        gate.selector.position,
        Some(world_callbacks::Position {
            x: 32516,
            y: 31028,
            floor: -9
        })
    );
    assert_eq!(
        gate.teleport,
        Some(world_callbacks::Position {
            x: 32516,
            y: 31028,
            floor: -10
        })
    );
    assert!(catalogue.transition(entry).is_none());
    let guard = &gate.storage[0];
    assert_eq!(
        (guard.track.as_str(), guard.minimum, guard.maximum),
        (track, 1, 3)
    );
    let marker = world.iter().find(|row| row.key == inspect).expect(inspect);
    assert_eq!(marker.trigger, world_callbacks::Trigger::StepIn);
    assert_eq!(
        marker.selector.position,
        Some(world_callbacks::Position {
            x: 32525,
            y: 31025,
            floor: -10,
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
    let (index, journal) = loaded
        .content
        .active()
        .quests()
        .iter()
        .enumerate()
        .find(|(_, row)| row.key == quest)
        .expect("Quarry Survey journal");
    assert_eq!(journal.start, Some((track.into(), 1)));
    assert_eq!(journal.missions[0].end_value, 3);
    assert!(!journal.hide_when_completed);
    let index = u32::try_from(index).expect("Quarry Survey index");
    let mut facts = QuarryFacts {
        quest,
        track,
        stage: 0,
    };
    assert!(loaded.content.line(&facts, index).is_none());
    for (stage, expected) in [(1, "inspect"), (2, "Report"), (3, "logged")] {
        facts.stage = stage;
        let line = loaded
            .content
            .line(&facts, index)
            .expect("Quarry Survey line");
        assert_eq!(line.completed, stage == 3);
        assert_eq!(line.missions.len(), 1);
        assert_eq!(line.missions[0].done, stage == 3);
        assert!(line.missions[0].text.contains(expected));
    }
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
fn battle_axe_lists_only_after_its_claim() -> Result<(), Box<dyn std::error::Error>> {
    let lowered = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let log = load_embedded_quest_log(&lowered)?;
    let battle_axe = log
        .content
        .active()
        .quests()
        .iter()
        .find(|entry| entry.key == "oteryn:quest.battle_axe_quest")
        .ok_or("Battle Axe journal entry")?;
    assert_eq!(
        battle_axe
            .start
            .as_ref()
            .map(|(track, value)| (track.as_str(), *value)),
        Some(("oteryn:quest-progress/kv/battleaxe/claimed", 1)),
    );
    assert_eq!(battle_axe.kind, QuestLogKind::Storyline);
    assert!(battle_axe.shown_in_quest_log);
    assert!(!battle_axe.hide_when_completed);
    Ok(())
}

// A single-track journal stays visible for every stage its route writes.
#[test]
fn single_track_journals_cover_every_written_stage() -> Result<(), Box<dyn std::error::Error>> {
    fn written(value: &serde_json::Value, track: &str, out: &mut Vec<i64>) {
        match value {
            serde_json::Value::Object(map) => {
                if map.get("track").and_then(|key| key.as_str()) == Some(track)
                    && let Some(set) = map.get("set").and_then(serde_json::Value::as_i64)
                {
                    out.push(set);
                }
                map.values().for_each(|child| written(child, track, out));
            }
            serde_json::Value::Array(items) => {
                items.iter().for_each(|child| written(child, track, out));
            }
            _ => {}
        }
    }
    let lowered = super::super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let log = load_embedded_quest_log(&lowered)?;
    for (quest, track, documents) in [
        (
            super::super::super::podzilla::QUEST,
            super::super::super::podzilla::TRACK,
            &[
                include_str!("../../../../../../content/quests/authored-bindings/podzilla.json"),
                include_str!(
                    "../../../../../../content/quests/npc-callbacks/podzilla-rathleton.json"
                ),
            ][..],
        ),
        (
            "oteryn:quest.warmaster_outfits_quest",
            "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline",
            &[
                include_str!(
                    "../../../../../../content/quests/authored-bindings/the-new-frontier.json"
                ),
                include_str!("../../../../../../content/quests/shared-outfit-callbacks.json"),
            ][..],
        ),
        (
            "oteryn:quest.twenty_miles_beneath_the_sea_quest",
            "oteryn:quest-progress/qc/twenty_miles/stage",
            &[
                include_str!("../../../../../../content/quests/npc-callbacks/qc-twenty-miles.json"),
                include_str!(
                    "../../../../../../content/quests/world-callbacks/qc-twenty-miles.json"
                ),
            ][..],
        ),
    ] {
        let journal = log
            .content
            .active()
            .quests()
            .iter()
            .find(|entry| entry.key == quest)
            .ok_or("single-track journal")?;
        let mut stages = Vec::new();
        for document in documents {
            written(&serde_json::from_str(document)?, track, &mut stages);
        }
        let start = journal.start.as_ref().map_or(1, |(_, value)| *value);
        assert!(
            stages.iter().any(|stage| *stage > 2),
            "{quest}: route stages"
        );
        for stage in stages.into_iter().filter(|stage| *stage >= start) {
            assert!(
                journal.missions.iter().any(|mission| mission.track == track
                    && (mission.start_value..=mission.end_value).contains(&stage)
                    && mission.journal.entry(stage).is_some()),
                "{quest}: stage {stage} has no journal line"
            );
        }
    }
    Ok(())
}

#[test]
fn braindeath_has_an_admitted_guardian_and_journal() -> Result<(), String> {
    use crate::quest::{death_objectives, loader::load_embedded_quest_state};
    let key = "oteryn:quest.authored.braindeath_quest";
    let state = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let log = load_embedded_quest_log(&state)?;
    let guardian = death_objectives::load()?.iter().any(|objective| {
        objective.quest == key
            && objective.creature == "oteryn:creature.braindeath"
            && objective.guardian.is_some()
    });
    let journal = log
        .content
        .active()
        .quests()
        .iter()
        .any(|quest| quest.key == key && quest.shown_in_quest_log && quest.missions.len() == 2);
    assert_eq!((guardian, journal), (true, true));
    let previous = crate::quest::published_quest_pins::hash(
        b"4e9b33f69585e0ce52302cfb0f018fd66c2864a6aec3259b2fc80757cf818940",
    );
    assert!(crate::quest::npc_rules::legacy_defaults(state.catalogue(), key, &previous).is_some());
    Ok(())
}
