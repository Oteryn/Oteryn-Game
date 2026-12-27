//! PrepareDeath rewards ride the source death cursor ahead of ordinary death work.
use super::*;
use crate::content::prepare_death_reward::prepare_death_reward;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome,
    native_kills::{NativeDeathSource, NativeQuestDeath},
};
use std::sync::Arc;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::prepare_reward::PrepareReward;

/// The settlement of a prepared reward, which reaches the admission.
pub(super) trait PrepareRewardSettlement {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), super::KillDrainError>;
}

impl PrepareRewardSettlement for PrepareReward {
    async fn execute(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        action: &PreparedSourceDeathAction,
    ) -> Result<(), super::KillDrainError> {
        if self.players.is_empty() {
            return Ok(());
        }
        let seal = Arc::new(action.begin().clone());
        let rule = prepare_death_reward(seal.definition_key()).ok_or(())?;
        let catalogue = owner.quest_catalogue.as_ref().ok_or(())?;
        for (player, occurrence) in &self.players {
            let fence = match owner.current_quest_fence_durable(player.session).await {
                Ok(Some(fence)) => fence,
                Ok(None) => continue,
                Err(error) => {
                    super::source_death_pending("prepare_reward_fence", "lookup_failed");
                    return Err(error.into());
                }
            };
            if fence.runtime_scope != seal.death_key().runtime_scope()
                || fence.scope_ownership_generation != seal.death_key().scope_ownership_generation()
                || fence.character_id.as_bytes() != player.lease.character_id().as_bytes()
                || fence.character_lease_generation != player.lease.generation()
            {
                continue;
            }
            {
                let runtime = owner.runtime.lock().await;
                if !action.current_for(&runtime) {
                    return Err(super::KillDrainError::local(()));
                }
                if runtime.present_player_lease(player.actor).ok()
                    != Some((player.session, player.lease))
                {
                    continue;
                }
            }
            let death = NativeQuestDeath {
                transition: rule.transition.into(),
                creature: rule.creature.into(),
                observed_revision: fence.expected_character_revision.get(),
                definition_hash: None,
                source: NativeDeathSource::PrepareReward(Arc::clone(&seal)),
            };
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let result = slot
                .commit_native_quest_kill_with_admission(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    QuestCause::CreatureDeath(*occurrence),
                    &death,
                    Arc::clone(catalogue),
                    &owner.premium_coordinator,
                    owner
                        .active_generation
                        .and_then(|generation| generation.native_gameplay()),
                )
                .await;
            drop(slot);
            match result {
                Ok(QuestTransitionOutcome::Committed(_)) => {
                    owner.states.server_messages.send_current(
                        player.session,
                        oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                            rule.notification.into(),
                        ),
                    );
                    owner.schedule_quest_refresh(player.session);
                }
                Ok(QuestTransitionOutcome::AlreadyCommitted(_)) => {
                    owner.schedule_quest_refresh(player.session);
                }
                Ok(
                    QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed,
                )
                | Err(CharacterProgressionError::AuthorityRejected) => {}
                Err(error) => {
                    super::source_death_pending(
                        "prepare_reward_commit",
                        super::heart::progression_error_class(&error),
                    );
                    return Err(error.into());
                }
            }
        }
        Ok(())
    }
}
