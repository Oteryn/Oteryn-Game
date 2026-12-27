//! Wake/mutex composition for the World-owned, session-independent respawn job.
use super::{ComposedFreshAdmission, connection, cyclopedia};
use crate::foundation::RuntimeScopeRefV1;
#[cfg(test)]
use crate::foundation::owner_timer::SemanticTimeMicros;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::MonsterRespawnJob;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::world_respawns::{
    log_respawn_owner_exit, log_scope, stopping_first,
};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::{
    MonotonicRespawnWake, drive,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::world_respawns::{
    RespawnWake, UNCHANGED_BOSS_RECHECK, unchanged_boss_recheck,
};

#[path = "world_respawns/elemental.rs"]
pub(super) mod elemental;
#[path = "world_respawns/night_cycle.rs"]
pub(super) mod night_cycle;
#[path = "world_respawns/raven_herb.rs"]
pub(super) mod raven_herb;
pub(super) mod secret_chamber_blooms;
pub(super) mod timira_water;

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

        // A permanent refusal keeps the loop, as an operator can still repair the stored World,
        // but names itself once: until it is repaired this Channel spawns nothing.
        let mut reported = None;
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
            match initialized {
                Ok(()) => break,
                Err(cyclopedia::RespawnInitRefusal::Permanent(reason))
                    if reported != Some(reason) =>
                {
                    reported = Some(reason);
                    connection::report_permanent_admission_failure("world_respawns", reason);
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
            drive(
                &self.runtime,
                &MonotonicRespawnWake::from_origin(self.clock_origin),
                shutdown,
                |runtime, utc_ms| night_cycle.tick_stag(self, runtime, utc_ms),
                self.bundle_map(),
                Some(self.movement_cells()),
            )
            .await
        };
        tokio::pin!(ordinary);
        let trial = self.refresh_competitive_respawn(shutdown);
        tokio::pin!(trial);
        let bosses = self.run_boss_spawns(shutdown);
        tokio::pin!(bosses);
        let echoes = self.run_echo_wardens(shutdown);
        tokio::pin!(echoes);
        let soulpits = self.run_soulpits(shutdown);
        tokio::pin!(soulpits);
        let raids = self.run_raid_effects(shutdown);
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

    pub(super) async fn boss_spawn_pass(
        &self,
        timers: &mut std::collections::BTreeMap<String, Option<tokio::time::Instant>>,
    ) -> Result<bool, RespawnExit> {
        self.quests().boss_spawn_pass(timers).await
    }

    async fn run_boss_spawns(&self, shutdown: &CancellationToken) -> RespawnExit {
        self.quests().run_boss_spawns(shutdown).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod world_respawns_tests;
