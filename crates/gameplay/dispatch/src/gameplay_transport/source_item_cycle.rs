//! Bounded source-owned world deadlines in the actual Channel owner cycle.
use super::ComposedFreshAdmission;
use crate::durability::spell_item_transaction::{ItemDeadlinePass, SpellItemError};

use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

const SOURCE_ITEM_HOLDER_RETRY_US: u64 = 50_000;

const SOURCE_OWNER_TURNS: usize = 17;

#[cfg(test)]
tokio::task_local! {
    pub(super) static SOURCE_OWNER_SWEEP_COMPLETE: std::sync::Arc<tokio::sync::Notify>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn run_source_owner_cycles(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_none()
        {
            return;
        }
        let _ = super::first(
            Box::pin(async {
                let _ = super::first(
                    Box::pin(async {
                        let _ = super::first(
                            Box::pin(self.run_source_owner_sweeps(shutdown)),
                            Box::pin(async {
                                self.run_monster_turn_facts(shutdown).await;
                                std::future::pending().await
                            }),
                        )
                        .await;
                    }),
                    crate::durability::DurabilityRoot::with_background_holder(Box::pin(async {
                        self.run_training_checkpoints(shutdown).await;
                        std::future::pending().await
                    })),
                )
                .await;
            }),
            crate::durability::DurabilityRoot::with_holder_owner(Box::pin(
                self.run_condition_damage_cycle(shutdown),
            )),
        )
        .await;
    }

    async fn run_source_owner_sweeps(&self, shutdown: &oteryn_foundation::CancellationToken) {
        let wake = {
            let mut states = self.states.spell_states.lock().await;
            states.native_profile_pass.plans.go_live();
            states.owner_wake.clone()
        };
        let (mut npc_voices, primary_channel) = {
            let runtime = self.runtime.lock().await;
            (
                self.states
                    .chat
                    .npc_talk()
                    .map(|book| super::npc_voice::NpcVoiceCycle::new(&runtime, book)),
                runtime.binding().runtime_scope().channel_id().is_some(),
            )
        };
        let mut startup_transforms = self
            .bundle_map()
            .filter(|map| {
                matches!(
                    map.overlay.runtime_scope(),
                    crate::foundation::RuntimeScopeRefV1::Channel { .. }
                )
            })
            .map(|map| {
                super::quest_callbacks::startup_transforms::Cycle::new(map, self.callback_content())
            });
        let mut toggles = startup_transforms.as_ref().map(|_| {
            super::paced_movement::tile_mechanics::Toggles::new(
                oteryn_gameplay_quests::quest::creature_steps::toggles(),
                self.owner_now().get(),
            )
        });
        loop {
            let mut notified = pin!(wake.notified());
            notified.as_mut().enable();
            let delay_us = {
                let (mut runtime, states) = self.quest_turn_with(&self.states.spell_states).await;
                runtime.reclaim_abandoned_quest_encounter();
                if runtime.owner_fence().is_err() {
                    return;
                }
                if let Some(map) = self.bundle_map() {
                    super::quest_callbacks::puzzle::close_orphaned(map, &runtime, &states);
                    self.beat_endurance_trials(map, &runtime);
                    self.turn_target_lanes(map, &runtime);
                }
                let now = self.owner_now().get();
                states
                    .spell_timers
                    .as_ref()
                    .and_then(|timer| timer.next_due_time())
                    .map(|due| due.get())
                    .into_iter()
                    .chain(states.primal_callbacks.next_due_us())
                    .chain(states.spite_steps.next_due_us())
                    .chain(states.rotten_blood_callbacks.next_due_time())
                    .chain(
                        self.bundle_map()
                            .and_then(|map| map.facts.next_movement_decay_time()),
                    )
                    .chain(
                        startup_transforms
                            .as_ref()
                            .and_then(super::quest_callbacks::startup_transforms::Cycle::next_due),
                    )
                    .chain(
                        toggles
                            .as_ref()
                            .and_then(super::paced_movement::tile_mechanics::Toggles::next_due),
                    )
                    .chain(self.states.quest_callbacks.next_encounter_due_us())
                    .chain(self.states.quest_callbacks.next_endurance_due_us())
                    .chain(self.states.quest_callbacks.next_target_due_us())
                    .chain(self.states.quest_callbacks.next_fuse_due_us())
                    .chain(self.states.quest_callbacks.next_firework_due_us())
                    .chain(states.herald_field_schedule.next_due())
                    .chain(super::quest_callbacks::phosphorus::next_due(
                        &states, &runtime,
                    ))
                    .chain(self.states.quest_callbacks.next_gong_due_us())
                    .chain(
                        self.rooms()
                            .gate_monster_ai()
                            .map(|_| states.next_monster_ai_due_us(&runtime)),
                    )
                    .chain(
                        npc_voices
                            .as_ref()
                            .and_then(super::npc_voice::NpcVoiceCycle::next_due_us),
                    )
                    .map(|due| due.saturating_sub(now))
                    // Item deadlines use the same monotonic clock as the owner sleep.
                    .chain((states.next_item_deadline_pass_us != 0).then(|| {
                        states
                            .next_item_deadline_pass_us
                            .saturating_sub(deadline_clock_us(self.clock_origin))
                    }))
                    .min()
                    .map_or(1_000_000, |remaining| {
                        // An unavailable due producer cannot cause a busy loop.
                        // A newly committed schedule wakes this pass immediately.
                        if remaining == 0 {
                            50_000
                        } else {
                            remaining.min(1_000_000)
                        }
                    })
            };
            let mut stopping = pin!(shutdown.cancelled());
            let mut delay = pin!(tokio::time::sleep(std::time::Duration::from_micros(
                delay_us
            )));
            let stopped = poll_fn(|context| {
                if stopping.as_mut().poll(context).is_ready() {
                    return Poll::Ready(true);
                }
                if notified.as_mut().poll(context).is_ready()
                    || delay.as_mut().poll(context).is_ready()
                {
                    Poll::Ready(false)
                } else {
                    Poll::Pending
                }
            })
            .await;
            if stopped {
                // Cancellation does not prove that player/other autonomous
                // owners have stopped. Serving performs the terminal source
                // drain only after that stronger shared quiescence boundary.
                return;
            }
            let tick_started = primary_channel.then(std::time::Instant::now);
            // Keep the population sweep outside any operation. Multi-pass
            // units such as equipment checkpoints scope their own grants.
            {
                let mut runtime = self.runtime.lock().await;
                self.states
                    .quest_callbacks
                    .finish_cancelled_ground_uses(&mut runtime);
                for participants in self
                    .states
                    .quest_participant_cleanup
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .drain(..)
                {
                    participants.release_if_current(&mut runtime);
                }
                if runtime.owner_fence().is_err() {
                    return;
                }
                if let Some(map) = self.bundle_map() {
                    let now = self.owner_now().get();
                    map.facts.expire_movement_items(now);
                    if let Some(cycle) = &mut startup_transforms {
                        cycle.tick(map, now, || {
                            super::SecureIdentifiers::random::<8>().map(u64::from_le_bytes)
                        });
                    }
                    if let Some(toggles) = &mut toggles {
                        toggles.tick(map, now);
                    }
                }
                if let Ok(mut gate) = self.states.world_gate.lock() {
                    gate.begin_turn();
                }
            }
            // Rotate independent units, including empty discoveries. The two
            // Rotten slots retain cyclic pre/AI/post order across resumed sweeps;
            // monster melee runs with the AI phase, between them.
            // No whole-population grant is introduced.
            let start = self.background_start("source-cycle", SOURCE_OWNER_TURNS);
            for index in (start..SOURCE_OWNER_TURNS).chain(0..start) {
                self.background_turn("source-cycle", index + 1, async {
                    match index {
                        0 => {
                            let _ = self
                                .root
                                .with_background_operation(self.flush_daily_kill_statistics())
                                .await;
                        }
                        1 => {
                            self.tick_timed_items().await;
                        }
                        2 => {
                            let _ = self.ensure_source_map_initialized().await;
                        }
                        3 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(self.drain_source_item_deadlines())
                                    .await;
                                self.drain_spite_recovery_notices().await;
                            }
                        }
                        4 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(self.reconcile_source_boss(None))
                                    .await;
                                self.drain_quest_encounter_deadlines().await;
                                self.root.with_background_operation(self.burn_fuses()).await;
                                self.show_fireworks();
                            }
                        }
                        5 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(
                                        self.drain_elemental_altar_boss_unit(),
                                    )
                                    .await;
                            }
                        }
                        6 => {
                            if self.ensure_source_map_initialized().await {
                                self.drain_source_party_deadlines_bounded().await;
                            }
                        }
                        7 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(
                                        self.drain_rotten_movement_callback_unit(),
                                    )
                                    .await;
                            }
                        }
                        // In a hold the creatures neither walk nor hit.
                        8 | 9 if self.stands_still() => {}
                        8 => {
                            if self.ensure_source_map_initialized().await {
                                let _ = self.drain_native_ai_timers().await;
                            }
                        }
                        9 => {
                            if self.ensure_source_map_initialized().await {
                                self.drain_monster_melee().await;
                            }
                        }
                        10 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(
                                        self.drain_rotten_movement_callback_unit(),
                                    )
                                    .await;
                            }
                        }
                        11 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(self.drain_bak_first_think_claims())
                                    .await;
                            }
                        }
                        12 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(
                                        self.drain_primal_pod_callback_unit(),
                                    )
                                    .await;
                            }
                        }
                        13 => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(self.drain_primal_pod_expiries())
                                    .await;
                            }
                        }
                        14 => {
                            let _ = self.refresh_cake_regeneration().await;
                        }
                        15 => {
                            self.drain_make_believe_arrivals().await;
                            self.drain_recifar_gong().await;
                        }
                        _ => {
                            if self.ensure_source_map_initialized().await {
                                self.root
                                    .with_background_operation(
                                        self.drain_rotten_portal_callback_unit(),
                                    )
                                    .await;
                            }
                        }
                    }
                })
                .await;
            }
            #[cfg(test)]
            let _ = SOURCE_OWNER_SWEEP_COMPLETE.try_with(|complete| complete.notify_one());
            if let Some(cycle) = npc_voices.as_mut() {
                self.emit_npc_voices(cycle, self.owner_now().get()).await;
            }
            if let Some(tick_started) = tick_started {
                super::node_metrics::record_channel_tick(tick_started.elapsed());
            }
        }
    }

    pub(super) async fn drain_source_party_deadlines_bounded(&self) {
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_none()
        {
            return;
        }
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let now = self.owner_now().get();
            if runtime.owner_fence().is_err() || now < states.next_party_deadline_pass_us {
                return;
            }
            states.next_party_deadline_pass_us = now.saturating_add(1_000_000);
        }
        let start = self.background_start("party-deadlines", 4);
        for index in (start..4).chain(0..start) {
            self.background_turn("party-deadlines", index + 1, async {
                match index {
                    0 => {
                        let _ = self.drain_source_house_dispositions().await;
                    }
                    1 => {
                        let _ = self
                            .root
                            .with_background_operation(self.drain_source_pvp_expiry())
                            .await;
                    }
                    2 => {
                        let _ = self
                            .root
                            .with_background_operation(self.drain_source_party_expiry())
                            .await;
                    }
                    _ => {
                        let _ = self
                            .root
                            .with_background_operation(self.drain_source_party_offline_presence())
                            .await;
                    }
                }
            })
            .await;
        }
    }

    pub(super) async fn ensure_source_map_initialized(&self) -> bool {
        self.root
            .with_background_operation(self.ensure_source_map_initialized_inner())
            .await
    }

    async fn ensure_source_map_initialized_inner(&self) -> bool {
        #[cfg(test)]
        let stage = |name: &str| {
            if std::env::var_os("OTERYN_SEAM_SPELL_MANIFEST").is_some() {
                eprintln!("SEAM_EVIDENCE source_map_initialize stage={name}");
            }
        };
        #[cfg(test)]
        stage("entered");
        let Some(room) = self
            .rooms()
            .gate_source_map_initialization()
            .filter(|room| room.source_world().is_some())
        else {
            return true;
        };
        // BOOSTED-1 is best effort here: movement must not depend on the daily choice,
        // and world_respawns retries it before spawns read it.
        let _ = self.initialize_daily_boost().await;
        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return false;
        };
        // An initialized map needs no lane, so a busy lane cannot refuse the caller.
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if runtime.owner_fence().is_ok()
                && source.source_digest() == runtime.content_pin().server_artifact_digest()
                && states.source_map_initialized.is_some()
                && crate::spell::source_map_initialization::CurrentNativeMapInitialization::qualify_current_binding(
                    &runtime, room, source,
                )
                .is_ok_and(|binding| states.source_map_initialized.as_ref() == Some(&binding))
            {
                return true;
            }
        }
        // Lock order (§1.2): the lane before any Channel guard.
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err()
            || source.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return false;
        }
        if matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return crate::spell::source_map_initialization::CurrentNativeMapInitialization::qualify_static_instance(
                &runtime, room, source,
            )
            .is_ok();
        }
        let binding = match crate::spell::source_map_initialization::CurrentNativeMapInitialization::qualify_current_binding(
            &runtime, room, source,
        ) {
            Ok(binding) => binding,
            Err(_reason) => {
                #[cfg(test)]
                stage(&format!("binding_refused:{_reason}"));
                return false;
            }
        };
        if states.source_map_initialized.as_ref() == Some(&binding) {
            return true;
        }
        let now = self.owner_now().get();
        if now < states.next_map_initialization_pass_us {
            return false;
        }
        states.next_map_initialization_pass_us = now.saturating_add(1_000_000);
        let proof = match crate::spell::source_map_initialization::CurrentNativeMapInitialization::from_current_owner(
            &runtime, room, source,
        ) {
            Ok(proof) => proof,
            Err(_reason) => {
                #[cfg(test)]
                stage(&format!("placements_refused:{_reason}"));
                return false;
            }
        };
        #[cfg(test)]
        stage("owner_sql_begin");
        if let Err(_error) = self
            .root
            .initialize_native_map_current_owner(&permit, self.character, self.holder, &proof)
            .await
        {
            #[cfg(test)]
            match _error {
                crate::durability::spell_item_transaction::SpellItemError::Database(
                    sqlx::Error::Database(error),
                ) => stage(&format!(
                    "owner_sql_refused:sqlstate={}",
                    error.code().as_deref().unwrap_or("unknown")
                )),
                crate::durability::spell_item_transaction::SpellItemError::Rejected(reason) => {
                    stage(&format!("owner_sql_refused:rejected={reason}"))
                }
                _ => stage("owner_sql_refused:other_error"),
            }
            return false;
        }
        #[cfg(test)]
        stage("owner_sql_committed");
        // Only a real SQL COMMIT sets this physical owner's readiness. Tile
        // reads still inspect current custody; this never restores moved items.
        states.source_map_initialized = Some(binding);
        true
    }

    pub(super) async fn drain_source_item_deadlines(&self) {
        let Some(source) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        // Lock order (§1.2): the lane before any Channel guard.
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        let (scope, generation, now) = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let now = deadline_clock_us(self.clock_origin);
            if now < states.next_item_deadline_pass_us
                || runtime.owner_fence().is_err()
                || source.source_digest() != runtime.content_pin().server_artifact_digest()
            {
                return;
            }
            // Failed or uncertain commits also retry on the next bounded owner
            // pass. Immutable SQL deadlines reconcile them without another cause.
            states.next_item_deadline_pass_us = now.saturating_add(1_000_000);
            (
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation().get(),
                now,
            )
        };
        let mut change = DeadlineChange {
            ground: super::loop_move::GroundChange(Some(&self.states.loop_ground)),
            inventory: Some(&self.states.item_deadline_epoch),
            worn: Some(&self.states.owner_copies),
            carried: self.states.journal.get().map(AsRef::as_ref),
        };
        // An item that a player just used or moved ends after that action, not before it.
        let journal = self.states.journal.get();
        let unsaved = journal.map_or_else(Vec::new, |journal| journal.unsaved_items());
        let result = self
            .root
            .drain_spell_item_deadlines_with_next(
                &permit,
                self.character,
                self.holder,
                scope,
                generation,
                &unsaved,
            )
            .await;
        let put_off = matches!(&result, Ok(ItemDeadlinePass { put_off: true, .. }));
        if put_off && let Some(journal) = journal {
            journal.save_early();
        }
        if let Ok(ItemDeadlinePass {
            next_ms: Some(next_ms),
            ..
        }) = &result
        {
            let mut states = self.states.spell_states.lock().await;
            states.next_item_deadline_pass_us = states.next_item_deadline_pass_us.min(
                now.saturating_add(next_ms.saturating_mul(1000))
                    .max(deadline_clock_us(self.clock_origin).saturating_add(1_000)),
            );
        }
        let holder_unavailable = matches!(
            &result,
            Err(SpellItemError::Durability(error)) if error.is_holder_unavailable()
        );
        // Corpses and fields decay all the time. They are no reason to read what players carry.
        if matches!(result, Ok(ItemDeadlinePass { carried: false, .. })) {
            change.carried = None;
        }
        if matches!(result, Ok(ItemDeadlinePass { changed: 0, .. })) || holder_unavailable {
            change.ground.0 = None;
            change.inventory = None;
            change.worn = None;
            change.carried = None;
        }
        drop(change);
        if holder_unavailable || put_off {
            // A refused checkout did no work, and an item that was put off is due already. Retry on a short owner wake, with
            // fresh scope and lane checks, so a due corpse stage does not wait a
            // whole sweep for a holder that another pass held. Other outcomes,
            // including unknown commits, keep the ordinary sweep cadence.
            let retry_at =
                deadline_clock_us(self.clock_origin).saturating_add(SOURCE_ITEM_HOLDER_RETRY_US);
            let mut states = self.states.spell_states.lock().await;
            states.next_item_deadline_pass_us = states.next_item_deadline_pass_us.min(retry_at);
        }
    }
}

// Cancelled passes and lost acknowledgements may still commit. Invalidate the
// display projections before releasing the lane so readers re-observe custody.
struct DeadlineChange<'a> {
    ground: super::loop_move::GroundChange<'a>,
    inventory: Option<&'a std::sync::atomic::AtomicU64>,
    // The sweep does not name the Characters whose worn items it changed.
    worn: Option<&'a super::owner_copy::OwnerCopies>,
    carried: Option<&'a super::channel_journal::ChannelJournal>,
}

impl Drop for DeadlineChange<'_> {
    fn drop(&mut self) {
        if let Some(epoch) = self.inventory {
            epoch.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        if let Some(copies) = self.worn {
            copies.drop_part(
                super::owner_copy::Whose::Everyone,
                super::owner_copy::Part::Worn,
            );
        }
        if let Some(journal) = self.carried {
            journal.forget_all_carried();
        }
    }
}

/// Use the sweep timer's monotonic clock even when gameplay time is paused.
fn deadline_clock_us(origin: std::time::Instant) -> u64 {
    let elapsed = tokio::time::Instant::now().saturating_duration_since(origin.into());
    u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX)
}

#[tokio::test(start_paused = true)]
async fn source_deadline_retry_follows_the_sweep_timer() {
    let origin = tokio::time::Instant::now().into_std();
    assert_eq!(deadline_clock_us(origin), 0);
    tokio::time::advance(std::time::Duration::from_micros(
        SOURCE_ITEM_HOLDER_RETRY_US,
    ))
    .await;
    assert_eq!(deadline_clock_us(origin), SOURCE_ITEM_HOLDER_RETRY_US);
}
