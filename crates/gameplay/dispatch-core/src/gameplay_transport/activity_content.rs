//! Core part of `gameplay_transport::activity_content`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionRetryBudget;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::durability::content_activation::ContentActivationRecord;
use crate::durability::runtime_scope_assignment::AssignmentError;
use crate::durability::runtime_scope_assignment::RuntimeScopeAssignment;
use crate::foundation::ChannelId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::WorldId;
use crate::gameplay_transport::AdmissionOwners;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static ASSIGNMENT_READ_FAILURES: (AssignmentReadFault, std::cell::Cell<usize>);
    pub static ASSIGNMENT_READ_PAUSE: std::sync::Arc<tokio::sync::Barrier>;
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AssignmentReadFault {
    UnavailableOnce,
    UnavailableOnceThenActivation,
    Unavailable,
    InvalidStoredState,
    /// The first read of the room registration, after the content was published.
    RegistrationUnavailableOnce,
}

/// Fail the first registration read of a room, as a busy database would.
#[cfg(any(test, feature = "test-support"))]
pub fn registration_read_fault() -> Option<crate::durability::DurabilityError> {
    ASSIGNMENT_READ_FAILURES
        .try_with(|(fault, failures)| {
            (*fault == AssignmentReadFault::RegistrationUnavailableOnce && failures.get() == 0)
                .then(|| {
                    failures.set(1);
                    crate::durability::DurabilityError::RootNotReady
                })
        })
        .ok()
        .flatten()
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub async fn read_activity_assignment(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> Result<Option<RuntimeScopeAssignment>, AssignmentError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(Some(error)) = ASSIGNMENT_READ_FAILURES.try_with(|(fault, failures)| {
            use crate::durability::DurabilityError;
            if *fault == AssignmentReadFault::RegistrationUnavailableOnce {
                return None;
            }
            if matches!(
                fault,
                AssignmentReadFault::UnavailableOnce
                    | AssignmentReadFault::UnavailableOnceThenActivation
            ) && failures.get() != 0
            {
                return None;
            }
            failures.set(failures.get() + 1);
            Some(match fault {
                AssignmentReadFault::UnavailableOnce
                | AssignmentReadFault::UnavailableOnceThenActivation
                | AssignmentReadFault::RegistrationUnavailableOnce
                | AssignmentReadFault::Unavailable => DurabilityError::RootNotReady,
                AssignmentReadFault::InvalidStoredState => DurabilityError::InvalidStoredState,
            })
        }) {
            return Err(AssignmentError::Unavailable(error));
        }
        let assignment = self.root.read_runtime_scope_assignment(scope).await?;
        #[cfg(any(test, feature = "test-support"))]
        if assignment.is_some()
            && let Ok(pause) = ASSIGNMENT_READ_PAUSE.try_with(std::sync::Arc::clone)
        {
            pause.wait().await;
            pause.wait().await;
        }
        Ok(assignment)
    }
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub fn check_activity_retry_deadline(
        retry: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<(), ActivityRefusal> {
        if let Some(budget) = retry {
            budget.check_deadline().map_err(|_| ActivityRefusal::Busy)?;
        }
        Ok(())
    }

    pub async fn load_activity_assignment(
        &self,
        scope: RuntimeScopeRefV1,
        retry: Option<&AdmissionRetryBudget<'_>>,
    ) -> Result<Option<RuntimeScopeAssignment>, ActivityRefusal> {
        Self::check_activity_retry_deadline(retry)?;
        self.read_activity_assignment(scope)
            .await
            .map_err(|error| match error {
                AssignmentError::Unavailable(error) if error.is_holder_unavailable() => {
                    ActivityRefusal::Busy
                }
                _ => ActivityRefusal::AuthorityRejected,
            })
    }

    pub async fn read_activity_activation(
        &self,
        world_id: WorldId,
        channel_id: ChannelId,
    ) -> Result<Option<ContentActivationRecord>, crate::durability::DurabilityError> {
        #[cfg(any(test, feature = "test-support"))]
        if ASSIGNMENT_READ_FAILURES
            .try_with(|(fault, failures)| {
                if *fault == AssignmentReadFault::UnavailableOnceThenActivation
                    && failures.get() == 1
                {
                    failures.set(2);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false)
        {
            return Err(crate::durability::DurabilityError::RootNotReady);
        }
        self.root
            .read_current_content_activation(world_id, channel_id)
            .await
    }
}
