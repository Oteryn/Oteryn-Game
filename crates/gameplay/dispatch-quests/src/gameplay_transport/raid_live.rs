//! Channel effects of the node's durable raid firings. The existing monster,
//! Item/Map and server-message owners perform every physical effect.

use crate::durability::raid_runner::{
    CommittedRaidAction, CommittedRaidStep, RaidCreatureIdentity, RaidFiringCursor,
    RaidStepIdentity,
};
use crate::durability::raid_schedule::RaidWrite;
use crate::foundation::ScopeOwnershipGeneration;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_encounter_rules::raid::{
    CatalogueSpawnMode, MAX_ANNOUNCEMENTS, MAX_CANDIDATES, MAX_WAVES, RaidCatalogue, SelectedRaid,
};
use oteryn_gameplay_entities::{RaidCreatureStatus, RaidSpawnIdentity, RaidSpawnOutcome};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub struct RaidRetry {
    pub key: crate::content::ProductionKey,
    pub terminal: Option<CommittedRaidStep>,
    pub pause: std::time::Duration,
    pub not_before: tokio::time::Instant,
}

impl RaidRetry {
    pub const FIRST: std::time::Duration = std::time::Duration::from_millis(100);
    pub const LONGEST: std::time::Duration = std::time::Duration::from_secs(5);
    /// A raid with timers finer than one second comes back sooner.
    pub const LONGEST_CLOCKED: std::time::Duration = std::time::Duration::from_millis(400);

    /// Each refusal of one firing doubles the pause before its next passes. A connection that
    /// players keep is no reason to stay away longer: background work gets one short turn in
    /// some seconds, and a firing that sleeps then misses it every time.
    pub fn refused(&mut self, holder_ready: bool) {
        if !holder_ready {
            self.not_before = tokio::time::Instant::now() + Self::FIRST;
            return;
        }
        let longest = if follows_source_clock(&self.key) {
            Self::LONGEST_CLOCKED
        } else {
            Self::LONGEST
        };
        self.not_before = tokio::time::Instant::now() + self.pause;
        self.pause = (self.pause * 2).min(longest);
    }

    pub fn due(&self) -> bool {
        tokio::time::Instant::now() >= self.not_before
    }
}

/// A firing with every due step acknowledged. Until its next source time only a
/// death in this Channel can give it work.
pub struct RaidWait {
    pub generation: ScopeOwnershipGeneration,
    pub until_ms: i64,
    pub recheck: tokio::time::Instant,
}

/// Withdrawal, expiry and a world reset change a firing outside this Channel;
/// a waiting firing is driven again after this at the latest.
pub const FIRING_RECHECK: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Clone, Copy)]
pub struct RaidPollClock<'a> {
    pub sampled_at_ms: i64,
    pub read: &'a (dyn Fn() -> Option<i64> + Sync),
}

#[derive(Default)]
pub struct RaidEffectProgress {
    pub seen_dead: BTreeSet<RaidSpawnIdentity>,
    pub source_applied: BTreeMap<[u8; 16], u32>,
    pub closed_bosses: BTreeSet<[u8; 16]>,
    pub source_aborted: BTreeSet<[u8; 16]>,
    pub settled_ends: BTreeSet<[u8; 16]>,
    pub retries: BTreeMap<[u8; 16], RaidRetry>,
    pub waits: BTreeMap<[u8; 16], RaidWait>,
    /// Start times of the last read firings.
    pub fired_at: BTreeMap<[u8; 16], i64>,
    /// Last read firings that run timers finer than the firing read.
    pub clocked: Vec<([u8; 16], crate::content::ProductionKey)>,
    pub feroxa_spectators:
        crate::gameplay_transport::raid_live_world::feroxa_spectators::FeroxaSpectators,
}

impl RaidEffectProgress {
    pub fn source_applied(&self, firing: [u8; 16], ordinal: u32) -> bool {
        self.source_applied
            .get(&firing)
            .is_some_and(|previous| *previous >= ordinal)
    }
    pub fn mark_source_applied(&mut self, firing: [u8; 16], ordinal: u32) {
        self.source_applied.insert(firing, ordinal);
    }

    /// Every step due now is acknowledged. `due` is the next source time, if any.
    pub fn wait(
        &mut self,
        firing: [u8; 16],
        generation: ScopeOwnershipGeneration,
        due: Option<i64>,
    ) {
        self.waits.insert(
            firing,
            RaidWait {
                generation,
                until_ms: due.unwrap_or(i64::MAX),
                recheck: tokio::time::Instant::now() + FIRING_RECHECK,
            },
        );
    }

    /// One page of current firings. The first page of a sweep replaces the rest.
    pub fn read_firings(
        &mut self,
        first: bool,
        page: &crate::durability::raid_runner::RaidFiringPage,
    ) {
        if first {
            self.fired_at.clear();
            self.clocked.clear();
        }
        self.fired_at.extend(page.fired_at_ms.iter().copied());
        self.clocked.extend(
            page.firings
                .iter()
                .filter(|(_, key)| follows_source_clock(key))
                .cloned(),
        );
        if first && page.next.is_none() {
            self.waits
                .retain(|firing, _| self.fired_at.contains_key(firing));
        }
    }

    /// A firing whose timers are finer than the read of the firings.
    pub fn next_clocked(
        &self,
        attempted: &BTreeSet<[u8; 16]>,
    ) -> Option<([u8; 16], crate::content::ProductionKey)> {
        self.clocked
            .iter()
            .find(|(firing, _)| !attempted.contains(firing))
            .cloned()
    }

    #[allow(clippy::result_unit_err)]
    pub fn begin(
        &mut self,
        firing: [u8; 16],
        key: &crate::content::ProductionKey,
    ) -> Result<(), ()> {
        if let Some(retry) = self.retries.get(&firing) {
            return if &retry.key == key { Ok(()) } else { Err(()) };
        }
        if self.retries.len() >= MAX_CANDIDATES {
            return Err(());
        }
        self.retries.insert(
            firing,
            RaidRetry {
                key: key.clone(),
                terminal: None,
                pause: RaidRetry::FIRST,
                not_before: tokio::time::Instant::now(),
            },
        );
        Ok(())
    }

    #[allow(clippy::result_unit_err)]
    pub fn retain_terminal(&mut self, step: &CommittedRaidStep) -> Result<(), ()> {
        let retry = self.retries.get_mut(&step.identity.firing_id).ok_or(())?;
        if let Some(previous) = &retry.terminal {
            if previous.identity == step.identity && previous.action != step.action {
                return Err(());
            }
            if previous.identity.generation == step.identity.generation
                && previous.identity.ordinal > step.identity.ordinal
            {
                return Err(());
            }
        }
        retry.terminal = Some(step.clone());
        Ok(())
    }

    pub fn terminal(&self, firing: [u8; 16]) -> Option<CommittedRaidStep> {
        self.retries.get(&firing)?.terminal.clone()
    }

    pub fn retry_work(&self) -> Vec<([u8; 16], crate::content::ProductionKey)> {
        self.retries
            .iter()
            .map(|(&firing, retry)| (firing, retry.key.clone()))
            .collect()
    }

    pub fn completed_source(&mut self, firing: [u8; 16]) {
        self.source_applied.remove(&firing);
        self.clocked.retain(|(clocked, _)| *clocked != firing);
        self.retries.remove(&firing);
    }
    pub fn completed(&mut self, firing: [u8; 16]) {
        self.seen_dead
            .retain(|identity| identity.firing_id != firing);
        self.closed_bosses.remove(&firing);
        self.source_aborted.remove(&firing);
        self.settled_ends.remove(&firing);
    }

    pub fn acknowledge_step(&mut self, step: &CommittedRaidStep) -> bool {
        match step.action {
            CommittedRaidAction::Complete { cleanup } => {
                self.settled_ends.insert(step.identity.firing_id);
                if cleanup {
                    self.closed_bosses.insert(step.identity.firing_id);
                }
                true
            }
            CommittedRaidAction::Lost => {
                self.settled_ends.insert(step.identity.firing_id);
                true
            }
            _ => false,
        }
    }

    pub fn boss_end_open(&self, firing: [u8; 16]) -> bool {
        !self.closed_bosses.contains(&firing) && !self.source_aborted.contains(&firing)
    }

    pub fn may_compact(
        &self,
        firing: [u8; 16],
        selected: &SelectedRaid,
        statuses: &[RaidCreatureStatus],
    ) -> bool {
        // Partial boss deaths keep their evidence. A source abort also keeps
        // its failed Single receipt while a surviving boss could otherwise
        // trigger cleanup on retry. Ordinary surviving actors are retained by
        // the carrier's compaction itself.
        self.settled_ends.contains(&firing)
            && (selected.boss_entries.is_empty()
                || self.closed_bosses.contains(&firing)
                || !statuses.iter().any(|status| status.boss && status.alive))
    }
}

pub fn next_page_firing(
    pending: &mut VecDeque<([u8; 16], crate::content::ProductionKey)>,
    attempted: &BTreeSet<[u8; 16]>,
    progress: &RaidEffectProgress,
) -> Option<([u8; 16], crate::content::ProductionKey)> {
    while let Some((firing, _)) = pending.front() {
        if attempted.contains(firing) {
            pending.pop_front();
            continue;
        }
        // A full retry set applies backpressure without dropping the next
        // SQL row. The saved page also prevents a repeatedly failing prefix
        // from starving later rows when only part of a page fits this poll.
        if !progress.retries.contains_key(firing) && progress.retries.len() >= MAX_CANDIDATES {
            return None;
        }
        return pending.pop_front();
    }
    None
}

pub fn creature_identity(identity: RaidSpawnIdentity) -> RaidCreatureIdentity {
    RaidCreatureIdentity {
        wave: identity.wave,
        entry: identity.entry,
        index: identity.index,
    }
}

/// The first source time of this firing after `now_ms`. The caller proved that
/// every earlier step is acknowledged.
pub fn next_source_time(
    definition: &oteryn_gameplay_encounter_rules::raid::RaidDefinition,
    fired_at_ms: i64,
    now_ms: i64,
) -> Option<i64> {
    definition
        .announcements
        .iter()
        .map(|announcement| i64::from(announcement.delay_ms))
        .chain(definition.waves.iter().map(|wave| i64::from(wave.delay_ms)))
        .filter_map(|delay| fired_at_ms.checked_add(delay))
        .chain(definition.deadline(fired_at_ms).ok())
        .filter(|due| *due > now_ms)
        .min()
}

pub fn has_unrecorded_death(
    statuses: &[RaidCreatureStatus],
    recorded: &BTreeSet<RaidSpawnIdentity>,
) -> bool {
    statuses.iter().any(|status| {
        matches!(status.outcome, RaidSpawnOutcome::Placed(_))
            && !status.alive
            && !recorded.contains(&status.identity)
    })
}

/// All boss placement requests must have terminal receipts before a boss death
/// can close an encounter. Failed placements never count as a killed boss.
pub fn dead_bosses(
    selected: &SelectedRaid,
    statuses: &[RaidCreatureStatus],
) -> Option<Vec<RaidCreatureIdentity>> {
    let mut dead = Vec::new();
    for &(wave, entry) in &selected.boss_entries {
        let count = selected
            .definition
            .waves
            .get(usize::from(wave))?
            .entries
            .get(usize::from(entry))?
            .count;
        for index in 0..count {
            let status = statuses.iter().find(|status| {
                status.identity.wave == wave
                    && status.identity.entry == entry
                    && status.identity.index == index
                    && status.boss
            })?;
            match status.outcome {
                RaidSpawnOutcome::Placed(_) if status.alive || status.replacement_pending => {
                    return None;
                }
                RaidSpawnOutcome::Placed(_) => dead.push(creature_identity(status.identity)),
                RaidSpawnOutcome::Failed => {}
            }
        }
    }
    (!dead.is_empty()).then_some(dead)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn raid_bundle_digest(&self) -> Option<[u8; 32]> {
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.movement_cells().index()
        else {
            return None;
        };
        Some(index.map().overlay.base().digest())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn apply_raid_step(
        &self,
        step: &CommittedRaidStep,
        selected: Option<&SelectedRaid>,
        seed: [u8; 32],
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<Option<()>, ()> {
        if matches!(
            step.action,
            CommittedRaidAction::Complete { .. } | CommittedRaidAction::Lost
        ) {
            // The ACK may commit even when its result is lost. Retain the
            // exact terminal body before any await, independently of SQL's
            // pending-page filter, until the complete drive reconciles it.
            progress.retain_terminal(step)?;
        }
        let outcomes = match &step.action {
            CommittedRaidAction::Wave { .. } => {
                let Some(outcomes) = self
                    .apply_raid_wave(step, selected.ok_or(())?, seed)
                    .await?
                else {
                    return Ok(None);
                };
                outcomes
            }
            CommittedRaidAction::Announcement { text, .. } => {
                self.broadcast_raid_notice(step).await?;
                use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::siege;
                if siege::gate().is_some_and(|gate| {
                    gate.breach == *text && progress.retries.get(&step.identity.firing_id)
                        .is_some_and(|retry| retry.key.as_str() == gate.raid)
                }) {
                    let (runtime, mut spells) = oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
                    runtime.owner_fence().map_err(|_| ())?;
                    if runtime.binding().scope_generation() != step.identity.generation {
                        return Err(());
                    }
                    spells.siege_access = Some(siege::Access {
                        generation: step.identity.generation,
                        epoch: self.reset_epoch,
                    });
                }
                Vec::new()
            }
            CommittedRaidAction::Complete { cleanup } => {
                if let Some(lair) = selected.and_then(|selected| selected.pale_count_lair) {
                    self.evacuate_pale_count_lair(lair, step.identity).await?;
                }
                let mut runtime = self.runtime.lock().await;
                if runtime.binding().scope_generation() != step.identity.generation {
                    return Err(());
                }
                let stamp = runtime.issue_owner_work().map_err(|_| ())?;
                runtime
                    .finish_raid_run(stamp, step.identity.firing_id, *cleanup)
                    .map_err(|_| ())?;
                Vec::new()
            }
            CommittedRaidAction::Lost => {
                let mut runtime = self.runtime.lock().await;
                if runtime.binding().scope_generation() != step.identity.generation {
                    return Err(());
                }
                let stamp = runtime.issue_owner_work().map_err(|_| ())?;
                runtime
                    .finish_raid_run(stamp, step.identity.firing_id, true)
                    .map_err(|_| ())?;
                Vec::new()
            }
        };
        // An uncertain acknowledgement retains the live owner's receipt. The
        // next poll replays that exact result, not a new spawn or announcement.
        match self
            .root
            .acknowledge_raid_effect(self.holder, step.identity, outcomes, now_ms)
            .await
        {
            Ok(RaidWrite::Applied | RaidWrite::Replayed) => {
                if matches!(step.action, CommittedRaidAction::Announcement { .. }) {
                    self.acknowledge_raid_notice(step.identity)?;
                }
                if matches!(
                    step.action,
                    CommittedRaidAction::Complete { .. } | CommittedRaidAction::Lost
                ) {
                    self.acknowledge_raid_notice_end(step.identity)?;
                }
                Ok(Some(()))
            }
            Ok(RaidWrite::CompareFailed) | Err(_) => Err(()),
        }
    }

    #[allow(clippy::result_unit_err)]
    pub async fn observe_raid_deaths(
        &self,
        identity: RaidStepIdentity,
        selected: &SelectedRaid,
        progress: &mut RaidEffectProgress,
        seed: [u8; 32],
        now_ms: i64,
    ) -> Result<(), ()> {
        // Actual machine step callbacks already parked their native slots.
        // Resolve only after this wave's successful placement ACK, before death observation.
        progress.seen_dead.extend(
            self.extract_cake_machine_subjects(identity.firing_id)
                .await?,
        );
        let statuses = {
            let mut runtime = self.runtime.lock().await;
            if runtime.binding().scope_generation() != identity.generation {
                return Err(());
            }
            if let Some(map) = self.bundle_map() {
                advance_feroxa_forms(&mut runtime, identity.firing_id, seed, map);
            }
            // Crystal 9f5a72c creaturescripts/quests/grimvale/feroxa.lua:
            // create Feroxa2 at <=50k, then remove the first body. Keep the
            // admitted raid identity alive across the physical actor handoff.
            if selected.definition.waves.iter().any(|wave| {
                wave.entries
                    .iter()
                    .any(|entry| entry.creature.as_str() == FEROXA_FORMS.feroxa)
            }) {
                for status in runtime.raid_creatures(identity.firing_id).map_err(|_| ())? {
                    let RaidSpawnOutcome::Placed(actor) = status.outcome else {
                        continue;
                    };
                    if !status.alive || !status.boss {
                        continue;
                    }
                    let Ok(snapshot) = runtime.companion_snapshot(actor) else {
                        continue;
                    };
                    if snapshot.state.policy.definition_key != FEROXA_FORMS.feroxa
                        || snapshot.maximum_health != FEROXA_FORMS.first_health
                        || snapshot.health > FEROXA_FORMS.second_health
                    {
                        continue;
                    }
                    let Ok(policy) = runtime.companion_policy(FEROXA_FORMS.feroxa2) else {
                        continue;
                    };
                    let Ok(next) =
                        oteryn_gameplay_entities::carrier::NativeRaidSpawnSpec::qualified(
                            FEROXA_FORMS.feroxa2,
                            &policy.definition_revision,
                            runtime.content_pin().server_artifact_digest(),
                            true,
                        )
                    else {
                        continue;
                    };
                    let Ok(stamp) = runtime.issue_owner_work() else {
                        continue;
                    };
                    // Capacity/reservation refusals leave the old body intact;
                    // they cannot obstruct the existing lifetime cleanup path.
                    let _ = runtime.replace_raid_body(stamp, status.identity, &snapshot, &next);
                }
            }
            runtime.raid_creatures(identity.firing_id).map_err(|_| ())?
        };
        let newly_dead = statuses
            .iter()
            .filter(|status| {
                matches!(status.outcome, RaidSpawnOutcome::Placed(_))
                    && !status.alive
                    && !status.replacement_pending
                    && !progress.seen_dead.contains(&status.identity)
            })
            .map(|status| status.identity)
            .collect::<Vec<_>>();
        if !newly_dead.is_empty() {
            let outcomes = newly_dead.iter().copied().map(creature_identity).collect();
            match self
                .root
                .record_raid_creature_deaths(self.holder, identity, outcomes)
                .await
            {
                Ok(RaidWrite::Applied | RaidWrite::Replayed) => {
                    progress.seen_dead.extend(newly_dead)
                }
                Ok(RaidWrite::CompareFailed) | Err(_) => return Err(()),
            }
        }
        // The lair remains open for its announced window even if the boss dies.
        if selected.pale_count_lair.is_none()
            && progress.boss_end_open(identity.firing_id)
            && let Some(bosses) = dead_bosses(selected, &statuses)
            && let Some(step) = self
                .root
                .finish_raid_after_boss_death(self.holder, identity, bosses, now_ms)
                .await
                .map_err(|_| ())?
        {
            self.apply_raid_step(&step, Some(selected), seed, now_ms, progress)
                .await?;
            if matches!(step.action, CommittedRaidAction::Complete { cleanup: true }) {
                progress.closed_bosses.insert(identity.firing_id);
                progress.settled_ends.insert(identity.firing_id);
            }
        }
        Ok(())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn compact_settled_raid(
        &self,
        identity: RaidStepIdentity,
        recorded: Option<&BTreeSet<RaidSpawnIdentity>>,
    ) -> Result<Option<bool>, ()> {
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().scope_generation() != identity.generation {
            return Err(());
        }
        // Death can race the earlier SQL observation. Keep any new death
        // receipt until the next poll records it; this check and compaction
        // share the same runtime lock. An ACKed LOST already retired all rows.
        if let Some(recorded) = recorded
            && has_unrecorded_death(
                &runtime.raid_creatures(identity.firing_id).map_err(|_| ())?,
                recorded,
            )
        {
            return Ok(None);
        }
        let stamp = runtime.issue_owner_work().map_err(|_| ())?;
        runtime
            .acknowledge_raid_run_end(stamp, identity.firing_id)
            .map_err(|_| ())?;
        let survivors = runtime
            .raid_creatures(identity.firing_id)
            .map_err(|_| ())?
            .iter()
            .any(|status| status.alive);
        Ok(Some(survivors))
    }

    #[allow(clippy::result_unit_err)]
    pub async fn abort_failed_single(
        &self,
        identity: RaidStepIdentity,
        selected: &SelectedRaid,
        progress: &mut RaidEffectProgress,
        seed: [u8; 32],
        now_ms: i64,
    ) -> Result<bool, ()> {
        let failed = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().scope_generation() != identity.generation {
                return Err(());
            }
            runtime
                .raid_creatures(identity.firing_id)
                .map_err(|_| ())?
                .into_iter()
                .filter(|status| {
                    status.outcome == RaidSpawnOutcome::Failed
                        && selected
                            .spawn_modes
                            .get(&(status.identity.wave, status.identity.entry))
                            == Some(&CatalogueSpawnMode::Single)
                })
                .map(|status| creature_identity(status.identity))
                .collect::<Vec<_>>()
        };
        if failed.is_empty() {
            return Ok(false);
        }
        let Some(step) = self
            .root
            .finish_raid_after_failed_single(self.holder, identity, failed, now_ms)
            .await
            .map_err(|_| ())?
        else {
            return Ok(false);
        };
        self.apply_raid_step(&step, Some(selected), seed, now_ms, progress)
            .await?;
        // The donor stops the sequence without removing earlier actors. Boss
        // death after this source abort must not append a different end policy.
        progress.source_aborted.insert(identity.firing_id);
        progress.settled_ends.insert(identity.firing_id);
        Ok(true)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn apply_current_raid_step(
        &self,
        step: &CommittedRaidStep,
        selected: &SelectedRaid,
        progress: &mut RaidEffectProgress,
        seed: [u8; 32],
        now_ms: i64,
    ) -> Result<Option<bool>, ()> {
        if self
            .apply_raid_step(step, Some(selected), seed, now_ms, progress)
            .await?
            .is_none()
        {
            return Ok(None);
        }
        if step.identity.ordinal == 0
            && matches!(step.action, CommittedRaidAction::Announcement { .. })
            && let Some(lair) = selected.pale_count_lair
        {
            self.project_pale_count_access(lair, step.identity, now_ms)
                .await?;
        }
        let terminal = progress.acknowledge_step(step);
        if matches!(
            step.action,
            CommittedRaidAction::Wave { .. } | CommittedRaidAction::Complete { cleanup: false }
        ) && self
            .abort_failed_single(step.identity, selected, progress, seed, now_ms)
            .await?
        {
            return Ok(Some(true));
        }
        // The final wave's placement ACK is the running projection. Leave it
        // queryable for a poll before a due completion closes the channel run.
        Ok(Some(
            terminal
                || matches!(
                    step.action,
                    CommittedRaidAction::Wave {
                        boss_step: true,
                        ..
                    }
                ),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::result_unit_err)]
    pub async fn drive_raid_firing(
        &self,
        firing: [u8; 16],
        key: &crate::content::ProductionKey,
        catalogue: &RaidCatalogue,
        seed: [u8; 32],
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        self.drive_raid_firing_with_clock(
            firing,
            key,
            catalogue,
            seed,
            RaidPollClock {
                sampled_at_ms: now_ms,
                read: &|| Some(now_ms),
            },
            progress,
        )
        .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn drive_raid_firing_with_clock(
        &self,
        firing: [u8; 16],
        key: &crate::content::ProductionKey,
        catalogue: &RaidCatalogue,
        seed: [u8; 32],
        clock: RaidPollClock<'_>,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        self.root
            .with_background_operation(async {
                progress.begin(firing, key)?;
                progress.waits.remove(&firing);
                let result = self
                    .drive_retained_raid_firing(firing, key, catalogue, seed, clock, progress)
                    .await;
                if result.is_ok() {
                    progress.retries.remove(&firing);
                } else if let Some(retry) = progress.retries.get_mut(&firing) {
                    retry.refused(self.root.background_holder_ready());
                }
                result
            })
            .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn drive_retained_raid_firing(
        &self,
        firing: [u8; 16],
        key: &crate::content::ProductionKey,
        catalogue: &RaidCatalogue,
        seed: [u8; 32],
        RaidPollClock {
            sampled_at_ms: mut now_ms,
            read,
        }: RaidPollClock<'_>,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        let generation: ScopeOwnershipGeneration = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            runtime.binding().scope_generation()
        };
        if let Some(step) = self
            .root
            .claim_lost_raid_run(self.holder, firing, self.channel_id, generation, now_ms)
            .await
            .map_err(|_| ())?
        {
            if let Some(lair) = catalogue.get(key).and_then(|raid| raid.pale_count_lair) {
                self.evacuate_pale_count_lair(lair, step.identity).await?;
            }
            self.apply_raid_step(&step, None, seed, now_ms, progress)
                .await?;
            self.compact_settled_raid(step.identity, None).await?;
            progress.completed(firing);
            return Ok(());
        }
        if let Some(terminal) = progress.terminal(firing)
            && terminal.action == CommittedRaidAction::Lost
        {
            // A lost run may no longer exist in the admitted catalogue or in
            // SQL's pending page after an uncertain terminal ACK.
            self.apply_raid_step(&terminal, None, seed, now_ms, progress)
                .await?;
            self.compact_settled_raid(terminal.identity, None).await?;
            progress.completed(firing);
            return Ok(());
        }
        if let Some(raid) =
            oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid::from_key(
                key.as_str(),
            )
        {
            return self
                .drive_claustrophobic_raid(firing, raid, now_ms, progress)
                .await;
        }
        let raid = catalogue.get(key).filter(|raid| raid.active).ok_or(())?;
        let selected = raid.select(seed, firing).map_err(|_| ())?;
        let identity = RaidStepIdentity {
            firing_id: firing,
            channel: self.channel_id,
            generation,
            ordinal: 0,
        };
        if let Some(lair) = selected.pale_count_lair {
            self.project_pale_count_access(lair, identity, now_ms)
                .await?;
        }
        if key.as_str() == "raid:edron.feroxa" {
            self.apply_feroxa_map_clock(firing, now_ms).await?;
            self.apply_feroxa_spectators(firing, now_ms, &mut progress.feroxa_spectators)
                .await?;
        }
        if let Some(terminal) = progress.terminal(firing) {
            self.apply_current_raid_step(&terminal, &selected, progress, seed, now_ms)
                .await?;
        }
        let mut settled = false;
        // Drain every action already due in order. A one-action-per-second loop
        // would stretch a source wave with multiple events beyond its source delay.
        for _ in 0..MAX_WAVES + MAX_ANNOUNCEMENTS + 2 {
            // Resolve a prior physical effect before inspecting its deaths. A
            // boss may have died while its placement ACK was uncertain. This
            // fenced read never commits a new action or advances the cursor.
            if let Some(pending) = self
                .root
                .pending_raid_effect(self.holder, firing, self.channel_id, generation)
                .await
                .map_err(|_| ())?
            {
                let Some(terminal) = self
                    .apply_current_raid_step(&pending, &selected, progress, seed, now_ms)
                    .await?
                else {
                    return Ok(());
                };
                if terminal {
                    break;
                }
            } else if self
                .abort_failed_single(identity, &selected, progress, seed, now_ms)
                .await?
            {
                // Includes the replay of an ACKed source abort after the
                // previous future was cancelled before storing local progress.
                break;
            }
            // Every represented placement is now ACKed. Observe an earlier
            // boss death before committing any newly due announcement or wave,
            // even when a delayed poll crosses several source event times.
            self.observe_raid_deaths(identity, &selected, progress, seed, now_ms)
                .await?;
            if !progress.boss_end_open(firing) {
                settled = true;
                break;
            }
            let Some(step) = self
                .root
                .advance_raid_run_with_clock(
                    self.holder,
                    firing,
                    self.channel_id,
                    generation,
                    selected.definition.clone(),
                    || {
                        // Use the transaction's sample for its ACK and the rest
                        // of this drive, including another step in the same poll.
                        now_ms = now_ms.max(read()?);
                        Some(now_ms)
                    },
                )
                .await
                .map_err(|_| ())?
            else {
                settled = true;
                break;
            };
            let Some(terminal) = self
                .apply_current_raid_step(&step, &selected, progress, seed, now_ms)
                .await?
            else {
                return Ok(());
            };
            if terminal {
                break;
            }
        }
        // A live actor may die before its wave acknowledgement succeeds.
        // Record death only after that placement has a durable receipt.
        self.observe_raid_deaths(identity, &selected, progress, seed, now_ms)
            .await?;
        // Retain partial boss-death evidence until all boss requests end. A
        // compacted dead receipt must never hide an unrecorded death or prevent
        // the last boss from closing a persistent encounter.
        let statuses = self
            .runtime
            .lock()
            .await
            .raid_creatures(firing)
            .map_err(|_| ())?;
        if progress.may_compact(firing, &selected, &statuses)
            && let Some(survivors) = self
                .compact_settled_raid(identity, Some(&progress.seen_dead))
                .await?
        {
            progress
                .seen_dead
                .retain(|identity| identity.firing_id != firing);
            if !survivors {
                progress.completed(firing);
            }
        }
        // A resumed owner may see an already acknowledged breach. Derive the
        // same access from the retained firing and its selected announcement.
        if let Some(&start) = progress.fired_at.get(&firing) {
            self.open_breached_gate(key, &selected, generation, start, now_ms)
                .await?;
        }
        // Feroxa's map and the Pale Count's lair project their own clocks on
        // every drive. Every other firing sleeps until its next source time.
        if settled
            && !follows_source_clock(key)
            && selected.pale_count_lair.is_none()
            && let Some(&fired_at_ms) = progress.fired_at.get(&firing)
        {
            let due = next_source_time(&selected.definition, fired_at_ms, now_ms);
            progress.wait(firing, generation, due);
        }
        Ok(())
    }

    /// Opens the siege gate once the firing's own breach announcement is due.
    async fn open_breached_gate(
        &self,
        key: &crate::content::ProductionKey,
        selected: &SelectedRaid,
        generation: crate::foundation::ScopeOwnershipGeneration,
        fired_at_ms: i64,
        now_ms: i64,
    ) -> Result<(), ()> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::siege;
        let breached = siege::gate().is_some_and(|gate| {
            key.as_str() == gate.raid
                && selected.definition.announcements.iter().any(|notice| {
                    notice.text == gate.breach
                        && fired_at_ms
                            .checked_add(i64::from(notice.delay_ms))
                            .is_some_and(|due| now_ms >= due)
                })
        });
        if !breached {
            return Ok(());
        }
        let (runtime, mut spells) = oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
        runtime.owner_fence().map_err(|_| ())?;
        if runtime.binding().scope_generation() != generation {
            return Err(());
        }
        spells.siege_access = Some(siege::Access {
            generation,
            epoch: self.reset_epoch,
        });
        Ok(())
    }

    /// The breach lasts until the World resets, also when its raid has settled and the
    /// node restarted. A settled firing leaves the due page, so read it once per owner.
    #[allow(clippy::result_unit_err)]
    pub async fn restore_siege_gate(
        &self,
        catalogue: &RaidCatalogue,
        seed: [u8; 32],
        now_ms: i64,
    ) -> Result<(), ()> {
        use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::siege;
        let Some(gate) = siege::gate() else {
            return Ok(());
        };
        let key = crate::content::ProductionKey::new(&gate.raid).map_err(|_| ())?;
        let Some(raid) = catalogue.get(&key).filter(|raid| raid.active) else {
            return Ok(());
        };
        let generation = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| ())?;
            runtime.binding().scope_generation()
        };
        let Some((firing, fired_at_ms)) = self
            .root
            .settled_raid_firing(self.channel_id, &gate.raid)
            .await
            .map_err(|_| ())?
        else {
            return Ok(());
        };
        let selected = raid.select(seed, firing).map_err(|_| ())?;
        self.open_breached_gate(&key, &selected, generation, fired_at_ms, now_ms)
            .await
    }

    /// Whether this firing has nothing to do now, decided from memory only.
    pub async fn raid_firing_waits(
        &self,
        firing: [u8; 16],
        now_ms: i64,
        progress: &RaidEffectProgress,
    ) -> bool {
        let Some(wait) = progress.waits.get(&firing) else {
            return false;
        };
        if !oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::enabled()
            || now_ms >= wait.until_ms
            || tokio::time::Instant::now() >= wait.recheck
        {
            return false;
        }
        let runtime = self.runtime.lock().await;
        runtime
            .owner_fence()
            .is_ok_and(|_| runtime.binding().scope_generation() == wait.generation)
            && runtime.raid_creatures(firing).is_ok_and(|statuses| {
                !has_unrecorded_death(&statuses, &progress.seen_dead)
                    // A reserved body waits for the extraction machine.
                    && !statuses.iter().any(|status| {
                        matches!(status.outcome, RaidSpawnOutcome::Placed(actor)
                            if runtime.actor_spell_reserved(actor))
                    })
            })
    }

    /// Polled beside the existing world respawn owner for the node's lifetime.
    pub async fn run_raid_effects(&self, shutdown: &CancellationToken) -> RespawnExit {
        self.run_raid_effects_with_clock(shutdown, &|| {
            crate::world_clock::now_utc_ms().and_then(|now| i64::try_from(now).ok())
        })
        .await
    }

    pub async fn run_raid_effects_with_clock(
        &self,
        shutdown: &CancellationToken,
        clock: &(dyn Fn() -> Option<i64> + Sync),
    ) -> RespawnExit {
        let Some(seed) = self.raid_bundle_digest() else {
            shutdown.cancelled().await;
            return RespawnExit::Shutdown;
        };
        let catalogue = match RaidCatalogue::embedded() {
            Ok(catalogue) => catalogue,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "raid_catalogue_refused error={error}"
                ));
                return RespawnExit::StaleOwner;
            }
        };
        let mut discovery = FiringDiscovery::new();
        let mut pause = RoundPause::new();
        let mut pending_page = VecDeque::new();
        let mut progress = RaidEffectProgress::default();
        let mut gate_restored = false;
        loop {
            let mut refused = false;
            let mut source_clock = false;
            if self.runtime.lock().await.owner_fence().is_err() {
                return RespawnExit::StaleOwner;
            }
            if let Some(now_ms) = clock() {
                let mut retries = VecDeque::from(progress.retry_work());
                // A refused firing keeps its pause, also when the page has it.
                let mut attempted = progress
                    .retries
                    .iter()
                    .filter(|(_, retry)| !retry.due())
                    .map(|(&firing, _)| firing)
                    .collect::<BTreeSet<_>>();
                retries.retain(|(firing, _)| !attempted.contains(firing));
                for unit in 0..MAX_CANDIDATES {
                    // Publication, discovery of one page and its first firing share
                    // one bounded grant. Later firings arbitrate independently.
                    let worked = self
                        .root
                        .with_background_operation(async {
                            if unit == 0 {
                                if self.publish_raid_activity(now_ms).await.is_err() {
                                    refused = true;
                                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event("raid_activity_projection_retry");
                                }
                                if !gate_restored {
                                    gate_restored = self
                                        .restore_siege_gate(&catalogue, seed, now_ms)
                                        .await
                                        .is_ok();
                                    refused |= !gate_restored;
                                }
                                if pending_page.is_empty()
                                    && progress.retries.len() < MAX_CANDIDATES
                                    && discovery.due()
                                {
                                    match self
                                        .root
                                        .page_raid_firings(self.channel_id, discovery.cursor)
                                        .await
                                    {
                                        Ok(page) => {
                                            progress
                                                .read_firings(discovery.cursor.is_none(), &page);
                                            discovery.read(page.next);
                                            pending_page.extend(page.firings);
                                        }
                                        Err(error) => {
                                            refused = true;
                                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                                                "raid_effect_read_retry reason={error}"
                                            ));
                                        }
                                    }
                                }
                            }
                            let work = retries
                                .pop_front()
                                .or_else(|| {
                                    next_page_firing(&mut pending_page, &attempted, &progress)
                                })
                                .or_else(|| progress.next_clocked(&attempted));
                            let Some((firing, key)) = work else {
                                return Ok(false);
                            };
                            if !attempted.insert(firing) {
                                return Ok(true);
                            }
                            if self.raid_firing_waits(firing, now_ms, &progress).await {
                                source_clock |= follows_source_clock(&key);
                                return Ok(true);
                            }
                            let Some(result) = oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::stopping_first(
                                self.drive_raid_firing_with_clock(
                                    firing,
                                    &key,
                                    &catalogue,
                                    seed,
                                    RaidPollClock {
                                        sampled_at_ms: now_ms,
                                        read: clock,
                                    },
                                    &mut progress,
                                ),
                                shutdown,
                            )
                            .await
                            else {
                                return Err(RespawnExit::Shutdown);
                            };
                            if result.is_err() {
                                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                                    "raid_effect_retry key={}",
                                    key.as_str()
                                ));
                            } else {
                                source_clock |= follows_source_clock(&key);
                            }
                            Ok(true)
                        })
                        .await;
                    match worked {
                        Ok(true) => {}
                        Ok(false) => break,
                        Err(exit) => return exit,
                    }
                }
            }
            if oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::stopping_first(
                tokio::time::sleep(
                    pause.after(refused || !progress.retries.is_empty(), source_clock),
                ),
                shutdown,
            )
            .await
            .is_none()
            {
                return RespawnExit::Shutdown;
            }
        }
    }
}

/// The pause between two rounds of the effect loop. A refused round met a busy holder and its
/// retries are several passes each, so it comes back later every time until one succeeds.
pub struct RoundPause(pub std::time::Duration);

impl RoundPause {
    pub const SHORT: std::time::Duration = std::time::Duration::from_millis(100);
    pub const LONG: std::time::Duration = std::time::Duration::from_millis(500);

    pub fn new() -> Self {
        Self(Self::SHORT)
    }

    /// `source_clock`: a raid with timers finer than one second ran in this round.
    pub fn after(&mut self, refused: bool, source_clock: bool) -> std::time::Duration {
        if !refused {
            self.0 = Self::SHORT;
            return Self::SHORT;
        }
        let pause = self.0;
        self.0 = (pause * 2).min(Self::LONG);
        if source_clock { Self::SHORT } else { pause }
    }
}

/// Source raid events are at least one second apart (`RAID_MINTICKS`), and one
/// drive drains every step already due.
pub const FIRING_DISCOVERY_PERIOD: std::time::Duration = std::time::Duration::from_secs(1);

/// When the effect loop reads its firings again. Each read is a durable pass and
/// each firing it returns costs several more, so a World with nothing due must
/// not repeat them on every round of the loop.
pub struct FiringDiscovery {
    pub cursor: Option<RaidFiringCursor>,
    pub due_at: tokio::time::Instant,
}

impl FiringDiscovery {
    pub fn new() -> Self {
        Self {
            cursor: None,
            due_at: tokio::time::Instant::now(),
        }
    }

    pub fn due(&self) -> bool {
        tokio::time::Instant::now() >= self.due_at
    }

    /// A page was read. More rows follow at once; the last page ends the turn. A
    /// failed read never gets here and stays due.
    pub fn read(&mut self, next: Option<RaidFiringCursor>) {
        self.cursor = next;
        if next.is_none() {
            self.due_at = tokio::time::Instant::now() + FIRING_DISCOVERY_PERIOD;
        }
    }
}

/// These raids also run map, spectator or cue timers finer than one second.
pub fn follows_source_clock(key: &crate::content::ProductionKey) -> bool {
    key.as_str() == "raid:edron.feroxa"
        || oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Raid::from_key(
            key.as_str(),
        )
        .is_some()
}

/// Source CreatureEvents preserve the firing while creating fresh full-health bodies.
pub fn advance_feroxa_forms(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    firing: [u8; 16],
    seed: [u8; 32],
    map: &crate::map::boot::BundleMap,
) {
    let Ok(statuses) = runtime.raid_creatures(firing) else {
        return;
    };
    for status in statuses {
        if !status.boss {
            continue;
        }
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            continue;
        };
        let Ok(body) = runtime.companion_snapshot_including_dead(actor) else {
            continue;
        };
        let key = body.state.policy.definition_key.as_str();
        let next = match (key, body.maximum_health, body.health) {
            (form, maximum, health)
                if form == FEROXA_FORMS.feroxa
                    && maximum == FEROXA_FORMS.first_health
                    && (1..=FEROXA_FORMS.second_health).contains(&health) =>
            {
                FEROXA_FORMS.feroxa2
            }
            (form, maximum, health)
                if form == FEROXA_FORMS.feroxa2
                    && maximum == FEROXA_FORMS.second_health
                    && (1..=FEROXA_FORMS.second_threshold).contains(&health) =>
            {
                match oteryn_gameplay_encounter_rules::raid::RaidRandom::new(seed, firing)
                    .feroxa_form()
                {
                    Ok(3) => FEROXA_FORMS.feroxa3,
                    Ok(4) => FEROXA_FORMS.feroxa4,
                    _ => continue,
                }
            }
            (form, maximum, 0)
                if maximum == FEROXA_FORMS.intermediate_health
                    && [FEROXA_FORMS.feroxa3, FEROXA_FORMS.feroxa4].contains(&form) =>
            {
                FEROXA_FORMS.feroxa5
            }
            _ => continue,
        };
        if continue_feroxa_body(runtime, status.identity, &body, next)
            && body.health > 0
            && !runtime.contains_live_creature(actor)
            && map.overlay.runtime_scope() == runtime.binding().runtime_scope()
        {
            // Crystal 9f5a72c creaturescripts_feroxa_transform.lua:8,16:
            // both live handoffs emit CONST_ME_POFF (qualified effect3).
            // Pending replacement and the death callback emit no duplicate cue.
            if let (Ok(x), Ok(y), Some(floor)) = (
                u16::try_from(body.position.x),
                u16::try_from(body.position.y),
                i8::try_from(body.position.floor)
                    .ok()
                    .and_then(i8::checked_neg),
            ) {
                map.facts.emit_movement_effect(
                    crate::map::overlay::TilePos { x, y, floor },
                    FEROXA_FORMS.poff,
                );
            }
        }
    }
}

/// Runs before the ordinary corpse/reward projection can retire an intermediate body.
/// Its physical statistics have already been captured; both source forms have zero XP.
pub fn continue_feroxa_death(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
) -> bool {
    let Ok(body) = runtime.companion_snapshot_including_dead(actor) else {
        return false;
    };
    if body.health != 0
        || body.maximum_health != FEROXA_FORMS.intermediate_health
        || ![FEROXA_FORMS.feroxa3, FEROXA_FORMS.feroxa4]
            .contains(&body.state.policy.definition_key.as_str())
    {
        return false;
    }
    let Ok(Some(identity)) = runtime.raid_identity_for_actor_including_dead(actor) else {
        return false;
    };
    continue_feroxa_body(runtime, identity, &body, FEROXA_FORMS.feroxa5)
}

pub fn continue_feroxa_body(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    identity: RaidSpawnIdentity,
    body: &oteryn_gameplay_entities::CompanionSnapshot,
    key: &str,
) -> bool {
    let revision = runtime.companion_policy(key).map_or_else(
        |_| body.state.policy.definition_revision.clone(),
        |policy| policy.definition_revision.clone(),
    );
    let Ok(next) = oteryn_gameplay_entities::carrier::NativeRaidSpawnSpec::qualified(
        key,
        &revision,
        runtime.content_pin().server_artifact_digest(),
        true,
    ) else {
        return false;
    };
    let Ok(stamp) = runtime.issue_owner_work() else {
        return false;
    };
    let result = if body.health == 0 {
        runtime.replace_dead_raid_body(stamp, identity, body, &next)
    } else {
        runtime.replace_raid_body(stamp, identity, body, &next)
    };
    result.is_ok()
        || runtime
            .raid_creatures(identity.firing_id)
            .is_ok_and(|statuses| {
                statuses
                    .iter()
                    .any(|status| status.identity == identity && status.replacement_pending)
            })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeroxaForms<'a> {
    pub feroxa: &'a str,
    pub feroxa2: &'a str,
    pub feroxa3: &'a str,
    pub feroxa4: &'a str,
    pub feroxa5: &'a str,
    pub first_health: i64,
    pub second_health: i64,
    pub second_threshold: i64,
    pub intermediate_health: i64,
    pub poff: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static FEROXA_FORMS: std::sync::LazyLock<FeroxaForms<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/encounters/raids/feroxa-forms.json"
        ))
        .expect("invalid feroxa-forms content")
    });

#[test]
pub fn loads_feroxa_forms() {
    assert!(FEROXA_FORMS.second_threshold < FEROXA_FORMS.second_health);
}
