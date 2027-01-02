//! Bounded house-rent collection for the node's serve lifetime.
use super::{
    runtime_status::workers::{self, Worker},
    scheduler_diagnostics::pass,
};
use crate::durability::{
    DurabilityRoot, character_authority::ReconciledCharacterAuthority,
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_foundation::CancellationToken;
use std::time::Duration;

const PASS_EVERY: Duration = Duration::from_secs(60);
/// A pass refused by a busy database is due again soon, not a whole period later.
const RETRY_AFTER: Duration = Duration::from_secs(5);

pub(super) async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    scope: RuntimeScopeRefV1,
    generation: u64,
    stop: &CancellationToken,
) {
    workers::started(Worker::HouseRent);
    loop {
        let mut pass = pass(Worker::HouseRent, "house_rent_world_pass", Some(PASS_EVERY));
        let mut advanced = 0_u64;
        let mut failed = false;
        for _ in 0..100 {
            let Some(result) = super::cancellation::first(
                root.advance_house_rent(authority, node, scope, generation),
                stop.cancelled(),
            )
            .await
            else {
                return;
            };
            match result {
                Ok(true) => advanced += 1,
                Ok(false) => break,
                Err(error) => {
                    pass.span.field("error", error.to_string());
                    failed = true;
                    break;
                }
            }
        }
        pass.span.field("advanced", advanced);
        let delay = if failed { RETRY_AFTER } else { PASS_EVERY };
        pass.finish_after(!failed, delay);
        if super::cancellation::first(tokio::time::sleep(delay), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}
