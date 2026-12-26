//! Logged-in transport for signed operators. Negotiation carries bytes, never authority.

use super::AdmissionOwners;
use crate::foundation::GameSessionId;

pub fn trusted_clock() -> Option<(u64, u64)> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(now) = test_clock::get() {
        return now;
    }
    let time = crate::premium::clock::system_trusted_now()?;
    Some((
        u64::try_from(time.lower_us()).ok()? / 1000,
        u64::try_from(time.upper_us()).ok()? / 1000,
    ))
}

pub fn staff_mute_end_is_active(ends_at: u64) -> bool {
    ends_at != 0 && trusted_clock().is_none_or(|(lower, _)| ends_at > lower)
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_clock {
    // Each PG scenario owns a current-thread runtime on its own OS thread.
    // A missing/future clock in one scenario must not affect another fixture.
    use std::cell::Cell;
    thread_local! {
        static NOW: Cell<Option<Option<(u64, u64)>>> = const { Cell::new(None) };
        static ENFORCEMENT: Cell<Option<bool>> = const { Cell::new(None) };
    }
    pub fn set(now: Option<(u64, u64)>) {
        NOW.set(Some(now));
    }
    pub fn get() -> Option<Option<(u64, u64)>> {
        NOW.get()
    }
    pub fn set_enforcement(enabled: bool) {
        ENFORCEMENT.set(Some(enabled));
    }
    pub fn enforcement() -> Option<bool> {
        ENFORCEMENT.get()
    }
    #[test]
    fn staff_test_clock_overrides_are_isolated_between_scenarios() {
        let available = std::thread::spawn(|| {
            set(Some((1, 1)));
            let unavailable = std::thread::spawn(|| {
                assert_eq!(get(), None);
                set(None);
                assert_eq!(get(), Some(None));
            });
            assert!(unavailable.join().is_ok());
            assert_eq!(get(), Some(Some((1, 1))));
        });
        assert!(available.join().is_ok());
        assert_eq!(get(), None);
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn observe_staff_mute(&self, session: GameSessionId) -> Option<bool> {
        use crate::durability::{DurabilityError, SqlxFailureClass};

        if !self.root.staff_moderation_configured() {
            return Some(false);
        }
        super::AdmissionRetryBudget::for_root(&session, self.root)
            .retry_command_guard(async || {
                self.staff_mute_end_once(session)
                    .await
                    .map_err(|error| match error {
                        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
                            DurabilityError::RootNotReady
                        }
                        error => error,
                    })
            })
            .await
            .ok()
            .flatten()
            .map(staff_mute_end_is_active)
    }

    pub async fn staff_mute_end_once(
        &self,
        session: GameSessionId,
    ) -> Result<Option<u64>, crate::durability::DurabilityError> {
        let Some(fence) =
            super::character_gameplay_fence::current_once(self, session, false).await?
        else {
            return Ok(None);
        };
        self.root
            .staff_mute_for_session(self.character, self.holder, fence.item_fence())
            .await
    }
}
