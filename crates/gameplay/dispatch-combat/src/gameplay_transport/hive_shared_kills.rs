//! The existing native death queue credits the personal Kollos objective only.

use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceRewardOccurrence,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
use oteryn_gameplay_quests::quest::shared_world_progress;

/// Called by DurableKillSettle for its independently checked queue principal.
/// Source death identity, frozen creature and current Character fence are supplied
/// by that existing owner; client commands cannot choose a kill objective.
pub async fn settle(
    admission: &CombatOwner<'_, '_, '_, '_, impl CombatHost>,
    entry: &PendingKillSettlement,
    fence: CurrentCharacterGameplayFence,
) -> Result<(), CharacterProgressionError> {
    let Some(key) = shared_world_progress::kill_objective(&entry.creature) else {
        return Ok(());
    };
    let Some(catalogue) = &admission.quest_catalogue else {
        return Ok(());
    };
    let occurrence = ExperienceRewardOccurrence::from_bytes(entry.facts.occurrence)?;
    let mut slot = admission
        .revision_sequencer
        .acquire(fence.character_id)
        .await;
    let outcome = slot
        .commit_quest_transition(
            admission.root,
            admission.character,
            admission.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::CreatureDeath(occurrence),
            },
            std::sync::Arc::clone(catalogue),
        )
        .await;
    drop(slot);
    match outcome {
        Ok(QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_)) => {
            admission.host.schedule_quest_refresh(fence.game_session_id);
            Ok(())
        }
        Ok(QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed) => Ok(()),
        Err(error) => {
            admission.host.schedule_quest_refresh(fence.game_session_id);
            Err(error)
        }
    }
}
