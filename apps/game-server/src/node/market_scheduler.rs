//! Bounded World Market recovery jobs run for the node's serve lifetime.
use super::{
    runtime_status::workers::{self, Worker},
    scheduler_diagnostics::pass,
};
use crate::durability::{
    DurabilityRoot, character_authority::ReconciledCharacterAuthority,
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::WorldId;
use oteryn_foundation::CancellationToken;
use std::time::Duration;

pub(crate) const POLL_INTERVAL: Duration = Duration::from_secs(60);
/// The steps of one pass.
const STEPS: u64 = 100;
/// The pause after a pass that found more than it may do at once.
const BACKLOG_INTERVAL: Duration = Duration::from_secs(1);

pub(super) async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    stop: &CancellationToken,
) {
    workers::started(Worker::Market);
    loop {
        let mut pass = pass(Worker::Market, "market_world_pass", Some(POLL_INTERVAL));
        let mut advanced = 0_u64;
        let mut failed = false;
        for _ in 0..STEPS {
            let Some(result) = super::cancellation::first(
                root.advance_market(authority, node, world),
                stop.cancelled(),
            )
            .await
            else {
                return;
            };
            match result {
                Ok(true) => advanced += 1,
                Ok(false) => break,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        pass.span.field("advanced", advanced);
        pass.finish(!failed);
        let pause = if advanced == STEPS {
            BACKLOG_INTERVAL
        } else {
            POLL_INTERVAL
        };
        if super::cancellation::first(tokio::time::sleep(pause), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}
