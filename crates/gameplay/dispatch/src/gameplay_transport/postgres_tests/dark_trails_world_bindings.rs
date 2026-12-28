//! Dark Trails Missions 5 and 14 bind the retained Crystal 201189f8 placements:
//! the aid 25001 ritual tiles (`tile.lua:736-742`) and Quandon's uid 20001
//! corpse (`corpse.lua:76-79`). The journey seeds these two steps because its
//! harness world does not carry either placement; this proves the real ones.
use super::TestResult;
use super::fixture::{debug, id};
use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::WorldId;
use crate::gameplay_transport::quest_callbacks::matches;
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::overlay::TilePos;
use crate::map::view::placement_key;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Trigger, load_for};
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTrackChange};
use std::collections::BTreeMap;

const TRACK: &str = "oteryn:quest-progress/quest/u10_50/dark_trails/";

fn track(name: &str) -> String {
    format!("{TRACK}{name}")
}

fn changes(
    catalogue: &QuestStateCatalogue,
    callback: &Callback,
    stored: &[(&str, i64)],
) -> Option<Vec<QuestTrackChange>> {
    let transition = catalogue.transition(&callback.key)?;
    let stored = stored
        .iter()
        .map(|(name, value)| (track(name), *value))
        .collect::<BTreeMap<_, _>>();
    catalogue.evaluate(transition, &stored, 0).ok()
}

fn bound(
    native: &crate::content::native_gameplay::NativeGameplayState,
    pin: &crate::content::NativeEntryContentPin,
    callback: &Callback,
    crop: NativeCrop,
) -> TestResult<bool> {
    let source = callback.selector.native.as_ref().ok_or("native selector")?;
    let world = native_crop(native, crop)?;
    let cells = world.movement_cells(pin.qualified_room().movement_cells())?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("bundle collision index".into());
    };
    let pos = TilePos {
        x: source.position.x,
        y: source.position.y,
        floor: source.position.floor,
    };
    let own = placement_key(pos, source.ordinal).ok_or("selected placement")?;
    let others = (0..source.ordinal)
        .map(|ordinal| placement_key(pos, ordinal).ok_or("stacked placement"))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(matches(index.map(), callback, own)
        && !others
            .into_iter()
            .any(|key| matches(index.map(), callback, key)))
}

#[test]
fn dark_trails_ritual_tiles_and_quandon_corpse_bind_their_native_placements() -> TestResult {
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let native = controller
        .active()
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let callbacks = load_for(catalogue)?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|row| row.key.ends_with(suffix))
            .ok_or(format!("Dark Trails callback {suffix}"))
    };

    // Mission 5: either ritual tile starts the report once the sewers are open.
    for x in [33418, 33419] {
        let ritual = find(&format!("/authored-dark-trails-ritual-site-{x}"))?;
        assert_eq!(ritual.trigger, Trigger::StepIn);
        assert!(bound(
            native,
            &pin,
            ritual,
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z10-x130-y125.b3"
                )),
                region: (10, 130, 125),
                // Crop maxima are exclusive.
                bounds: (33418, 32108, 33420, 32109),
                start: (33418, 32108),
                expected: vec![
                    ExpectedTile {
                        position: (33418, 32108),
                        ids: vec![599],
                        counted_entry: None,
                    },
                    ExpectedTile {
                        position: (33419, 32108),
                        ids: vec![599],
                        counted_entry: None,
                    },
                ],
            },
        )?);
        let started = changes(catalogue, ritual, &[("mission04", 1)]).ok_or("Mission 5 start")?;
        assert!(
            started
                .iter()
                .any(|change| change.track == track("mission05")
                    && (change.before, change.after) == (-1, 1))
        );
        assert!(changes(catalogue, ritual, &[]).is_none());
        assert!(changes(catalogue, ritual, &[("mission04", 1), ("mission05", 1)]).is_none());

        // Mission 10: the same tile opens the hidden passage to a necrometer holder.
        let passage = find(&format!("/dark-trails/necrometer-passage-{x}"))?;
        assert_eq!(passage.trigger, Trigger::StepIn);
        assert_eq!(passage.selector.native, ritual.selector.native);
        assert_eq!(
            passage.teleport.map(|to| (to.x, to.y, to.floor)),
            Some((33419, 32106, -10))
        );
        assert_eq!(passage.present[0].item, "oteryn:item.tibia.i21124");
        assert!(changes(catalogue, passage, &[("mission05", 1), ("mission10", 1)]).is_some());
        assert!(changes(catalogue, passage, &[("mission04", 1), ("mission05", 1)]).is_none());
    }

    // Mission 14: Quandon's corpse sends the player back to Sholley.
    let corpse = find("/authored-dark-trails-quandon-corpse")?;
    assert_eq!(corpse.trigger, Trigger::Use);
    // The corpse room's ground (donor 20658) is a provisional entry that the production
    // compile skips, so no movement crop can enter it; bind the retained source stack instead.
    let source = corpse.selector.native.as_ref().ok_or("native selector")?;
    assert_eq!(
        (source.position.x, source.position.y, source.position.floor),
        (33574, 31952, -6)
    );
    assert_eq!((source.appearance, source.ordinal), (21123, 5));
    let reported = changes(catalogue, corpse, &[("mission14", 1)]).ok_or("Mission 14 corpse")?;
    assert!(reported.iter().any(
        |change| change.track == track("mission14") && (change.before, change.after) == (1, 2)
    ));
    assert!(changes(catalogue, corpse, &[("mission14", 2)]).is_none());
    assert!(changes(catalogue, corpse, &[]).is_none());
    Ok(())
}
