//! PUSH-ROUTE-1: one admitted player pushes one adjacent creature or player one cell.
//! Canary `Game::playerMoveCreature` order: movability, throw range, adjacency, zones, room.
//! A refusal returns before any position commit, so nothing moves.
use super::host::{
    ActorPosition, ChannelAttackStates, MovementHost, MovementOwner, MovementWitness, PUSH_DELAY,
    StepDirection, StepDisposition,
};
use crate::content::ProjectV2AuthoringProfileData;
use crate::durability::DurabilityError;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::spell_item_transaction::run_detached_spell_map_read;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::operator_event;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    observe_parking, with_fresh_command_window,
};
use oteryn_protocol_oteryn::creature_push::CreaturePushDisposition;
#[cfg(any(test, feature = "test-support"))]
use oteryn_protocol_oteryn::creature_push::CreaturePushIntent;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Tells a case with a paused clock that the push delay starts now.
    pub static PUSH_DELAY_STARTED: std::sync::Arc<tokio::sync::Notify>;
}

pub enum PushTiming {
    #[cfg(any(test, feature = "test-support"))]
    Immediate,
    Schedule,
    Due(MovementLocalPosition),
    /// Another owner took the lane or a lock during the tile read; attempts left.
    Retry(MovementLocalPosition, u8),
}

/// A push that ends before its rules are asked. The reason is logged, because the player only sees
/// that nothing happened.
fn refused(stage: &str) -> CreaturePushDisposition {
    operator_event(&format!("event=push_refused stage={stage}"));
    CreaturePushDisposition::Rejected
}

impl PushTiming {
    /// The attempts that remain after one more, or `None` when contention has used them up.
    fn attempts_left(&self) -> Option<u8> {
        match self {
            Self::Retry(_, left) => left.checked_sub(1),
            _ => Some(CONTENTION_RETRIES - 1),
        }
    }
}

/// Attempts after the first before contention answers as a refusal.
const CONTENTION_RETRIES: u8 = 3;

enum Target {
    Creature(MovementLocalPosition),
    Player(GameSessionId, MovementPositionSnapshot),
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn push_creature_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: CreaturePushIntent,
    ) -> CreaturePushDisposition {
        let ActorPosition { x, y, floor } = intent.destination;
        self.push_now(
            actor,
            session,
            intent.target,
            x,
            y,
            Some(floor),
            PushTiming::Immediate,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn push_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        target_ref: EntityRef,
        to_x: i32,
        to_y: i32,
        wire_floor: Option<i16>,
        timing: PushTiming,
    ) -> CreaturePushDisposition {
        use CreaturePushDisposition::{
            DestinationOutOfReach, Moved, NotEnoughRoom, NotMovable, NotPossible,
        };
        if !self.host.ensure_source_map_initialized().await
            || self.host.newhaven_travel_held(session)
        {
            return refused("source_map");
        }
        let Some(permit) = self.host.queued_spell_lane_permit().await else {
            return refused("spell_lane");
        };
        let mut runtime = self.runtime.lock().await;
        let Some(frame) = self.host.wire_position_frame(&runtime) else {
            return refused("wire_frame");
        };
        let explicit_destination = if let Some(floor) = wire_floor {
            let Some(position) = frame.unproject(ActorPosition {
                x: to_x,
                y: to_y,
                floor,
            }) else {
                return refused("wire_floor");
            };
            Some(position)
        } else {
            None
        };
        let states = self.host.spell_states().lock().await;
        let context = runtime.pinned_movement_context();
        let pusher = match runtime.borrow_movement_position().read(actor) {
            Ok(snapshot)
                if snapshot.context() == context
                    && !states.is_dead(actor)
                    && runtime
                        .player_control_facts(actor, session)
                        .is_ok_and(|facts| facts.control_loss.is_none()) =>
            {
                snapshot
            }
            _ => return refused("pusher"),
        };
        let entities = runtime.visible_entities_naming(actor, target_ref.identity);
        let matches = |entry: ExactActorRef, generation: u64| {
            entry.placement_identity() == target_ref.identity && generation == target_ref.generation
        };
        // Canary game.cpp:1878: an NPC is never pushed into a free cell by a player here.
        if entities
            .npcs
            .iter()
            .any(|npc| matches(npc.actor, npc.generation))
        {
            return NotEnoughRoom;
        }
        let (target, at) = if let Some(creature) = entities
            .creatures
            .iter()
            .find(|entry| matches(entry.actor, entry.generation))
        {
            if states.is_dead(creature.actor) || !self.creature_pushable(&runtime, creature.actor) {
                return NotMovable;
            }
            (creature.actor, Target::Creature(creature.position))
        } else if let Some(player) = entities.players.iter().find(|entry| {
            matches(entry.actor, entry.generation)
                && !states.player_hidden_from(&runtime, actor, entry.actor, self.host.owner_now())
        }) {
            let (Some(target_session), Ok(snapshot)) = (
                runtime.positioned_player_session(player.actor),
                runtime.read_actor_position(player.actor),
            ) else {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("M25 physical PUSH refusal at {}", line!());
                return NotPossible;
            };
            if states.is_dead(player.actor) || snapshot.context() != context {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("M25 physical PUSH refusal at {}", line!());
                return NotPossible;
            }
            (player.actor, Target::Player(target_session, snapshot))
        } else {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        };
        if target == actor {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        }
        let from = match at {
            Target::Creature(position) => position,
            Target::Player(_, snapshot) => snapshot.position(),
        };
        // Command 15 omits the floor. Resolve it from the exact target under this lock.
        let destination = explicit_destination.unwrap_or(MovementLocalPosition {
            x: to_x,
            y: to_y,
            floor: from.floor,
        });
        let here = pusher.position();
        // Canary game.cpp:1851: the destination is a neighbour of the pushed creature.
        if destination.floor != from.floor
            || destination == from
            || destination.x.abs_diff(from.x) > 1
            || destination.y.abs_diff(from.y) > 1
        {
            return DestinationOutOfReach;
        }
        // Canary game.cpp:1856: the pushed creature stands next to the pusher.
        if here.floor != from.floor || (here.x - from.x).abs() > 1 || (here.y - from.y).abs() > 1 {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        }
        match timing {
            PushTiming::Due(original) | PushTiming::Retry(original, _) if original != from => {
                return NotPossible;
            }
            PushTiming::Schedule => {
                // Re-resolve the exact target and all movement checks after the delay.
                drop((states, runtime, permit));
                #[cfg(any(test, feature = "test-support"))]
                let _ = PUSH_DELAY_STARTED.try_with(|started| started.notify_one());
                tokio::time::sleep(PUSH_DELAY).await;
                // The delay used up the window the command began with. The push starts now, so
                // it waits for a busy lane or connection as long as any other command may.
                return with_fresh_command_window(self.push_now(
                    actor,
                    session,
                    target_ref,
                    to_x,
                    to_y,
                    wire_floor,
                    PushTiming::Due(from),
                ))
                .await;
            }
            _ => {}
        }
        // Canary game.cpp:1865: no push out of a protection or no-PvP zone into a weaker one.
        let (Some(origin), Some(landing)) = (self.push_zones(from), self.push_zones(destination))
        else {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        };
        if (origin.0 && !landing.0) || (origin.1 && !landing.1) {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        }
        // Canary game.cpp:1869: any creature on the destination refuses the push.
        if runtime
            .position_occupied_by_other(target, destination)
            .unwrap_or(true)
        {
            return NotEnoughRoom;
        }
        match at {
            Target::Creature(_) => {
                let Some(room) = self.rooms.gate_ground_item_action() else {
                    return NotEnoughRoom;
                };
                let Ok(tile) = SpellGroundTarget::for_native_tile_read(room, &runtime, destination)
                else {
                    return NotEnoughRoom;
                };
                let Ok(expected) = runtime.read_actor_position(target) else {
                    return NotPossible;
                };
                let Ok(control_revision) = runtime.player_control_revision(actor, session) else {
                    return NotPossible;
                };
                let scope = runtime.binding().runtime_scope();
                let generation = runtime.binding().scope_generation().get();
                let lane = permit.read_fence();
                drop((runtime, states, permit));

                // `None`: contention stopped the check before it could decide.
                let mut disposition = Some(NotEnoughRoom);
                let mut context = (self, &lane, room, &mut disposition);
                let _ = run_detached_spell_map_read(
                    self.root,
                    self.character,
                    self.holder,
                    scope,
                    generation,
                    &mut context,
                    move |read, context| {
                        Box::pin(async move {
                            let (owner, lane, room, disposition) = context;
                            let items = read
                                .read_locked_tile(&tile)
                                .await
                                .map_err(|_| DurabilityError::Unavailable)?;
                            if items.items.iter().any(|item| item.blocks_movement) {
                                return Ok(());
                            }

                            // Keep Ground fenced through relocation, without waiting on
                            // owners that might themselves need this SQL transaction.
                            **disposition = None;
                            let Some(permit) = owner.spell_lane.try_resume_read(lane) else {
                                return Ok(());
                            };
                            permit.check_scope(scope)?;
                            let (Ok(mut runtime), Ok(mut states), Ok(mut attack)) = (
                                owner.runtime.try_lock(),
                                owner.host.spell_states().try_lock(),
                                owner.host.attack().try_lock(),
                            ) else {
                                return Ok(());
                            };
                            **disposition = Some(NotPossible);
                            if runtime.binding().runtime_scope() != scope
                                || runtime.binding().scope_generation().get() != generation
                                || SpellGroundTarget::for_native_tile_read(
                                    room,
                                    &runtime,
                                    destination,
                                )
                                .as_ref()
                                    != Ok(&tile)
                                || runtime.read_actor_position(actor) != Ok(pusher)
                                || runtime.read_actor_position(target) != Ok(expected)
                                || states.is_dead(actor)
                                || states.is_dead(target)
                                || !owner.creature_pushable(&runtime, target)
                                || owner.host.newhaven_travel_held(session)
                                || runtime.player_control_revision(actor, session)
                                    != Ok(control_revision)
                            {
                                return Ok(());
                            }
                            **disposition = Some(owner.commit_creature_push(
                                &mut runtime,
                                &mut states,
                                &mut attack,
                                target,
                                from,
                                destination,
                            ));
                            Ok(())
                        })
                    },
                )
                .await;
                if let Some(disposition) = disposition {
                    return disposition;
                }
                let Some(left) = timing.attempts_left() else {
                    return NotPossible;
                };
                Box::pin(self.push_now(
                    actor,
                    session,
                    target_ref,
                    to_x,
                    to_y,
                    wire_floor,
                    PushTiming::Retry(from, left),
                ))
                .await
            }
            Target::Player(target_session, snapshot) => {
                let Ok(physical_push) = runtime.prepare_player_push(
                    (actor, session, pusher),
                    (target, target_session, snapshot),
                    destination,
                ) else {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("M25 physical PUSH refusal at {}", line!());
                    return NotPossible;
                };
                let delta = (destination.x - from.x, destination.y - from.y);
                let Some(direction) = [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                    StepDirection::NorthEast,
                    StepDirection::SouthEast,
                    StepDirection::SouthWest,
                    StepDirection::NorthWest,
                ]
                .into_iter()
                .find(|direction| direction.delta() == delta) else {
                    return NotPossible;
                };
                drop(states);
                drop(runtime);
                drop(permit);
                // Canary creature.cpp:520: the pushed creature's step clock restarts. A player
                // still walking is not pushable (Crystal 201189f8 creature.hpp:190-192).
                let holder = Arc::new(());
                if self
                    .host
                    .begin_actor_step_now(target, &holder)
                    .await
                    .is_some()
                {
                    return NotMovable;
                }
                let ((outcome, duration), busy) = observe_parking(self.tutorial_paced_step_from(
                    target,
                    target_session,
                    direction,
                    Some(snapshot),
                    Some(MovementWitness::ForcedPush(actor, pusher)),
                ))
                .await;
                #[cfg(any(test, feature = "test-support"))]
                eprintln!(
                    "M25 physical PUSH movement outcome={:?}",
                    outcome.disposition
                );
                let (disposition, due) = match outcome.disposition {
                    StepDisposition::Moved => (
                        Moved,
                        duration.map(|duration| tokio::time::Instant::now() + duration),
                    ),
                    StepDisposition::Blocked => (NotEnoughRoom, None),
                    _ => (NotPossible, None),
                };
                self.host
                    .record_actor_step_deadline_now(target, &holder, due)
                    .await;
                // The step met a busy lane or connection and moved nobody: ask again, and prove
                // everything again. The player's command must not begin its delay anew.
                if outcome.disposition == StepDisposition::Rejected
                    && busy.is_some()
                    && let Some(left) = timing.attempts_left()
                {
                    // The new attempt proves the push again and needs the target free of this one.
                    drop(physical_push);
                    return Box::pin(self.push_now(
                        actor,
                        session,
                        target_ref,
                        to_x,
                        to_y,
                        wire_floor,
                        PushTiming::Retry(from, left),
                    ))
                    .await;
                }
                if outcome.disposition == StepDisposition::Moved {
                    self.host
                        .source_boss_exit_after_movement(target, target_session, outcome.moved_to)
                        .await;
                }
                disposition
            }
        }
    }

    fn commit_creature_push(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        target: ExactActorRef,
        from: MovementLocalPosition,
        destination: MovementLocalPosition,
    ) -> CreaturePushDisposition {
        use CreaturePushDisposition::{Moved, NotEnoughRoom};
        let (none, bundle_doors, legacy);
        let blocking: &dyn crate::map::floor::CellBlocker = if self
            .rooms
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
        {
            none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
            &none
        } else if let Some(map) = self.host.bundle_map() {
            bundle_doors = crate::map::floor::BundleDoors(&map.facts);
            &bundle_doors
        } else {
            let Ok(door) = self.door.try_lock() else {
                return NotEnoughRoom;
            };
            legacy = door.blocking_cells().clone();
            &legacy
        };
        // Canary game.cpp:1862: the cell must admit the creature (walkable, no block).
        let Ok(snapshot) = crate::movement::relocate::relocate_creature(
            runtime,
            target,
            &self.movement_cells,
            blocking,
            destination,
        ) else {
            return NotEnoughRoom;
        };
        // Crystal tile.cpp:1605,1630 emits movement callbacks for forced moves
        // too; trap.lua:23-44,59-69 applies the same entry/exit rules to monsters.
        crate::movement::monster_map::apply_committed_step_in(
            runtime,
            &self.movement_cells,
            target,
            snapshot.position(),
        );
        if let Some(map) = self.host.bundle_map() {
            map.facts
                .record_monster_step(crate::map::facts::MonsterStep {
                    actor: target,
                    from,
                    to: snapshot.position(),
                });
            super::paced_movement::monster_trap::apply_monster_trap_steps(
                runtime,
                states,
                attack,
                map,
                self.host.owner_now().get(),
            );
        }
        Moved
    }

    /// Crystal 201189f8 monster.cpp `isPushable`: the profile is pushable and can walk, for a
    /// summon as for a wild creature; game.cpp:1686 skips that question for a familiar.
    fn creature_pushable(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
            return false;
        };
        if snapshot.state.policy.is_familiar {
            return true;
        }
        let Some(content) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return false;
        };
        content
            .creature_profiles()
            .records
            .iter()
            .find(|record| {
                record.profile.target.key == snapshot.state.policy.definition_key
                    && record.profile.target.revision == snapshot.state.policy.definition_revision
            })
            .and_then(|record| record.behavior.as_ref())
            .is_some_and(|behavior| match &behavior.data {
                ProjectV2AuthoringProfileData::Behavior(behavior) => {
                    behavior.movement.pushable && behavior.movement.can_walk
                }
                _ => false,
            })
    }

    /// (protection zone, no-PvP zone) of one cell; `None` when its tile is unknown.
    fn push_zones(&self, at: MovementLocalPosition) -> Option<(bool, bool)> {
        let cells = &self.movement_cells;
        let cell = crate::content::LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        };
        match cells.spell_tiles().lookup(cells.scope(), cell) {
            Ok(tile) => Some((
                tile.flags().protection_zone,
                tile.no_pvp_zone().unwrap_or(false),
            )),
            Err(crate::content::SpellTileLookupError::Unknown)
                if crate::movement::relocate::accepted_entry_movement(cells) =>
            {
                Some((false, false))
            }
            Err(_) => None,
        }
    }
}
