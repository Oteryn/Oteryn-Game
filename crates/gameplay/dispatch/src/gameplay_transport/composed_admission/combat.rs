use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn select_attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        let equipment = if let Some(named) = target {
            let candidate = {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                runtime
                    .visible_entities()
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
            };
            if let Some((target, session, digest)) = candidate {
                match self.stage_pvp_equipment(target, session, digest).await {
                    Ok(equipment) => equipment,
                    // The attack wire's command refusal leaves the session and held target intact.
                    Err(_) => {
                        return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
                    }
                }
            } else {
                None
            }
        } else {
            None
        };
        let permit = if target.is_some() {
            let Some(permit) = self.spell_lane_permit().await else {
                return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
            };
            Some(permit)
        } else {
            None
        };
        let now = self.owner_now();
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let Some(state) = states.get(&runtime, actor, game_session_id) else {
            return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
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
                return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
            }
            if states.is_dead(actor) {
                return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
            }
        }
        let room = self.rooms().gate_attack_target();
        if target.is_some_and(|target| states.player_ref_hidden_from(&runtime, actor, target, now))
        {
            return oteryn_protocol_oteryn::attack::AttackIntentDisposition::TargetNotVisible;
        }
        if let Some(permit) = permit.as_ref()
            && !self
                .pvp_selection_allowed(
                    permit,
                    &runtime,
                    &states,
                    room,
                    actor,
                    game_session_id,
                    command_id,
                    target,
                    equipment.as_ref(),
                )
                .await
        {
            return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
        }
        self.states.attack.lock().await.set_target(
            &runtime,
            room,
            actor,
            game_session_id,
            now,
            target,
            command_id,
        )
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
