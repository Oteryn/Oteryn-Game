use super::super::resting_area::{RestingTick, current_vitals_owner};
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn observe_actor_vitals(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        if self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, game_session_id)
            .is_ok()
        {
            let fence = self
                .root
                .observe_current_gameplay_fence(self.character, game_session_id, true)
                .await
                .ok()??
                .item_fence();
            return self.observe_house_actor_vitals(actor, fence).await;
        }
        if !self
            .prepare_channel_vitals(actor, game_session_id, None)
            .await
        {
            return None;
        }
        let (runtime, states) = self.runtime_with_spell_states().await;
        actor_spell::observe_vitals(&runtime, &states, actor, game_session_id)
    }

    pub(in crate::gameplay_transport) async fn observe_house_actor_vitals(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let session = fence.game_session_id;
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        if !states.current_cooldown_transport(actor, session, fence.connection_generation.get()) {
            return None;
        }
        self.refresh_house_wheel_vitals(&runtime, &mut states, actor, fence);
        states.house_vitals(&runtime, actor, session, fence)
    }

    pub(in crate::gameplay_transport) async fn await_current_join_transport(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<tokio::sync::MutexGuard<'_, actor_spell::ChannelSpellStates>> {
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        loop {
            let decision = {
                let (runtime, states) = self.runtime_with_spell_states().await;
                // An evicted generation entry defaults to the fresh generation.
                // Require exact runtime custody even when that lookup agrees.
                if states.cooldown_transport_generation(actor, session) != generation
                    || (runtime.player_control_facts(actor, session).is_err()
                        && runtime.house_actor_state(actor, session).is_err())
                {
                    return None;
                }
                let Some(decision) = states.transport_view_pause(actor, session, generation) else {
                    return Some(states);
                };
                decision
            };
            super::connection::join_leaf_wait(crate::durability::ROOT_RECOVERY_WINDOW, decision)
                .await?;
        }
    }

    pub(in crate::gameplay_transport) async fn observe_actor_join(
        &self,
        actor: ExactActorRef,
        admitted: crate::gameplay_transport::connection::AdmittedSession,
        house: bool,
    ) -> crate::gameplay_transport::spell_cooldowns::JoinVitals {
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        loop {
            if self
                .await_current_join_transport(actor, admitted)
                .await
                .is_none()
            {
                return (None, None);
            }
            let ready = house
                || self
                    .prepare_channel_vitals(actor, session, Some(generation))
                    .await;
            let (runtime, mut states) = self.runtime_with_spell_states().await;
            if states.cooldown_transport_generation(actor, session) != generation {
                return (None, None);
            }
            if let Some(decision) = states.transport_view_pause(actor, session, generation) {
                drop(states);
                drop(runtime);
                if super::connection::join_leaf_wait(
                    crate::durability::ROOT_RECOVERY_WINDOW,
                    decision,
                )
                .await
                .is_none()
                {
                    return (None, None);
                }
                continue;
            }
            let cooldowns = states.subscribe_cooldowns(&runtime, actor, admitted, self.spells);
            let vitals = if house {
                admitted
                    .item_fence
                    .filter(|fence| fence.connection_generation.get() == generation)
                    .filter(|fence| fence.game_session_id == session)
                    .and_then(|fence| {
                        self.refresh_house_wheel_vitals(&runtime, &mut states, actor, fence);
                        states.house_vitals(&runtime, actor, session, fence)
                    })
            } else if ready {
                actor_spell::observe_vitals(&runtime, &states, actor, session)
            } else {
                None
            };
            return (vitals, cooldowns);
        }
    }

    async fn prepare_channel_vitals(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        generation: Option<u64>,
    ) -> bool {
        self.load_wheel_gift_for_transport(actor, game_session_id, generation)
            .await;
        self.refresh_wheel_vitals_for_transport(actor, game_session_id, generation)
            .await;
        let restored = pvp_live::tracked(
            &*self.states.spell_states.lock().await,
            actor,
            game_session_id,
        );
        restored
            || self
                .refresh_pvp_locks_for_transport(actor, game_session_id, generation)
                .await
    }

    async fn prepare_actor_vitals(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        // Named House residents also own these persistent native conditions.
        self.drome_sync(session, false).await
            && self.reconcile_pending_item_effects(actor, session).await
            && super::super::item_use::gourmet::checkpoint(self, actor, session, false).await
    }

    pub(in crate::gameplay_transport) async fn tick_house_actor_vitals(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let session = admitted.game_session_id;
        let fence = admitted.item_fence?;
        let generation = admitted.continuity.connection_generation;
        if fence.game_session_id != session
            || fence.connection_generation.get() != generation
            || !self
                .states
                .spell_states
                .lock()
                .await
                .current_cooldown_transport(actor, session, generation)
        {
            return None;
        }
        self.expire_house_furniture_on_tick(actor, session, Some(fence))
            .await;
        let ready = self.reconcile_pending_item_effects(actor, session).await
            && super::super::item_use::gourmet::checkpoint_for_house_transport(self, actor, fence)
                .await;
        if ready {
            self.load_wheel_gift_for_transport(actor, session, Some(generation))
                .await;
        }
        let deadline = self.cake_regeneration_deadline();
        let seasonal = self.seasonal_regeneration_deadline();
        let (runtime, mut states) = self.runtime_with_spell_states().await;
        if !states.current_cooldown_transport(actor, session, fence.connection_generation.get()) {
            return None;
        }
        self.refresh_house_wheel_vitals(&runtime, &mut states, actor, fence);
        if ready
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_some()
            && !states.has_pending_spell_commit(actor, session)
            && runtime
                .assert_house_actor_spell_unreserved(actor, session)
                .is_ok()
            && runtime.house_player_writes_fenced(actor, session) == Ok(false)
            && let Some(state) = states.house_state_mut(&runtime, actor, session, fence)
        {
            super::super::cake_event::tick_house_regeneration(
                state,
                deadline,
                self.owner_now().get(),
                runtime.content_pin().server_artifact_digest(),
                session,
            );
            if let Some((deadline, percent)) = seasonal {
                let now = self.owner_now().get();
                let _ = super::super::cake_event::apply_world_regeneration(
                    state,
                    deadline,
                    now,
                    runtime.content_pin().server_artifact_digest(),
                    session,
                    Some(percent),
                );
                let _ = crate::spell::actor_conditions::tick_spell_regeneration(
                    state,
                    now,
                    super::super::cake_event::SEASON_REGENERATION_KEY,
                );
            }
        }
        states.house_vitals(&runtime, actor, session, fence)
    }

    pub(in crate::gameplay_transport) fn advance_actor_regeneration(
        &self,
        actor: ExactActorRef,
        admitted: AdmittedSession,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        self.active_generation?.native_gameplay()?;
        let session = admitted.game_session_id;
        let mut runtime = self.runtime.try_lock().ok()?;
        let mut states = self.states.spell_states.try_lock().ok()?;
        if !current_vitals_owner(
            &runtime,
            &states,
            actor,
            session,
            admitted.continuity.connection_generation,
        ) || states.is_dead(actor)
        {
            return None;
        }
        // Resting tiers and their effects are qualified by the full owner pass.
        if actor_spell::qualified_protection_zone(&mut runtime, self.movement_cells(), actor)? {
            return None;
        }
        let state = states.get_mut(&runtime, actor, session)?;
        state
            .advance_native_regeneration(self.owner_now().get(), false)
            .then(|| (state.revision(), state.vitals()))
    }

    pub(in crate::gameplay_transport) async fn tick_actor_vitals(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        continuity: &SessionContinuity,
    ) -> Option<(u64, actor_spell::ActorVitals)> {
        let generation = continuity.connection_generation;
        let death_occurrence_selected = continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1);
        if !self.prepare_actor_vitals(actor, game_session_id).await {
            return None;
        }
        if self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, game_session_id)
            .is_ok()
        {
            self.load_wheel_gift(actor, game_session_id).await;
            // The House service projects vitals from its admitted item fence.
            // Here the cadence only needs to advance the condition owners.
            return None;
        }
        {
            let (runtime, states) = self.runtime_with_spell_states().await;
            if !current_vitals_owner(&runtime, &states, actor, game_session_id, generation) {
                return None;
            }
        }
        if !self.ensure_source_map_initialized().await {
            return None;
        }
        // I10a: the real one-second Channel cadence owns splash expiry, independently of
        // another fluid use or a map/object read.
        let _ = self
            .root
            .expire_item_fluid_splashes(
                self.character,
                *self.world_id.as_bytes(),
                *self.channel_id.as_bytes(),
            )
            .await;
        self.load_wheel_gift(actor, game_session_id).await;
        // Creature work belongs to the shared source-owner cycle. A connection's
        // vitals refresh must not census or qualify the world's monster population.
        let _ = self.save_wheel_gift(actor, game_session_id, false).await;
        self.refresh_attack_and_rewards(actor, game_session_id)
            .await;
        self.apply_soul_kills(actor, game_session_id).await;
        self.drain_source_item_deadlines().await;
        self.drain_source_party_deadlines_bounded().await;
        // Publish lethal vitals before moving the actor or replacing them with respawn vitals.
        let (death, lethal) = {
            let (runtime, states) = self.runtime_with_spell_states().await;
            let death = states.player_death(&runtime, actor, game_session_id);
            let lethal = if death.is_some() {
                if !states.current_cooldown_transport(
                    actor,
                    game_session_id,
                    continuity.connection_generation,
                ) {
                    return None;
                }
                let lethal =
                    actor_spell::observe_vitals(&runtime, &states, actor, game_session_id)?;
                (lethal.0 > continuity.vitals_revision).then_some(lethal)
            } else {
                None
            };
            (death, lethal)
        };
        if let Some(death) = death {
            if let Some((revision, mut vitals)) = lethal {
                if death_occurrence_selected {
                    vitals.death_occurrence_id = self
                        .lethal_vitals_occurrence(actor, game_session_id, death)
                        .await
                        .ok()?;
                }
                return Some((revision, vitals));
            }
            self.end_death_summons(actor, game_session_id, death)
                .await?;
            return self
                .respawn_after_death(actor, game_session_id, death)
                .await;
        }
        self.refresh_level_up_vitals(actor, game_session_id).await;
        self.refresh_marked_titles(actor, game_session_id).await;
        self.load_wheel_gift(actor, game_session_id).await;
        self.refresh_wheel_vitals(actor, game_session_id).await;
        // Spell-capable sessions can omit the combat-state domain and its faster cadence.
        let _ = self.actor_combat_state(actor, game_session_id, true).await;
        #[cfg(test)]
        self.states.test_vitals_momentum_checked.notify_one();
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_some()
        {
            let _ = self
                .refresh_source_party_presence(actor, game_session_id)
                .await;
        }
        let _ = self
            .refresh_and_apply_spell_access(actor, game_session_id)
            .await;
        let party_vitals = self
            .refresh_source_party_serene(actor, game_session_id)
            .await;
        // PKG-P3/P10 UNVERIFIED: map evidence currently identifies PZ tiles, not
        // Global's narrower resting-area subset. This preserves the existing tile gate.
        {
            let (mut runtime, mut states) = self.runtime_with_spell_states().await;
            if !current_vitals_owner(&runtime, &states, actor, game_session_id, generation) {
                return None;
            }
            let inside =
                actor_spell::qualified_protection_zone(&mut runtime, self.movement_cells(), actor)
                    == Some(true);
            // Winter Update 2026: the area's tier no longer depends on the streak.
            let streak = self
                .states
                .resting_areas
                .tier(game_session_id, actor, inside);
            if let Some(state) = states.get_mut(&runtime, actor, game_session_id) {
                state.set_resting_streak(streak);
            }
        }
        let result = if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_some()
        {
            self.tick_spell_periodic(actor, game_session_id).await
        } else {
            let now = self.owner_now();
            let (mut runtime, mut states) = self.runtime_with_spell_states().await;
            if !current_vitals_owner(&runtime, &states, actor, game_session_id, generation) {
                return None;
            }
            states.tick_in_environment(
                &mut runtime,
                self.movement_cells(),
                actor,
                game_session_id,
                now,
            )
        };
        let fifth_taint = self.tick_soul_war_fifth_taint(actor, game_session_id).await;
        let resting = {
            let (mut runtime, mut states) = self.runtime_with_spell_states().await;
            if !current_vitals_owner(&runtime, &states, actor, game_session_id, generation) {
                return None;
            }
            let now = self.owner_now();
            let inside =
                actor_spell::qualified_protection_zone(&mut runtime, self.movement_cells(), actor)
                    == Some(true);
            let stamina = states.live_stamina(actor, game_session_id).unwrap_or(2520);
            let premium = states
                .get(&runtime, actor, game_session_id)
                .is_some_and(|state| state.hunting_premium_current(now.get()));
            let soul_interval = states
                .get(&runtime, actor, game_session_id)
                .map_or(120, |state| {
                    super::super::resting_area::soul_interval(
                        state.character_facts().vocation,
                        premium,
                    )
                });
            let (stamina_due, soul_due) = self.states.resting_areas.cadence_at(
                game_session_id,
                actor,
                RestingTick {
                    now: Some(now),
                    inside,
                    premium,
                    stamina,
                    soul_interval,
                },
            );
            if stamina_due {
                states.gain_resting_stamina(actor, game_session_id);
            }
            if inside {
                states.apply_resting_soul(&runtime, actor, game_session_id, soul_due)
            } else {
                None
            }
        };
        let _ = self
            .save_periodic_spell_training(actor, game_session_id)
            .await;
        let cleanup_access = self.refresh_spell_access(actor, game_session_id).await;
        let _ = self
            .drain_familiar_deaths(actor, game_session_id, &cleanup_access)
            .await;
        // #2199 Codex P2 4302041461: a familiar Login stored for lack of a free tile returns
        // on this cadence once a tile frees.
        let _ = self
            .retry_waiting_familiar_return(actor, game_session_id, &cleanup_access)
            .await;
        let _ = self.tick_familiar_defenses(actor, game_session_id).await;
        let _ = self.drain_native_ai_timers().await;
        // Periodic damage can register a new death after the settlement check above.
        // Leave that lethal revision for the next cadence to qualify.
        resting
            .or(fifth_taint)
            .or(result)
            .or(party_vitals)
            .filter(|(_, vitals)| {
                super::super::connection::vitals_delta_publishable(
                    vitals,
                    death_occurrence_selected,
                )
            })
    }
}
