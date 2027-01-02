//! Core part of `gameplay_transport::atelier::checkout_probe`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityRoot;
use crate::durability::IssuedSemanticPass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Fence,
    Projection,
    GemBuildProjection,
}

tokio::task_local! {
    pub static BUSY: (Read, std::cell::Cell<bool>);
}

pub fn hold(root: &DurabilityRoot, read: Read) -> Option<IssuedSemanticPass> {
    BUSY.try_with(|(selected, fired)| {
        if *selected != read || fired.get() {
            return None;
        }
        let crate::durability::CheckoutOutcome::Acquired(pass) =
            root.checkout_semantic_pass().checkout_outcome()
        else {
            return None;
        };
        fired.set(true);
        Some(pass)
    })
    .ok()
    .flatten()
}

pub async fn release(pass: Option<IssuedSemanticPass>) {
    if let Some(pass) = pass {
        let _ = pass.run(|_, _| Box::pin(async { Ok(()) })).await;
    }
}

/// Runs a read that meets the held pass and waits for its turn. The holder
/// lets go only after the read had its first poll, so the read parks once
/// and must still answer inside its own command budget.
pub async fn beside<T>(held: Option<IssuedSemanticPass>, read: impl Future<Output = T>) -> T {
    tokio::pin!(read);
    if let std::task::Poll::Ready(value) = poll_once(read.as_mut()).await {
        release(held).await;
        return value;
    }
    tokio::join!(read, release(held)).0
}

async fn poll_once<T>(mut read: std::pin::Pin<&mut impl Future<Output = T>>) -> std::task::Poll<T> {
    std::future::poll_fn(|cx| std::task::Poll::Ready(read.as_mut().poll(cx))).await
}
