//! Only corpse-derived and still-charged Moonsilver Crystals feed Mimar's cannons.
use super::*;

pub(super) const RECIPE: &str = "oteryn:make-believe.charge-energy-cannon";

pub(super) async fn prepare(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &ConsumeTransformRequest,
    definition: &TypedDefinitionRef,
    cannon: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> Result<Option<ActionPlan>, DurabilityError> {
    use oteryn_protocol_oteryn::world_object::decode_use_intent_target;
    if definition.production_key
        != super::super::item_loop_move::first_move_decay::MIMAR_CRYSTAL_KEY
        || request.target.is_some()
        || !decode_use_intent_target(&[4, 15], &request.intent)
            .is_ok_and(|intent| intent.use_with == Some(cannon))
    {
        return Ok(None);
    }
    let armed = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (
           SELECT 1 FROM game_mimar_pickup_origins origin
           JOIN game_spell_item_temporal_schedules schedule USING (item_instance_id)
           WHERE origin.item_instance_id = encode($1, 'hex')::uuid
             AND schedule.expires_at_unix_ms = origin.observed_at_ms + 30000
             AND schedule.expires_at_unix_ms > floor(extract(epoch FROM clock_timestamp()) * 1000)
         )",
    )
    .bind(request.source.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    Ok(armed.then(|| ActionPlan {
        recipe: RECIPE.into(),
        outputs: Vec::new(),
        consume_source: true,
        source_count: 1,
        effects: json!({ "cannon": cannon.identity, "generation": cannon.generation }),
        extra_inputs: Vec::new(),
    }))
}
