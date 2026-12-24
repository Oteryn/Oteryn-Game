//! Durable consumption of one unit of a carried stack (BAGS-USE-1, migration 0083; decision
//! `ITEM-USE-0` §4-§5, DUR-03 item-use amendment). Migration 3770 admits equipped food and potions.
//!
//! [`DurabilityRoot::commit_item_use`] is one item-only one-item transaction under the holder's
//! current item fence (composition rule 2: recovery fence, admission relation locks, the
//! live session, lease and scope, the scope assignment held by the current node incarnation).
//! It never advances the CharacterRevision. One record per CommandRef (game session, command
//! id) is kept forever: an exact replay answers from the record and never burns twice; the same
//! CommandRef with another request, or another TransactionId, conflicts and writes nothing.
//!
//! The caller plans the whole use at PREPARE (decision §4.1): the used stack `S`, its quantity,
//! and for a potion the flask output (a compatible stack `E` and its quantity, or a fresh item
//! `F` with its identity and ordinal, or the missing flask). This writer checks only those same
//! rows and answers [`ItemUseError::StaleState`] when any of them moved; it never searches
//! again. The unit leaves `S` and any flask is returned to the main backpack. The receipt,
//! item and custody changes, and audit event (type 2, `item_use`) commit together.

use super::account_achievement::add_progress;
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, assert_item_only_fence, numeric_u64, uuid_text,
};
use super::db::{begin_type2_transaction, lock_admission_relations};
use super::item_mint::TypedDefinitionRef;
use super::item_mint_audit::{
    self as mint_audit, ITEM_LIFECYCLE_LIVE, OneItemStateV1, SelectedType2Tuple,
    check_technical_text, check_uuid_v7,
};
use super::item_transfer::{BackpackEntry, CurrentCharacterItemFence, definition_message};
use super::item_transfer_audit::{
    GAMEITEM01_STACK_QUANTITY_MAX, ITEM_LIFECYCLE_RETIRED, OneItemCommandRefV1,
    OneItemContainerEntryV1,
};
use super::item_use_audit::{
    ITEM_USE_CAUSE_FOOD, ITEM_USE_CAUSE_POTION, ItemUseEventIdentity, ItemUseShape,
    OneItemUseCauseV1, OneItemUseFlaskV1, OneItemUseV1, encode_item_use_event,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_items::item_transfer::GAMEITEM01_CONTAINER_ENTRIES_MAX;
use oteryn_gameplay_progression::item_use_achievement;
use sha2::{Digest, Sha256};
use sqlx::Row;
use sqlx::postgres::PgConnection;

mod carried_inventory;
pub(in crate::durability) use carried_inventory::reconcile_carried_death_tree;
mod carried_source;
pub mod concoction;
pub mod condition_potions;
pub mod drome_cube;
pub mod fluid;
pub mod gourmet;
pub mod mining;
pub mod mount_taming;
pub mod proficiency_catalyst;
pub mod proficiency_orb;
pub mod promotion_scroll;
pub mod rotten_essence;
pub mod soul_war_source;
pub mod temple_scroll;
mod tibiadrome;

pub use carried_inventory::{CarriedItemText, ItemUseInventory};
mod hireling_lamp;
pub(super) use carried_inventory::{read_carried_inventory, read_use_inventory};
use carried_source::lock_use_path;
use drome_cube::DromeCubeError;

/// The closed `ItemUseCause` kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemUseKind {
    Food,
    Potion,
    MountTaming,
    /// P08: one unit composed with its `catalyst` proficiency receipt.
    ProficiencyCatalyst,
    /// P08: one Lunar Ascension Orb composed with its `ORB_RANK` modification line.
    ProficiencyOrb,
    RottenEssence,
    SoulWarSourceUse {
        wire_binding: [u8; 32],
    },
    Concoction,
    StaminaExtension {
        wire_binding: [u8; 32],
        minutes_before: u16,
    },
    /// W09: the Cube's bounded original USE bytes, retained beside the atomic transform.
    DromeCube {
        wire_binding: [u8; 32],
    },
    /// E12: native lamp burn under a named House fence, composed with placement.
    HirelingLamp {
        origin_channel: [u8; 16],
    },
    HirelingFood {
        origin_channel: [u8; 16],
    },
    PickRefine {
        tool: [u8; 16],
        wire_binding: [u8; 32],
        percentile: u8,
    },
    /// A one-unit burn whose receipt grants permanent Wheel points.
    PromotionScroll,
    /// WU26-06: one Temple Teleport Scroll composed with its `game_temple_scroll_uses` row.
    TempleScroll,
}

impl ItemUseKind {
    const fn code(self) -> u32 {
        match self {
            Self::Food => ITEM_USE_CAUSE_FOOD,
            Self::Potion => ITEM_USE_CAUSE_POTION,
            Self::MountTaming => mount_taming::TAMING_CAUSE,
            Self::ProficiencyCatalyst => proficiency_catalyst::CATALYST_CAUSE,
            Self::ProficiencyOrb => proficiency_orb::ORB_CAUSE,
            Self::RottenEssence => rotten_essence::ESSENCE_CAUSE,
            Self::SoulWarSourceUse { .. } => soul_war_source::SOURCE_USE_CAUSE,
            Self::Concoction | Self::StaminaExtension { .. } => concoction::CONCOCTION_CAUSE,
            Self::DromeCube { .. } => drome_cube::DROME_CUBE_CAUSE,
            Self::HirelingLamp { .. } => super::house_hireling::LAMP_USE_CAUSE,
            Self::HirelingFood { .. } => gourmet::GOURMET_CAUSE,
            Self::PickRefine { .. } => mining::PICK_REFINE_CAUSE,
            Self::PromotionScroll => promotion_scroll::PROMOTION_SCROLL_CAUSE,
            Self::TempleScroll => temple_scroll::TEMPLE_SCROLL_CAUSE,
        }
    }
}

/// The flask output reserved at PREPARE (decision §4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemUseFlaskPlan {
    /// Food, or a potion whose content names no flask.
    None,
    /// A potion whose flask has no room (`PARITY_PENDING` until ITEM-MOVE-2b).
    Missing,
    /// One unit added to a compatible stack `E` of the same backpack.
    Stack {
        item_instance_id: [u8; 16],
        definition: TypedDefinitionRef,
        quantity_before: u32,
    },
    /// A fresh flask item `F` of quantity 1 in a new entry at `placement_ordinal`.
    New {
        item_instance_id: [u8; 16],
        definition: TypedDefinitionRef,
        placement_ordinal: u64,
    },
}

/// One use of one unit of the stack `source_item_instance_id`. The TransactionId, the event id
/// and the occurrence time are fixed by the caller and reused on retry. The session of the
/// CommandRef is the fence's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemUseRequest {
    pub kind: ItemUseKind,
    pub command_id: u64,
    pub content_revision: String,
    pub ruleset_revision: String,
    pub sim_revision: String,
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub occurred_at_unix_ms: i64,
    pub server_build_id: String,
    pub source_item_instance_id: [u8; 16],
    pub source_definition: TypedDefinitionRef,
    pub source_quantity_before: u32,
    pub flask: ItemUseFlaskPlan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemUseOutcome {
    /// Written in the caller's transaction; durable only when it commits.
    Written { shape: ItemUseShape },
    /// The CommandRef already committed with this request: nothing more is written.
    AlreadyCommitted { shape: ItemUseShape },
}

#[derive(Debug)]
pub enum ItemUseError {
    InvalidInput,
    /// The holder's current item fence does not hold; nothing was written.
    AuthorityRejected,
    /// A row of the PREPARE plan moved (`STALE_STATE`); nothing was written.
    StaleState,
    /// The CommandRef or the TransactionId was committed by another request.
    ConflictingCommand,
    /// The concoction's cooldown has not run out; nothing was written.
    Cooldown,
    Unavailable(DurabilityError),
}

impl From<DurabilityError> for ItemUseError {
    fn from(error: DurabilityError) -> Self {
        Self::Unavailable(error)
    }
}

impl From<sqlx::Error> for ItemUseError {
    fn from(error: sqlx::Error) -> Self {
        Self::Unavailable(error.into())
    }
}

impl std::fmt::Display for ItemUseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidInput => formatter.write_str("invalid item use input"),
            Self::AuthorityRejected => formatter.write_str("item use authority rejected"),
            Self::StaleState => formatter.write_str("item use plan is stale"),
            Self::ConflictingCommand => {
                formatter.write_str("item use command was committed by another request")
            }
            Self::Cooldown => formatter.write_str("item use is on cooldown"),
            Self::Unavailable(error) => write!(formatter, "item use storage failed: {error:?}"),
        }
    }
}

impl std::error::Error for ItemUseError {}

type Result<T> = std::result::Result<T, ItemUseError>;

fn valid_definition(definition: &TypedDefinitionRef) -> bool {
    (1..=128).contains(&definition.family.len())
        && (1..=512).contains(&definition.production_key.len())
        && (1..=512).contains(&definition.revision_ref.len())
}

impl ItemUseRequest {
    pub(super) fn validate(&self) -> Result<()> {
        if let ItemUseKind::PickRefine {
            tool, percentile, ..
        } = self.kind
            && (check_uuid_v7(&tool).is_err()
                || tool == self.source_item_instance_id
                || !(1..=100).contains(&percentile))
        {
            return Err(ItemUseError::InvalidInput);
        }
        if let ItemUseKind::SoulWarSourceUse { wire_binding } = self.kind
            && (wire_binding == [0; 32]
                || soul_war_source::source_use(&self.source_definition).is_none())
        {
            return Err(ItemUseError::InvalidInput);
        }
        if self.kind == ItemUseKind::RottenEssence
            && rotten_essence::storage_key(&self.source_definition).is_none()
        {
            return Err(ItemUseError::InvalidInput);
        }
        if let ItemUseKind::StaminaExtension { wire_binding, minutes_before } = self.kind
            && (wire_binding == [0; 32]
                || u32::from(minutes_before) > oteryn_gameplay_characters::stamina::MAX_STAMINA_MINUTES
                || self.source_definition.family != "Item"
                || self.source_definition.production_key != concoction::STAMINA_EXTENSION_KEY)
        {
            return Err(ItemUseError::InvalidInput);
        }
        if self.kind == ItemUseKind::PromotionScroll
            && promotion_scroll::points(
                &self.source_definition.family,
                &self.source_definition.production_key,
            )
            .is_none()
        {
            return Err(ItemUseError::InvalidInput);
        }
        let flask_valid = match (&self.flask, self.kind) {
            (
                ItemUseFlaskPlan::None,
                ItemUseKind::Food
                | ItemUseKind::Potion
                | ItemUseKind::MountTaming
                | ItemUseKind::Concoction
                | ItemUseKind::StaminaExtension { .. }
                | ItemUseKind::ProficiencyCatalyst
                | ItemUseKind::ProficiencyOrb
                | ItemUseKind::RottenEssence
                | ItemUseKind::SoulWarSourceUse { .. }
                | ItemUseKind::HirelingLamp { .. }
                | ItemUseKind::HirelingFood { .. }
                | ItemUseKind::PromotionScroll
                | ItemUseKind::TempleScroll,
            ) => true,
            (
                _,
                ItemUseKind::Food
                | ItemUseKind::MountTaming
                | ItemUseKind::Concoction
                | ItemUseKind::StaminaExtension { .. }
                | ItemUseKind::ProficiencyCatalyst
                | ItemUseKind::ProficiencyOrb
                | ItemUseKind::RottenEssence
                | ItemUseKind::SoulWarSourceUse { .. }
                | ItemUseKind::HirelingLamp { .. }
                | ItemUseKind::HirelingFood { .. }
                | ItemUseKind::PromotionScroll
                | ItemUseKind::TempleScroll,
            ) => false,
            (ItemUseFlaskPlan::Missing, ItemUseKind::Potion) => true,
            (
                ItemUseFlaskPlan::Stack {
                    item_instance_id,
                    definition,
                    quantity_before,
                },
                ItemUseKind::Potion
                | ItemUseKind::PickRefine { .. }
                | ItemUseKind::DromeCube { .. },
            ) => {
                check_uuid_v7(item_instance_id).is_ok()
                    && *item_instance_id != self.source_item_instance_id
                    && valid_definition(definition)
                    && *definition != self.source_definition
                    && (1..GAMEITEM01_STACK_QUANTITY_MAX).contains(quantity_before)
            }
            (
                ItemUseFlaskPlan::New {
                    item_instance_id,
                    definition,
                    placement_ordinal,
                },
                ItemUseKind::Potion
                | ItemUseKind::PickRefine { .. }
                | ItemUseKind::DromeCube { .. },
            ) => {
                check_uuid_v7(item_instance_id).is_ok()
                    && *item_instance_id != self.source_item_instance_id
                    && valid_definition(definition)
                    && *definition != self.source_definition
                    && *placement_ordinal != 0
            }
            (_, ItemUseKind::PickRefine { .. } | ItemUseKind::DromeCube { .. }) => false,
        };
        if !flask_valid
            || self.command_id == 0
            || check_uuid_v7(&self.source_item_instance_id).is_err()
            || check_uuid_v7(&self.transaction_id).is_err()
            || check_uuid_v7(&self.event_id).is_err()
            || self.transaction_id == self.event_id
            || check_technical_text(&self.server_build_id).is_err()
            || self.occurred_at_unix_ms <= 0
            || !valid_definition(&self.source_definition)
            || !(1..=GAMEITEM01_STACK_QUANTITY_MAX).contains(&self.source_quantity_before)
        {
            return Err(ItemUseError::InvalidInput);
        }
        Ok(())
    }

    /// SHA-256 over the semantic request: a changed request for the same CommandRef conflicts.
    pub(super) fn binding(&self) -> [u8; 32] {
        self.binding_for(false)
    }

    fn binding_for(&self, equipped: bool) -> [u8; 32] {
        fn text(hasher: &mut Sha256, value: &str) {
            hasher.update((value.len() as u64).to_be_bytes());
            hasher.update(value.as_bytes());
        }
        fn definition(hasher: &mut Sha256, value: &TypedDefinitionRef) {
            text(hasher, &value.family);
            text(hasher, &value.production_key);
            text(hasher, &value.revision_ref);
        }
        let mut hasher = Sha256::new();
        hasher.update(b"oteryn.item_use.request.v1");
        hasher.update(self.kind.code().to_be_bytes());
        if let ItemUseKind::HirelingLamp { origin_channel }
        | ItemUseKind::HirelingFood { origin_channel } = self.kind
        {
            hasher.update(origin_channel);
        }
        if let ItemUseKind::PickRefine {
            tool,
            wire_binding,
            percentile,
        } = self.kind
        {
            hasher.update(tool);
            hasher.update(wire_binding);
            hasher.update([percentile]);
        }
        if let ItemUseKind::DromeCube { wire_binding }
        | ItemUseKind::SoulWarSourceUse { wire_binding } = self.kind
        {
            hasher.update(wire_binding);
        }
        if let ItemUseKind::StaminaExtension { wire_binding, minutes_before } = self.kind {
            hasher.update(wire_binding);
            hasher.update(minutes_before.to_be_bytes());
        }
        hasher.update(self.command_id.to_be_bytes());
        text(&mut hasher, &self.content_revision);
        text(&mut hasher, &self.ruleset_revision);
        text(&mut hasher, &self.sim_revision);
        // Not `server_build_id`: a replay after an upgrade is the same command. Every stored
        // binding has this value, which all earlier builds sent.
        text(&mut hasher, "oteryn-game-server/0.1.0");
        hasher.update(self.source_item_instance_id);
        definition(&mut hasher, &self.source_definition);
        hasher.update(self.source_quantity_before.to_be_bytes());
        match &self.flask {
            ItemUseFlaskPlan::None => hasher.update([0_u8]),
            ItemUseFlaskPlan::Missing => hasher.update([1_u8]),
            ItemUseFlaskPlan::Stack {
                item_instance_id,
                definition: flask,
                quantity_before,
            } => {
                hasher.update([2_u8]);
                hasher.update(item_instance_id);
                definition(&mut hasher, flask);
                hasher.update(quantity_before.to_be_bytes());
            }
            ItemUseFlaskPlan::New {
                item_instance_id,
                definition: flask,
                placement_ordinal,
            } => {
                hasher.update([3_u8]);
                hasher.update(item_instance_id);
                definition(&mut hasher, flask);
                hasher.update(placement_ordinal.to_be_bytes());
            }
        }
        if equipped {
            hasher.update(b"equipment");
        }
        hasher.finalize().into()
    }

    const fn shape(&self) -> ItemUseShape {
        match self.flask {
            ItemUseFlaskPlan::None => ItemUseShape::Burn,
            ItemUseFlaskPlan::Missing => ItemUseShape::BurnFlaskMissing,
            ItemUseFlaskPlan::Stack { .. } => ItemUseShape::FlaskStack,
            ItemUseFlaskPlan::New { .. } => ItemUseShape::FlaskNew,
        }
    }
}

const fn shape_code(shape: ItemUseShape) -> i16 {
    match shape {
        ItemUseShape::Burn => 1,
        ItemUseShape::BurnFlaskMissing => 2,
        ItemUseShape::FlaskStack => 3,
        ItemUseShape::FlaskNew => 4,
    }
}

fn shape_from_code(code: i16) -> std::result::Result<ItemUseShape, DurabilityError> {
    Ok(match code {
        1 => ItemUseShape::Burn,
        2 => ItemUseShape::BurnFlaskMissing,
        3 => ItemUseShape::FlaskStack,
        4 => ItemUseShape::FlaskNew,
        _ => return Err(DurabilityError::InvalidStoredState),
    })
}

enum ItemUseContext<'a> {
    Plain,
    Equipped,
    Weighted(&'a dyn super::item_loop_move::ItemLoopContent),
    Wire(Vec<u8>),
}

impl DurabilityRoot {
    /// Read the original item-only burn after its writer has finished, without issuing another burn.
    pub async fn read_item_use_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
    ) -> Result<bool> {
        self.read_item_use_receipt_from(authority, fence, request, false)
            .await
    }

    pub async fn read_item_use_receipt_from(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        equipped: bool,
    ) -> Result<bool> {
        request.validate()?;
        read_fenced_use(self, authority, None, fence, move |connection| {
            Box::pin(async move {
                Ok(tibiadrome::replay(connection, &fence, &request, equipped)
                    .await?
                    .is_some()
                    || replay_from(connection, &fence, &request, equipped)
                        .await?
                        .is_some())
            })
        })
        .await
    }

    /// Commit one item use under its holder's current item fence (see the module
    /// documentation). An exact replay of a committed CommandRef returns its result without
    /// reacquiring authority; every refusal writes nothing.
    pub async fn commit_item_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
    ) -> Result<ItemUseOutcome> {
        self.commit_item_use_with_wire(authority, node, fence, request, Vec::new())
            .await
    }

    pub async fn commit_item_use_with_wire(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        wire: Vec<u8>,
    ) -> Result<ItemUseOutcome> {
        self.commit_item_use_from(authority, node, fence, request, wire, false)
            .await
    }

    /// Commit the exact item from its selected carried custody.
    pub async fn commit_item_use_from(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        wire: Vec<u8>,
        equipped: bool,
    ) -> Result<ItemUseOutcome> {
        if matches!(
            request.kind,
            ItemUseKind::PickRefine { .. }
                | ItemUseKind::DromeCube { .. }
                | ItemUseKind::HirelingLamp { .. }
                | ItemUseKind::HirelingFood { .. }
                | ItemUseKind::MountTaming
                | ItemUseKind::ProficiencyCatalyst
                | ItemUseKind::ProficiencyOrb
                | ItemUseKind::PromotionScroll
                | ItemUseKind::TempleScroll
                | ItemUseKind::RottenEssence
                | ItemUseKind::SoulWarSourceUse { .. }
        ) || oteryn_gameplay_progression::condition_potions::ConditionPotion::from_key(
            &request.source_definition.production_key,
        )
        .is_some()
        {
            return Err(ItemUseError::InvalidInput);
        }
        let context = if equipped {
            ItemUseContext::Equipped
        } else if matches!(request.kind, ItemUseKind::Concoction | ItemUseKind::StaminaExtension { .. }) {
            ItemUseContext::Wire(wire)
        } else {
            ItemUseContext::Plain
        };
        self.commit_use(authority, node, fence, request, context)
            .await
    }

    async fn commit_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        context: ItemUseContext<'_>,
    ) -> Result<ItemUseOutcome> {
        // Cube-only refusals must not expand the error contract of unrelated item owners.
        if matches!(request.kind, ItemUseKind::DromeCube { .. }) {
            return Err(ItemUseError::InvalidInput);
        }
        self.commit_use_inner(authority, node, fence, request, context, None)
            .await
            .map_err(|error| match error {
                DromeCubeError::ItemUse(error) => error,
                DromeCubeError::Capacity => ItemUseError::InvalidInput,
            })
    }

    async fn commit_use_inner(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        context: ItemUseContext<'_>,
        source_target: Option<soul_war_source::QualifiedSoulWarUseTarget>,
    ) -> drome_cube::Result<ItemUseOutcome> {
        request.validate()?;
        let equipped = matches!(context, ItemUseContext::Equipped);
        if equipped && !matches!(request.kind, ItemUseKind::Food | ItemUseKind::Potion) {
            return Err(ItemUseError::InvalidInput.into());
        }
        let (mut weights, wire) = match context {
            ItemUseContext::Plain | ItemUseContext::Equipped => (None, Vec::new()),
            ItemUseContext::Weighted(weights) => (Some(weights), Vec::new()),
            ItemUseContext::Wire(wire) => (None, wire),
        };
        // Only Sorrow is Item-only. Maw and Sanity must use the existing fused
        // Quest writer, and a raw cause5 request cannot grant source authority.
        match (&request.kind, source_target.as_ref()) {
            (ItemUseKind::SoulWarSourceUse { .. }, Some(target))
                if target.source_use() == soul_war_source::SourceUse::Sorrow
                    && target.target_accepted()
                    && target.matches_item_request(&fence, &request) => {}
            (ItemUseKind::SoulWarSourceUse { .. }, _) | (_, Some(_)) => {
                return Err(ItemUseError::InvalidInput.into());
            }
            _ => {}
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut weights, move |holder, deadline, weights| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Some(outcome) = tibiadrome::replay(&mut tx, &fence, &request, equipped)
                        .await
                        .map_err(|_| DurabilityError::InvalidStoredState)?
                    {
                        tx.commit(deadline).await?;
                        return Ok(Ok(outcome));
                    }
                    if request.kind == ItemUseKind::Concoction {
                        match concoction::receipt_matches(&mut tx, &fence, &request, &wire).await {
                            Ok(_) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    let stamina_extension = matches!(request.kind, ItemUseKind::StaminaExtension { .. });
                    if !stamina_extension {
                        match replay_from(&mut tx, &fence, &request, equipped).await {
                            Ok(Some(outcome)) => {
                                tx.commit(deadline).await?;
                                return Ok(Ok(outcome));
                            }
                            Ok(None) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    if let Some(content) = *weights {
                        use super::character_equipment::{
                            EquipmentError, assert_current_equipment_in_transaction,
                        };
                        let command = crate::foundation::CommandRef::new(
                            fence.game_session_id,
                            crate::foundation::CommandId::new(request.command_id)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                        );
                        match assert_current_equipment_in_transaction(
                            &mut tx,
                            &recovery,
                            &node,
                            &fence,
                            Some(command),
                            content.loop_content_digest(),
                        )
                        .await
                        {
                            Ok(_) => {}
                            Err(EquipmentError::Durability(error)) => return Err(error),
                            Err(EquipmentError::Database(error)) => return Err(error.into()),
                            Err(EquipmentError::Rejected(_)) => {
                                return Ok(Err(ItemUseError::AuthorityRejected.into()));
                            }
                        }
                    }
                    let root = match assert_item_only_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                        Err(_) => return Ok(Err(ItemUseError::AuthorityRejected.into())),
                    };
                    if root.content_revision != request.content_revision
                        || root.ruleset_revision != request.ruleset_revision
                    {
                        return Ok(Err(ItemUseError::StaleState.into()));
                    }
                    // Recheck under the Character root lock before the cooldown can mask
                    // a concurrent commit of the same retained request.
                    if stamina_extension {
                        match replay_from(&mut tx, &fence, &request, equipped).await {
                            Ok(Some(outcome)) => {
                                tx.commit(deadline).await?;
                                return Ok(Ok(outcome));
                            }
                            Ok(None) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    if let Some(outcome) = tibiadrome::preserve(&mut tx, &fence, &request, equipped)
                        .await
                        .map_err(|_| DurabilityError::InvalidStoredState)?
                    {
                        tx.commit(deadline).await?;
                        return Ok(Ok(outcome));
                    }
                    let tuple = tx.tuple();
                    if let ItemUseKind::PickRefine { .. } = request.kind {
                        match mining::admit(&mut tx, &fence, &request, *weights).await {
                            Ok(()) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    if matches!(request.kind, ItemUseKind::DromeCube { .. }) {
                        match drome_cube::admit(&mut tx, &fence, &request, *weights).await {
                            Ok(()) => {}
                            Err(DromeCubeError::ItemUse(ItemUseError::Unavailable(error))) => {
                                return Err(error);
                            }
                            Err(error) => return Ok(Err(error)),
                        }
                    }
                    if matches!(request.kind, ItemUseKind::Concoction | ItemUseKind::StaminaExtension { .. }) {
                        match concoction::admit(&mut tx, &fence, &request).await {
                            Ok(()) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    if let Some(target) = &source_target {
                        match soul_war_source::record_source_use_proof(
                            &mut tx, &fence, &node, &request, target, None,
                        )
                        .await
                        {
                            Ok(()) => {}
                            Err(ItemUseError::Unavailable(error)) => return Err(error),
                            Err(error) => return Ok(Err(error.into())),
                        }
                    }
                    let written = match write_from(&mut tx, &fence, &request, tuple, equipped).await
                    {
                        Ok(outcome @ ItemUseOutcome::Written { .. })
                            if request.kind == ItemUseKind::Concoction =>
                        {
                            concoction::start(&mut tx, &fence, &request, &wire)
                                .await
                                .map(|()| outcome)
                        }
                        Ok(outcome @ ItemUseOutcome::Written { .. })
                            if stamina_extension =>
                        {
                            concoction::extend_stamina(&mut tx, &node, &fence, &request, root.revision, &wire)
                                .await
                                .map(|()| outcome)
                        }
                        result => result,
                    };
                    match written {
                        Ok(outcome) => {
                            let counted = match request.kind {
                                ItemUseKind::Potion => Some(item_use_achievement::POTION_ADDICT),
                                ItemUseKind::PickRefine { .. } => {
                                    Some(item_use_achievement::PETROLOGIST)
                                }
                                ItemUseKind::Food
                                | ItemUseKind::MountTaming
                                | ItemUseKind::ProficiencyCatalyst
                                | ItemUseKind::ProficiencyOrb
                                | ItemUseKind::RottenEssence
                                | ItemUseKind::SoulWarSourceUse { .. }
                                | ItemUseKind::Concoction
                                | ItemUseKind::StaminaExtension { .. }
                                | ItemUseKind::HirelingLamp { .. }
                                | ItemUseKind::HirelingFood { .. }
                                | ItemUseKind::DromeCube { .. }
                                | ItemUseKind::PromotionScroll
                                | ItemUseKind::TempleScroll => None,
                            };
                            if let Some(counted) = counted {
                                add_progress(
                                    &mut tx,
                                    fence.character_id,
                                    counted.key,
                                    counted.total,
                                    item_use_achievement::SOURCE_KIND,
                                    &request.event_id,
                                )
                                .await?;
                            }
                            tx.commit(deadline).await?;
                            Ok(Ok(outcome))
                        }
                        Err(ItemUseError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error.into())),
                    }
                })
            })
            .await?
    }
}

/// Observe the original transaction after its pass has finished. The same
/// Character lock used by the writer orders the receipt read after a COMMIT in flight.
/// Historical reads bind the original fence in the receipt query itself.
async fn read_fenced_use<T: Send>(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: Option<&NodeIncarnationProof>,
    fence: CurrentCharacterItemFence,
    read: impl for<'a> FnOnce(
        &'a mut PgConnection,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T>> + Send + 'a>>
    + Send + 'static,
) -> Result<T> {
    let recovery = authority
        .record_for(root)
        .map_err(|_| ItemUseError::AuthorityRejected)?;
    let node = node.cloned();
    root.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            if let Some(node) = node {
                lock_admission_relations(&mut tx).await?;
                match assert_item_only_fence(&mut tx, &fence, &node).await? {
                    Ok(_) => {}
                    Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                    Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                }
            } else {
                sqlx::query(
                    "SELECT 1 FROM game_character_roots
                      WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_optional(&mut *tx)
                .await?;
            }
            match read(&mut tx).await {
                Err(ItemUseError::Unavailable(error)) => Err(error),
                result => {
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                }
            }
        })
    }).await?
}

async fn replay(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemUseRequest,
) -> Result<Option<ItemUseOutcome>> {
    replay_from(connection, fence, request, false).await
}

async fn replay_from(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemUseRequest,
    equipped: bool,
) -> Result<Option<ItemUseOutcome>> {
    let rows = sqlx::query(
        "SELECT transaction_id::text AS transaction_id, event_id::text AS event_id, \
                request_binding, shape, occurred_at, \
                (game_session_id = encode($1,'hex')::uuid \
                 AND command_id = $2::text::numeric(20,0)) AS same_command \
           FROM game_item_use_records \
          WHERE (game_session_id = encode($1,'hex')::uuid \
                 AND command_id = $2::text::numeric(20,0)) \
             OR transaction_id = encode($3,'hex')::uuid \
             OR event_id = encode($4,'hex')::uuid",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(request.command_id.to_string())
    .bind(request.transaction_id.as_slice())
    .bind(request.event_id.as_slice())
    .fetch_all(&mut *connection)
    .await?;
    let [row] = rows.as_slice() else {
        return if rows.is_empty() {
            // An identity committed by another one-item operation is a conflict, not a new command.
            let identity_reused: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM game_item_audit_outbox \
                                 WHERE transaction_id = encode($1,'hex')::uuid \
                                    OR event_id = encode($2,'hex')::uuid)",
            )
            .bind(request.transaction_id.as_slice())
            .bind(request.event_id.as_slice())
            .fetch_one(&mut *connection)
            .await?;
            if identity_reused {
                Err(ItemUseError::ConflictingCommand)
            } else {
                Ok(None)
            }
        } else {
            Err(ItemUseError::ConflictingCommand)
        };
    };
    let transaction_id = uuid_text(&row.try_get::<String, _>("transaction_id")?)?;
    let event_id = uuid_text(&row.try_get::<String, _>("event_id")?)?;
    let binding: Vec<u8> = row.try_get("request_binding")?;
    if row.try_get::<bool, _>("same_command")?
        && transaction_id == request.transaction_id
        && event_id == request.event_id
        && row.try_get::<i64, _>("occurred_at")? == request.occurred_at_unix_ms
        && binding.as_slice() == request.binding_for(equipped).as_slice()
    {
        Ok(Some(ItemUseOutcome::AlreadyCommitted {
            shape: shape_from_code(row.try_get("shape")?)?,
        }))
    } else {
        Err(ItemUseError::ConflictingCommand)
    }
}

struct LockedStack {
    quantity: u32,
    parent: [u8; 16],
    ordinal: u64,
}

/// Lock the item and read its entry of the holder's backpack when it is live, in the world, at
/// the planned definition and quantity. Anything else is a stale plan.
async fn lock_stack(
    connection: &mut PgConnection,
    holder: &[u8; 16],
    world_id: &[u8; 16],
    item_instance_id: &[u8; 16],
    definition: &TypedDefinitionRef,
    quantity_before: u32,
) -> Result<LockedStack> {
    let row = sqlx::query(
        "SELECT i.definition_family, i.definition_production_key, i.definition_revision_ref, \
                i.lifecycle, i.quantity, i.world_id::text AS world_id, \
                e.parent_item_instance_id::text AS parent, e.placement_ordinal::text AS ordinal \
           FROM game_item_instances i \
           JOIN (SELECT item_instance_id, parent_item_instance_id, placement_ordinal \
                   FROM game_item_container_entries WHERE character_id = encode($2,'hex')::uuid \
                 UNION ALL \
                 SELECT item_instance_id, parent_item_instance_id, placement_ordinal \
                   FROM game_item_nested_entries) e \
             ON e.item_instance_id = i.item_instance_id \
           CROSS JOIN LATERAL game_item_loop_owner(e.parent_item_instance_id) owner \
          WHERE i.item_instance_id = encode($1,'hex')::uuid \
            AND owner.owner_character = encode($2,'hex')::uuid \
            AND owner.depth BETWEEN 0 AND 7 FOR UPDATE OF i",
    )
    .bind(item_instance_id.as_slice())
    .bind(holder.as_slice())
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Err(ItemUseError::StaleState);
    };
    let quantity = u32::try_from(row.try_get::<i64, _>("quantity")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let parent = uuid_text(&row.try_get::<String, _>("parent")?)?;
    if row.try_get::<i16, _>("lifecycle")? != 1
        || quantity != quantity_before
        || uuid_text(&row.try_get::<String, _>("world_id")?)? != *world_id
        || row.try_get::<String, _>("definition_family")? != definition.family
        || row.try_get::<String, _>("definition_production_key")? != definition.production_key
        || row.try_get::<String, _>("definition_revision_ref")? != definition.revision_ref
    {
        return Err(ItemUseError::StaleState);
    }
    Ok(LockedStack {
        quantity,
        parent,
        ordinal: numeric_u64(&row, "ordinal")?,
    })
}

struct LockedEquipment {
    slot: i16,
    revision: u64,
}

/// The Character root is already fenced and locked. Lock the equipment epoch first
/// and then the source, main backpack and any existing flask in UUID order.
async fn lock_equipped_stack(
    connection: &mut PgConnection,
    holder: &[u8; 16],
    world: &[u8; 16],
    request: &ItemUseRequest,
    backpack: Option<&[u8; 16]>,
) -> Result<LockedEquipment> {
    let state = sqlx::query(
        "SELECT revision::text FROM game_character_equipment_state \
          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(holder.as_slice())
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(ItemUseError::StaleState)?;
    let revision = numeric_u64(&state, "revision")?;
    let flask = match &request.flask {
        ItemUseFlaskPlan::Stack {
            item_instance_id, ..
        } if backpack.is_some() => Some(item_instance_id.as_slice()),
        _ => None,
    };
    sqlx::query(
        "SELECT item_instance_id FROM game_item_instances \
          WHERE item_instance_id IN (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid) \
          ORDER BY item_instance_id FOR UPDATE",
    )
    .bind(request.source_item_instance_id.as_slice())
    .bind(backpack.map(|id| id.as_slice()))
    .bind(flask)
    .fetch_all(&mut *connection)
    .await?;
    let slot: i16 = sqlx::query_scalar(
        "SELECT s.slot FROM game_character_equipment_slots s JOIN game_item_instances i USING (item_instance_id) \
          WHERE s.item_instance_id = encode($1,'hex')::uuid AND s.character_id = encode($2,'hex')::uuid \
            AND s.world_id = encode($3,'hex')::uuid AND i.world_id = s.world_id AND i.lifecycle = 1 \
            AND i.quantity = $4 AND (i.definition_family, i.definition_production_key, i.definition_revision_ref) = ($5,$6,$7)",
    )
    .bind(request.source_item_instance_id.as_slice())
    .bind(holder.as_slice())
    .bind(world.as_slice())
    .bind(i64::from(request.source_quantity_before))
    .bind(&request.source_definition.family)
    .bind(&request.source_definition.production_key)
    .bind(&request.source_definition.revision_ref)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(ItemUseError::StaleState)?;
    Ok(LockedEquipment { slot, revision })
}

/// Write from carried container custody after the fence locked the holder's root.
pub(super) async fn write(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemUseRequest,
    tuple: SelectedType2Tuple,
) -> Result<ItemUseOutcome> {
    write_from(connection, fence, request, tuple, false).await
}

/// The item USE record insert. It binds at most 32 parameters, the WP3 first-slice ceiling
/// (`docs/contracts/resource-limits/entries/0167-DFR-PG-PARAMETER-DESCRIPTION-PARAMETERS.json`):
/// the runtime pool refuses a 33rd before it reaches PostgreSQL.
const ITEM_USE_RECORD_INSERT: &str = "INSERT INTO game_item_use_records (\
       transaction_id, event_id, cause_kind, game_session_id, command_id, content_revision, \
       ruleset_revision, sim_revision, request_binding, character_id, world_id, channel_id, \
       runtime_scope_ownership_generation, expected_session_generation, shape, \
       source_item_instance_id, source_definition_family, source_definition_production_key, \
       source_definition_revision_ref, source_parent_item_instance_id, \
       source_placement_ordinal, source_quantity_before, source_quantity_after, \
       flask_item_instance_id, flask_definition_family, flask_definition_production_key, \
       flask_definition_revision_ref, flask_placement_ordinal, flask_quantity_before, \
       flask_quantity_after, occurred_at, envelope_sha256, source_house_key, activity_instance_id, \
       source_kind, source_equipment_slot, source_equipment_revision) \
     VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, encode($4,'hex')::uuid, \
       $5::text::numeric(20,0), $6, $7, $8, $9, encode($10,'hex')::uuid, \
       encode($11,'hex')::uuid, encode($12,'hex')::uuid, $13::text::numeric(20,0), \
       $14::text::numeric(20,0), $15, encode($16,'hex')::uuid, $17, $18, $19, \
       encode($20,'hex')::uuid, $21::text::numeric(20,0), $22, $23, \
       encode($24,'hex')::uuid, $25, $26, $27, $28::text::numeric(20,0), ($29::bigint[])[1], ($29::bigint[])[2], $30, \
       sha256($31), ($32::text[])[1], ($32::text[])[2]::uuid, \
       ($32::text[])[3]::smallint, ($32::text[])[4]::smallint, ($32::text[])[5]::numeric(20,0))";

// The common shape owns the receipt, physical changes and outbox in one transaction.
#[allow(clippy::too_many_lines)]
async fn write_from(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    request: &ItemUseRequest,
    tuple: SelectedType2Tuple,
    equipped: bool,
) -> Result<ItemUseOutcome> {
    // A named House keeps its explicit origin provenance. Source essence
    // consumption carries an actual Activity Instance, never a Channel alias.
    let (world, mut channel, mut activity_instance) = match (fence.runtime_scope, request.kind) {
        (
            RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            },
            _,
        ) => (*world_id.as_bytes(), Some(*channel_id.as_bytes()), None),
        (
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            },
            ItemUseKind::RottenEssence | ItemUseKind::SoulWarSourceUse { .. },
        ) => (*world_id.as_bytes(), None, Some(instance_id)),
        (
            RuntimeScopeRefV1::Instance { world_id, .. },
            ItemUseKind::HirelingLamp { origin_channel }
            | ItemUseKind::HirelingFood { origin_channel },
        ) => (*world_id.as_bytes(), Some(origin_channel), None),
        _ => return Err(ItemUseError::AuthorityRejected),
    };
    // A real named House uses its legacy origin provenance. The reconnect
    // relation identifies custody; an arbitrary Instance UUID never becomes a House.
    let essence_house = if request.kind == ItemUseKind::RottenEssence
        && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
    {
        let origin: Option<String> = sqlx::query_scalar(
            "SELECT origin_channel_id::text FROM game_durability_reconnect_sessions \
             WHERE game_session_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid \
               AND runtime_scope_house_key IS NOT NULL FOR SHARE",
        )
        .bind(fence.game_session_id.as_bytes().as_slice())
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_optional(&mut *connection)
        .await?;
        if let Some(origin) = origin {
            let house = hireling_lamp::house_scope(connection, fence).await?;
            channel = Some(uuid_text(&origin)?);
            activity_instance = None;
            Some(house)
        } else {
            None
        }
    } else {
        None
    };
    let holder = *fence.character_id.as_bytes();
    if let Some(outcome) = replay_from(connection, fence, request, equipped).await? {
        return Ok(outcome);
    }
    if matches!(request.kind, ItemUseKind::HirelingLamp { .. })
        && let Some(outcome) =
            hireling_lamp::write_if_inbox(connection, fence, request, tuple).await?
    {
        return Ok(outcome);
    }
    let backpack = sqlx::query(
        "SELECT item_instance_id::text AS item_instance_id FROM game_item_container_slots \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(holder.as_slice())
    .fetch_optional(&mut *connection)
    .await?
    .map(|row| uuid_text(&row.try_get::<String, _>("item_instance_id")?))
    .transpose()?;

    // Root fence first, then the exact source and any existing flask.
    let (source_entry, equipment) = if equipped {
        (
            None,
            Some(
                lock_equipped_stack(connection, &holder, &world, request, backpack.as_ref())
                    .await?,
            ),
        )
    } else {
        let backpack = backpack.as_ref().ok_or(ItemUseError::StaleState)?;
        lock_use_path(connection, &holder, backpack, &world, request).await?;
        (
            Some(
                lock_stack(
                    connection,
                    &holder,
                    &world,
                    &request.source_item_instance_id,
                    &request.source_definition,
                    request.source_quantity_before,
                )
                .await?,
            ),
            None,
        )
    };
    let source_quantity = source_entry
        .as_ref()
        .map_or(request.source_quantity_before, |source| source.quantity);
    let source_retires = source_quantity == 1;

    let flask_entry = match &request.flask {
        ItemUseFlaskPlan::Stack {
            item_instance_id,
            definition,
            quantity_before,
        } => {
            let stack = lock_stack(
                connection,
                &holder,
                &world,
                item_instance_id,
                definition,
                *quantity_before,
            )
            .await?;
            if Some(stack.parent) != backpack {
                return Err(ItemUseError::StaleState);
            }
            Some(stack.ordinal)
        }
        ItemUseFlaskPlan::New {
            item_instance_id,
            placement_ordinal,
            ..
        } => {
            // The planned ordinal is above every ordinal of the backpack, the backpack keeps
            // room for the entry (ceiling 20), and the planned item does not exist yet.
            let backpack = backpack.as_ref().ok_or(ItemUseError::StaleState)?;
            let state = sqlx::query(
                "SELECT COALESCE(max(placement_ordinal), 0)::text AS highest, count(*) AS entries, \
                        EXISTS (SELECT 1 FROM game_item_instances \
                                 WHERE item_instance_id = encode($2,'hex')::uuid) AS taken \
                   FROM game_item_container_entries \
                  WHERE parent_item_instance_id = encode($1,'hex')::uuid",
            )
            .bind(backpack.as_slice())
            .bind(item_instance_id.as_slice())
            .fetch_one(&mut *connection)
            .await?;
            let entries: i64 = state.try_get("entries")?;
            if state.try_get::<bool, _>("taken")?
                || *placement_ordinal <= numeric_u64(&state, "highest")?
                || entries + 1
                    - i64::from(
                        source_retires
                            && source_entry
                                .as_ref()
                                .is_some_and(|entry| entry.parent == *backpack),
                    )
                    > 20
            {
                return Err(ItemUseError::StaleState);
            }
            Some(*placement_ordinal)
        }
        ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
    };

    let state =
        |item: &[u8; 16], definition: &TypedDefinitionRef, quantity: u32, lifecycle: u32| {
            OneItemStateV1 {
                item_instance_id: item.to_vec(),
                world_id: world.to_vec(),
                definition: Some(definition_message(definition)),
                quantity,
                lifecycle,
                key_number: 0,
            }
        };
    let entry = |ordinal: u64| {
        backpack.map(|id| OneItemContainerEntryV1 {
            parent_item_instance_id: id.to_vec(),
            placement_ordinal: ordinal,
        })
    };
    let source_after = source_quantity - 1;
    let flask = match &request.flask {
        ItemUseFlaskPlan::Stack {
            item_instance_id,
            definition,
            quantity_before,
        } => Some(OneItemUseFlaskV1 {
            before: Some(state(
                item_instance_id,
                definition,
                *quantity_before,
                ITEM_LIFECYCLE_LIVE,
            )),
            after: Some(state(
                item_instance_id,
                definition,
                quantity_before + 1,
                ITEM_LIFECYCLE_LIVE,
            )),
            entry: flask_entry.and_then(entry),
        }),
        ItemUseFlaskPlan::New {
            item_instance_id,
            definition,
            placement_ordinal,
        } => Some(OneItemUseFlaskV1 {
            before: None,
            after: Some(state(item_instance_id, definition, 1, ITEM_LIFECYCLE_LIVE)),
            entry: entry(*placement_ordinal),
        }),
        ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
    };
    let source_house = if essence_house.is_some() {
        essence_house
    } else if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
        && matches!(
            request.kind,
            ItemUseKind::HirelingLamp { .. } | ItemUseKind::HirelingFood { .. }
        )
    {
        Some(hireling_lamp::house_scope(connection, fence).await?)
    } else {
        None
    };
    let item_use = OneItemUseV1 {
        source_before: Some(state(
            &request.source_item_instance_id,
            &request.source_definition,
            request.source_quantity_before,
            ITEM_LIFECYCLE_LIVE,
        )),
        source_after: Some(state(
            &request.source_item_instance_id,
            &request.source_definition,
            source_after,
            if source_retires {
                ITEM_LIFECYCLE_RETIRED
            } else {
                ITEM_LIFECYCLE_LIVE
            },
        )),
        source_entry: source_entry.as_ref().map(|source| OneItemContainerEntryV1 {
            parent_item_instance_id: source.parent.to_vec(),
            placement_ordinal: source.ordinal,
        }),
        source_equipment_slot: equipment
            .as_ref()
            .map(|source| {
                u32::try_from(source.slot).map_err(|_| DurabilityError::InvalidStoredState)
            })
            .transpose()?,
        cause: Some(OneItemUseCauseV1 {
            kind: request.kind.code(),
            content_revision: request.content_revision.clone(),
            ruleset_revision: request.ruleset_revision.clone(),
            sim_revision: request.sim_revision.clone(),
            command_ref: Some(OneItemCommandRefV1 {
                game_session_id: fence.game_session_id.as_bytes().to_vec(),
                command_id: request.command_id,
            }),
        }),
        character_id: holder.to_vec(),
        world_id: world.to_vec(),
        channel_id: channel.map_or_else(Vec::new, |value| value.to_vec()),
        runtime_scope_ownership_generation: fence.scope_ownership_generation.get(),
        expected_session_generation: fence.connection_generation.get(),
        expected_game_session_id: fence.game_session_id.as_bytes().to_vec(),
        flask,
        flask_missing: request.flask == ItemUseFlaskPlan::Missing,
        source_inbox_ordinal: None,
        house_key: source_house.clone(),
        instance_id: activity_instance.map(|value| value.to_vec()),
    };
    let envelope = encode_item_use_event(
        ItemUseEventIdentity {
            event_id: request.event_id,
            transaction_id: request.transaction_id,
            occurred_at_unix_ms: request.occurred_at_unix_ms,
            server_build_id: &request.server_build_id,
        },
        item_use,
        tuple.tuple(),
    )
    .map_err(|_| ItemUseError::InvalidInput)?;
    let shape = request.shape();

    // The record first: the item guards admit each change only with it. Its flask reference is
    // checked at commit, after the fresh flask item is created.
    sqlx::query(ITEM_USE_RECORD_INSERT)
    .bind(request.transaction_id.as_slice())
    .bind(request.event_id.as_slice())
    .bind(i16::try_from(request.kind.code()).map_err(|_| ItemUseError::InvalidInput)?)
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(request.command_id.to_string())
    .bind(&request.content_revision)
    .bind(&request.ruleset_revision)
    .bind(&request.sim_revision)
    .bind(request.binding_for(equipped).as_slice())
    .bind(holder.as_slice())
    .bind(world.as_slice())
    .bind(channel.as_ref().map(|value| value.as_slice()))
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(fence.connection_generation.get().to_string())
    .bind(shape_code(shape))
    .bind(request.source_item_instance_id.as_slice())
    .bind(&request.source_definition.family)
    .bind(&request.source_definition.production_key)
    .bind(&request.source_definition.revision_ref)
    .bind(source_entry.as_ref().map(|source| source.parent.as_slice()))
    .bind(source_entry.as_ref().map(|source| source.ordinal.to_string()))
    .bind(i64::from(request.source_quantity_before))
    .bind(i64::from(source_after))
    .bind(match &request.flask {
        ItemUseFlaskPlan::Stack {
            item_instance_id, ..
        }
        | ItemUseFlaskPlan::New {
            item_instance_id, ..
        } => Some(item_instance_id.to_vec()),
        _ => None,
    })
    .bind(flask_definition(request).map(|definition| &definition.family))
    .bind(flask_definition(request).map(|definition| &definition.production_key))
    .bind(flask_definition(request).map(|definition| &definition.revision_ref))
    .bind(flask_entry.map(|ordinal| ordinal.to_string()))
    .bind(vec![
        match &request.flask {
            ItemUseFlaskPlan::Stack {
                quantity_before, ..
            } => Some(i64::from(*quantity_before)),
            _ => None,
        },
        match &request.flask {
            ItemUseFlaskPlan::Stack {
                quantity_before, ..
            } => Some(i64::from(*quantity_before) + 1),
            ItemUseFlaskPlan::New { .. } => Some(1_i64),
            _ => None,
        },
    ])
    .bind(request.occurred_at_unix_ms)
    .bind(envelope.as_slice())
    // Keep the source fields in one tuple within the runtime's 32-parameter limit.
    .bind(vec![
        source_house,
        activity_instance.map(|value| sqlx::types::Uuid::from_bytes(value).to_string()),
        Some(if equipped { "3" } else { "1" }.to_owned()),
        equipment.as_ref().map(|source| source.slot.to_string()),
        equipment.as_ref().map(|source| source.revision.to_string()),
    ])
    .execute(&mut *connection)
    .await?;

    // The used stack: one unit leaves, the identity is kept or the stack retires at zero.
    let changed = sqlx::query(
        "UPDATE game_item_instances \
            SET quantity = $2, lifecycle = $3, last_transaction_id = encode($4,'hex')::uuid \
          WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1",
    )
    .bind(request.source_item_instance_id.as_slice())
    .bind(i64::from(source_after))
    .bind(if source_retires { 2_i16 } else { 1_i16 })
    .bind(request.transaction_id.as_slice())
    .execute(&mut *connection)
    .await?
    .rows_affected()
        == 1;
    if !changed {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    if let Some(source) = equipment {
        if source_retires {
            let removed = sqlx::query(
                "DELETE FROM game_character_equipment_slots \
                  WHERE item_instance_id = encode($1,'hex')::uuid \
                    AND character_id = encode($2,'hex')::uuid AND slot = $3",
            )
            .bind(request.source_item_instance_id.as_slice())
            .bind(holder.as_slice())
            .bind(source.slot)
            .execute(&mut *connection)
            .await?;
            if removed.rows_affected() != 1 {
                return Err(DurabilityError::InvalidStoredState.into());
            }
        }
        let advanced = sqlx::query(
            "UPDATE game_character_equipment_state \
                SET revision = revision + 1, last_transaction_id = encode($2,'hex')::uuid \
              WHERE character_id = encode($1,'hex')::uuid AND revision = $3::text::numeric(20,0)",
        )
        .bind(holder.as_slice())
        .bind(request.transaction_id.as_slice())
        .bind(source.revision.to_string())
        .execute(&mut *connection)
        .await?;
        if advanced.rows_affected() != 1 {
            return Err(DurabilityError::InvalidStoredState.into());
        }
    } else if source_retires && let Some(source) = &source_entry {
        let removed = sqlx::query(if Some(source.parent) == backpack {
            "DELETE FROM game_item_container_entries \
                  WHERE item_instance_id = encode($1,'hex')::uuid \
                    AND character_id = encode($2,'hex')::uuid"
        } else {
            "DELETE FROM game_item_nested_entries \
                  WHERE item_instance_id = encode($1,'hex')::uuid \
                    AND parent_item_instance_id = encode($2,'hex')::uuid"
        })
        .bind(request.source_item_instance_id.as_slice())
        .bind(
            if Some(source.parent) == backpack {
                &holder
            } else {
                &source.parent
            }
            .as_slice(),
        )
        .execute(&mut *connection)
        .await?
        .rows_affected()
            == 1;
        if !removed {
            return Err(DurabilityError::InvalidStoredState.into());
        }
    }

    match &request.flask {
        ItemUseFlaskPlan::Stack {
            item_instance_id,
            quantity_before,
            ..
        } => {
            let grown = sqlx::query(
                "UPDATE game_item_instances \
                    SET quantity = $2, last_transaction_id = encode($3,'hex')::uuid \
                  WHERE item_instance_id = encode($1,'hex')::uuid AND lifecycle = 1",
            )
            .bind(item_instance_id.as_slice())
            .bind(i64::from(*quantity_before) + 1)
            .bind(request.transaction_id.as_slice())
            .execute(&mut *connection)
            .await?
            .rows_affected()
                == 1;
            if !grown {
                return Err(DurabilityError::InvalidStoredState.into());
            }
        }
        ItemUseFlaskPlan::New {
            item_instance_id,
            definition,
            placement_ordinal,
        } => {
            sqlx::query(
                "INSERT INTO game_item_instances(item_instance_id, world_id, definition_family, \
                   definition_production_key, definition_revision_ref, quantity, lifecycle, \
                   minted_transaction_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, $4, $5, 1, 1, \
                   encode($6,'hex')::uuid)",
            )
            .bind(item_instance_id.as_slice())
            .bind(world.as_slice())
            .bind(&definition.family)
            .bind(&definition.production_key)
            .bind(&definition.revision_ref)
            .bind(request.transaction_id.as_slice())
            .execute(&mut *connection)
            .await?;
            sqlx::query(
                "INSERT INTO game_item_container_entries(item_instance_id, world_id, \
                   character_id, parent_item_instance_id, placement_ordinal, \
                   placed_transaction_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                   encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5::text::numeric(20,0), \
                   encode($6,'hex')::uuid)",
            )
            .bind(item_instance_id.as_slice())
            .bind(world.as_slice())
            .bind(holder.as_slice())
            .bind(
                backpack
                    .as_ref()
                    .ok_or(ItemUseError::StaleState)?
                    .as_slice(),
            )
            .bind(placement_ordinal.to_string())
            .bind(request.transaction_id.as_slice())
            .execute(&mut *connection)
            .await?;
        }
        ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => {}
    }

    sqlx::query(
        "INSERT INTO game_item_audit_outbox(event_id, transaction_id, transaction_ordinal, \
           transaction_count, event_type_id, schema_revision, retention_profile_id, \
           item_instance_id, occurred_at, expires_at, envelope, envelope_sha256, \
           publication_state) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, 1, $3, $4, $5, \
           encode($6,'hex')::uuid, $7, $7 + $8, $9, sha256($9), 1)",
    )
    .bind(request.event_id.as_slice())
    .bind(request.transaction_id.as_slice())
    .bind(i64::from(mint_audit::EVENT_TYPE_ID))
    .bind(i64::from(tuple.schema_revision()))
    .bind(tuple.retention_profile_id())
    .bind(request.source_item_instance_id.as_slice())
    .bind(request.occurred_at_unix_ms)
    .bind(mint_audit::AUDIT_RETENTION_P90D_MS)
    .bind(envelope.as_slice())
    .execute(&mut *connection)
    .await?;
    Ok(ItemUseOutcome::Written { shape })
}

fn flask_definition(request: &ItemUseRequest) -> Option<&TypedDefinitionRef> {
    match &request.flask {
        ItemUseFlaskPlan::Stack { definition, .. } | ItemUseFlaskPlan::New { definition, .. } => {
            Some(definition)
        }
        _ => None,
    }
}

#[cfg(test)]
mod parameter_limit_tests;
