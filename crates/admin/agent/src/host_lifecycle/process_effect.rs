//! The local process stop effect. The executor binds the current drain/save
//! receipt to the expected invocation, fences it and journals issuance before
//! calling this module. Restart uses this stop boundary before a
//! separate start and readiness check.

use super::systemd::{self, UnitCall, UnitState, UnitVerb};
use tokio::time::Instant;

#[derive(Debug, PartialEq, Eq)]
pub enum StopOutcome {
    NotIssued(StopRefusal),
    ReadFailed,
    IssuedUnknown,
    Committed { stopped_invocation: String },
}

#[derive(Debug, PartialEq, Eq)]
pub enum StopRefusal {
    EvidenceChanged,
    InvocationChanged,
    Deadline,
    SupervisorUnavailable,
}

/// Stop a drain-and-save-authorized unit incarnation through the installed
/// restricted local helper. This lower-level effect never authorizes an ADM
/// request and does not start or kill a replacement process.
pub(super) async fn stop_saved_invocation(
    expected_invocation: &str,
    deadline: Instant,
    use_sudo: bool,
) -> StopOutcome {
    stop_with(
        expected_invocation,
        deadline,
        systemd::observe,
        |deadline| systemd::invoke(UnitVerb::Stop, deadline, use_sudo),
    )
    .await
}

async fn stop_with(
    expected_invocation: &str,
    deadline: Instant,
    observe: impl AsyncFn(Instant) -> Result<UnitState, ()>,
    issue: impl AsyncFnOnce(Instant) -> UnitCall,
) -> StopOutcome {
    if Instant::now() >= deadline {
        return StopOutcome::NotIssued(StopRefusal::Deadline);
    }
    let invocation = match observe(deadline).await {
        Ok(UnitState::Running(invocation)) if invocation == expected_invocation => invocation,
        Ok(_) => return StopOutcome::NotIssued(StopRefusal::InvocationChanged),
        Err(()) => return StopOutcome::ReadFailed,
    };
    if Instant::now() >= deadline {
        return StopOutcome::NotIssued(StopRefusal::Deadline);
    }
    match issue(deadline).await {
        UnitCall::NotIssued => StopOutcome::NotIssued(StopRefusal::SupervisorUnavailable),
        UnitCall::IssuedUnknown => StopOutcome::IssuedUnknown,
        UnitCall::Acknowledged => match observe(deadline).await {
            Ok(UnitState::Stopped) => StopOutcome::Committed {
                stopped_invocation: invocation,
            },
            Ok(_) | Err(()) => StopOutcome::IssuedUnknown,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Duration};

    #[tokio::test]
    async fn changed_invocation_refuses_before_any_stop_call() {
        let issued = Cell::new(false);
        let result = stop_with(
            "drained",
            Instant::now() + Duration::from_secs(2),
            async |_| Ok(UnitState::Running("replacement".into())),
            async |_| {
                issued.set(true);
                UnitCall::Acknowledged
            },
        )
        .await;
        assert_eq!(
            result,
            StopOutcome::NotIssued(StopRefusal::InvocationChanged)
        );
        assert!(!issued.get());
    }

    #[tokio::test]
    async fn stop_job_requires_confirmed_exit_before_committing() {
        let observe = |confirmed_exit| async move {
            let issued = Cell::new(false);
            stop_with(
                "drained",
                Instant::now() + Duration::from_secs(2),
                async |_| {
                    if issued.get() && confirmed_exit {
                        Ok(UnitState::Stopped)
                    } else {
                        Ok(UnitState::Running("drained".into()))
                    }
                },
                async |_| {
                    issued.set(true);
                    UnitCall::Acknowledged
                },
            )
            .await
        };
        assert_eq!(
            observe(true).await,
            StopOutcome::Committed {
                stopped_invocation: "drained".into()
            }
        );
        assert_eq!(observe(false).await, StopOutcome::IssuedUnknown);
    }
}
