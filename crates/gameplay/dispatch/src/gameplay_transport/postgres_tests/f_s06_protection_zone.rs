//! Tibia's mounted movement through the Channel's qualified protection boundary.
use super::TestResult;
use super::fixture::{debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run;
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, GameSessionId, NodeId, WorldId,
};
use crate::gameplay_transport::actor_spell::{
    ChannelSpellStates, actor_movement::step_in_channel, qualified_protection_zone,
};
use crate::map::boot::{
    boot,
    tests::{floor_items, floor_pins, teleport_bundle},
};
use crate::movement::CardinalStep;

#[test]
fn mounted_actor_dismounts_on_entering_protection_and_remounts_on_exit() -> TestResult {
    run("s06-protection-zone", || {
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let channel = ChannelId::decode(&id(43)).map_err(debug)?;
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, bundle) = teleport_bundle();
        let mut pins = floor_pins(bundle);
        // The fixture connects (5,0) by a normal step to its protection tile at (5,1).
        pins.start.x = 5;
        let map = boot(&bytes, &pins, world, channel, floor_items).map_err(debug)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (5, 0, 8),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut spells = ChannelSpellStates::default();
        let blockers = std::collections::BTreeSet::new();
        assert_eq!(
            qualified_protection_zone(&mut runtime, &cells, actor),
            Some(false)
        );
        runtime.set_riding(actor, session, 370, 10).map_err(debug)?;

        // https://tibia.fandom.com/wiki/Mounts documents the +10 speed bonus,
        // automatic dismount on entering protection and remount when leaving.
        let (_, step_wait) = step_in_channel(
            &mut runtime,
            &mut spells,
            &cells,
            actor,
            session,
            0,
            CardinalStep::South,
            &blockers,
            None,
        )
        .map_err(debug)?;
        assert_eq!(
            qualified_protection_zone(&mut runtime, &cells, actor),
            Some(true)
        );
        assert_eq!(
            runtime
                .actor_motion(actor)
                .map(|motion| (motion.2, motion.3)),
            Some((0, 0))
        );
        let departure = u64::try_from(step_wait.as_micros())? + 1;
        step_in_channel(
            &mut runtime,
            &mut spells,
            &cells,
            actor,
            session,
            departure,
            CardinalStep::North,
            &blockers,
            None,
        )
        .map_err(debug)?;
        assert_eq!(
            qualified_protection_zone(&mut runtime, &cells, actor),
            Some(false)
        );
        assert_eq!(
            runtime
                .actor_motion(actor)
                .map(|motion| (motion.2, motion.3)),
            Some((370, 10))
        );
        Ok(())
    })
}
