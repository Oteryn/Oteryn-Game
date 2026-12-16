//! EVENTS-WORLD-1 selection sources and basic reset-boundary announcement rules.
pub mod bindings;
pub mod breach;
pub mod content;
pub mod contribution;
pub mod counter;
pub mod daily;
pub mod decision;
pub mod escort;
pub mod fishing;
pub mod owner;
pub mod phase;
pub mod recipes;
pub mod rotating_passage;
pub mod rounds;
pub mod rules;
pub mod scenario;
pub mod scheduled;
pub mod seasonal;
pub mod timed_objects;
pub mod variants;

#[test]
fn seasonal_occurrences_follow_save_windows_and_keep_identity() {
    use crate::seasonal::{KINGSDAY, LAST_CREEP, SPRING, TINDER_BOX, at_save};
    let world = [7; 16];
    let occurrence = |key: &str, epoch, year, month, day| {
        at_save(&world, epoch, year, month, day)
            .into_iter()
            .find(|event| event.key == key)
            .map(|event| event.id)
    };
    for (key, start, end) in [
        (SPRING, (4, 16), (4, 22)),
        (TINDER_BOX, (4, 1), (5, 1)),
        (LAST_CREEP, (4, 20), (4, 24)),
    ] {
        let first = occurrence(key, 1, 2026, start.0, start.1);
        assert!(first.is_some());
        assert_eq!(first, occurrence(key, 2, 2026, end.0, end.1));
        assert_ne!(first, occurrence(key, 3, 2027, start.0, start.1));
        assert!(occurrence(key, 4, 2026, end.0, end.1 + 1).is_none());
    }
    for month in [3, 9, 10] {
        assert!(occurrence(LAST_CREEP, 1, 2026, month, 20).is_none());
    }
    let rolls: Vec<_> = (1..=1000)
        .filter_map(|epoch| occurrence(KINGSDAY, epoch, 2026, 1, 1))
        .collect();
    assert!(rolls.len() > 1 && rolls.len() < 1000);
    assert_ne!(rolls[0], rolls[1]);
}

#[test]
fn daily_recipes_bind_epoch_and_preserve_exit_passages() -> Result<(), &'static str> {
    use crate::recipes::{Selected, definitions};
    let world = [17; 16];
    let first = Selected::roll(&world, 1)?;
    assert!(first.validate() && first.installed());
    assert_eq!(first, Selected::roll(&world, 1)?);
    assert_ne!(first, Selected::roll(&world, 2)?);
    let defs = definitions()?;
    assert_eq!(defs.len(), 7);
    let rolls = (1..=256)
        .map(|epoch| Selected::roll(&world, epoch))
        .collect::<Result<Vec<_>, _>>()?;
    for def in defs {
        assert!(rolls.iter().any(|selected| selected.variant(def).is_some()));
        for portal in def
            .variants
            .iter()
            .flat_map(|v| &v.portals)
            .filter(|p| p.exit)
        {
            assert!(first.passage(portal.position).is_some());
        }
    }
    Ok(())
}
