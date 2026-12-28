//! One row of every donor travel family, parsed by the loader that reads the real rows.
use super::*;

const ROWS: &str = include_str!("travel_rows_fixture.json");

fn document() -> Result<serde_json::Value, String> {
    serde_json::from_str(ROWS).map_err(|error| error.to_string())
}

fn row(document: &serde_json::Value, key: &str) -> Result<serde_json::Value, String> {
    document["callbacks"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["key"].as_str().is_some_and(|k| k.ends_with(key)))
        })
        .cloned()
        .ok_or_else(|| format!("fixture row {key}"))
}

fn author(rows: Vec<serde_json::Value>) -> Result<Vec<Callback>, String> {
    parse(&serde_json::json!({"schema": 1, "callbacks": rows}).to_string())
}

#[test]
fn every_travel_family_row_is_accepted() -> Result<(), String> {
    let rows = parse(ROWS)?;
    assert_eq!(rows.len(), 11);
    let stateless = rows.iter().filter(|row| !row.has_state()).count();
    assert_eq!(
        stateless, 6,
        "a plain passage reads and writes no quest row"
    );
    Ok(())
}

/// Crystal movements/teleport/shrine_exit.lua:1-15,38-46.
#[test]
fn a_shrine_exit_lands_in_the_stored_town_or_at_home() -> Result<(), String> {
    let document = document()?;
    let town = row(&document, "shrine-exit-ice-west-carlin")?;
    let mut rows = vec![row(&document, "shrine-exit-ice-west-home")?];
    for index in 1..=13 {
        let mut next = town.clone();
        next["key"] =
            serde_json::json!(format!("oteryn:quest-callback/travel/shrine-exit-{index}"));
        next["storage"][0]["minimum"] = serde_json::json!(index);
        next["storage"][0]["maximum"] = serde_json::json!(index);
        next["storage"][0]["set"] = serde_json::json!(index);
        next["teleport"]["x"] = serde_json::json!(32360 + index);
        rows.push(next);
    }
    let rows = author(rows)?;
    let track = rows[0].storage[0].track.clone();
    let catalogue = QuestStateCatalogue::new(
        "travel-rows",
        vec![QuestTrack {
            key: track.clone(),
            quest: rows[0].quest.clone(),
            initial: 0,
            min: -1,
            max: 13,
        }],
        Vec::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let candidates: Vec<_> = rows.iter().collect();
    for stored in 0..=13_i64 {
        let values = BTreeMap::from([(track.clone(), stored)]);
        let selected =
            select_storage_phase(&candidates, &values, &catalogue)?.ok_or("one shrine phase")?;
        assert_eq!(selected.effects.return_home, stored == 0);
        assert_eq!(
            selected.teleport.map(|to| i64::from(to.x)),
            (stored != 0).then_some(32360 + stored)
        );
    }
    Ok(())
}

#[test]
fn a_home_landing_never_writes_a_quest_row() -> Result<(), String> {
    let mut home = row(&document()?, "shrine-exit-ice-west-home")?;
    home["storage"][0]["read_only"] = serde_json::json!(false);
    assert!(author(vec![home]).is_err());
    Ok(())
}

/// Crystal actions/kazordoon/ore_wagons.lua:34 puts a wagon inside the Lost Cavern guildhall.
#[test]
fn only_a_wagon_that_leaves_the_map_alone_may_stand_in_a_house() -> Result<(), String> {
    let document = document()?;
    for key in ["ore-wagon-50136", "ore-wagon-50245"] {
        let wagon = author(vec![row(&document, key)?])?.remove(0);
        assert!(wagon.only_carries_its_user(), "{key}");
        let mut changed = wagon.clone();
        changed.effects.transform = Some(7133);
        assert!(!changed.only_carries_its_user(), "a changed object");
        let mut changed = wagon.clone();
        changed.lever = Some([2772, 2773]);
        assert!(!changed.only_carries_its_user(), "a lever");
        let mut changed = wagon.clone();
        changed.trigger = Trigger::StepIn;
        assert!(!changed.only_carries_its_user(), "a step");
        let mut changed = wagon;
        changed.teleport = None;
        assert!(!changed.only_carries_its_user(), "no way out");
    }
    Ok(())
}
