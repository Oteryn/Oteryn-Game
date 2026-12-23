//! Wake/mutex composition for the World-owned, session-independent respawn job.
use super::{ComposedFreshAdmission, operator_event};
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::owner_timer::{OwnerClock, SemanticTimeMicros};
use crate::monster_owner_cycle::respawn_job::{MonsterRespawnJob, RespawnExit};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use sqlx::types::Uuid;

#[path = "world_respawns/elemental.rs"]
pub(super) mod elemental;
#[path = "world_respawns/night_cycle.rs"]
pub(super) mod night_cycle;
#[path = "world_respawns/raven_herb.rs"]
pub(super) mod raven_herb;
pub(super) mod secret_chamber_blooms;
pub(super) mod timira_water;

pub(super) trait RespawnWake: OwnerClock {
    fn sleep_until(&self, due: SemanticTimeMicros) -> impl Future<Output = ()> + Send;

    fn world_clock_utc_ms(&self) -> Option<u64> {
        crate::world_clock::now_utc_ms()
    }
}

pub(super) struct MonotonicRespawnWake {
    origin: std::time::Instant,
}
impl MonotonicRespawnWake {
    pub(super) fn from_origin(origin: std::time::Instant) -> Self {
        Self { origin }
    }
}
impl OwnerClock for MonotonicRespawnWake {
    fn now(&self) -> SemanticTimeMicros {
        SemanticTimeMicros::from_micros(
            u64::try_from(self.origin.elapsed().as_micros()).unwrap_or(u64::MAX),
        )
    }
}
impl RespawnWake for MonotonicRespawnWake {
    async fn sleep_until(&self, due: SemanticTimeMicros) {
        let delay = due.get().saturating_sub(self.now().get());
        tokio::time::sleep(std::time::Duration::from_micros(delay)).await;
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn run_world_respawns(
        &self,
        shutdown: &CancellationToken,
    ) -> (&'static str, RespawnExit) {
        // The boost enriches kills. A refused draw must leave the spawn owner runnable.
        if stopping_first(
            self.root
                .with_background_operation(self.initialize_daily_boost()),
            shutdown,
        )
        .await
        .is_none()
        {
            return ("unknown", RespawnExit::Shutdown);
        }

        loop {
            let Some(initialized) = stopping_first(
                self.root
                    .with_background_operation(self.initialize_cyclopedia_respawn()),
                shutdown,
            )
            .await
            else {
                return ("unknown", RespawnExit::Shutdown);
            };
            if initialized.is_ok() {
                break;
            }
            if stopping_first(
                tokio::time::sleep(std::time::Duration::from_secs(1)),
                shutdown,
            )
            .await
            .is_none()
            {
                return ("unknown", RespawnExit::Shutdown);
            }
        }
        let ordinary = async {
            let mut night_cycle = night_cycle::NightCycle::default();
            drive(
                &self.runtime,
                &MonotonicRespawnWake::from_origin(self.clock_origin),
                shutdown,
                |runtime, utc_ms| night_cycle.tick_stag(self, runtime, utc_ms),
                self.bundle_map(),
            )
            .await
        };
        let ordinary = super::background_sweep::prof("respawn.ordinary".to_owned(), ordinary);
        tokio::pin!(ordinary);
        let trial = self.refresh_competitive_respawn(shutdown);
        let trial = super::background_sweep::prof("respawn.trial".to_owned(), trial);
        tokio::pin!(trial);
        let bosses = self.run_boss_spawns(shutdown);
        let bosses = super::background_sweep::prof("respawn.bosses".to_owned(), bosses);
        tokio::pin!(bosses);
        let echoes = self.run_echo_wardens(shutdown);
        let echoes = super::background_sweep::prof("respawn.echoes".to_owned(), echoes);
        tokio::pin!(echoes);
        let soulpits = self.run_soulpits(shutdown);
        let soulpits = super::background_sweep::prof("respawn.soulpits".to_owned(), soulpits);
        tokio::pin!(soulpits);
        let raids = self.run_raid_effects(shutdown);
        let raids = super::background_sweep::prof("respawn.raids".to_owned(), raids);
        tokio::pin!(raids);
        std::future::poll_fn(|cx| {
            use std::task::Poll;
            if trial.as_mut().poll(cx).is_ready() {
                return Poll::Ready(("ordinary", RespawnExit::Shutdown));
            }
            let (owner, exit) = if let Poll::Ready(exit) = raids.as_mut().poll(cx) {
                ("raids", exit)
            } else if let Poll::Ready(exit) = soulpits.as_mut().poll(cx) {
                ("soulpits", exit)
            } else if let Poll::Ready(exit) = echoes.as_mut().poll(cx) {
                ("echo_wardens", exit)
            } else if let Poll::Ready(exit) = bosses.as_mut().poll(cx) {
                ("bosses", exit)
            } else if let Poll::Ready(exit) = ordinary.as_mut().poll(cx) {
                ("ordinary", exit)
            } else {
                return Poll::Pending;
            };
            // These two jobs log their exits where the failure details are still available.
            if exit != RespawnExit::Shutdown && !matches!(owner, "ordinary" | "soulpits") {
                log_respawn_owner_exit(
                    owner,
                    exit,
                    RuntimeScopeRefV1::channel(self.world_id, self.channel_id),
                    None,
                    None,
                    None,
                );
            }
            Poll::Ready((owner, exit))
        })
        .await
    }

    async fn refresh_competitive_respawn(&self, shutdown: &CancellationToken) {
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(15));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while stopping_first(timer.tick(), shutdown).await.is_some() {
            let load = self
                .root
                .with_background_operation(self.root.competitive_quest_respawn(self.world_id));
            let Some(result) = stopping_first(load, shutdown).await else {
                return;
            };
            if let Ok(modifier) = result {
                let modifier = modifier.and_then(|(rate, expiry)| {
                    let now = crate::world_clock::now_utc_ms()?;
                    let expires = u64::try_from(expiry).ok()?.checked_mul(1000)?;
                    let remaining = expires.checked_sub(now)?;
                    let deadline = std::time::Instant::now()
                        .checked_add(std::time::Duration::from_millis(remaining))?;
                    Some((rate, deadline))
                });
                let Some(mut runtime) = stopping_first(self.runtime.lock(), shutdown).await else {
                    return;
                };
                let _ = runtime.install_competitive_respawn(modifier);
            }
        }
    }

    pub(super) async fn boss_spawn_pass(
        &self,
        timers: &mut std::collections::BTreeMap<String, Option<tokio::time::Instant>>,
    ) -> Result<bool, RespawnExit> {
        use crate::durability::boss_encounter::{BossClockClaim, BossClockKey};
        let mut checked_all = true;
        let (binding, spawns) = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| RespawnExit::StaleOwner)?;
            (runtime.binding(), runtime.boss_spawns().to_vec())
        };
        // Lever rooms own a one-shot boss; the open-world spawn clock remains Channel-only.
        let Some(channel) = binding.channel_id() else {
            return Ok(true);
        };
        self.drain_released_boss_clocks().await;
        let count = spawns.len() + 2;
        let start = self.background_start("boss-turn", count);
        for index in (start..count).chain(0..start) {
            if index == spawns.len() {
                checked_all &= self
                    .background_turn("boss-turn", index + 1, self.grizzly_boss_pass())
                    .await?;
                continue;
            }
            if index == spawns.len() + 1 {
                checked_all &= self
                    .background_turn("boss-turn", 0, self.elemental_spawn_pass())
                    .await?;
                continue;
            }
            let spawn = &spawns[index];
            if spawn.is_elemental_arrival() {
                continue;
            }
            if timers
                .get(&spawn.key)
                .is_some_and(|due| due.is_none_or(|due| due > tokio::time::Instant::now()))
            {
                continue;
            }
            if let Some(actor) = spawn.actor {
                let runtime = self.runtime.lock().await;
                if runtime.companion_snapshot(actor).is_ok() {
                    continue;
                }
            }
            if spawn.pending_claim {
                let mut runtime = self.runtime.lock().await;
                if runtime.binding() != binding
                    || runtime.realize_boss_spawn(&spawn.key, spawn.cycle).is_err()
                {
                    runtime.retire_owner_cycle();
                    return Err(RespawnExit::StaleOwner);
                }
                continue;
            }
            let key = BossClockKey {
                world: binding.world_id(),
                channel,
                spawn: spawn.key.clone(),
            };
            let outcome = self
                .background_unit(
                    "boss-turn",
                    index + 1,
                    self.root.activate_boss_clock(
                        self.character,
                        self.holder,
                        key,
                        spawn.creature.clone(),
                        binding.scope_generation(),
                        spawn.policy,
                    ),
                )
                .await;
            match outcome {
                Ok(BossClockClaim::Claimed(clock)) => {
                    let mut runtime = self.runtime.lock().await;
                    if runtime.binding() != binding
                        || runtime.realize_boss_spawn(&spawn.key, clock.cycle).is_err()
                    {
                        runtime.retire_owner_cycle();
                        return Err(RespawnExit::StaleOwner);
                    }
                }
                Ok(BossClockClaim::Waiting(clock)) => {
                    let due = clock.due_at_unix_ms.and_then(|due| {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .ok()?;
                        let delay = (due as u128).saturating_sub(now.as_millis());
                        tokio::time::Instant::now().checked_add(std::time::Duration::from_millis(
                            u64::try_from(delay).ok()?,
                        ))
                    });
                    timers.insert(spawn.key.clone(), due);
                }
                Ok(BossClockClaim::Unchanged) => {
                    // NBHOG-3: nothing to claim yet (an at-reset boss before any reset, or one
                    // alive at another point). Each check is a whole fenced pass on the single
                    // holder, so a point is checked again only after a pause, not every second.
                    timers.insert(
                        spawn.key.clone(),
                        unchanged_boss_recheck(tokio::time::Instant::now()),
                    );
                }
                Ok(BossClockClaim::CompareFailed) => {}
                Err(error) if error.retryable_activation() => {
                    checked_all = false;
                }
                Err(_) => {
                    // A commit can be uncertain. End this owner rather than inventing
                    // a second installation from an ALIVE row of the same generation.
                    self.runtime.lock().await.retire_owner_cycle();
                    return Err(RespawnExit::StaleOwner);
                }
            }
        }
        Ok(checked_all)
    }

    async fn run_boss_spawns(&self, shutdown: &CancellationToken) -> RespawnExit {
        // Portable database deadlines become process-local owner timers. An INACTIVE
        // clock is parked for this owner; a new reset drains and replaces the owner.
        let mut timers = std::collections::BTreeMap::<String, Option<tokio::time::Instant>>::new();
        loop {
            let pass = self.boss_spawn_pass(&mut timers);
            match stopping_first(pass, shutdown).await {
                None => return RespawnExit::Shutdown,
                Some(Err(exit)) => return exit,
                Some(Ok(_)) => {}
            }
            if stopping_first(
                tokio::time::sleep(std::time::Duration::from_secs(1)),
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

/// Pause before a boss point whose clock claim came back unchanged is checked again (NBHOG-3).
/// A new reset drains and replaces the owner, so the pause never delays a reset's draw.
pub(super) const UNCHANGED_BOSS_RECHECK: std::time::Duration = std::time::Duration::from_secs(60);

/// When a boss point whose claim came back unchanged at `now` is checked again (NBHOG-3).
pub(super) fn unchanged_boss_recheck(now: tokio::time::Instant) -> Option<tokio::time::Instant> {
    now.checked_add(UNCHANGED_BOSS_RECHECK)
}

pub(super) fn log_scope(scope: RuntimeScopeRefV1) -> String {
    let world = Uuid::from_bytes(*scope.world_id().as_bytes());
    match scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => {
            format!(
                "channel:{world}/{}",
                Uuid::from_bytes(*channel_id.as_bytes())
            )
        }
        RuntimeScopeRefV1::Instance { instance_id, .. } => {
            format!("instance:{world}/{}", Uuid::from_bytes(instance_id))
        }
    }
}

fn binding_fields(
    expected: Option<ScopeRuntimeAssignmentBinding>,
    actual: Option<ScopeRuntimeAssignmentBinding>,
) -> String {
    let fields = |binding: Option<ScopeRuntimeAssignmentBinding>| {
        binding.map_or_else(
            || ("unknown".to_owned(), "unknown".to_owned()),
            |binding| {
                (
                    binding.scope_generation().get().to_string(),
                    Uuid::from_bytes(*binding.node_id().as_bytes()).to_string(),
                )
            },
        )
    };
    let (expected_generation, expected_node) = fields(expected);
    let (actual_generation, actual_node) = fields(actual);
    format!(
        "expected_generation={expected_generation} actual_generation={actual_generation} expected_node={expected_node} actual_node={actual_node}"
    )
}

pub(super) fn log_respawn_owner_exit(
    owner: &str,
    reason: RespawnExit,
    scope: RuntimeScopeRefV1,
    expected: Option<ScopeRuntimeAssignmentBinding>,
    actual: Option<ScopeRuntimeAssignmentBinding>,
    cause: Option<&str>,
) {
    let scope = log_scope(scope);
    let bindings = binding_fields(expected, actual);
    let cause = cause.map_or_else(String::new, |cause| format!(" cause={cause}"));
    operator_event(&format!(
        "event=gameplay_respawn_owner_exit owner={owner} reason={reason:?} scope={scope} {bindings}{cause}"
    ));
}

pub(super) async fn drive(
    runtime: &tokio::sync::Mutex<crate::foundation::ChannelRuntimeV1>,
    wake: &impl RespawnWake,
    shutdown: &CancellationToken,
    mut drive_world_population: impl FnMut(
        &mut crate::foundation::ChannelRuntimeV1,
        Option<u64>,
    ) -> Result<(), RespawnExit>,
    map: Option<&crate::map::boot::BundleMap>,
) -> RespawnExit {
    let mut installed: Option<(ScopeRuntimeAssignmentBinding, MonsterRespawnJob)> = None;
    loop {
        // Poll shutdown first, including while waiting for the runtime mutex.
        let mut observed_binding = None;
        let pass = async {
            let mut runtime = runtime.lock().await;
            if shutdown.is_cancelled() {
                return Err(RespawnExit::Shutdown);
            }
            let binding = runtime.binding();
            observed_binding = Some(binding);
            let (previous, job) = match installed {
                Some(ref mut current) => current,
                None => installed.insert((binding, MonsterRespawnJob::new(&runtime)?)),
            };
            if *previous != binding {
                // The replacement must have its own current fence for the same incarnation.
                if previous.runtime_scope() != binding.runtime_scope()
                    || previous.node_id() != binding.node_id()
                    || previous.node_registration_revision() != binding.node_registration_revision()
                    || previous.scope_generation() >= binding.scope_generation()
                    || previous.source_revision() >= binding.source_revision()
                {
                    return Err(RespawnExit::StaleOwner);
                }
                *job = MonsterRespawnJob::new(&runtime)?;
                let scope = log_scope(binding.runtime_scope());
                let bindings = binding_fields(Some(*previous), Some(binding));
                operator_event(&format!(
                    "event=gameplay_respawn_owner_reacquired owner=ordinary reason=same_node_successor scope={scope} {bindings}"
                ));
                *previous = binding;
            }
            let now = wake.now().get();
            let world_time = wake.world_clock_utc_ms();
            let t0 = std::time::Instant::now();
            job.pass(&mut runtime, now, world_time)?;
            let t1 = t0.elapsed();
            drive_world_population(&mut runtime, world_time)?;
            if t0.elapsed() >= std::time::Duration::from_millis(5) {
                eprintln!("PROF drive.pass us={} population={}", t1.as_micros(), t0.elapsed().as_micros());
            }
            let mut next = job
                .next_owner_window(now)
                .ok_or(RespawnExit::ClockExhausted)?;
            if let Some(map) = map.filter(|_| binding.channel_id().is_some()) {
                raven_herb::sync(map, world_time);
                for delay_ms in [
                    secret_chamber_blooms::sync(map, world_time),
                    timira_water::sync(&runtime, map, world_time),
                ]
                .into_iter()
                .flatten()
                {
                    next = next.min(now.saturating_add(delay_ms.saturating_mul(1_000)));
                }
            }
            Ok(next)
        };
        let Some(result) = stopping_first(pass, shutdown).await else {
            return RespawnExit::Shutdown;
        };
        let due = match result {
            Ok(due) => due,
            Err(exit) => {
                if exit != RespawnExit::Shutdown
                    && let Some(binding) = observed_binding
                {
                    let expected = installed.as_ref().map(|(binding, _)| *binding);
                    log_respawn_owner_exit(
                        "ordinary",
                        exit,
                        expected.unwrap_or(binding).runtime_scope(),
                        expected,
                        Some(binding),
                        None,
                    );
                }
                return exit;
            }
        };
        if stopping_first(
            wake.sleep_until(SemanticTimeMicros::from_micros(due)),
            shutdown,
        )
        .await
        .is_none()
        {
            return RespawnExit::Shutdown;
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod world_respawns_tests;

pub(super) async fn stopping_first<T>(
    work: impl Future<Output = T>,
    shutdown: &CancellationToken,
) -> Option<T> {
    let mut stop = std::pin::pin!(shutdown.cancelled());
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        if stop.as_mut().poll(cx).is_ready() {
            return std::task::Poll::Ready(None);
        }
        work.as_mut().poll(cx).map(Some)
    })
    .await
}
