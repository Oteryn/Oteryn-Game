//! The two directed recipes for assembling the Asuri Talisman.
use super::*;

pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    source: &TypedDefinitionRef,
    native: &NativeGameplayState,
) -> Result<Option<ActionPlan>, DurabilityError> {
    use oteryn_gameplay_items::talisman;

    if source.family != "Item" {
        return Ok(None);
    }
    let (Some(recipe), Some(target)) = (
        talisman::recipe(&source.production_key),
        request.target.filter(|id| id != &request.source),
    ) else {
        return Ok(None);
    };
    let (Some(input), Some(output)) = (
        native.item_policy_for_source_id(recipe.target),
        native.item_policy_for_source_id(recipe.output),
    ) else {
        return Ok(None);
    };
    if !input.record().admission.materializable || !output.record().admission.materializable {
        return Ok(None);
    }
    let input = &input.record().production_definition;
    let Some(part) = lock_carried_component(
        tx,
        fence,
        &input.production_key,
        &input.revision_ref,
        Some(sqlx::types::Uuid::from_bytes(target)),
    )
    .await?
    else {
        return Ok(None);
    };
    let output = &output.record().production_definition;
    Ok(Some(ActionPlan {
        recipe: recipe.key.into(),
        outputs: vec![(
            TypedDefinitionRef {
                family: output.family.clone(),
                production_key: output.production_key.clone(),
                revision_ref: output.revision_ref.clone(),
            },
            1,
        )],
        consume_source: true,
        source_count: 1,
        effects: if recipe.output == talisman::ASURI_TALISMAN {
            json!({"talisman_feedback": "The artefact is now complete. You may use it to pass the portal to the secret naga island."})
        } else {
            json!({})
        },
        extra_inputs: vec![part],
    }))
}
