//! Projection of GameplayIdleState for the source World-wide raid predicate.
//! The connection remains the only writer of activity and training clocks.
use super::ComposedFreshAdmission;
use crate::durability::raid_schedule::RaidActivitySnapshot;
use tokio::time::Instant;

use oteryn_gameplay_dispatch_core::gameplay_transport::gameplay_idle_presence::PendingPublication;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::gameplay_idle_presence::active_until;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Publish only a changed source/roster or the next source check window.
    /// SQL proves the node, physical scope generation and active World reset again.
    pub(super) async fn publish_raid_activity(&self, now_ms: i64) -> Result<(), ()> {
        let pending = {
            let runtime = self.runtime.lock().await;
            if runtime.binding().world_id() != self.world_id {
                return Err(());
            }
            self.states.gameplay_idle_presence.pending(
                &runtime,
                self.reset_epoch,
                Instant::now(),
                now_ms,
            )?
        };
        let Some(PendingPublication {
            publication,
            players,
        }) = pending
        else {
            return Ok(());
        };
        let snapshot = RaidActivitySnapshot {
            world: self.world_id,
            scope: publication.scope,
            generation: publication.generation,
            reset_epoch: self.reset_epoch,
            observed_at_ms: now_ms,
            players,
        };
        if !self
            .root
            .publish_raid_activity_snapshot(self.holder, snapshot)
            .await
            .map_err(|_| ())?
        {
            return Err(());
        }
        self.states.gameplay_idle_presence.acknowledge(publication)
    }

    /// Activity participants remain Game players. Enumerate the existing
    /// registered physical owners, including empty rooms: an absent report is
    /// unknown, so an empty ready Instance must explicitly publish known zero.
    /// The caller polls this pass alongside the existing autonomous room jobs.
    pub(super) async fn publish_activity_raid_presence(&self) -> Result<(), ()> {
        let mut owners = self.activity_runtimes.activity_owners()?;
        owners.sort_by_key(|owner| {
            super::activity_runtime::ScopeKey::new(owner.scope, owner.generation)
        });
        let start = self.background_start("activity-presence", owners.len());
        let count = owners.len();
        let mut complete = true;
        for index in (start..count).chain(0..start) {
            let owner = &owners[index];
            let view = self.runtime_view(owner);
            let now_ms = crate::world_clock::now_utc_ms()
                .and_then(|now| i64::try_from(now).ok())
                .ok_or(())?;
            complete &= self
                .background_unit(
                    "activity-presence",
                    index + 1,
                    view.publish_raid_activity(now_ms),
                )
                .await
                .is_ok();
        }
        if complete { Ok(()) } else { Err(()) }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn projection_keeps_the_source_idle_boundary_and_never_refreshes_it() {
        let since = Instant::now();
        assert_eq!(active_until(since, since, 10_000), Ok(Some(310_000)));
        assert_eq!(
            active_until(since, since + Duration::from_millis(299_999), 309_999),
            Ok(Some(310_000))
        );
        assert_eq!(
            active_until(since, since + Duration::from_millis(300_000), 310_000),
            Ok(None)
        );
        assert_eq!(
            active_until(since, since + Duration::from_millis(900_000), 910_000),
            Ok(None)
        );
    }

    #[test]
    fn projection_rejects_utc_overflow() {
        let since = Instant::now();
        assert_eq!(active_until(since, since, i64::MAX), Err(()));
    }
}
