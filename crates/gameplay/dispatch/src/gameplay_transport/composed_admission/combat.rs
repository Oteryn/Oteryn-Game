use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn select_attack_target(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        command_id: u64,
        target: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
    ) -> oteryn_protocol_oteryn::attack::AttackIntentDisposition {
        let permit = if target.is_some() {
            let Some(permit) = self.spell_lane_permit().await else {
                return oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
            };
            Some(permit)
        } else {
            None
        };
        let rejected = oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected;
        let player = {
            let runtime = self.runtime.lock().await;
            target.and_then(|named| {
                runtime
                    .visible_entities()
                    .players
                    .iter()
                    .find(|player| {
                        player.actor.placement_identity() == named.identity
                            && player.generation == named.generation
                            && player.actor != actor
                    })
                    .map(|player| player.actor)
            })
        };
        let pvp = if let Some(player) = player {
            let Ok(id) = crate::foundation::CommandId::new(command_id) else {
                return rejected;
            };
            let Ok(Some(fence)) = self
                .root
                .read_command_gameplay_fence(self.character, game_session_id)
                .await
            else {
                return rejected;
            };
            let Ok(pass) = self.root.issue_command_semantic_pass().await else {
                return rejected;
            };
            Some((
                player,
                crate::foundation::CommandRef::new(game_session_id, id),
                fence,
                pass,
            ))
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
        if let Some((player, command, fence, pass)) = pvp {
            if !states.current_cooldown_transport(
                actor,
                game_session_id,
                fence.connection_generation.get(),
            ) {
                return rejected;
            }
            let (Some(permit), Some(room)) = (permit.as_ref(), room) else {
                return rejected;
            };
            let modes = self
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, game_session_id);
            let objects = self.door.lock().await;
            if !self
                .pvp_target_legal_with_pass(
                    permit, &runtime, &states, room, &objects, actor, player, command, modes,
                    fence, pass,
                )
                .await
                .is_ok_and(|result| result.is_some())
            {
                return rejected;
            }
        } else if target.is_some_and(|named| {
            runtime.visible_entities().players.iter().any(|player| {
                player.actor.placement_identity() == named.identity
                    && player.generation == named.generation
                    && player.actor != actor
            })
        }) {
            // The target became a player after classification. Require a fresh
            // selection with the fenced PvP check.
            return rejected;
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
        // ATTACK-1b lock order: runtime, spell states, attack.
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let mut attack = self.states.attack.lock().await;
        // Sample the deadlines after waiting for their owners.
        let now = self.owner_now();
        attack.settle_pacified_target(&runtime, &states, actor, game_session_id);
        attack.settle_invisible_target(&runtime, &states, actor, game_session_id, now);
        let mut state = attack.combat_state(actor, game_session_id, now);
        state.in_fight |= pvp_live::logout_blocked(&states, actor, game_session_id, now);
        #[cfg(feature = "qualification-cast-evidence")]
        if !state.in_fight
            && let Some(expiry) = attack.party_attack_state(actor, game_session_id)
                .and_then(|entry| entry.in_fight_until())
        {
            let now_us = now.get();
            let expires_at_us = expiry.get();
            // Keep late observations in the qualification log so a delayed projection cannot
            // be mistaken for a missing owner sample. The row still enforces one refresh period.
            if now_us <= expires_at_us.saturating_add(5_000_000) {
                drop(attack);
                drop(states);
                drop(runtime);
                super::operator_event(&format!(
                    "combat_lock_unlocked actor={}/{} now_us={now_us} expires_at_us={expires_at_us}",
                    actor.actor_local_id(), actor.actor_local_generation(),
                ));
            }
        }
        Some(state)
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
        self.refresh_attack_weapon(actor, game_session_id).await;
        self.drain_auto_attacks().await;
        let _ = self.drain_kill_rewards(game_session_id).await;
        self.observe_combat_state(actor, game_session_id).await
    }
}
