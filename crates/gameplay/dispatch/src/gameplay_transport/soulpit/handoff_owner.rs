//! The production adapter uses the same native reservation and durable group owner
//! as other activities. It cannot allocate an Instance or clone Channel authority.
use super::super::ComposedFreshAdmission;
use super::super::connection::UseOutcome;
use super::super::native_activity::NativeActivityOutcome;
use super::SoulpitEntryIntent;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff_owner::NativeSoulpitHandoff;

/// See `SoulpitFixtureDrive`.
#[cfg(test)]
impl oteryn_gameplay_dispatch_core::gameplay_transport::soulpit::handoff_owner::SoulpitFixtureDrive
    for ComposedFreshAdmission<'_, '_, '_>
{
    type Wake = oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::SoulpitWake;
    type Failure =
        oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::SoulpitOwnerPassFailure;

    async fn drive_soulpit(
        &self,
        owner: &NativeSoulpitHandoff,
        now_micros: u64,
        global_tick: bool,
    ) -> Result<Self::Wake, Self::Failure> {
        use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::{
            NativeSoulpitOwner as _, lock_owner_cycle,
        };
        let (cycle, now_micros) = lock_owner_cycle(
            &self.activity_runtimes.soulpit_transitions,
            now_micros,
            || self.owner_now().get(),
        )
        .await;
        owner
            .drive_soulpit_locked(
                &self.activities(),
                now_micros,
                global_tick,
                cycle,
                &mut crate::durability::activity_handoff::soulpit::SoulpitHolderRetry::new(
                    "source_fixture",
                ),
            )
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn soulpit_result(
        &self,
        result: NativeActivityOutcome,
    ) -> Result<Option<UseOutcome>, ()> {
        self.activities().soulpit_result(result)
    }

    pub(in crate::gameplay_transport) async fn enter_shared_soulpit(
        &self,
        request: SoulpitEntryIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        self.activities().enter_shared_soulpit(request).await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod read_retry_tests {
    use crate::durability::activity_handoff::ActivityRefusal;
    use crate::durability::soulpit::SoulpitWriteError;
    use crate::durability::{DurabilityError, SqlxFailureClass};
    use crate::gameplay_transport::AdmissionRetryBudget;
    use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::{
        SoulpitOwnerPassFailure, read_retry_deadline, read_with_budget,
    };
    use std::time::Duration;

    #[test]
    fn soulpit_owner_busy_reads_retry_next_deadline_without_masking_authority_loss() {
        let transient = |error: DurabilityError| {
            SoulpitOwnerPassFailure::new(
                "active_soulpits",
                1,
                None,
                SoulpitWriteError::from(error).into(),
            )
            .transient()
        };
        assert!(transient(DurabilityError::Database(
            SqlxFailureClass::RetryableStatement
        )));
        assert!(!transient(DurabilityError::Database(
            SqlxFailureClass::Database(None)
        )));
        assert!(
            transient(DurabilityError::RootPassDeadlineExceeded),
            "a read deadline is not proof that the Channel owner became stale"
        );
        assert!(transient(DurabilityError::RootNotReady));
        assert!(
            transient(DurabilityError::Unavailable),
            "an unobserved fence needs another read"
        );
        assert!(!transient(DurabilityError::InvalidStoredState));
        assert!(!transient(DurabilityError::CommitOutcomeUnknown));
        assert_eq!(read_retry_deadline(1_000, None), Some(11_000));
        assert_eq!(read_retry_deadline(1_000, Some(5_000)), Some(5_000));
    }

    #[test]
    fn soulpit_command_reads_retry_only_busy_root_under_existing_budget() -> Result<(), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|error| format!("{error:?}"))?;
        runtime.block_on(async {
            tokio::time::pause();
            let budget = AdmissionRetryBudget {
                deadline: tokio::time::Instant::now() + Duration::from_secs(1),
                backoff: Duration::from_millis(50),
                retry_holder: true,
                stale_rounds: 1,
                root: None,
                _foreground: None,
                waiter: std::sync::OnceLock::new(),
            };
            let mut calls = 0;
            let result = read_with_budget(&budget, async || {
                calls += 1;
                if calls == 1 {
                    Err(DurabilityError::RootNotReady)
                } else {
                    Ok(7)
                }
            })
            .await;
            assert_eq!(result, Ok(7));
            assert_eq!(calls, 2);
            let mut calls = 0;
            let result = read_with_budget::<()>(&budget, async || {
                calls += 1;
                Err(DurabilityError::Unavailable)
            })
            .await;
            assert_eq!(result, Err(ActivityRefusal::AuthorityRejected));
            assert_eq!(calls, 1);
        });
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod clock_contention_tests {
    use crate::domain::soulpit::SoulpitEncounter;
    use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::handoff_owner::lock_owner_cycle;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };
    use tokio::sync::{Mutex, oneshot};

    #[test]
    fn soulpit_tick_clock_waits_for_entry_transition() -> Result<(), String> {
        contention(false)
    }

    #[test]
    fn soulpit_tick_clock_waits_for_exit_transition() -> Result<(), String> {
        contention(true)
    }

    fn contention(exit: bool) -> Result<(), String> {
        fn debug(error: impl std::fmt::Debug) -> String {
            format!("{error:?}")
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(debug)?;
        runtime.block_on(async {
            let gate = Arc::new(Mutex::new(()));
            let clock = Arc::new(AtomicU64::new(100));
            let encounter = Arc::new(Mutex::new(if exit {
                Some(SoulpitEncounter::new(100, &[0, 1]).map_err(debug)?)
            } else {
                None
            }));
            let held = gate.lock().await;
            let (queued, waiting) = oneshot::channel();
            let tick_gate = Arc::clone(&gate);
            let tick_clock = Arc::clone(&clock);
            let tick_encounter = Arc::clone(&encounter);
            let tick = tokio::spawn(async move {
                queued
                    .send(())
                    .map_err(|_| "clock waiter receiver closed".to_string())?;
                let (_guard, now) =
                    lock_owner_cycle(&tick_gate, 100, || tick_clock.load(Ordering::SeqCst)).await;
                tick_encounter
                    .lock()
                    .await
                    .as_mut()
                    .ok_or("entry encounter")?
                    .advance(now)
                    .map_err(debug)?;
                Ok::<_, String>(now)
            });
            // On this current-thread runtime, the waiter reaches the held gate before
            // this receiver resumes. No guessed sleep controls the contention.
            waiting.await.map_err(debug)?;
            if exit {
                encounter
                    .lock()
                    .await
                    .as_mut()
                    .ok_or("exit encounter")?
                    .leave(1, 200)
                    .map_err(debug)?;
            } else {
                *encounter.lock().await = Some(SoulpitEncounter::new(200, &[0, 1]).map_err(debug)?);
            }
            clock.store(200, Ordering::SeqCst);
            drop(held);
            assert_eq!(tick.await.map_err(debug)??, 200);
            // Existing trusted PG scenarios can advance a future owner deadline without
            // sleeping. Preserve that lower bound while taking the fresh clock sample.
            let (_guard, now) = lock_owner_cycle(&gate, 300, || clock.load(Ordering::SeqCst)).await;
            assert_eq!(now, 300);
            Ok(())
        })
    }
}
