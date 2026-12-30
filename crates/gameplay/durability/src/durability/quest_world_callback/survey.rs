//! Live survey custody and calibration inside the Character quest transaction.
use super::{CurrentCharacterGameplayFence, DurabilityError, SurveyUse};
use oteryn_gameplay_quests::quest::{
    QuestTrackChange,
    world_callbacks::{
        Offering,
        survey::{SurveyRole, SurveyTool, encode},
    },
};
use oteryn_protocol_oteryn::world_object::{UseTarget, decode_use_intent_target};

pub(super) enum UseResult {
    Refused,
    Detected,
    Offering(Offering),
}

pub(super) async fn evaluate(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    tool: &SurveyTool,
    use_: &SurveyUse,
    changes: &mut [QuestTrackChange],
) -> Result<UseResult, DurabilityError> {
    let intent = decode_use_intent_target(
        &[
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        ],
        &use_.intent,
    );
    if !intent.is_ok_and(|intent| {
        matches!(intent.target, UseTarget::Item(_))
            && intent.use_with.is_none()
            && intent.use_with_map_item.is_none()
            && intent.use_with_position.is_none()
    }) {
        return Ok(UseResult::Refused);
    }
    let target = changes
        .iter_mut()
        .find(|change| change.track == tool.target_track)
        .ok_or(DurabilityError::InvalidStoredState)?;

    if tool.role == SurveyRole::Probe {
        // Only the character who deployed this exact device may collect its reading.
        let own_drop: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_instances i
             JOIN game_item_loop_move_receipts r ON r.transaction_id=i.last_transaction_id
             WHERE i.item_instance_id=encode($1,'hex')::uuid
             AND r.character_id=encode($2,'hex')::uuid AND r.operation=4 FOR UPDATE OF i)",
        )
        .bind(use_.source.as_slice())
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        return Ok(if own_drop && tool.detects(target.before, use_.position) {
            UseResult::Offering(Offering {
                position: use_.position,
                item: tool.item.clone(),
                count: 1,
            })
        } else {
            UseResult::Refused
        });
    }

    let carried: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c \
         JOIN game_item_instances i ON i.item_instance_id=c.item \
         WHERE i.item_instance_id=encode($3,'hex')::uuid AND i.lifecycle=1 \
         AND i.definition_family='Item' AND i.definition_production_key=$4 FOR UPDATE OF i",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(use_.source.as_slice())
    .bind(&tool.item)
    .fetch_optional(&mut **tx)
    .await?;
    if carried.is_none() {
        return Ok(UseResult::Refused);
    }
    target.after = if target.before == 0 {
        let area = tool
            .area(use_.position)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let index: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
            .bind(i32::try_from(area.size()).map_err(|_| DurabilityError::InvalidStoredState)?)
            .fetch_one(&mut **tx)
            .await?;
        encode(
            area.position(u32::try_from(index).map_err(|_| DurabilityError::InvalidStoredState)?),
        )
    } else {
        target.before
    };
    Ok(UseResult::Detected)
}
