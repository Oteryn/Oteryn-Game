use crate::gameplay_transport::actor_spell::{
    ChannelSpellStates,
    tests::{FACTS, runtime_with_player},
};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn food_regeneration_credits_through_the_channel_owner_fed_and_after_expiry() -> Result<(), String>
{
    for fed in [true, false] {
        assert_channel_regeneration(fed)?;
    }
    Ok(())
}

fn regeneration_actor(
    max_health: u32,
) -> Result<
    (
        crate::foundation::ChannelRuntimeV1,
        crate::content::NativeEntryMovementCells,
        crate::foundation::ExactActorRef,
        crate::foundation::GameSessionId,
        ChannelSpellStates,
    ),
    String,
> {
    use crate::map::boot::tests::{floor_bundle, floor_items, floor_pins};
    use {
        crate::foundation::{ChannelRuntimeV1, NodeId},
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    };

    let (template, _, session) = runtime_with_player(0x78);
    let world = template.binding().world_id();
    let channel = template
        .binding()
        .channel_id()
        .ok_or("W02: pinned Channel fixture")?;
    let room = crate::content::qualify_native_entry_room(world)
        .map_err(|error| format!("entry Content: {error:?}"))?;
    let (bytes, pins) = floor_bundle();
    let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
        .map_err(|error| format!("qualified map: {error:?}"))?;
    let cells = map
        .movement_cells(room.movement_cells())
        .map_err(|error| format!("map cells: {error:?}"))?;
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (0, 0, 8),
    );
    let mut node = [0x78; 16];
    node[6] = 0x70;
    node[8] = 0x80;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&node).map_err(|error| format!("node: {error:?}"))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(|error| format!("Channel: {error:?}"))?;
    let reservation = runtime
        .reserve_fresh_session(session)
        .map_err(|error| format!("reservation: {error:?}"))?;
    let actor = runtime
        .commit_fresh_session(reservation)
        .map_err(|error| format!("actor: {error:?}"))?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(|error| format!("position: {error:?}"))?;
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &runtime,
            actor,
            session,
            CharacterCastFacts {
                vocation: Vocation::Knight,
                max_health,
                max_mana: 200,
                ..FACTS
            },
            (0, 0),
            SemanticTimeMicros::from_micros(0),
        )
        .ok_or("current actor")?;
    states
        .get_mut(&runtime, actor, session)
        .ok_or("current state")?
        .restore_saved_vitals(100, 100);
    Ok((runtime, cells, actor, session, states))
}

fn assert_channel_regeneration(fed: bool) -> Result<(), String> {
    let (mut runtime, cells, actor, session, mut states) = regeneration_actor(FACTS.max_health)?;
    if fed {
        assert!(states.apply_food(&runtime, actor, session, 6, 0).is_some());
    }
    let before = states
        .get(&runtime, actor, session)
        .ok_or("current state")?
        .vitals();
    for now_us in [0, 50_000, 500_000] {
        let _ = states.tick_in_environment(
            &mut runtime,
            &cells,
            actor,
            session,
            SemanticTimeMicros::from_micros(now_us),
        );
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("current state")?
                .vitals(),
            before
        );
    }
    for second in 1..=12 {
        let _ = states.tick_in_environment(
            &mut runtime,
            &cells,
            actor,
            session,
            SemanticTimeMicros::from_micros(second * 1_000_000),
        );
        let vitals = states
            .get(&runtime, actor, session)
            .ok_or("current state")?
            .vitals();
        let fed_seconds = if fed { second.min(6) } else { 0 };
        let hungry_seconds = second - fed_seconds;
        // The fed health floor pays one point each period. Hungry health
        // and both mana clocks retain the vocation's legacy rate.
        let fed_health_ticks = fed_seconds / 3;
        let hungry_health_ticks = (hungry_seconds + fed_seconds % 3) / 4;
        let mana_ticks = fed_seconds / 5 + (hungry_seconds + fed_seconds % 5) / 6;
        let expected = (
            100 + fed_health_ticks + hungry_health_ticks / 2,
            100 + mana_ticks,
        );
        assert_eq!(
            (u64::from(vitals.health), u64::from(vitals.mana)),
            expected,
            "second {second}"
        );
        let before = states
            .get(&runtime, actor, session)
            .ok_or("current state")?
            .clone();
        let _ = states.tick_in_environment(
            &mut runtime,
            &cells,
            actor,
            session,
            SemanticTimeMicros::from_micros(second * 1_000_000),
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&before));
    }
    Ok(())
}

#[test]
fn fed_regeneration_credits_every_period_until_food_expires() -> Result<(), String> {
    let (mut runtime, cells, actor, session, mut states) = regeneration_actor(1_000)?;
    assert!(states.apply_food(&runtime, actor, session, 10, 0).is_some());

    let mut previous_health = 100;
    for (second, health, remaining_ms) in [
        (1, 100, 9_000),
        (2, 100, 8_000),
        (3, 101, 7_000),
        (6, 102, 4_000),
        (11, 103, 0),
        (12, 103, 0),
        (13, 104, 0),
    ] {
        let now_us = second * 1_000_000;
        let now = SemanticTimeMicros::from_micros(now_us);
        let output = states.tick_in_environment(&mut runtime, &cells, actor, session, now);
        let state = states
            .get(&runtime, actor, session)
            .ok_or("current actor")?;
        assert_eq!(state.vitals().health, health, "owner second {second}");
        assert_eq!(state.bed_rest_snapshot(now_us)[1], remaining_ms);
        if health != previous_health {
            assert_eq!(output.map(|(_, vitals)| vitals.health), Some(health));
        }

        previous_health = health;
        let before = state.clone();
        assert!(
            states
                .tick_in_environment(&mut runtime, &cells, actor, session, now)
                .is_none()
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&before));
    }
    Ok(())
}
