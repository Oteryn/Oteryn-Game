//! Restartable coin outbox and expiry/matching. No connected client is required.
use super::*;
use crate::node::{
    runtime_status::workers::{self, Worker},
    scheduler_diagnostics::pass,
};
pub(super) async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    client: Option<crate::native_admission_source::coins::CoinClient>,
    stop: &CancellationToken,
) {
    let Some(mut client) = client else {
        stop.cancelled().await;
        return;
    };
    workers::started(Worker::Coin);
    let mut ticks = tokio::time::interval(Duration::from_secs(1));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if first(ticks.tick(), stop.cancelled()).await.is_none() {
            break;
        }
        let pass = pass(
            Worker::Coin,
            "coin_market_pass",
            Some(Duration::from_secs(1)),
        );
        let success = match root.coin_owner(authority, node, world, None) {
            Ok(owner) => {
                crate::gameplay_transport::reconcile_coin_market(&owner, &mut client).await
            }
            Err(_) => false,
        };
        pass.finish(success);
    }
}
