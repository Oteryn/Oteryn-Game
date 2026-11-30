//! PUSH-ROUTE-1: one admitted player pushes one adjacent creature or player one cell.
//! Canary `Game::playerMoveCreature` order: movability, throw range, adjacency, zones, room.
//! A refusal returns before any position commit, so nothing moves.
use super::*;
use crate::content::ProjectV2AuthoringProfileData;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};

enum Target {
    Creature(MovementLocalPosition),
    Player(GameSessionId, MovementPositionSnapshot),
}

#[cfg(test)]
thread_local! {
    static COMBAT_WAIT: std::cell::RefCell<Option<tokio::sync::oneshot::Sender<()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn observe_relocation_combat_wait() -> tokio::sync::oneshot::Receiver<()> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    COMBAT_WAIT.with_borrow_mut(|wait| {
        assert!(wait.replace(sender).is_none());
    });
    receiver
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Take the relocation owners in their normal order without waiting on a
    /// secondary owner while preventing other users from accessing the runtime.
    pub(super) async fn lock_monster_relocation(
        &self,
        legacy_doors: bool,
    ) -> (
        tokio::sync::MutexGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, super::actor_spell::ChannelSpellStates>,
        tokio::sync::MutexGuard<'_, super::attack::ChannelAttackStates>,
        Option<tokio::sync::MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>>,
    ) {
        loop {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop(runtime);
                drop(self.states.spell_states.lock().await);
                continue;
            };
            let Ok(attack) = self.states.attack.try_lock() else {
                drop((states, runtime));
                #[cfg(test)]
                if let Some(wait) = COMBAT_WAIT.with_borrow_mut(Option::take) {
                    let _ = wait.send(());
                }
                drop(self.states.attack.lock().await);
                continue;
            };
            let doors = if legacy_doors {
                let Ok(doors) = self.door.try_lock() else {
                    drop((attack, states, runtime));
                    drop(self.door.lock().await);
                    continue;
                };
                Some(doors)
            } else {
                None
            };
            return (runtime, states, attack, doors);
        }
    }

    pub(super) async fn push_creature_now(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        intent: CreaturePushIntent,
    ) -> CreaturePushDisposition {
        use CreaturePushDisposition::{
            DestinationOutOfReach, Moved, NotEnoughRoom, NotMovable, NotPossible, Rejected,
        };
        if !self.ensure_source_map_initialized().await {
            return Rejected;
        }
        let Some(_permit) = self.spell_lane_permit().await else {
            return Rejected;
        };
        let source_map = self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some());
        let bundle = self.bundle_map();
        let (mut runtime, states, mut attack, legacy) =
            self.lock_monster_relocation(!source_map && bundle.is_none()).await;
        if self.states.newhaven_travel.held(session) {
            return Rejected;
        }
        let Some(destination) = self
            .wire_position_frame(&runtime)
            .and_then(|frame| frame.unproject(intent.destination))
        else {
            return Rejected;
        };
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
            _ => return Rejected,
        };
        let entities = runtime.visible_entities();
        let matches = |entry: ExactActorRef, generation: u64| {
            entry.placement_identity() == intent.target.identity
                && generation == intent.target.generation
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
        } else if let Some(player) = entities
            .players
            .iter()
            .find(|entry| matches(entry.actor, entry.generation))
        {
            let census = runtime.positioned_melee_census().unwrap_or_default();
            let Some((_, snapshot, Some(target_session))) = census
                .into_iter()
                .find(|(entry, _, _)| *entry == player.actor)
            else {
                #[cfg(test)]
                eprintln!("M25 physical PUSH refusal at {}", line!());
                return NotPossible;
            };
            if states.is_dead(player.actor) || snapshot.context() != context {
                #[cfg(test)]
                eprintln!("M25 physical PUSH refusal at {}", line!());
                return NotPossible;
            }
            (player.actor, Target::Player(target_session, snapshot))
        } else {
            #[cfg(test)]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        };
        if target == actor {
            #[cfg(test)]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        }
        let from = match at {
            Target::Creature(position) => position,
            Target::Player(_, snapshot) => snapshot.position(),
        };
        let here = pusher.position();
        // Canary game.cpp:1851: the destination is a neighbour of the pushed creature.
        if destination.floor != from.floor
            || destination == from
            || (destination.x - from.x).abs() > 1
            || (destination.y - from.y).abs() > 1
        {
            return DestinationOutOfReach;
        }
        // Canary game.cpp:1856: the pushed creature stands next to the pusher.
        if here.floor != from.floor || (here.x - from.x).abs() > 1 || (here.y - from.y).abs() > 1 {
            #[cfg(test)]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        }
        // Canary game.cpp:1865: no push out of a protection or no-PvP zone into a weaker one.
        let (Some(origin), Some(landing)) = (self.push_zones(from), self.push_zones(destination))
        else {
            #[cfg(test)]
            eprintln!("M25 physical PUSH refusal at {}", line!());
            return NotPossible;
        };
        if (origin.0 && !landing.0) || (origin.1 && !landing.1) {
            #[cfg(test)]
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
                let (none, bundle_doors);
                let blocking: &dyn crate::map::floor::CellBlocker = if let Some(legacy) = &legacy {
                    legacy.blocking_cells()
                } else if source_map {
                    none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
                    &none
                } else if let Some(map) = bundle {
                    bundle_doors = crate::map::floor::BundleDoors(&map.facts);
                    &bundle_doors
                } else {
                    return NotPossible;
                };
                // Canary game.cpp:1862: the cell must admit the creature (walkable, no block).
                match crate::movement::relocate::relocate_creature(
                    &mut runtime,
                    target,
                    self.movement_cells(),
                    blocking,
                    destination,
                ) {
                    Ok(snapshot) => {
                        // Crystal tile.cpp:1605,1630 emits movement callbacks for forced moves
                        // too; trap.lua:23-44,59-69 applies the same entry/exit rules to monsters.
                        crate::movement::monster_map::apply_committed_step_in(
                            &mut runtime,
                            self.movement_cells(),
                            target,
                            snapshot.position(),
                        );
                        if let Some(map) = self.bundle_map() {
                            map.facts
                                .record_monster_step(crate::map::facts::MonsterStep {
                                    actor: target,
                                    from,
                                    to: snapshot.position(),
                                });
                            super::paced_movement::monster_trap::apply_monster_trap_steps(
                                &mut runtime,
                                &states,
                                &mut attack,
                                map,
                                self.owner_now().get(),
                            );
                        }
                        Moved
                    }
                    Err(_) => NotEnoughRoom,
                }
            }
            Target::Player(target_session, snapshot) => {
                let Ok(_physical_push) = runtime.prepare_player_push(
                    (actor, session, pusher),
                    (target, target_session, snapshot),
                    destination,
                ) else {
                    #[cfg(test)]
                    eprintln!("M25 physical PUSH refusal at {}", line!());
                    return NotPossible;
                };
                let direction = match (destination.x - from.x, destination.y - from.y) {
                    (0, -1) => StepDirection::North,
                    (1, 0) => StepDirection::East,
                    (0, 1) => StepDirection::South,
                    (-1, 0) => StepDirection::West,
                    // A diagonal push of a player is outside this slice.
                    _ => return NotPossible,
                };
                drop((legacy, attack, states, runtime));
                drop(_permit);
                // Canary creature.cpp:520: the pushed creature's step clock restarts.
                let holder = Arc::new(());
                if self.begin_actor_step_now(target, &holder).await.is_some() {
                    return NotMovable;
                }
                let (outcome, duration) = self
                    .tutorial_paced_step_from(
                        target,
                        target_session,
                        direction,
                        Some(snapshot),
                        Some((actor, pusher)),
                    )
                    .await;
                #[cfg(test)]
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
                self.record_actor_step_deadline_now(target, &holder, due)
                    .await;
                if outcome.disposition == StepDisposition::Moved {
                    self.source_boss_exit_after_movement(target, target_session, outcome.moved_to)
                        .await;
                }
                disposition
            }
        }
    }

    /// Canary monster.cpp:275: a wild creature whose profile is pushable and can walk.
    fn creature_pushable(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
            return false;
        };
        if snapshot.state.master.is_some() || snapshot.state.policy.is_familiar {
            return false;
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
        let cells = self.movement_cells();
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

macro_rules! authority_methods {
    () => {
        fn push_creature(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _session: $crate::foundation::GameSessionId,
            _intent: oteryn_protocol_oteryn::creature_push::CreaturePushIntent,
        ) -> impl std::future::Future<
            Output = oteryn_protocol_oteryn::creature_push::CreaturePushDisposition,
        > {
            async { oteryn_protocol_oteryn::creature_push::CreaturePushDisposition::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn push_creature(
            &self,
            actor: $crate::foundation::ExactActorRef,
            session: $crate::foundation::GameSessionId,
            intent: oteryn_protocol_oteryn::creature_push::CreaturePushIntent,
        ) -> oteryn_protocol_oteryn::creature_push::CreaturePushDisposition {
            self.push_creature_now(actor, session, intent).await
        }
    };
}
pub(super) use composed_methods;
