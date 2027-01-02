//! A Task Board request is evidence only after its native owner commits acceptance.
use super::*;
use crate::durability::task_board::{TaskBoardRefusal, proves_quest_step};
use oteryn_gameplay_quests::quest::authored_bindings::task_board_use::TaskBoardUse;
use oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction;

pub(super) async fn admit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    usage: &TaskBoardUse,
) -> StoredResult<bool> {
    let QuestCause::Command(command) = request.cause else {
        return Ok(false);
    };
    if command.game_session_id() != fence.game_session_id {
        return Ok(false);
    }
    // The primary key bounds this read to one immutable native receipt. Queries
    // and other refusals cannot authorize route progress; an offer owned already does.
    let receipt: Option<(serde_json::Value, serde_json::Value, bool)> = sqlx::query_as(
        "SELECT action,refusal,committed_character_revision IS NOT NULL FROM game_task_board_receipts WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND cause_kind='command' AND cause_id=encode($3,'hex')::uuid AND cause_ordinal=$4::text::numeric",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let Some((action, refusal, committed)) = receipt else {
        return Ok(false);
    };
    let action: TaskBoardAction =
        serde_json::from_value(action).map_err(|_| DurabilityError::InvalidStoredState)?;
    let refusal: Option<TaskBoardRefusal> =
        serde_json::from_value(refusal).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok((committed || refusal.is_some())
        && proves_quest_step(&action, refusal.as_ref())
        && usage.programme.accepts(&action))
}
