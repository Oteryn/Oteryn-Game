//! World-scoped Guild jobs. Each candidate revalidates current recovery and node assignment.
use crate::domain::guild::GuildId;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::guild::{
    GuildDeadlineOutcome, GuildDisbandJobRequest, GuildDisbandOutcome, GuildError,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::foundation::WorldId;

mod deadlines;
mod disband;
mod failure;
pub use deadlines::{GuildDeadlinePass, run_guild_deadline_pass};
pub use disband::{GuildDisbandPass, run_guild_disband_pass};
pub use failure::GuildPassFailure;

/// One scheduler tick with bounded discovery and a fair pending cursor. Jobs do not acquire
/// Character session authority or infer it from retained operation receipts.
pub async fn run_guild_world_pass(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    cursor: &mut Option<GuildId>,
) -> Result<(), GuildError> {
    let mut failure = GuildPassFailure::default();
    if let Err(error) = root.finish_due_guild_wars(authority, node, world).await {
        failure.keep(error)?;
    }
    if let Err(error) = run_guild_deadline_pass(root, authority, node, world).await {
        failure.keep(error)?;
    }
    let pending = root
        .pending_guild_disbands_after(authority, node, world, *cursor)
        .await?;
    if pending.is_empty() {
        *cursor = None;
        return failure.finish(());
    }
    let last = pending.last().copied();
    let requests = pending
        .into_iter()
        .map(|guild_id| GuildDisbandJobRequest {
            world_id: world,
            guild_id,
        })
        .collect();
    if let Err(error) = run_guild_disband_pass(root, authority, node, world, requests).await {
        failure.keep(error)?;
    }
    *cursor = last;
    failure.finish(())
}

#[cfg(test)]
#[test]
fn world_pass_wires_active_war_termination_before_other_guild_jobs() -> Result<(), &'static str> {
    let source = include_str!("guild.rs")
        .split_once("pub async fn run_guild_world_pass")
        .ok_or("world pass")?
        .1;
    let finish = source
        .find("root.finish_due_guild_wars")
        .ok_or("war end step")?;
    let deadlines = source
        .find("run_guild_deadline_pass")
        .ok_or("deadline step")?;
    assert!(finish < deadlines);
    Ok(())
}
