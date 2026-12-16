//! S14a template authoring and S14b/S14c active advertisement lifecycle.
//!
//! Crystal 201189f game.cpp:1422-1426 ends the advertisement on logout. The
//! retained template is durable; PR #2767 Q3B requires a new upsert after relog.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::durability::command_replay::{CommittedCommandFamily, CommittedCommandKey};
use crate::durability::{DurabilityError, spell_item_transaction as item_tx, team_finder};
use crate::foundation::{CommandId, CommandRef, GameSessionId};
use oteryn_protocol_oteryn::team_finder::{CAPABILITY_TEAM_FINDER_LEADER_V1, LeaderListing};

macro_rules! authority_methods {
    () => {
        fn team_finder_is_premium(
            &self,
            _session: $crate::foundation::GameSessionId,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }

        fn team_finder_leader(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> impl std::future::Future<Output = Option<bool>> {
            async { Some(false) }
        }
        fn retire_lapsed_team_finder_listing(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _already_retired: bool,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn team_finder_is_premium(&self, session: $crate::foundation::GameSessionId) -> bool {
            self.session_premium_gate(session).await.premium_current()
        }

        async fn team_finder_leader(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> Option<bool> {
            team_finder_leader::execute(self, admitted, command, listing).await
        }
        async fn retire_lapsed_team_finder_listing(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            already_retired: bool,
        ) -> bool {
            team_finder_leader::retire_lapsed(self, admitted, already_retired).await
        }
    };
}
pub(super) use composed_methods;

/// Computed in the original transaction, before a COMMIT reply can be lost.
#[derive(Clone)]
pub(super) struct TeamFinderNotice {
    pub(super) actor_text: &'static str,
    pub(super) peer_text: &'static str,
    pub(super) peers: Vec<team_finder::Target>,
    pub(super) legacy: Option<(crate::foundation::GameSessionId, &'static str)>,
}

impl TeamFinderNotice {
    pub(super) fn publish(
        self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
    ) {
        let hub = &owner.states.server_messages;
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
            owner.states.chat.push_party_spell_feedback(session, text);
        }
    }
}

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
    let permit = super::flag_lane_checkout(owner.try_spell_lane_permit().await.checkout_outcome())?;
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
    let key = CommittedCommandKey {
        command,
        fence,
        family: CommittedCommandFamily::TeamFinderLeader,
    };
    owner
        .states
        .command_ingress
        .retain_committed_receipt(&admitted, key);
    let pass = super::flag_lane_checkout(owner.root.checkout_semantic_pass().checkout_outcome())?;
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
                owner.states.command_ingress.remember_team_finder_notice(
                    &admitted,
                    key,
                    notice.clone(),
                );
                crate::durability::party_kill_xp::commit_party_kill_transaction(tx, deadline)
                    .await?;
                Ok((outcome.accepted, notice))
            })
        })
        .await
        .ok()?;
    let (accepted, notice) = outcome;
    if let Some(notice) = owner
        .states
        .command_ingress
        .take_team_finder_notice(key)
        .or(notice)
        && accepted
    {
        notice.publish(owner, admitted);
    }
    Some(accepted)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn team_finder_premium_current(&self, session: GameSessionId) -> bool {
        self.session_account(session)
            .zip(self.premium_coordinator)
            .is_some_and(|(account, premium)| premium.current_premium(account))
    }

    pub(super) fn team_finder_premium_accounts(&self) -> Vec<Vec<u8>> {
        let Some(premium) = self.premium_coordinator else {
            return Vec::new();
        };
        self.states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .accounts()
            .filter(|&account| premium.current_premium(account))
            .map(|account| account.to_vec())
            .collect()
    }
}

pub(super) async fn retire_lapsed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
        owner.session_account(admitted.game_session_id),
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
