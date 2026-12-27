use super::*;
use crate::map::floor::PreparedSceneRelocations;

use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_actors::{
    SceneActorObservation, prepare_scene_move_proof,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn publish_scene_positions(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        optional_pvp: Option<bool>,
        positions: impl IntoIterator<Item = (SceneActorObservation, MovementPositionSnapshot)>,
    ) {
        self.quests()
            .publish_scene_positions(runtime, states, map, optional_pvp, positions);
    }

    pub(in crate::gameplay_transport) fn prepare_quest_scene_moves<'a>(
        &'a self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &'a BundleMap,
        callback: &Callback,
        close: bool,
    ) -> Result<Option<PreparedSceneRelocations<'a>>, UseDisposition> {
        let Some(proof) = prepare_scene_move_proof(
            runtime,
            &self.movement_cells,
            map.facts.doors(),
            |position| map.facts.house_tile(position),
            |position, appearance| super::scene::visible_scene_placement(map, position, appearance),
            callback,
            close,
        )?
        else {
            return Ok(None);
        };
        if proof.observations().iter().any(|(actor, session, _)| {
            session.is_some_and(|session| {
                states.is_dead(*actor) || !states.spell_idle(runtime, *actor, session)
            })
        }) {
            return Err(UseDisposition::NotPossible);
        }
        Ok(Some(proof))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{channel_content_pin::ChannelContentPin, qualify_native_entry_room};
    use crate::foundation::{ChannelId, NodeId, WorldId};
    use crate::map::boot::{
        boot,
        tests::{floor_bundle, floor_items, floor_pins},
    };

    #[test]
    fn train6_scene_move_recheck_enforces_scene_scope() -> Result<(), String> {
        let id = [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        let world = WorldId::decode(&id).map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?;
        let node = NodeId::decode(&id).map_err(|error| format!("{error:?}"))?;
        let session = GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?;
        let room = qualify_native_entry_room(world).map_err(|error| format!("{error:?}"))?;
        let (bytes, pins) = floor_bundle();
        let booted = boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .map_err(|error| format!("{error:?}"))?;
        let cells = booted
            .movement_cells(room.movement_cells())
            .map_err(|error| format!("{error:?}"))?;
        let start = booted.start();
        let from = Position {
            x: start.x,
            y: start.y,
            floor: start.floor,
        };
        let players_to = Position {
            x: from.x + 4,
            ..from
        };
        let creatures_to = Position {
            x: from.x + 5,
            ..from
        };
        let origin = local(from);
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            booted.frame_binding_digest(world),
            booted.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(|error| format!("{error:?}"))?;
        let reservation = runtime
            .reserve_fresh_session(session)
            .map_err(|error| format!("{error:?}"))?;
        let player = runtime
            .commit_fresh_session(reservation)
            .map_err(|error| format!("{error:?}"))?;
        runtime
            .initialize_first_entry_position(player)
            .map_err(|error| format!("{error:?}"))?;
        let creature = runtime
            .admit_pinned_test_creature(origin)
            .map_err(|error| format!("{error:?}"))?;
        let mut callback = world_callbacks::load()?
            .into_iter()
            .find(|callback| callback.key == "oteryn:quest-callback/katana-hidden-lever")
            .ok_or("Katana callback")?;
        let scene = callback.effects.scene.as_mut().ok_or("Katana scene")?;
        let evacuation = scene
            .evacuate_close
            .first_mut()
            .ok_or("Katana evacuation")?;
        // Place the closing evacuation on the clear floor of the movement fixture.
        evacuation.from = from;
        evacuation.players_to = players_to;
        evacuation.creatures_to = creatures_to;

        let doors = std::collections::BTreeSet::new();
        let recheck = |house| {
            prepare_scene_move_proof(
                &runtime,
                &cells,
                &doors,
                |position| Some(position) == house,
                |_, _| false,
                &callback,
                true,
            )
        };
        let proof = recheck(None)
            .map_err(|error| format!("clear evacuation refused: {error:?}"))?
            .ok_or("clear evacuation must prepare a proof")?;
        assert_eq!(proof.moves().len(), 2);
        for (actor, destination) in [(player, players_to), (creature, creatures_to)] {
            assert!(proof.moves().iter().any(|change|
                change.actor == actor && change.destination == local(destination)
            ));
        }

        let rejected = [from, players_to, creatures_to]
            .map(|position| matches!(recheck(Some(tile(position))), Err(UseDisposition::Rejected)));
        assert_eq!(
            rejected, [true; 3],
            "House-scoped source, player landing, creature landing"
        );
        Ok(())
    }
}
