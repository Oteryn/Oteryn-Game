//! PrepareDeath rewards ride the source death cursor ahead of ordinary death work.

use crate::content::prepare_death_reward::prepare_death_reward;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::native_kills::{NativeDeathSource, NativeQuestDeath};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::PreparedSourceDeathAction;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::prepare_reward::PrepareReward;
use std::sync::Arc;

pub async fn execute(
    reward: &PrepareReward,
    owner: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    action: &PreparedSourceDeathAction,
) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError> {
    if reward.players.is_empty() {
        return Ok(());
    }
    let seal = Arc::new(action.begin().clone());
    let rule = prepare_death_reward(seal.definition_key()).ok_or(())?;
    let catalogue = owner.quest_catalogue.as_ref().ok_or(())?;
    for (player, occurrence) in &reward.players {
        let fence = match owner.current_quest_fence_durable(player.session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => continue,
            Err(error) => {
                crate::gameplay_transport::source_death::source_death_pending(
                    "prepare_reward_fence",
                    "lookup_failed",
                );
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
                return Err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(()));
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
                owner.host.schedule_quest_refresh(player.session);
            }
            Ok(QuestTransitionOutcome::AlreadyCommitted(_)) => {
                owner.host.schedule_quest_refresh(player.session);
            }
            Ok(QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed)
            | Err(CharacterProgressionError::AuthorityRejected) => {}
            Err(error) => {
                crate::gameplay_transport::source_death::source_death_pending(
                    "prepare_reward_commit",
                    crate::gameplay_transport::source_death::heart::progression_error_class(&error),
                );
                return Err(error.into());
            }
        }
    }
    Ok(())
}
