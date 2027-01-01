//! W19: fenced, receipt-keyed consume/transform and donor-table event rewards.
use super::character_authority::ReconciledCharacterAuthority;
use super::character_equipment::{
    assert_current_equipment_in_transaction, observe_equipment_replay,
};
use super::db::begin_type2_transaction;
use super::item_loop_move::{ItemLoopContent, carried_weight};
use super::item_mint::{GroundPlacement, TypedDefinitionRef};
use super::item_transfer::{
    CurrentCharacterItemFence, read_derived_transfer_capacity_centi_oz, scope_of, stack_maximum,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_items::novelty_items::WATERING_RECIPE;
use oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw;
use oteryn_gameplay_items::rust_lottery::{lottery_conversion, rust_conversion};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use serde_json::{Value, json};
use sqlx::Row;

use super::consume_transform_audit as audit;
use super::consume_transform_cosmetics::{self as cosmetics, Preparation};
mod cake;
pub mod carried_demand;
pub use cake::CakeBakerContext;
mod dispenser;
pub(in crate::durability) use dispenser::FLASKS;
mod encounter_item;
#[path = "consume_transform_ground.rs"]
mod ground;
mod mimar;
mod personal;
#[path = "consume_transform_planting.rs"]
mod planting;
mod talisman;
mod watering;
mod world_contribution;
pub use encounter_item::RECIPE as ENCOUNTER_ITEM_RECIPE;
pub use ground::{DispenserActionContext, GroundActionContext, GroundActionSource};
pub use world_contribution::WorldContributionContext;
#[path = "consume_transform_house.rs"]
mod house;
pub(super) use house::house_action_current_in_transaction;
pub(super) use house::native_rotation_key;
pub use house::{
    HouseActionContext, HouseDecorationBaseItem, HouseReceiptContext, is_placed_house_rotatable,
};
pub(in crate::durability) use house::{completion_kit, transform_allowed};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/consume-recipes.json"),
    unpacked_crystal: Key,
    neck_slot: Key,
    ring_slot: Key,
    crystal_package: Key,
    unpack_crystal: Key,
    secret_agent_jam: Key,
);

pub const CRYSTAL_PACKAGE: &str = PROFILE.crystal_package;
const UNPACK_CRYSTAL: &str = PROFILE.unpack_crystal;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TransformRewards {
    unpacked_crystal: u32,
    barkeeper: &'static str,
    blood_uses: u32,
    bad_timing: &'static str,
    jam_uses: u32,
    full_cage: u64,
    empty_cage: &'static str,
    oops: &'static str,
    rockstar: &'static str,
    music_uses: u32,
    vanity: &'static str,
    mirror_uses: u32,
    beast: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TRANSFORM_REWARDS: std::sync::LazyLock<TransformRewards> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/transform-rewards.json"
    ))
    .expect("invalid items/transform-rewards.json")
});

#[test]
fn loads_transform_rewards() {
    assert!(
        TRANSFORM_REWARDS.unpacked_crystal != 0
            && TRANSFORM_REWARDS.full_cage != 0
            && TRANSFORM_REWARDS.music_uses > 0
            && TRANSFORM_REWARDS.mirror_uses > 0
    );
}

fn crystal_plan(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<ActionPlan> {
    let output = native
        .item_policy_for_source_id(TRANSFORM_REWARDS.unpacked_crystal)?
        .record();
    if definition.family != "Item"
        || definition.production_key != CRYSTAL_PACKAGE
        || !output.admission.materializable
        || output.production_definition.revision_ref != definition.revision_ref
    {
        return None;
    }
    Some(ActionPlan {
        recipe: UNPACK_CRYSTAL.into(),
        outputs: Vec::new(),
        consume_source: false,
        source_count: 0,
        effects: json!({"kind": "transform", "after": format!("oteryn:item.tibia.i{}", TRANSFORM_REWARDS.unpacked_crystal)}),
        extra_inputs: Vec::new(),
    })
}

const SECRET_AGENT_JAM: &str = PROFILE.secret_agent_jam;

#[derive(Debug, Clone)]
pub struct ConsumeTransformRequest {
    pub command: CommandRef,
    pub source: [u8; 16],
    pub target: Option<[u8; 16]>,
    /// Original bounded USE bytes. Replay compares these before resolving current handles.
    pub intent: Vec<u8>,
}

pub struct ConsumeTransformFences<'a, 'f, 's> {
    pub permit: &'a super::spell_owner_commit::SpellLanePermit,
    pub recovery: &'a ReconciledCharacterAuthority<'f, 's>,
    pub node: &'a NodeIncarnationProof,
    pub item: CurrentCharacterItemFence,
}

/// Immutable semantic outcome of the same consume/transform owner. `fresh` is true
/// only for the writer that committed this receipt; recovery returns its stored effects.
#[derive(Debug, Clone)]
pub struct ConsumeTransformResult {
    pub disposition: UseDisposition,
    pub fresh: bool,
    pub effects: Value,
    pub recipe: Option<String>,
}

impl ConsumeTransformResult {
    fn refused(disposition: UseDisposition) -> Self {
        Self {
            disposition,
            fresh: false,
            effects: json!({}),
            recipe: None,
        }
    }
}

/// One source-authored action plan, shared by rewards, novelty and cosmetic helpers.
#[derive(Debug)]
pub(super) struct ActionPlan {
    pub recipe: String,
    pub outputs: Vec<(TypedDefinitionRef, u32)>,
    pub consume_source: bool,
    pub source_count: u32,
    pub effects: Value,
    pub extra_inputs: Vec<ExtraInput>,
}

#[derive(Debug)]
pub(super) struct ExtraInput {
    pub item: [u8; 16],
    pub before: Value,
    pub parent: [u8; 16],
    pub ordinal: String,
    pub count: u32,
    pub source_kind: i32,
}

#[derive(Clone, Copy, Default)]
enum ActionContext<'a> {
    #[default]
    Carried,
    CrystalPackage,
    SecretAgentJam,
    MimarCannon(oteryn_protocol_oteryn::world_spatial_entities::EntityRef),
    /// The Item definition that a running encounter accepted for its target.
    EncounterItem(&'a str),
    CakeBaker(&'a CakeBakerContext),
    CarriedDemand(
        &'a oteryn_gameplay_quests::quest::carried_demand::SeasonalItem,
        carried_demand::DemandAction,
    ),
    WorldContribution(&'a WorldContributionContext),
    Ground(&'a GroundActionContext),
    Dispenser(&'a DispenserActionContext),
    DispenserMapTarget(&'a super::map_item_mint::FrozenMint),
    DispenserHouseTarget(&'a HouseActionContext),
}

// Borrow the existing transaction fences; the Ground capacity owner independently
// revalidates them in this same physical transaction before inserting a new root.
struct ActionGroundFences<'a> {
    permit: &'a super::spell_owner_commit::SpellLanePermit,
    recovery: &'a crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &'a NodeIncarnationProof,
}

impl DurabilityRoot {
    /// Read an immutable consume-transform result by its original command and intent.
    pub async fn read_consume_transform_receipt(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        intent: Vec<u8>,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
                    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':' || $2,0))")
                        .bind(command.game_session_id().as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .execute(&mut **tx).await?;
                    let previous: Option<(Vec<u8>, Vec<u8>, Value, String)> = sqlx::query_as(
                        "SELECT intent,uuid_send(character_id),effects,recipe FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .fetch_optional(&mut **tx)
                    .await?;
                    let result = match previous {
                        Some((stored, character, effects, recipe))
                            if stored == intent && character == fence.character_id.as_bytes() =>
                        {
                            Some(ConsumeTransformResult {
                                disposition: UseDisposition::Committed,
                                fresh: false,
                                effects,
                                recipe: Some(recipe),
                            })
                        }
                        Some(_) => return Err(DurabilityError::InvalidStoredState),
                        None => None,
                    };
                    tx.commit_read(deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    pub async fn unpack_crystal<C: ItemLoopContent>(
        &self,
        fences: ConsumeTransformFences<'_, '_, '_>,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        probe: bool,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            fences.permit,
            fences.recovery,
            fences.node,
            fences.item,
            request,
            native,
            content,
            probe,
            None,
            ActionContext::CrystalPackage,
            None,
        )
        .await
    }

    pub async fn charge_mimar_cannon<C: ItemLoopContent>(
        &self,
        fences: ConsumeTransformFences<'_, '_, '_>,
        request: ConsumeTransformRequest,
        cannon: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
        native: &NativeGameplayState,
        content: &C,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            fences.permit,
            fences.recovery,
            fences.node,
            fences.item,
            request,
            native,
            content,
            false,
            None,
            ActionContext::MimarCannon(cannon),
            None,
        )
        .await
    }

    /// Take one of the carried `item` that a running encounter accepted. The intent names the
    /// target, so a replay with the same intent reads the same receipt.
    pub async fn use_encounter_item<C: ItemLoopContent>(
        &self,
        fences: ConsumeTransformFences<'_, '_, '_>,
        request: ConsumeTransformRequest,
        item: &str,
        native: &NativeGameplayState,
        content: &C,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            fences.permit,
            fences.recovery,
            fences.node,
            fences.item,
            request,
            native,
            content,
            false,
            None,
            ActionContext::EncounterItem(item),
            None,
        )
        .await
    }

    /// Compatibility surface for existing rust, lottery and reward callers.
    #[allow(clippy::too_many_arguments)]
    pub async fn consume_transform<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        probe: bool,
    ) -> Result<Option<UseDisposition>, DurabilityError> {
        Ok(self
            .consume_transform_detailed(
                permit, recovery, node, fence, request, native, content, probe,
            )
            .await?
            .map(|result| result.disposition))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn consume_transform_detailed<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        probe: bool,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_with_cosmetic_premium(
            permit, recovery, node, fence, request, native, content, probe, None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn consume_transform_with_cosmetic_premium<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        probe: bool,
        premium: Option<&dyn super::consume_transform_cosmetics::ItemCosmeticPremium>,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            probe,
            premium,
            ActionContext::Carried,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn consume_dispenser_from_map<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        mint: super::map_item_mint::MapItemMintRequest,
        native: &NativeGameplayState,
        content: &C,
    ) -> Result<Option<ConsumeTransformResult>, super::map_item_mint::MapItemMintError> {
        use super::map_item_mint::{FrozenMint, MAP_DISPENSER_KEY, MapItemMintError};
        if mint.command != request.command
            || mint.item.definition.production_key != MAP_DISPENSER_KEY
        {
            return Err(MapItemMintError::InvalidInput);
        }
        permit.check_scope(fence.runtime_scope)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| MapItemMintError::AuthorityRejected)?;
        let mut candidate = self
            .freeze_map_item_mint(recovery, node, fence, mint)
            .await?;
        let pass = self
            .charge_map_item_mint_work_units(record, &mut [&mut candidate])
            .await?;
        let frozen = FrozenMint::of(&candidate);
        Ok(self
            .consume_transform_inner(
                permit,
                recovery,
                node,
                fence,
                request,
                native,
                content,
                false,
                None,
                ActionContext::DispenserMapTarget(&frozen),
                Some(pass),
            )
            .await?)
    }

    /// Commit the source-selected Secret Agent jam through the carried Item timer owner.
    #[allow(
        clippy::too_many_arguments,
        reason = "existing carried Item write fences"
    )]
    pub async fn jam_secret_agent_tool<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            false,
            None,
            ActionContext::SecretAgentJam,
            None,
        )
        .await
    }

    /// Probe or commit an action. Replay precedes live handle and custody resolution;
    /// an unknown acknowledgement cannot select a second outcome or repeat its grant.
    #[allow(clippy::too_many_arguments)]
    async fn consume_transform_inner<C: ItemLoopContent>(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        probe: bool,
        premium: Option<&dyn super::consume_transform_cosmetics::ItemCosmeticPremium>,
        ground: ActionContext<'_>,
        kept: Option<super::db::FinalSemanticPass>,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        if request.command.game_session_id() != fence.game_session_id
            || request.intent.is_empty()
            || request.intent.len() > oteryn_protocol_oteryn::world_object::MAX_USE_INTENT_BYTES
            || content.loop_content_digest() != native.source_digest()
        {
            if let Some(pass) = kept {
                pass.release().await?;
            }
            return Ok(Some(ConsumeTransformResult::refused(
                UseDisposition::Rejected,
            )));
        }
        if !matches!(ground, ActionContext::DispenserHouseTarget(_)) {
            permit.check_scope(fence.runtime_scope)?;
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (native, content, premium, ground, permit);
        // A charged map dispenser mint brings the holder its unit already paid for.
        let pass = match kept {
            Some(pass) => pass,
            None => self.issue_semantic_pass_in_turn().await?.last(),
        };
        pass.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':' || $2,0))")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string())
                .execute(&mut **tx).await?;
            let previous: Option<(Vec<u8>, Vec<u8>, Value, String)> = sqlx::query_as("SELECT intent,uuid_send(character_id),effects,recipe FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string())
                .fetch_optional(&mut **tx).await?;
            let cake_baker = matches!(context.3, ActionContext::CakeBaker(_) | ActionContext::CarriedDemand(..));
            if cake_baker && (probe || previous.is_some()) &&
                observe_equipment_replay(&mut tx,&node,&fence,request.command,context.1.loop_content_digest()).await.is_err() {
                return Ok(Some(ConsumeTransformResult::refused(UseDisposition::Rejected)));
            }
            if let Some((intent, character, effects, recipe)) = previous {
                if recipe == UNPACK_CRYSTAL && !cake_baker {
                    use super::character_equipment::EquipmentError;
                    match observe_equipment_replay(&mut tx, &node, &fence, request.command, context.1.loop_content_digest()).await {
                        Ok(_) => {}
                        Err(EquipmentError::Rejected(_)) => return Ok(Some(ConsumeTransformResult::refused(UseDisposition::Rejected))),
                        Err(EquipmentError::Database(error)) => return Err(error.into()),
                        Err(EquipmentError::Durability(error)) => return Err(error),
                    }
                }
                let caller_matches = match context.3 {
                    ActionContext::CakeBaker(caller) => recipe==cake::RECIPE
                        && cake::is_baker(&caller.npc_key)
                        && effects.get("npc_key").and_then(Value::as_str)==Some(caller.npc_key.as_str())
                        && effects.get("reset_epoch").and_then(Value::as_str)==Some(caller.expected_epoch.to_string().as_str()),
                    ActionContext::CrystalPackage => recipe == UNPACK_CRYSTAL,
                    ActionContext::SecretAgentJam => recipe == SECRET_AGENT_JAM,
                    ActionContext::CarriedDemand(profile, action) => recipe == carried_demand::RECIPE
                        && effects["quest"].as_str() == Some(profile.quest)
                        && effects["returning"].as_bool() == Some(matches!(action, carried_demand::DemandAction::Return)),
                    ActionContext::MimarCannon(cannon) => recipe == mimar::RECIPE
                        && effects.get("cannon") == Some(&json!(cannon.identity))
                        && effects.get("generation").and_then(Value::as_u64) == Some(cannon.generation),
                    ActionContext::EncounterItem(item) => recipe == encounter_item::RECIPE
                        && effects.get("item").and_then(Value::as_str) == Some(item),
                    ActionContext::WorldContribution(caller) => recipe == world_contribution::RECIPE
                        && effects.get("npc_key").and_then(Value::as_str) == Some(caller.npc_key.as_str())
                        && effects.get("reset_epoch").and_then(Value::as_str) == Some(caller.expected_epoch.to_string().as_str()),
                    _ => recipe != cake::RECIPE
                        && recipe != carried_demand::RECIPE
                        && recipe != mimar::RECIPE
                        && recipe != encounter_item::RECIPE
                        && recipe != world_contribution::RECIPE,
                };
                let result = if caller_matches && intent == request.intent && character == fence.character_id.as_bytes() {
                    ConsumeTransformResult { disposition: UseDisposition::Committed, fresh: false, effects, recipe: Some(recipe.clone()) }
                } else { ConsumeTransformResult { recipe: Some(recipe), ..ConsumeTransformResult::refused(UseDisposition::Rejected) } };
                tx.commit_read(deadline).await?;
                return Ok(Some(result));
            }
            if probe { tx.commit_read(deadline).await?; return Ok(None); }
            let mut request = request;
            if let ActionContext::DispenserMapTarget(frozen) = context.3 {
                use super::map_item_mint::{MapItemMintError, MapItemMintOutcome, commit_frozen_in_transaction};
                let disposition = match commit_frozen_in_transaction(
                    &mut tx, context.4, &record, &node, &fence, frozen,
                ).await? {
                    Ok(MapItemMintOutcome::Committed(receipt) | MapItemMintOutcome::AlreadyCommitted(receipt)) => {
                        request.target = Some(receipt.item_instance_id);
                        None
                    }
                    Err(MapItemMintError::Refused(_)) => Some(UseDisposition::StaleState),
                    Err(MapItemMintError::Unavailable(error)) => return Err(error),
                    Err(MapItemMintError::CapacityExceeded) => return Err(DurabilityError::Unavailable),
                    Err(_) => Some(UseDisposition::Rejected),
                };
                if let Some(disposition) = disposition {
                    return Ok(Some(ConsumeTransformResult::refused(disposition)));
                }
            }
            if let ActionContext::DispenserHouseTarget(house) = context.3 {
                super::db::lock_admission_relations(&mut tx).await?;
                if !house.dispenser_current(&mut tx, &node).await? {
                    return Ok(Some(ConsumeTransformResult::refused(UseDisposition::StaleState)));
                }
            } else if assert_current_equipment_in_transaction(&mut tx, &record, &node, &fence, Some(request.command), context.1.loop_content_digest()).await.is_err() {
                return Ok(Some(ConsumeTransformResult::refused(UseDisposition::Rejected)));
            }
            if let ActionContext::CarriedDemand(profile, carried_demand::DemandAction::Return) = context.3 {
                let Some(source) = carried_demand::return_source(&mut tx, fence, profile).await? else {
                    return Ok(Some(ConsumeTransformResult::refused(UseDisposition::NotPossible)));
                };
                request.source = source;
            }
            let ground_fences = ActionGroundFences { permit: context.4, recovery: &record, node: &node };
            let result = write(&mut tx, fence, &request, context.0, context.1, context.2, context.3, &ground_fences).await?;
            if result.disposition == UseDisposition::Committed { tx.commit(deadline).await?; }
            Ok(Some(result))
        })).await
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn write<C: ItemLoopContent>(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    native: &NativeGameplayState,
    content: &C,
    premium: Option<&dyn super::consume_transform_cosmetics::ItemCosmeticPremium>,
    ground: ActionContext<'_>,
    ground_fences: &ActionGroundFences<'_>,
) -> Result<ConsumeTransformResult, DurabilityError> {
    if let ActionContext::Ground(context) = ground {
        return ground::write(
            ground_fences.permit,
            tx,
            fence,
            request,
            native,
            content,
            context,
            premium,
            ground_fences,
        )
        .await;
    }
    // Named-House dispenser actions have already proved their current House fence;
    // they do not write Channel Ground and cannot borrow a Channel lane proof.
    let permit =
        (!matches!(ground, ActionContext::DispenserHouseTarget(_))).then_some(ground_fences.permit);
    let world = fence.runtime_scope.world_id();
    // The Character fence/root lock precedes item locks and equipment admission.
    let source = sqlx::query("SELECT to_jsonb(i) AS before_item,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,uuid_send(coalesce(e.parent_item_instance_id,n.parent_item_instance_id)) AS parent,coalesce(e.placement_ordinal,n.placement_ordinal,h.slot,1)::text AS ordinal,CASE WHEN h.item_instance_id IS NOT NULL THEN 2 WHEN n.item_instance_id IS NOT NULL THEN 4 ELSE 1 END AS custody,CASE WHEN h.item_instance_id IS NOT NULL THEN to_jsonb(h) WHEN n.item_instance_id IS NOT NULL THEN to_jsonb(n) ELSE to_jsonb(e) END AS source_location FROM game_item_instances i LEFT JOIN game_item_container_entries e ON e.item_instance_id=i.item_instance_id AND e.character_id=encode($2,'hex')::uuid LEFT JOIN game_item_container_slots b ON b.character_id=e.character_id AND b.item_instance_id=e.parent_item_instance_id LEFT JOIN game_item_nested_entries n ON n.item_instance_id=i.item_instance_id LEFT JOIN LATERAL game_item_loop_owner(n.parent_item_instance_id) owner ON n.item_instance_id IS NOT NULL LEFT JOIN game_character_equipment_slots h ON h.item_instance_id=i.item_instance_id AND h.character_id=encode($2,'hex')::uuid AND (h.slot=1 OR $4 OR (h.slot=10 AND i.definition_production_key IN ($5,$6)) OR (h.slot=$9 AND i.definition_production_key=$7) OR (h.slot=$10 AND i.definition_production_key=$8)) AND h.world_id=i.world_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($3,'hex')::uuid AND i.lifecycle=1 AND ((e.world_id=i.world_id AND b.world_id=i.world_id) OR h.item_instance_id IS NOT NULL OR (n.world_id=i.world_id AND owner.owner_character=encode($2,'hex')::uuid AND owner.depth BETWEEN 0 AND 7)) FOR UPDATE OF i")
        .bind(request.source.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(matches!(ground, ActionContext::CakeBaker(_))).bind(oteryn_gameplay_items::novelty_items::GHOSTSILVER_LANTERN_KEYS[0]).bind(oteryn_gameplay_items::novelty_items::GHOSTSILVER_LANTERN_KEYS[1]).bind(PROFILE.neck_slot).bind(PROFILE.ring_slot)
        .bind(i16::from(oteryn_gameplay_items::novelty_items::AMULET_SLOT))
        .bind(i16::from(oteryn_gameplay_items::novelty_items::CLAW_SLOT)).fetch_optional(&mut ***tx).await?;
    let Some(source) = source else {
        return Ok(ConsumeTransformResult::refused(UseDisposition::StaleState));
    };
    let definition = TypedDefinitionRef {
        family: source.try_get("definition_family")?,
        production_key: source.try_get("definition_production_key")?,
        revision_ref: source.try_get("definition_revision_ref")?,
    };
    // Seed use keeps its exact operand in the already proven extra-input slot, so
    // main and nested leaves share the same custody proof without widening rust.
    let npc_plan = match ground {
        ActionContext::CakeBaker(context) => {
            cake::prepare(
                tx,
                fence,
                request,
                &definition,
                source.try_get("quantity")?,
                context,
                source.try_get::<i32, _>("custody")? == 2,
            )
            .await?
        }
        ActionContext::WorldContribution(context) => {
            world_contribution::prepare(
                tx,
                fence,
                request,
                &definition,
                &source,
                context,
                ground_fences.recovery,
            )
            .await?
        }
        _ => None,
    };
    if npc_plan.is_none()
        && matches!(
            ground,
            ActionContext::CakeBaker(_) | ActionContext::WorldContribution(_)
        )
    {
        return Ok(ConsumeTransformResult::refused(
            UseDisposition::NothingToUse,
        ));
    }
    let targeted_plan = if let ActionContext::MimarCannon(cannon) = ground {
        let Some(plan) = mimar::prepare(tx, request, &definition, cannon).await? else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        Some(plan)
    } else if let ActionContext::EncounterItem(item) = ground {
        let Some(plan) = encounter_item::prepare(request, &definition, item) else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        Some(plan)
    } else if matches!(ground, ActionContext::SecretAgentJam) {
        let session = *fence.game_session_id.as_bytes();
        let command = request.command.command_id().get();
        let jammed =
            oteryn_gameplay_items::secret_agent::jammed_successor(&definition.production_key)
                .filter(|_| {
                    request.target.is_none()
                        && oteryn_gameplay_items::secret_agent::jams(
                            session,
                            command,
                            request.source,
                        )
                })
                .and_then(|id| native.item_policy_for_source_id(id))
                .and_then(|policy| {
                    super::spell_items_abi::QualifiedItemDefinition::from_native_policy(policy).ok()
                });
        let Some(jammed) = jammed else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        let Some(decay) = jammed
            .decay
            .filter(|decay| decay.target.as_ref() == Some(&definition))
        else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        Some(ActionPlan {
            recipe: SECRET_AGENT_JAM.into(),
            outputs: vec![(jammed.definition, 1)],
            consume_source: true,
            source_count: 1,
            effects: json!({"timed_output":{
                "duration_ms": decay.duration_millis,
                "decay_to": definition.production_key.rsplit(".i").next().and_then(|id| id.parse::<u32>().ok()),
            }}),
            extra_inputs: Vec::new(),
        })
    } else if let ActionContext::CarriedDemand(profile, action) = ground {
        let Some(plan) =
            carried_demand::prepare(tx, fence, request, &definition, native, profile, action)
                .await?
        else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        Some(plan)
    } else if npc_plan.is_some() {
        npc_plan
    } else if matches!(ground, ActionContext::Carried)
        && request.target.is_some()
        && oteryn_gameplay_items::talisman::recipe(&definition.production_key).is_some()
    {
        if source.try_get::<i32, _>("custody")? == 2 {
            return Ok(ConsumeTransformResult::refused(
                UseDisposition::NothingToUse,
            ));
        }
        match talisman::prepare(tx, fence, request, &definition, native).await? {
            Some(plan) => Some(plan),
            None => {
                return Ok(ConsumeTransformResult::refused(
                    UseDisposition::NothingToUse,
                ));
            }
        }
    } else if matches!(ground, ActionContext::Carried)
        && request.target.is_some()
        && oteryn_gameplay_items::item_cosmetics::rule(&definition.production_key)
            .is_some_and(|rule| rule.target_item_id.is_some())
    {
        if source.try_get::<i32, _>("custody")? == 2 {
            return Ok(ConsumeTransformResult::refused(
                UseDisposition::NothingToUse,
            ));
        }
        // Use the selected part as an extra input so nested custody and the receipt
        // use the same checks as other multi-piece recipes.
        match cosmetics::prepare(tx, fence, request, &definition, native, premium).await? {
            Preparation::Ready(plan) => Some(plan),
            Preparation::Refused(disposition) => {
                return Ok(ConsumeTransformResult::refused(disposition));
            }
            Preparation::Unrelated => return Err(DurabilityError::InvalidStoredState),
        }
    } else {
        match dispenser::prepare(
            tx,
            fence,
            request,
            &definition,
            source.try_get("quantity")?,
            native,
            ground,
            ground_fences.node,
        )
        .await?
        {
            Some(plan) => Some(plan),
            None if matches!(
                ground,
                ActionContext::Dispenser(_)
                    | ActionContext::DispenserMapTarget(_)
                    | ActionContext::DispenserHouseTarget(_)
            ) =>
            {
                return Ok(ConsumeTransformResult::refused(
                    UseDisposition::NothingToUse,
                ));
            }
            None => match watering::prepare(tx, fence, request, &definition, native, None).await? {
                Some(watering::Watering::Ready(plan)) => Some(plan),
                Some(watering::Watering::Refused(refused)) => return Ok(refused),
                None => planting::prepare_carried(tx, fence, request, &definition, native).await?,
            },
        }
    };
    let mut targeted_request = request.clone();
    if targeted_plan.is_some() {
        targeted_request.target = None;
    }
    let request = if targeted_plan.is_some() {
        &targeted_request
    } else {
        request
    };
    let secondary = if let Some(target_id) = request.target {
        sqlx::query("SELECT to_jsonb(i) AS before_item,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,uuid_send(e.parent_item_instance_id) AS parent,e.placement_ordinal::text AS ordinal FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) JOIN game_item_container_slots b ON b.character_id=e.character_id AND b.item_instance_id=e.parent_item_instance_id WHERE i.item_instance_id=encode($1,'hex')::uuid AND e.character_id=encode($2,'hex')::uuid AND i.world_id=encode($3,'hex')::uuid AND i.lifecycle=1 AND e.world_id=i.world_id AND b.world_id=i.world_id FOR UPDATE OF i")
            .bind(target_id.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).fetch_optional(&mut ***tx).await?
    } else {
        None
    };
    if request.target.is_some() && secondary.is_none() {
        return Ok(ConsumeTransformResult::refused(UseDisposition::StaleState));
    }
    let session = *fence.game_session_id.as_bytes();
    let command = request.command.command_id().get();
    let draw = if secondary.is_some() {
        let chance = reward_bag_bounded_draw(session, command, request.source, 1, 10_000)
            .ok_or(DurabilityError::InvalidStoredState)?;
        // LCM(1..=7): reducing this independent draw by any eligible count stays uniform.
        let selection = reward_bag_bounded_draw(session, command, request.source, 2, 420)
            .ok_or(DurabilityError::InvalidStoredState)?;
        selection * 10_000 + chance
    } else {
        reward_bag_bounded_draw(session, command, request.source, 3, 98)
            .ok_or(DurabilityError::InvalidStoredState)?
    };
    let mut repair = None;
    let conversion = if let Some(tool) = &secondary {
        let tool_definition = TypedDefinitionRef {
            family: tool.try_get("definition_family")?,
            production_key: tool.try_get("definition_production_key")?,
            revision_ref: tool.try_get("definition_revision_ref")?,
        };
        repair = oteryn_gameplay_items::novelty_items::plan_repair(
            native,
            &tool_definition,
            &definition,
            |domain, upper| {
                reward_bag_bounded_draw(session, command, request.source, domain, upper)
            },
        );
        oteryn_gameplay_items::event_planting::seed_conversion(
            native,
            &tool_definition,
            &definition,
        )
        .or_else(|| rust_conversion(native, &tool_definition, &definition, draw))
    } else {
        lottery_conversion(native, &definition, draw).or_else(|| {
            oteryn_gameplay_items::event_items::conversion(
                native,
                &definition,
                session,
                command,
                request.source,
            )
        })
    };
    let mut conversion = if matches!(ground, ActionContext::CrystalPackage) {
        let quantity: i64 = source.try_get("quantity")?;
        let Some(plan) =
            crystal_plan(native, &definition).filter(|_| request.target.is_none() && quantity == 1)
        else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::StaleState));
        };
        plan
    } else if let Some(plan) = targeted_plan {
        plan
    } else if let Some(plan) = repair {
        ActionPlan {
            recipe: plan.recipe,
            outputs: plan.outputs,
            consume_source: plan.consume_source,
            source_count: u32::from(plan.consume_source),
            effects: plan.effects,
            extra_inputs: Vec::new(),
        }
    } else if let Some(conversion) = conversion {
        let effects = if conversion.recipe == "oteryn:planting.ice-flower" {
            oteryn_gameplay_items::event_planting::seed_effects(None)
        } else {
            oteryn_gameplay_items::event_items::effects(&definition.production_key, None)
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| DurabilityError::InvalidStoredState)?
                .unwrap_or_else(|| json!({}))
        };
        ActionPlan {
            source_count:
                if oteryn_gameplay_items::reward_bag::event_containers::consumes_whole_stack(
                    &conversion.recipe,
                ) {
                    u32::try_from(source.try_get::<i64, _>("quantity")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?
                } else {
                    1
                },
            recipe: conversion.recipe,
            outputs: conversion.outputs,
            consume_source: true,
            effects,
            extra_inputs: Vec::new(),
        }
    } else if secondary.is_none() {
        if let Some(plan) = oteryn_gameplay_items::novelty_items::plan(
            native,
            &definition,
            session,
            command,
            request.source,
        ) {
            let plan = ActionPlan {
                recipe: plan.recipe,
                outputs: plan.outputs,
                consume_source: plan.consume_source,
                source_count: u32::from(plan.consume_source),
                effects: plan.effects,
                extra_inputs: Vec::new(),
            };
            keep_held_charm(tx, fence, plan).await?
        } else {
            match cosmetics::prepare(tx, fence, request, &definition, native, premium).await? {
                Preparation::Ready(plan) => plan,
                Preparation::Refused(disposition) => {
                    return Ok(ConsumeTransformResult::refused(disposition));
                }
                Preparation::Unrelated => {
                    return Ok(ConsumeTransformResult::refused(
                        UseDisposition::NothingToUse,
                    ));
                }
            }
        }
    } else {
        return Ok(ConsumeTransformResult::refused(
            UseDisposition::NothingToUse,
        ));
    };
    let source_kind: i32 = source.try_get("custody")?;
    let require_head = conversion
        .effects
        .get("require_head")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let worn = conversion.effects["personal"]["worn"].is_object();
    let source_ordinal: String = source.try_get("ordinal")?;
    let slot = (source_kind == 2).then_some(source_ordinal.as_str());
    if let Some(refused) = personal::refusal(tx, fence, request.source, &conversion, slot).await? {
        return Ok(refused);
    }
    let equipped_lantern = source_kind == 2
        && source_ordinal == "10"
        && oteryn_gameplay_items::novelty_items::is_ghostsilver_lantern(&definition.production_key)
        && conversion.effects["kind"] == "carried_transform";
    if equipped_lantern {
        // The selected output replaces this exact instance under its equipment fence.
        let [(after, 1)] = conversion.outputs.as_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if after.revision_ref != definition.revision_ref {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        }
        conversion.outputs.clear();
        conversion.consume_source = false;
        conversion.source_count = 0;
    }
    if !equipped_lantern
        && conversion.recipe != cake::RECIPE
        && ((require_head || worn) != (source_kind == 2)
            || (source_kind == 2 && conversion.consume_source))
    {
        return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
    }
    let before: Value = source.try_get("before_item")?;
    let source_location: Value = source.try_get("source_location")?;
    let parent: Option<Vec<u8>> = source.try_get("parent")?;
    if matches!(
        conversion.recipe.as_str(),
        cake::RECIPE | world_contribution::RECIPE
    ) {
        let capacity = if let Some(parent) = &parent {
            let bag = sqlx::query("SELECT definition_family,definition_production_key,definition_revision_ref FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1 FOR UPDATE")
                .bind(parent).fetch_one(&mut ***tx).await?;
            let definition = TypedDefinitionRef {
                family: bag.try_get("definition_family")?,
                production_key: bag.try_get("definition_production_key")?,
                revision_ref: bag.try_get("definition_revision_ref")?,
            };
            content
                .loop_facts(&definition)
                .and_then(|facts| facts.container_capacity)
                .ok_or(DurabilityError::InvalidStoredState)?
        } else {
            0
        };
        return persist_action(
            permit,
            tx,
            fence,
            request,
            native,
            &conversion,
            &before,
            None,
            parent.as_deref(),
            source_kind,
            &source_ordinal,
            capacity,
            &[],
            &source_location,
            None,
        )
        .await;
    }
    if !conversion.consume_source {
        if !conversion.outputs.is_empty()
            || secondary.is_some()
            || (!conversion.extra_inputs.is_empty()
                && conversion.recipe != "oteryn:planting.preserve")
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        return persist_action(
            permit,
            tx,
            fence,
            request,
            native,
            &conversion,
            &before,
            None,
            parent.as_deref(),
            source_kind,
            &source_ordinal,
            20,
            &[],
            &source_location,
            None,
        )
        .await;
    }
    let parent = parent.ok_or(DurabilityError::InvalidStoredState)?;
    let event_reward = conversion.recipe.starts_with("oteryn:event-container.");
    // muck_remover.lua:2: one product is an empty container.
    let fresh_container = event_reward
        || (secondary.is_some() && conversion.recipe.starts_with("oteryn:novelty-item."));
    if event_reward {
        // A donor count can denote several nonstackable decorations. Each gets a fresh
        // identity and slot; never mint an illegal quantity on a nonstackable instance.
        let mut split = Vec::new();
        for (definition, count) in conversion.outputs {
            let maximum = content
                .loop_facts(&definition)
                .and_then(|facts| stack_maximum(facts.stack).ok().map(|(maximum, _)| maximum))
                .unwrap_or(0);
            if maximum == 0 {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            }
            let mut remaining = count;
            while remaining > 0 {
                let quantity = remaining.min(maximum);
                split.push((definition.clone(), quantity));
                remaining -= quantity;
            }
        }
        conversion.outputs = split;
    }
    let quantity: i64 = source.try_get("quantity")?;
    let additional_freed = conversion
        .extra_inputs
        .iter()
        .filter(|input| {
            input.parent.as_slice() == parent.as_slice()
                && input.before.get("quantity").and_then(Value::as_i64)
                    == Some(i64::from(input.count))
        })
        .count();
    let additional_freed =
        i64::try_from(additional_freed).map_err(|_| DurabilityError::InvalidStoredState)?;
    // A fully consumed carried input frees a tree entry wherever it sits, also
    // in another container than the output parent (an exhausted keg in its own bag).
    let tree_freed = conversion
        .extra_inputs
        .iter()
        .filter(|input| {
            matches!(input.source_kind, 1 | 4)
                && input.before.get("quantity").and_then(Value::as_i64)
                    == Some(i64::from(input.count))
        })
        .count();
    let tree_freed = i64::try_from(tree_freed).map_err(|_| DurabilityError::InvalidStoredState)?;
    let occupied: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)+(SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)").bind(&parent).fetch_one(&mut ***tx).await?;
    let tree_count: i64 =
        sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_one(&mut ***tx)
            .await?;
    let slots_needed = i64::try_from(conversion.outputs.len())
        .map_err(|_| DurabilityError::InvalidStoredState)?
        - i64::from(quantity == i64::from(conversion.source_count))
        - additional_freed;
    let tree_slots_needed = slots_needed + additional_freed - tree_freed;
    let bag = sqlx::query("SELECT definition_family,definition_production_key,definition_revision_ref FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1 FOR UPDATE")
        .bind(&parent).fetch_one(&mut ***tx).await?;
    let bag_definition = TypedDefinitionRef {
        family: bag.try_get("definition_family")?,
        production_key: bag.try_get("definition_production_key")?,
        revision_ref: bag.try_get("definition_revision_ref")?,
    };
    let authored_capacity = content
        .loop_facts(&bag_definition)
        .and_then(|f| f.container_capacity)
        .unwrap_or(0);
    let capacity = if event_reward
        || conversion.recipe == "oteryn:dispenser.fill"
        || conversion.recipe == cake::RECIPE
        || conversion.recipe == carried_demand::RECIPE
        || conversion.recipe.starts_with("oteryn:novelty-item.")
        || conversion.recipe.starts_with("oteryn:item-cosmetic.")
    {
        authored_capacity
    } else {
        authored_capacity.min(20)
    };
    let parent_capacity = capacity;
    // Crystal cask_and_kegs.lua:47-53 (Player:addItem map fallback): a dispenser
    // that cannot place its potions in the carried tree drops them at the player.
    let refusal = 'carried: {
        if tree_count + tree_slots_needed > 500
            || occupied + slots_needed > i64::from(parent_capacity)
        {
            break 'carried Some(UseDisposition::NoRoom);
        }
        // Whole carried weight and capacity use the same locked projection as the item loop.
        let carried = match carried_weight(tx, fence.character_id, *world.as_bytes(), content).await
        {
            Ok(w) => w,
            Err(_) => return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible)),
        };
        let Some(used_weight) = content.loop_facts(&definition).and_then(|f| f.weight) else {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        };
        let mut output_weight = 0_u64;
        for (definition, count) in &conversion.outputs {
            let Some(facts) = content.loop_facts(definition) else {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            };
            let Some(weight) = facts.weight else {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            };
            if (facts.container_capacity.is_some() && !(fresh_container && *count == 1))
                || *count
                    > stack_maximum(facts.stack)
                        .map(|(maximum, _)| maximum)
                        .unwrap_or(0)
            {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            }
            output_weight += u64::from(weight) * u64::from(*count);
        }
        let secondary_weight = if let Some(tool) = &secondary {
            let tool_definition = TypedDefinitionRef {
                family: tool.try_get("definition_family")?,
                production_key: tool.try_get("definition_production_key")?,
                revision_ref: tool.try_get("definition_revision_ref")?,
            };
            let Some(weight) = content.loop_facts(&tool_definition).and_then(|f| f.weight) else {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            };
            u64::from(weight)
        } else {
            0
        };
        let mut extra_weight = 0_u64;
        // A depleted placed dispenser is retired atomically, but its Ground weight
        // was never part of the carried projection and cannot free carrying capacity.
        for input in conversion
            .extra_inputs
            .iter()
            .filter(|input| matches!(input.source_kind, 1 | 4))
        {
            let definition = TypedDefinitionRef {
                family: input
                    .before
                    .get("definition_family")
                    .and_then(Value::as_str)
                    .ok_or(DurabilityError::InvalidStoredState)?
                    .to_owned(),
                production_key: input
                    .before
                    .get("definition_production_key")
                    .and_then(Value::as_str)
                    .ok_or(DurabilityError::InvalidStoredState)?
                    .to_owned(),
                revision_ref: input
                    .before
                    .get("definition_revision_ref")
                    .and_then(Value::as_str)
                    .ok_or(DurabilityError::InvalidStoredState)?
                    .to_owned(),
            };
            let Some(weight) = content
                .loop_facts(&definition)
                .and_then(|facts| facts.weight)
            else {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            };
            extra_weight = extra_weight
                .checked_add(u64::from(weight) * u64::from(input.count))
                .ok_or(DurabilityError::InvalidStoredState)?;
        }
        let capacity =
            read_derived_transfer_capacity_centi_oz(tx, fence.character_id, content).await?;
        if carried
            .checked_sub(u64::from(used_weight) * u64::from(conversion.source_count))
            .and_then(|w| w.checked_sub(secondary_weight))
            .and_then(|w| w.checked_sub(extra_weight))
            .and_then(|w| w.checked_add(output_weight))
            .is_none_or(|w| w > capacity)
        {
            break 'carried Some(UseDisposition::NotPossible);
        }
        None
    };
    let mut overflow = None;
    let mut house_ordinal = None;
    if let Some(disposition) = refusal {
        match ground {
            ActionContext::Dispenser(context) if let Some(destination) = &context.overflow => {
                overflow = dispenser::ground_overflow(fence, native, &mut conversion, destination)?;
                if overflow.is_none() {
                    return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
                }
            }
            ActionContext::DispenserHouseTarget(_)
                if dispenser::portable_output(native, &conversion)? =>
            {
                house_ordinal =
                    dispenser::house_overflow_ordinal(tx, fence, &mut conversion).await?;
                if house_ordinal.is_none() {
                    return Ok(ConsumeTransformResult::refused(UseDisposition::NoRoom));
                }
            }
            _ => return Ok(ConsumeTransformResult::refused(disposition)),
        }
    }
    let highest: String = sqlx::query_scalar("SELECT coalesce(max(placement_ordinal),0)::text FROM (SELECT placement_ordinal FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid UNION ALL SELECT placement_ordinal FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) entries").bind(&parent).fetch_one(&mut ***tx).await?;
    let mut ordinal: u64 = highest
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let mut outputs = Vec::new();
    for (position, (definition, count)) in conversion.outputs.iter().enumerate() {
        let output_ordinal = if let Some(ordinal) = &house_ordinal {
            ordinal.clone()
        } else if overflow.is_some() {
            sqlx::query_scalar::<_, i64>("SELECT nextval('game_item_ground_stack_ordinal_seq')")
                .fetch_one(&mut ***tx)
                .await?
                .to_string()
        } else if quantity == i64::from(conversion.source_count) && position == 0 {
            source.try_get::<String, _>("ordinal")?
        } else {
            ordinal = ordinal
                .checked_add(1)
                .ok_or(DurabilityError::InvalidStoredState)?;
            ordinal.to_string()
        };
        let item: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
            .fetch_one(&mut ***tx)
            .await?;
        let decay = if let Some(expected) = conversion
            .effects
            .get("timed_output")
            .filter(|value| !value.is_null())
        {
            let policy = native
                .item_policy(&definition.production_key, &definition.revision_ref)
                .ok_or(DurabilityError::InvalidStoredState)?;
            let qualified =
                super::spell_items_abi::QualifiedItemDefinition::from_native_policy(policy)
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
            let decay = qualified.decay.ok_or(DurabilityError::InvalidStoredState)?;
            let expected_target = expected
                .get("decay_to")
                .and_then(Value::as_u64)
                .map(|id| format!("oteryn:item.tibia.i{id}"));
            if *count != 1
                || qualified.stack_maximum != 1
                || qualified.container_capacity.is_some()
                || expected.get("duration_ms").and_then(Value::as_u64)
                    != Some(u64::from(decay.duration_millis))
                || decay.target.as_ref().map(|target| &target.production_key)
                    != expected_target.as_ref()
            {
                return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
            }
            Some(
                json!({"duration_millis": decay.duration_millis, "target": decay.target.as_ref().map(|target|
                json!({"family": target.family, "key": target.production_key, "revision": target.revision_ref}))}),
            )
        } else {
            None
        };
        let mut output = json!({"item": item, "key": definition.production_key, "revision": definition.revision_ref,
            "count": count, "ordinal": output_ordinal, "decay": decay});
        let watered = conversion.recipe == WATERING_RECIPE;
        if watered && !authored_pot_decay(native, definition)? {
            return Ok(ConsumeTransformResult::refused(UseDisposition::NotPossible));
        }
        if watered || conversion.recipe == "oteryn:planting.ice-flower" {
            super::spell_item_temporal::event_items::decorate_output(native, &mut output)?;
        }
        outputs.push(output);
    }
    let secondary_before = secondary
        .as_ref()
        .map(|row| row.try_get::<Value, _>("before_item"))
        .transpose()?;
    persist_action(
        permit,
        tx,
        fence,
        request,
        native,
        &conversion,
        &before,
        secondary_before.as_ref(),
        Some(&parent),
        source_kind,
        &source_ordinal,
        parent_capacity,
        &outputs,
        &source_location,
        overflow
            .as_ref()
            .map(|placement| (ground_fences, placement)),
    )
    .await
}

fn authored_pot_decay(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Result<bool, DurabilityError> {
    let policy = native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let qualified = super::spell_items_abi::QualifiedItemDefinition::from_native_policy(policy)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let decay = qualified.decay.as_ref().map(|decay| {
        let target = decay.target.as_ref();
        (
            decay.duration_millis,
            target.map(|target| target.production_key.as_str()),
        )
    });
    Ok(watering::decays_as_authored(definition, decay))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn persist_action(
    permit: Option<&super::spell_owner_commit::SpellLanePermit>,
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    native: &NativeGameplayState,
    plan: &ActionPlan,
    before: &Value,
    secondary_before: Option<&Value>,
    parent: Option<&[u8]>,
    source_kind: i32,
    source_ordinal: &str,
    parent_capacity: u32,
    outputs: &[Value],
    source_location: &Value,
    ground_admission: Option<(&ActionGroundFences<'_>, &GroundPlacement)>,
) -> Result<ConsumeTransformResult, DurabilityError> {
    // Named-House transforms do not touch key-33 tables; every Ground path must
    // retain and validate its caller's lane proof before writing the receipt or items.
    if source_kind == 3 && permit.is_none() {
        return Err(DurabilityError::InvalidStoredState);
    }
    if let Some(permit) = permit {
        permit.check_scope(fence.runtime_scope)?;
    }
    let ground_reward = source_kind == 3
        && parent.is_none()
        && plan.effects.get("kind").and_then(Value::as_str) == Some("reward");
    let overflow = plan.effects.get("dispenser_ground");
    let house_overflow = plan.effects["dispenser_house_overflow"].as_bool() == Some(true);
    let has_overflow = overflow.is_some() || house_overflow;
    if ground_admission.is_some() != (ground_reward || overflow.is_some()) {
        return Err(DurabilityError::InvalidStoredState);
    }
    if if plan.recipe == cake::RECIPE {
        !cake::valid_shape(plan)
    } else {
        plan.consume_source != (plan.source_count > 0)
            || plan.source_count > 100
            || plan.extra_inputs.len() > 8
            || plan.extra_inputs.iter().any(|input| {
                input.count == 0 || input.count != 1 || !matches!(input.source_kind, 1 | 3 | 4 | 5)
            })
    } {
        return Err(DurabilityError::InvalidStoredState);
    }
    let world = fence.runtime_scope.world_id();
    let operation = plan
        .effects
        .get("operation")
        .and_then(Value::as_str)
        .filter(|_| plan.recipe == world_contribution::RECIPE);
    let (transaction, event, occurred): (String, String, i64) = sqlx::query_as("SELECT coalesce($1::uuid,game_character_uuid_v7())::text,game_character_uuid_v7()::text,(extract(epoch FROM clock_timestamp())*1000)::bigint").bind(operation).fetch_one(&mut ***tx).await?;
    let tuple = tx.tuple();
    let extra_inputs = plan.extra_inputs.iter().map(|input| json!({
        "item": uuid_text(input.item), "before": input.before,
        "parent": uuid_text(input.parent), "ordinal": input.ordinal, "count": input.count, "source_kind": input.source_kind,
    })).collect::<Vec<_>>();
    let proof = audit::action_proof(
        fence,
        request,
        &plan.recipe,
        native.source_digest(),
        before,
        secondary_before,
        outputs,
        plan.consume_source,
        plan.source_count,
        &plan.effects,
        &extra_inputs,
        source_kind,
        source_location,
    )?;
    let audit_context = json!({"scope_generation": fence.scope_ownership_generation.get(),
        "lease_generation": fence.character_lease_generation,
        "connection_generation": fence.connection_generation.get()});
    let (proof, audit_commitment) = if audit::payload_fits(&proof) {
        (proof, None)
    } else {
        // The database defines the single canonical byte representation. Hash the
        // complete prospective receipt there; the deferred proof recomputes it from
        // the actual immutable row and decodes the actual outbox Craft commitment.
        let basis = json!({"transaction_id": transaction, "event_id": event,
            "game_session_id": uuid_text(*fence.game_session_id.as_bytes()),
            "command_id": request.command.command_id().get().to_string(),
            "character_id": uuid_text(*fence.character_id.as_bytes()),
            "world_id": uuid_text(*world.as_bytes()), "intent": bytea_text(&request.intent),
            "recipe": plan.recipe, "source_item_instance_id": uuid_text(request.source),
            "parent_item_instance_id": parent.map(|id| <[u8; 16]>::try_from(id).map(uuid_text)).transpose()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            "source_ordinal": source_ordinal, "secondary_item_instance_id": uuid_text(request.target.unwrap_or(request.source)),
            "before_secondary": secondary_before.unwrap_or(before), "before_item": before,
            "outputs": outputs, "occurred_at": occurred, "parent_capacity": parent_capacity,
            "consume_source": plan.consume_source, "source_count": plan.source_count,
            "effects": plan.effects, "extra_inputs": extra_inputs, "source_kind": source_kind,
            "content_digest": bytea_text(&native.source_digest()), "source_location": source_location,
            "audit_context": audit_context});
        let digest: Vec<u8> = sqlx::query_scalar("SELECT sha256(convert_to(game_item_action_commitment_basis(jsonb_populate_record(NULL::game_item_consume_transform_records,$1))::text,'UTF8'))")
            .bind(basis).fetch_one(&mut ***tx).await?;
        (audit::compact_proof(&transaction, &digest)?, Some(digest))
    };
    let envelope = audit::encode(
        fence,
        request,
        proof,
        &transaction,
        &event,
        occurred,
        tuple.tuple(),
    )?;
    // Achievement writes use their existing in-transaction owner and the same event.
    if plan.recipe == "oteryn:potion.demonic-blood.v1" {
        super::account_achievement::add_progress(
            tx,
            fence.character_id,
            TRANSFORM_REWARDS.barkeeper,
            TRANSFORM_REWARDS.blood_uses,
            oteryn_gameplay_progression::achievement_granters::TRANSFORM_SOURCE_KIND,
            event.as_bytes(),
        )
        .await?;
    } else if plan.recipe == SECRET_AGENT_JAM {
        super::account_achievement::add_progress(
            tx,
            fence.character_id,
            TRANSFORM_REWARDS.bad_timing,
            TRANSFORM_REWARDS.jam_uses,
            oteryn_gameplay_progression::achievement_granters::TRANSFORM_SOURCE_KIND,
            &super::item_mint::uuid_text(&event)?,
        )
        .await?;
    }
    apply_achievements(tx, fence, &plan.effects, &event).await?;
    grant_blessing(tx, fence, plan, &event).await?;
    if plan.recipe == carried_demand::RECIPE
        && plan.effects["quest"].as_str() == Some(carried_demand::DEMONS_LULLABY.quest)
        && plan.effects["returning"].as_bool() == Some(true)
    {
        carried_demand::grant_return(tx, fence, &super::item_mint::uuid_text(&event)?).await?;
    }
    use oteryn_gameplay_progression::achievement_granters::{self, TRANSFORM_SOURCE_KIND};
    let progress = if plan.recipe == "oteryn:lottery-ticket.v1" && plan.outputs.is_empty() {
        // TibiaWiki page 62544, revision 844225: only a blank ticket counts.
        Some(achievement_granters::JINX)
    } else if plan.recipe.starts_with("oteryn:event-container.") {
        before["definition_production_key"]
            .as_str()
            .and_then(achievement_granters::christmas_bundle)
    } else {
        None
    };
    if let Some(progress) = progress {
        super::account_achievement::add_progress(
            tx,
            fence.character_id,
            progress.key,
            progress.total,
            TRANSFORM_SOURCE_KIND,
            event.as_bytes(),
        )
        .await?;
    }
    // Keep the established rust-remover achievement. Seed use is another two-input
    // conversion, so source recipe rather than operand count qualifies this progress.
    if plan.recipe.starts_with("oteryn:rust-remover.") && !plan.outputs.is_empty() {
        use oteryn_gameplay_progression::achievement_granters::POLISHER;
        super::account_achievement::add_progress(
            tx,
            fence.character_id,
            POLISHER.key,
            POLISHER.total,
            TRANSFORM_SOURCE_KIND,
            event.as_bytes(),
        )
        .await?;
    }
    sqlx::query("INSERT INTO game_item_consume_transform_records(transaction_id,event_id,game_session_id,command_id,character_id,world_id,intent,recipe,source_item_instance_id,parent_item_instance_id,source_ordinal,secondary_item_instance_id,before_secondary,before_item,outputs,occurred_at,envelope_sha256,parent_capacity,consume_source,effects,extra_inputs,source_kind,content_digest,source_location,source_count,audit_context,audit_commitment_sha256) VALUES($1::uuid,$2::uuid,encode($3,'hex')::uuid,$4::text::numeric,encode($5,'hex')::uuid,encode($6,'hex')::uuid,$7,$8,encode($9,'hex')::uuid,encode($10,'hex')::uuid,$11::text::numeric,encode($12,'hex')::uuid,$13,$14,$15,$16,sha256($17),$18,$19,$20,$21,$22,$23,$24,$25,$26,$27)")
        .bind(&transaction).bind(&event).bind(fence.game_session_id.as_bytes().as_slice())
        .bind(request.command.command_id().get().to_string()).bind(fence.character_id.as_bytes().as_slice())
        .bind(world.as_bytes().as_slice()).bind(&request.intent).bind(&plan.recipe).bind(request.source.as_slice())
        .bind(parent).bind(source_ordinal).bind(request.target.unwrap_or(request.source).as_slice())
        .bind(secondary_before.unwrap_or(before)).bind(before).bind(json!(outputs)).bind(occurred).bind(&envelope)
        .bind(i32::try_from(parent_capacity).map_err(|_| DurabilityError::InvalidStoredState)?)
        .bind(plan.consume_source).bind(&plan.effects).bind(json!(extra_inputs)).bind(source_kind)
        .bind(native.source_digest().as_slice()).bind(source_location).bind(i64::from(plan.source_count)).bind(&audit_context).bind(audit_commitment).execute(&mut ***tx).await?;
    super::consume_transform_cosmetics::apply(tx, fence, request, plan, &transaction).await?;
    if plan.recipe == UNPACK_CRYSTAL {
        sqlx::query("UPDATE game_item_instances SET definition_production_key=$3,last_transaction_id=$2::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(request.source.as_slice()).bind(&transaction).bind(PROFILE.unpacked_crystal).execute(&mut ***tx).await?;
    }
    if source_kind == 5 {
        house::apply_in_transaction(tx, &transaction).await?;
    }
    if source_kind == 2 && plan.effects["kind"] == "carried_transform" {
        sqlx::query("SELECT game_ghostsilver_equipped_apply($1::uuid)")
            .bind(&transaction)
            .execute(&mut ***tx)
            .await?;
    }
    if plan.consume_source
        && !(source_kind == 5
            && plan.effects.get("kind").and_then(Value::as_str) == Some("house_decoration"))
    {
        consume_count(
            permit,
            tx,
            request.source,
            before,
            &transaction,
            source_kind,
            plan.source_count,
        )
        .await?;
        if let Some(target) = request.target {
            consume_count(
                permit,
                tx,
                target,
                secondary_before.ok_or(DurabilityError::InvalidStoredState)?,
                &transaction,
                1,
                1,
            )
            .await?;
        }
    }
    // Afflicted Ground USE leaves the clicked trigger intact and spends all six
    // carried pieces. SQL admits this exact exception with the same owner proofs.
    let dispenser = plan.recipe == "oteryn:dispenser.fill";
    if plan.recipe == cake::RECIPE {
        cake::apply_extra_inputs(tx, plan, &transaction).await?;
    } else if !dispenser || has_overflow {
        // An exhausted placed dispenser frees its floor slot before overflow admission.
        for input in &plan.extra_inputs {
            consume_count(
                permit,
                tx,
                input.item,
                &input.before,
                &transaction,
                input.source_kind,
                input.count,
            )
            .await?;
        }
    }
    cake::apply_equipment(tx, fence, plan, &transaction).await?;
    for (ordinal, output) in outputs.iter().enumerate() {
        if let Some((fences, context)) = ground_admission {
            // Actual source consumption above determines whether its root remains.
            // A refusal drops this entire transaction, including source and receipt.
            if let Some(disposition) =
                ground::admit_output(tx, fence, fences, context, output).await?
            {
                return Ok(ConsumeTransformResult::refused(disposition));
            }
        }
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,'Item',$1->>'key',$1->>'revision',($1->>'count')::bigint,1,$3::uuid)")
            .bind(output).bind(world.as_bytes().as_slice()).bind(&transaction).execute(&mut ***tx).await?;
        match if house_overflow {
            5
        } else if overflow.is_some() {
            3
        } else if source_kind == 3 && parent.is_some() {
            1
        } else {
            source_kind
        } {
            5 => {
                sqlx::query("SELECT game_item_dispenser_place_house_overflow($1::uuid)")
                    .bind(&transaction)
                    .execute(&mut ***tx)
                    .await?;
            }
            3 => {
                sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT ($1->>'item')::uuid,g.world_id,g.channel_id,g.runtime_scope_ownership_generation,g.spatial_position,g.corpse_ref,g.map_revision,g.content_revision,g.native_room_placement_context,($1->>'ordinal')::bigint FROM jsonb_populate_record(NULL::game_item_ground_locations,$2) g")
                    .bind(output).bind(overflow.unwrap_or(source_location)).execute(&mut ***tx).await?;
            }
            4 => {
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,($1->>'ordinal')::numeric,$4::uuid)")
                    .bind(output).bind(world.as_bytes().as_slice()).bind(parent).bind(&transaction).execute(&mut ***tx).await?;
            }
            _ => {
                sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(($1->>'item')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,($1->>'ordinal')::numeric,$5::uuid)")
                    .bind(output).bind(world.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(parent).bind(&transaction).execute(&mut ***tx).await?;
            }
        }
        super::spell_item_temporal::schedule_action_item_in_transaction(
            tx,
            &transaction,
            u32::try_from(ordinal + 1).map_err(|_| DurabilityError::InvalidStoredState)?,
            output,
            native.source_digest(),
            occurred,
        )
        .await?;
        super::spell_item_temporal::event_items::schedule_consume_output(
            tx,
            output,
            &transaction,
            i32::try_from(ordinal + 1).map_err(|_| DurabilityError::InvalidStoredState)?,
            occurred,
        )
        .await?;
    }
    // Crystal cask_and_kegs.lua:43-54: retain the leftover empty flasks first,
    // create the filled potions, then debit/remove the dispenser. The source
    // debit above leaves every unfilled flask untouched before potion creation.
    if dispenser {
        dispenser::apply(tx, fence, plan, &transaction).await?;
        for input in plan.extra_inputs.iter().filter(|_| !has_overflow) {
            consume_count(
                permit,
                tx,
                input.item,
                &input.before,
                &transaction,
                input.source_kind,
                input.count,
            )
            .await?;
        }
    }
    sqlx::query("INSERT INTO game_item_audit_outbox(event_id,transaction_id,transaction_ordinal,transaction_count,event_type_id,schema_revision,retention_profile_id,item_instance_id,occurred_at,expires_at,envelope,envelope_sha256,publication_state) VALUES($1::uuid,$2::uuid,1,1,2,$3,$4,encode($5,'hex')::uuid,$6,$6+$7,$8,sha256($8),1)")
        .bind(&event).bind(&transaction).bind(i64::from(tuple.schema_revision())).bind(tuple.retention_profile_id())
        .bind(request.source.as_slice()).bind(occurred).bind(super::item_mint_audit::AUDIT_RETENTION_P90D_MS)
        .bind(&envelope).execute(&mut ***tx).await?;
    Ok(ConsumeTransformResult {
        disposition: UseDisposition::Committed,
        fresh: true,
        effects: plan.effects.clone(),
        recipe: Some(plan.recipe.clone()),
    })
}

async fn consume_count(
    permit: Option<&super::spell_owner_commit::SpellLanePermit>,
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    item: [u8; 16],
    before: &Value,
    transaction: &str,
    source_kind: i32,
    count: u32,
) -> Result<(), DurabilityError> {
    if source_kind == 3 && permit.is_none() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let quantity = before
        .get("quantity")
        .and_then(Value::as_i64)
        .ok_or(DurabilityError::InvalidStoredState)?;
    if count == 0 || i64::from(count) > quantity || !matches!(source_kind, 1..=5) {
        return Err(DurabilityError::InvalidStoredState);
    }
    let changed = sqlx::query("UPDATE game_item_instances SET quantity=quantity-$3,lifecycle=CASE WHEN quantity=$3 THEN 2 ELSE 1 END,last_transaction_id=$2::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(item.as_slice()).bind(transaction).bind(i64::from(count)).execute(&mut ***tx).await?.rows_affected();
    if changed != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    if quantity == i64::from(count) {
        if source_kind == 5 {
            sqlx::query("SELECT game_item_dispenser_house_retire($1::uuid)")
                .bind(transaction)
                .execute(&mut ***tx)
                .await?;
            return Ok(());
        }
        let sql = match source_kind {
            2 => {
                "DELETE FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid"
            }
            3 => {
                "DELETE FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid"
            }
            4 => {
                "DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid"
            }
            _ => {
                "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid"
            }
        };
        if sqlx::query(sql)
            .bind(item.as_slice())
            .execute(&mut ***tx)
            .await?
            .rows_affected()
            != 1
        {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    Ok(())
}

/// A charm whose blessing is held, or bought and still to be delivered, is not spent.
pub(super) async fn keep_held_charm(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    mut plan: ActionPlan,
) -> Result<ActionPlan, DurabilityError> {
    let Some(key) = plan.effects.get("blessing").and_then(Value::as_str) else {
        return Ok(plan);
    };
    let held: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_blessings
             WHERE character_id=encode($1,'hex')::uuid AND blessing_key=$2)
         OR EXISTS(SELECT 1 FROM game_store_service_purchases
             WHERE character_id=encode($1,'hex')::uuid AND kind='BLESSINGS'
               AND operation_id IS NULL AND $2=ANY(blessing_keys))",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(key)
    .fetch_one(&mut ***tx)
    .await?;
    if held {
        let kept = serde_json::from_value::<oteryn_gameplay_items::novelty_items::NoveltyEffects>(
            plan.effects,
        )
        .ok()
        .and_then(|effects| effects.blessing_already_held())
        .ok_or(DurabilityError::InvalidStoredState)?;
        plan.effects =
            serde_json::to_value(kept).map_err(|_| DurabilityError::InvalidStoredState)?;
        plan.consume_source = false;
        plan.source_count = 0;
    }
    Ok(plan)
}

/// The receipt of this transaction proves the grant (migration 5289).
async fn grant_blessing(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    plan: &ActionPlan,
    event: &str,
) -> Result<(), DurabilityError> {
    let Some(key) = plan.effects.get("blessing").and_then(Value::as_str) else {
        return Ok(());
    };
    if !plan.consume_source {
        return Err(DurabilityError::InvalidStoredState);
    }
    let granted = sqlx::query(
        "INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
         VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(key)
    .bind(event)
    .execute(&mut ***tx)
    .await?
    .rows_affected();
    if granted != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

async fn apply_achievements(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    effects: &Value,
    event: &str,
) -> Result<(), DurabilityError> {
    if effects.get("kind").and_then(Value::as_str) == Some("house_decoration") {
        let event = super::item_mint::uuid_text(event)?;
        let family = effects.get("decoration_family").and_then(Value::as_str);
        // Crystal birdcage.lua:3-9 transforms a full cage to 2975 on the rare roll.
        // TibiaWiki awards Oops on the use that leaves the cage empty.
        if family == Some("birdcage")
            && effects.get("source_item_id").and_then(Value::as_u64)
                == Some(TRANSFORM_REWARDS.full_cage)
            && effects["house_after"]["key"].as_str() == Some(TRANSFORM_REWARDS.empty_cage)
        {
            super::account_achievement::grant_missing(
                tx,
                fence.character_id,
                &[TRANSFORM_REWARDS.oops],
                oteryn_gameplay_progression::item_use_achievement::SOURCE_KIND,
                &event,
            )
            .await?;
        }
        let progress = effects
            .get("achievement_progress")
            .and_then(Value::as_array)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let rule = match family {
            // Crystal data-global/scripts/actions/other/music.lua:65-66.
            Some("music") => Some((TRANSFORM_REWARDS.rockstar, TRANSFORM_REWARDS.music_uses)),
            // TibiaWiki page 62811, revision 844405 excludes exhausted mirror uses.
            Some("mirror")
                if effects
                    .get("decoration_cooldown")
                    .is_some_and(Value::is_object) =>
            {
                Some((TRANSFORM_REWARDS.vanity, TRANSFORM_REWARDS.mirror_uses))
            }
            _ => None,
        };
        for row in progress {
            let (key, total) = rule.ok_or(DurabilityError::InvalidStoredState)?;
            if row.get("key").and_then(Value::as_str) != Some(key)
                || row.get("target").and_then(Value::as_u64) != Some(u64::from(total))
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            super::account_achievement::add_progress(
                tx,
                fence.character_id,
                key,
                total,
                oteryn_gameplay_progression::item_use_achievement::SOURCE_KIND,
                &event,
            )
            .await?;
        }
        return Ok(());
    }
    let Ok(effects) = serde_json::from_value::<oteryn_gameplay_items::novelty_items::NoveltyEffects>(
        effects.clone(),
    ) else {
        return Ok(());
    };
    let event = super::item_mint::uuid_text(event)?;
    let kind = oteryn_gameplay_progression::item_use_achievement::SOURCE_KIND;
    if let Some(key) = &effects.achievement {
        super::account_achievement::grant_missing(
            tx,
            fence.character_id,
            &[key.as_str()],
            kind,
            &event,
        )
        .await?;
    }
    for progress in &effects.achievement_progress {
        super::account_achievement::add_progress(
            tx,
            fence.character_id,
            &progress.key,
            progress.target,
            kind,
            &event,
        )
        .await?;
    }
    if effects.dice_value == Some(6) {
        let previous: Vec<i32> = sqlx::query_scalar("SELECT (effects->>'dice_value')::integer FROM game_item_consume_transform_records WHERE character_id=encode($1,'hex')::uuid AND effects->>'kind'='dice' ORDER BY receipt_sequence DESC LIMIT 2")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_all(&mut ***tx).await?;
        if previous == [6, 6] {
            super::account_achievement::grant_missing(
                tx,
                fence.character_id,
                &[TRANSFORM_REWARDS.beast],
                kind,
                &event,
            )
            .await?;
        }
    }
    Ok(())
}

fn uuid_text(bytes: [u8; 16]) -> String {
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn bytea_text(bytes: &[u8]) -> String {
    format!(
        "\\x{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

/// Lock one actual carried component under the same bounded bag-root proof as USE.
/// A supplied handle must resolve to this instance inside the current character's bags.
pub(super) async fn lock_carried_component(
    tx: &mut super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    key: &str,
    revision: &str,
    selected: Option<sqlx::types::Uuid>,
) -> Result<Option<ExtraInput>, DurabilityError> {
    let row = sqlx::query(
            "SELECT uuid_send(i.item_instance_id) AS item,to_jsonb(i) AS before_item,uuid_send(coalesce(e.parent_item_instance_id,n.parent_item_instance_id)) AS parent,coalesce(e.placement_ordinal,n.placement_ordinal)::text AS ordinal,CASE WHEN n.item_instance_id IS NULL THEN 1 ELSE 4 END AS source_kind FROM game_item_instances i LEFT JOIN game_item_container_entries e ON e.item_instance_id=i.item_instance_id AND e.character_id=encode($1,'hex')::uuid LEFT JOIN game_item_container_slots b ON b.character_id=e.character_id AND b.item_instance_id=e.parent_item_instance_id LEFT JOIN game_item_nested_entries n ON n.item_instance_id=i.item_instance_id LEFT JOIN LATERAL game_item_loop_owner(n.parent_item_instance_id) owner ON n.item_instance_id IS NOT NULL WHERE i.world_id=encode($4,'hex')::uuid AND ((e.world_id=i.world_id AND b.world_id=i.world_id) OR (n.world_id=i.world_id AND owner.owner_character=encode($1,'hex')::uuid AND owner.depth BETWEEN 0 AND 7)) AND i.definition_family='Item' AND i.definition_production_key=$2 AND i.definition_revision_ref=$3 AND i.lifecycle=1 AND i.quantity>0 AND ($5::uuid IS NULL OR i.item_instance_id=$5) ORDER BY i.item_instance_id LIMIT 1 FOR UPDATE OF i",
        ).bind(fence.character_id.as_bytes().as_slice()).bind(key)
            .bind(revision)
            .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
            .bind(selected)
            .fetch_optional(&mut ***tx).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(ExtraInput {
        item: row
            .try_get::<Vec<u8>, _>("item")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        before: row.try_get("before_item")?,
        parent: row
            .try_get::<Vec<u8>, _>("parent")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        ordinal: row.try_get("ordinal")?,
        count: 1,
        source_kind: row.try_get("source_kind")?,
    }))
}
