use super::super::pvp_live;
use super::*;
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, refusal_detail::RefusalDetail};

/// How often one selection reads the legality of a target that keeps moving.
const SELECTION_READS: u8 = 3;

/// A target as it was read, the modes it was read for, and whether it may be attacked.
type PlayerRead = (
    pvp_live::PreparedPvpTarget,
    oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
    bool,
);

#[cfg(test)]
tokio::task_local! {
    static FIXTURE_ATTACK_TURNS: ();
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn select_attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> AttackIntentDisposition {
        self.select_attack_target_with_refusal(actor, game_session_id, command_id, target)
            .await
            .unwrap_or(AttackIntentDisposition::Rejected)
    }

    pub(in crate::gameplay_transport) async fn select_attack_target_with_refusal(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> Result<AttackIntentDisposition, RefusalDetail> {
        let selection = self
            .states
            .attack
            .lock()
            .await
            .target_selection_revision(actor, game_session_id);
        let equipment = if let Some(named) = target {
            let candidate = {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                if states.get(&runtime, actor, game_session_id).is_none()
                    || states.player_ref_hidden_from(&runtime, actor, named, self.owner_now())
                {
                    None
                } else {
                    runtime
                        .visible_players_and_npcs()
                        .players
                        .into_iter()
                        .find_map(|player| {
                            if player.actor == actor
                                || player.actor.placement_identity() != named.identity
                                || player.generation != named.generation
                            {
                                return None;
                            }
                            let (session, _) = runtime.present_player_lease(player.actor).ok()?;
                            states.get(&runtime, player.actor, session)?;
                            Some((
                                player.actor,
                                session,
                                runtime.content_pin().server_artifact_digest(),
                            ))
                        })
                }
            };
            if let Some((target, session, digest)) = candidate {
                self.stage_pvp_equipment(target, session, digest).await
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        };
        if let Err(error) = &equipment
            && let Some(busy) = super::checkout_outcome(error)
        {
            // Retry the original with a fresh equipment snapshot after the holder returns.
            super::flag_busy(busy);
            return Err(RefusalDetail::Busy);
        }
        #[cfg(test)]
        pvp_live::faults::equipment_read(pvp_live::faults::EquipmentCheckpoint::Selection).await;
        let permit = if target.is_some() {
            match self.try_spell_lane_permit().await.checkout_outcome() {
                super::CheckoutOutcome::Acquired(permit) => Some(permit),
                super::CheckoutOutcome::Busy(busy) => {
                    super::flag_busy(busy);
                    return Err(RefusalDetail::Busy);
                }
                super::CheckoutOutcome::Failed(error) => {
                    super::report_checkout_failure(&error);
                    return Err(crate::gameplay_transport::pvp_expert::root_refusal(&error));
                }
            }
        } else {
            None
        };
        let room = self.rooms().gate_attack_target();
        // The legality of another player is read with only the lane held, then the choice is
        // checked again under the Channel guards. A target that moved meanwhile is read again.
        let mut read = None;
        let mut reads = 0;
        let (now, runtime, _states, control_lost) = loop {
            let now = self.owner_now();
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let Some(state) = states.get(&runtime, actor, game_session_id) else {
                return Err(RefusalDetail::AuthorityChanged);
            };
            // CONDITIONS-0 §3.5 / ATTACK-0 §3: a `pacified` held in the player store or the runtime
            // slot refuses a new target first; the typed gate stays in the operator log (§7) and
            // `set_target` rechecks the slot. Clearing (`None`) stays open.
            if target.is_some() {
                let gate = state
                    .owned_conditions()
                    .attack_target_gate(now.get())
                    .err()
                    .or_else(|| {
                        runtime
                            .actor_conditions(actor, Some(game_session_id))
                            .ok()
                            .and_then(|store| store.attack_target_gate(now.get()).err())
                    });
                if let Some(gate) = gate {
                    operator_event(&format!(
                        "event=attack_target_condition_gated gate={}",
                        gate.key()
                    ));
                    return Err(RefusalDetail::Pacified);
                }
                if states.is_dead(actor) {
                    return Err(RefusalDetail::NoPlayerControl);
                }
            }
            if let Some(target) = target
                && states.player_ref_hidden_from(&runtime, actor, target, now)
            {
                super::super::attack::log_target_reason(
                    "refuse",
                    command_id,
                    target,
                    super::super::attack::AttackTargetReason::Invisible,
                );
                return Ok(AttackIntentDisposition::TargetNotVisible);
            }
            let control_lost = target.is_some()
                && runtime
                    .player_control_facts(actor, game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_some());
            let Some((permit, player)) = permit
                .as_ref()
                .zip(target.and_then(|named| pvp_live::selected_player(&runtime, actor, named)))
            else {
                break (now, runtime, states, control_lost);
            };
            let room = room.ok_or(RefusalDetail::Unavailable)?;
            let not_allowed = if control_lost {
                RefusalDetail::NoPlayerControl
            } else {
                RefusalDetail::TargetNotAllowed
            };
            let equipment = equipment
                .as_ref()
                .map_err(pvp_live::selection_refusal)?
                .as_ref();
            let worn_changed =
                equipment.is_some_and(|worn| !worn.matches_runtime(&runtime, player));
            let modes = self
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, game_session_id);
            let objects = self.door.lock().await;
            let known = read
                .take()
                .filter(|(prepared, read_modes, _): &PlayerRead| {
                    *read_modes == modes && prepared.current_for(&runtime, &states, room, &objects)
                })
                .map(|(_, _, legal)| legal);
            let prepared = if known.is_some() {
                None
            } else {
                Some(
                    pvp_live::PreparedPvpTarget::capture(
                        &runtime,
                        &states,
                        room,
                        &objects,
                        (actor, game_session_id),
                        player,
                    )
                    .ok_or(not_allowed)?,
                )
            };
            if worn_changed {
                return Err(RefusalDetail::Busy);
            }
            let Some(prepared) = prepared else {
                if known != Some(true) {
                    return Err(not_allowed);
                }
                drop(objects);
                break (now, runtime, states, control_lost);
            };
            if reads == SELECTION_READS {
                return Err(RefusalDetail::Busy);
            }
            reads += 1;
            drop(objects);
            drop(states);
            drop(runtime);
            let command = crate::foundation::CommandId::new(command_id)
                .map(|id| crate::foundation::CommandRef::new(game_session_id, id))
                .map_err(|_| RefusalDetail::InvalidRequest)?;
            let legal = self
                .read_pvp_target(
                    permit,
                    room,
                    command,
                    modes,
                    &prepared,
                    equipment,
                    #[cfg(test)]
                    pvp_live::faults::EquipmentCheckpoint::SelectionRead,
                )
                .await
                .map_err(|error| pvp_live::selection_refusal(&error))?
                .is_some();
            read = Some((prepared, modes, legal));
        };
        let mut attack = self.states.attack.lock().await;
        if target.is_some() && attack.target_selection_revision(actor, game_session_id) != selection
        {
            return Err(RefusalDetail::AuthorityChanged);
        }
        match attack.set_target(
            &runtime,
            room,
            actor,
            game_session_id,
            now,
            target,
            command_id,
        ) {
            AttackIntentDisposition::Rejected if control_lost => {
                Err(RefusalDetail::NoPlayerControl)
            }
            AttackIntentDisposition::Rejected => Err(RefusalDetail::TargetNotAllowed),
            disposition => Ok(disposition),
        }
    }

    pub(in crate::gameplay_transport) async fn set_fight_modes(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        modes: oteryn_protocol_oteryn::attack::FightModes,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        let (runtime, states, mut attack) = self.runtime_with_combat_states().await;
        if states.get(&runtime, actor, game_session_id).is_some()
            && attack.set_modes(&runtime, actor, game_session_id, modes)
        {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        } else {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected
        }
    }

    pub(in crate::gameplay_transport) async fn runtime_with_combat_states(
        &self,
    ) -> (
        RuntimeGuard<'_, ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>,
        tokio::sync::MutexGuard<'_, super::attack::ChannelAttackStates>,
    ) {
        // A queued attack waiter keeps its turn if it can take the earlier
        // ATTACK-1b locks without waiting.
        let wait = wait_runtime(RuntimeUser::Combat);
        loop {
            let (runtime, spells) = self.lock_runtime_and_spell_states().await;
            if let Ok(attack) = self.states.attack.try_lock() {
                return (wait.held(runtime), spells, attack);
            }
            drop(spells);
            drop(runtime);
            let attack = self.states.attack.lock().await;
            if let Ok(runtime) = self.runtime.try_lock()
                && let Ok(spells) = self.states.spell_states.try_lock()
            {
                return (wait.held(runtime), spells, attack);
            }
        }
    }

    pub(in crate::gameplay_transport) async fn observe_actor_combat_state(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        self.actor_combat_state(actor, game_session_id, false).await
    }

    pub(super) async fn actor_combat_state(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        advance_tier_procs: bool,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        let mut permit = None;
        let mut staged_generation = None;
        let mut advance_tier_procs = advance_tier_procs;
        loop {
            {
                let (mut runtime, mut states, mut attack) = self.runtime_with_combat_states().await;
                let now = self.owner_now();
                attack.settle_pacified_target(&runtime, &states, actor, game_session_id);
                attack.settle_invisible_target(&runtime, &states, actor, game_session_id, now);
                if let Some(room) = self.rooms().gate_attack_target() {
                    attack.settle_held_target(&runtime, room, actor, game_session_id, now);
                }
                let mut state = attack.combat_state(actor, game_session_id, now);
                state.in_fight |= pvp_live::logout_blocked(&states, actor, game_session_id, now);
                if !advance_tier_procs
                    || staged_generation.is_some_and(|generation| {
                        !states.current_cooldown_transport(actor, game_session_id, generation)
                    })
                {
                    return Some(state);
                }
                let tiered_legs =
                    states
                        .get(&runtime, actor, game_session_id)
                        .is_some_and(|state| {
                            state.equipped_offence().legs_tier != 0
                                || oteryn_gameplay_foundation::scheduled_events::current_rates()
                                    .overload_profile
                                    .is_some()
                        });
                let outside_protection_zone = (state.in_fight || tiered_legs)
                    && actor_spell::qualified_protection_zone(
                        &mut runtime,
                        self.movement_cells(),
                        actor,
                    ) == Some(false);
                let who = (actor, game_session_id);
                let transcendence = if tiered_legs && outside_protection_zone {
                    self.active_generation
                        .and_then(|active| active.native_gameplay())
                        .and_then(|content| {
                            attack.prepare_transcendence(&runtime, &states, content, who, now)
                        })
                } else {
                    None
                };
                let momentum = attack.prepare_momentum(
                    &runtime,
                    &states,
                    who,
                    now,
                    outside_protection_zone,
                    |tick| {
                        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                            runtime.content_pin().server_artifact_digest(),
                        );
                        super::super::attack::momentum::seeded_roll(&root, actor, tick)
                    },
                );
                if transcendence.is_none() && momentum.is_none() {
                    return Some(state);
                }
                if permit.is_some() {
                    if let Some(trial) = transcendence {
                        attack.commit_transcendence(&runtime, &mut states, who, trial);
                    }
                    if let Some(trial) = momentum {
                        attack.commit_momentum(&runtime, &mut states, who, now, trial);
                    }
                    return Some(state);
                }
                staged_generation =
                    Some(states.cooldown_transport_generation(actor, game_session_id));
            }
            // A winning trial may have gone stale while the writer was busy.
            // Recheck session, gear, fight status and cooldowns under the owner.
            permit = self.optional_spell_lane_permit().await;
            advance_tier_procs = permit.is_some();
        }
    }

    pub(in crate::gameplay_transport) async fn tick_actor_combat(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        if !self.ensure_source_map_initialized().await {
            // A deferred map pass still has a current combat deadline to publish.
            return self.observe_combat_state(actor, game_session_id).await;
        }
        self.refresh_attack_and_rewards(actor, game_session_id)
            .await;
        self.actor_combat_state(actor, game_session_id, true).await
    }

    pub(super) async fn refresh_attack_and_rewards(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) {
        #[cfg(test)]
        if FIXTURE_ATTACK_TURNS.try_with(|()| ()).is_ok() {
            return;
        }
        self.refresh_attack_weapon(actor, game_session_id).await;
        self.tick_auto_attacks(actor, game_session_id).await;
        // The cooldown of a dead boss goes before its reward, so a crash between the two
        // never leaves the reward without the cooldown. One that the busy database could not
        // take stays for the next refresh.
        let _ = self.settle_kill_charges(game_session_id).await;
        self.refresh_kill_rewards(game_session_id).await;
        self.settle_door_calls(game_session_id).await;
        self.settle_fight_items(game_session_id).await;
    }

    /// A fixture that drives swings and reward settlement explicitly still sends
    /// its commands through the wire. Its connection timers only observe combat.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn with_fixture_attack_turns<F: std::future::Future>(
        fixture: F,
    ) -> F::Output {
        FIXTURE_ATTACK_TURNS.scope((), fixture).await
    }
}
