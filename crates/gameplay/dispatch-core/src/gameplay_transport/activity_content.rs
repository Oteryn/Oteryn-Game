//! Core part of `gameplay_transport::activity_content`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use crate::durability::runtime_scope_assignment::AssignmentError;
use crate::durability::runtime_scope_assignment::RuntimeScopeAssignment;
use crate::foundation::RuntimeScopeRefV1;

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
}

impl<'a, 'f, 's> AdmissionOwners<'a, 'f, 's> {
    pub async fn read_activity_assignment(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> Result<Option<RuntimeScopeAssignment>, AssignmentError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(Some(error)) = ASSIGNMENT_READ_FAILURES.try_with(|(fault, failures)| {
            use crate::durability::DurabilityError;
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
