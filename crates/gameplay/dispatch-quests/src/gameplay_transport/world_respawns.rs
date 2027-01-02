//! Wake/mutex composition for the World-owned, session-independent respawn job.

pub mod elemental;
pub mod night_cycle;
pub mod raven_herb;
pub mod secret_chamber_blooms;
pub mod timira_water;

use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::owner_timer::{OwnerClock, SemanticTimeMicros};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::monster_owner_cycle::respawn_job::{MonsterRespawnJob, RespawnExit};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::report_permanent_admission_failure;
use oteryn_gameplay_dispatch_core::gameplay_transport::operator_event;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::{
    binding_fields, log_respawn_owner_exit, log_scope, stopping_first,
};
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;

pub trait RespawnWake: OwnerClock {
    fn sleep_until(&self, due: SemanticTimeMicros) -> impl Future<Output = ()> + Send;

    fn world_clock_utc_ms(&self) -> Option<u64> {
        crate::world_clock::now_utc_ms()
    }
}

pub struct MonotonicRespawnWake {
    pub origin: std::time::Instant,
}

impl MonotonicRespawnWake {
    pub fn from_origin(origin: std::time::Instant) -> Self {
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

/// How long a refused draw of the daily boost waits for its next try.
const DAILY_BOOST_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn run_world_respawns(
        &self,
        shutdown: &CancellationToken,
    ) -> (&'static str, RespawnExit) {
        // The boost enriches kills. A refused draw must leave the spawn owner runnable.
        let Some(drawn) = stopping_first(
            self.root
                .with_background_operation(self.initialize_daily_boost()),
            shutdown,
        )
        .await
        else {
            return ("unknown", RespawnExit::Shutdown);
        };

        // A permanent refusal keeps the loop, as an operator can still repair the stored World,
        // but names itself once: until it is repaired this Channel spawns nothing.
        let mut reported = None;
        loop {
            let Some(initialized) = stopping_first(
                self.root
                    .with_background_operation(self.host.initialize_cyclopedia_respawn()),
                shutdown,
            )
            .await
            else {
                return ("unknown", RespawnExit::Shutdown);
            };
            match initialized {
                Ok(()) => break,
                Err(Some(reason)) if reported != Some(reason) => {
                    reported = Some(reason);
                    report_permanent_admission_failure("world_respawns", reason);
                }
                Err(_) => {}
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
            let wake = MonotonicRespawnWake::from_origin(self.clock_origin);
            drive(
                &self.runtime,
                &wake,
                shutdown,
                |runtime, utc_ms| {
                    // Cosmetic: a busy effect owner leaves the flashes for the next window.
                    if let Ok(mut states) = self.states.spell_states.try_lock() {
                        states
                            .sounds
                            .record_spawn_flashes(runtime, wake.now().get());
                    }
                    night_cycle.tick_stag(self, runtime, utc_ms)
                },
                self.bundle_map(),
                Some(self.movement_cells()),
            )
            .await
        };
        tokio::pin!(ordinary);
        // A busy store at the start must not leave the World without its boost for the day.
        let boost = async {
            if drawn.is_err() {
                loop {
                    tokio::time::sleep(DAILY_BOOST_RETRY).await;
                    if self
                        .root
                        .with_background_operation(self.initialize_daily_boost())
                        .await
                        .is_ok()
                    {
                        break;
                    }
                }
            }
            std::future::pending::<()>().await;
        };
        tokio::pin!(boost);
        let trial = self.refresh_competitive_respawn(shutdown);
        tokio::pin!(trial);
        let bosses = self.run_boss_spawns(shutdown);
        tokio::pin!(bosses);
        let echoes = self.run_echo_wardens(shutdown);
        tokio::pin!(echoes);
        let soulpits = self.host.run_soulpits(shutdown);
        tokio::pin!(soulpits);
        let raids = self.run_raid_effects(shutdown);
        tokio::pin!(raids);
        std::future::poll_fn(|cx| {
            use std::task::Poll;
            // It never ends, and nothing here waits for it.
            let _ = boost.as_mut().poll(cx);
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

    pub async fn boss_spawn_pass(
        &self,
        timers: &mut std::collections::BTreeMap<String, Option<tokio::time::Instant>>,
    ) -> Result<bool, RespawnExit> {
        use crate::durability::boss_encounter::BossClockClaim;
        use crate::durability::boss_encounter::BossClockKey;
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
        self.host.drain_released_boss_clocks().await;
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

    pub async fn run_boss_spawns(&self, shutdown: &CancellationToken) -> RespawnExit {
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
pub const UNCHANGED_BOSS_RECHECK: std::time::Duration = std::time::Duration::from_secs(60);

/// When a boss point whose claim came back unchanged at `now` is checked again (NBHOG-3).
pub fn unchanged_boss_recheck(now: tokio::time::Instant) -> Option<tokio::time::Instant> {
    now.checked_add(UNCHANGED_BOSS_RECHECK)
}

pub async fn drive(
    runtime: &tokio::sync::Mutex<crate::foundation::ChannelRuntimeV1>,
    wake: &impl RespawnWake,
    shutdown: &CancellationToken,
    mut drive_world_population: impl FnMut(
        &mut crate::foundation::ChannelRuntimeV1,
        Option<u64>,
    ) -> Result<(), RespawnExit>,
    map: Option<&crate::map::boot::BundleMap>,
    cells: Option<&crate::content::NativeEntryMovementCells>,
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
            job.pass_on(&mut runtime, now, world_time, cells)?;
            drive_world_population(&mut runtime, world_time)?;
            let mut next = job
                .next_owner_window(now)
                .ok_or(RespawnExit::ClockExhausted)?;
            if let Some(map) = map.filter(|_| binding.channel_id().is_some()) {
                crate::gameplay_transport::world_respawns::raven_herb::sync(map, world_time);
                for delay_ms in [
                    crate::gameplay_transport::world_respawns::secret_chamber_blooms::sync(
                        map, world_time,
                    ),
                    crate::gameplay_transport::world_respawns::timira_water::sync(
                        &runtime, map, world_time,
                    ),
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
