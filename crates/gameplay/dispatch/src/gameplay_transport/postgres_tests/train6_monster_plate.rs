//! Exercise the authored Paradox Tower monster plate through Channel reconciliation.

use super::TestResult;
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run;
use super::quest_callbacks_fixtures::source_world_rectangle_with_prefix_rows;
use super::quest_world_callbacks_fixtures::{callback, local};
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::{ChannelContentPin, ChannelId, ChannelRuntimeV1, NodeId, WorldId};
use crate::gameplay_transport::quest_callbacks::monsters::settle_authored_monster_puzzles;
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::facts::QuestCallbackProjection;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn train6_monster_plate_uses_native_owner() -> TestResult {
    run("monster-plate-press", || {
        exercise(false, false)?;
        exercise(true, false)
    })
}

#[test]
fn train6_monster_plate_refuses_ambiguous_release() -> TestResult {
    run("monster-plate-release", || exercise(true, true))
}

fn exercise(duplicate: bool, release: bool) -> TestResult {
    let enter = callback("/paradox-ghoul-plate-step_in")?;
    let plate = enter.selector.position.ok_or("plate position")?;
    let resting = enter.selector.appearance.ok_or("plate appearance")?;
    let pressed = enter.effects.transform.ok_or("pressed appearance")?;
    let ladder = enter.effects.item_presence.as_ref().ok_or("plate ladder")?;
    let ladder_pos = TilePos {
        x: ladder.position.x,
        y: ladder.position.y,
        floor: ladder.position.floor,
    };
    let plate_pos = TilePos {
        x: plate.x,
        y: plate.y,
        floor: plate.floor,
    };
    // Extra rows supply pressed and ladder palette facts. The ladder cell starts bare.
    let prefix = [resting];
    let world = source_world_rectangle_with_prefix_rows(
        (plate.x, plate.y, plate.floor),
        &[(plate.x, 0)],
        resting,
        1,
        2,
        if duplicate { &prefix } else { &[] },
        &[
            (plate.y, resting),
            (plate.y + 1, pressed),
            (ladder.position.y, ladder.appearance),
        ],
    )?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, baseline) = production_generation_with_pin(world_id, "content-1")?;
    let active = controller.active().ok_or("native generation")?;
    let native = active.native_gameplay().ok_or("native creature policies")?;
    let cells = world
        .movement_cells(baseline.qualified_room().movement_cells())
        .map_err(debug)?;
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return Err("plate bundle collision index".into());
    };
    let map = index.map();
    let at = local(plate);
    let pin = ChannelContentPin::from_activation(
        world_id,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel,
        NodeId::decode(&id(3)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin.clone(),
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let key = placement_key(plate_pos, 1).ok_or("plate source")?;

    if release {
        let after = map
            .facts
            .quest_callback_replacement(key, pressed)
            .ok_or("pressed facts")?;
        let entry = map
            .facts
            .movement_item_facts(ladder.appearance)
            .ok_or("ladder facts")?;
        // Model a published projection whose source is now ambiguous. The second
        // placement already has the release appearance and must still count.
        assert!(map.facts.apply_quest_callback(
            key,
            0,
            after,
            &[],
            &[],
            false,
            Some(&QuestCallbackProjection::ItemPresence {
                position: ladder_pos,
                entry
            }),
        ));
        let before = map.facts.movement_items(ladder_pos);
        assert_eq!(before.len(), 1);
        settle_authored_monster_puzzles(&runtime, map);
        assert_eq!(
            map.facts.object_revision(key),
            1,
            "ambiguous release must preserve the source"
        );
        assert_eq!(map.facts.movement_items(ladder_pos), before);
        return Ok(());
    }

    assert!(map.facts.movement_items(ladder_pos).is_empty());
    let monster = runtime
        .realize_native_qualification_spawn(pin, "oteryn:creature.ghoul", at)
        .map_err(debug)?;
    settle_authored_monster_puzzles(&runtime, map);
    if duplicate {
        let duplicate = placement_key(plate_pos, 2).ok_or("duplicate plate source")?;
        assert_eq!(
            (
                map.facts.object_revision(key),
                map.facts.object_revision(duplicate)
            ),
            (0, 0),
            "ambiguous press must preserve both sources"
        );
        assert!(map.facts.movement_items(ladder_pos).is_empty());
        return Ok(());
    }
    assert_eq!(map.facts.object_revision(key), 1);
    let ladder_entries = map.facts.movement_items(ladder_pos);
    let [entry] = ladder_entries.as_slice() else {
        return Err("press should publish one ladder".into());
    };
    assert_eq!(entry.facts.appearance_id, ladder.appearance);
    assert!(!entry.facts.pickupable);
    settle_authored_monster_puzzles(&runtime, map);
    assert_eq!(map.facts.object_revision(key), 1);
    assert_eq!(map.facts.movement_items(ladder_pos), ladder_entries);

    runtime.remove_test_actor(monster.actor).map_err(debug)?;
    settle_authored_monster_puzzles(&runtime, map);
    assert_eq!(map.facts.object_revision(key), 2);
    assert!(map.facts.movement_items(ladder_pos).is_empty());
    Ok(())
}
