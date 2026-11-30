//! Settle journal progress inside the transaction owned by the successful action.
use super::{QuestCause, QuestTransitionRequest, persist, request_binding};
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTrackChange, QuestTransition,
    committed_actions::{CommittedAction, bindings},
};
use sqlx::{Postgres, Transaction};

/// The caller holds the Character root lock under the current action fence.
/// Receipt replay and refusal branches must return before invoking this writer.
pub(in crate::durability) async fn advance(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    command: CommandRef,
    action: CommittedAction,
) -> Result<(), DurabilityError> {
    for binding in bindings(action) {
        let state: Option<(String, String, Vec<u8>)> = sqlx::query_as(
            "SELECT c.character_revision::text, s.pinned_content_revision, s.definition_hash
             FROM game_character_roots c
             JOIN game_character_quest_states s USING(character_id)
             JOIN game_character_quest_tracks t USING(character_id,quest_key)
             WHERE c.character_id=encode($1,'hex')::uuid AND s.quest_key=$2
               AND t.track_key=$3 AND t.value=$4 AND s.completed_character_revision IS NULL",
        )
        .bind(character.as_bytes().as_slice())
        .bind(binding.quest)
        .bind(binding.track)
        .bind(binding.before)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((revision, pin, hash)) = state else {
            continue;
        };
        let request = QuestTransitionRequest {
            transition_key: binding.transition.into(),
            cause: QuestCause::Command(command),
        };
        let transition = QuestTransition {
            key: request.transition_key.clone(),
            quest: binding.quest.into(),
            effects: vec![QuestEffect {
                track: binding.track.into(),
                from: QuestComparison::Eq(binding.before),
                effect: QuestEffectKind::Set(binding.after),
            }],
            completes: false,
            experience: None,
            world_change: None,
        };
        persist::persist(
            tx,
            persist::QuestWrite {
                character,
                root_revision: revision
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                request: &request,
                transition: &transition,
                pin: &pin,
                hash: hash
                    .as_slice()
                    .try_into()
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                changes: &[QuestTrackChange {
                    track: binding.track.into(),
                    before: binding.before,
                    after: binding.after,
                }],
                binding: &request_binding(character, &request),
                state_exists: true,
            },
        )
        .await?;
        // The quest guard checks the current root revision. Flush it before
        // another binding for the same action can advance that revision again.
        sqlx::raw_sql(
            "SET CONSTRAINTS game_character_quest_receipt_consistent IMMEDIATE;
             SET CONSTRAINTS game_character_quest_receipt_consistent DEFERRED",
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
