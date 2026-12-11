//! GUILD-1: run the real bounded World pass for the node serve lifetime.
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

pub(super) async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    stop: &CancellationToken,
) {
    let mut cursor = None;
    workers::started(Worker::Guild);
    loop {
        let pass = pass(
            Worker::Guild,
            "guild_world_pass",
            Some(Duration::from_secs(60)),
        );
        let Some(result) = super::cancellation::first(
            super::guild_jobs::run_guild_world_pass(root, authority, node, world, &mut cursor),
            stop.cancelled(),
        )
        .await
        else {
            return;
        };
        pass.finish(result.is_ok());
        if super::cancellation::first(
            tokio::time::sleep(Duration::from_secs(60)),
            stop.cancelled(),
        )
        .await
        .is_none()
        {
            return;
        }
    }
}
