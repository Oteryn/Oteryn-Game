pub use oteryn_gameplay_social::guild::*;

use crate::durability::{
    DurabilityRoot, character_authority::ReconciledCharacterAuthority, guild::GuildError,
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::premium::client::{PremiumSnapshotClient, fresh_nonce};

pub(crate) struct GuildPremiumJob {
    pub(crate) gate: SpellPremiumCoordinator,
    pub(crate) client: Option<PremiumSnapshotClient>,
}

pub(crate) async fn run_premium_pass(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    world: WorldId,
    premium: &GuildPremiumJob,
) -> Result<(), GuildError> {
    // An empty batch still settles deployment activation before any account pull.
    if !premium
        .gate
        .with_premium_batch_gate(&[], |_, tx| Box::pin(async move { tx.is_none() }))
        .await?
    {
        return Ok(());
    }
    let consumer = premium.gate.consumer();
    let mut failure = GuildPassFailure::default();
    for candidate in root
        .guild_premium_candidates(authority, node, world)
        .await?
    {
        if let Some(client) = &premium.client {
            // Leadership can be entirely offline. Fetch fresh proofs using the job's own
            // consumer so these pulls do not disturb session refresh or release.
            for accounts in candidate.accounts.chunks(16) {
                let mut pulls = tokio::task::JoinSet::new();
                for &account in accounts {
                    let client = client.clone();
                    pulls.spawn(async move {
                        let nonce = fresh_nonce()?;
                        let body = client.pull(account, &nonce).await.ok()?;
                        Some((account, nonce, body))
                    });
                }
                while let Some(pull) = pulls.join_next().await {
                    if let Ok(Some((account, nonce, body))) = pull {
                        let _ = consumer.ingest(root, account, &nonce, &body).await;
                    }
                }
            }
        }
        let result = root
            .observe_guild_premium(authority, node, world, &candidate, &premium.gate)
            .await;
        let guild = candidate.guild();
        for account in candidate.accounts {
            consumer.release(account);
        }
        if let Err(error) = result {
            failure.record("premium", guild, error)?;
        }
    }
    failure.finish(())
}
