use super::super::actor_spell::ChannelSpellStates;
use super::*;
use crate::foundation::CommandRef;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn select_attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        use pvp_live::PreparedSwingTarget;

        let room = self.rooms().gate_attack_target();
        let check_intent =
            |runtime: &ChannelRuntimeV1, states: &ChannelSpellStates, now: SemanticTimeMicros| {
                let state = states
                    .get(runtime, actor, game_session_id)
                    .ok_or(AttackIntentDisposition::Rejected)?;
                // Clearing a target stays available even while the actor is pacified.
                if let Some(target) = target {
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
                        return Err(AttackIntentDisposition::Rejected);
                    }
                    if states.is_dead(actor) {
                        return Err(AttackIntentDisposition::Rejected);
                    }
                    if states.player_ref_hidden_from(runtime, actor, target, now) {
                        return Err(AttackIntentDisposition::TargetNotVisible);
                    }
                }
                Ok(())
            };
        let commit_intent = |runtime: &ChannelRuntimeV1,
                             attack: &mut super::super::attack::ChannelAttackStates,
                             now| {
            attack.set_target(
                runtime,
                room,
                actor,
                game_session_id,
                now,
                target,
                command_id,
            )
        };
        let (room, prepared, revision) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let named_player = target.and_then(|named| {
                runtime
                    .visible_entities()
                    .players
                    .iter()
                    .find_map(|player| {
                        (player.actor != actor
                            && player.actor.placement_identity() == named.identity
                            && player.generation == named.generation)
                            .then_some(player.actor)
                    })
            });
            let Some(player) = named_player else {
                let mut attack = self.states.attack.lock().await;
                let now = self.owner_now();
                return match check_intent(&runtime, &states, now) {
                    Ok(()) => commit_intent(&runtime, &mut attack, now),
                    Err(disposition) => disposition,
                };
            };
            let Some(room) = room else {
                return AttackIntentDisposition::Rejected;
            };
            let objects = self.door.lock().await;
            let attack = self.states.attack.lock().await;
            if let Err(disposition) = check_intent(&runtime, &states, self.owner_now()) {
                return disposition;
            }
            let Some(prepared) = PreparedSwingTarget::new(
                &runtime,
                &states,
                room,
                &objects,
                actor,
                game_session_id,
                player,
            ) else {
                return AttackIntentDisposition::Rejected;
            };
            let revision = attack.target_selection_revision(actor, game_session_id);
            (room, prepared, revision)
        };
        let Ok(id) = crate::foundation::CommandId::new(command_id) else {
            return AttackIntentDisposition::Rejected;
        };
        let command = CommandRef::new(game_session_id, id);
        let budget = AdmissionRetryBudget::for_command(self.root);
        budget
            .retry_command_guard(async || {
                use crate::durability::DurabilityError;
                let result = self
                    .root
                    .with_periodic_lock_budget(async {
                        let permit = self.try_spell_lane_permit().await?;
                        let Some(legality) = self
                            .swing_pvp_legality(&permit, room, command, &prepared)
                            .await?
                        else {
                            return Ok(AttackIntentDisposition::Rejected);
                        };
                        #[cfg(test)]
                        super::super::attack::io_test::pause(
                            super::super::attack::io_test::Phase::Selection,
                        )
                        .await;
                        let prove = |legality: &mut pvp_live::SwingPvpLegality| {
                            let busy = |_| DurabilityError::RootUnavailable;
                            let runtime = self.runtime.try_lock().map_err(busy)?;
                            let states = self.states.spell_states.try_lock().map_err(busy)?;
                            let objects = self.door.try_lock().map_err(busy)?;
                            let mut attack = self.states.attack.try_lock().map_err(busy)?;
                            let now = self.owner_now();
                            if let Err(disposition) = check_intent(&runtime, &states, now) {
                                return Ok(disposition);
                            }
                            if attack.target_selection_revision(actor, game_session_id) != revision
                                || !prepared.current_for(&runtime, &states, room, &objects)
                                || !prepared.allows_combat(
                                    &runtime,
                                    &states,
                                    &self.states.player_trades,
                                    now,
                                )
                                || !legality.allowed(
                                    &runtime,
                                    attack.expert_modes(actor, game_session_id),
                                )?
                            {
                                return Ok(AttackIntentDisposition::Rejected);
                            }
                            Ok(commit_intent(&runtime, &mut attack, now))
                        };
                        self.with_swing_proof(
                            &mut (&prepared, legality, prove),
                            |(prepared, legality, prove), tx| {
                                Box::pin(async move {
                                    legality.refresh_relations(tx, prepared).await?;
                                    prove(legality)
                                })
                            },
                        )
                        .await
                    })
                    .await;
                result.map_err(|error| {
                    if pvp_live::retryable_swing_contention(&error) {
                        #[cfg(test)]
                        super::super::attack::io_test::signal(
                            super::super::attack::io_test::Phase::SelectionBusy,
                        );
                        DurabilityError::RootUnavailable
                    } else {
                        error
                    }
                })
            })
            .await
            .unwrap_or(AttackIntentDisposition::Rejected)
    }

    pub(in crate::gameplay_transport) async fn set_fight_modes(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        modes: oteryn_protocol_oteryn::attack::FightModes,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        if states.get(&runtime, actor, game_session_id).is_some()
            && self
                .states
                .attack
                .lock()
                .await
                .set_modes(&runtime, actor, game_session_id, modes)
        {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
        } else {
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected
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
        advance_momentum: bool,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        // Momentum writes spell cooldowns under the same lane as their other writers.
        let permit = if advance_momentum {
            self.spell_lane_permit().await
        } else {
            None
        };
        let now = self.owner_now();
        // ATTACK-1b lock order: runtime, spell states, attack.
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let mut attack = self.states.attack.lock().await;
        attack.settle_pacified_target(&runtime, &states, actor, game_session_id);
        attack.settle_invisible_target(&runtime, &states, actor, game_session_id, now);
        let mut state = attack.combat_state(actor, game_session_id, now);
        state.in_fight |= pvp_live::logout_blocked(&states, actor, game_session_id, now);
        if let Some(_permit) = permit {
            let outside_protection_zone = state.in_fight
                && actor_spell::qualified_protection_zone(
                    &mut runtime,
                    self.movement_cells(),
                    actor,
                ) == Some(false);
            attack.tick_momentum(
                &runtime,
                &mut states,
                (actor, game_session_id),
                now,
                outside_protection_zone,
                |tick| {
                    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                        runtime.content_pin().server_artifact_digest(),
                    );
                    super::super::attack::momentum::seeded_roll(&root, actor, tick)
                },
            );
        }
        Some(state)
    }

    pub(in crate::gameplay_transport) async fn tick_actor_combat(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        if !self.ensure_source_map_initialized().await {
            return None;
        }
        self.refresh_attack_weapon(actor, game_session_id).await;
        self.drain_auto_attacks().await;
        let _ = self.drain_kill_rewards(game_session_id).await;
        self.actor_combat_state(actor, game_session_id, true).await
    }
}
