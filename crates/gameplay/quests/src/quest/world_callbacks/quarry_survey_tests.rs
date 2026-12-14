use super::{Position, QuestStateCatalogue, Trigger, extend_callbacks, parse_with_provenance};
use std::collections::BTreeMap;

const SOURCE: &str = include_str!("quarry_survey_fixture.json");
const QUEST: &str = "oteryn:quest.authored.quarry_survey";
const TRACK: &str = "oteryn:quest-progress/quarry-survey/stage";

#[test]
fn quarry_survey_exit_is_unconditional_and_has_no_quest_transition() -> Result<(), String> {
    let rows = parse_with_provenance(SOURCE, true)?;
    let [entry, inspect, exit] = rows.as_slice() else {
        return Err("expected quarry entry, inspection and exit".into());
    };
    assert!(exit.key.ends_with("/exit"));
    assert!(rows.iter().all(|row| row.quest == QUEST));
    assert!(!exit.has_state());
    assert!(!exit.has_state_writes());
    assert!(!exit.requires_durable_commit());
    assert!(!exit.requires_world_admission);
    assert!(exit.admission.is_none() && exit.minimum_level.is_none());
    assert!(exit.passages.is_empty() && exit.offerings.is_empty() && exit.effects.is_empty());

    let start = super::super::QuestTrack {
        key: TRACK.to_owned(),
        quest: QUEST.to_owned(),
        initial: 0,
        min: 0,
        max: 3,
    };
    let catalogue = QuestStateCatalogue::new("content-1", vec![start], vec![])
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = extend_callbacks(catalogue, &rows)?;
    assert!(catalogue.transition(&exit.key).is_none());
    assert!(catalogue.transition(&entry.key).is_none());
    assert!(entry.is_read_only() && !entry.has_state_writes());
    let [gate] = entry.storage.as_slice() else {
        return Err("expected one quarry entry predicate".into());
    };
    assert_eq!(gate.track, TRACK);
    assert_eq!((gate.minimum, gate.maximum), (1, 3));

    let inspection = catalogue
        .transition(&inspect.key)
        .ok_or("inspection transition")?;
    assert!(inspect.requires_world_admission);
    for stage in 0..=3 {
        let stored = BTreeMap::from([(TRACK.to_owned(), stage)]);
        let changes = catalogue.evaluate(inspection, &stored, 0);
        if stage == 1 {
            let changes = changes.map_err(|error| format!("{error:?}"))?;
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].after, 2);
        } else {
            assert!(changes.is_err());
        }
    }
    Ok(())
}

#[test]
fn quarry_survey_step_arrivals_do_not_match_another_callback() -> Result<(), String> {
    let rows = parse_with_provenance(SOURCE, true)?;
    let [entry, inspect, exit] = rows.as_slice() else {
        return Err("expected quarry entry, inspection and exit".into());
    };
    let seam = |y, floor| Position { x: 32516, y, floor };
    assert_eq!(entry.selector.position, Some(seam(31028, -9)));
    assert_eq!(entry.teleport, Some(seam(31028, -10)));
    assert_eq!(
        inspect.selector.position,
        Some(Position {
            x: 32525,
            y: 31025,
            floor: -10
        })
    );
    assert!(inspect.teleport.is_none());
    assert_eq!(exit.selector.position, Some(seam(31030, -10)));
    assert_eq!(exit.teleport, Some(seam(31027, -9)));
    for route in [entry, exit] {
        assert_eq!(route.trigger, Trigger::StepIn);
        assert!(route.return_on_failure);
        assert!(route.failure_teleport.is_none());
        assert!(!route.effects.scripted_teleport);
        let arrival = route.teleport.ok_or("missing quarry landing")?;
        assert!(
            rows.iter()
                .all(|row| !row.selector.matches_position(arrival))
        );
    }
    Ok(())
}
