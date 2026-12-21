use super::*;
use oteryn_gameplay_domain::domain::condition::ConditionValues;

#[tokio::test]
async fn jaw_trap_busy_is_queued_instead_of_rejected() {
    let result = crate::gameplay_transport::detect_parked_command(async {
        let policy = command_movement_policy::<()>(Err(HolderBusy::for_test()));
        assert!(policy.is_none());
        crate::movement::MovementError::Blocked
    })
    .await;
    assert!(result.is_err());
}

// Exercise the same bundle projection and actor owner as committed paced movement.
fn movement_case(
    before: u16,
    after: u16,
    protection_zone: bool,
    reverses: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use crate::map::boot::{self, BundleCollisionIndexExt};
    use std::num::NonZeroU32;
    let (mut runtime, actor, session) = runtime_with_player(0x71);
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|e| format!("{e:?}"))?;
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &runtime,
            actor,
            session,
            FACTS,
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .ok_or("state")?;
    let keys = (
        format!("oteryn:item.tibia.i{before}"),
        format!(
            "oteryn:item.tibia.i{}",
            if before == after { 100 } else { after }
        ),
    );
    let (bytes, mut pins) = boot::tests::bundle_with_item_ids((&keys.0, 0), (&keys.1, 1));
    let mut bundle = oteryn_world_bundle::writer::read(&bytes)?;
    for tile in &mut bundle.sectors[0].tiles {
        if tile.x == 6 && protection_zone {
            tile.flags = 1;
        }
        if tile.x == 6 && before == 26077 {
            tile.house = 42;
        }
    }
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &Default::default())?;
    pins.digest = oteryn_world_bundle::writer::read(&bytes)?.digest;
    let pos = TilePos {
        x: 6,
        y: 0,
        floor: -7,
    };
    let base = crate::map::load(&bytes, &pins).map_err(|e| format!("{e:?}"))?;
    let booted = boot::boot(
        &bytes,
        &boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: pos,
        },
        actor.world_id(),
        actor.channel_id().ok_or("channel")?,
        |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: NonZeroU32::new(if key == keys.0 {
                    1
                } else if key == keys.1 {
                    2
                } else if (before == 26077 && key == "oteryn:item.tibia.i26087")
                    || ((before == 799 || (6580..=6593).contains(&before))
                        && key
                            == format!(
                                "oteryn:item.tibia.i{}",
                                if before == 799 { 6594 } else { before + 15 }
                            ))
                {
                    3
                } else {
                    return None;
                })?,
                solid: Some(false),
                // Model an unplaced footprint with conservative unknown physical metadata.
                blocks_projectile: (before == 799 || (6580..=6593).contains(&before))
                    && key
                        == format!(
                            "oteryn:item.tibia.i{}",
                            if before == 799 { 6594 } else { before + 15 }
                        ),
                pickupable: before == 26077 && key == keys.0,
                door: false,
            })
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let room = crate::content::qualify_native_entry_room(actor.world_id())
        .map_err(|e| format!("{e:?}"))?;
    let cells = booted
        .movement_cells(room.movement_cells())
        .map_err(|e| format!("{e:?}"))?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(collision) =
        cells.index()
    else {
        return Err("bundle collision".into());
    };
    let map = collision.map();
    let at = MovementLocalPosition {
        x: 6,
        y: 0,
        floor: 7,
    };
    let away = MovementLocalPosition { x: 1, ..at };
    let key = placement_key(pos, 1).ok_or("placement")?;
    let current = || map.facts.base_entry(pos, 1, 0).map(|e| e.appearance_id);
    let health = states
        .get(&runtime, actor, session)
        .ok_or("player")?
        .vitals()
        .health;
    let revision = map.facts.object_revision(key);
    assert_eq!(current(), Some(before));
    assert_eq!(
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            1,
            Some(away),
            at,
            Some(false)
        ),
        // Crystal yellow_pillow.lua:9-10 changes presentation with an unchanged item.
        before != after || before == 2397
    );
    assert_eq!(current(), Some(after));
    if trap(before).is_some_and(|rule| !rule.player_immune) && !protection_zone {
        assert_eq!(
            map.facts
                .movement_effects_since(0)
                .iter()
                .map(|(_, _, effect)| *effect)
                .collect::<Vec<_>>(),
            vec![11],
            "Crystal trap.lua:36 effect reaches the movement occurrence stream"
        );
    }
    if before == 26077 {
        assert!(map.facts.house_tile(pos), "bath tubs are house furniture");
        let state = states.get(&runtime, actor, session).ok_or("state")?;
        use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
        assert!(
            matches!(state.owned_conditions().displayed_temporary_appearance_at(60_000_000),
                Some(TemporaryDisplayedAppearance::Item(item)) if item.definition_key() == "oteryn:item.tibia.i26087")
        );
        assert!(!map.facts.base_entry(pos, 1, 0).ok_or("tub")?.pickupable);
        assert_eq!(
            map.facts
                .movement_effects_since(0)
                .iter()
                .map(|(_, _, effect)| *effect)
                .collect::<Vec<_>>(),
            vec![54]
        );
    }
    if before == 2397 {
        let speech = map.facts.movement_speech_since(0);
        assert_eq!(speech.len(), 1);
        assert_eq!(
            (
                speech[0].1.speaker,
                speech[0].1.text.clone(),
                speech[0].1.talk_type
            ),
            (actor, "Faaart!".to_owned(), 36)
        );
        assert_eq!(
            map.facts
                .movement_effects_since(0)
                .iter()
                .map(|(_, _, effect)| *effect)
                .collect::<Vec<_>>(),
            vec![3]
        );
    }
    assert_eq!(
        states
            .get(&runtime, actor, session)
            .ok_or("player")?
            .vitals()
            .health,
        health
    );
    if before == after {
        assert_eq!(map.facts.object_revision(key), revision);
    }
    states.stage_special_movement_step(
        &runtime,
        map,
        actor,
        session,
        2,
        Some(at),
        away,
        Some(false),
    );
    if before == 799 || (6580..=6593).contains(&before) {
        assert_eq!(
            current(),
            Some(if before == 799 { 6594 } else { before + 15 }),
            "Crystal snow.lua:14-17 transforms only on StepOut"
        );
        assert!(
            !map.facts
                .base_entry(pos, 1, 0)
                .ok_or("snow")?
                .blocks_projectile,
            "footprints retain the original ground's projectile policy"
        );
        assert_eq!(map.facts.next_movement_decay_time(), Some(10_000_002));
        assert_eq!(map.facts.expire_movement_items(10_000_001), 0);
        assert_eq!(
            current(),
            Some(if before == 799 { 6594 } else { before + 15 })
        );
        assert_eq!(map.facts.expire_movement_items(10_000_002), 1);
        assert_eq!(current(), Some(before));
        assert_eq!(map.facts.next_movement_decay_time(), None);
        assert_eq!(map.facts.expire_movement_items(10_000_002), 0);
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            20_000_000,
            Some(at),
            away,
            Some(false),
        );
        assert!(map.facts.transform_movement_item(key, before));
        let revision = map.facts.object_revision(key);
        assert_eq!(
            map.facts.expire_movement_items(30_000_000),
            0,
            "stale decay cannot overwrite a later transform"
        );
        assert_eq!(map.facts.object_revision(key), revision);
    }
    if before == 26077 {
        assert!(
            map.facts.base_entry(pos, 1, 0).ok_or("tub")?.pickupable,
            "leaving restores the original movable tub"
        );
        assert!(
            states
                .get(&runtime, actor, session)
                .ok_or("state")?
                .owned_conditions()
                .displayed_temporary_appearance_at(2)
                .is_none()
        );
    }
    assert_eq!(current(), Some(if reverses { before } else { after }));
    Ok(())
}

#[test]
fn m10_special_tiles_step_in_and_out_include_protection_zones()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for pz in [false, true] {
                for (before, after) in [
                    (419, 420),
                    (431, 430),
                    (452, 453),
                    (563, 564),
                    (549, 562),
                    (10145, 10146),
                ] {
                    movement_case(before, after, pz, true)?;
                }
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "movement test thread")?
}

#[test]
fn m10_decay_tiles_step_in_without_pressure_step_out()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for before in [293, 475, 1066] {
                movement_case(before, before + 1, false, false)?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "movement test thread")?
}

#[test]
fn m10_wolf_trap_player_step_never_transforms_or_damages()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| movement_case(12368, 12368, false, false))?
        .join()
        .map_err(|_| "movement test thread")?
}

#[test]
fn m10_move_yellow_pillow_emits_poff_on_player_step()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    assert_eq!(pillow_speech(2397, true, true), None);
    assert_eq!(pillow_speech(2397, false, false), None);
    assert_eq!(pillow_speech(2398, true, false), None);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| movement_case(2397, 2397, false, false))?
        .join()
        .map_err(|_| "pillow test thread")?
}

#[test]
fn m10_move_bath_tub_item_outfit_and_house_tub_restore_on_exit()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| movement_case(26077, 26100, false, true))?
        .join()
        .map_err(|_| "bath tub test thread")?
}

#[test]
fn snowbunny_stages_at_most_one_progress_operation_per_footprint() -> Result<(), &'static str> {
    let mut bytes = [0; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    let session = GameSessionId::decode(&bytes).map_err(|_| "session")?;
    let actor = [3; 16];
    let first = snow_footprint_event(actor, session, 1, 2, 0);
    assert_eq!(first, snow_footprint_event(actor, session, 1, 2, 0));
    assert_ne!(first, snow_footprint_event(actor, session, 2, 2, 0));
    assert_ne!(first, snow_footprint_event(actor, session, 1, 3, 0));
    assert_ne!(first, snow_footprint_event(actor, session, 1, 2, 1));
    Ok(())
}

#[test]
fn m10_move_snow_step_out_all_ids_decay_back()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    assert_eq!(snow_transform(799, true, true), None);
    assert_eq!(snow_transform(799, false, false), None);
    assert_eq!(snow_transform(6594, true, false), None);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            for before in [799].into_iter().chain(6580..=6593) {
                movement_case(before, before, false, false)?;
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "snow test thread")?
}

#[test]
fn every_crystal_trap_has_transform_damage_element_and_optional_pvp_rule() {
    assert_eq!(
        trap(2145).map(|r| (r.closed, r.minimum_damage, r.maximum_damage)),
        Some((2146, 50, 100))
    );
    assert_eq!(trap(2147).map(|r| r.closed), Some(2148));
    assert!(trap(3482).is_some_and(|r| r.optional_pvp_player_immune));
    assert!(
        trap(3944).is_some_and(|r| r.element == ReferenceResistanceKind::Earth && r.closed == 3945)
    );
    assert!(trap(12368).is_some_and(|r| r.player_immune));
    assert_eq!(trap(44529).map(|r| r.closed), Some(44530));
}

#[test]
fn swimming_uses_crystals_permanent_look_267() {
    assert_eq!(
        swimming_definition().and_then(|d| match d.values() {
            ConditionValues::Outfit { look_type, .. } => Some(look_type),
            _ => None,
        }),
        Some(267)
    );
}
