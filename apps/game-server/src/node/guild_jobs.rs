pub use oteryn_gameplay_social::guild::*;

use super::{
    scheduler_diagnostics::SchedulerErrorKind,
    serve::{PROCESS, emit},
    uuid_text,
};
use crate::durability::{
    DurabilityError, DurabilityRoot, SqlxFailureClass,
    character_authority::ReconciledCharacterAuthority, guild::GuildError,
    runtime_scope_assignment::NodeIncarnationProof,
};
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::premium::client::{PremiumSnapshotClient, fresh_nonce};
use oteryn_error_codes::{FieldValue, Level, Line};

pub(crate) struct GuildPremiumJob {
    pub(crate) gate: SpellPremiumCoordinator,
    pub(crate) client: Option<PremiumSnapshotClient>,
}

/// Lost authority or a lost database fails every Guild alike; anything else is this Guild's own.
fn ends_pass(error: &GuildError) -> bool {
    matches!(
        error,
        GuildError::NotCurrent
            | GuildError::Unavailable(
                DurabilityError::Unavailable
                    | DurabilityError::RootNotReady
                    | DurabilityError::RootTaskFailed
                    | DurabilityError::Database(
                        SqlxFailureClass::Transport
                            | SqlxFailureClass::Tls
                            | SqlxFailureClass::Protocol
                            | SqlxFailureClass::Pool
                            | SqlxFailureClass::Runtime
                    )
            )
    )
}

/// One failing Guild is logged and does not hold back the Guilds behind it; the pass still
/// reports the first failure after the last candidate.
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
    let mut failure = None;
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
            emit(
                PROCESS,
                &Line::new(Level::Warn, "node", "guild_premium_failed")
                    .code(SchedulerErrorKind::JobFailed.code())
                    .field("guild", FieldValue::Owned(uuid_text(guild.as_bytes())))
                    .field("error", FieldValue::Owned(error.to_string())),
            );
            if ends_pass(&error) {
                return Err(error);
            }
            failure.get_or_insert(error);
        }
    }
    failure.map_or(Ok(()), Err)
}
