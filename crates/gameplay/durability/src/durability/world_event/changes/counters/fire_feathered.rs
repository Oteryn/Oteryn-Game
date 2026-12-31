//! Native Guardian NPC completion joins the existing quest and counter receipt.
use super::{CounterKind, Credit, CreditAuthority, CreditEvent, CreditOutcome};
use crate::durability::{DurabilityError, quest_state::QuestCause};
use crate::foundation::{CharacterId, RuntimeScopeRefV1};
use oteryn_gameplay_quests::quest::{QuestTrackChange, fire_feathered_native};
use sqlx::{Postgres, Transaction};
#[allow(
    clippy::too_many_arguments,
    reason = "independent current authority and immutable quest occurrence are explicit"
)]
pub(crate) async fn credit_completed(
    tx: &mut Transaction<'_, Postgres>,
    authority: &CreditAuthority,
    scope: RuntimeScopeRefV1,
    character: CharacterId,
    epoch: u64,
    cause: QuestCause,
    changes: &[QuestTrackChange],
) -> Result<CreditOutcome, DurabilityError> {
    let QuestCause::Command(command) = cause else {
        return Ok(CreditOutcome::Refused);
    };
    if !fire_feathered_native::completed(changes) {
        return Ok(CreditOutcome::Refused);
    }
    let Some(day) = super::super::load(tx, scope.world_id(), epoch).await? else {
        return Ok(CreditOutcome::Refused);
    };
    if day.counter_stages[CounterKind::FireFeathered.index()] != fire_feathered_native::AWAKE_STAGE
    {
        return Ok(CreditOutcome::Refused);
    }
    let mut occurrence = scope.world_id().as_bytes().to_vec();
    occurrence.extend_from_slice(command.game_session_id().as_bytes());
    occurrence.extend_from_slice(&command.command_id().get().to_be_bytes());
    super::credit(
        tx,
        authority,
        &CreditEvent {
            source_kind: 4,
            occurrence,
            credits: vec![(CounterKind::FireFeathered, Credit::MissionComplete)],
            counter_generations: day.counter_generations,
            occurred_at_ms: 0,
            character: Some(character),
        },
    )
    .await
}

/// Hold the active epoch and counter through the Guardian's item exchange.
pub(crate) async fn interrupts(
    tx: &mut Transaction<'_, Postgres>,
    scope: RuntimeScopeRefV1,
    reward: &str,
) -> Result<bool, DurabilityError> {
    if reward == fire_feathered_native::INTERRUPTED_REWARD {
        use oteryn_gameplay_world_change::counter::CounterState;
        let state: Option<sqlx::types::Json<CounterState>> = sqlx::query_scalar(
            "SELECT c.state FROM game_world_change_counters c
             JOIN game_world_reset_active a USING (world_id,reset_epoch)
             WHERE c.world_id=encode($1,'hex')::uuid AND c.change_key=$2 FOR SHARE OF c,a",
        )
        .bind(scope.world_id().as_bytes().as_slice())
        .bind(CounterKind::FireFeathered.key())
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(sqlx::types::Json(counter)) = state {
            counter
                .validate(CounterKind::FireFeathered)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if counter.stage == fire_feathered_native::AWAKE_STAGE && !counter.condition {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
