//! Native monster profiles, synchronous summons and the existing physical melee owner.
//! Uses the actual positioned census, bound Creature policies and existing AI-4
//! owner. Ordinary creatures use their independent Movement-owner step deadlines.
#[cfg(test)]
use crate::movement::relocate::{accepted_entry_movement, cell_open, creature_cell_admissible};

use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use super::monster_profile_cycle::turn_catalogue::TurnCatalogue;
use super::node_metrics::{RuntimeUser, wait_runtime};
use super::{
    ComposedFreshAdmission,
    source_death::{KillDrainError, KillOutcome},
};
use crate::ability::creature_bite::ReentryProtection;
use crate::ai::{AiProvenance, AiProvenanceInput, ResourceLimit};
use crate::ai_monster_melee::{Dispatch, MeleeDefinition, think_target_only};
use crate::ai_think::targeting::TargetCandidate;
use crate::ai_think::{AttackReadiness, CreatureThinkInput, PerceivedPlayer, PerceivedPlayerId};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::{LogicalCell, ProjectV2AuthoringProfileData, ProjectV2BehaviorAuthoring};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::{Digest, Sha256};

pub(super) mod companion;
mod player_areas;
use player_areas::PlayerAreas;

/// How many slots a pass reads the placement identities of ahead of the questions for them.
const ACTOR_NAMES_PER_PASS: usize = 1_024;

#[cfg(test)]
struct NativeAiLastPhase<'a> {
    room: Option<&'a QualifiedNativeEntryRoom>,
    phase: std::cell::Cell<&'static str>,
}
#[cfg(test)]
impl NativeAiLastPhase<'_> {
    fn set(&self, phase: &'static str) {
        self.phase.set(phase);
    }
}
#[cfg(test)]
impl Drop for NativeAiLastPhase<'_> {
    fn drop(&mut self) {
        if let Some(room) = self.room {
            super::monster_profile_cycle::native_owner_turn(room, self.phase.get(), "return");
        }
    }
}

/// Whether a turn has work of its own, apart from the think interval and a due
/// source death.
fn native_work_due(runtime: &ChannelRuntimeV1, states: &ChannelSpellStates, now: u64) -> bool {
    states
        .monster_melee
        .creature_ai
        .has_movement_melee_retry(runtime)
        || states.primal_callbacks.has_native_due(now)
        || states.soul_war_callbacks.has_native_due(now)
        || states.native_callbacks.has_native_due(now)
        || states.rotten_blood_callbacks.has_native_due(now)
        || states.native_profile_pass.has_pending()
        || states.spite_steps.creatures.is_pending()
        || states.rotten_area.pending()
        || runtime.has_pending_source_creature_deaths()
}

fn spite_step_allows_cycle(result: Result<bool, KillDrainError>) -> bool {
    match result {
        Ok(drained) => drained,
        Err(error) => {
            let error = error.into_durability();
            // The driver already named the reason of an occurrence it ended.
            if !matches!(error, crate::durability::DurabilityError::CommitRejected) {
                super::report_source_callback_retained("spite_global", &error);
            }
            true
        }
    }
}

impl ChannelSpellStates {
    pub(super) fn next_monster_ai_due_us(&self, runtime: &ChannelRuntimeV1) -> u64 {
        self.encounter_phases
            .next_fire_due_us(runtime)
            .into_iter()
            .chain(runtime.activity_boss_form_due_us())
            .fold(self.next_monster_ai_pass_us, u64::min)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn monster_ai_room(&self) -> Option<&QualifiedNativeEntryRoom> {
        self.rooms().gate_monster_ai()
    }

    fn publish_melee_armor_block(
        &self,
        runtime: &mut ChannelRuntimeV1,
        attacker: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
    ) {
        if let Some(map) = self.bundle_map()
            && let Ok(at) = runtime.read_actor_position(target)
            && let Some(tile) = super::soul_war_scene::wire_position(at.position())
            && let Ok(stamp) = runtime.issue_owner_work()
            // Crystal game.cpp:128–132, 7283–7286: full armor absorption shows BLOCKHIT.
            && let Some(cue) = crate::map::facts::CreatureVisualCue::effect_from_registered_source(
                runtime, stamp, attacker, tile, 4,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
        // Qualification needs both exact actors; an ordinary visual only carries a tile.
        // The disposable node-boot harness explicitly enables this private evidence.
        if cfg!(test)
            || std::env::var_os("OTERYN_QUALIFICATION_ARMOR_BLOCKS").as_deref()
                == Some(std::ffi::OsStr::new("1"))
        {
            use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
            self.states.server_messages.send_current(
                session,
                ServerMessage::StatusText(format!(
                    "Armor block {:032x}/{} {:032x}/{}",
                    u128::from_be_bytes(attacker.placement_identity()),
                    attacker.actor_local_generation(),
                    u128::from_be_bytes(target.placement_identity()),
                    target.actor_local_generation(),
                )),
            );
        }
    }

    /// One coalesced creature think pass, driven by the shared source-owner cycle.
    /// Player count never multiplies monster attack frequency.
    pub(in crate::gameplay_transport) async fn drain_monster_melee(&self) {
        #[cfg(test)]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        if !self.drain_cloak_blood_events().await {
            return;
        }
        #[cfg(test)]
        trace.set("ai_arena");
        self.drain_arena_matches(self.owner_now().get()).await;
        #[cfg(test)]
        trace.set("ai_bak_claims");
        self.drain_bak_first_think_claims().await;
        #[cfg(test)]
        trace.set("ai_permit");
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        #[cfg(test)]
        trace.set("ai_inner");
        if let Err(error) = self
            .drain_monster_melee_with_permit(permit, self.owner_now())
            .await
        {
            error.report();
        }
        #[cfg(test)]
        trace.set("ai_complete");
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drain_monster_melee_at(
        &self,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) {
        #[cfg(test)]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        if !self.drain_cloak_blood_events().await {
            return;
        }
        #[cfg(test)]
        trace.set("ai_arena");
        self.drain_arena_matches(now.get()).await;
        #[cfg(test)]
        trace.set("ai_bak_claims");
        self.drain_bak_first_think_claims().await;
        #[cfg(test)]
        trace.set("ai_permit");
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        #[cfg(test)]
        trace.set("ai_inner");
        if let Err(error) = self.drain_monster_melee_with_permit(permit, now).await {
            error.report();
        }
        #[cfg(test)]
        trace.set("ai_complete");
    }

    /// Crystal runs a creature's onDeath and its rewards on the death itself.
    /// Drive the ordered source owner turns until the queued head death task
    /// completes; its retained predecessors run first, fresh thinks never run.
    /// Returns whether that head death left the queue.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn drive_head_source_death(&self) -> bool {
        matches!(
            self.drive_head_source_death_durable().await,
            Ok(KillOutcome::Worked)
        )
    }

    pub(in crate::gameplay_transport) async fn drive_head_source_death_durable(
        &self,
    ) -> Result<KillOutcome, KillDrainError> {
        const TURNS: usize = 8;
        let Some(head) = self
            .runtime
            .lock()
            .await
            .next_source_creature_death()
            .map_err(|_| ())?
        else {
            return Ok(KillOutcome::Idle);
        };
        for _ in 0..TURNS {
            let permit = self.spell_lane_permit().await?;
            Box::pin(self.drain_monster_melee_with_permit(permit, self.owner_now())).await?;
            match self.runtime.lock().await.next_source_creature_death() {
                Ok(Some(current)) if current == head => {}
                Ok(_) => return Ok(KillOutcome::Worked),
                Err(_) => return Err(KillDrainError::local(())),
            }
        }
        Ok(KillOutcome::Idle)
    }

    /// The fields that turns from memory left to write. Nothing queued: no pass.
    async fn write_source_casts(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) {
        let queued = self
            .states
            .spell_states
            .try_lock()
            .is_ok_and(|states| states.native_profile_pass.has_source_casts());
        if queued
            && let Some(room) = self.monster_ai_room()
            && let Some(content) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
        {
            self.flush_source_casts(permit, room, content).await;
        }
    }

    async fn drain_monster_melee_with_permit(
        &self,
        permit: crate::durability::spell_owner_commit::SpellLanePermit,
        now: oteryn_simulation_determinism::SemanticTimeMicros,
    ) -> Result<(), KillDrainError> {
        #[cfg(test)]
        let trace = NativeAiLastPhase {
            room: self.rooms().gate_monster_ai(),
            phase: std::cell::Cell::new("ai_cloak"),
        };
        #[cfg(test)]
        trace.set("ai_retained_uses");
        self.drain_retained_soul_war_uses(&permit).await?;
        // Another owner turn may have retained a health callback between the
        // map-bootstrap preflight and acquisition of this physical lane.
        #[cfg(test)]
        trace.set("ai_cloak_permit");
        if !self.drain_cloak_blood_with_permit(&permit).await? {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_uncredited");
        if self.drain_uncredited_herald_defeat().await
            || self.drain_uncredited_source_corpse(&permit).await? == KillOutcome::Worked
        {
            return Ok(());
        }
        if !Box::pin(self.drain_herald_floor_reset(&permit)).await {
            return Ok(());
        }
        let monster_room = self.monster_ai_room();
        if let Some(room) = monster_room
            && !Box::pin(self.drain_herald_fire_field_attack(&permit, room, now.get())).await
        {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_step_due");
        if self
            .drain_selected_creature_source_step(&permit, now.get())
            .await?
            == KillOutcome::Worked
        {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_spite_due");
        if !spite_step_allows_cycle(self.drive_spite_global_due(&permit, now.get()).await) {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_item_expiry");
        if !self.drain_w01_death_item_expiry(&permit, now.get()).await? {
            return Ok(());
        }
        self.activity_runtimes
            .gc_rotten_area_caches(*self.world_id.as_bytes(), now.get());
        #[cfg(test)]
        trace.set("ai_malice_due");
        if self
            .drain_detached_malice_before_source_death(&permit, now.get())
            .await?
        {
            return Ok(());
        }
        if self
            .drain_detached_rotten_before_source_death(&permit, now.get())
            .await?
        {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_primal_core");
        // Snapshot the real core prefix before native owners. While present,
        // only its detached retained Primal work runs; no fresh Think/expiry sweep.
        if self.rooms().gate_monster_ai().is_some_and(|room| {
            room.pinned_activity_source_room()
                == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        }) {
            let head = self.states.attack.lock().await.kills().core_head();
            match head {
                Ok(Some((target, _, Some(cutoff)))) => {
                    self.drain_primal_core_prefix_with_permit(&permit, target, cutoff.get())
                        .await?;
                    return Ok(());
                }
                Ok(None) => {}
                Ok(Some((_, _, None))) | Err(()) => return Err(KillDrainError::local(())),
            }
        }
        #[cfg(test)]
        trace.set("ai_primal_prefix");
        let primal_source_pending = self
            .states
            .spell_states
            .lock()
            .await
            .primal_callbacks
            .normal_pending()
            .is_some_and(|pending| !pending.source_ready());
        if primal_source_pending {
            self.finish_primal_normal_source(&permit).await?;
        }
        #[cfg(test)]
        trace.set("ai_primal_due");
        if self
            .drain_selected_primal_source_work(&permit, now.get())
            .await?
        {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_source_casts");
        self.write_source_casts(&permit).await;
        #[cfg(test)]
        trace.set("ai_health_names");
        let health_names = self.read_native_health_names(&permit).await?;
        #[cfg(test)]
        trace.set("ai_content");
        let Some(content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(());
        };
        // Qualification binds these immutable cells to the compiled artifact.
        // Compare that retained generation without bulk hashing under the runtime lock.
        #[cfg(test)]
        trace.set("ai_arbiter");
        let wait = wait_runtime(RuntimeUser::Monsters);
        let mut runtime = wait.held(self.runtime.lock().await);
        let (retained_work, source_due, facts_due) = {
            let Ok(mut states) = self.states.spell_states.try_lock() else {
                return Ok(());
            };
            let Ok(next) = super::source_death::next_source_work(&runtime, &states, content) else {
                return Ok(());
            };
            let source_due = next.is_some_and(|(_, due)| due <= now.get());
            let retained = source_due
                || runtime.has_pending_source_creature_deaths()
                || states.native_profile_pass.has_pending()
                || states.spite_steps.creatures.is_pending();
            // Nothing below has changed the runtime yet, so a stale copy is read
            // again here, before this turn, with no guard held.
            let turn_due = retained
                || native_work_due(&runtime, &states, now.get())
                || (now.get() >= states.next_monster_ai_pass_us
                    && !states.monster_melee.creature_ai.is_empty());
            let facts_due = self
                .monster_ai_room()
                .filter(|_| turn_due)
                .and_then(|room| self.monster_turn_facts_due(&runtime, &mut states, room, content));
            (retained, source_due, facts_due)
        };
        if let Some(request) = facts_due
            && let Some(room) = self.monster_ai_room()
        {
            drop(runtime);
            self.load_monster_turn_facts(room, content, request).await;
            return Box::pin(self.drain_monster_melee_with_permit(permit, now)).await;
        }
        // SPAWN-1a (CREATURE-AI-0 §6.3): the respawn occurrences due on this owner turn run
        // before the creature think pass, whether or not melee content is active.
        if !retained_work {
            let _ = crate::monster_owner_cycle::respawn_job::drive_owner_spawns(
                &mut runtime,
                now.get(),
                Some(self.movement_cells()),
            );
            super::arena_match::tick(self, &mut runtime);
            super::tibiadrome::tick(self, &mut runtime);
        }
        // BUNDLE-MONSTER-AI-1: the pass reads the combat room, the entry room on the fixture
        // World and its bundle view (bundle cells and map revision) on a bundle World.
        #[cfg(test)]
        trace.set("ai_room");
        let Some(room) = self.monster_ai_room() else {
            return Ok(());
        };
        // Qualification binds these immutable cells to the compiled artifact.
        // Compare that retained generation without bulk hashing under the runtime lock.
        #[cfg(test)]
        trace.set("ai_fences");
        if runtime.owner_fence().is_err()
            || content.source_digest() != runtime.content_pin().server_artifact_digest()
            || room.movement_cells().scope().generation_digest
                != runtime.content_pin().server_artifact_digest()
        {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_health_seal");
        let native_health_names = match self.seal_native_health_names(&runtime, health_names) {
            Ok(observations) => observations,
            Err(()) => return Err(KillDrainError::local(())),
        };
        #[cfg(test)]
        trace.set("ai_states");
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return Ok(());
        };
        // A lethal producer may have won the runtime lock after the detached
        // snapshot. Revalidate before any fresh native work; retry detached.
        if room.pinned_activity_source_room()
            == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        {
            let Ok(attack) = self.states.attack.try_lock() else {
                return Ok(());
            };
            if !matches!(attack.kills().core_head(), Ok(None)) {
                return Ok(());
            }
        }

        #[cfg(test)]
        trace.set("ai_prepared_death");
        if states.source_death_action_ready {
            drop(states);
            drop(runtime);
            self.finish_prepared_source_death_action(&permit).await?;
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_rotten");
        if states.rotten_area.pending()
            && (!retained_work
                || self
                    .source_profile_pass_can_resume(&runtime, &states, content, now.get())
                    .unwrap_or(false))
        {
            drop(states);
            drop(runtime);
            self.finish_rotten_area(&permit).await?;
            return Ok(());
        }
        // The source-qualified callback owner already owns this Primal room.
        // Retain the catalogue owner's route for other qualified main rooms.
        if !retained_work
            && room.pinned_activity_source_room()
                != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
        {
            super::primal_menace::tick(self, &mut runtime, room, content, now.get() / 1_000);
        } else if !retained_work {
            // Deaths in the Primal room itself draw the same Hazard drops.
            super::primal_menace::hazard_drops(self, &mut runtime, now.get() / 1_000);
            super::primal_pods::tick(self, &mut runtime, now.get() / 1_000);
        }
        if !retained_work && let Ok(Some(actor)) = runtime.tick_activity_boss_form(now.get()) {
            let ai = &mut states.monster_melee.creature_ai;
            if ai.state(actor).is_some() {
                let _ = ai.refresh_current_native_creature(&runtime, content, actor);
            }
        }
        #[cfg(test)]
        trace.set("ai_periodic_due");
        let periodic_pass = !retained_work && now.get() >= states.next_monster_ai_pass_us;
        if periodic_pass {
            runtime.learn_actor_names(ACTOR_NAMES_PER_PASS);
            self.wake_open_rooms(&mut runtime, &states, room.movement_cells(), now.get());
            for (session, message) in
                super::encounter_phases::tick(&mut runtime, &states, now.get())
            {
                self.states.chat.push_quest_feedback(session, message);
            }
            super::encounter_phases::dispatch_shard_explosions(
                &runtime,
                &mut states,
                SemanticTimeMicros::from_micros(now.get()),
            );
            super::encounter_phases::tick_linked_waves(&mut runtime, room.movement_cells());
            super::encounter_phases::apply_wave_curses(&runtime, &mut states, now.get());
        } else if !retained_work {
            super::encounter_phases::tick_due_fire(&mut runtime, &states, now.get());
        }
        if !periodic_pass && !source_due && !native_work_due(&runtime, &states, now.get()) {
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_clock_sequence");
        let (due, sequence) = if periodic_pass {
            let Some(due) = now
                .get()
                .checked_add(crate::ai_think::CREATURE_THINK_INTERVAL_MILLIS * 1_000)
            else {
                return Ok(());
            };
            let Some(sequence) = states.monster_ai_sequence.checked_add(1) else {
                return Ok(());
            };
            (due, sequence)
        } else {
            (states.next_monster_ai_pass_us, states.monster_ai_sequence)
        };
        // SPAWN-CEILINGS-1 (Codex 4242381774): no Channel-wide actor gate. The census holds at
        // most the carrier's slots, and the work below is budgeted per pass instead, so a Channel
        // past the old `AI01-ACTIVE-ACTORS` 256 keeps thinking and swinging.
        // Codex 4243397472: only a swing pass (one per think interval) takes the census and
        // admits, forgets and wakes creatures. Between those passes, the carried movement
        // and bounded thinks need only the current player actors, including new arrivals.
        #[cfg(test)]
        trace.set("ai_census");
        let swing_due = periodic_pass && now.get() >= states.monster_melee.next_swing_pass_us;
        // While the holder serves a foreground owner (a join, a logout) the profile checkout
        // below is refused, so the swing cannot finish and stays due. Take its census once per
        // think interval then, for admission and wake-up, not on every retry: the retries share
        // the serving task with the very join they wait for and used up its admission window.
        let swing_pass = swing_due
            && ((super::monster_profile_cycle::memory_turn::reads_memory(&states, room)
                && !runtime.activity_herald_is_alive())
                || self.root.background_holder_ready()
                || now.get() >= states.monster_melee.next_refused_census_us);
        if swing_pass {
            states.monster_melee.next_refused_census_us = due;
        }
        let mut census = if swing_pass {
            // Only the played areas and the creatures already thinking: a World of creatures
            // nobody sees costs this pass nothing.
            let Ok(players) = runtime.positioned_melee_player_census() else {
                return Ok(());
            };
            let areas =
                PlayerAreas::new(players.iter().map(|(_, position, _)| position.position()));
            let Ok(census) = runtime.positioned_melee_census_near(
                areas.centres(),
                PlayerAreas::CENTRE_REACH,
                states.monster_melee.creature_ai.thinking_actors(),
            ) else {
                return Ok(());
            };
            census
        } else {
            think_player_census(
                &runtime,
                states
                    .actors
                    .iter()
                    .map(|(actor, session, _)| (*actor, *session)),
            )
        };
        if swing_pass {
            // Dormant distant creatures need no executable profile. In particular,
            // native admission resolves a spawn origin by searching the spawn sources:
            // doing that for every World creature makes the first pass quadratic.
            let players = PlayerAreas::new(
                census
                    .iter()
                    .filter(|(_, _, session)| session.is_some())
                    .map(|(_, position, _)| position.position()),
            );
            let pending = census
                .iter()
                .filter(|(actor, position, session)| {
                    // Sight first: it rules out almost every creature of the World, and each
                    // table lookup computes the actor's digest.
                    session.is_none()
                        && players.any_seen_native(position.position())
                        && !states.encounter_phases.has_passive_actor(*actor)
                        && states.monster_melee.creature_ai.state(*actor).is_none()
                })
                .map(|(actor, ..)| *actor)
                .collect::<Vec<_>>();
            if !pending.is_empty() {
                let previous_pass = states.next_monster_ai_pass_us;
                let previous_sequence = states.monster_ai_sequence;
                drop(states);
                drop(runtime);
                // A crowded visible area must also return Pending. Release the
                // owner locks before yielding; revalidate each exact actor afterwards.
                for chunk in pending.chunks(32) {
                    tokio::task::yield_now().await;
                    let wait = wait_runtime(RuntimeUser::Monsters);
                    let runtime = wait.held(self.runtime.lock().await);
                    if runtime.owner_fence().is_err() {
                        return Ok(());
                    }
                    let mut states = self.states.spell_states.lock().await;
                    for &actor in chunk {
                        if states.monster_melee.creature_ai.state(actor).is_some() {
                            continue;
                        }
                        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
                            continue;
                        };
                        let creature = crate::content::ProjectV2DefinitionRef {
                            family: crate::content::ProjectV2Family::Creature,
                            key: snapshot.state.policy.definition_key.clone(),
                            revision: snapshot.state.policy.definition_revision.clone(),
                        };
                        let _ = states.monster_melee.creature_ai.admit_native_creature(
                            &runtime,
                            content,
                            actor,
                            &creature,
                            now.get(),
                        );
                    }
                }
                let wait = wait_runtime(RuntimeUser::Monsters);
                runtime = wait.held(self.runtime.lock().await);
                states = self.states.spell_states.lock().await;
                // Another caller may have completed the coalesced pass while this
                // one yielded. Never repeat its sequence or use a retired owner.
                if runtime.owner_fence().is_err()
                    || states.next_monster_ai_pass_us != previous_pass
                    || states.monster_ai_sequence != previous_sequence
                {
                    return Ok(());
                }
                census.retain_mut(|(actor, position, _)| {
                    let Ok(current) = runtime.read_actor_position(*actor) else {
                        return false;
                    };
                    *position = current;
                    true
                });
            }
        }
        // ATTACK-1b: lock order runtime, spell states, attack.
        #[cfg(test)]
        trace.set("ai_attack");
        let Ok(mut attack) = self.states.attack.try_lock() else {
            return Ok(());
        };
        let semantic_now =
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get());
        let targets = melee_targets(room, &runtime, &states, &attack, &census, now.get());
        #[cfg(test)]
        trace.set("ai_monsters");
        let monsters = census
            .iter()
            .filter(|(_, _, session)| session.is_none())
            .collect::<Vec<_>>();
        if swing_pass
            && monsters.is_empty()
            && !runtime.any_positioned_live_creature()
            && !states.primal_callbacks.has_native_work()
            && !states.soul_war_callbacks.has_native_work()
            && !states.native_callbacks.has_native_work()
            && !states.rotten_blood_callbacks.has_native_work()
            && !states.native_profile_pass.has_pending()
            && !states.spite_steps.creatures.is_pending()
            && !states.rotten_area.pending()
            && !runtime.has_pending_source_creature_deaths()
        {
            states.next_monster_ai_pass_us = due;
            states.monster_melee.next_swing_pass_us = due;
            return Ok(());
        }
        let digest = content
            .source_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let Ok(revisions) = crate::ability::RevisionSet::new(
            "ruleset:ai-v1",
            &format!("content:{digest}"),
            "world:ai-v1",
            "formula:source-melee-baseline",
            "simulation:v1",
        ) else {
            return Ok(());
        };
        // Use the same actor/session roster for the think and for both melee batches,
        // including players published since the previous swing.
        let player_roster = census
            .iter()
            .filter_map(|(actor, _, session)| session.map(|session| (*actor, session)))
            .collect::<Vec<_>>();
        if swing_pass {
            let ai = &mut states.monster_melee.creature_ai;
            // An idle creature that died or despawned has no due think to remove it.
            ai.sweep_dead(&runtime);
            // A monster already admitted keeps its clocks; a source setType rebinds only its
            // qualified profile. Admission of new visible monsters happens above.
            for actor in ai.thinking_actors() {
                let _ = ai.refresh_current_native_creature(&runtime, content, actor);
            }
        }
        let companion_turn = companion::CompanionTurn {
            map: self.bundle_map(),
            room,
            content,
            chat: &self.states.chat,
            now: semantic_now,
        };
        companion_turn.death_followups(&mut runtime, attack.kills().take_death_followups());
        companion_turn.orders(&mut runtime, &mut states, &mut attack, &revisions);
        if states.monster_melee.creature_ai.is_empty()
            && !source_due
            && !states.primal_callbacks.has_native_work()
            && !states.soul_war_callbacks.has_native_work()
            && !states.native_callbacks.has_native_work()
            && !states.rotten_blood_callbacks.has_native_work()
            && !states.native_profile_pass.has_pending()
            && !states.spite_steps.creatures.is_pending()
            && !runtime.has_pending_source_creature_deaths()
        {
            // An empty or entirely passive area still parks until the next cadence. A swing that
            // is still due has not read this area yet, so it returns at its next refused census;
            // with no creature to think or swing, an earlier free holder wakes nothing here.
            states.next_monster_ai_pass_us = if swing_due && !swing_pass {
                due.min(states.monster_melee.next_refused_census_us)
            } else {
                due
            };
            if swing_pass {
                states.monster_melee.next_swing_pass_us = due;
            }
            return Ok(());
        }
        if swing_pass {
            // §2.1 item 1: players wake the idle creatures they see; a creature already thinking
            // is unaffected. One indexed pass for all players (Codex 4242808144): its work does
            // not grow with players times creatures.
            let players = targets
                .iter()
                .map(|(player, ..)| *player)
                .collect::<Vec<_>>();
            let _ = states.monster_melee.creature_ai.wake_standing(
                &runtime,
                &players,
                monsters
                    .iter()
                    .map(|(actor, position, _)| (*actor, position.position())),
                now.get(),
            );
        }
        // Crystal monster.cpp searchTarget reads current player health. The admitted content
        // describes the strategy; the held player-state owner supplies its live input.
        let candidates = think_candidates(&runtime, &states, now.get(), &targets);
        #[cfg(test)]
        trace.set("ai_profile_gate");
        let mut profile_busy = None;
        let (next_think, thought_actors, ran_profile) = if periodic_pass
            || source_due
            || states.primal_callbacks.has_native_due(now.get())
            || states.soul_war_callbacks.has_native_due(now.get())
            || states.native_callbacks.has_native_due(now.get())
            || states.rotten_blood_callbacks.has_native_due(now.get())
            || states.native_profile_pass.has_pending()
            || states.spite_steps.creatures.is_pending()
            || states.rotten_area.pending()
            || runtime.has_pending_source_creature_deaths()
        {
            // The first turn of this Channel, or one after creatures were just
            // admitted: read its facts first, then run this turn.
            if states.native_profile_pass.turn_facts().is_none()
                && let Some(request) =
                    self.monster_turn_facts_due(&runtime, &mut states, room, content)
            {
                drop((attack, states, runtime));
                self.load_monster_turn_facts(room, content, request).await;
                return Box::pin(self.drain_monster_melee_with_permit(permit, now)).await;
            }
            #[cfg(test)]
            trace.set("ai_profile_call");
            match self
                .drive_monster_profiles(
                    &mut runtime,
                    &mut states,
                    &mut attack,
                    room,
                    content,
                    &permit,
                    &revisions,
                    &candidates,
                    now.get(),
                    &native_health_names,
                )
                .await
            {
                Ok(next) => next,
                Err(super::monster_profile_cycle::ProfileTurnStop::MonsterPushCommitted) => {
                    // The same due movement can now read committed Ground.
                    states.next_monster_ai_pass_us = now.get();
                    return Ok(());
                }
                Err(super::monster_profile_cycle::ProfileTurnStop::MonsterPushPlanned(plan)) => {
                    // The retained step runs again over the Ground this write leaves.
                    let facts = states.native_profile_pass.turn_facts();
                    let binding = runtime.binding();
                    drop((attack, states, runtime));
                    let settled = match facts {
                        Some(facts) => {
                            self.write_planned_monster_push(
                                &permit,
                                room,
                                content,
                                (binding.runtime_scope(), binding.scope_generation().get()),
                                &plan,
                                &facts,
                            )
                            .await
                        }
                        None => false,
                    };
                    self.states
                        .spell_states
                        .lock()
                        .await
                        .next_monster_ai_pass_us = if settled {
                        now.get()
                    } else {
                        // The holder serves another owner: ask again next window.
                        now.get()
                            .saturating_add(crate::ai_think::CREATUREAI0_THINK_WINDOW_MICROS)
                    };
                    return Ok(());
                }
                Err(super::monster_profile_cycle::ProfileTurnStop::GhuloshBeam(returning)) => {
                    let lane_fence = permit.read_fence();
                    #[cfg(test)]
                    let pause = states
                        .native_profile_pass
                        .ghulosh_profile_return_pause
                        .take();
                    drop((attack, states, runtime, permit));
                    // A turn from memory has no pass to return; the owners are free here all the same.
                    #[cfg(test)]
                    if let Some((entered, resume)) = pause {
                        entered.notify_one();
                        resume.notified().await;
                    }
                    if let Some(returning) = returning
                        && returning.finish().await.is_err()
                    {
                        return Ok(());
                    }
                    let _ = self
                        .drain_detached_ghulosh_beam(&lane_fence, room, content, now.get())
                        .await;
                    return Ok(());
                }
                Err(super::monster_profile_cycle::ProfileTurnStop::Unavailable) => {
                    let source_action = states.source_death_action.is_some();
                    drop((attack, states, runtime));
                    if source_action {
                        self.finish_prepared_source_death_action(&permit).await?;
                    }
                    return Ok(());
                }
                Err(super::monster_profile_cycle::ProfileTurnStop::FreshCheckoutBusy(busy))
                    if periodic_pass
                        && !source_due
                        && room.pinned_activity_source_room().is_none()
                        && matches!(
                            runtime.binding().runtime_scope(),
                            crate::foundation::RuntimeScopeRefV1::Channel { .. }
                        ) =>
                {
                    profile_busy = Some(busy);
                    let actors =
                        Box::pin(states.monster_melee.creature_ai.run_due_melee_only_thinks(
                            &mut runtime,
                            now.get(),
                            &super::monster_profile_cycle::native_think_root(content),
                            &revisions,
                            &candidates,
                            |key| !AI.callbacks.contains(&key),
                        ))
                        .await;
                    (
                        None,
                        actors.into_iter().map(|(actor, _)| actor).collect(),
                        false,
                    )
                }
                Err(
                    super::monster_profile_cycle::ProfileTurnStop::Retry(busy)
                    | super::monster_profile_cycle::ProfileTurnStop::FreshCheckoutBusy(busy),
                ) => {
                    return Err(KillDrainError::Busy(busy));
                }
            }
        } else {
            (None, Vec::new(), true)
        };
        // A split source callback retains this pass's reservation, but its
        // periodic admission is already consumed. Advance the cadence before
        // continuing it so completion cannot start endless empty fresh passes.
        if periodic_pass && !ran_profile && profile_busy.is_none() {
            states.next_monster_ai_pass_us = due;
            states.monster_ai_sequence = sequence;
            if swing_pass {
                states.monster_melee.next_swing_pass_us = due;
            }
        }
        if !ran_profile && states.soul_war_callbacks.take_megalomania_flood_wake() {
            drop((attack, states, runtime));
            Box::pin(self.drain_monster_melee_with_permit(permit, now)).await?;
            return Ok(());
        }
        if states
            .primal_callbacks
            .normal_pending()
            .is_some_and(|pending| !pending.source_ready())
        {
            drop(attack);
            drop(states);
            drop(runtime);
            self.finish_primal_normal_source(&permit).await?;
            {
                // A Primal-only continuation transitions once from source-pending
                // to known source. Resume the SAME reservation/time under SAME lane.
                Box::pin(self.drain_monster_melee_with_permit(permit, now)).await?;
            }
            return Ok(());
        }
        #[cfg(test)]
        trace.set("ai_rotten");
        if states.rotten_area.pending()
            && self
                .source_profile_pass_can_resume(&runtime, &states, content, now.get())
                .unwrap_or(false)
        {
            drop(attack);
            drop(states);
            drop(runtime);
            self.finish_rotten_area(&permit).await?;
            return Ok(());
        }
        if profile_busy.is_none() && (!ran_profile || (retained_work && thought_actors.is_empty()))
        {
            if ran_profile {
                states.next_monster_ai_pass_us = next_monster_ai_pass_us(
                    now.get(),
                    states.monster_melee.next_swing_pass_us,
                    next_think
                        .into_iter()
                        .chain(states.monster_melee.creature_ai.earliest_due())
                        .min(),
                );
            }
            let source_action = states.source_death_action_ready;
            drop(attack);
            drop(states);
            drop(runtime);
            if source_action {
                self.finish_prepared_source_death_action(&permit).await?;
            }
            return Ok(());
        }
        if profile_busy.is_none()
            && let Some(map) = self.bundle_map()
        {
            super::paced_movement::monster_trap::apply_monster_trap_steps(
                &mut runtime,
                &mut states,
                &mut attack,
                map,
                now.get(),
            );
        }
        let swing_pass = swing_pass && profile_busy.is_none();
        if periodic_pass && profile_busy.is_none() {
            states.next_monster_ai_pass_us = due;
            states.monster_ai_sequence = sequence;
        }
        // CREATUREAI0-RL-05 (Codex 4243189401): thinks left due past this window's budget, or
        // due before the next interval pass, run in a pass of their own as soon as the budget
        // allows, not one think interval later. Native selected melee follows those actual
        // thinks; the compatibility swing pass keeps its original interval deadline.
        if swing_pass {
            states.monster_melee.next_swing_pass_us = due;
        }
        let next_pass =
            if profile_busy.is_none() && (periodic_pass || (retained_work && ran_profile)) {
                next_monster_ai_pass_us(
                    now.get(),
                    states.monster_melee.next_swing_pass_us,
                    next_think,
                )
            } else {
                states.next_monster_ai_pass_us
            };
        // One pass takes a bounded set of thinks. While it made progress from memory and the
        // window still has room, the rest follows at once and does not wait for a window each.
        let backlog = profile_busy.is_none()
            && !thought_actors.is_empty()
            && states.native_profile_pass.plans.is_live()
            && super::monster_profile_cycle::memory_turn::reads_memory(&states, room)
            && backlog_runs_on(
                now.get(),
                states.monster_melee.creature_ai.earliest_due(),
                states.monster_melee.creature_ai.window_has_room(now.get()),
            );
        let next_pass = if backlog { now.get() } else { next_pass };
        // A master that walks off or picks a target is noticed between two swing passes.
        let next_pass = if states.monster_melee.creature_ai.has_companions() {
            next_pass.min(now.get().saturating_add(companion::ORDER_PERIOD_US))
        } else {
            next_pass
        };
        let mut melee_owner = std::mem::take(&mut states.monster_melee);
        let mut trained = super::attack::skill_training::TrainingDue::new();
        // The accepted Drome role clock is independent of melee chance/cooldown.
        // Reuse this admitted native think's exact current target; no second AI selects one.
        for actor in &thought_actors {
            let Some(target) = melee_owner
                .creature_ai
                .state(*actor)
                .and_then(|state| state.target())
            else {
                continue;
            };
            let Some((_, _, session, _, _)) = targets.iter().find(|(player, ..)| *player == target)
            else {
                continue;
            };
            let _ = states.apply_drome_murmillion_paralyze(
                &mut runtime,
                target,
                *session,
                *actor,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
            );
        }
        // §2.1: only a monster whose think holds a target swings, in census order from the
        // cursor and at most `CREATUREAI0-RL-05` per pass. A creature that stepped swings from,
        // and is perceived at, its new cell.
        let targeting = if swing_pass {
            melee_owner
                .creature_ai
                .thinking_actors()
                .into_iter()
                .filter(|actor| {
                    melee_owner
                        .creature_ai
                        .state(*actor)
                        .and_then(|state| state.target())
                        .is_some()
                })
                .map(slot_key)
                .collect::<std::collections::HashSet<_>>()
        } else {
            Default::default()
        };
        let swinging = monsters
            .iter()
            .filter(|(actor, ..)| targeting.contains(&slot_key(*actor)))
            .map(|(actor, position, _)| {
                (
                    *actor,
                    runtime.read_actor_position(*actor).unwrap_or(*position),
                )
            })
            .collect::<Vec<_>>();
        // Native selections belong to the actual full thinks, including a budget-draining
        // pass between legacy swing deadlines. Consume N before preparing movement N+1:
        // an earlier selected source entry must not disappear when another grants extra.
        let mut ordinary = thought_actors
            .iter()
            .copied()
            .filter_map(|actor| {
                let state = melee_owner.creature_ai.state(actor)?;
                let selected = (0..state.profile().behavior().attacks.len()).any(|index| {
                    melee_owner
                        .creature_ai
                        .native_melee_selection(actor, index)
                        .is_some_and(|selection| selection.target.is_some())
                });
                if !selected {
                    return None;
                }
                runtime
                    .read_actor_position(actor)
                    .ok()
                    .map(|position| (actor, position))
            })
            .collect::<Vec<_>>();
        let mut ordinary_ids = ordinary
            .iter()
            .map(|(actor, _)| slot_key(*actor))
            .collect::<std::collections::HashSet<_>>();
        let (cursor, count) = swing_window(swinging.len(), states.monster_ai_cursor);
        let count = count
            .min(crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW.saturating_sub(ordinary.len()));
        for offset in 0..count {
            let pair = swinging[(cursor + offset) % swinging.len()];
            if ordinary_ids.insert(slot_key(pair.0)) {
                ordinary.push(pair);
            }
        }
        let catalogue = states.native_profile_pass.catalogue(content);
        for movement_retry in [false, true] {
            if movement_retry && runtime.has_pending_source_creature_deaths() {
                continue;
            }
            // Re-read current player positions and vitals after profile movement and after
            // the first melee batch. No all-actor census is needed for a movement-only pass.
            let player_census = think_player_census(&runtime, player_roster.iter().copied());
            let targets =
                melee_targets(room, &runtime, &states, &attack, &player_census, now.get());
            let batch = if movement_retry {
                let candidates = think_candidates(&runtime, &states, now.get(), &targets);
                melee_owner
                    .creature_ai
                    .prepare_movement_melee_retries(&runtime, &candidates, now.get())
                    .into_iter()
                    .filter_map(|actor| {
                        runtime
                            .read_actor_position(actor)
                            .ok()
                            .map(|position| (actor, position))
                    })
                    .collect::<Vec<_>>()
            } else {
                std::mem::take(&mut ordinary)
            };
            // A pass without a swing asks for no area.
            let areas = PlayerAreas::new(
                targets
                    .iter()
                    .filter(|_| !batch.is_empty())
                    .map(|(_, position, ..)| *position),
            );
            for (actor, position) in &batch {
                super::monster_profile_cycle::publish_native_facing(
                    &mut runtime,
                    &melee_owner.creature_ai,
                    *actor,
                );
                let Some(entries) = qualified_melee(&runtime, content, &catalogue, *actor) else {
                    continue;
                };
                for monster in entries {
                    if monster.source.is_none() && (movement_retry || !swing_pass) {
                        continue;
                    }
                    let native_selection = if monster.source.is_some() {
                        let Some(selected) = melee_owner.creature_ai.native_melee_selection(
                            *actor,
                            usize::from(monster.definition.entry_index),
                        ) else {
                            continue;
                        };
                        if selected.target.is_none() {
                            continue;
                        }
                        Some(selected)
                    } else {
                        None
                    };
                    let sequence =
                        native_selection.map_or(sequence, |selected| selected.occurrence.sequence);
                    let p = position.position();
                    let Ok(tile) = room.movement_cells().spell_tiles().lookup(
                        room.movement_cells().scope(),
                        LogicalCell {
                            x: p.x,
                            y: p.y,
                            z: i32::from(p.floor),
                        },
                    ) else {
                        continue;
                    };
                    if tile.flags().protection_zone {
                        continue;
                    }
                    // Perception's limit applies to this monster's eligible local
                    // candidates, not every player elsewhere in the Channel. Protected
                    // players cannot occupy the nearest-candidate slot. The areas leave out
                    // only players whose view cannot reach this monster.
                    let indices = local_target_indices(
                        p,
                        monster.behavior.targeting.sense_invisible,
                        areas.near(p).iter().filter_map(|index| {
                            let (target, p, session, invisible, protected) = targets.get(*index)?;
                            let neutral =
                                crate::ai_think::targeting::recifar_cult_member(&monster.race_key)
                                    && states.get(&runtime, *target, *session).is_some_and(
                                        |state| recifar_disguise(state, *p, now.get()),
                                    );
                            Some((
                                *index,
                                (
                                    *p,
                                    *invisible,
                                    *protected
                                        || neutral
                                        || !runtime.tibiadrome_combat_compatible(*actor, *target),
                                ),
                            ))
                        }),
                    );
                    attack.kills().boss_targets(
                        &runtime,
                        *actor,
                        indices
                            .iter()
                            .map(|index| (targets[*index].0, targets[*index].2)),
                    );
                    // CREATURE-AI-1 §2.1: the swing goes only at the target the think decided.
                    let perceived = think_target_only(
                        melee_owner
                            .creature_ai
                            .state(*actor)
                            .and_then(|state| state.target()),
                        indices.iter().map(|index| {
                            (
                                targets[*index].0,
                                PerceivedPlayer {
                                    id: PerceivedPlayerId::new(*index as u64 + 1),
                                    position: targets[*index].1,
                                    legal_attack_target: true,
                                },
                            )
                        }),
                    );
                    let mut root = content.source_digest();
                    let placement = actor.placement_identity();
                    for (byte, actor_byte) in root.iter_mut().zip(placement) {
                        *byte ^= actor_byte;
                    }
                    let mut occurrence = placement;
                    for (byte, seq_byte) in occurrence.iter_mut().zip(sequence.to_be_bytes()) {
                        *byte ^= seq_byte;
                    }
                    if native_selection.is_some() {
                        let digest = Sha256::new()
                            .chain_update(b"oteryn:native-melee-entry:v1")
                            .chain_update(placement)
                            .chain_update(sequence.to_be_bytes())
                            .chain_update(monster.definition.entry_index.to_be_bytes())
                            .finalize();
                        occurrence.copy_from_slice(&digest[..16]);
                    }
                    // Numeric provenance markers hash actual opaque identities/revisions;
                    // they are local deterministic snapshot keys, never canonical IDs or grants.
                    let marker = |bytes: &[u8]| {
                        let mut value = [0; 8];
                        value.copy_from_slice(&bytes[..8]);
                        u64::from_be_bytes(value)
                    };
                    let input = CreatureThinkInput {
                        provenance: AiProvenance::new(AiProvenanceInput {
                            scope_id: match runtime.binding().runtime_scope() {
                                crate::foundation::RuntimeScopeRefV1::Channel {
                                    channel_id,
                                    ..
                                } => marker(channel_id.as_bytes()),
                                crate::foundation::RuntimeScopeRefV1::Instance {
                                    instance_id,
                                    ..
                                } => marker(&instance_id),
                            },
                            scope_generation: runtime.binding().scope_generation().get(),
                            actor_generation: marker(&placement),
                            behavior_revision: marker(&content.source_digest()),
                            content_revision: marker(&content.source_digest()),
                            navigation_revision: marker(&room.map_revision_digest()),
                            ruleset_revision: 1,
                            determinism_profile_revision: 1,
                        }),
                        decision_root: GameplayDecisionRoot::from_bytes(root),
                        occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                        path_work_id: sequence,
                        position: p,
                        home: p,
                        attack: AttackReadiness {
                            off_cooldown: false,
                            chance_percent: 0,
                        },
                    };
                    let decision_root = GameplayDecisionRoot::from_bytes(root);
                    let decision_occurrence = DecisionOccurrenceId::from_bytes(occurrence);
                    let conditions = if monster.conditions.is_empty() {
                        None
                    } else {
                        let Ok(stamp) = runtime.issue_owner_work() else {
                            continue;
                        };
                        Some(super::attack::player_block::IncomingMeleeConditions {
                            source: *actor,
                            definitions: monster.conditions,
                            root: decision_root.clone(),
                            occurrence: decision_occurrence,
                            occurrence_text: {
                                let mut text = format!(
                                    "ai-bite:{}:{}",
                                    placement
                                        .iter()
                                        .map(|byte| format!("{byte:02x}"))
                                        .collect::<String>(),
                                    sequence
                                );
                                if native_selection.is_some() {
                                    text.push_str(&format!(":{}", monster.definition.entry_index));
                                }
                                text
                            },
                            stamp,
                        })
                    };
                    let race_key = &monster.race_key;
                    // ATTACK-1b: the player this think resolved, for the incoming hooks below.
                    let attacked = std::cell::Cell::new(None);
                    let dispatch = melee_owner.think_with_native_source(
                        &mut runtime,
                        &mut super::attack::player_block::PlayerBiteVitals {
                            quest_sessions: Some(&self.states.quest_sessions),
                            charm: Some(super::attack::player_block::IncomingCharm {
                                source: *actor,
                                catalogue: self.imported_charms,
                                root: decision_root,
                                occurrence: decision_occurrence,
                                sequence,
                                race: race_key,
                                base_damage: 0,
                            }),
                            conditions,
                            states: &mut states,
                            attack: &mut attack,
                            formula: content.training_formula(),
                            trained: &mut trained,
                        },
                        *actor,
                        sequence,
                        monster.definition,
                        input,
                        &perceived,
                        |id| {
                            let index = usize::try_from(id.get().checked_sub(1)?).ok()?;
                            let (actor, _, session, _, protected) = *targets.get(index)?;
                            if protected {
                                return None;
                            }
                            attacked.set(Some((actor, session)));
                            // The held runtime owner and exact current protection
                            // read above remain live through the synchronous bite commit.
                            Some((
                                actor,
                                session,
                                ReentryProtection {
                                    protected_until: None,
                                },
                            ))
                        },
                        revisions.clone(),
                        SemanticTimeMicros::from_micros(now.get()),
                        monster.source.as_ref(),
                    );
                    // ATTACK-0 §4: a creature attack on a player runs the incoming Charm hooks, and a
                    // landed attack starts the player's in-fight deadline. A replayed think returns its
                    // recorded dispatch without resolving a target again, so nothing runs twice.
                    // A prior bite may have killed the target in this batch. Refusals
                    // finish without writing to stderr while the owner locks are held.
                    let (Some((player, session)), Ok(dispatch)) = (attacked.get(), dispatch) else {
                        continue;
                    };
                    let received_damage = match dispatch {
                        Dispatch::Bite(Ok(applied)) => {
                            if applied.armor_blocked {
                                self.publish_melee_armor_block(
                                    &mut runtime,
                                    *actor,
                                    player,
                                    session,
                                );
                            }
                            if let Some(map) = self.bundle_map()
                                && let Ok(stamp) = runtime.issue_owner_work()
                                && let Some(cue) =
                                    crate::map::facts::CreatureVisualCue::melee_damage(
                                        &runtime,
                                        stamp,
                                        *actor,
                                        player,
                                        crate::map::facts::CreatureMeleeDamage {
                                            requested: applied.requested,
                                            block_reduction: applied.block_reduction,
                                            armor_reduction: applied.armor_reduction,
                                            applied: applied.damage.applied,
                                            vitals_revision: applied.vitals_revision,
                                        },
                                    )
                            {
                                map.facts.emit_creature_visual(&runtime, cue);
                            }
                            if applied.damage.applied > 0 {
                                attack.kills().boss_damage_received(
                                    &runtime,
                                    *actor,
                                    player,
                                    session,
                                    u64::from(applied.damage.applied),
                                    applied.vitals_revision,
                                );
                            }
                            applied.damage.applied > 0
                        }
                        Dispatch::ZeroDamage => false,
                        Dispatch::Bite(Err(_)) | Dispatch::Decision(_) => continue,
                    };
                    super::tibiadrome::modifiers::melee(self, &mut runtime, *actor);
                    states.prey_activity(&runtime, player, session, super::prey::PreyActivity {
                        creature: race_key,
                        kind: if received_damage {
                            oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage
                        } else {
                            oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::Attacked
                        },
                        now: now.get(),
                    });
                    attack.record_player_hit_taken(
                        &runtime,
                        &mut states,
                        player,
                        session,
                        semantic_now,
                    );
                }
            }
        }
        // Start Scissorion's concealment after this turn's attacks. A melee
        // selected on the same turn must leave time for the next attack to reveal it.
        for actor in &thought_actors {
            if let Some(target) = melee_owner
                .creature_ai
                .state(*actor)
                .and_then(|state| state.target())
            {
                let _ = runtime.begin_due_drome_invisibility(*actor, target, now.get());
            }
        }
        states.monster_melee = melee_owner;
        companion_turn.wild_attacks(&mut runtime, &mut states, &mut attack, &thought_actors);
        companion_turn.welter_brood(&mut runtime, &mut states.welter_brood, &thought_actors);
        // Source executeConditions follows this actor's complete onAttacking phase,
        // including the native melee selection committed above. Timer-only owner
        // turns cannot expire a marker belonging to an actor that did not think.
        let callbacks = states.native_callbacks.clone();
        if profile_busy.is_none()
            && callbacks
                .expire_native_conditions(&mut runtime, room, content, &thought_actors, now.get())
                .await
                .is_err()
        {
            return Ok(());
        }
        states.next_monster_ai_pass_us = next_pass;
        if backlog {
            states.owner_wake.notify_one();
        }
        if !swinging.is_empty() {
            states.monster_ai_cursor = (cursor + count) % swinging.len();
        }
        let activity = attack.shared_experience_cells();
        attack
            .kills()
            .bind_kill_notices(&self.states.server_messages);
        for (target, lethal, at) in std::mem::take(&mut states.equipment_reflection_kills) {
            super::kill_reward::record_creature_kill(
                &mut runtime,
                super::kill_reward::KillSink {
                    prey: Some(&states),
                    queue: attack.kills(),
                    rewards: self.reward_table(),
                    activity: &activity,
                    charms: Some(self.imported_charms),
                },
                target,
                lethal,
                at / 1_000,
                Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(at)),
            );
        }
        drop(attack);
        drop(states);
        drop(runtime);
        self.write_source_casts(&permit).await;
        drop(permit);
        #[cfg(test)]
        trace.set("ai_save");
        self.save_trained_levels(trained).await;
        #[cfg(test)]
        trace.set("ai_complete");
        profile_busy.map_or(Ok(()), |busy| Err(KillDrainError::Busy(busy)))
    }
}

/// Names an actor inside one runtime scope and generation, for a set over the World census. The
/// think table's own key is a digest, too dear to compute for every creature of the World.
const fn slot_key(actor: ExactActorRef) -> (u32, u64) {
    (actor.actor_local_id(), actor.actor_local_generation())
}

/// SPAWN-CEILINGS-1 (Codex 4243397472): read one position per supplied player.
/// `melee_targets` verifies each player's current session, vitals, invisibility and protection.
fn think_player_census(
    runtime: &ChannelRuntimeV1,
    players: impl IntoIterator<Item = (ExactActorRef, GameSessionId)>,
) -> Vec<(
    ExactActorRef,
    MovementPositionSnapshot,
    Option<GameSessionId>,
)> {
    players
        .into_iter()
        .filter_map(|(actor, session)| {
            let position = runtime.read_actor_position(actor).ok()?;
            Some((actor, position, Some(session)))
        })
        .collect()
}

/// SPAWN-CEILINGS-1 (Codex 4243189401): when the coalesced pass after one at `now_us` runs. A
/// pass runs at the next swing pass (`swing_due_us`, one `CREATURE_THINK_INTERVAL_MILLIS` after
/// the last). When a think falls due sooner (`earliest_think_us`), the next pass runs at that
/// time, and a think still due now, left over by the window's `CREATUREAI0-RL-05` budget, runs
/// at the start of the next `CREATUREAI0_THINK_WINDOW_MICROS` window, whose budget is fresh. So a
/// backlog of N due thinks takes ceil(N / 1,024) owner windows, not ceil(N / 1,024) think
/// intervals, and a creature whose think was deferred is not delayed again by the pass cadence.
fn next_monster_ai_pass_us(now_us: u64, swing_due_us: u64, earliest_think_us: Option<u64>) -> u64 {
    let Some(earliest) = earliest_think_us else {
        return swing_due_us;
    };
    let window = crate::ai_think::CREATUREAI0_THINK_WINDOW_MICROS;
    let next_window = (now_us / window).saturating_add(1).saturating_mul(window);
    if earliest <= now_us {
        next_window.min(swing_due_us)
    } else {
        earliest.min(swing_due_us)
    }
}

/// Whether thinks a bounded pass left due may run in another pass of the same window. Without
/// room in the window they wait for the next one, as [`next_monster_ai_pass_us`] says.
fn backlog_runs_on(now_us: u64, earliest_think_us: Option<u64>, window_has_room: bool) -> bool {
    window_has_room && earliest_think_us.is_some_and(|due| due <= now_us)
}

/// SPAWN-CEILINGS-1 (Codex 4242381774): the swings of one pass over the `len` monsters whose
/// think holds a target, as (first index, count). It replaces `AI01-EVALUATION-WORK` 8, which
/// left a Channel of hundreds of targeting monsters swinging once in dozens of passes: a pass
/// swings every one of them up to `CREATUREAI0-RL-05`, and above it the cursor serves the rest
/// first in the next passes. A swing is one evaluation of at most `CREATUREAI0-RL-06` units, and
/// a pass swings once per `CREATURE_THINK_INTERVAL_MILLIS` (20 owner windows; the passes between
/// only run thinks left due, Codex 4243189401), so the swings stay within one window's think
/// budget.
fn swing_window(len: usize, cursor: usize) -> (usize, usize) {
    if len == 0 {
        return (0, 0);
    }
    (
        cursor % len,
        len.min(crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW),
    )
}

/// BUNDLE-MONSTER-AI-1: whether `cells` are a World Bundle's.
#[cfg(test)]
fn bundle_cells(cells: &crate::content::NativeEntryMovementCells) -> bool {
    matches!(
        cells.index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    )
}

/// A present dead actor still has an observable vitals state until respawn. It must
/// not occupy the nearest-candidate slot and prevent attacks on a living player.
fn current_player_target<'a>(
    runtime: &crate::foundation::ChannelRuntimeV1,
    states: &'a super::actor_spell::ChannelSpellStates,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> Option<&'a crate::spell::cast::PlayerSpellState> {
    if runtime.actor_staff_visibility(actor).ok()?.0
        || states.is_dead(actor)
        || states.has_pending_spell_commit(actor, session)
        || runtime.assert_actor_spell_unreserved(actor).is_err()
    {
        return None;
    }
    let state = states.get(runtime, actor, session)?;
    (state.vitals().health > 0).then_some(state)
}

fn think_candidates(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    now: u64,
    targets: &[(
        ExactActorRef,
        MovementLocalPosition,
        GameSessionId,
        bool,
        bool,
    )],
) -> Vec<TargetCandidate> {
    targets
        .iter()
        .filter_map(|(actor, position, session, invisible, protected)| {
            let state = current_player_target(runtime, states, *actor, *session)?;
            Some(TargetCandidate {
                actor: *actor,
                position: *position,
                eligible: !*protected,
                invisible: *invisible,
                recifar_disguise: recifar_disguise(state, *position, now),
                health: u64::from(state.vitals().health),
                // The per-creature think fills this from its generation-owned damage ledger.
                damage: 0,
            })
        })
        .collect()
}

/// SPAWN-1a (CREATURE-AI-0 §6.3): runs the respawn occurrences due at `now` with the MOVE-RL-11
/// reference view. It needs no melee content. A refusal leaves the occurrences pending.
#[cfg(any(test, feature = "test-support"))]
pub fn drive_owner_spawns(runtime: &mut ChannelRuntimeV1, now: u64) {
    let _ = crate::monster_owner_cycle::respawn_job::drive_owner_spawns(runtime, now, None);
}

/// One monster the first playable melee dispatch serves: a wild hostile Creature whose bound
/// profile has a native melee schedule.
struct QualifiedMelee<'a> {
    behavior: &'a ProjectV2BehaviorAuthoring,
    definition: MeleeDefinition,
    race_key: String,
    conditions: Vec<crate::foundation::ConditionDefinition>,
    source: Option<crate::creature_auto_attack::MeleeSource>,
}

fn qualified_melee<'a>(
    runtime: &ChannelRuntimeV1,
    content: &'a crate::content::native_gameplay::NativeGameplayState,
    catalogue: &TurnCatalogue,
    actor: ExactActorRef,
) -> Option<Vec<QualifiedMelee<'a>>> {
    let role = crate::monster_summon::current_source_creature_role(runtime, actor).ok()?;
    if !matches!(
        role,
        crate::monster_summon::CurrentSourceCreatureRole::Ordinary
            | crate::monster_summon::CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    melee_entries(runtime, content, catalogue, actor).filter(|entries| {
        entries
            .iter()
            .all(|entry| entry.behavior.targeting.hostile && entry.behavior.targeting.can_target)
    })
}

/// The melee entries of any live creature's profile, whoever commands it.
fn melee_entries<'a>(
    runtime: &ChannelRuntimeV1,
    content: &'a crate::content::native_gameplay::NativeGameplayState,
    catalogue: &TurnCatalogue,
    actor: ExactActorRef,
) -> Option<Vec<QualifiedMelee<'a>>> {
    let snapshot = runtime.companion_snapshot(actor).ok()?;
    let record = catalogue.record(
        content,
        &snapshot.state.policy.definition_key,
        &snapshot.state.policy.definition_revision,
    )?;
    let ProjectV2AuthoringProfileData::Behavior(behavior) = &record.behavior.as_ref()?.data else {
        return None;
    };
    let source_at = |index| {
        let definitions = record.attack_definitions.as_ref()?;
        crate::creature_auto_attack::MeleeSource::from_native(
            &record.profile.target,
            index,
            &definitions.records,
            &definitions.profiles,
            content.source_digest(),
        )
        .ok()
    };
    // Retain every qualified melee source in authored order. The legacy balance binding
    // applies only to its matching slot; it cannot erase the remaining native entries.
    let mut entries = Vec::new();
    for (index, schedule) in behavior.attacks.iter().enumerate() {
        let source = source_at(index);
        let legacy = record.monster_melee.as_ref().filter(|melee| {
            schedule.ability == melee.ability
                && schedule.interval_ms == melee.interval_ms
                && schedule.chance_ppm == melee.chance_ppm
        });
        let (minimum, maximum) = if let Some(melee) = legacy {
            (melee.minimum, melee.maximum)
        } else if let Some(source) = &source {
            (source.minimum, source.maximum)
        } else {
            continue;
        };
        let make_definition = if legacy.is_some() {
            MeleeDefinition::new
        } else {
            MeleeDefinition::new_native
        };
        let Some(definition) = make_definition(
            content.source_digest(),
            schedule.interval_ms,
            schedule.chance_ppm,
            minimum,
            maximum,
        ) else {
            continue;
        };
        let definition = definition.with_entry_index(u16::try_from(index).ok()?);
        let conditions = source
            .as_ref()
            .map_or_else(Vec::new, |source| source.conditions().to_vec());
        let source =
            source.filter(|source| source.admits_bite_definition(runtime, actor, definition));
        if source.is_none() && legacy.is_none() {
            continue;
        }
        entries.push(QualifiedMelee {
            behavior,
            definition,
            race_key: snapshot.state.policy.definition_key.clone(),
            conditions,
            source,
        });
    }
    (!entries.is_empty()).then_some(entries)
}

fn recifar_disguise(
    state: &crate::spell::cast::PlayerSpellState,
    position: MovementLocalPosition,
    now: u64,
) -> bool {
    oteryn_gameplay_quests::quest::make_believe::recifar(position.x, position.y, position.floor)
        && crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
            state.owned_conditions(),
            now,
        )
}

/// One melee pass's player candidates from the melee census, sorted by placement: each with its
/// position, session, invisibility and protection. A player whose control was lost is a
/// candidate only while its in-fight deadline holds it in the world (ATTACK0-RL-03).
pub(in crate::gameplay_transport) fn melee_targets(
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    attack: &ChannelAttackStates,
    census: &[(
        ExactActorRef,
        MovementPositionSnapshot,
        Option<GameSessionId>,
    )],
    now: u64,
) -> Vec<(
    ExactActorRef,
    MovementLocalPosition,
    GameSessionId,
    bool,
    bool,
)> {
    let semantic_now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
    let mut targets = census
        .iter()
        .filter_map(|(actor, position, session)| {
            let session = (*session)?;
            let state = current_player_target(runtime, states, *actor, session)?;
            let invisible = state.owned_invisible_at(now).ok()?
                || runtime.actor_staff_visibility(*actor).ok()?.1;
            let protected =
                attack.creature_target_protection(runtime, *actor, session, semantic_now)?;
            let p = position.position();
            let tile = room
                .movement_cells()
                .spell_tiles()
                .lookup(
                    room.movement_cells().scope(),
                    LogicalCell {
                        x: p.x,
                        y: p.y,
                        z: i32::from(p.floor),
                    },
                )
                .ok()?;
            Some((
                *actor,
                p,
                session,
                invisible,
                protected || tile.flags().protection_zone,
            ))
        })
        .collect::<Vec<_>>();
    targets.sort_by_cached_key(|(actor, ..)| actor.placement_identity());
    targets
}

/// Keep the nearest eligible players in the same order as creature Think. Each target comes with
/// its index in the pass's target list.
fn local_target_indices(
    origin: MovementLocalPosition,
    sense_invisible: bool,
    targets: impl IntoIterator<Item = (usize, (MovementLocalPosition, bool, bool))>,
) -> Vec<usize> {
    use crate::ai_think::targeting::plane_distance;
    use std::collections::BinaryHeap;

    let limit = ResourceLimit::PerceptionCandidates.maximum();
    let mut nearest = BinaryHeap::with_capacity(limit);
    for (index, (position, invisible, protected)) in targets {
        // CREATURE-AI-1 §2.1 item 2: perception is VIS-1's `can_see` from the player.
        if protected
            || (invisible && !sense_invisible)
            || position.floor != origin.floor
            || !crate::ai_think::targeting::sees(position, origin)
        {
            continue;
        }
        // The census is already sorted by placement identity, the distance tie-breaker.
        let candidate = (plane_distance(origin, position), index);
        if nearest.len() < limit {
            nearest.push(candidate);
        } else if let Some(mut farthest) = nearest.peek_mut()
            && candidate < *farthest
        {
            *farthest = candidate;
        }
    }
    nearest
        .into_sorted_vec()
        .into_iter()
        .map(|(_, index)| index)
        .collect()
}

#[cfg(test)]
mod tests {
    mod creature_step_tests;
    use super::*;
    #[test]
    fn spite_step_failure_allows_the_rest_of_the_monster_cycle() {
        for error in [
            crate::durability::DurabilityError::CommitRejected,
            crate::durability::DurabilityError::CommitOutcomeUnknown,
        ] {
            assert!(spite_step_allows_cycle(Err(error.into())));
        }
        assert!(spite_step_allows_cycle(Ok(true)));
        assert!(!spite_step_allows_cycle(Ok(false)));
    }

    fn position(x: i32, floor: i16) -> MovementLocalPosition {
        MovementLocalPosition { x, y: 0, floor }
    }
    /// SPAWN-1a (Codex 4239269255): with no native gameplay manifest the fixture rats still
    /// respawn on the owner turn; the drive reads no melee content.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_fixture_rat_respawns_without_native_gameplay_content() {
        use {
            crate::foundation::{ChannelId, NodeId, WorldId},
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
        };
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world),
        )
        .expect("runtime");
        let source = room.spawn_source().expect("D116 spawn source");
        assert_eq!(
            runtime.realize_activation_spawns(vec![source.activation_facts()]),
            Ok(2)
        );
        let (point, _, live) = runtime.spawn_point_creatures()[0];
        assert!(runtime.kill_creature_for_test(live.expect("live rat")));
        drive_owner_spawns(&mut runtime, 0);
        let due = runtime.pending_respawn(point).expect("pending").due_micros;
        drive_owner_spawns(&mut runtime, due);
        assert!(runtime.spawn_point_creatures()[0].2.is_none());
        // Admission runs 4,200 ms after the warning (CREATURE-AI-0 §6.3).
        drive_owner_spawns(&mut runtime, due + 4_200_000);
        assert!(runtime.spawn_point_creatures()[0].2.is_some());
    }

    /// SPAWN-CEILINGS-1 (Codex 4243189401): thinks left due by `CREATUREAI0-RL-05` resume in the
    /// next owner window, not one think interval later, and only one pass per interval swings.
    #[test]
    fn a_think_backlog_resumes_in_the_next_owner_window_and_swings_keep_their_interval() {
        use crate::ai_think::{
            CREATURE_THINK_INTERVAL_MILLIS, CREATUREAI0_THINK_WINDOW_MICROS,
            CREATUREAI0_THINKS_PER_WINDOW,
        };
        let interval = CREATURE_THINK_INTERVAL_MILLIS * 1_000;
        // No think pending sooner: the next swing pass.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, None),
            2_234_567
        );
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(2_234_567)),
            2_234_567
        );
        // A think still due now: the start of the next owner window.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_000_000)),
            1_250_000
        );
        assert_eq!(
            next_monster_ai_pass_us(1_250_000, 2_234_567, Some(1_250_000)),
            1_300_000
        );
        // A bounded pass that left thinks due goes on in the same window while it has room.
        assert!(backlog_runs_on(1_234_567, Some(1_234_567), true));
        assert!(!backlog_runs_on(1_234_567, Some(1_234_567), false));
        assert!(!backlog_runs_on(1_234_567, Some(1_234_568), true));
        assert!(!backlog_runs_on(1_234_567, None, true));
        // A think due before the next swing pass: its own time.
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_600_000)),
            1_600_000
        );
        assert_eq!(
            next_monster_ai_pass_us(1_234_567, 2_234_567, Some(1_234_568)),
            1_234_568,
            "a future think keeps its own deadline even within this owner window"
        );
        // N thinks due at once run 1,024 per owner window, oldest due first; each think is due
        // again one interval later. Returns the passes until every first think ran, the last
        // pass's time, the swing passes and the next pass after it.
        let simulate = |total: usize| {
            let mut due = std::collections::BTreeMap::from([(0_u64, total)]);
            let (mut first, mut now, mut swing_due) = (total, 0_u64, 0_u64);
            let (mut passes, mut swings) = (0_usize, 0_usize);
            loop {
                passes += 1;
                if now >= swing_due {
                    swing_due = now + interval;
                    swings += 1;
                }
                let mut budget = CREATUREAI0_THINKS_PER_WINDOW;
                while budget > 0 {
                    let Some(mut entry) = due.first_entry() else {
                        break;
                    };
                    if *entry.key() > now {
                        break;
                    }
                    let (key, taken) = (*entry.key(), (*entry.get()).min(budget));
                    *entry.get_mut() -= taken;
                    if *entry.get() == 0 {
                        entry.remove();
                    }
                    budget -= taken;
                    if key == 0 {
                        first -= taken;
                    }
                    *due.entry(now + interval).or_default() += taken;
                }
                let next = next_monster_ai_pass_us(now, swing_due, due.keys().next().copied());
                if first == 0 {
                    return (passes, now, swings, next);
                }
                assert_eq!(next, now + CREATUREAI0_THINK_WINDOW_MICROS);
                now = next;
            }
        };
        // 83,000 (an activation's worth): ceil(83,000 / 1,024) = 82 windows, about 4 s, not
        // 82 s; swings stay one pass per interval (0, 1, 2, 3 and 4 s) and, with more due than
        // RL-05 serves in an interval, the backlog keeps the next pass in the next window.
        let (passes, now, swings, next) = simulate(83_000);
        assert_eq!(passes, 83_000_usize.div_ceil(CREATUREAI0_THINKS_PER_WINDOW));
        assert_eq!(now, 81 * CREATUREAI0_THINK_WINDOW_MICROS);
        assert_eq!(swings, 5);
        assert_eq!(next, now + CREATUREAI0_THINK_WINDOW_MICROS);
        // 15,000: 15 windows, one swing, then the next pass is the first cohort's next think.
        let (passes, now, swings, next) = simulate(15_000);
        assert_eq!(passes, 15);
        assert_eq!(now, 14 * CREATUREAI0_THINK_WINDOW_MICROS);
        assert_eq!(swings, 1);
        assert_eq!(next, interval);
    }

    /// SPAWN-CEILINGS-1 (Codex 4242381774): a pass swings every targeting monster up to
    /// `CREATUREAI0-RL-05`, not the old 8, and above it the cursor serves the rest next.
    #[test]
    fn a_pass_swings_every_targeting_monster_up_to_the_think_budget() {
        use crate::ai_think::CREATUREAI0_THINKS_PER_WINDOW;
        assert_eq!(swing_window(0, 5), (0, 0));
        for len in [65, 256, 257, 300] {
            assert_eq!(swing_window(len, 0), (0, len));
            assert_eq!(swing_window(len, len + 3), (3, len));
        }
        assert_eq!(
            swing_window(CREATUREAI0_THINKS_PER_WINDOW, 0),
            (0, CREATUREAI0_THINKS_PER_WINDOW)
        );
        let len = CREATUREAI0_THINKS_PER_WINDOW + 1;
        let (cursor, count) = swing_window(len, 0);
        assert_eq!((cursor, count), (0, CREATUREAI0_THINKS_PER_WINDOW));
        // The monster left over swings first in the next pass.
        assert_eq!(
            swing_window(len, cursor + count),
            (CREATUREAI0_THINKS_PER_WINDOW, CREATUREAI0_THINKS_PER_WINDOW)
        );
    }

    /// CREATURE-MOVE-1: a creature steps only onto an open walkable ordinary cell.
    #[test]
    fn creature_steps_are_admitted_only_onto_open_walkable_cells() {
        assert!(cell_open(true, false, false, Some((false, false))));
        assert!(
            !cell_open(false, false, false, Some((false, false))),
            "blocked"
        );
        assert!(
            !cell_open(true, true, false, Some((false, false))),
            "closed door"
        );
        // `doors` holds every door cell, open or closed, so an open doorway is refused too: a
        // creature standing there would not count in the door-close occupancy.
        assert!(
            !cell_open(true, true, false, Some((false, false))),
            "open door cell (CREATURE-DOOR-1)"
        );
        assert!(
            !cell_open(true, false, false, Some((true, false))),
            "protection zone"
        );
        assert!(
            !cell_open(true, false, false, Some((false, true))),
            "floor change"
        );
        // WORLD-INTERACTION-0 §6.5: monsters never enter a teleport tile.
        assert!(
            !cell_open(true, false, true, Some((false, false))),
            "teleport"
        );
        assert!(!cell_open(true, false, false, None), "unknown tile facts");
    }

    /// NEWHAVEN-TELEPORT-1 (WORLD-INTERACTION-0 §6.5): on a bundle World a creature never steps
    /// onto a teleport tile, while an ordinary grass tile of the same bundle admits it.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_creature_never_steps_onto_a_bundle_teleport() {
        use crate::foundation::{ChannelId, WorldId};
        use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let (bytes, load) = teleport_bundle();
        let booted = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .expect("boot");
        let cells = booted
            .movement_cells(room.movement_cells())
            .expect("bundle cells");
        let none = std::collections::BTreeSet::new();
        let at = |x, y| MovementLocalPosition { x, y, floor: 8 };
        assert!(creature_cell_admissible(&cells, &none, at(2, 0)));
        assert!(!creature_cell_admissible(&cells, &none, at(0, 1)));
        assert!(crate::map::floor::is_teleport(
            &cells,
            LogicalCell { x: 0, y: 1, z: 8 }
        ));
        assert!(!crate::map::floor::is_teleport(
            &cells,
            LogicalCell { x: 2, y: 0, z: 8 }
        ));
    }

    /// CREATURE-MOVE-1: a cell outside the qualified room is refused whatever the doors say.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_cell_outside_the_room_is_refused() {
        use crate::foundation::WorldId;
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let outside = MovementLocalPosition {
            x: 100_000,
            y: 0,
            floor: 0,
        };
        assert!(!creature_cell_admissible(
            room.movement_cells(),
            &std::collections::BTreeSet::new(),
            outside
        ));
    }

    /// The accepted entry room's real cells and its real door runtime, bound as `node/serve.rs`
    /// binds it at activation.
    #[allow(clippy::expect_used)]
    fn entry_room_and_door(
        world: crate::foundation::WorldId,
        channel: crate::foundation::ChannelId,
    ) -> (
        QualifiedNativeEntryRoom,
        crate::world_runtime::LocalObjectRuntime,
    ) {
        let room = crate::content::qualify_native_entry_room(world).expect("entry room");
        let door_content = room.door().clone();
        let scope = crate::foundation::RuntimeScopeRefV1::channel(world, channel);
        let generation = crate::foundation::ScopeOwnershipGeneration::new(1).expect("generation");
        let fence = crate::world_runtime::ScopeContentGenerationFence::for_activation(
            scope,
            generation,
            crate::world_runtime::ReferenceContentGeneration::from_content(&door_content)
                .expect("door content generation"),
        );
        let door =
            crate::world_runtime::bind_native_entry_door(&door_content, &fence, scope, generation)
                .expect("door runtime");
        (room, door)
    }

    fn cell(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 0 }
    }

    /// CREATURE-MOVE-1 (Codex 4242014304), ENTRY-SPELL-TILES-1: the accepted entry room qualifies
    /// a tile for every placed cell, none a protection-zone or floor-change tile; its ordinary
    /// Walkable cells admit a creature step, while its Blocked cell, its door cell (closed or
    /// open) and cells outside it refuse.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_accepted_entry_room_admits_creature_steps_onto_its_ordinary_cells() {
        use crate::foundation::{ChannelId, WorldId};
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let (room, mut door) = entry_room_and_door(world, channel);
        let cells = room.movement_cells();
        assert!(accepted_entry_movement(cells));
        let east = LogicalCell { x: 1, y: 0, z: 0 };
        let flags = cells
            .spell_tiles()
            .lookup(cells.scope(), east)
            .expect("the accepted entry room qualifies its tiles")
            .flags();
        assert!(!flags.protection_zone && !flags.floor_change);
        assert_eq!(
            cells
                .spell_tiles()
                .lookup(cells.scope(), LogicalCell { x: 3, y: 0, z: 0 })
                .err(),
            Some(crate::content::SpellTileLookupError::Absent),
            "a cell outside the room has no tile"
        );
        let closed = door.collision_cells().clone();
        assert_eq!(
            closed.iter().copied().collect::<Vec<_>>(),
            vec![LogicalCell { x: 1, y: -1, z: 0 }],
            "the entry door cell"
        );
        for (x, y) in [(0, 0), (1, 0), (2, 0), (2, -1)] {
            assert!(
                creature_cell_admissible(cells, &closed, cell(x, y)),
                "ordinary cell ({x}, {y})"
            );
        }
        assert!(
            !creature_cell_admissible(cells, &closed, cell(0, -1)),
            "Blocked"
        );
        assert!(
            !creature_cell_admissible(cells, &closed, cell(1, -1)),
            "closed door"
        );
        assert!(
            !creature_cell_admissible(cells, &closed, cell(3, 0)),
            "outside"
        );
        // Opening the door leaves its collision footprint, the set the AI pass reads, unchanged.
        assert!(matches!(
            door.attempt_use(0, &std::collections::BTreeSet::new()),
            Ok(crate::world_runtime::LocalObjectUseOutcome::Committed { .. })
        ));
        let open = door.collision_cells().clone();
        assert_eq!(open, closed);
        assert!(
            !creature_cell_admissible(cells, &open, cell(1, -1)),
            "open door cell (CREATURE-DOOR-1)"
        );
        // Without the door set the doorway is ordinary Walkable terrain: the door set alone
        // refuses it.
        assert!(creature_cell_admissible(
            cells,
            &std::collections::BTreeSet::new(),
            cell(1, -1)
        ));
    }

    /// BUNDLE-MONSTER-AI-1: on a bundle World the step rule reads the bundle's tile facts and its
    /// own collision index: an ordinary walkable cell admits a creature step, while a protection
    /// zone, water, a wall, a floor-change stair and cells outside the bundle refuse. The
    /// bundle cells are recognised, the entry room's are not.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_bundle_admits_creature_steps_only_onto_ordinary_walkable_cells() {
        use crate::map::spell_tiles::tests::{id, world};
        let world_id = crate::foundation::WorldId::decode(&id(1)).expect("world");
        let entry = crate::content::qualify_native_entry_room(world_id).expect("entry room");
        let cells = world()
            .movement_cells(entry.movement_cells())
            .expect("bundle cells");
        assert!(bundle_cells(&cells) && !bundle_cells(entry.movement_cells()));
        let none = std::collections::BTreeSet::new();
        let at = |x| MovementLocalPosition { x, y: 0, floor: 7 };
        for x in [1, 13] {
            assert!(creature_cell_admissible(&cells, &none, at(x)), "grass {x}");
        }
        for (x, why) in [
            (2, "protection zone"),
            (3, "water"),
            (4, "wall"),
            (5, "floor-change stair"),
            (0, "outside"),
            (14, "outside"),
        ] {
            assert!(!creature_cell_admissible(&cells, &none, at(x)), "{why}");
        }
    }

    #[test]
    fn remote_players_do_not_consume_local_perception_budget() {
        let mut targets = vec![(position(100, 7), false, false); 65];
        targets.push((position(1, 7), false, false));
        assert_eq!(
            local_target_indices(position(0, 7), false, targets.into_iter().enumerate()),
            vec![65]
        );
        let mut crowded = vec![(position(2, 7), false, false); 64];
        crowded.push((position(1, 7), false, false));
        assert_eq!(
            local_target_indices(position(0, 7), false, crowded.into_iter().enumerate()),
            std::iter::once(64).chain(0..63).collect::<Vec<_>>()
        );
    }
    #[test]
    fn protected_nearest_and_unseen_players_do_not_block_legal_target() {
        let targets = vec![
            (position(1, 7), false, true),
            (position(1, 7), true, false),
            (position(1, 8), false, false),
            (position(2, 7), false, false),
        ];
        assert_eq!(
            local_target_indices(position(0, 7), false, targets.iter().copied().enumerate()),
            vec![3]
        );
        assert_eq!(
            local_target_indices(position(0, 7), true, targets.into_iter().enumerate()),
            vec![1, 3]
        );
    }

    /// W01a: production selection observes the current player owner, including a hit between
    /// censuses; dead or stale sessions never become zero-health winning candidates.
    #[test]
    #[allow(clippy::expect_used)]
    fn monster_candidates_read_live_health_and_refuse_dead_or_stale_players() {
        use crate::ability::creature_bite::CreatureBiteVitals;
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, actor, session) = player::runtime_with_player(85);
        runtime
            .initialize_movement_test_position(actor, position(1, 7))
            .expect("position");
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                player::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("current player state");
        let targets = [(actor, position(1, 7), session, false, false)];
        assert_eq!(
            think_candidates(&runtime, &states, 0, &targets)[0].health,
            u64::from(player::FACTS.max_health)
        );
        states
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                1,
                SemanticTimeMicros::from_micros(0),
            )
            .expect("current damage owner");
        assert_eq!(
            think_candidates(&runtime, &states, 0, &targets)[0].health,
            u64::from(player::FACTS.max_health - 1)
        );
        let stale_session = player::runtime_with_player(84).2;
        assert!(
            think_candidates(
                &runtime,
                &states,
                0,
                &[(actor, position(1, 7), stale_session, false, false)],
            )
            .is_empty()
        );
        states
            .apply_creature_damage(
                &mut runtime,
                actor,
                session,
                player::FACTS.max_health,
                SemanticTimeMicros::from_micros(0),
            )
            .expect("lethal damage owner");
        assert!(think_candidates(&runtime, &states, 0, &targets).is_empty());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn lethal_player_remains_observable_but_cannot_hide_the_next_living_target() {
        use crate::ability::creature_bite::CreatureBiteVitals;
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, dead, dead_session) = player::runtime_with_player(86);
        let living_session = player::runtime_with_player(87).2;
        let reservation = runtime
            .reserve_fresh_session(living_session)
            .expect("second player");
        let living = runtime
            .commit_fresh_session(reservation)
            .expect("live actor");
        runtime
            .initialize_movement_test_position(dead, position(1, 7))
            .expect("first position");
        runtime
            .initialize_movement_test_position(living, position(2, 7))
            .expect("second position");
        let mut states = ChannelSpellStates::default();
        let now = SemanticTimeMicros::from_micros(0);
        let initialized_at = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0);
        for (actor, session) in [(dead, dead_session), (living, living_session)] {
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    player::FACTS,
                    (0, 0),
                    initialized_at,
                )
                .expect("actual current vitals owner");
        }
        let hit = states
            .apply_creature_damage(
                &mut runtime,
                dead,
                dead_session,
                player::FACTS.max_health,
                now,
            )
            .expect("actual lethal vitals write");
        assert_eq!(hit.damage.health_after, 0);
        assert!(hit.death.is_some());
        assert!(
            states.get(&runtime, dead, dead_session).is_some(),
            "death remains observable"
        );
        assert!(current_player_target(&runtime, &states, dead, dead_session).is_none());
        assert!(current_player_target(&runtime, &states, living, living_session).is_some());
        let eligible = [(dead, dead_session), (living, living_session)]
            .into_iter()
            .filter(|(actor, session)| {
                current_player_target(&runtime, &states, *actor, *session).is_some()
            })
            .map(|(actor, _)| {
                (
                    runtime
                        .read_actor_position(actor)
                        .expect("current position")
                        .position(),
                    false,
                    false,
                )
            });
        assert_eq!(
            local_target_indices(position(0, 7), false, eligible.enumerate()),
            vec![0]
        );
    }
    #[test]
    fn nx1_staff_ghost_is_excluded_even_from_stale_sense_invisible_candidates()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as player};
        let (mut runtime, actor, session) = player::runtime_with_player(86);
        runtime
            .initialize_movement_test_position(actor, position(1, 7))
            .map_err(|e| format!("{e:?}"))?;
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                player::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .ok_or("vitals")?;
        let targets = [(actor, position(1, 7), session, false, false)];
        assert_eq!(think_candidates(&runtime, &states, 0, &targets).len(), 1);
        runtime
            .set_staff_visibility(actor, session, true, false)
            .map_err(|e| format!("{e:?}"))?;
        assert!(think_candidates(&runtime, &states, 0, &targets).is_empty());
        runtime
            .set_staff_visibility(actor, session, false, true)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(think_candidates(&runtime, &states, 0, &targets).len(), 1);
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AiContent {
    callbacks: Vec<&'static str>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static AI: std::sync::LazyLock<AiContent> = std::sync::LazyLock::new(|| {
    let content: AiContent = serde_json::from_str(include_str!(
        "../../../../../content/encounters/think-callbacks.json"
    ))
    .expect("invalid encounters/think-callbacks content");

    content
});

#[test]
fn load_ai_content() {
    assert!(!AI.callbacks.is_empty());
}
