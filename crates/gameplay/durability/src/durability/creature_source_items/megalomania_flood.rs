//! Durable cleanup for one native Megalomania Flood occurrence.
use super::*;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::native_soul_war_callbacks::realm::{MEGALOMANIA_FORMS, MEGALOMANIA_ROOM};
use crate::durability::quest_state::soul_war_source::step::SOUL_RULES;
use crate::foundation::{
    ChannelRuntimeV1, MovementLocalPosition, RuntimeScopeRefV1, ThinkOccurrence,
};
use oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource;

const RULE: &[u8] = b"oteryn:megalomania-flood:retire-encounter-remains:v1";

#[derive(Debug)]
pub struct MegalomaniaFloodCleanup {
    occurrence: ThinkOccurrence,
    cause: CreatureGroundCause,
    targets: Vec<SpellGroundTarget>,
}

impl MegalomaniaFloodCleanup {
    pub fn prepare(
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        source: &SoulWarSpawnSource,
        occurrence: ThinkOccurrence,
        cells: &[MovementLocalPosition],
    ) -> Result<Self> {
        let binding = runtime.binding();
        let scope = binding.runtime_scope();
        let RuntimeScopeRefV1::Instance { instance_id, .. } = scope else {
            return Err(SpellItemError::Rejected(
                "Flood requires the active Instance",
            ));
        };
        let actor = occurrence.actor;
        let boss = runtime
            .companion_snapshot(actor)
            .map_err(|_| SpellItemError::Rejected("Flood boss is unavailable"))?;
        let pin = runtime.content_pin();
        if room.pinned_activity_source_room() != Some(PinnedActivitySourceRoom::GoshnarsMegalomania)
            || !native.qualifies_soul_war_callbacks(pin.server_artifact_digest())
            || !runtime.soul_war_white_tile_source_current(source)
            || boss.health <= 0
            || boss.state.master.is_some()
            || runtime.native_summon_master(actor).is_some()
            || !MEGALOMANIA_FORMS.contains(&boss.state.policy.definition_key.as_str())
            || boss.state.policy.definition_revision != "definition-r1"
        {
            return Err(SpellItemError::Rejected(
                "Flood requires current Megalomania",
            ));
        }
        let mut targets = Vec::with_capacity(cells.len());
        let mut hash = Sha256::new()
            .chain_update(RULE)
            .chain_update(binding.world_id().as_bytes())
            .chain_update(instance_id)
            .chain_update(binding.scope_generation().get().to_be_bytes())
            .chain_update(actor.placement_identity())
            .chain_update(actor.actor_local_generation().to_be_bytes())
            .chain_update(occurrence.sequence.to_be_bytes())
            .chain_update(pin.activation_sequence().to_be_bytes())
            .chain_update(pin.server_artifact_digest())
            .chain_update(pin.client_artifact_digest())
            .chain_update(pin.frame_binding_digest())
            .chain_update(pin.map_revision_digest());
        for &cell in cells {
            if !(MEGALOMANIA_ROOM.0..=MEGALOMANIA_ROOM.2).contains(&cell.x)
                || !(MEGALOMANIA_ROOM.1..=MEGALOMANIA_ROOM.3).contains(&cell.y)
                || cell.floor != MEGALOMANIA_ROOM.4
            {
                return Err(SpellItemError::Rejected("Flood cell outside Megalomania"));
            }
            let target = SpellGroundTarget::for_native_tile_read(room, runtime, cell)
                .map_err(SpellItemError::Rejected)?;
            hash.update(&target.spatial_position);
            targets.push(target);
        }
        let cast = hash.finalize().into();
        let cause = CreatureGroundCause {
            world: *binding.world_id().as_bytes(),
            scope,
            scope_generation: binding.scope_generation().get(),
            source_items: vec![TypedDefinitionRef {
                family: "Item".into(),
                production_key: SOUL_RULES.remains.into(),
                revision_ref: "definition-r1".into(),
            }],
            placement: actor.placement_identity(),
            generation: actor.actor_local_generation(),
            creature: TypedDefinitionRef {
                family: "Creature".into(),
                production_key: boss.state.policy.definition_key.clone(),
                revision_ref: boss.state.policy.definition_revision.clone(),
            },
            ability: TypedDefinitionRef {
                family: "Encounter".into(),
                production_key: FLOOD.encounter.into(),
                revision_ref: "definition-r1".into(),
            },
            event_rule: None,
            occurrence: format!("megalomania-flood:{}", occurrence.sequence),
            content: pin.server_artifact_digest(),
            map: pin.map_revision_digest(),
            frame: pin.frame_binding_digest(),
            body: Sha256::digest(RULE).into(),
            cast,
        };
        Ok(Self {
            occurrence,
            cause,
            targets,
        })
    }

    pub async fn execute_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemScopeAuthority,
        runtime: &ChannelRuntimeV1,
    ) -> Result<CreatureGroundReceipt> {
        let cause = &self.cause;
        let guard = || {
            let pin = runtime.content_pin();
            if !runtime.owner_fence().is_ok_and(|fence| {
                fence.is_current_for_scope(cause.scope, runtime.binding().scope_generation())
            }) || runtime.binding().scope_generation().get() != cause.scope_generation
                || pin.server_artifact_digest() != cause.content
                || pin.map_revision_digest() != cause.map
                || pin.frame_binding_digest() != cause.frame
                || !runtime
                    .companion_snapshot(self.occurrence.actor)
                    .is_ok_and(|boss| {
                        boss.health > 0
                            && boss.state.master.is_none()
                            && boss.state.policy.definition_key == cause.creature.production_key
                            && boss.state.policy.definition_revision == cause.creature.revision_ref
                    })
            {
                return Err(SpellItemError::Rejected("Flood owner is no longer current"));
            }
            Ok(())
        };
        if let Some(prior) =
            reconcile_creature_ground_in_transaction(tx, authority, cause, guard).await?
        {
            return Ok(prior);
        }
        let mut operations = Vec::new();
        if let Some(frame) = self.targets.first() {
            let cells: Vec<_> = self
                .targets
                .iter()
                .map(|target| target.spatial_position.clone())
                .collect();
            // The original corpse MINT must belong to this same Instance
            // generation. A lookalike or a later ordinary drop has no such custody.
            let rows = sqlx::query(
                "SELECT DISTINCT ON (g.spatial_position) g.spatial_position, i.item_instance_id::text
                 FROM game_item_ground_locations g
                 JOIN game_item_instances i USING (item_instance_id, world_id)
                 JOIN game_item_mint_receipts m USING (item_instance_id)
                 WHERE g.world_id=encode($1,'hex')::uuid AND g.scope_kind=2
                   AND g.instance_id=encode($2,'hex')::uuid
                   AND g.runtime_scope_ownership_generation=$3::text::numeric
                   AND g.spatial_position=ANY($4) AND g.map_revision=$5
                   AND g.content_revision=$6 AND g.native_room_placement_context=$7
                   AND m.death_world_id=g.world_id AND m.death_scope_kind=2
                   AND m.death_instance_id=g.instance_id
                   AND m.death_scope_ownership_generation=g.runtime_scope_ownership_generation
                   AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
                   AND m.loot_table_family='Item' AND m.loot_table_production_key=$8
                   AND m.loot_table_revision_ref='definition-r1' AND i.definition_production_key=$8
                   AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1'
                   AND i.lifecycle=1 AND i.quantity=1
                 ORDER BY g.spatial_position,g.stack_ordinal DESC,i.item_instance_id",
            )
            .bind(cause.world.as_slice())
            .bind(cause.instance_bytes().as_ref().map(|id| id.as_slice()))
            .bind(cause.scope_generation.to_string())
            .bind(&cells)
            .bind(&frame.map_revision)
            .bind(&frame.content_revision)
            .bind(&frame.placement_context)
            .bind(SOUL_RULES.remains)
            .fetch_all(&mut **tx)
            .await?;
            for row in rows {
                let position: Vec<u8> = row.try_get("spatial_position")?;
                let target = self
                    .targets
                    .iter()
                    .find(|target| target.spatial_position == position)
                    .ok_or(SpellItemError::Rejected("Flood selected a foreign tile"))?;
                let item = uuid(&row.try_get::<String, _>("item_instance_id")?)?;
                let remove =
                    prepare_creature_scope_removal_in_transaction(tx, authority, target, item)
                        .await?;
                if !cause.source_items.contains(&remove.definition)
                    || remove.quantity != 1
                    || remove.placement.spatial_position != position
                {
                    return Err(SpellItemError::Rejected("Flood exact remains changed"));
                }
                operations.push(SpellItemOperation::RemoveGround(remove));
            }
        }
        let identity = |domain| {
            let digest = Sha256::new()
                .chain_update(domain)
                .chain_update(cause.cast)
                .finalize();
            let mut id = [0; 16];
            id.copy_from_slice(&digest[..16]);
            id[6] = (id[6] & 15) | 0x70;
            id[8] = (id[8] & 63) | 0x80;
            id
        };
        let batch = PreparedCreatureGroundOperations {
            placement: cause.placement,
            generation: cause.generation,
            body: cause.body,
            cast: cause.cast,
            operations,
        };
        apply_creature_ground_in_transaction(
            tx,
            authority,
            cause,
            identity(b"oteryn:megalomania-flood:transaction:v1".as_slice()),
            identity(b"oteryn:megalomania-flood:event:v1".as_slice()),
            &batch,
            guard,
        )
        .await
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FloodRules {
    encounter: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static FLOOD: std::sync::LazyLock<FloodRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/megalomania-flood.json"
    ))
    .expect("invalid encounters/bosses/megalomania-flood.json")
});

#[test]
fn loads_flood() {
    std::sync::LazyLock::force(&FLOOD);
    assert!(MEGALOMANIA_ROOM.0 <= MEGALOMANIA_ROOM.2 && MEGALOMANIA_ROOM.1 <= MEGALOMANIA_ROOM.3);
}
