//! Actual Channel periodic turns join fenced tile reads to the existing player
//! condition store. A historical field creator is never a current PvP grant.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::SpellItemError;
use crate::foundation::{ChannelRuntimeV1, ConnectionGeneration, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::spell_periodic::{
    combine_elements, standing_element, static_element,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::{
    ChannelSpellStates, qualified_protection_zone,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::{RuntimeUser, wait_runtime};
use oteryn_gameplay_durability::durability::native_world_items::SpellGroundTarget;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn run_condition_damage_cycle(&self, stop: &oteryn_foundation::CancellationToken) {
        use std::time::Duration;
        use tokio::time::Instant;

        const DISCOVERY: Duration = Duration::from_millis(20);
        loop {
            let mut wake = Instant::now() + DISCOVERY;
            let mut ready = Vec::new();
            // Asked before the guards: the end of a hold takes them for a moment.
            let still = self.host.stands_still();
            if let (Ok(runtime), Ok(states)) =
                (self.runtime.try_lock(), self.states.spell_states.try_lock())
            {
                if runtime.owner_fence().is_err() {
                    return;
                }
                let now = self.host.owner_now().get();
                for (actor, session, state) in &states.actors {
                    let Some(due) = state.owned_conditions().next_damage_tick_at() else {
                        continue;
                    };
                    if still
                        || states.is_dead(*actor)
                        || states.has_pending_spell_commit(*actor, *session)
                        || runtime.house_actor_state(*actor, *session).is_ok()
                        || !runtime
                            .player_control_facts(*actor, *session)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                    {
                        continue;
                    }
                    if due <= now {
                        ready.push((due, *actor, *session));
                    } else {
                        wake = wake.min(Instant::now() + Duration::from_micros(due - now));
                    }
                }
            }
            ready.sort_unstable_by_key(|(due, _, _)| *due);
            for (_, actor, session) in ready {
                tokio::select! {
                    () = stop.cancelled() => return,
                    _ = self.tick_spell_periodic(actor, session) => {}
                }
            }
            tokio::select! {
                () = stop.cancelled() => return,
                () = tokio::time::sleep_until(wake.max(Instant::now() + Duration::from_millis(1))) => {}
            }
        }
    }

    pub async fn tick_spell_periodic(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, ActorVitals)> {
        self.tick_spell_periodic_with_clock(actor, session, || self.host.owner_now())
            .await
    }

    // Tests can drive the same owner at an exact condition deadline.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn tick_spell_periodic_at(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        self.tick_spell_periodic_with_clock(actor, session, || now)
            .await
    }

    pub async fn tick_spell_periodic_with_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl FnOnce() -> oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        // The refresh of a connection comes here as well, and nobody is hurt during a hold.
        if self.host.stands_still() {
            return None;
        }
        let deadline = oteryn_gameplay_dispatch_core::gameplay_transport::operation_deadline(
            oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW,
        );
        oteryn_gameplay_dispatch_core::gameplay_transport::within_operation(
            deadline,
            self.tick_spell_periodic_until(actor, session, clock),
        )
        .await
        .ok()?
    }

    pub async fn tick_spell_periodic_until(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        clock: impl FnOnce() -> oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        match self.host.drain_step_publication(actor, session).await {
            Ok(_) => {}
            // Periodic ticks are opportunistic: the pending STEP keeps its phase and
            // its own command retries it through the FIFO; this tick is skipped.
            Err(
                oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::StepDrainError::HolderBusy(_)
                | oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::StepDrainError::Unavailable,
            ) => return None,
        }
        let cake_deadline = self.host.cake_regeneration_deadline();
        let seasonal_deadline = self.host.seasonal_regeneration_deadline();
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.optional_spell_lane_permit().await?;
        let wait = wait_runtime(RuntimeUser::Conditions);
        let mut runtime = wait.held(self.runtime.lock().await);
        let mut states = self.states.spell_states.lock().await;
        // The paid lever reserves these actors until the encounter owner publishes.
        if self.host.source_boss_publishing(session)
            || states.has_pending_spell_commit(actor, session)
        {
            return None;
        }
        // A hold may have begun while this turn waited.
        if self.host.stands_still() {
            return None;
        }
        // Keep the condition timestamp and remaining world window on the same turn.
        let now = clock();
        states.settle_held_time(actor, session, now.get());
        states
            .get_mut(&runtime, actor, session)?
            .expire_owner_premium(now.get())
            .ok()?;
        if (cake_deadline.is_some() || seasonal_deadline.is_some())
            && runtime.owner_fence().is_ok()
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            let state = states.get_mut(&runtime, actor, session)?;
            let content = runtime.content_pin().server_artifact_digest();
            if let Some(deadline) = cake_deadline {
                let _ = oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::apply_world_cake_regeneration(
                    state,
                    deadline,
                    now.get(),
                    content,
                    session,
                );
            }
            if let Some((deadline, percent)) = seasonal_deadline {
                let _ = oteryn_gameplay_dispatch_core::gameplay_transport::cake_event::apply_world_regeneration(
                    state,
                    deadline,
                    now.get(),
                    content,
                    session,
                    Some(percent),
                );
            }
        }
        if let Ok(position) = runtime.read_actor_position(actor) {
            states
                .get_mut(&runtime, actor, session)?
                .poll_divine_empowerment(actor, position.position(), now.get());
        }
        let state = states.get(&runtime, actor, session)?;
        if !crate::spell::actor_conditions::has_periodic_damage(state) {
            return states.tick_in_environment(
                &mut runtime,
                self.host.movement_cells(),
                actor,
                session,
                now,
            );
        }
        // COND-1c: a bundle World has no fixture qualified room; its periodic player damage
        // reads the same bundle view as combat (BUNDLE-COMBAT-ENABLE-1).
        let room = self.host.rooms().gate_periodic_damage()?;
        let source = self.active_generation?.native_gameplay()?;
        let position = runtime.borrow_movement_position().read(actor).ok()?;
        let target =
            SpellGroundTarget::from_native_owner(room, &runtime, position.position()).ok()?;
        let content_digest = runtime.content_pin().server_artifact_digest();
        let scope = runtime.binding().runtime_scope();
        let scope_generation = runtime.binding().scope_generation();
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        let connection_generation = states.cooldown_transport_generation(actor, session);
        let before = state.clone();
        let lane = permit.read_fence();
        drop((states, runtime, permit));
        // The Channel knows this fence. The tile read and the field transaction both prove it
        // against the stored session, so it is not read on its own first.
        let fence = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(*lease.character_id().as_bytes())
                .ok()?,
            game_session_id: session,
            connection_generation: ConnectionGeneration::new(connection_generation).ok()?,
            character_lease_generation: lease.generation(),
            runtime_scope: scope,
            scope_ownership_generation: scope_generation,
        };
        let still_current = |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates| {
            runtime.binding().runtime_scope() == scope
                && runtime.binding().scope_generation() == scope_generation
                && runtime.content_pin().server_artifact_digest() == content_digest
                && runtime.bound_attacker_lease(actor, session) == Ok(lease)
                && runtime.read_actor_position(actor) == Ok(position)
                && states.current_cooldown_transport(actor, session, connection_generation)
                && states.get(runtime, actor, session) == Some(&before)
                && !states.has_pending_spell_commit(actor, session)
                && !self.host.source_boss_publishing(session)
        };
        if before
            .owned_conditions()
            .instances()
            .iter()
            .any(|instance| {
                instance.provenance().lineage.is_some()
                    && (crate::gameplay_transport::pvp_live::is_player_hit(instance.provenance())
                        || instance
                            .provenance()
                            .source
                            .as_deref()
                            .is_some_and(|source| source.starts_with("player:field:")))
            })
        {
            return self
                .tick_player_fields(actor, session, now, fence, target, lane, before, position)
                .await;
        }
        let permit = self.spell_lane.try_resume_read(&lane)?;
        let read = self
            .root
            .read_standing_player_tile(
                &permit,
                self.character,
                self.holder,
                fence,
                content_digest,
                target,
            )
            .await;
        let mut runtime = self.runtime.try_lock().ok()?;
        let mut states = self.states.spell_states.try_lock().ok()?;
        if !still_current(&runtime, &states) || self.host.stands_still() {
            return None;
        }
        let read = match read {
            Ok(read) => read,
            // A busy holder or a session that is no longer this one leaves the tick due.
            Err(SpellItemError::Rejected("standing read current player fence mismatch")) => {
                return None;
            }
            Err(SpellItemError::Durability(error)) if error.is_holder_unavailable() => {
                return None;
            }
            Err(_) => {
                return states.tick_in_environment(
                    &mut runtime,
                    self.host.movement_cells(),
                    actor,
                    session,
                    now,
                );
            }
        };
        states.tick_with_standing_read(
            &mut runtime,
            self.host.movement_cells(),
            room,
            source,
            actor,
            session,
            now,
            &read,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "captured position, session and condition predecessors are independent"
    )]
    pub async fn tick_player_fields(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
        fence: CurrentCharacterItemFence,
        target: SpellGroundTarget,
        lane: crate::durability::spell_owner_commit::SpellLaneReadFence,
        before: crate::spell::cast::PlayerSpellState,
        origin: crate::foundation::MovementPositionSnapshot,
    ) -> Option<(u64, ActorVitals)> {
        use crate::durability::DurabilityError;
        use crate::durability::spell_item_transaction as storage;
        let source = self.active_generation?.native_gameplay()?;
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                None
            }
        })?;
        let mut context = (self, &target, &lane, &before);
        pass.run_with_context(&mut context, |holder, deadline, context| {
            Box::pin(async move {
                let (owner, target, lane, before) = context;
                let mut tx = storage::begin_field_owner_transaction(holder, deadline).await?;
                let permit = owner
                    .spell_lane
                    .try_resume_read(lane)
                    .ok_or(DurabilityError::Unavailable)?;
                let read = storage::read_standing_player_tile_in_transaction(
                    &mut tx,
                    &permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    source.source_digest(),
                    target,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let position = origin.position();
                let (cycle, captured) = {
                    let mut runtime = owner
                        .runtime
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner
                        .door
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if runtime.read_actor_position(actor) != Ok(origin)
                        || states.get(&runtime, actor, session) != Some(*before)
                        || !states.current_cooldown_transport(
                            actor,
                            session,
                            fence.connection_generation.get(),
                        )
                        || states.has_pending_spell_commit(actor, session)
                        || owner.host.source_boss_publishing(session)
                        || owner.host.stands_still()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let pz = qualified_protection_zone(&mut runtime, owner.host.movement_cells(), actor)
                        .ok_or(DurabilityError::Unavailable)?;
                    let static_tile = owner
                        .host.movement_cells()
                        .spell_tiles()
                        .lookup(
                            owner.host.movement_cells().scope(),
                            crate::content::LogicalCell {
                                x: position.x,
                                y: position.y,
                                z: i32::from(position.floor),
                            },
                        )
                        .ok();
                    let standing = if pz {
                        None
                    } else {
                        combine_elements(
                            standing_element(&read, source),
                            static_tile.map_or(Some(None), |tile| static_element(&tile, source)),
                        )
                        .ok_or(DurabilityError::Unavailable)?
                    };
                    let Some(cycle) = crate::spell::actor_conditions::stage_source_owner_cycle(
                        before,
                        now,
                        Some(TickFacts {
                            in_protection_zone: pz,
                            standing_on_field: standing,
                        }),
                        None,
                    )
                    .map_err(|_| DurabilityError::Unavailable)?
                    else {
                        return Ok(None);
                    };
                    let captured = crate::gameplay_transport::actor_spell::player_field::PlayerFieldTickFacts::capture(
                        owner,
                        &runtime,
                        &states,
                        &objects,
                        actor,
                        session,
                        position,
                        now.get(),
                        before,
                        &cycle.combat_ticks,
                    )?;
                    (cycle, captured)
                };
                let write = read
                    .authorize_write(&mut tx, &permit, owner.root)
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                let pending = owner
                    .stage_player_field_ticks(
                        &mut tx,
                        &captured,
                        &write,
                        actor,
                        session,
                        position,
                        now.get(),
                        false,
                        (*before).clone(),
                        cycle.next,
                        cycle.combat_ticks,
                    )
                    .await?;
                let mut receipt = {
                    let runtime = owner
                        .runtime
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let mut states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    let objects = owner
                        .door
                        .try_lock()
                        .map_err(|_| DurabilityError::Unavailable)?;
                    if !captured.matches_current(&runtime, &states, &objects, &pending) {
                        return Err(DurabilityError::Unavailable);
                    }
                    pending.reserve_install(&mut states)?;
                    permit.detach_receipt(pending, crate::gameplay_transport::actor_spell::player_field::park)
                };
                #[cfg(any(test, feature = "test-support"))]
                if crate::gameplay_transport::field_removal::faults::take(
                    crate::gameplay_transport::field_removal::faults::PLAYER,
                    false,
                ) {
                    tx.into_inner().rollback().await?;
                    return Err(DurabilityError::Unavailable);
                }
                receipt.commit(tx.into_inner(), deadline).await?;
                #[cfg(any(test, feature = "test-support"))]
                if crate::gameplay_transport::field_removal::faults::take(
                    crate::gameplay_transport::field_removal::faults::PLAYER,
                    true,
                ) {
                    return Err(DurabilityError::Unavailable);
                }
                let (mut permit, pending) =
                    receipt.try_resume().ok_or(DurabilityError::Unavailable)?;
                let window = permit.open_commit_window(pending, crate::gameplay_transport::actor_spell::player_field::park);
                let mut runtime = owner
                    .runtime
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                let mut states = owner
                    .states
                    .spell_states
                    .try_lock()
                    .map_err(|_| DurabilityError::Unavailable)?;
                if !window.attempt().matches_current(&runtime, &states) {
                    return Err(DurabilityError::Unavailable);
                }
                window.install().install(&mut runtime, &mut states);
                Ok(states
                    .get(&runtime, actor, session)
                    .map(|state| (state.revision(), state.vitals())))
            })
        })
        .await
        .ok()
        .flatten()
    }
}
