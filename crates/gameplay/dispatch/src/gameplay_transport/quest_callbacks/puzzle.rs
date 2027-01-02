//! Admits, publishes and retires the shared puzzle effects of a callback.
#[cfg(test)]
use super::*;
#[cfg(test)]
use world_callbacks::EjectPlayers;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::puzzle::{close_orphaned};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::puzzle::publish;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::puzzle::swap_refused;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::foundation::{
        ChannelContentPin, ChannelId, CharacterId, CharacterLease, ExactActorRef, GameSessionId,
        NodeId, WorldId,
    };
    use crate::map::boot::BundleCollisionIndexExt;
    use crate::map::boot::BundleWorld;
    use crate::map::boot::tests::{DOOR_AT, door_world};
    use crate::map::view::placement_key;
    use std::error::Error;
    use world_callbacks::{SwapTile, TimedSwap};

    const fn id(n: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, n, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n]
    }

    const fn position(x: u16) -> Position {
        Position { x, y: 0, floor: -7 }
    }

    /// One player on the door world's row at x 2, under the room's own pin.
    fn player(
        world: &BundleWorld,
    ) -> Result<(ChannelRuntimeV1, ExactActorRef, GameSessionId), Box<dyn Error>> {
        let world_id = WorldId::decode(&id(1))?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let pin = ChannelContentPin::from_activation(
            world_id,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            (2, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world_id,
            ChannelId::decode(&id(2))?,
            NodeId::decode(&id(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )?;
        let session = GameSessionId::decode(&id(4))?;
        let reserved = runtime.reserve_fresh_session(session)?;
        let actor = runtime.commit_fresh_session(reserved)?;
        runtime.initialize_first_entry_position(actor)?;
        let character = CharacterId::decode(&id(5)).map_err(|error| format!("{error:?}"))?;
        let lease = CharacterLease::new(character, 1).map_err(|error| format!("{error:?}"))?;
        runtime
            .bind_attacker_lease(actor, session, lease)
            .map_err(|error| format!("{error:?}"))?;
        Ok((runtime, actor, session))
    }

    fn callback() -> Result<Callback, Box<dyn Error>> {
        let mut callback = world_callbacks::load()?
            .into_iter()
            .next()
            .ok_or("callback")?;
        callback.effects = Default::default();
        callback.key = "oteryn:quest-callback/t15-puzzle".into();
        Ok(callback)
    }

    fn wall() -> TimedSwap {
        TimedSwap {
            swap: "t15/wall".into(),
            duration_ms: 1_000,
            refuse_while_open: false,
            tiles: vec![SwapTile {
                position: position(7),
                items: vec![1629],
                blocked: true,
            }],
        }
    }

    #[test]
    fn published_swap_ejects_the_room_and_ends_with_its_owner() -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&id(1))?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let map = index.map();
        let (mut runtime, actor, session) = player(&world)?;
        let states = ChannelSpellStates::default();
        let at = |runtime: &ChannelRuntimeV1| {
            runtime
                .read_actor_position(actor)
                .map(|snapshot| snapshot.position().x)
        };
        let mut callback = callback()?;
        callback.effects.timed_swap = Some(wall());
        callback.effects.eject_players = Some(EjectPlayers {
            minimum: position(3),
            maximum: position(4),
            destination: position(5),
            creatures: false,
        });
        // Outside the rectangle nobody moves; the swap still opens.
        assert!(!swap_refused(map, &callback));
        assert!(publish(
            map,
            &mut runtime,
            &cells,
            (actor, session),
            &callback,
            0
        ));
        assert_eq!(at(&runtime)?, 2);
        assert_eq!(map.facts.next_movement_decay_time(), Some(1_000_000));
        close_orphaned(map, &runtime, &states);
        assert!(map.facts.timed_swap_open("t15/wall"));
        // A session which is not this actor's leaves no swap behind.
        map.facts.close_timed_swap("t15/wall");
        let stranger = GameSessionId::decode(&id(6))?;
        publish(map, &mut runtime, &cells, (actor, stranger), &callback, 0);
        close_orphaned(map, &runtime, &states);
        assert!(!map.facts.timed_swap_open("t15/wall"));
        callback.effects.eject_players = Some(EjectPlayers {
            minimum: position(2),
            maximum: position(3),
            destination: position(1),
            creatures: false,
        });
        publish(map, &mut runtime, &cells, (actor, session), &callback, 0);
        assert_eq!(at(&runtime)?, 1);
        // A repeated open is refused before the write only when declared.
        assert!(!swap_refused(map, &callback));
        callback
            .effects
            .timed_swap
            .as_mut()
            .ok_or("swap")?
            .refuse_while_open = true;
        assert!(swap_refused(map, &callback));
        callback.effects.timed_swap_close = Some("t15/wall".into());
        callback.effects.timed_swap = None;
        publish(map, &mut runtime, &cells, (actor, session), &callback, 0);
        assert!(!map.facts.timed_swap_open("t15/wall"));
        Ok(())
    }

    #[test]
    fn required_form_and_swap_gate_the_selected_placement() -> Result<(), Box<dyn Error>> {
        let world = door_world()?;
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&id(1))?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
            return Err("bundle cells".into());
        };
        let map = index.map();
        let key = placement_key(DOOR_AT, 1).ok_or("door key")?;
        let mut callback = callback()?;
        callback.selector.position = None;
        callback.selector.unique = None;
        callback.selector.action = None;
        callback.selector.appearance = None;
        callback.selector.native = Some(world_callbacks::NativeSelector {
            position: position(6),
            ordinal: 1,
            appearance: 1629,
        });
        assert!(super::super::matches(map, &callback, key));
        callback.effects.requires_form = Some(1630);
        assert!(!super::super::matches(map, &callback, key));
        callback.effects.requires_form = Some(1629);
        assert!(super::super::matches(map, &callback, key));
        callback.effects.requires_swap = Some("t15/wall".into());
        assert!(!super::super::matches(map, &callback, key));
        let (mut runtime, actor, session) = player(&world)?;
        let mut opener = callback.clone();
        opener.effects.timed_swap = Some(wall());
        publish(map, &mut runtime, &cells, (actor, session), &opener, 0);
        assert!(super::super::matches(map, &callback, key));
        assert_eq!(map.facts.expire_movement_items(1_000_000), 1);
        assert!(!super::super::matches(map, &callback, key));
        // A swap over the selector's own tile keeps the placement selectable.
        let mut cover = wall();
        cover.tiles[0].position = position(6);
        cover.tiles[0].items = vec![1629];
        opener.effects.timed_swap = Some(cover);
        publish(
            map,
            &mut runtime,
            &cells,
            (actor, session),
            &opener,
            2_000_000,
        );
        callback.effects.requires_form = None;
        assert!(super::super::matches(map, &callback, key));
        Ok(())
    }
}
