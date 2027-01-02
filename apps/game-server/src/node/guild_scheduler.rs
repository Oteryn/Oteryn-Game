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
        // A busy write connection cut the pass short: a leader must not wait another minute for
        // the disband that it held back.
        let busy = matches!(
            &result,
            Err(crate::durability::guild::GuildError::Unavailable(error))
                if error.is_holder_unavailable()
        );
        let wait = Duration::from_secs(if busy { 5 } else { 60 });
        if super::cancellation::first(tokio::time::sleep(wait), stop.cancelled())
            .await
            .is_none()
        {
            return;
        }
    }
}

/// Run the daily observation independently so a slow Premium pull does not delay other Guild jobs.
pub(super) async fn run_premium(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    premium: &super::guild_jobs::GuildPremiumJob,
    stop: &CancellationToken,
) {
    loop {
        let mut span = super::scheduler_diagnostics::job(
            oteryn_error_codes::Level::Info,
            "guild_premium_pass",
        );
        match super::cancellation::first(
            super::guild_jobs::run_premium_pass(root, authority, node, world, premium),
            stop.cancelled(),
        )
        .await
        {
            Some(Ok(())) => span.set_outcome("ok"),
            Some(Err(_)) => {
                span.set_outcome("retry");
                span.set_code(super::scheduler_diagnostics::SchedulerErrorKind::JobFailed.code());
            }
            None => {
                span.set_outcome("cancelled");
                return;
            }
        }
        drop(span);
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
