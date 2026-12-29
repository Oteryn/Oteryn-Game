//! Composition of the existing schedule planner with current node, World reset,
//! admission and channel-target facts. It creates no actors or protocol messages.
use super::{
    CalendarRaidCadence, CalendarRaidScheduleCandidate, LuaRaidScheduleCandidate, ProductionKey,
    WorldId,
    pass::{LuaSelection, RaidPass},
};
use crate::durability::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use crate::durability::db::pass_locks::{PassKey, PassKeys};
use crate::durability::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use crate::durability::runtime_scope_assignment::{
    NodeIncarnationProof, prove_current_incarnation,
};
use crate::durability::world_event::changes::timed_hatch;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use oteryn_gameplay_encounter_rules::raid::{
    CalendarDay, FiringState, MAX_CANDIDATES, RaidAction, RaidDefeatGate, RaidDefinition,
    RaidPolicy,
};
use oteryn_gameplay_world_change::owner::timed_hatch as hatch_policy;
use sqlx::Row;
use std::collections::BTreeSet;
use std::time::Instant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleGates {
    widow_raid: &'static str,
    widow_creature: &'static str,
    cake_raid: &'static str,
    cake_minute: u16,
    bewitched_raid: &'static str,
}

// Invalid embedded data must never produce partial rules.
#[allow(clippy::expect_used)]
static SCHEDULE_GATES: std::sync::LazyLock<ScheduleGates> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/raids/schedule-gates.json"
    ))
    .expect("invalid encounters/raids/schedule-gates")
});

#[test]
fn schedule_gates_loads() {
    assert!(
        SCHEDULE_GATES.cake_minute < 60
            && SCHEDULE_GATES
                .widow_creature
                .starts_with("oteryn:creature.")
    );
}

#[derive(Debug, Clone)]
pub struct RaidScheduleCandidate {
    pub key: ProductionKey,
    pub definition: RaidDefinition,
    pub eligible: bool,
    pub calendar: Option<CalendarDay>,
    pub firing_id: [u8; 16],
    /// Crystal raids.cpp:134 compares this margin with the preceding global
    /// raid's end, independently of this raid's own minimum firing gap.
    pub global_margin_ms: u32,
    /// Modern Lua has an independent per-raid gate and persisted adaptive chance.
    pub lua: Option<LuaRaidScheduleCandidate>,
    pub calendar_window: Option<CalendarRaidScheduleCandidate>,
    pub defeat_gate: Option<RaidDefeatGate>,
}

#[derive(Debug, Clone)]
pub struct RaidSchedulerCheck {
    pub world: WorldId,
    pub channel: ChannelId,
    pub generation: ScopeOwnershipGeneration,
    pub reset_epoch: u64,
    pub now_ms: i64,
    pub bundle_digest: [u8; 32],
    /// Source order is significant for the legacy global first-winner check.
    pub candidates: Vec<RaidScheduleCandidate>,
}

#[derive(Debug, Clone, Default)]
pub struct RaidSchedulerOutcome {
    pub firings: Vec<([u8; 16], ProductionKey)>,
    /// An early legacy check must preserve the next already-armed durable slot.
    pub next_legacy_check_at_ms: Option<i64>,
    /// Only a due Lua predicate awaiting a fresh current-Channel projection.
    /// The caller may retry promptly without changing the source check cadence.
    pub retry_activity: bool,
}

/// A pass that lost its work to a time limit, wherever in the pass that limit was hit.
fn ran_out_of_time(error: &DurabilityError) -> bool {
    matches!(
        error,
        DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::CommitTransactionTimeout
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)
    )
}

#[cfg(test)]
#[test]
fn a_pass_lost_at_commit_counts_as_out_of_time() {
    assert!(ran_out_of_time(&DurabilityError::CommitOutcomeUnknown));
    assert!(ran_out_of_time(&DurabilityError::RootPassDeadlineExceeded));
    assert!(!ran_out_of_time(&DurabilityError::InvalidStoredState));
}

impl DurabilityRoot {
    pub async fn check_raid_schedules(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: RaidSchedulerCheck,
    ) -> Result<RaidSchedulerOutcome, DurabilityError> {
        if request.now_ms < 0 || request.candidates.len() > MAX_CANDIDATES {
            return Err(DurabilityError::InvalidStoredState);
        }
        let mut keys = BTreeSet::new();
        for candidate in &request.candidates {
            candidate
                .definition
                .validate()
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if !keys.insert(candidate.key.as_str())
                || (candidate.defeat_gate.is_some()
                    && (!matches!(candidate.definition.policy, RaidPolicy::Random { .. })
                        || candidate.calendar.is_some()
                        || candidate.key.as_str() == super::FEROXA_KEY))
                || (candidate.lua.is_some() && candidate.calendar_window.is_some())
                || ((candidate.lua.is_some() || candidate.calendar_window.is_some())
                    != (candidate.definition.policy == RaidPolicy::SourceScheduled))
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            if let Some(calendar) = &candidate.calendar_window {
                calendar
                    .window
                    .validate()
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                if matches!(
                    calendar.cadence,
                    CalendarRaidCadence::Interval { interval_ms: 0, .. }
                        | CalendarRaidCadence::SaveInterval { interval_ms: 0 }
                ) {
                    return Err(DurabilityError::InvalidStoredState);
                }
            }
        }
        drop(keys);
        let schedule_gates = &*SCHEDULE_GATES;
        let requirements = crate::durability::world_event::changes::raid_requirements()?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        // Admission is scheduled work, so a client's FIFO ticket must not
        // exclude it from the holder's bounded background turns.
        let candidates = request.candidates.len();
        let started = Instant::now();
        // The raid-world lock below orders the checks of the World's Channels, and the raid
        // runner's passes take the World lock, so this pass locks its own Channel only.
        let scope = PassKey::scope(RuntimeScopeRefV1::channel(request.world, request.channel));
        let pass = self
            .issue_overdue_background_semantic_pass()
            .await?
            .of_owners(PassKeys::new([scope]));
        let outcome = pass.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if !prove_current_incarnation(&mut tx, &node).await? {
                commit_semantic_transaction(tx, deadline).await?;
                return Ok(RaidSchedulerOutcome::default());
            }
            let reset_current: bool = sqlx::query_scalar("SELECT game_world_reset_map_epoch_current(encode($1,'hex')::uuid,$2::text::numeric)")
                .bind(request.world.as_bytes().as_slice()).bind(request.reset_epoch.to_string())
                .fetch_one(&mut *tx).await?;
            let active = sqlx::query("SELECT a.reset_epoch::text,e.target_digest FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid")
                .bind(request.world.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let active_matches = active.as_ref().is_some_and(|row| {
                row.try_get::<String, _>("reset_epoch").ok().as_deref() == Some(&request.reset_epoch.to_string())
                    && row.try_get::<Vec<u8>, _>("target_digest").ok().as_deref() == Some(request.bundle_digest.as_slice())
            });
            let fact = node.fact();
            let generation: Option<String> = sqlx::query_scalar("SELECT a.ownership_generation::text FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g USING(scope_key) WHERE a.world_id=encode($1,'hex')::uuid AND a.channel_id=encode($2,'hex')::uuid AND a.scope_kind=1 AND a.state=1 AND a.holder_node_id=encode($3,'hex')::uuid AND a.holder_registration_revision=$4::text::numeric AND g.ready AND g.ownership_generation=a.ownership_generation FOR SHARE OF a,g")
                .bind(request.world.as_bytes().as_slice()).bind(request.channel.as_bytes().as_slice())
                .bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string())
                .fetch_optional(&mut *tx).await?;
            if !reset_current || !active_matches || generation.as_deref() != Some(&request.generation.get().to_string()) {
                commit_semantic_transaction(tx, deadline).await?;
                return Ok(RaidSchedulerOutcome::default());
            }
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:raid-world:' || encode($1,'hex'),0))")
                .bind(request.world.as_bytes().as_slice()).execute(&mut *tx).await?;
            // Crystal data-global/scripts/lib/a_piece_of_cake_config.lua:388-405 phase gate is preceded
            // by the current durable event phase/timer settlement under this
            // same fenced world lock; no detached worker advances the event.
            crate::durability::cake_event::settle_current_world(&mut tx, request.world, request.reset_epoch).await?;
            // Retire previous-epoch firings before checking a new admitted epoch.
            // Their channel effects become LOST cleanup on the normal runner path.
            sqlx::query("UPDATE game_world_raid_firings SET state=3 WHERE world_id=encode($1,'hex')::uuid AND reset_epoch<>$2::text::numeric AND state=1")
                .bind(request.world.as_bytes().as_slice()).bind(request.reset_epoch.to_string()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_world_raid_scheduler_clocks(world_id,reset_epoch,last_end_at_ms) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch,last_end_at_ms=EXCLUDED.last_end_at_ms WHERE game_world_raid_scheduler_clocks.reset_epoch<EXCLUDED.reset_epoch")
                .bind(request.world.as_bytes().as_slice()).bind(request.reset_epoch.to_string()).bind(request.now_ms).execute(&mut *tx).await?;
            crate::durability::raid_runner::reconcile_deadlines(&mut tx, request.world, request.now_ms).await?;
            let last_end: i64 = sqlx::query_scalar("SELECT last_end_at_ms FROM game_world_raid_scheduler_clocks WHERE world_id=encode($1,'hex')::uuid FOR UPDATE")
                .bind(request.world.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            let operator_reserved = super::operator_reservation::pending(&mut tx, request.world, request.reset_epoch)
                .await?.is_some();
            let mut legacy_running: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_raid_firings f WHERE f.world_id=encode($1,'hex')::uuid AND f.state=1 AND f.raid_key<>$2 AND NOT EXISTS(SELECT 1 FROM game_world_raid_schedule_sources s WHERE s.world_id=f.world_id AND s.raid_key=f.raid_key AND s.source_kind<>1))")
                .bind(request.world.as_bytes().as_slice()).bind(super::FEROXA_KEY).fetch_one(&mut *tx).await?;
            let world_changes = if request.candidates.iter().any(|candidate| requirements.contains_key(candidate.key.as_str())) {
                crate::durability::world_event::changes::load(&mut tx, request.world, request.reset_epoch).await?
            } else { None };
            let mut fired = Vec::new();
            let mut retry_activity = false;
            let mut next_legacy_check_at_ms: Option<i64> = None;
            let mut pass = RaidPass::new(request.world, request.reset_epoch, request.now_ms);
            let gates: Vec<&str> = request.candidates.iter().filter_map(|candidate| {
                candidate.defeat_gate.as_ref().map(|gate| match gate {
                    RaidDefeatGate::BeforeFirstDefeat => candidate.key.as_str(),
                    RaidDefeatGate::AfterFirstDefeat { opening_raid } => opening_raid.as_str(),
                })
            }).collect();
            let defeated = super::defeat::defeated(&mut tx, request.world, &gates).await?;
            // Only a raid this pass checks gets a lock or a row.
            let mut checks = Vec::with_capacity(request.candidates.len());
            for candidate in &request.candidates {
                if let Some(required) = requirements.get(candidate.key.as_str())
                    && !world_changes.as_ref().is_some_and(|day| oteryn_gameplay_world_change::owner::is_active(day, required)) {
                    continue;
                }
                let opening = matches!(candidate.defeat_gate, Some(RaidDefeatGate::BeforeFirstDefeat));
                if let Some(gate) = &candidate.defeat_gate {
                    let key = match gate {
                        RaidDefeatGate::BeforeFirstDefeat => candidate.key.as_str(),
                        RaidDefeatGate::AfterFirstDefeat { opening_raid } => opening_raid,
                    };
                    if !gate.is_open(defeated.contains(key), false) { continue; }
                }
                let source_kind: i16 = if candidate.lua.is_some() { 2 }
                    else if candidate.calendar_window.is_some() || opening { 3 } else { 1 };
                let legacy = source_kind == 1 && candidate.key.as_str() != super::FEROXA_KEY;
                if (legacy && (legacy_running || operator_reserved))
                    || (!legacy && !candidate.eligible)
                { continue; }
                let save_slot = if let Some(CalendarRaidScheduleCandidate {
                    window, cadence: cadence @ (CalendarRaidCadence::PostSave
                        | CalendarRaidCadence::SaveInterval { .. }),
                }) = &candidate.calendar_window {
                    let clock = pass.clock(&mut tx).await?;
                    let Some(save_slot) = clock.activated_save_start_ms
                        .and_then(|save| cadence.save_slot(save, request.now_ms)) else { continue; };
                    if !window.contains(clock.save_month, clock.save_month_day)
                        .map_err(|_| DurabilityError::InvalidStoredState)? { continue; }
                    Some(save_slot)
                } else { None };
                checks.push((candidate, opening, source_kind, legacy, save_slot));
            }
            let keys: Vec<&str> = checks.iter().map(|(candidate, ..)| candidate.key.as_str()).collect();
            let lua_keys: Vec<&str> = checks.iter().filter(|(candidate, ..)| candidate.lua.is_some())
                .map(|(candidate, ..)| candidate.key.as_str()).collect();
            pass.load(&mut tx, &keys, &lua_keys).await?;
            'checks: for (candidate, opening, source_kind, legacy, save_slot) in checks {
                // A legacy raid that fired above ends the legacy checks of this pass.
                if legacy && legacy_running { continue; }
                let mut before = pass.open(&candidate.key, source_kind)?;
                if before.reset_epoch != request.reset_epoch {
                    let reset = before.plan(request.world, &candidate.key, &candidate.definition,
                        RaidAction::Reset { reset_epoch: request.reset_epoch, now_ms: request.now_ms })
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    // Earlier epochs' firings were already retired above.
                    if reset.after().latest_firing != before.latest_firing {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    before = reset.after().clone();
                    pass.record(&candidate.key, before.clone());
                }
                // Checks run on the pass snapshot. One that would write a firing,
                // or the Feroxa occurrence, runs again on its row as stored.
                let mut reloaded = false;
                let (planned, hatch) = loop {
                    if before.retired { continue 'checks; }
                    let hatch = if hatch_policy::managed_raid(candidate.key.as_str()) {
                        let Some(event) = hatch_policy::raid(candidate.key.as_str()) else { continue 'checks; };
                        if candidate.calendar_window.is_none()
                            || candidate.definition.despawn_after_ms != Some(event.hatch.lifetime_ms) {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        if before.latest_firing.as_ref().is_some_and(|f| f.state == FiringState::Running) {
                            continue 'checks;
                        }
                        let Some(season) = timed_hatch::due(&mut tx, request.world,
                            request.reset_epoch, event, candidate.key.as_str(), request.now_ms).await? else { continue 'checks; };
                        Some((event, season))
                    } else { None };
                    // The retained XML supplies physical waves; Grimvale's source
                    // state owns occurrence selection independently of XML odds.
                    let feroxa_definition = (candidate.key.as_str() == super::FEROXA_KEY).then(|| {
                        let mut definition = candidate.definition.clone();
                        definition.policy = RaidPolicy::SourceScheduled;
                        definition
                    });
                    let opening_definition = opening.then(|| {
                        let mut definition = candidate.definition.clone();
                        definition.policy = RaidPolicy::SourceScheduled;
                        definition
                    });
                    let definition = feroxa_definition.as_ref().or(opening_definition.as_ref())
                        .unwrap_or(&candidate.definition);
                    let mut lua_state = None;
                    let action = if opening {
                        if request.now_ms < before.next_check_at_ms { continue 'checks; }
                        let already_fired = before.latest_firing.as_ref()
                            .is_some_and(|firing| firing.reset_epoch == request.reset_epoch);
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms,
                            selected: RaidDefeatGate::BeforeFirstDefeat.is_open(false, already_fired),
                            firing_id: candidate.firing_id,
                            bundle_digest: request.bundle_digest,
                        }
                    } else if hatch.is_some() {
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms, selected: true,
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    } else if feroxa_definition.is_some() {
                        if request.now_ms < before.next_check_at_ms { continue 'checks; }
                        if !reloaded {
                            before = pass.flush_and_reload(&mut tx, &candidate.key).await?;
                            reloaded = true;
                            continue;
                        }
                        // The runner advances source Active under firing -> occurrence
                        // locks. Match that order before selected() locks the occurrence.
                        if let Some(firing) = &before.latest_firing {
                            sqlx::query("SELECT 1 FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid FOR UPDATE")
                                .bind(firing.firing_id.as_slice()).execute(&mut *tx).await?;
                        }
                        let prior = before.latest_firing.as_ref()
                            .filter(|firing| firing.reset_epoch == request.reset_epoch)
                            .map(|firing| firing.fired_at_ms);
                        let selected = super::feroxa::selected(&mut tx, request.world,
                            request.reset_epoch, before.check_ordinal, request.now_ms, prior).await?;
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms, selected,
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    } else if let Some(lua_candidate) = &candidate.lua {
                        // The reset spawn can belong to another Channel. Its World clock
                        // is locked through the admission commit, including the first claim.
                        if candidate.key.as_str() == schedule_gates.widow_raid
                            && request.now_ms >= before.next_check_at_ms
                            && super::super::boss_encounter::world_boss_is_active(
                                &mut tx, request.world, schedule_gates.widow_creature,
                            ).await.map_err(|_| DurabilityError::Unavailable)?
                        {
                            continue 'checks;
                        }
                        let running = before.latest_firing.as_ref()
                            .is_some_and(|firing| firing.state == FiringState::Running);
                        let transition = match pass.check_lua(&mut tx, &candidate.key,
                            &lua_candidate.policy, before.next_check_at_ms, running).await? {
                            LuaSelection::NotDue => continue 'checks,
                            LuaSelection::AwaitActivity => {
                                retry_activity = true;
                                continue 'checks;
                            }
                            LuaSelection::Checked(transition) => transition,
                        };
                        let selected = transition.start;
                        lua_state = Some(transition.state);
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms, selected,
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    } else if let Some(save_slot) = save_slot {
                        // The last firing survives reset and restart. Even a second activation
                        // on the same source date cannot admit another raid for this slot.
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms,
                            selected: before.last_fired_at_ms.is_none_or(|last| last < save_slot),
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    } else if let Some(CalendarRaidScheduleCandidate {
                        window, cadence: CalendarRaidCadence::Interval { interval_ms, repeat },
                    }) = &candidate.calendar_window {
                        let clock = pass.clock(&mut tx).await?;
                        // Startup-activated repeating cycles belong to the committed reset date,
                        // so a delayed reset cannot start the next month's source early.
                        let (month,day) = if *repeat { (clock.epoch_month,clock.epoch_month_day) } else { (clock.month,clock.month_day) };
                        let in_window = window.contains(month,day)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        let interval_due = before.last_fired_at_ms.is_none_or(|last|
                            request.now_ms.saturating_sub(last) >= i64::from(*interval_ms));
                        // Crystal globalevents_cake_raids.lua:9-29 registers 24
                        // absolute daily slots: four minutes past each hour, including Server Save.
                        // Its config:388-405 requires stage1 at the actual firing.
                        let interval_due = if candidate.key.as_str() == schedule_gates.cake_raid {
                            let phase = crate::durability::raid_runner::cake::phase_one_in_transaction(
                                &mut tx, request.world, request.reset_epoch).await?;
                            clock.minute_of_day % 60 == schedule_gates.cake_minute
                                && before.last_fired_at_ms.is_none_or(|last| last < clock.minute_started_at_ms)
                                && phase.is_some_and(|progress| progress.phase_one_active())
                        } else if candidate.key.as_str() == schedule_gates.bewitched_raid {
                            crate::durability::world_event::rounds::bewitched_wave_due(
                                &mut tx, request.now_ms, before.last_fired_at_ms,
                            ).await?
                        } else { interval_due };
                        let persistent_fired = !repeat && candidate.definition.despawn_after_ms.is_none()
                            && before.latest_firing.as_ref().is_some_and(|f| f.reset_epoch == request.reset_epoch);
                        RaidAction::ResolvedCheck {
                            now_ms: request.now_ms, selected: in_window && interval_due && !persistent_fired,
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    } else {
                        let margin_end = last_end.checked_add(i64::from(candidate.global_margin_ms))
                            .ok_or(DurabilityError::InvalidStoredState)?;
                        if legacy && request.now_ms < margin_end { continue 'checks; }
                        if legacy && candidate.eligible && request.now_ms < before.next_check_at_ms {
                            next_legacy_check_at_ms = Some(next_legacy_check_at_ms
                                .map_or(before.next_check_at_ms, |at| at.min(before.next_check_at_ms)));
                        }
                        RaidAction::Check {
                            now_ms: request.now_ms, eligible: candidate.eligible, calendar: candidate.calendar,
                            firing_id: candidate.firing_id, bundle_digest: request.bundle_digest,
                        }
                    };
                    // Reserve randomly selected raids ahead of the first wave.
                    // Calendar and scripted fixed starts follow their source clocks.
                    let planned = if matches!(definition.policy, RaidPolicy::Random { .. })
                        || candidate.lua.is_some() {
                        before.plan_with_advance_warning(request.world, &candidate.key, definition, action)
                    } else {
                        before.plan(request.world, &candidate.key, definition, action)
                    }.map_err(|_| DurabilityError::InvalidStoredState)?;
                    if planned.after().latest_firing != before.latest_firing && !reloaded {
                        before = pass.flush_and_reload(&mut tx, &candidate.key).await?;
                        reloaded = true;
                        continue;
                    }
                    if let Some(state) = lua_state { pass.record_lua(&candidate.key, state); }
                    break (planned, hatch);
                };
                if planned.after() == planned.before() { continue; }
                if planned.after().latest_firing == planned.before().latest_firing {
                    pass.record(&candidate.key, planned.after().clone());
                    continue;
                }
                // The verified catalogue gives a calendar window to exactly its
                // calendar and post-save raids; no other class is a fixed calendar.
                let class = if candidate.calendar_window.is_some()
                    || matches!(candidate.definition.policy, RaidPolicy::Fixed { .. }) {
                    super::storage::PublicRaidClass::FixedCalendar
                } else { super::storage::PublicRaidClass::Private };
                pass.write_firing(&mut tx, &planned, class).await?;
                if planned.after().next_firing_ordinal != planned.before().next_firing_ordinal {
                    let targets = sqlx::query("INSERT INTO game_world_raid_targets(firing_id,channel_id,owner_generation) SELECT encode($1,'hex')::uuid,a.channel_id,a.ownership_generation FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g USING(scope_key) WHERE a.world_id=encode($2,'hex')::uuid AND a.scope_kind=1 AND a.state=1 AND g.ready AND g.ownership_generation=a.ownership_generation AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision) ORDER BY a.channel_id FOR SHARE OF a,g")
                        .bind(candidate.firing_id.as_slice()).bind(request.world.as_bytes().as_slice())
                        .execute(&mut *tx).await?;
                    if targets.rows_affected() == 0 { return Err(DurabilityError::InvalidStoredState); }
                    if let Some((event, season)) = hatch {
                        timed_hatch::fired(&mut tx, request.world, event, season, request.reset_epoch,
                            candidate.key.as_str(), candidate.firing_id).await?;
                    }
                    if legacy { legacy_running = true; }
                    fired.push((candidate.firing_id, candidate.key.clone()));
                }
            }
            pass.flush(&mut tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(RaidSchedulerOutcome { firings: fired, next_legacy_check_at_ms, retry_activity })
        })).await;
        // PostgreSQL's own timeouts share the pass deadline and can report first; a COMMIT
        // gives up before the whole pass deadline has elapsed.
        if outcome
            .as_ref()
            .is_err_and(|error| ran_out_of_time(error) || started.elapsed() >= self.pass_deadline())
        {
            use oteryn_error_codes::{FieldValue, Level, Line, emit};
            let count = |value: u128| FieldValue::U64(u64::try_from(value).unwrap_or(u64::MAX));
            emit(
                "oteryn-game-server",
                &Line::new(Level::Warn, "durability", "raid_schedule_deadline")
                    .field("elapsed_ms", count(started.elapsed().as_millis()))
                    .field("candidates", count(candidates as u128)),
            );
        }
        outcome
    }
}
