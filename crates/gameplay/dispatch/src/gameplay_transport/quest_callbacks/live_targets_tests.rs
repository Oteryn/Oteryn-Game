use super::*;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::WorldId;
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::boot::tests::{DOOR_AT, door_key, door_world};
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn row(shows: &[u16]) -> Result<LiveTarget, serde_json::Error> {
    serde_json::from_value(json!({
        "callback": "oteryn:quest-callback/test/live", "shows": shows, "sources": ["fixture"]
    }))
}

fn unplaced() -> Result<Callback, Box<dyn std::error::Error>> {
    let mut callback = world_callbacks::load()?
        .into_iter()
        .find(|callback| callback.trigger == Trigger::Use)
        .ok_or("callback")?;
    callback.key = "oteryn:quest-callback/test/live".into();
    callback.effects = Default::default();
    callback.selector.position = None;
    callback.selector.native = None;
    Ok(callback)
}

#[test]
fn a_tool_finds_the_form_that_the_object_took() -> TestResult {
    let world = door_world()?;
    let mut world_id = [1; 16];
    (world_id[6], world_id[8]) = (0x70, 0x80);
    let room = crate::content::qualify_native_entry_room(WorldId::decode(&world_id)?)?;
    let cells = world.movement_cells(room.movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle cells".into());
    };
    let (map, key, callback) = (index.map(), door_key(), unplaced()?);
    let (closed, open, rest) = (row(&[1629])?, row(&[1630])?, row(&[])?);
    let answers = |row: &LiveTarget| matches(map, &callback, row, key);
    assert_eq!(
        [answers(&closed), answers(&open), answers(&rest)],
        [true, false, false]
    );
    let mut after = map.facts.base_entry(DOOR_AT, 1, 0).ok_or("door facts")?;
    after.appearance_id = 1630;
    let revision = map.facts.object_revision(key);
    assert!(
        map.facts
            .apply_quest_callback(key, revision, after, &[], &[], false, None)
    );
    assert_eq!(
        [answers(&closed), answers(&open), answers(&rest)],
        [false, true, false]
    );
    // The row for the rest answers only on the object that the used tool put it on.
    let mut placed = callback.clone();
    placed.selector.position = Some(place(DOOR_AT));
    assert!(matches(map, &placed, &rest, key));
    placed.selector.position = Some(Position {
        x: DOOR_AT.x + 1,
        ..place(DOOR_AT)
    });
    assert!(!matches(map, &placed, &rest, key));
    Ok(())
}
