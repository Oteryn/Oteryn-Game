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
    stop: &CancellationToken,
) {
    let mut client = match crate::native_admission_source::coins::CoinClient::configured() {
        Ok(Some(client)) => client,
        Ok(None) => {
            stop.cancelled().await;
            return;
        }
        Err(_) => {
            workers::started(Worker::Coin);
            pass(Worker::Coin, "coin_configuration", None).finish(false);
            stop.cancelled().await;
            return;
        }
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
