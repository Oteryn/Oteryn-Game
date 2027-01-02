//! Projection of GameplayIdleState for the source World-wide raid predicate.
//! The connection remains the only writer of activity and training clocks.
use super::ComposedFreshAdmission;
#[cfg(test)]
#[allow(unused_imports)]
use tokio::time::Instant;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::gameplay_idle_presence::active_until;

impl ComposedFreshAdmission<'_, '_, '_> {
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
    fn a_later_action_is_stored_only_when_it_changes_a_raid_check() {
        use oteryn_gameplay_dispatch_core::gameplay_transport::gameplay_idle_presence::activity_is_covered as covered;
        let since = Instant::now();
        let after = |ms| since + Duration::from_millis(ms);
        // Window 60_000..120_000; the stored action counts until 70_000 + 300_000.
        assert!(covered(Some(since), Some(since), since, 70_000));
        assert!(covered(
            Some(since),
            Some(after(5_000)),
            after(5_000),
            75_000
        ));
        // The stored action would run out before the next window: the new one is stored.
        assert!(!covered(
            Some(since),
            Some(after(290_000)),
            after(290_000),
            70_000
        ));
        assert!(!covered(Some(after(5)), Some(since), after(5), 70_000));
        assert!(!covered(None, Some(since), since, 70_000));
        assert!(!covered(Some(since), None, since, 70_000));
    }

    #[test]
    fn projection_rejects_utc_overflow() {
        let since = Instant::now();
        assert_eq!(active_until(since, since, i64::MAX), Err(()));
    }
}
