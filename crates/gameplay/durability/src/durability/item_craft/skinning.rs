//! P01: a real corpse, its immutable minted race and a current carried skinning tool.
use super::*;
use oteryn_gameplay_progression::charm_effects::{CharmCatalogueRead, CharmEffect};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub struct SkinningRequest {
    pub craft: ItemCraftRequest,
    pub corpse: [u8; 16],
    /// Runtime actor coordinates captured under the lane, never wire coordinates.
    pub actor_position: [i32; 3],
    pub actor_map_revision_digest: [u8; 32],
}

pub struct SkinningOutcome {
    pub corpse: Option<[u8; 16]>,
    pub disposition: UseDisposition,
    /// Present for a committed rabbit attempt, including zero feet on failure and receipt replay.
    pub rabbit_feet: Option<u32>,
}

impl From<UseDisposition> for SkinningOutcome {
    fn from(disposition: UseDisposition) -> Self {
        Self {
            corpse: None,
            disposition,
            rabbit_feet: None,
        }
    }
}

impl SkinningOutcome {
    fn committed_from_receipt(
        corpse: Option<[u8; 16]>,
        corpse_key: Option<&str>,
        outputs: &Value,
    ) -> Result<Self, DurabilityError> {
        let rabbit_feet = if corpse_key == Some(GATHERING_RULES.rabbit_corpse) {
            let count = match outputs.as_array().map(Vec::as_slice) {
                Some([]) => 0,
                Some([output]) => output["count"]
                    .as_u64()
                    .and_then(|count| u32::try_from(count).ok())
                    .filter(|count| (1..=2).contains(count))
                    .ok_or(DurabilityError::InvalidStoredState)?,
                _ => return Err(DurabilityError::InvalidStoredState),
            };
            Some(count)
        } else {
            None
        };
        Ok(Self {
            corpse,
            disposition: UseDisposition::Committed,
            rabbit_feet,
        })
    }
}

pub(super) struct Attempt<'a> {
    pub request: &'a SkinningRequest,
    pub catalogue: &'a oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue,
    pub rabbit_feet: Option<u32>,
}

pub(super) struct Prepared {
    pub corpse: [u8; 16],
    pub before: Value,
    pub proof: Value,
    pub spent: TypedDefinitionRef,
    pub conversion: oteryn_gameplay_items::item_craft::CookingConversion,
    pub rabbit_feet: Option<u32>,
}

/// Positive relative chance, capped at certainty. The donor's declining-roll bug is rejected.
pub(super) fn chance_numerator(base: u32, bonus_hundredths: u32) -> u64 {
    (u64::from(base) * (10_000 + u64::from(bonus_hundredths))).min(1_000_000_000)
}

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing craft owner receives its exact fence, content and corpse operand"
    )]
    pub async fn skin_corpse<C: ItemLoopContent>(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: SkinningRequest,
        native: &NativeGameplayState,
        content: &C,
        catalogue: &oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue,
        probe: bool,
    ) -> Result<Option<SkinningOutcome>, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        if request.craft.command.game_session_id() != fence.game_session_id
            || request.craft.intent.is_empty()
            || request.craft.intent.len()
                > oteryn_protocol_oteryn::world_object::MAX_USE_INTENT_BYTES
            || native.source_digest() != content.loop_content_digest()
            || request.craft.tool.is_some()
            || request.craft.ingredient.is_some()
            || request.craft.station.is_some()
            || request.craft.gathering.is_some()
            || request.craft.enchanting.is_some()
        {
            return Ok(Some(UseDisposition::Rejected.into()));
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (native, content, catalogue, permit);
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut context, move |holder,deadline,context| Box::pin(async move {
            let mut tx=begin_type2_transaction(holder,deadline).await?;
            super::super::character_authority::assert_recovery_fence(&mut tx,&record).await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:item-craft:' || encode($1,'hex') || ':' || $2,0))")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(request.craft.command.command_id().get().to_string()).execute(&mut **tx).await?;
            let previous=sqlx::query(
                "SELECT c.intent,uuid_send(c.character_id) AS character_id,
                        uuid_send(s.corpse_item_instance_id) AS corpse,s.before_item->>'definition_production_key' AS corpse_key,c.outputs
                 FROM game_item_craft_records c LEFT JOIN game_corpse_skinning_records s USING(transaction_id)
                 WHERE c.game_session_id=encode($1,'hex')::uuid AND c.command_id=$2::text::numeric")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(request.craft.command.command_id().get().to_string()).fetch_optional(&mut **tx).await?;
            if let Some(row)=previous {
                let intent: Vec<u8> = row.try_get("intent")?;
                let character: Vec<u8> = row.try_get("character_id")?;
                let result=if intent==request.craft.intent && character==fence.character_id.as_bytes() {
                    let corpse_key: Option<String> = row.try_get("corpse_key")?;
                    let corpse = row.try_get::<Option<Vec<u8>>, _>("corpse")?
                        .map(|id| id.try_into().map_err(|_| DurabilityError::InvalidStoredState)).transpose()?;
                    SkinningOutcome::committed_from_receipt(corpse, corpse_key.as_deref(), &row.try_get("outputs")?)?
                } else {
                    UseDisposition::Rejected.into()
                };
                tx.commit_read(deadline).await?; return Ok(Some(result));
            }
            // The probe runs before every item USE with a target. It ends as a read, so a later busy
            // holder repeats the command instead of leaving its outcome open.
            if probe { tx.commit_read(deadline).await?; return Ok(None); }
            let digest = context.1.loop_content_digest();
            let current = if fence.runtime_scope.instance_id().is_some() {
                crate::durability::db::lock_admission_relations(&mut tx).await?;
                crate::durability::item_transfer::assert_activity_item_content(
                    &mut tx, &node, &fence, request.craft.command, digest,
                ).await?
            } else {
                assert_current_equipment_in_transaction(&mut tx,&record,&node,&fence,Some(request.craft.command),digest).await.is_ok()
            };
            if !current {
                return Ok(Some(UseDisposition::Rejected.into()));
            }
            let mut attempt = Attempt { request: &request, catalogue: context.2, rabbit_feet: None };
            let disposition = super::write(
                &mut tx, context.3, fence, &request.craft, context.0, context.1,
                super::CraftVariant::Skinning(&mut attempt),
            ).await?;
            if disposition == UseDisposition::Committed {
                tx.commit(deadline).await?;
                return Ok(Some(SkinningOutcome { corpse: Some(request.corpse), disposition, rabbit_feet: attempt.rabbit_feet }));
            }
            Ok(Some(disposition.into()))
        })).await
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "the single prepared corpse proof keeps provenance, custody, chance and source output qualification together"
)]
pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &SkinningRequest,
    tool: &TypedDefinitionRef,
    native: &NativeGameplayState,
    catalogue: &oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue,
) -> Result<Option<Prepared>, DurabilityError> {
    let scope = fence.runtime_scope;
    let (kind, channel, instance) = crate::durability::item_mint::ground_scope_columns(scope);
    crate::durability::spell_item_transaction::lock_ground_scope(tx, scope).await?;
    let row=sqlx::query("SELECT to_jsonb(i) AS before_item,i.definition_production_key,g.spatial_position,g.map_revision,p.race_key,p.race_definition_revision FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id) JOIN game_corpse_source_races p USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND g.scope_kind=$5 AND g.channel_id IS NOT DISTINCT FROM encode($3,'hex')::uuid AND g.instance_id IS NOT DISTINCT FROM encode($6,'hex')::uuid AND (g.runtime_scope_ownership_generation=$4::text::numeric OR game_skinning_prior_ground(i.item_instance_id,$4::text::numeric)) AND i.lifecycle=1 AND i.quantity=1 AND p.mint_transaction_id=i.minted_transaction_id AND NOT EXISTS(SELECT 1 FROM game_corpse_skinning_records s WHERE s.corpse_item_instance_id=i.item_instance_id) AND NOT EXISTS(SELECT 1 FROM game_item_active_timed_states t WHERE t.item_instance_id=i.item_instance_id) FOR UPDATE OF i")
        .bind(request.corpse.as_slice()).bind(scope.world_id().as_bytes().as_slice()).bind(channel.as_ref().map(|id| id.as_slice())).bind(fence.scope_ownership_generation.get().to_string()).bind(kind).bind(instance.as_ref().map(|id| id.as_slice())).fetch_optional(&mut ***tx).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let position: Vec<u8> = row.try_get("spatial_position")?;
    let map_revision: String = row.try_get("map_revision")?;
    let cell = super::super::native_world_items::decode_corpse_action_cell(
        &position,
        &map_revision,
        &request.actor_map_revision_digest,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    if request.actor_position[0].abs_diff(cell.x) > 1
        || request.actor_position[1].abs_diff(cell.y) > 1
        || request.actor_position[2] != cell.z
    {
        return Ok(None);
    }
    let source_id = |key: &str| {
        key.strip_prefix("oteryn:item.tibia.i")
            .and_then(|v| v.parse::<u16>().ok())
    };
    let corpse_key: String = row.try_get("definition_production_key")?;
    let before: Value = row.try_get("before_item")?;
    if before["definition_revision_ref"]
        .as_str()
        .is_none_or(|revision| {
            native
                .item_index()
                .and_then(|index| index.revision(&corpse_key))
                != Some(revision)
        })
    {
        return Ok(None);
    }
    let Some((tool_id, corpse_id)) = source_id(&tool.production_key).zip(source_id(&corpse_key))
    else {
        return Ok(None);
    };
    let fishing = oteryn_gameplay_items::fishing::is_fishing_corpse(tool_id, corpse_id);
    let skinning_rule = oteryn_gameplay_items::fishing::corpse_skinning_rule(tool_id, corpse_id);
    let spent_item = match skinning_rule {
        Some((oteryn_gameplay_items::fishing::GatheringTarget::Corpse { spent_item }, _))
            if spent_item != 0 =>
        {
            spent_item
        }
        _ if fishing => {
            let owner: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(corpse_top_damage_character_id) FROM game_item_mint_receipts
                 WHERE item_instance_id=encode($1,'hex')::uuid
                   AND loot_purpose_key='CORPSE_MATERIALIZATION' AND draw_ordinal=0",
            )
            .bind(request.corpse.as_slice())
            .fetch_one(&mut ***tx)
            .await?;
            if owner
                .as_deref()
                .is_some_and(|owner| owner != fence.character_id.as_bytes())
            {
                return Ok(None);
            }
            GATHERING_RULES.spent_fishing_corpse
        }
        _ => return Ok(None),
    };
    if native
        .item_policy(&tool.production_key, &tool.revision_ref)
        .is_none()
    {
        return Ok(None);
    }
    // This transforms an existing source corpse, not a new materialization grant.
    // The exact donor row supplies its spent definition; the current index supplies its revision.
    let spent_key = format!("oteryn:item.tibia.i{spent_item}");
    let Some(spent_revision) = native
        .item_index()
        .and_then(|index| index.revision(&spent_key))
    else {
        return Ok(None);
    };
    // A timed corpse must retain an exact supported original-source decay chain.
    // The same predicate fences the durable skinning receipt's admission guard.
    let temporal_allowed: bool = sqlx::query_scalar(
        "SELECT game_corpse_skinning_temporal_allowed(encode($1,'hex')::uuid,$2,$3)",
    )
    .bind(request.corpse.as_slice())
    .bind(&spent_key)
    .bind(spent_revision)
    .fetch_one(&mut ***tx)
    .await?;
    if !temporal_allowed {
        return Ok(None);
    }
    let spent = TypedDefinitionRef {
        family: "Item".into(),
        production_key: spent_key,
        revision_ref: spent_revision.to_owned(),
    };
    let race: String = row.try_get("race_key")?;
    let rabbit = corpse_key == GATHERING_RULES.rabbit_corpse;
    if rabbit
        && (!GATHERING_RULES.rabbits.contains(&race.as_str())
            || !super::rottin_charm_hunt_active(tx, fence).await?)
    {
        return Ok(None);
    }
    let stage: Option<i16> = if rabbit || fishing {
        None
    } else {
        sqlx::query_scalar("SELECT u.unlocked_stage FROM game_character_charm_assignments a JOIN game_character_charm_unlocks u USING(character_id,charm_key) WHERE a.character_id=encode($1,'hex')::uuid AND a.race_key=$2 AND a.charm_key='oteryn:charm.scavenge'")
        .bind(fence.character_id.as_bytes().as_slice()).bind(&race).fetch_optional(&mut ***tx).await?
    };
    let bonus = stage
        .and_then(|s| u8::try_from(s).ok())
        .and_then(|s| {
            catalogue
                .charm("oteryn:charm.scavenge")
                .filter(|d| d.effect() == CharmEffect::SkinningChanceBonus)
                .and_then(|d| d.stage(s))
        })
        .map_or(0, |v| v.hundredths());
    let mut hash = Sha256::new();
    hash.update(fence.game_session_id.as_bytes());
    hash.update(request.craft.command.command_id().get().to_be_bytes());
    hash.update(request.corpse);
    let digest: [u8; 32] = hash.finalize().into();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let draw = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(native.source_digest()),
        DecisionOccurrenceId::from_bytes(occurrence),
        if fishing {
            "oteryn.corpse-fishing.v1"
        } else {
            "oteryn.skinning.v1"
        },
        0,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    let threshold = skinning_rule.map(|(_, rule)| rule.threshold);
    let output = if fishing {
        oteryn_gameplay_items::fishing::corpse_fishing_yield(tool_id, draw).map(|item| (item, 1))
    } else {
        skinning_rule.and_then(|(_, rule)| {
            if u128::from(draw) * 1_000_000_000
                < (u128::from(chance_numerator(rule.threshold, bonus)) << 64)
            {
                Some((rule.item, 1))
            // Crystal draws once: 25% for one foot, 10% for two, otherwise none.
            } else if rabbit && u128::from(draw) * 100 < (35_u128 << 64) {
                Some((rule.item, 2))
            } else {
                None
            }
        })
    };
    let mut outputs = Vec::new();
    if let Some((yield_item, count)) = output {
        let key = format!("oteryn:item.tibia.i{yield_item}");
        let Some(revision) = native.item_index().and_then(|index| index.revision(&key)) else {
            return Ok(None);
        };
        let Some(output) = oteryn_gameplay_items::item_craft::output_definition(
            native,
            &oteryn_gameplay_content::content::ProjectV2DefinitionRef {
                family: oteryn_gameplay_content::content::ProjectV2Family::Item,
                key,
                revision: revision.to_owned(),
            },
        ) else {
            return Ok(None);
        };
        outputs.push((output, count));
    }
    Ok(Some(Prepared {
        corpse: request.corpse,
        before,
        proof: json!({"source_race":race,"source_race_revision":row.try_get::<String,_>("race_definition_revision")?,
            "stage":stage,"bonus_hundredths":bonus,"base_threshold":threshold,"draw":draw}),
        spent: TypedDefinitionRef {
            family: spent.family,
            production_key: spent.production_key,
            revision_ref: spent.revision_ref,
        },
        rabbit_feet: rabbit.then(|| output.map_or(0, |(_, count)| count)),
        conversion: oteryn_gameplay_items::item_craft::CookingConversion {
            recipe: if fishing {
                "oteryn:fishing.corpse"
            } else {
                "oteryn:skinning.crystal"
            }
            .into(),
            outputs,
        },
    }))
}

pub(super) async fn record(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    prepared: &Prepared,
    transaction: &str,
) -> Result<(), DurabilityError> {
    let (_, channel, instance) =
        crate::durability::item_mint::ground_scope_columns(fence.runtime_scope);
    sqlx::query("INSERT INTO game_corpse_skinning_records(transaction_id,corpse_item_instance_id,before_item,spent_key,spent_revision,channel_id,scope_ownership_generation,instance_id) VALUES($1::uuid,encode($2,'hex')::uuid,$3,$4,$5,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid)")
        .bind(transaction).bind(prepared.corpse.as_slice()).bind(&prepared.before).bind(&prepared.spent.production_key).bind(&prepared.spent.revision_ref).bind(channel.as_ref().map(|id| id.as_slice())).bind(fence.scope_ownership_generation.get().to_string()).bind(instance.as_ref().map(|id| id.as_slice())).execute(&mut ***tx).await?;
    Ok(())
}

/// Changes the corpse into the spent one that `record` wrote in this transaction.
pub(super) async fn transform(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    transaction: &str,
) -> Result<(), DurabilityError> {
    sqlx::query("SELECT game_corpse_skinning_transform($1::uuid)")
        .bind(transaction)
        .execute(&mut ***tx)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{DurabilityError, SkinningOutcome, UseDisposition, chance_numerator};
    use serde_json::json;

    #[test]
    fn scavenge_stages_increase_relative_probability_exactly_and_cap_at_certainty() {
        assert_eq!(chance_numerator(7_000, 0), 70_000_000);
        assert_eq!(chance_numerator(7_000, 6_000), 112_000_000);
        assert_eq!(chance_numerator(7_000, 9_000), 133_000_000);
        assert_eq!(chance_numerator(7_000, 12_000), 154_000_000);
        assert_eq!(chance_numerator(50_000, 12_000), 1_000_000_000);
        assert_eq!(chance_numerator(1, 6_001), 16_001);
    }

    #[test]
    fn rabbit_skinning_replays_the_persisted_foot_count() -> Result<(), DurabilityError> {
        for (outputs, count) in [
            (json!([]), 0),
            (json!([{"count":1}]), 1),
            (json!([{"count":2}]), 2),
        ] {
            let replay = SkinningOutcome::committed_from_receipt(
                Some([1; 16]),
                Some("oteryn:item.tibia.i4301"),
                &outputs,
            )?;
            assert_eq!(replay.disposition, UseDisposition::Committed);
            assert_eq!(replay.corpse, Some([1; 16]));
            assert_eq!(replay.rabbit_feet, Some(count));
        }
        let replay = SkinningOutcome::committed_from_receipt(None, None, &json!([]))?;
        assert_eq!(replay.rabbit_feet, None);
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct GatheringRules {
    rabbit_corpse: &'static str,
    rabbits: [&'static str; 2],
    spent_fishing_corpse: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static GATHERING_RULES: std::sync::LazyLock<GatheringRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/craft/corpse-gathering.json"
    ))
    .expect("invalid craft/corpse-gathering.json")
});

#[test]
fn loads_gathering_rules() {
    assert!(
        GATHERING_RULES.rabbits[0] != GATHERING_RULES.rabbits[1]
            && GATHERING_RULES.spent_fishing_corpse != 0
    );
}
