//! S14a template authoring and S14b/S14c active advertisement lifecycle.
//!
//! Crystal 201189f game.cpp:1422-1426 ends the advertisement on logout. The
//! retained template is durable; PR #2767 Q3B requires a new upsert after relog.
use crate::durability::{DurabilityError, spell_item_transaction as item_tx, team_finder};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::host::{AdmittedSession, SocialHost, SocialOwner};
use oteryn_protocol_oteryn::team_finder::{CAPABILITY_TEAM_FINDER_LEADER_V1, LeaderListing};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::team_finder_leader::TeamFinderNotice;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Withholds the COMMIT reply of the Team Finder command with this id.
    pub static STALL_TEAM_FINDER_COMMIT: u64;
}

/// Commits a Team Finder transaction.
pub async fn commit(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    deadline: tokio::time::Instant,
    _command_id: u64,
) -> Result<(), DurabilityError> {
    let commit = crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline);
    #[cfg(any(test, feature = "test-support"))]
    if STALL_TEAM_FINDER_COMMIT
        .try_with(|id| *id == _command_id)
        .unwrap_or(false)
    {
        return crate::durability::with_stalled_commit_response(commit)
            .await
            .0;
    }
    commit.await
}

/// The delivery of a team finder notice, which reaches the social owner.
pub trait TeamFinderNoticeDelivery: Sized {
    fn publish(
        self,
        owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
        admitted: AdmittedSession,
    );
}

impl TeamFinderNoticeDelivery for TeamFinderNotice {
    fn publish(
        self,
        owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
        admitted: AdmittedSession,
    ) {
        let hub = owner.host.server_messages();
        let mut notified = false;
        for target in self.peers {
            notified |=
                hub.send_team_finder(target.session, target.connection_generation, self.peer_text);
        }
        if !self.actor_text.is_empty() {
            hub.send_team_finder(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
                self.actor_text,
            );
        }
        if !notified && let Some((session, text)) = self.legacy {
            owner.host.chat().push_party_spell_feedback(session, text);
        }
    }
}

/// `None` removes the template and active listing; a replay cannot republish it.
pub async fn execute(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    admitted: AdmittedSession,
    command_id: u64,
    listing: Option<LeaderListing>,
) -> Option<bool> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_TEAM_FINDER_LEADER_V1)
    {
        return Some(false);
    }
    let fence = admitted.item_fence?;
    let content = owner.active_generation?.native_gameplay()?;
    let permit = crate::gameplay_transport::host::flag_lane_checkout(
        owner.host.try_spell_lane_permit().await.checkout_outcome(),
    )?;
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
    let pass = crate::gameplay_transport::host::flag_lane_checkout(
        owner.root.checkout_semantic_pass().checkout_outcome(),
    )?;
    let mut context = owner;
    let outcome = pass
        .run_with_context(&mut context, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                if matches!(
                    fence.runtime_scope,
                    crate::foundation::RuntimeScopeRefV1::Channel { .. }
                ) && let Some(receipt) =
                    team_finder::read_leader_receipt(&mut tx, fence.character_id, command, listing)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?
                {
                    permit
                        .check_scope(fence.runtime_scope)
                        .map_err(|_| DurabilityError::Unavailable)?;
                    item_tx::observe_spell_item_replay(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline)
                        .await?;
                    return Ok((receipt.accepted, None));
                }
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    &permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence,
                    command,
                    content.source_digest(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let outcome = team_finder::apply_leader_listing_in_transaction(
                    &mut tx,
                    &authority,
                    listing,
                    || owner.team_finder_premium_current(admitted.game_session_id),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let notice = outcome.changed.then(|| {
                    let text = if listing.is_some() {
                        "The team listing was updated."
                    } else {
                        "The team listing was removed."
                    };
                    TeamFinderNotice {
                        actor_text: text,
                        peer_text: text,
                        peers: outcome.applicants,
                        legacy: None,
                    }
                });
                owner
                    .host
                    .remember_team_finder_notice(admitted, command_id, notice.clone());
                crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline)
                    .await?;
                Ok((outcome.accepted, notice))
            })
        })
        .await
        .ok()?;
    let (accepted, notice) = outcome;
    if let Some(notice) = owner
        .host
        .take_team_finder_notice(admitted, command_id)
        .or(notice)
        && accepted
    {
        notice.publish(owner, admitted);
    }
    Some(accepted)
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    pub fn team_finder_premium_current(&self, session: GameSessionId) -> bool {
        self.host
            .session_account(session)
            .zip(self.premium_coordinator)
            .is_some_and(|(account, premium)| premium.current_premium(account))
    }
}

pub async fn retire_lapsed(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    admitted: AdmittedSession,
    already_retired: bool,
) -> bool {
    if already_retired {
        return true;
    }
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_TEAM_FINDER_LEADER_V1)
    {
        return false;
    }
    let (Some(fence), Some(premium), Some(account)) = (
        admitted.item_fence,
        owner.premium_coordinator,
        owner.host.session_account(admitted.game_session_id),
    ) else {
        return false;
    };
    if fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
        || !premium.premium_entitlement_ended(account)
    {
        return false;
    }
    // Idle best-effort work: a busy holder retries on a later probe.
    let crate::durability::CheckoutOutcome::Acquired(pass) =
        owner.root.checkout_semantic_pass().checkout_outcome()
    else {
        return false;
    };
    let mut context = owner;
    pass.run_with_context(&mut context, move |holder, deadline, owner| {
        Box::pin(async move {
            let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
            let retired = team_finder::deactivate_lapsed_listing_in_transaction(
                &mut tx,
                owner.root,
                owner.character,
                owner.holder,
                &fence,
                || {
                    owner
                        .premium_coordinator
                        .is_some_and(|premium| premium.premium_entitlement_ended(account))
                },
            )
            .await?;
            crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
            Ok(retired)
        })
    })
    .await
    .unwrap_or(false)
}
