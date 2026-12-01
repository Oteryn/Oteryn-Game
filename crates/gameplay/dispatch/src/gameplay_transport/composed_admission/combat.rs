use super::*;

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
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        self.try_select_attack_target(actor, game_session_id, command_id, target)
            .await
            .unwrap_or(oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected)
    }

    pub(in crate::gameplay_transport) async fn try_select_attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> Result<
        oteryn_protocol_oteryn::attack::AttackIntentDisposition,
        crate::durability::DurabilityError,
    > {
        use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
        let room = self.rooms().gate_attack_target();
        let player_for = |runtime: &crate::foundation::ChannelRuntimeV1| {
            let named = target?;
            runtime
                .visible_entities()
                .players
                .iter()
                .find(|p| {
                    p.actor != actor
                        && p.actor.placement_identity() == named.identity
                        && p.generation == named.generation
                })
                .map(|p| p.actor)
        };
        let observed = {
            let runtime = self.runtime.lock().await;
            if let Some(player) = player_for(&runtime) {
                let Some(room) = room else {
                    return Ok(AttackIntentDisposition::Rejected);
                };
                let states = self.states.spell_states.lock().await;
                let objects = self.door.lock().await;
                let attack = self.states.attack.lock().await;
                let Some(observed) = self.observe_pvp_swing(
                    &runtime,
                    &states,
                    room,
                    &objects,
                    (actor, game_session_id),
                    player,
                    attack.pvp_intent(actor, game_session_id),
                    self.owner_now(),
                ) else {
                    if target.is_some_and(|target| {
                        states.player_ref_hidden_from(&runtime, actor, target, self.owner_now())
                    }) {
                        return Ok(AttackIntentDisposition::TargetNotVisible);
                    }
                    return Ok(AttackIntentDisposition::Rejected);
                };
                Some((room, player, observed))
            } else {
                None
            }
        };
        let legal = if let Some((room, _, observed)) = &observed {
            let Ok(id) = crate::foundation::CommandId::new(command_id) else {
                return Ok(AttackIntentDisposition::Rejected);
            };
            self.pvp_target_legal(
                room,
                observed,
                crate::foundation::CommandRef::new(game_session_id, id),
            )
            .await?
            .is_some()
        } else {
            true
        };
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let now = self.owner_now();
        let Some(state) = states.get(&runtime, actor, game_session_id) else {
            return Ok(AttackIntentDisposition::Rejected);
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
                return Ok(AttackIntentDisposition::Rejected);
            }
            if states.is_dead(actor) {
                return Ok(AttackIntentDisposition::Rejected);
            }
        }
        if target.is_some_and(|target| states.player_ref_hidden_from(&runtime, actor, target, now))
        {
            return Ok(AttackIntentDisposition::TargetNotVisible);
        }
        if player_for(&runtime) != observed.as_ref().map(|(_, player, _)| *player) {
            return Err(crate::durability::DurabilityError::Unavailable);
        }
        if let Some((room, player, observed)) = observed
            && self
                .observe_pvp_swing(
                    &runtime,
                    &states,
                    room,
                    &objects,
                    (actor, game_session_id),
                    player,
                    attack.pvp_intent(actor, game_session_id),
                    now,
                )
                .as_ref()
                != Some(&observed)
        {
            return Err(crate::durability::DurabilityError::Unavailable);
        }
        if !legal {
            return Ok(AttackIntentDisposition::Rejected);
        }
        Ok(attack.set_target(
            &runtime,
            room,
            actor,
            game_session_id,
            now,
            target,
            command_id,
        ))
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
        let mut permit = None;
        let mut staged_generation = None;
        let mut advance_momentum = advance_momentum;
        loop {
            {
                // ATTACK-1b lock order: runtime, spell states, attack.
                let mut runtime = self.runtime.lock().await;
                let mut states = self.states.spell_states.lock().await;
                let mut attack = self.states.attack.lock().await;
                let now = self.owner_now();
                attack.settle_pacified_target(&runtime, &states, actor, game_session_id);
                attack.settle_invisible_target(&runtime, &states, actor, game_session_id, now);
                let mut state = attack.combat_state(actor, game_session_id, now);
                state.in_fight |= pvp_live::logout_blocked(&states, actor, game_session_id, now);
                if !advance_momentum
                    || staged_generation.is_some_and(|generation| {
                        !states.current_cooldown_transport(actor, game_session_id, generation)
                    })
                {
                    return Some(state);
                }
                let outside_protection_zone = state.in_fight
                    && actor_spell::qualified_protection_zone(
                        &mut runtime,
                        self.movement_cells(),
                        actor,
                    ) == Some(false);
                let who = (actor, game_session_id);
                let Some(trial) = attack.prepare_momentum(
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
                ) else {
                    return Some(state);
                };
                if permit.is_some() {
                    attack.commit_momentum(&runtime, &mut states, who, now, trial);
                    return Some(state);
                }
                staged_generation =
                    Some(states.cooldown_transport_generation(actor, game_session_id));
            }
            // A winning trial may have gone stale while the writer was busy.
            // Recheck session, gear, fight status and cooldowns under the owner.
            permit = self.spell_lane_permit().await;
            advance_momentum = permit.is_some();
        }
    }

    pub(in crate::gameplay_transport) async fn tick_actor_combat(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        if !self.ensure_source_map_initialized().await {
            return None;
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
        self.drain_auto_attacks().await;
        let _ = self.drain_kill_rewards(game_session_id).await;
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
