use super::TestResult;
use crate::durability::DurabilityRoot;
use crate::gameplay_transport::fixture_checkout;
use std::{future::Future, task::Poll};

pub(super) async fn complete_after_holder_turn<T>(
    root: &DurabilityRoot,
    operation: impl Future<Output = T>,
) -> TestResult<T> {
    let held = fixture_checkout(root.checkout_semantic_pass())?;
    let mut operation = std::pin::pin!(DurabilityRoot::with_holder_owner(operation));
    let first = std::future::poll_fn(|cx| Poll::Ready(operation.as_mut().poll(cx))).await;
    assert!(first.is_pending(), "operation must wait for the holder");
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    Ok(operation.await)
}
