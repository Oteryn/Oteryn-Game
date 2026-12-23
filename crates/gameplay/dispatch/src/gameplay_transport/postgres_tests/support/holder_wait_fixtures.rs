//! Runs an operation behind a holder that another owner keeps until the operation waits for it.
use super::{TestResult, debug};
use crate::gameplay_transport::{
    ComposedFreshAdmission, ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration, fixture_checkout,
};
use std::time::Duration;

/// Fails when `work` ends without having waited: it answered while the holder was away.
pub(super) async fn behind_a_busy_holder<T: std::fmt::Debug>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    work: impl Future<Output = T>,
) -> TestResult<T> {
    super::maintain_authority_ready(owner).await;
    let pass = fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
    let (registered, mut registrations) = tokio::sync::mpsc::unbounded_channel();
    let mut work = std::pin::pin!(ROPE_HOLDER_REGISTRATIONS.scope(registered, work));
    let registration = tokio::select! {
        result = &mut work => {
            return Err(format!("the operation ended behind a busy holder: {result:?}").into());
        }
        registration = tokio::time::timeout(Duration::from_secs(10), registrations.recv()) => {
            registration?
        }
    };
    assert_eq!(registration, Some(RopeHolderRegistration::Inner));
    let _ = pass.run(|_, _| Box::pin(async { Ok(()) })).await;
    tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .map_err(Into::into)
}
