//! The watering can on one flower pot: the pot changes, the can stays in its bag.
use super::*;
use oteryn_gameplay_items::novelty_items::{
    GroundEffect, WATERING_CAN, WateringPlan, plan_watering,
};

pub(super) enum Watering {
    Refused(ConsumeTransformResult),
    Ready(ActionPlan),
}

/// None when the used item is not a can that this Character carries, or the pot is no flower
/// pot. A pot that needs no water refuses with the donor's text and writes no receipt.
pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    pot: &TypedDefinitionRef,
    native: &NativeGameplayState,
    ground: Option<GroundEffect>,
) -> Result<Option<Watering>, DurabilityError> {
    let Some(can) = request.target.filter(|can| *can != request.source) else {
        return Ok(None);
    };
    if pot.family != "Item"
        || !oteryn_gameplay_items::novelty_items::is_flower_pot(&pot.production_key)
    {
        return Ok(None);
    }
    let Some(row) = planting::carried_operand(tx, fence, can).await? else {
        return Ok(None);
    };
    if row.try_get::<String, _>("definition_family")? != "Item"
        || row.try_get::<String, _>("definition_production_key")? != WATERING_CAN
    {
        return Ok(None);
    }
    let session = *fence.game_session_id.as_bytes();
    let command = request.command.command_id().get();
    let plan = plan_watering(native, pot, ground, |domain, upper| {
        reward_bag_bounded_draw(session, command, request.source, domain, upper)
    });
    Ok(Some(match plan {
        None => Watering::Refused(ConsumeTransformResult::refused(UseDisposition::NotPossible)),
        Some(WateringPlan::Refused(text)) => Watering::Refused(ConsumeTransformResult {
            effects: json!({"refusal": text}),
            ..ConsumeTransformResult::refused(UseDisposition::NotPossible)
        }),
        Some(WateringPlan::Change(plan)) => Watering::Ready(ActionPlan {
            recipe: plan.recipe,
            outputs: plan.outputs,
            consume_source: plan.consume_source,
            source_count: u32::from(plan.consume_source),
            effects: plan.effects,
            extra_inputs: Vec::new(),
        }),
    }))
}

/// The first dry form of a new pot must be the one that its native definition names. The whole
/// chain then belongs to the pot's field schedule.
pub(super) fn decays_as_authored(
    pot: &TypedDefinitionRef,
    decay: Option<(u32, Option<&str>)>,
) -> bool {
    let first = pot
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .and_then(|id| {
            oteryn_gameplay_items::event_planting::pot_decays(id)
                .first()
                .copied()
        });
    match (first, decay) {
        (None, None) => true,
        (Some(step), Some((duration, target))) => {
            step.after_ms == i64::from(duration)
                && target.is_some_and(|key| key == format!("oteryn:item.tibia.i{}", step.target))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_pot_keeps_its_authored_decay() {
        let pot = |id: u32| TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        };
        let next = Some("oteryn:item.tibia.i332");
        assert!(decays_as_authored(&pot(331), Some((72_000_000, next))));
        assert!(!decays_as_authored(&pot(331), Some((72_000, next))));
        assert!(!decays_as_authored(&pot(331), Some((72_000_000, None))));
        assert!(!decays_as_authored(&pot(331), None));
        assert!(decays_as_authored(&pot(14_033), None));
        assert!(!decays_as_authored(&pot(14_033), Some((72_000_000, next))));
    }
}
