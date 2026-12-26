use super::*;
use crate::quest::{QuestRefusal, loader};
use std::collections::BTreeMap;

#[test]
fn a_malformed_document_is_refused() {
    assert_eq!(check(), Ok(()));
    assert!(parse("{").is_err());
    assert!(parse(r#"{"schema": 2, "npcs": []}"#).is_err());
}

#[test]
fn rottin_start_resets_only_its_three_source_tracks_atomically() -> Result<(), String> {
    let loaded = loader::load_embedded_quest_state("classic-test").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition("oteryn:quest-transition/classic/rottin-wood/start-disrepair")
        .ok_or("Rottin transition")?;
    let line = format!("{}questline", crate::quest::classic_talk::ROTTIN_STATE);
    assert_eq!(
        catalogue.evaluate(transition, &BTreeMap::new(), 1),
        Err(QuestRefusal::StageMismatch)
    );
    let before = BTreeMap::from([(line.clone(), 2)]);
    let changes = catalogue
        .evaluate(transition, &before, 1)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changes.len(), 3);
    assert_eq!(
        catalogue.evaluate(transition, &BTreeMap::from([(line, 3)]), 1),
        Err(QuestRefusal::StageMismatch)
    );
    Ok(())
}

#[test]
fn literal_replies_preserve_all_parts_and_fail_closed_on_unknown_branch() -> Result<(), String> {
    let herbs = reply("oteryn:npc.mr_morris", "line-173").ok_or("herbs reply")?;
    assert_eq!(herbs.len(), 2);
    assert!(herbs[0].contains("Dawnfire buds"));
    assert!(herbs[1].contains("light grey-brown sand"));
    assert!(reply("oteryn:npc.jerom", "line-69").is_some_and(|lines| lines.len() == 3));
    assert!(reply("oteryn:npc.mr_morris", "line-99999").is_none());
    assert!(reply("oteryn:npc.other", "line-173").is_none());
    Ok(())
}

#[test]
fn native_start_commits_both_herb_flags_and_refuses_stale_confirmation() -> Result<(), String> {
    // Donor qualification only: production excludes Dawnport (QUEST-FINISH).
    let loaded = loader::parse_quest_state(
        include_str!("../../../../../content/quests/dawnport-starts.json"),
        "classic-test",
    )
    .map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition("oteryn:quest-transition/classic/dawnport/start-the-rare-herb")
        .ok_or("herb transition")?;
    let changes = catalogue
        .evaluate(transition, &BTreeMap::new(), 1)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changes.len(), 2);
    let begun = BTreeMap::from([(
        "oteryn:quest-progress/quest/u10_55/dawnport/the_rare_herb".into(),
        2,
    )]);
    assert_eq!(
        catalogue.evaluate(transition, &begun, 1),
        Err(QuestRefusal::StageMismatch)
    );
    Ok(())
}

#[test]
fn logbook_start_checks_torn_book_and_does_not_clear_its_track() -> Result<(), String> {
    let loaded = loader::parse_quest_state(
        include_str!("../../../../../content/quests/dawnport-starts.json"),
        "classic-test",
    )
    .map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition("oteryn:quest-transition/classic/dawnport/start-logbook")
        .ok_or("logbook transition")?;
    let found = BTreeMap::from([(
        "oteryn:quest-progress/quest/u10_55/dawnport/torn_log_book".into(),
        1,
    )]);
    assert_eq!(
        catalogue.evaluate(transition, &found, 1),
        Err(QuestRefusal::StageMismatch)
    );
    assert!(catalogue.evaluate(transition, &BTreeMap::new(), 1).is_ok());
    Ok(())
}

#[test]
fn jerom_start_cannot_reset_a_returned_necklace() -> Result<(), String> {
    let loaded = loader::load_embedded_quest_state("classic-test").map_err(|e| format!("{e:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition("oteryn:quest-transition/classic/troll-sabotage/start")
        .ok_or("Jerom transition")?;
    for progress in 1..=3 {
        let stored = BTreeMap::from([(
            "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/questline".into(),
            progress,
        )]);
        assert_eq!(
            catalogue.evaluate(transition, &stored, 1),
            Err(QuestRefusal::StageMismatch)
        );
    }
    assert!(catalogue.evaluate(transition, &BTreeMap::new(), 1).is_ok());
    Ok(())
}
