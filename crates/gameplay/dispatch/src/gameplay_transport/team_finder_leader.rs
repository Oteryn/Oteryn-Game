//! S14a template authoring and S14b/S14c active advertisement lifecycle.
//!
//! Crystal 201189f game.cpp:1422-1426 ends the advertisement on logout. The
//! retained template is durable; PR #2767 Q3B requires a new upsert after relog.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::{DurabilityError, spell_item_transaction as item_tx, team_finder};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::team_finder::{CAPABILITY_TEAM_FINDER_LEADER_V1, LeaderListing};

macro_rules! authority_methods {
    () => {
        fn team_finder_leader(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> impl std::future::Future<Output = Option<bool>> {
            async { Some(false) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn team_finder_leader(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> Option<bool> {
            team_finder_leader::execute(self, admitted, command, listing).await
        }
    };
}
pub(super) use composed_methods;

/// `None` removes the template and active listing; a replay cannot republish it.
pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
    let permit = owner.spell_lane_permit().await?;
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
    // A background read can own the single ready holder. Retry only checkout;
    // once a transaction starts, its unknown outcome must never be re-executed.
    let retry = super::AdmissionRetryBudget::for_command(owner.root);
    let pass = retry
        .retry_unavailable(async || {
            match owner.root.checkout_semantic_pass().checkout_outcome() {
                super::CheckoutOutcome::Acquired(pass) => Ok(pass),
                super::CheckoutOutcome::Busy(_) => Err(super::connection::AdmissionRefusal::Unavailable),
                super::CheckoutOutcome::Failed(error) => {
                    super::report_checkout_failure(&error);
                    Err(super::connection::AdmissionRefusal::Rejected)
                }
            }
        })
        .await
        .ok()?;
    let mut context = owner;
    let outcome = pass.run_with_context(&mut context, move |holder, deadline, owner| {
        Box::pin(async move {
            let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
            if matches!(fence.runtime_scope, crate::foundation::RuntimeScopeRefV1::Channel { .. })
                && let Some(receipt) = team_finder::read_leader_receipt(&mut tx, fence.character_id, command, listing).await.map_err(|_| DurabilityError::Unavailable)?
            {
                permit.check_scope(fence.runtime_scope).map_err(|_| DurabilityError::Unavailable)?;
                item_tx::observe_spell_item_replay(&mut tx, owner.root, owner.character, owner.holder, &fence, command)
                    .await.map_err(|_| DurabilityError::Unavailable)?;
                crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
                return Ok(receipt);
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
            let outcome =
                team_finder::apply_leader_listing_in_transaction(&mut tx, &authority, listing)
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
            crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
            Ok(outcome)
        })
    })
    .await
    .ok()?;
    if outcome.changed {
        let hub = &owner.states.server_messages;
        let text = if listing.is_some() { "The team listing was updated." } else { "The team listing was removed." };
        hub.send_team_finder(admitted.game_session_id, admitted.continuity.connection_generation, text);
        for target in outcome.applicants {
            hub.send_team_finder(target.session, target.connection_generation, text);
        }
    }
    Some(outcome.accepted)
}
