//! ITEM-LOOP-1 (CP D1438): the live item loop writer. One fenced receipt per CommandRef moves,
//! merges, splits, drops or picks up one item of the Character's carried tree:
//! - ITEM-MOVE-2a: a main-backpack entry or a nested entry to the main backpack or to any
//!   container of the carried tree (BAGS-1: nesting depth <= 8, at most min(capacity, 20)
//!   entries per container, at most 500 items below the main backpack).
//! - STACK-1: a whole move tops up the newest compatible stack with room (a full merge retires
//!   the source); a partial move (`count` below the stack) splits a fresh stack off the source.
//! - ITEM-MOVE-2b: a drop puts the item (or a split part) on a Ground cell of the Channel with a
//!   loop drop reference; a pickup takes a whole loop drop or unchanged, receipt-proven
//!   map-MINT Ground item into the carried tree (MAP-PICKUP-1, migration 0130).
//! - B3-3 weight: a pickup weighs the whole carried graph and the incoming stack in centi-oz
//!   against the capacity derived from the vocation and level progression; an unknown weight
//!   fails closed ([`LoopMoveRefusal::WeightUnknown`]).
//!
//! The writer holds the complete current Character item fence of the CommandRef (the equipment
//! owner's authority, including the active Content digest), reads every touched item under its
//! row lock and writes the receipt and its lines before any custody write, so the 0128 proofs
//! (immediate line admission, deferred line and receipt proofs) decide the same facts again.
//! A refusal writes nothing; an unknown outcome is answered by [`DurabilityRoot::read_item_loop_move_receipt`].

mod deployment;
mod dreamer_ring;
pub use dreamer_ring::DreamerRingTarget;
mod altar_arrival;
pub use altar_arrival::{
    AltarArrivalReceipt, AltarArrivalTarget, AltarFieldRead, PendingAltarBoss,
    PendingAltarRealization,
};

mod elemental_arrival;
pub use elemental_arrival::{ElementalArrivalProbe, ElementalArrivalTarget};
mod elemental_recovery;
pub use elemental_recovery::ElementalSummonProjection;
mod elemental_summons;
pub use elemental_summons::{
    ElementalSummonClaim, ElementalSummonClock, ElementalSummonIntent, ElementalSummonScope,
};

pub(super) mod first_move_decay;
mod floor_assembly;
mod ground_add;
mod ground_container;
pub use ground_add::{GroundAddDelivery, GroundAddReceipt, GroundAddRecipient, GroundAddTarget};
pub(in crate::durability) mod floor_transform;
pub use floor_assembly::FloorAssemblyTarget;

mod house;
pub use house::{HouseFloorMove, HouseFloorOutcome, HouseFloorTarget, HouseMoveBinding};
mod mail_inbox;
pub use mail_inbox::{MailInboxRead, MailInboxView};
mod monster_item_push;
pub use monster_item_push::{
    MonsterGroundPush, MonsterGroundStack, MonsterGroundStep, monster_ground_item_movable,
    monster_ground_matching_stack, monster_ground_step_committed,
    push_monster_ground_items_in_transaction,
};
pub mod queued;
mod seed_drop;
mod source_scene;
mod subtree;
pub use seed_drop::{SeedDropProbe, SeedDropTarget};
#[cfg(feature = "test-support")]
pub use source_scene::with_lost_source_scene_commit_ack;
pub use source_scene::{SourceSceneItemMove, SourceSceneReceipt};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static LOSE_MAP_ITEM_LOOP_DROP_COMMIT:
        std::sync::Arc<std::sync::atomic::AtomicBool>;
}

/// Inject a transport failure at the custody transaction's COMMIT, after its
/// independent work-unit charge has committed.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_map_item_loop_drop_commit_transport_loss<F: std::future::Future>(
    operation: F,
) -> F::Output {
    let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    LOSE_MAP_ITEM_LOOP_DROP_COMMIT
        .scope(
            std::sync::Arc::clone(&armed),
            super::db::with_commit_transport_loss(armed, operation),
        )
        .await
}

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_equipment::{EquipmentError, assert_current_equipment_in_transaction};
use super::ground_cell_limit::{
    GroundCellAdmissionError, GroundCellLimitError, check_ground_cell_root_insert_or_keep,
};
use super::item_mint::{
    GroundItemInstance, GroundPlacement, TypedDefinitionRef, decode_ground_scope,
    ground_scope_columns, uuid_text,
};
use super::item_transfer::{
    BackpackEntry, CurrentCharacterItemFence, GAMEITEM01_CONTAINER_ENTRIES_MAX, InventoryItem,
    ItemDefinitionFacts, ItemWeightLookup, ItemWeightRefused, load_entries, load_slot,
    read_derived_transfer_capacity_centi_oz, scope_of, stack_maximum,
};
use super::map_item_mint::{MapItemMintCandidate, MapItemMintError, commit_reserved_map_item_mint};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_item_transaction::SpellItemError;
use super::spell_owner_commit::SpellLanePermit;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::CharacterId;
use crate::foundation::{ChannelId, CommandRef, RuntimeScopeRefV1, WorldId};
use oteryn_gameplay_items::item_capacity::{
    CapacityMove, CapacityRefusal, IncomingWeight, plan_capacity,
};
use serde::Serialize;
use serde_json::json;
use sha2::Digest;
use sqlx::{Postgres, Row, Transaction};

/// BAGS-1: the deepest admitted placement (the main backpack's direct entries are depth 1).
pub const ITEM_LOOP_DEPTH_MAX: i32 = 8;
/// BAGS-1: the most items below one Character's main backpack.
pub const ITEM_LOOP_TREE_ITEMS_MAX: i64 = 500;
/// ITEMMOVE1-RL-02: the most loop-dropped Ground items of one channel.
pub const ITEM_LOOP_CHANNEL_DROPS_MAX: i64 = 20_000;
/// The prefix of every loop drop's Ground `corpse_ref` (0128 `game_item_loop_drop_ref`).
pub const ITEM_LOOP_DROP_REF_PREFIX: &[u8] = b"OTERYN_ITEM_LOOP_DROP/v1:";

#[path = "container_sort.rs"]
pub mod container_sort;
pub mod managed_container_move;

const KIND_NONE: i16 = 0;
const KIND_MAIN: i16 = 1;
const KIND_NESTED: i16 = 2;
const KIND_GROUND: i16 = 3;
const KIND_DEPOT: i16 = 4;
const KIND_CORPSE: i16 = 5;
/// A depot-search retrieval from the Character's Inbox root.
const KIND_INBOX: i16 = 6;
/// A depot-search retrieval of an entry nested under a depot or Inbox root.
const KIND_CUSTODY_NESTED: i16 = 7;
const KIND_EQUIPMENT: i16 = 8;
#[path = "item_quick_loot.rs"]
mod quick_loot;
pub(super) use quick_loot::read_quick_loot_receipt;
pub use quick_loot::{QuickLootCommand, QuickLootInput, is_loot_coin};
pub(super) use quick_loot::{pouch_weight, preferred_category};
#[path = "depot_move.rs"]
mod depot_move;
pub use depot_move::DepotMove;
#[path = "depot_search_retrieve.rs"]
pub(super) mod depot_search_retrieve;
pub use depot_search_retrieve::{DepotSearchReceipt, DepotSearchRetrieval};
const KIND_UNCHANGED: i16 = 9;

const OPERATION_MOVE: i16 = 1;
const OPERATION_MERGE: i16 = 2;
const OPERATION_SPLIT: i16 = 3;
#[cfg(test)]
tokio::task_local! {
    pub(crate) static BEFORE_SCULPTURE_LOCK: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(super) const OPERATION_DROP: i16 = 4;
const OPERATION_PICKUP: i16 = 5;

/// A Ground cell of the fenced Channel, bound to the live map and Content pins of the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoopGround {
    /// The 10-byte cell (x i32 BE, y i32 BE, floor i16 BE).
    pub spatial_position: Vec<u8>,
    pub map_revision: String,
    pub content_revision: String,
    pub placement_context: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LoopDestination {
    /// A direct entry of the Character's main backpack.
    MainBackpack,
    /// A direct entry of this container of the carried tree (the main backpack included).
    Container([u8; 16]),
    Ground(LoopGround),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoopMoveRequest {
    pub item: [u8; 16],
    /// `None` moves the whole stack; a smaller count splits it.
    pub count: Option<u32>,
    /// A pickup names the Ground cell the caller found the item on (and checked reach to); a
    /// carried source names none. A source elsewhere is `Stale`.
    pub pickup_cell: Option<Vec<u8>>,
    pub destination: LoopDestination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMoveRefusal {
    /// The item, its location or the destination container is not the current one.
    Stale,
    NoBackpack,
    /// The destination container, the carried tree or the Ground cell is full.
    NoRoom,
    /// The Ground cell does not admit the item (incompatible map, Content or context pins).
    Blocked,
    /// A shape the loop does not host (a non-container destination, a cycle, a deeper tree, a
    /// unproven Ground item or a partial pickup).
    NotSupported,
    Overweight,
    WeightUnknown,
    NotPickupable,
    /// The current House ACL denies the actor access to move items.
    HouseAccess,
    Rejected,
}

/// The movable Ground stages of the Rat materialization chain.
pub fn rat_drag_stage(key: &str) -> bool {
    CUSTODY_ITEMS.rat_stages.contains(&key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMoveReplay {
    Absent,
    Moved,
    Conflicting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopMoveReceipt {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    /// 1 move, 2 merge, 3 split, 4 drop, 5 pickup.
    pub operation: i16,
    pub replayed: bool,
    /// Fresh committed floor consequence only; historical replay has no presentation.
    pub floor_effect: Option<u16>,
    /// Fresh route placement in map coordinates, including the fallback tile.
    pub teleport_landing: Option<(i32, i32, i16)>,
    /// Definition and fluid subtype of a fresh fluid item arriving on ground.
    pub ground_fluid: Option<(String, u8)>,
}

/// Re-prove the runtime half of a Ground move after staging its SQL writes.
pub type GroundMoveCommitCheck<'a> = dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>>
    + Send
    + Sync
    + 'a;

/// Whether an unavailable map drop needs fenced MINT reconciliation.
#[derive(Debug)]
pub enum MapItemLoopDropError {
    NotCommitted(MapItemMintError),
    CommitUncertain(DurabilityError),
}

/// An observed container: its item, parent (`None` for the main backpack or a Ground root)
/// and direct entries, newest first. This is historical view data, never custody authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopContainer {
    pub container: InventoryItem,
    pub parent: Option<[u8; 16]>,
    pub entries: Vec<BackpackEntry>,
    /// Capacity retained by a House drawer after its in-place native rotation.
    pub capacity_override: Option<u16>,
    /// I10a: the fluid sub-type of each filled fluid container among the entries (0560).
    pub fluids: std::collections::BTreeMap<[u8; 16], u8>,
}

pub(super) async fn rotated_drawer_capacity(
    connection: &mut sqlx::PgConnection,
    item: [u8; 16],
    definition: &TypedDefinitionRef,
) -> Result<Option<u16>, DurabilityError> {
    if !CUSTODY_ITEMS
        .drawers
        .contains(&definition.production_key.as_str())
    {
        return Ok(None);
    }
    let capacity: Option<i16> =
        sqlx::query_scalar("SELECT game_house_drawer_capacity(encode($1,'hex')::uuid)")
            .bind(item.as_slice())
            .fetch_one(connection)
            .await?;
    capacity
        .map(u16::try_from)
        .transpose()
        .map_err(|_| DurabilityError::InvalidStoredState)
}

/// Which connection reads the Ground rows of a scope, and whether it waits for a writer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GroundRows {
    /// On the write holder.
    Settled,
    /// On the write holder, after a sculpture transaction has ended.
    AfterSculpture,
    /// On a read connection.
    Observed,
}

/// One live loop drop or map-MINT Ground item with its persisted append ordinal, for the overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopGroundItem {
    /// A committed creature-death corpse uses native cell and content-pin axes.
    pub native_corpse: bool,
    /// Receipt-proven player corpse with the death cell's map binding.
    pub player_corpse: bool,
    /// Authenticated costless native callback MINT, including explicit Lua timers.
    /// This is representation DATA; no custody or pickup authority is granted.
    pub source_native_ground: bool,
    /// Original source corpses use runtime coordinates independently of spell fields.
    pub source_plain_corpse: bool,
    /// Spell fields use the runtime floor axis; the map projection converts it once.
    pub field_collision: Option<(bool, bool)>,
    pub stack_ordinal: u64,
    pub item: GroundItemInstance,
}

/// The admitted Content generation the move is decided against: the facts of every touched
/// definition and their unit weights, bound to the active Content digest.
pub trait ItemLoopContent: ItemWeightLookup {
    /// The same admitted generation used for source outfit grants; absent is fail-closed.
    fn npc_outfit_content(&self) -> Option<&crate::content::native_gameplay::NativeGameplayState> {
        None
    }
    /// Surveyable subareas from the same admitted World used by movement.
    fn npc_cyclopedia_membership(&self) -> Option<&[(u32, u32)]> {
        None
    }
    fn loop_content_digest(&self) -> [u8; 32];
    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts>;
    /// Only Ground-to-Ground relocation may admit a movable, non-portable profile.
    fn loop_ground_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.loop_facts(definition)
    }
    /// Whether the item on a tile keeps a creature from stepping there. Unknown counts as yes.
    /// A wrapper has to forward this, or every drop goes to the store.
    fn blocks_step(&self, _definition: &TypedDefinitionRef) -> bool {
        true
    }
    /// Called only after the durable native corpse source proof and Ground-only
    /// destination gate. It grants no inventory or trade admission.
    fn loop_native_corpse_facts(
        &self,
        definition: &TypedDefinitionRef,
    ) -> Option<ItemDefinitionFacts> {
        self.loop_facts(definition)
    }
    fn loop_definition(&self, _reference: u32) -> Option<TypedDefinitionRef> {
        None
    }
    fn is_quiver(&self, _definition: &TypedDefinitionRef) -> bool {
        false
    }
    fn is_ammunition(&self, _definition: &TypedDefinitionRef) -> bool {
        false
    }
    fn managed_item_category(
        &self,
        _definition: &TypedDefinitionRef,
    ) -> Option<oteryn_gameplay_items::quick_loot::LootCategory> {
        None
    }

    fn loot_category(
        &self,
        _definition: &TypedDefinitionRef,
    ) -> oteryn_gameplay_items::quick_loot::LootCategory {
        oteryn_gameplay_items::quick_loot::LootCategory::Other
    }
}

#[derive(Debug)]
pub(super) enum LoopError {
    Refused(LoopMoveRefusal),
    Durability(DurabilityError),
    Database(sqlx::Error),
}

impl From<DurabilityError> for LoopError {
    fn from(error: DurabilityError) -> Self {
        Self::Durability(error)
    }
}

impl From<sqlx::Error> for LoopError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<EquipmentError> for LoopError {
    fn from(error: EquipmentError) -> Self {
        match error {
            EquipmentError::Rejected(_) => Self::Refused(LoopMoveRefusal::Rejected),
            EquipmentError::Database(error) => Self::Database(error),
            EquipmentError::Durability(error) => Self::Durability(error),
        }
    }
}

type LoopResult<T> = std::result::Result<T, LoopError>;

thread_local! {
    /// Where the last refusal of this thread was given, for [`refused_at`].
    static REFUSED_AT: std::cell::Cell<Option<(LoopMoveRefusal, u32)>> =
        const { std::cell::Cell::new(None) };
}

#[track_caller]
fn refuse<T>(refusal: LoopMoveRefusal) -> LoopResult<T> {
    REFUSED_AT.set(Some((refusal, std::panic::Location::caller().line())));
    Err(LoopError::Refused(refusal))
}

/// The refusal that a queued move just answered with, and its line when it is known.
fn refused_at(refusal: LoopMoveRefusal) -> String {
    match REFUSED_AT.take() {
        Some((last, line)) if last == refusal => format!("{refusal:?}:{line}"),
        _ => format!("{refusal:?}"),
    }
}

/// A refusal or an integrity violation wrote nothing; any other database error leaves the
/// outcome to the replay.
fn loop_error(error: LoopError) -> std::result::Result<LoopMoveRefusal, DurabilityError> {
    match error {
        LoopError::Refused(refusal) => Ok(refusal),
        LoopError::Database(sqlx::Error::Database(database))
            if matches!(
                database.constraint(),
                Some("game_corpse_ground_cap" | "game_corpse_ground_retirement_reserved")
            ) =>
        {
            Ok(LoopMoveRefusal::Blocked)
        }
        LoopError::Database(sqlx::Error::Database(database))
            if database.code().is_some_and(|code| code.starts_with("23")) =>
        {
            Ok(LoopMoveRefusal::Rejected)
        }
        LoopError::Database(error) => match DurabilityError::from(error) {
            retry @ DurabilityError::Database(super::SqlxFailureClass::RetryableStatement) => {
                Err(retry)
            }
            _ => Err(DurabilityError::Unavailable),
        },
        LoopError::Durability(error) => Err(error),
    }
}

fn ground_error(error: GroundCellAdmissionError) -> LoopError {
    match error {
        GroundCellAdmissionError::Limit(GroundCellLimitError::NotEnoughRoom) => {
            LoopError::Refused(LoopMoveRefusal::NoRoom)
        }
        GroundCellAdmissionError::Limit(GroundCellLimitError::IncompatibleInput)
        | GroundCellAdmissionError::Source(
            SpellItemError::FieldCapabilityRefused | SpellItemError::Rejected(_),
        ) => LoopError::Refused(LoopMoveRefusal::Blocked),
        GroundCellAdmissionError::Source(SpellItemError::Durability(error)) => {
            LoopError::Durability(error)
        }
        GroundCellAdmissionError::Source(SpellItemError::Database(error)) => {
            LoopError::Database(error)
        }
        GroundCellAdmissionError::Source(SpellItemError::Training(_)) => {
            LoopError::Durability(DurabilityError::Unavailable)
        }
    }
}

fn optional_uuid(value: Option<String>) -> LoopResult<Option<[u8; 16]>> {
    Ok(value.as_deref().map(uuid_text).transpose()?)
}

fn stored_u32(value: i64) -> LoopResult<u32> {
    u32::try_from(value).map_err(|_| LoopError::Durability(DurabilityError::InvalidStoredState))
}

fn stored_u64(value: String) -> LoopResult<u64> {
    value
        .parse()
        .map_err(|_| LoopError::Durability(DurabilityError::InvalidStoredState))
}

fn definition_of(row: &sqlx::postgres::PgRow) -> LoopResult<TypedDefinitionRef> {
    Ok(TypedDefinitionRef {
        family: row.try_get("definition_family")?,
        production_key: row.try_get("definition_production_key")?,
        revision_ref: row.try_get("definition_revision_ref")?,
    })
}

/// The per-CommandRef serialization point of the loop writer and its replay read.
pub(super) async fn lock_loop_command(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
) -> std::result::Result<(), sqlx::Error> {
    let mut key = Vec::with_capacity(24);
    key.extend_from_slice(command.game_session_id().as_bytes());
    key.extend_from_slice(&command.command_id().get().to_be_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:item-loop-move:' || encode($1, 'hex'), 0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn intent_bytes(character: CharacterId, request: &LoopMoveRequest) -> LoopResult<Vec<u8>> {
    serde_json::to_vec(&json!({"character": character.as_bytes(), "request": request}))
        .map_err(|_| LoopError::Durability(DurabilityError::InvalidStoredState))
}

fn teleport_route_digest(hops: &[Vec<u8>]) -> [u8; 32] {
    let mut hash = sha2::Sha256::new();
    for hop in hops {
        // Frame each hop so different sequences cannot share the same byte stream.
        hash.update((hop.len() as u64).to_be_bytes());
        hash.update(hop);
    }
    hash.finalize().into()
}

fn move_intent(
    character: CharacterId,
    request: &LoopMoveRequest,
    slot: Option<u32>,
    hops: &[Vec<u8>],
    equipped_slot: Option<u8>,
) -> LoopResult<Vec<u8>> {
    if hops.is_empty() && slot.is_none() && equipped_slot.is_none() {
        return intent_bytes(character, request);
    }
    let mut intent = json!({"character": character.as_bytes(), "request": request});
    if slot.is_some() || !hops.is_empty() {
        intent["slot"] = json!(slot);
    }
    if !hops.is_empty() {
        intent["teleport_route_sha256"] = json!(teleport_route_digest(hops));
    }
    if let Some(from) = equipped_slot {
        intent["equipped_slot"] = json!(from);
    }
    serde_json::to_vec(&intent).map_err(|_| DurabilityError::InvalidStoredState.into())
}

// Normalize the legacy receipt's hop list to the current digest in memory.
fn legacy_teleport_intent(stored: &[u8]) -> Option<Vec<u8>> {
    let mut intent: serde_json::Value = serde_json::from_slice(stored).ok()?;
    let fields = intent.as_object_mut()?;
    let hops: Vec<Vec<u8>> = serde_json::from_value(fields.remove("teleport_hops")?).ok()?;
    if hops.is_empty() || fields.contains_key("teleport_route_sha256") {
        return None;
    }
    fields.insert(
        "teleport_route_sha256".into(),
        json!(teleport_route_digest(&hops)),
    );
    serde_json::to_vec(&intent).ok()
}

#[cfg(test)]
#[test]
fn teleport_move_intent_fits_the_receipt_limit() -> std::result::Result<(), String> {
    let item = [1; 16];
    let mut character_bytes = item;
    character_bytes[6] = 0x70;
    character_bytes[8] = 0x80;
    let character =
        CharacterId::from_bytes(character_bytes).map_err(|error| format!("{error:?}"))?;
    let cell = |x: i32| [x.to_be_bytes().as_slice(), &[0; 4], &(-7_i16).to_be_bytes()].concat();
    let request = LoopMoveRequest {
        item,
        count: None,
        pickup_cell: None,
        destination: LoopDestination::Ground(LoopGround {
            spatial_position: cell(8),
            map_revision: "fixture-map".into(),
            content_revision: "fixture-content".into(),
            placement_context: vec![1; 32],
        }),
    };
    let hops: Vec<_> = (9..=208).map(cell).collect();
    let intent = move_intent(character, &request, None, &hops, None)
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        intent.len() <= 4096,
        "0128 receipt intent is {} bytes",
        intent.len()
    );

    let short_route = &hops[..2];
    let legacy = serde_json::to_vec(&json!({
        "character": character.as_bytes(),
        "request": request,
        "slot": null,
        "teleport_hops": short_route,
    }))
    .map_err(|error| error.to_string())?;
    let current = move_intent(character, &request, None, short_route, None)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        legacy_teleport_intent(&legacy).as_deref(),
        Some(current.as_slice())
    );
    let reverse = [short_route[1].clone(), short_route[0].clone()];
    let reordered = move_intent(character, &request, None, &reverse, None)
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(current, reordered);
    let different_slot = move_intent(character, &request, Some(1), short_route, None)
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(current, different_slot);
    Ok(())
}

async fn loop_receipt_row(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
) -> LoopResult<Option<sqlx::postgres::PgRow>> {
    Ok(sqlx::query(
        "SELECT transaction_id::text, event_id::text, character_id::text, operation, intent, \
                connection_generation::text, lease_generation::text, scope_generation::text, \
                world_id::text, instance_id::text, scope_kind \
           FROM game_item_loop_move_receipts \
          WHERE quick_loot_ordinal = 0 AND game_session_id = encode($1,'hex')::uuid AND command_id = $2::text::numeric(20,0)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_optional(&mut **tx)
    .await?)
}

/// The loop receipt of `command` under its lock: `None` when absent, the replayed receipt when
/// it is this Character's same request, a refusal for anything else (an equipment move of the
/// same CommandRef included).
async fn committed_loop_move(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    character: CharacterId,
    intent: &[u8],
) -> LoopResult<Option<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>>> {
    committed_loop_move_in_scope(tx, command, character, intent, None).await
}

async fn committed_loop_move_in_scope(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    character: CharacterId,
    intent: &[u8],
    house: Option<&house::HouseLoopContext>,
) -> LoopResult<Option<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>>> {
    let row = loop_receipt_row(tx, command).await?;
    if let Some(row) = row {
        let owner = uuid_text(row.try_get("character_id")?)?;
        let stored: Vec<u8> = row.try_get("intent")?;
        let house_conflicts = if let Some(house) = house {
            !house::receipt_matches(&row, house, house.wire.as_deref())?
        } else {
            false
        };
        if owner != *character.as_bytes()
            || house_conflicts
            || (stored != intent && legacy_teleport_intent(&stored).as_deref() != Some(intent))
        {
            return Ok(Some(Err(LoopMoveRefusal::Rejected)));
        }
        return Ok(Some(Ok(LoopMoveReceipt {
            transaction_id: uuid_text(row.try_get("transaction_id")?)?,
            event_id: uuid_text(row.try_get("event_id")?)?,
            operation: row.try_get("operation")?,
            replayed: true,
            floor_effect: None,
            teleport_landing: None,
            ground_fluid: None,
        })));
    }
    let equipment: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_equipment_receipts \
          WHERE game_session_id = encode($1,'hex')::uuid AND command_id = $2::text::numeric(20,0) \
          UNION ALL SELECT 1 FROM game_item_container_sort_receipts \
          WHERE game_session_id = encode($1,'hex')::uuid AND command_id = $2::text::numeric(20,0))",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_one(&mut **tx)
    .await?;
    Ok(equipment.then_some(Err(LoopMoveRefusal::Rejected)))
}

/// The owner and depth of `item` in a carried tree (`None` when it is in none).
async fn loop_owner(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
) -> LoopResult<Option<([u8; 16], i32)>> {
    let row = sqlx::query(
        "SELECT owner_character::text AS owner_character, depth \
           FROM game_item_loop_owner(encode($1,'hex')::uuid)",
    )
    .bind(item.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let owner = optional_uuid(row.try_get("owner_character")?)?;
    let depth: Option<i32> = row.try_get("depth")?;
    Ok(owner.zip(depth))
}

async fn loop_subtree(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
) -> LoopResult<(i32, i64)> {
    let row =
        sqlx::query("SELECT height, size FROM game_item_loop_subtree(encode($1,'hex')::uuid)")
            .bind(item.as_slice())
            .fetch_one(&mut **tx)
            .await?;
    Ok((
        row.try_get::<Option<i32>, _>("height")?.unwrap_or(0),
        row.try_get::<Option<i64>, _>("size")?.unwrap_or(1),
    ))
}

/// A historical nested-container ancestry hint, target first. The extra row
/// detects overdeep paths; repeated identities detect cycles. Never authorize a
/// view from this hint without locking and rereading the same path.
async fn ground_container_path(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    container: [u8; 16],
) -> std::result::Result<Option<Vec<[u8; 16]>>, DurabilityError> {
    let rows = sqlx::query(
        "WITH RECURSIVE path(item, depth) AS ( \
           SELECT encode($1,'hex')::uuid, 0 \
           UNION ALL \
           SELECT n.parent_item_instance_id, p.depth+1 FROM path p \
             JOIN game_item_nested_entries n ON n.item_instance_id=p.item \
            WHERE p.depth <= $2 \
         ) SELECT p.item::text, COALESCE(i.world_id=encode($3,'hex')::uuid \
                    AND i.lifecycle=1 AND i.quantity=1, false) AS live \
             FROM path p LEFT JOIN game_item_instances i ON i.item_instance_id=p.item \
            ORDER BY p.depth LIMIT $4",
    )
    .bind(container.as_slice())
    .bind(ITEM_LOOP_DEPTH_MAX)
    .bind(world.as_bytes().as_slice())
    .bind(i64::from(ITEM_LOOP_DEPTH_MAX) + 2)
    .fetch_all(&mut **tx)
    .await?;
    if rows.is_empty() || rows.len() > ITEM_LOOP_DEPTH_MAX as usize + 1 {
        return Ok(None);
    }
    let mut path = Vec::with_capacity(rows.len());
    for row in rows {
        let item = uuid_text(row.try_get("item")?)?;
        if !row.try_get::<bool, _>("live")? || path.contains(&item) {
            return Ok(None);
        }
        path.push(item);
    }
    Ok(Some(path))
}

/// Direct nested entries of `parent`, newest first, bounded by the container ceiling.
async fn load_nested_entries(
    tx: &mut Transaction<'_, Postgres>,
    parent: [u8; 16],
) -> LoopResult<Vec<BackpackEntry>> {
    load_nested_entries_with_limit(tx, parent, GAMEITEM01_CONTAINER_ENTRIES_MAX).await
}
async fn load_nested_entries_with_limit(
    tx: &mut Transaction<'_, Postgres>,
    parent: [u8; 16],
    limit: u32,
) -> LoopResult<Vec<BackpackEntry>> {
    let rows = sqlx::query(
        "SELECT n.item_instance_id::text, n.placement_ordinal::text, i.definition_family, \
                i.definition_production_key, i.definition_revision_ref, i.quantity \
           FROM game_item_nested_entries n \
           JOIN game_item_instances i USING (item_instance_id, world_id) \
          WHERE n.parent_item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1 \
          ORDER BY n.placement_ordinal DESC LIMIT $2",
    )
    .bind(parent.as_slice())
    .bind(i64::from(limit) + 1)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > limit as usize {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    rows.iter()
        .map(|row| {
            Ok(BackpackEntry {
                item: InventoryItem {
                    item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
                    definition: definition_of(row)?,
                    quantity: stored_u32(row.try_get("quantity")?)?,
                },
                placement_ordinal: stored_u64(row.try_get("placement_ordinal")?)?,
            })
        })
        .collect()
}

/// The live item under its row lock, with its state revision.
async fn lock_live_item(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
    world: [u8; 16],
) -> LoopResult<Option<(TypedDefinitionRef, u32, u64)>> {
    live_item(tx, item, world, true).await
}

/// The live item with its state revision, under its row lock when `lock` is set.
async fn live_item(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
    world: [u8; 16],
    lock: bool,
) -> LoopResult<Option<(TypedDefinitionRef, u32, u64)>> {
    let sql = "SELECT definition_family, definition_production_key, definition_revision_ref, quantity, \
                state_revision::text AS state_revision \
           FROM game_item_instances \
          WHERE item_instance_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid \
            AND lifecycle = 1 FOR UPDATE";
    let sql = if lock {
        sql
    } else {
        sql.trim_end_matches(" FOR UPDATE")
    };
    let row = sqlx::query(sql)
        .bind(item.as_slice())
        .bind(world.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    row.map(|row| {
        Ok((
            definition_of(&row)?,
            stored_u32(row.try_get("quantity")?)?,
            stored_u64(row.try_get("state_revision")?)?,
        ))
    })
    .transpose()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Equipment,
    Main,
    Nested { parent: [u8; 16] },
    Ground,
    Depot,
    Corpse,
    Inbox,
    CustodyNested { parent: [u8; 16] },
}

impl SourceKind {
    const fn code(self) -> i16 {
        match self {
            Self::Equipment => KIND_EQUIPMENT,
            Self::Main => KIND_MAIN,
            Self::Nested { .. } => KIND_NESTED,
            Self::Ground => KIND_GROUND,
            Self::Depot => KIND_DEPOT,
            Self::Corpse => KIND_CORPSE,
            Self::Inbox => KIND_INBOX,
            Self::CustodyNested { .. } => KIND_CUSTODY_NESTED,
        }
    }
}

/// Where the moved item (or its split part) lands.
enum Target {
    Container {
        kind: i16,
        parent: [u8; 16],
        parent_depth: i32,
        capacity: u32,
        entries: Vec<BackpackEntry>,
    },
    Ground(GroundPlacement),
    Depot {
        town: u16,
        box_number: u8,
    },
}

struct Line {
    item: [u8; 16],
    from: i16,
    to: i16,
    parent: Option<[u8; 16]>,
    capacity: Option<i16>,
    position: Option<Vec<u8>>,
    before: u32,
    after: u32,
    revision: Option<u64>,
}

/// The carried weight in centi-oz: every equipped item and the main backpack tree, nested
/// entries included, each instance locked.
pub(super) async fn carried_weight(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    weights: &dyn ItemWeightLookup,
) -> LoopResult<u64> {
    read_carried_weight(tx, character, world, weights, true).await
}

pub(super) async fn observe_carried_weight(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    weights: &dyn ItemWeightLookup,
) -> LoopResult<u64> {
    read_carried_weight(tx, character, world, weights, false).await
}

async fn read_carried_weight(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    world: [u8; 16],
    weights: &dyn ItemWeightLookup,
    lock: bool,
) -> LoopResult<u64> {
    let sql = "WITH RECURSIVE roots AS ( \
           SELECT item_instance_id FROM game_item_container_slots \
            WHERE character_id = encode($1,'hex')::uuid \
           UNION ALL \
           SELECT item_instance_id FROM game_character_equipment_slots \
            WHERE character_id = encode($1,'hex')::uuid \
         ), carried(item_instance_id, path, cycle) AS ( \
           SELECT item_instance_id, ARRAY[item_instance_id], false FROM roots \
           UNION ALL \
           SELECT e.item_instance_id, c.path || e.item_instance_id, \
                  e.item_instance_id = ANY(c.path) \
             FROM carried c JOIN ( \
                  SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries \
                  UNION ALL \
                  SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries \
             ) e ON e.parent_item_instance_id = c.item_instance_id WHERE NOT c.cycle \
         ) \
         SELECT i.item_instance_id::text, i.definition_family, i.definition_production_key, \
                i.definition_revision_ref, i.quantity, i.lifecycle, i.world_id::text AS world, \
                c.cycle \
           FROM carried c JOIN game_item_instances i USING (item_instance_id) \
          ORDER BY i.item_instance_id FOR UPDATE OF i";
    let sql = if lock {
        sql
    } else {
        sql.trim_end_matches(" FOR UPDATE OF i")
    };
    let rows = sqlx::query(sql)
        .bind(character.as_bytes().as_slice())
        .fetch_all(&mut **tx)
        .await?;
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0_u64;
    for row in rows {
        let item = uuid_text(row.try_get("item_instance_id")?)?;
        if row.try_get::<bool, _>("cycle")?
            || row.try_get::<i16, _>("lifecycle")? != 1
            || uuid_text(row.try_get("world")?)? != world
            || !seen.insert(item)
        {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        let unit = match weights.weight_of(&definition_of(&row)?) {
            Ok(unit) => unit,
            Err(ItemWeightRefused::Unknown) => return refuse(LoopMoveRefusal::WeightUnknown),
            Err(ItemWeightRefused::DefinitionMismatch) => return refuse(LoopMoveRefusal::Rejected),
        };
        let quantity = stored_u32(row.try_get("quantity")?)?;
        total = total
            .checked_add(u64::from(unit) * u64::from(quantity))
            .ok_or(DurabilityError::InvalidStoredState)?;
    }
    let pouch = match pouch_weight(tx, character, world, weights).await? {
        Ok(weight) => weight,
        Err(ItemWeightRefused::Unknown) => return refuse(LoopMoveRefusal::WeightUnknown),
        Err(ItemWeightRefused::DefinitionMismatch) => return refuse(LoopMoveRefusal::Rejected),
    };
    total = total
        .checked_add(pouch)
        .ok_or(DurabilityError::InvalidStoredState)?;
    Ok(total)
}

async fn new_uuid(tx: &mut Transaction<'_, Postgres>) -> LoopResult<[u8; 16]> {
    let bytes: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(game_character_uuid_v7())")
        .fetch_one(&mut **tx)
        .await?;
    bytes
        .try_into()
        .map_err(|_| LoopError::Durability(DurabilityError::InvalidStoredState))
}

/// Shared destination admission for a live move and a not-yet-materialized map leaf.
#[derive(Clone, Copy)]
struct LoopPlan<'a> {
    character: CharacterId,
    world: [u8; 16],
    item: Option<[u8; 16]>,
    definition: &'a TypedDefinitionRef,
    facts: &'a ItemDefinitionFacts,
    quantity: u32,
    count: u32,
    partial: bool,
    source: SourceKind,
    height: i32,
    size: i64,
    destination: &'a LoopDestination,
}

struct PlannedDestination {
    target: Target,
    receiver: Option<([u8; 16], u32, u32, u64)>,
    rest: u32,
}

/// Only stacks with the same binding merge. No `item` is a stack that nobody is bound to.
async fn same_binding(
    tx: &mut Transaction<'_, Postgres>,
    item: Option<[u8; 16]>,
    receiver: [u8; 16],
) -> LoopResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT (SELECT jsonb_build_array(world_id,character_id,cause) FROM game_item_bindings \
                  WHERE item_instance_id=encode($1,'hex')::uuid) \
            IS NOT DISTINCT FROM \
                (SELECT jsonb_build_array(world_id,character_id,cause) FROM game_item_bindings \
                  WHERE item_instance_id=encode($2,'hex')::uuid)",
    )
    .bind(item.map(|id| id.to_vec()))
    .bind(receiver.as_slice())
    .fetch_one(&mut **tx)
    .await?)
}

async fn plan_loop_destination<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    content: &C,
    plan: LoopPlan<'_>,
    house: Option<&house::HouseLoopContext>,
    ground_containers: Option<&ground_container::GroundContainers<'_>>,
) -> LoopResult<PlannedDestination> {
    let LoopPlan {
        character,
        world,
        item,
        definition,
        facts,
        quantity,
        count,
        partial,
        source,
        height,
        size,
        destination,
    } = plan;
    // Ground relocation never enters the carried tree: it needs neither a backpack
    // nor free carrying capacity. Custody and quantity use the same loop lines below.
    if source == SourceKind::Ground
        && let LoopDestination::Ground(ground) = destination
    {
        let Ok((maximum, _)) = stack_maximum(facts.stack) else {
            return refuse(LoopMoveRefusal::NotSupported);
        };
        if quantity > maximum {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        return Ok(PlannedDestination {
            target: Target::Ground(GroundPlacement {
                spatial_position: ground.spatial_position.clone(),
                corpse_ref: Vec::new(),
                map_revision: ground.map_revision.clone(),
                content_revision: ground.content_revision.clone(),
                native_room_placement_context: ground.placement_context.clone(),
            }),
            receiver: None,
            rest: count,
        });
    }
    let slot = load_slot(tx, character).await?;

    let target = match destination {
        LoopDestination::Ground(ground) => {
            if source == SourceKind::Ground {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            Target::Ground(GroundPlacement {
                spatial_position: ground.spatial_position.clone(),
                corpse_ref: Vec::new(),
                map_revision: ground.map_revision.clone(),
                content_revision: ground.content_revision.clone(),
                native_room_placement_context: ground.placement_context.clone(),
            })
        }
        LoopDestination::MainBackpack => {
            main_target(
                tx,
                content,
                slot.as_ref()
                    .ok_or(LoopError::Refused(LoopMoveRefusal::NoBackpack))?,
            )
            .await?
        }
        LoopDestination::Container(parent)
            if slot
                .as_ref()
                .is_some_and(|slot| *parent == slot.item_instance_id) =>
        {
            main_target(
                tx,
                content,
                slot.as_ref()
                    .ok_or(LoopError::Refused(LoopMoveRefusal::NoBackpack))?,
            )
            .await?
        }
        LoopDestination::Container(parent) => {
            let parent = *parent;
            if Some(parent) == item {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            let parent_depth = match loop_owner(tx, parent).await? {
                Some((owner, depth)) if owner == *character.as_bytes() && depth >= 0 => depth,
                _ => match house {
                    Some(context) => {
                        house::path(tx, context, parent)
                            .await?
                            .ok_or(LoopError::Refused(LoopMoveRefusal::Stale))?
                            .depth
                    }
                    // The root is one level deep, as after a pickup of it.
                    None => match ground_containers.and_then(|ground| ground.destination) {
                        Some((_, depth)) => depth + 1,
                        None => return refuse(LoopMoveRefusal::Stale),
                    },
                },
            };
            let Some((parent_definition, _, _)) = lock_live_item(tx, parent, world).await? else {
                return refuse(LoopMoveRefusal::Stale);
            };
            let decaying_corpse: bool = sqlx::query_scalar(
                "SELECT game_corpse_retirement_deadline(encode($1,'hex')::uuid) IS NOT NULL",
            )
            .bind(parent.as_slice())
            .fetch_one(&mut **tx)
            .await?;
            if decaying_corpse {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            let Some(mut capacity) = content
                .loop_facts(&parent_definition)
                .and_then(|facts| facts.container_capacity)
            else {
                return refuse(LoopMoveRefusal::NotSupported);
            };
            if let Some(item) = item {
                let inside: bool = sqlx::query_scalar(
                    "WITH RECURSIVE up(item, hops) AS ( \
                   SELECT encode($1,'hex')::uuid, 0 \
                   UNION ALL \
                   SELECT n.parent_item_instance_id, up.hops + 1 \
                     FROM up JOIN game_item_nested_entries n ON n.item_instance_id = up.item \
                    WHERE up.hops < 16) \
                 SELECT EXISTS (SELECT 1 FROM up WHERE item = encode($2,'hex')::uuid)",
                )
                .bind(parent.as_slice())
                .bind(item.as_slice())
                .fetch_one(&mut **tx)
                .await?;
                if inside {
                    return refuse(LoopMoveRefusal::NotSupported);
                }
            }
            let pouch = parent_definition.production_key == CUSTODY_ITEMS.pouch;
            if pouch {
                if !is_loot_coin(definition) {
                    return refuse(LoopMoveRefusal::NotSupported);
                }
                capacity = 0; // Gold Pouch has no slot ceiling.
            }
            if content.is_quiver(&parent_definition)
                && (!content.is_ammunition(definition) || height > 0)
            {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            let house_limit = if let Some(context) = house {
                if house::path(tx, context, parent).await?.is_some() {
                    Some(context.capacity_limit())
                } else {
                    None
                }
            } else {
                None
            };
            if house_limit.is_some()
                && let Some(retained) =
                    rotated_drawer_capacity(tx, parent, &parent_definition).await?
            {
                capacity = u32::from(retained);
            }
            if house_limit.is_some_and(|limit| capacity > limit) {
                return refuse(LoopMoveRefusal::NotSupported);
            }
            let limit = house_limit.unwrap_or(GAMEITEM01_CONTAINER_ENTRIES_MAX);
            Target::Container {
                kind: KIND_NESTED,
                parent,
                parent_depth,
                capacity: capacity.min(limit),
                entries: if pouch {
                    quick_loot::pouch_receiver(tx, parent, definition).await?
                } else {
                    load_nested_entries_with_limit(tx, parent, limit).await?
                },
            }
        }
    };

    let house_target = if let (Some(context), Target::Container { parent, .. }) = (house, &target) {
        house::path(tx, context, *parent).await?.is_some()
    } else {
        false
    };
    let ground_target = ground_containers.and_then(|ground| ground.destination);

    // BAGS-1 ceilings and the destination's room.
    let fresh = partial;
    if let Target::Container { parent_depth, .. } = &target
        && parent_depth + 1 + height > ITEM_LOOP_DEPTH_MAX
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    let Ok((maximum, stackable)) = stack_maximum(facts.stack) else {
        return refuse(LoopMoveRefusal::NotSupported);
    };
    if quantity > maximum {
        return Err(DurabilityError::InvalidStoredState.into());
    }

    // An explicit split inside its own container creates an entry, without autostacking
    // into a sibling (STACK-0 §4.1, Canary Container::queryDestination).
    let split_in_place = partial
        && match &target {
            Target::Container { parent, .. } => match source {
                SourceKind::Main => slot
                    .as_ref()
                    .is_some_and(|slot| *parent == slot.item_instance_id),
                SourceKind::Nested { parent: from }
                | SourceKind::CustodyNested { parent: from } => from == *parent,
                SourceKind::Ground
                | SourceKind::Depot
                | SourceKind::Corpse
                | SourceKind::Inbox
                | SourceKind::Equipment => false,
            },
            Target::Ground(_) | Target::Depot { .. } => false,
        };
    // STACK-1: the newest compatible stack with room receives first; never on the Ground.
    let mut receiver = None;
    if let Target::Container { entries, .. } = &target
        && stackable
        && source != SourceKind::Equipment
        && !split_in_place
    {
        for entry in entries.iter().filter(|entry| {
            Some(entry.item.item_instance_id) != item
                && entry.item.definition == *definition
                && entry.item.quantity < maximum
        }) {
            if !same_binding(tx, item, entry.item.item_instance_id).await? {
                continue;
            }
            let Some((_, current, receiver_revision)) =
                lock_live_item(tx, entry.item.item_instance_id, world).await?
            else {
                return Err(DurabilityError::InvalidStoredState.into());
            };
            let topup = count.min(maximum - current);
            receiver = Some((
                entry.item.item_instance_id,
                current,
                topup,
                receiver_revision,
            ));
            break;
        }
    }
    let topup = receiver.map_or(0, |(_, _, topup, _)| topup);
    let rest = count - topup;
    let placed = rest > 0;
    if let Target::Container {
        parent,
        capacity,
        entries,
        ..
    } = &target
    {
        let already_here = !partial
            && match source {
                SourceKind::Main => slot
                    .as_ref()
                    .is_some_and(|slot| *parent == slot.item_instance_id),
                SourceKind::Nested { parent: from }
                | SourceKind::CustodyNested { parent: from } => from == *parent,
                SourceKind::Ground
                | SourceKind::Depot
                | SourceKind::Corpse
                | SourceKind::Inbox
                | SourceKind::Equipment => false,
            };
        let occupied = entries.len() - usize::from(already_here);
        if placed && *capacity != 0 && occupied + 1 > *capacity as usize {
            return refuse(LoopMoveRefusal::NoRoom);
        }
        // The carried tree grows only by what is placed: a pickup's subtree or a split's fresh
        // stack. A full merge retires its source and adds nothing, so it passes at the ceiling.
        let added = if placed {
            if fresh {
                1
            } else if matches!(
                source,
                SourceKind::Ground
                    | SourceKind::Depot
                    | SourceKind::Corpse
                    | SourceKind::Inbox
                    | SourceKind::CustodyNested { .. }
                    | SourceKind::Equipment
            ) {
                size
            } else {
                0
            }
        } else {
            0
        };
        if let Some((root, _)) = ground_target {
            // A root on the Ground holds no more than a Character can pick up again.
            let same = ground_containers
                .and_then(|ground| ground.source)
                .map(|(from, _)| from)
                == Some(root);
            let grows = match (placed, fresh) {
                (true, true) => 1,
                (true, false) if !same => size,
                _ => 0,
            };
            if grows > 0 && loop_subtree(tx, root).await?.1 + grows > ITEM_LOOP_TREE_ITEMS_MAX {
                return refuse(LoopMoveRefusal::NoRoom);
            }
        } else if added > 0 && *capacity != 0 && !house_target {
            let tree: i64 =
                sqlx::query_scalar("SELECT game_item_loop_tree_size(encode($1,'hex')::uuid)")
                    .bind(character.as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
            if tree + added > ITEM_LOOP_TREE_ITEMS_MAX {
                return refuse(LoopMoveRefusal::NoRoom);
            }
        }
    }

    // B3-3: every external pickup brings its root and all descendants into the Character.
    if !house_target
        && ground_target.is_none()
        && matches!(
            source,
            SourceKind::Ground
                | SourceKind::Depot
                | SourceKind::Corpse
                | SourceKind::Inbox
                | SourceKind::CustodyNested { .. }
        )
    {
        let unit = match content.weight_of(definition) {
            Ok(unit) => unit,
            Err(ItemWeightRefused::Unknown) => return refuse(LoopMoveRefusal::WeightUnknown),
            Err(ItemWeightRefused::DefinitionMismatch) => return refuse(LoopMoveRefusal::Rejected),
        };
        let subtree_weight = if height > 0 {
            let item = item.ok_or(DurabilityError::InvalidStoredState)?;
            Some(subtree::weight(tx, content, item, world).await?)
        } else {
            None
        };
        let carried = carried_weight(tx, character, world, content).await?;
        let capacity = read_derived_transfer_capacity_centi_oz(tx, character, content).await?;
        if subtree_weight.is_some_and(|incoming| {
            carried
                .checked_add(incoming)
                .is_none_or(|total| total > capacity)
        }) {
            return refuse(LoopMoveRefusal::Overweight);
        }
        let incoming_item = InventoryItem {
            // A preflight has no durable identity yet. The pure weight planner needs only
            // one unique incoming root; this sentinel is never stored or used as a source.
            item_instance_id: item.unwrap_or([0; 16]),
            definition: definition.clone(),
            // Whole trees keep their complete weight above; a legitimate leaf split
            // contributes only the requested units, not the source's remainder.
            quantity: count,
        };
        let incoming = [IncomingWeight {
            item: &incoming_item,
            weight_definition: definition,
            unit_weight: Some(unit),
        }];
        match plan_capacity(CapacityMove::IntoCharacter {
            carried_weight: Some(carried),
            capacity: Some(capacity),
            incoming: &incoming,
        }) {
            Ok(_) => {}
            Err(CapacityRefusal::Overweight { .. }) => return refuse(LoopMoveRefusal::Overweight),
            Err(_) => return Err(DurabilityError::InvalidStoredState.into()),
        }
    }

    Ok(PlannedDestination {
        target,
        receiver,
        rest,
    })
}

#[derive(Clone, Copy)]
enum MoveBatch {
    // A single, unbatched shift-drag shares the corpse custody checks with quick loot.
    CorpseSplit { id: [u8; 16], cell: [u8; 10] },
    QuickLoot(quick_loot::MoveContext),
    Managed(i16),
}

#[allow(clippy::too_many_arguments)]
async fn apply_loop_move<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content: &C,
    request: &LoopMoveRequest,
    intent: &[u8],
    depot: Option<DepotMove>,
    batch: Option<MoveBatch>,
    search: Option<i16>,
    house: Option<&house::HouseLoopContext>,
) -> LoopResult<LoopMoveReceipt> {
    apply_loop_move_with_source_policy(
        tx,
        Some(permit),
        record,
        node,
        fence,
        command,
        content,
        request,
        intent,
        depot,
        batch,
        search,
        house,
        false,
        &[],
        None,
        None,
        None,
        None,
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "one transaction binds the source, destination, session and custody policy"
)]
async fn apply_loop_move_with_source_policy<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    permit: Option<&SpellLanePermit>,
    record: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content: &C,
    request: &LoopMoveRequest,
    intent: &[u8],
    depot: Option<DepotMove>,
    batch: Option<MoveBatch>,
    search: Option<i16>,
    house: Option<&house::HouseLoopContext>,
    source_scene: bool,
    hops: &[Vec<u8>],
    equipped_slot: Option<u8>,
    exact_ground: Option<&TypedDefinitionRef>,
    prepared: Option<&queued::PreparedLoopMove>,
    ground_at: Option<&LoopGround>,
) -> LoopResult<LoopMoveReceipt> {
    let character = fence.character_id;
    let scope = fence.runtime_scope;
    let world = *scope.world_id().as_bytes();
    let (scope_kind, channel, instance) = ground_scope_columns(scope);
    let digest = content.loop_content_digest();
    match scope {
        RuntimeScopeRefV1::Channel { .. } => {
            assert_current_equipment_in_transaction(tx, record, node, fence, Some(command), digest)
                .await?;
        }
        RuntimeScopeRefV1::Instance { .. } => {
            assert_recovery_fence(tx, record).await?;
            super::db::lock_admission_relations(tx).await?;
            match house {
                Some(context) if context.fence() == *fence && digest != [0; 32] => {
                    if !house::current(tx, node, context).await? {
                        return refuse(LoopMoveRefusal::Rejected);
                    }
                }
                Some(_) => return refuse(LoopMoveRefusal::Rejected),
                None => {
                    if !super::item_transfer::assert_activity_item_content(
                        tx, node, fence, command, digest,
                    )
                    .await?
                    {
                        return refuse(LoopMoveRefusal::Rejected);
                    }
                }
            }
        }
    }

    // Match MINT: take admission locks first, then the corpse cap, then the Ground owner lock.
    if request.pickup_cell.is_none() && matches!(request.destination, LoopDestination::Ground(_)) {
        super::item_mint::lock_corpse_cap(tx, scope).await?;
    }

    let equipment = if let Some(slot) = equipped_slot {
        if request.pickup_cell.is_some() || (request.count.is_some() && house.is_some()) {
            return refuse(LoopMoveRefusal::NotSupported);
        }
        let Some(revision) =
            super::character_equipment::lock_drag_source(tx, fence, request.item, slot).await?
        else {
            return refuse(LoopMoveRefusal::Stale);
        };
        Some((slot, revision))
    } else {
        None
    };

    let ground_containers = match ground_at {
        Some(at) => Some(ground_container::lock(tx, fence, request, at).await?),
        None => None,
    };

    // Serialize the exact open corpse against movement and retirement before locking its child.
    let corpse_split = if let Some(MoveBatch::CorpseSplit { id, cell }) = batch {
        if lock_live_item(tx, id, world).await?.is_none() {
            return refuse(LoopMoveRefusal::Stale);
        }
        let ordinal:Option<i64>=sqlx::query_scalar("SELECT g.stack_ordinal FROM game_item_ground_locations g
           JOIN game_item_corpse_container_entries e ON e.parent_item_instance_id=g.item_instance_id
           WHERE g.item_instance_id=encode($1,'hex')::uuid AND g.spatial_position=$2 AND g.stack_ordinal IS NOT NULL
             AND e.item_instance_id=encode($3,'hex')::uuid AND e.world_id=g.world_id")
           .bind(id.as_slice()).bind(cell.as_slice()).bind(request.item.as_slice()).fetch_optional(&mut **tx).await?;
        let Some(stack_ordinal) = ordinal else {
            return refuse(LoopMoveRefusal::Stale);
        };
        Some(quick_loot::MoveSource::Corpse {
            id,
            cell,
            stack_ordinal,
        })
    } else {
        None
    };

    // The source: locked first, then read in its own statement so the location is current.
    let Some((definition, quantity, revision)) = lock_live_item(tx, request.item, world).await?
    else {
        return refuse(LoopMoveRefusal::Stale);
    };
    let row = sqlx::query(
        "SELECT e.character_id::text AS entry_character, e.parent_item_instance_id::text AS entry_parent, \
                d.character_id::text AS depot_character, d.town_id, d.box_number, \
                x.character_id::text AS inbox_character, \
                n.parent_item_instance_id::text AS nested_parent, \
                g.channel_id::text AS ground_channel, g.instance_id::text AS ground_instance, g.scope_kind AS ground_scope_kind, g.runtime_scope_ownership_generation::text AS ground_generation, game_item_plain_corpse_source(i.item_instance_id) AS source_plain_corpse, g.spatial_position AS ground_cell, g.map_revision AS ground_map, g.content_revision AS ground_content, g.native_room_placement_context AS ground_context, \
                game_ordinary_corpse_drag_source(i.item_instance_id) AS source_corpse_drag, \
                game_carried_corpse_transform_source(i.item_instance_id) AS carried_transform, \
                EXISTS (SELECT 1 FROM game_item_corpse_container_entries e WHERE e.parent_item_instance_id=i.item_instance_id) AS corpse_has_loot, \
                EXISTS(SELECT 1 FROM game_item_mint_receipts cm WHERE cm.item_instance_id=i.item_instance_id AND cm.loot_purpose_key='CORPSE_MATERIALIZATION') AS materialized_corpse, \
                game_elemental_corpse_ground_source(i.item_instance_id) AS altar_corpse_source, \
                COALESCE(game_item_loop_drop_ref(g.corpse_ref), false) AS loop_drop,
                game_monster_item_push_ground_current(i.item_instance_id) AS monster_drop, \
                i.definition_production_key=$2 AND game_item_loop_map_mint_source(i.item_instance_id) AS fixed_map_cask, \
                COALESCE(game_item_loop_drop_ref(g.corpse_ref), false) \
                OR game_monster_item_push_ground_current(i.item_instance_id) OR game_item_loop_map_mint_source(i.item_instance_id) OR game_item_action_ground_source(i.item_instance_id) OR game_item_map_harvest_source(i.item_instance_id) OR game_item_quest_floor_reward_source(i.item_instance_id) OR game_item_plain_corpse_source(i.item_instance_id) AS loop_pickup, \
                game_item_loop_native_corpse_source(i.item_instance_id) AS native_corpse, \
                COALESCE(game_dragged_rat_ground_current(i.item_instance_id,g.world_id,g.channel_id,$3::text::numeric,g.stack_ordinal),false) AS historical_rat_custody \
           FROM game_item_instances i \
           LEFT JOIN game_item_container_entries e ON e.item_instance_id = i.item_instance_id \
           LEFT JOIN game_item_character_depot_locations d ON d.item_instance_id = i.item_instance_id \
           LEFT JOIN game_item_character_inbox_locations x ON x.item_instance_id = i.item_instance_id \
           LEFT JOIN game_item_nested_entries n ON n.item_instance_id = i.item_instance_id \
           LEFT JOIN game_item_ground_locations g ON g.item_instance_id = i.item_instance_id \
          WHERE i.item_instance_id = encode($1,'hex')::uuid",
    )
    .bind(request.item.as_slice())
    .bind(super::map_item_mint::MAP_DISPENSER_KEY)
    .bind(fence.scope_ownership_generation.get().to_string())
    .fetch_one(&mut **tx)
    .await?;
    let entry_character = optional_uuid(row.try_get("entry_character")?)?;
    let nested_parent = optional_uuid(row.try_get("nested_parent")?)?;
    if let Some(expected) = house.and_then(|context| context.source_parent) {
        let entry_parent = optional_uuid(row.try_get("entry_parent")?)?;
        if entry_parent != Some(expected) && nested_parent != Some(expected) {
            return refuse(LoopMoveRefusal::Stale);
        }
    }

    let ground_channel = optional_uuid(row.try_get("ground_channel")?)?;
    let ground_instance = optional_uuid(row.try_get("ground_instance")?)?;
    let ground_kind: Option<i16> = row.try_get("ground_scope_kind")?;
    let has_ground = ground_kind.is_some();
    let ground_cell: Option<Vec<u8>> = row.try_get("ground_cell")?;
    if has_ground != request.pickup_cell.is_some()
        || (has_ground && ground_cell != request.pickup_cell)
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    let depot_character = optional_uuid(row.try_get("depot_character")?)?;
    let inbox_character = optional_uuid(row.try_get("inbox_character")?)?;
    let quick_source = match batch {
        Some(MoveBatch::QuickLoot(context)) => Some(context.source),
        Some(MoveBatch::CorpseSplit { .. }) => corpse_split,
        _ => None,
    };
    if let Some(quick_loot::MoveSource::Carried(expected)) = quick_source {
        let main = entry_character == Some(*character.as_bytes())
            && optional_uuid(row.try_get("entry_parent")?)? == Some(expected);
        if !main && nested_parent != Some(expected) {
            return refuse(LoopMoveRefusal::Stale);
        }
    }
    let native_corpse: bool = row.try_get("native_corpse")?;
    let rat_stage = rat_drag_stage(&definition.production_key);
    let rat_corpse = native_corpse && rat_stage;
    let source = if equipment.is_some() {
        SourceKind::Equipment
    } else if let Some(quick_loot::MoveSource::Corpse {
        id,
        cell,
        stack_ordinal,
    }) = quick_source
    {
        quick_loot::assert_corpse_source(tx, fence, request.item, id, cell, stack_ordinal).await?;
        SourceKind::Corpse
    } else if search.is_some() && depot_character.is_none() {
        // Depot search: an Inbox root, or an entry nested under a depot or Inbox root.
        if inbox_character == Some(*character.as_bytes()) {
            SourceKind::Inbox
        } else if let Some(parent) = nested_parent
            && depot_search_retrieve::custody_owner(tx, request.item).await?
                == Some(*character.as_bytes())
        {
            SourceKind::CustodyNested { parent }
        } else {
            return refuse(LoopMoveRefusal::Stale);
        }
    } else if let Some(owner) = depot_character {
        let Some(access) = depot.filter(|access| !access.deposit) else {
            return refuse(LoopMoveRefusal::NotSupported);
        };
        if owner != *character.as_bytes()
            || row.try_get::<i32, _>("town_id")? != i32::from(access.town)
            || row.try_get::<i16, _>("box_number")? != i16::from(access.box_number)
        {
            return refuse(LoopMoveRefusal::Stale);
        }
        SourceKind::Depot
    } else if let Some(owner) = entry_character {
        if owner != *character.as_bytes() {
            return refuse(LoopMoveRefusal::Stale);
        }
        SourceKind::Main
    } else if let Some(parent) = nested_parent {
        match loop_owner(tx, request.item).await? {
            Some((owner, depth)) if owner == *character.as_bytes() && depth >= 1 => {
                SourceKind::Nested { parent }
            }
            _ => {
                if let Some(context) = house {
                    if house::path(tx, context, request.item).await?.is_none() {
                        return refuse(LoopMoveRefusal::Stale);
                    }
                    SourceKind::CustodyNested { parent }
                } else if ground_containers
                    .as_ref()
                    .is_some_and(|ground| ground.source.is_some())
                {
                    SourceKind::CustodyNested { parent }
                } else {
                    return refuse(LoopMoveRefusal::Stale);
                }
            }
        }
    } else if has_ground {
        if ground_kind != Some(scope_kind)
            || ground_channel != channel
            || ground_instance != instance
        {
            return refuse(LoopMoveRefusal::Stale);
        }
        // Materializing a static dispenser for charges does not grant Ground relocation.
        if row.try_get::<bool, _>("fixed_map_cask")? {
            return refuse(LoopMoveRefusal::NotSupported);
        }
        if !matches!(request.destination, LoopDestination::Ground(_))
            && (native_corpse
                || row.try_get::<bool, _>("corpse_has_loot")?
                || (rat_stage && row.try_get::<bool, _>("materialized_corpse")?))
        {
            return refuse(if rat_stage {
                LoopMoveRefusal::NotPickupable
            } else {
                LoopMoveRefusal::NotSupported
            });
        }
        if !source_scene
            && row.try_get::<bool, _>("materialized_corpse")?
            && !super::item_transfer::corpse_is_open_to(tx, request.item, character).await?
        {
            return refuse(LoopMoveRefusal::Rejected);
        }
        let source_corpse_drag = matches!(request.destination, LoopDestination::Ground(_))
            && row.try_get::<bool, _>("source_corpse_drag")?;
        if !row.try_get::<bool, _>("loop_pickup")?
            && !native_corpse
            && !source_corpse_drag
            && !row.try_get::<bool, _>("altar_corpse_source")?
        {
            return refuse(LoopMoveRefusal::NotSupported);
        }
        if let Some(expected) = exact_ground
            && (*expected != definition
                || row.try_get::<String, _>("ground_generation")?
                    != fence.scope_ownership_generation.get().to_string())
        {
            return refuse(LoopMoveRefusal::Stale);
        }
        let source_plain_corpse: bool = row.try_get("source_plain_corpse")?;
        // Current authority is already fenced above. A plain corpse keeps its
        // original Ground generation as part of the lethal MINT proof.
        if (source_plain_corpse || source_corpse_drag)
            && row
                .try_get::<String, _>("ground_generation")?
                .parse::<u64>()
                .map_err(|_| DurabilityError::InvalidStoredState)?
                > fence.scope_ownership_generation.get()
        {
            return refuse(LoopMoveRefusal::Stale);
        }
        // Map-MINT's exact source proof binds its context to the bundle digest (0130),
        // whereas the destination loop drop uses the actor's frame. A loop drop keeps
        // its frame context; both sources must keep their map and Content pins.
        if let LoopDestination::Ground(to) = &request.destination {
            let source_map: String = row.try_get("ground_map")?;
            let loop_drop: bool = row.try_get("loop_drop")?;
            if rat_corpse
                && loop_drop
                && row.try_get::<String, _>("ground_generation")?
                    != fence.scope_ownership_generation.get().to_string()
                && !row.try_get::<bool, _>("historical_rat_custody")?
            {
                return refuse(LoopMoveRefusal::Stale);
            }
            // A corpse MINT binds the native pin's revision-string digest.
            // Its first loop drop binds the underlying bundle revision instead.
            let native_revision = || {
                let digest = sha2::Sha256::digest(to.map_revision.as_bytes());
                format!(
                    "sha256:{}",
                    digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                )
            };
            let monster_drop: bool = row.try_get("monster_drop")?;
            let native_map = (native_corpse && !loop_drop && !rat_corpse)
                || (monster_drop && source_map == native_revision())
                || ((rat_corpse || (!loop_drop && (source_plain_corpse || source_corpse_drag)))
                    && source_map == native_revision());
            let source_content: String = row.try_get("ground_content")?;
            let source_context: Vec<u8> = row.try_get("ground_context")?;
            // Same-map ordinary Ground items stay in the overlay across a content-only repin.
            // The scene requalifies their exact definition against current Content,
            // and this move writes the destination under the current pins.
            let retained_drop = source_scene
                && exact_ground.is_none()
                && !native_corpse
                && !source_plain_corpse
                && !source_corpse_drag
                && source_map == to.map_revision
                && source_content != to.content_revision;
            if ((rat_corpse || source_map != to.map_revision) && !native_map)
                || (!retained_drop
                    && (source_content != to.content_revision
                        || ((loop_drop
                            || monster_drop
                            || native_corpse
                            || source_plain_corpse
                            || source_corpse_drag)
                            && source_context != to.placement_context)))
            {
                return refuse(LoopMoveRefusal::Stale);
            }
        }
        SourceKind::Ground
    } else {
        return refuse(LoopMoveRefusal::NotSupported);
    };

    if permit.is_none() && !matches!(source, SourceKind::Main | SourceKind::Nested { .. }) {
        return refuse(LoopMoveRefusal::Stale);
    }
    if let Some(access) = depot
        && ((access.deposit && !matches!(source, SourceKind::Main | SourceKind::Nested { .. }))
            || (!access.deposit && source != SourceKind::Depot))
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    let facts = if native_corpse {
        content.loop_native_corpse_facts(&definition)
    } else if source == SourceKind::Ground
        && matches!(request.destination, LoopDestination::Ground(_))
    {
        content.loop_ground_facts(&definition)
    } else {
        content.loop_facts(&definition)
    };
    let Some(mut facts) = facts else {
        return refuse(LoopMoveRefusal::NotSupported);
    };
    if facts.definition != definition {
        return refuse(LoopMoveRefusal::Rejected);
    }
    if matches!(source, SourceKind::Main | SourceKind::Nested { .. })
        && matches!(request.destination, LoopDestination::Ground(_))
        && row.try_get::<bool, _>("carried_transform")?
    {
        facts.stack = super::item_transfer::ItemStackClass::NonStackable;
    }
    let count = request.count.unwrap_or(quantity);
    if count == 0 || count > quantity {
        return refuse(LoopMoveRefusal::Rejected);
    }
    let partial = count < quantity;
    if corpse_split.is_some()
        && (!partial || count != 1 || !matches!(request.destination, LoopDestination::MainBackpack))
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    if partial
        && corpse_split.is_none()
        && matches!(source, SourceKind::Ground | SourceKind::Corpse)
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }
    let (height, size) = loop_subtree(tx, request.item).await?;
    if matches!(request.destination, LoopDestination::Ground(_)) {
        let store_bound: bool = sqlx::query_scalar(
            "WITH RECURSIVE tree(item,depth) AS (
                 SELECT encode($1,'hex')::uuid,0
                 UNION ALL
                 SELECT n.item_instance_id,t.depth+1 FROM tree t
                 JOIN game_item_nested_entries n ON n.parent_item_instance_id=t.item
                 WHERE t.depth<8
             )
             SELECT EXISTS(SELECT 1 FROM tree t JOIN game_item_bindings b
                           ON b.item_instance_id=t.item WHERE b.cause='STORE_PURCHASE')",
        )
        .bind(request.item.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if store_bound {
            return refuse(LoopMoveRefusal::Rejected);
        }
    }

    let PlannedDestination {
        target,
        receiver,
        rest,
    } = if let Some(access) = depot.filter(|access| access.deposit) {
        depot_move::plan_deposit(tx, character, access, height, quantity, &facts).await?
    } else {
        let ordinary = LoopPlan {
            character,
            world,
            item: Some(request.item),
            definition: &definition,
            facts: &facts,
            quantity,
            count,
            partial,
            source,
            height,
            size,
            destination: &request.destination,
        };
        let obtain = if depot.is_some_and(|access| access.premium.premium_current()) {
            depot_move::obtain_destination(tx, character, world, content, &definition).await?
        } else {
            None
        };
        let obtained = if let Some(destination) = &obtain {
            let plan = LoopPlan {
                destination,
                ..ordinary
            };
            match plan_loop_destination(tx, content, plan, house, None).await {
                Ok(planned) => Some(planned),
                // An assigned container that cannot take the item leaves it to the main backpack.
                Err(LoopError::Refused(_)) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        match obtained {
            Some(planned) => planned,
            None => {
                plan_loop_destination(tx, content, ordinary, house, ground_containers.as_ref())
                    .await?
            }
        }
    };
    // Validate the destination before retiring a fragile item, even within the same bag.
    let shatters = matches!(source, SourceKind::Main | SourceKind::Nested { .. })
        && quantity == 1
        && height == 0
        && definition.family == "Item"
        && ((matches!(target, Target::Ground(_) | Target::Container { .. })
            && oteryn_gameplay_quests::quest::reward_callbacks::breaks_on_drop(
                &definition.production_key,
                &definition.revision_ref,
            ))
            || deployment::breaks(tx, character, &definition.production_key, &target).await?);
    let fresh = partial;
    let topup = count - rest;
    let placed = rest > 0 && !shatters;

    let (transaction_id, event_id, fresh_id) = match prepared {
        Some(prepared) if fresh != prepared.fresh_id.is_some() => {
            return refuse(LoopMoveRefusal::Stale);
        }
        Some(prepared) => (
            prepared.transaction_id,
            prepared.event_id,
            prepared.fresh_id,
        ),
        None => (
            new_uuid(tx).await?,
            new_uuid(tx).await?,
            if fresh {
                Some(new_uuid(tx).await?)
            } else {
                None
            },
        ),
    };
    let placed_item = fresh_id.unwrap_or(request.item);

    let native_ground = source == SourceKind::Ground && rat_corpse;
    let floor_axis = |position: &mut [u8]| -> LoopResult<()> {
        if native_ground {
            // Rat custody uses the native tile address for both MINT and every move,
            // so corpse open, loot, and Animate Dead can share the same lookup.
            let cell = super::spell_items_abi::decode_ground_cell(position)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let floor = i16::try_from(-cell.z).map_err(|_| DurabilityError::InvalidStoredState)?;
            position[8..].copy_from_slice(&floor.to_be_bytes());
        }
        Ok(())
    };
    let target = match target {
        Target::Ground(mut ground) if native_ground => {
            floor_axis(&mut ground.spatial_position)?;
            ground.map_revision = row.try_get("ground_map")?;
            Target::Ground(ground)
        }
        target => target,
    };

    let (to_kind, to_parent, to_capacity) = match &target {
        Target::Container {
            kind,
            parent,
            capacity,
            ..
        } => (
            *kind,
            Some(*parent),
            Some(i16::try_from(*capacity).map_err(|_| DurabilityError::InvalidStoredState)?),
        ),
        Target::Depot { .. } => (KIND_DEPOT, None, None),
        Target::Ground(_) => (KIND_GROUND, None, None),
    };
    let mut teleport_landing = None;
    let (target, ground_authority) = match target {
        Target::Ground(mut ground) => {
            // ITEMMOVE1-RL-02: the channel's row lock serializes its drops, so the count read
            // after it is exact; a drop over the cap is BLOCKED.
            let counter = match scope {
                RuntimeScopeRefV1::Channel { .. } => {
                    "INSERT INTO game_item_loop_drop_channels(world_id,channel_id,scope_kind,instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid) ON CONFLICT(world_id,channel_id) DO UPDATE SET world_id=EXCLUDED.world_id"
                }
                RuntimeScopeRefV1::Instance { .. } => {
                    "INSERT INTO game_item_loop_drop_channels(world_id,channel_id,scope_kind,instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid) ON CONFLICT(world_id,instance_id) DO UPDATE SET world_id=EXCLUDED.world_id"
                }
            };
            sqlx::query(counter)
                .bind(world.as_slice())
                .bind(channel.map(|id| id.to_vec()))
                .bind(scope_kind)
                .bind(instance.map(|id| id.to_vec()))
                .execute(&mut **tx)
                .await?;
            let dropped: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_ground_locations \
                  WHERE world_id = encode($1,'hex')::uuid AND scope_kind=$3 AND channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid AND instance_id IS NOT DISTINCT FROM encode($4,'hex')::uuid \
                    AND game_item_loop_drop_ref(corpse_ref)",
            )
            .bind(world.as_slice())
            .bind(channel.map(|id| id.to_vec())).bind(scope_kind).bind(instance.map(|id| id.to_vec()))
            .fetch_one(&mut **tx)
            .await?;
            if dropped
                + i64::from(source != SourceKind::Ground || !row.try_get::<bool, _>("loop_drop")?)
                > ITEM_LOOP_CHANNEL_DROPS_MAX
            {
                return refuse(LoopMoveRefusal::Blocked);
            }
            ground.corpse_ref = [ITEM_LOOP_DROP_REF_PREFIX, transaction_id.as_slice()].concat();
            let authority = super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                tx,
                permit.ok_or(DurabilityError::InvalidStoredState)?,
                record,
                node,
                scope,
                fence.scope_ownership_generation.get(),
            )
            .await
            .map_err(|error| ground_error(GroundCellAdmissionError::Source(error)))?;
            let keep = source == SourceKind::Ground && !hops.is_empty();
            check_ground_cell_root_insert_or_keep(
                tx,
                &authority,
                &ground,
                Some(&placed_item),
                keep,
            )
            .await
            .map_err(ground_error)?;
            for hop in hops {
                let previous = std::mem::replace(&mut ground.spatial_position, hop.clone());
                floor_axis(&mut ground.spatial_position)?;
                match check_ground_cell_root_insert_or_keep(
                    tx,
                    &authority,
                    &ground,
                    Some(&placed_item),
                    keep,
                )
                .await
                {
                    Ok(()) => {}
                    Err(GroundCellAdmissionError::Limit(GroundCellLimitError::NotEnoughRoom)) => {
                        ground.spatial_position = previous;
                        break;
                    }
                    Err(error) => return Err(ground_error(error)),
                }
            }
            if !hops.is_empty() {
                let mut position = ground.spatial_position.clone();
                floor_axis(&mut position)?;
                let cell = super::spell_items_abi::decode_ground_cell(&position)
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                let floor =
                    i16::try_from(cell.z).map_err(|_| DurabilityError::InvalidStoredState)?;
                teleport_landing = Some((cell.x, cell.y, floor));
            }
            (Target::Ground(ground), Some(authority))
        }
        target => (target, None),
    };

    let to_position = if let Target::Ground(ground) = &target {
        Some(ground.spatial_position.clone())
    } else {
        None
    };
    let mut lines = Vec::with_capacity(3);
    if let Some((item, current, topup, receiver_revision)) = receiver {
        lines.push(Line {
            item,
            from: KIND_UNCHANGED,
            to: KIND_UNCHANGED,
            parent: None,
            capacity: None,
            position: None,
            before: current,
            after: current + topup,
            revision: Some(receiver_revision),
        });
    }
    if partial {
        lines.push(Line {
            item: request.item,
            from: if matches!(source, SourceKind::Equipment | SourceKind::Corpse) {
                source.code()
            } else {
                KIND_UNCHANGED
            },
            to: KIND_UNCHANGED,
            parent: None,
            capacity: None,
            position: None,
            before: quantity,
            after: quantity - count,
            revision: Some(revision),
        });
    } else if placed {
        lines.push(Line {
            item: request.item,
            from: source.code(),
            to: to_kind,
            parent: to_parent,
            capacity: to_capacity,
            position: to_position.clone(),
            before: quantity,
            after: rest,
            revision: Some(revision),
        });
    } else {
        lines.push(Line {
            item: request.item,
            from: source.code(),
            to: KIND_NONE,
            parent: None,
            capacity: None,
            position: None,
            before: quantity,
            after: 0,
            revision: Some(revision),
        });
    }
    if let Some(fresh_id) = fresh_id.filter(|_| placed) {
        lines.push(Line {
            item: fresh_id,
            from: KIND_NONE,
            to: to_kind,
            parent: to_parent,
            capacity: to_capacity,
            position: to_position,
            before: 0,
            after: rest,
            revision: None,
        });
    }
    // The player saw this move already. The stored rows must give the same one.
    if let Some(prepared) = prepared
        && (prepared.parent != to_parent.filter(|_| placed)
            || !lines
                .iter()
                .map(|line| (line.item, line.before, line.after))
                .eq(prepared.lines.iter().copied()))
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    let operation = if source == SourceKind::Ground && matches!(target, Target::Ground(_)) {
        OPERATION_MOVE
    } else if matches!(source, SourceKind::Ground | SourceKind::Corpse) {
        OPERATION_PICKUP
    } else if matches!(target, Target::Ground(_)) {
        OPERATION_DROP
    } else if partial {
        OPERATION_SPLIT
    } else if topup > 0 {
        OPERATION_MERGE
    } else {
        OPERATION_MOVE
    };

    sqlx::query(
        "INSERT INTO game_item_loop_move_receipts (transaction_id, event_id, character_id, \
                game_session_id, command_id, connection_generation, lease_generation, world_id, \
                channel_id, scope_generation, content_digest, operation, line_count, intent, \
                intent_sha256, depot_town, depot_box, quick_loot_ordinal, scope_kind, instance_id, inbox_recovery_generation) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid, \
                 encode($4,'hex')::uuid, $5::text::numeric(20,0), $6::text::numeric(20,0), \
                 $7::text::numeric(20,0), encode($8,'hex')::uuid, encode($9,'hex')::uuid, \
                 $10::text::numeric(20,0), $11, $12, $13, $14, sha256($14), $15, $16, $17, $18, encode($19,'hex')::uuid, $20::text::numeric)",
    )
    .bind(transaction_id.as_slice())
    .bind(event_id.as_slice())
    .bind(character.as_bytes().as_slice())
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(fence.connection_generation.get().to_string())
    .bind(fence.character_lease_generation.to_string())
    .bind(world.as_slice())
    .bind(channel.map(|id| id.to_vec()))
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(digest.as_slice())
    .bind(operation)
    .bind(i16::try_from(lines.len()).map_err(|_| DurabilityError::InvalidStoredState)?)
    .bind(intent)
    .bind(depot.map(|access| i32::from(access.town)))
    .bind(depot.map(|access| i16::from(access.box_number)))
    .bind(match batch {
        Some(MoveBatch::QuickLoot(context)) => context.ordinal,
        Some(MoveBatch::Managed(ordinal)) => ordinal,
        Some(MoveBatch::CorpseSplit{..})=>0,
        None => search.unwrap_or(0),
    })
    .bind(scope_kind).bind(instance.map(|id| id.to_vec()))
    .bind((source == SourceKind::Inbox).then(|| record.recovery_generation.to_string()))
    .execute(&mut **tx)
    .await?;
    if let Some(context) = house {
        house::prepare(tx, node, context, transaction_id, content, request).await?;
    }
    if let Some(containers) = &ground_containers {
        ground_container::prepare(tx, containers, transaction_id).await?;
    }
    for (index, line) in lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO game_item_loop_move_lines (transaction_id, line_ordinal, item_instance_id, \
                    definition_family, definition_production_key, definition_revision_ref, \
                    from_kind, to_kind, to_parent_item_instance_id, to_capacity, \
                    to_spatial_position, quantity_before, quantity_after, state_revision_before, \
                    equipment_slot, equipment_revision_before) \
             VALUES (encode($1,'hex')::uuid, $2, encode($3,'hex')::uuid, $4, $5, $6, $7, $8, \
                     encode($9,'hex')::uuid, $10, $11, $12, $13, $14::text::numeric(20,0), \
                     $15, $16::text::numeric(20,0))",
        )
        .bind(transaction_id.as_slice())
        .bind(i16::try_from(index + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
        .bind(line.item.as_slice())
        .bind(&definition.family)
        .bind(&definition.production_key)
        .bind(&definition.revision_ref)
        .bind(line.from)
        .bind(line.to)
        .bind(line.parent.map(|parent| parent.to_vec()))
        .bind(line.capacity)
        .bind(line.position.as_deref())
        .bind(i64::from(line.before))
        .bind(i64::from(line.after))
        .bind(line.revision.map(|revision| revision.to_string()))
        .bind(equipment.as_ref().filter(|_|line.item==request.item).map(|(slot, _)| i16::from(*slot)))
        .bind(equipment.as_ref().filter(|_|line.item==request.item).map(|(_, revision)| revision.as_str()))
        .execute(&mut **tx)
        .await?;
    }

    // A pickup line can install a carried timer. Check its frozen deadline before
    // releasing Ground custody, in the same transaction as the new schedule.
    if source == SourceKind::Ground
        && !matches!(target, Target::Ground(_))
        && sqlx::query_scalar::<_, bool>(
            "SELECT game_legacy_corpse_requires_ground(encode($1,'hex')::uuid)",
        )
        .bind(request.item.as_slice())
        .fetch_one(&mut **tx)
        .await?
    {
        return refuse(LoopMoveRefusal::NotSupported);
    }

    // Custody: the source leaves its location when it moves whole.
    if let Some((slot, revision)) = equipment.filter(|_| !partial) {
        super::character_equipment::detach_drag_source(
            tx,
            character,
            request.item,
            slot,
            transaction_id,
            &revision,
        )
        .await?;
    } else if !partial {
        let delete: &'static str = match source {
            SourceKind::Equipment => return Err(DurabilityError::InvalidStoredState.into()),
            SourceKind::Main => {
                "DELETE FROM game_item_container_entries \
                  WHERE item_instance_id = encode($1,'hex')::uuid"
            }
            SourceKind::Nested { .. } | SourceKind::CustodyNested { .. } => REMOVE_NESTED_LOCATION,
            SourceKind::Inbox => "SELECT game_depot_search_inbox_remove(encode($1,'hex')::uuid)",
            SourceKind::Corpse if nested_parent.is_some() => REMOVE_NESTED_LOCATION,
            SourceKind::Corpse => REMOVE_CORPSE_ENTRY,
            SourceKind::Depot => {
                "DELETE FROM game_item_character_depot_locations WHERE item_instance_id = encode($1,'hex')::uuid"
            }
            SourceKind::Ground => REMOVE_GROUND_LOCATION,
        };
        sqlx::query(delete)
            .bind(request.item.as_slice())
            .execute(&mut **tx)
            .await?;
    }
    for line in lines.iter().filter(|line| line.from != KIND_NONE) {
        write_loop_item_successor(tx, line.item, transaction_id, line.after).await?;
    }
    if let Some(fresh_id) = fresh_id.filter(|_| placed) {
        sqlx::query(
            "INSERT INTO game_item_instances (item_instance_id, world_id, definition_family, \
                    definition_production_key, definition_revision_ref, quantity, lifecycle, \
                    minted_transaction_id) \
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, $4, $5, $6, 1, \
                     encode($7,'hex')::uuid)",
        )
        .bind(fresh_id.as_slice())
        .bind(world.as_slice())
        .bind(&definition.family)
        .bind(&definition.production_key)
        .bind(&definition.revision_ref)
        .bind(i64::from(rest))
        .bind(transaction_id.as_slice())
        .execute(&mut **tx)
        .await?;
    }
    if placed {
        match &target {
            Target::Depot { town, box_number } => {
                depot_move::place(tx, placed_item, world, character, *town, *box_number).await?;
            }
            Target::Container {
                kind: KIND_MAIN,
                parent,
                ..
            } => {
                sqlx::query(
                    "INSERT INTO game_item_container_entries (item_instance_id, world_id, \
                            character_id, parent_item_instance_id, placement_ordinal, \
                            placed_transaction_id) \
                     SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                            encode($3,'hex')::uuid, encode($4,'hex')::uuid, \
                            COALESCE(max(placement_ordinal), 0) + 1, encode($5,'hex')::uuid \
                       FROM game_item_container_entries \
                      WHERE parent_item_instance_id = encode($4,'hex')::uuid",
                )
                .bind(placed_item.as_slice())
                .bind(world.as_slice())
                .bind(character.as_bytes().as_slice())
                .bind(parent.as_slice())
                .bind(transaction_id.as_slice())
                .execute(&mut **tx)
                .await?;
            }
            Target::Container { parent, .. } => {
                sqlx::query(
                    "INSERT INTO game_item_nested_entries (item_instance_id, world_id, \
                            parent_item_instance_id, placement_ordinal, placed_transaction_id) \
                     SELECT encode($1,'hex')::uuid, encode($2,'hex')::uuid, \
                            encode($3,'hex')::uuid, COALESCE(max(placement_ordinal), 0) + 1, \
                            encode($4,'hex')::uuid \
                       FROM game_item_nested_entries \
                      WHERE parent_item_instance_id = encode($3,'hex')::uuid",
                )
                .bind(placed_item.as_slice())
                .bind(world.as_slice())
                .bind(parent.as_slice())
                .bind(transaction_id.as_slice())
                .execute(&mut **tx)
                .await?;
            }
            Target::Ground(ground) => {
                write_loop_ground(
                    tx,
                    ground_authority
                        .as_ref()
                        .ok_or(DurabilityError::InvalidStoredState)?,
                    placed_item,
                    ground,
                )
                .await?;
            }
        }
    }
    if matches!(scope, RuntimeScopeRefV1::Channel { .. })
        && definition.production_key == first_move_decay::MIMAR_CRYSTAL_KEY
        && matches!(source, SourceKind::Ground | SourceKind::Corpse)
        && quantity == 1
        && !partial
        && topup == 0
        && placed
        && let Target::Container { parent, .. } = &target
        && (house.is_none()
            || matches!(loop_owner(tx, *parent).await?,
                Some((owner, depth)) if owner == *character.as_bytes() && depth >= 0))
    {
        first_move_decay::arm_pickup(
            tx,
            transaction_id,
            request.item,
            first_move_decay::PickupReceipt::Loop,
        )
        .await?;
    }
    // Every loop custody path, including inbox retrieval and the specialised
    // ground writers, converges here.  Decide once from the fresh receipt;
    // drops retain the historical Collect exclusion.
    super::quest_state::collect_outcome::decide(
        tx,
        fence,
        command,
        super::quest_state::collect_outcome::CollectReceipt::LoopMove(operation),
    )
    .await?;
    // Run the deferred proofs inside the attempt, so a violation is a refusal, not a commit error.
    // A quick-loot or depot-search batch proves each exact line before the next child may top
    // it up. Its terminal parent receipt and all other deferred guards still run at batch commit.
    sqlx::query(
        if (batch.is_some() && corpse_split.is_none()) || search.is_some() {
            "SET CONSTRAINTS game_item_loop_line_proven IMMEDIATE"
        } else {
            "SET CONSTRAINTS ALL IMMEDIATE"
        },
    )
    .execute(&mut **tx)
    .await?;
    let ground_fluid = if let LoopDestination::Ground(destination) = &request.destination
        && request.pickup_cell.as_ref() != Some(&destination.spatial_position)
        && quantity == 1
    {
        sqlx::query_scalar::<_, i16>(
            "SELECT fluid_subtype FROM game_item_fluid_states WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(request.item.as_slice())
        .fetch_optional(&mut **tx)
        .await?
        .and_then(|subtype| u8::try_from(subtype).ok())
        .map(|subtype| (definition.production_key, subtype))
    } else {
        None
    };
    Ok(LoopMoveReceipt {
        transaction_id,
        event_id,
        operation,
        replayed: false,
        floor_effect: None,
        teleport_landing,
        ground_fluid,
    })
}

const REMOVE_GROUND_LOCATION: &str =
    "DELETE FROM game_item_ground_locations WHERE item_instance_id = encode($1,'hex')::uuid";
const REMOVE_NESTED_LOCATION: &str =
    "DELETE FROM game_item_nested_entries WHERE item_instance_id = encode($1,'hex')::uuid";
const REMOVE_CORPSE_ENTRY: &str = "DELETE FROM game_item_corpse_container_entries WHERE item_instance_id = encode($1,'hex')::uuid";

async fn write_loop_item_successor(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
    transaction: [u8; 16],
    quantity: u32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE game_item_instances SET quantity = $1, lifecycle = $2,
         last_transaction_id = encode($3,'hex')::uuid
         WHERE item_instance_id = encode($4,'hex')::uuid",
    )
    .bind(i64::from(quantity))
    .bind(if quantity == 0 { 2_i16 } else { 1_i16 })
    .bind(transaction.as_slice())
    .bind(item.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn write_loop_ground(
    tx: &mut Transaction<'_, Postgres>,
    authority: &super::spell_item_transaction::SpellItemScopeAuthority,
    item: [u8; 16],
    ground: &GroundPlacement,
) -> Result<(), sqlx::Error> {
    let scope = authority.runtime_scope();
    let (kind, channel, instance) = ground_scope_columns(scope);
    sqlx::query(
        "INSERT INTO game_item_ground_locations (item_instance_id, world_id,
                 channel_id, runtime_scope_ownership_generation, spatial_position,
                 corpse_ref, map_revision, content_revision,
                 native_room_placement_context, scope_kind, instance_id)
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid,
                 encode($3,'hex')::uuid, $4::text::numeric(20,0), $5, $6, $7, $8, $9,
                 $10, encode($11,'hex')::uuid)",
    )
    .bind(item.as_slice())
    .bind(scope.world_id().as_bytes().as_slice())
    .bind(channel.map(|id| id.to_vec()))
    .bind(authority.generation().to_string())
    .bind(&ground.spatial_position)
    .bind(&ground.corpse_ref)
    .bind(&ground.map_revision)
    .bind(&ground.content_revision)
    .bind(&ground.native_room_placement_context)
    .bind(kind)
    .bind(instance.map(|id| id.to_vec()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn main_target<C: ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    content: &C,
    slot: &InventoryItem,
) -> LoopResult<Target> {
    let Some(capacity) = content
        .loop_facts(&slot.definition)
        .and_then(|facts| facts.container_capacity)
    else {
        return refuse(LoopMoveRefusal::NotSupported);
    };
    Ok(Target::Container {
        kind: KIND_MAIN,
        parent: slot.item_instance_id,
        parent_depth: 0,
        capacity: capacity.min(GAMEITEM01_CONTAINER_ENTRIES_MAX),
        entries: load_entries(tx, slot.item_instance_id).await?,
    })
}

/// Share map-source admission with the MINT owner before reserving an origin.
/// Current generation facts must still match the complete requested definition facts.
pub fn plan_map_item_loop_mint(
    mint: &super::map_item_mint::MapItemMintRequest,
    current_facts: Option<&ItemDefinitionFacts>,
) -> std::result::Result<(), LoopMoveRefusal> {
    if current_facts != Some(&mint.item)
        || super::map_item_mint::plan_map_item_mint_request(mint, false).is_err()
    {
        return Err(LoopMoveRefusal::NotSupported);
    }
    Ok(())
}

#[cfg(feature = "test-support")]
tokio::task_local! {
    pub static LOSE_GROUND_RELOCATION_ACK: std::cell::Cell<bool>;
}

impl DurabilityRoot {
    /// MAP-PICKUP-1: read-only destination/weight admission before reserving a MINT.
    /// Reuses the live loop's planner; the move rechecks everything under its own fence.
    #[allow(
        clippy::too_many_arguments,
        reason = "check Ground with the caller's scope lane"
    )]
    pub async fn preflight_map_item_loop_pickup<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        content: &C,
        mint: &super::map_item_mint::MapItemMintRequest,
        destination: &LoopDestination,
    ) -> std::result::Result<std::result::Result<(), LoopMoveRefusal>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let fence = *fence;
        let mut context = (permit, content, mint, destination);
        self.issue_semantic_pass_in_turn().await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (permit, content, mint, destination) = *context;
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let checked: LoopResult<()> = async {
                        assert_current_equipment_in_transaction(
                            &mut tx,
                            &record,
                            &node,
                            &fence,
                            Some(mint.command),
                            content.loop_content_digest(),
                        )
                        .await?;
                        let world = fence.runtime_scope.world_id();
                        let facts = if matches!(destination, LoopDestination::Ground(_)) {
                            content.loop_ground_facts(&mint.item.definition)
                        } else {
                            content.loop_facts(&mint.item.definition)
                        };
                        if let Err(reason) = plan_map_item_loop_mint(mint, facts.as_ref()) {
                            return refuse(reason);
                        }
                        let planned = plan_loop_destination(
                            &mut tx,
                            content,
                            LoopPlan {
                                character: fence.character_id,
                                world: *world.as_bytes(),
                                item: None,
                                definition: &mint.item.definition,
                                facts: &mint.item,
                                quantity: mint.quantity,
                                count: mint.quantity,
                                partial: false,
                                source: SourceKind::Ground,
                                height: 0,
                                size: 1,
                                destination,
                            },
                            None,
                            None,
                        )
                        .await?;
                        if let Target::Ground(ground) = planned.target {
                            let authority = super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                                &mut tx, permit, &record, &node, fence.runtime_scope,
                                fence.scope_ownership_generation.get(),
                            ).await.map_err(|error| ground_error(GroundCellAdmissionError::Source(error)))?;
                            check_ground_cell_root_insert_or_keep(
                                &mut tx, &authority, &ground, None, false,
                            ).await.map_err(ground_error)?;
                        }
                        Ok(())
                    }
                    .await;
                    // Even a successful preflight commits no reservation or custody state.
                    match checked {
                        Ok(()) => Ok(Ok(())),
                        Err(error) => loop_error(error).map(Err),
                    }
                })
            })
            .await
    }

    /// ITEM-LOOP-1: one move, merge, split, drop or pickup of `request` under the current item
    /// fence of `command` in one semantic transaction. `Ok(Err(_))` is a refusal that wrote
    /// nothing; `Err(_)` leaves the outcome to [`Self::read_item_loop_move_receipt`].
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_item_loop_move<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        self.commit_loop_with_depot(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            None,
            &[],
            None,
            None,
        )
        .await
    }

    /// CONTAINER-MANUAL-SORT-1 (capability 510): [`Self::commit_item_loop_move`], then, in the
    /// same transaction, the entry it placed in the carried destination container takes `slot`
    /// of its view order (`container_sort::place_at_slot`). The slot is part of the receipt
    /// intent, so a replay with another slot is rejected.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_item_loop_move_to_slot<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        slot: u32,
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        self.commit_loop_with_depot(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            Some(slot),
            &[],
            None,
            None,
        )
        .await
    }

    /// Commit a reserved map source and its Ground move together under the same item fence.
    #[allow(
        clippy::too_many_arguments,
        reason = "compose the fenced map MINT and Ground move"
    )]
    pub async fn commit_map_item_loop_drop<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        content: &C,
        candidate: &mut MapItemMintCandidate,
        request: LoopMoveRequest,
        slot: Option<u32>,
        hops: &[Vec<u8>],
        current: &GroundMoveCommitCheck<'_>,
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, MapItemLoopDropError> {
        if !matches!(request.destination, LoopDestination::Ground(_))
            || request.item != *candidate.item_instance_id()
            || request.count.is_some()
            || !request.pickup_cell.as_deref().is_some_and(|cell| {
                super::map_item_mint_audit::position_names_placement(
                    cell,
                    candidate.request().placement_key,
                )
            })
        {
            return Err(MapItemLoopDropError::NotCommitted(
                MapItemMintError::InvalidInput,
            ));
        }
        let not_committed =
            |error: DurabilityError| MapItemLoopDropError::NotCommitted(error.into());
        permit
            .check_scope(fence.runtime_scope)
            .map_err(not_committed)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| not_committed(DurabilityError::Unavailable))?;
        let pass = self
            .charge_map_item_mint_work_units(record.clone(), &mut [&mut *candidate])
            .await
            .map_err(MapItemLoopDropError::NotCommitted)?;
        let command = candidate.request().command;
        let node = node.clone();
        let fence = *fence;
        let mut commit_possible = false;
        let mut context = (
            (permit, content, &*candidate, hops, current),
            &mut commit_possible,
        );
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (inputs, commit_possible) = context;
                    let (permit, content, candidate, hops, current) = *inputs;
                    let mut tx = super::db::begin_type2_transaction(holder, deadline).await?;
                    if let Err(error) = commit_reserved_map_item_mint(
                        &mut tx, permit, &record, &node, &fence, candidate,
                    )
                    .await
                    {
                        return Ok(Err(error));
                    }
                    let moved: LoopResult<LoopMoveReceipt> = async {
                        // Prove the MINT location before the move changes it.
                        sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
                            .execute(&mut **tx)
                            .await?;
                        sqlx::query("SET CONSTRAINTS ALL DEFERRED")
                            .execute(&mut **tx)
                            .await?;
                        let intent = move_intent(fence.character_id, &request, slot, hops, None)?;
                        lock_loop_command(&mut tx, command).await?;
                        if let Some(replay) =
                            committed_loop_move(&mut tx, command, fence.character_id, &intent)
                                .await?
                        {
                            return replay.map_err(LoopError::Refused);
                        }
                        apply_loop_move_with_source_policy(
                            &mut tx,
                            Some(permit),
                            &record,
                            &node,
                            &fence,
                            command,
                            content,
                            &request,
                            &intent,
                            None,
                            None,
                            None,
                            None,
                            false,
                            hops,
                            None,
                            None,
                            None,
                            None,
                        )
                        .await
                    }
                    .await;
                    match moved {
                        Ok(receipt) => {
                            if !receipt.replayed && !current().await {
                                return Ok(Ok(Err(LoopMoveRefusal::Stale)));
                            }
                            // The pass can fail while COMMIT is in flight or while returning
                            // the holder after COMMIT. Only those errors need reconciliation.
                            **commit_possible = true;
                            #[cfg(any(test, feature = "test-support"))]
                            let _ = LOSE_MAP_ITEM_LOOP_DROP_COMMIT.try_with(|armed| {
                                armed.store(true, std::sync::atomic::Ordering::Release);
                            });
                            let committed = tx.commit(deadline).await;
                            if matches!(
                                committed,
                                Err(DurabilityError::CommitRejected
                                    | DurabilityError::CommitTransactionTimeout
                                    | DurabilityError::RootPassDeadlineExceeded)
                            ) {
                                **commit_possible = false;
                            }
                            committed?;
                            Ok(Ok(Ok(receipt)))
                        }
                        // A move refusal rolls back its MINT as well.
                        Err(error) => loop_error(error).map(|reason| Ok(Err(reason))),
                    }
                })
            })
            .await;
        match result {
            Ok(result) => result.map_err(MapItemLoopDropError::NotCommitted),
            Err(error) if commit_possible => Err(MapItemLoopDropError::CommitUncertain(error)),
            Err(error) => Err(not_committed(error)),
        }
    }

    /// Keep a split remainder equipped and detach only a whole source in the destination transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "binds both custody locations and current authority"
    )]
    pub async fn commit_equipped_item_loop_move<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        (equipped_slot, slot): (u8, Option<u32>),
        hops: &[Vec<u8>],
        current: Option<&GroundMoveCommitCheck<'_>>,
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        self.commit_loop_with_source(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            slot,
            hops,
            current,
            None,
            Some(equipped_slot),
            None,
            None,
        )
        .await
    }

    /// Commit a qualified Ground route and its last admissible position in one transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "reuse the fenced item move and slot binding"
    )]
    pub async fn commit_item_loop_teleport<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        slot: Option<u32>,
        hops: &[Vec<u8>],
        current: &GroundMoveCommitCheck<'_>,
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        if !matches!(request.destination, LoopDestination::Ground(_)) {
            return Ok(Err(LoopMoveRefusal::Rejected));
        }
        self.commit_loop_with_depot(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            slot,
            hops,
            Some(current),
            None,
        )
        .await
    }

    /// A carried-to-carried move has no key-33 writes. The Channel owner
    /// rechecks live authority after the transaction has staged its effects.
    pub async fn commit_carried_item_loop_move<C: ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        (fence, command): (&CurrentCharacterItemFence, CommandRef),
        content: &C,
        (request, slot): (LoopMoveRequest, Option<u32>),
        reprove: &(dyn Fn() -> Result<bool, DurabilityError> + Sync),
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        if request.pickup_cell.is_some()
            || matches!(request.destination, LoopDestination::Ground(_))
        {
            return Ok(Err(LoopMoveRefusal::Stale));
        }
        self.commit_loop_with_depot(
            None,
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            slot,
            &[],
            None,
            Some(reprove),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn commit_loop_with_depot<C: ItemLoopContent>(
        &self,
        permit: Option<&SpellLanePermit>,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        depot: Option<DepotMove>,
        house: Option<house::HouseLoopContext>,
        slot: Option<u32>,
        hops: &[Vec<u8>],
        current: Option<&GroundMoveCommitCheck<'_>>,
        reprove: Option<&(dyn Fn() -> Result<bool, DurabilityError> + Sync)>,
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        self.commit_loop_with_source(
            permit, recovery, node, fence, command, content, request, depot, house, slot, hops,
            current, reprove, None, None, None,
        )
        .await
    }

    /// Take one item from an open corpse. The ordinary command-9 receipt is replayable
    /// independently from quick loot, and the original stack stays on the corpse.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_corpse_stack_split<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        item: [u8; 16],
        corpse: [u8; 16],
        cell: [u8; 10],
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        let request = LoopMoveRequest {
            item,
            count: Some(1),
            pickup_cell: None,
            destination: LoopDestination::MainBackpack,
        };
        self.commit_loop_with_source(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            None,
            &[],
            None,
            None,
            None,
            None,
            Some((corpse, cell)),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn commit_loop_with_source<C: ItemLoopContent>(
        &self,
        permit: Option<&SpellLanePermit>,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: LoopMoveRequest,
        depot: Option<DepotMove>,
        house: Option<house::HouseLoopContext>,
        slot: Option<u32>,
        hops: &[Vec<u8>],
        current: Option<&GroundMoveCommitCheck<'_>>,
        reprove: Option<&(dyn Fn() -> Result<bool, DurabilityError> + Sync)>,
        equipped_slot: Option<u8>,
        ground_at: Option<&LoopGround>,
        corpse: Option<([u8; 16], [u8; 10])>,
    ) -> std::result::Result<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError>
    {
        if house.is_none()
            && let Some(permit) = permit
        {
            permit.check_scope(fence.runtime_scope)?;
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let fence = *fence;
        let mut context = (permit, content, hops, current, reprove, ground_at);
        if matches!(
            request.destination,
            LoopDestination::Ground(_) | LoopDestination::Container(_)
        ) {
            // Both destinations check fragile items. The first read parses the embedded quest
            // documents, so it runs here and not inside the pass deadline.
            let _ = oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks();
        }
        self.issue_semantic_pass_in_turn().await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (permit, content, hops, current, reprove, ground_at) = *context;
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    if reprove.is_some() {
                        super::db::bound_periodic_lock_wait(&mut tx).await?;
                    }
                    let attempt: LoopResult<std::result::Result<LoopMoveReceipt, LoopMoveRefusal>> =
                        async {
                            let intent = if let Some((id,cell))=corpse {
                               serde_json::to_vec(&json!({"character":fence.character_id.as_bytes(),"request":request,"corpse":id,"cell":cell})).map_err(|_| DurabilityError::InvalidStoredState)?
                            } else if let Some(context) = house.as_ref() {
                                assert_recovery_fence(&mut tx,&record).await?;
                                if context.fence() != fence || !house::custody_current(&mut tx, &node, context).await? {
                                    return Ok(Err(LoopMoveRefusal::Rejected));
                                }
                                {
                                    let mut intent=json!({"character": fence.character_id.as_bytes(),"request":request,"house":context.house().house_key()});
                                    if let Some(wire) = &context.wire {
                                        intent["command_type"] = json!(
                                            oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                                        );
                                        intent["wire"] = json!(wire);
                                    }
                                    // Absent means legacy20; v2 binds25 without changing old receipt bytes.
                                    if context.capacity_limit()>GAMEITEM01_CONTAINER_ENTRIES_MAX {
                                        intent["capacity_limit"]=json!(context.capacity_limit());
                                    }
                                    // Capability 510; absent keeps the earlier receipt bytes.
                                    if let Some(slot) = slot {
                                        intent["slot"]=json!(slot);
                                    }
                                    if let Some(from) = equipped_slot {
                                        intent["equipped_slot"] = json!(from);
                                    }
                                    serde_json::to_vec(&intent)
                                }
                                    .map_err(|_| DurabilityError::InvalidStoredState)?
                            } else { match depot {
                                Some(access) => {
                                    let mut intent=json!({"character": fence.character_id.as_bytes(), "request": request, "depot": access});
                                    if let Some(slot) = slot {
                                        intent["slot"]=json!(slot);
                                    }
                                    serde_json::to_vec(&intent).map_err(|_| DurabilityError::InvalidStoredState)?
                                }
                                None => move_intent(fence.character_id, &request, slot, hops, equipped_slot)?,
                            }};
                            lock_loop_command(&mut tx, command).await?;
                            if let Some(replay) =
                                committed_loop_move_in_scope(&mut tx, command, fence.character_id, &intent, house.as_ref())
                                    .await?
                            {
                                return Ok(replay);
                            }
                            let receipt = apply_loop_move_with_source_policy(
                                &mut tx, permit, &record, &node, &fence, command, content,
                                &request, &intent, depot, corpse.map(|(id,cell)|MoveBatch::CorpseSplit{id,cell}), None, house.as_ref(), false, hops, equipped_slot, None, None, ground_at,
                            )
                            .await?;
                            if let Some((slot, access)) = slot.zip(depot) {
                                if access.deposit {
                                    container_sort::place_at_depot_slot(
                                        &mut tx, &fence, command, content.loop_content_digest(),
                                        access.town, access.box_number, receipt.transaction_id, slot,
                                    )
                                    .await?;
                                }
                            } else if let Some(slot) = slot {
                                let parent = match request.destination {
                                    LoopDestination::Container(parent) => Some(parent),
                                    LoopDestination::MainBackpack => load_slot(&mut tx, fence.character_id)
                                        .await?
                                        .map(|backpack| backpack.item_instance_id),
                                    LoopDestination::Ground(_) => None,
                                };
                                if let Some(parent) = parent {
                                    container_sort::place_at_slot(
                                        &mut tx, &fence, command, content.loop_content_digest(),
                                        parent, receipt.transaction_id, slot,
                                    )
                                    .await?;
                                }
                            }
                            Ok(Ok(receipt))
                        }
                        .await;
                    match attempt {
                        Ok(Ok(receipt)) => {
                            if !receipt.replayed && let Some(current) = current && !current().await {
                                return Ok(Err(LoopMoveRefusal::Stale));
                            }
                            if !receipt.replayed && let Some(reprove) = reprove && !reprove()? {
                                return Ok(Err(LoopMoveRefusal::Stale));
                            }
                            match super::db::commit_semantic_transaction(tx, deadline).await {
                                #[cfg(feature = "test-support")]
                                Ok(()) if current.is_some()
                                    && LOSE_GROUND_RELOCATION_ACK.try_with(|armed| armed.replace(false)) == Ok(true) =>
                                {
                                    Err(DurabilityError::CommitOutcomeUnknown)
                                }
                                Ok(()) => Ok(Ok(receipt)),
                                // A replay can already be durable when this transaction rolls back.
                                Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout)
                                    if house.is_some() && !receipt.replayed =>
                                {
                                    Ok(Err(LoopMoveRefusal::Rejected))
                                }
                                Err(error) => Err(error),
                            }
                        }
                        // Dropping the transaction rolls it back: a refusal writes nothing.
                        Ok(Err(refusal)) => Ok(Err(refusal)),
                        // These statement failures abort before COMMIT. Preserve
                        // them so the command can rerun its live proof on retry.
                        Err(LoopError::Database(error))
                            if reprove.is_some()
                                && matches!(
                                    super::SqlxFailureClass::classify(&error),
                                    super::SqlxFailureClass::RetryableStatement
                                ) => Err(error.into()),
                        Err(error) => loop_error(error).map(Err),
                    }
                })
            })
            .await
    }

    /// Resolve an uncertain ordinary or elemental-arrival move against its exact request.
    /// The command lock waits out an in-flight writer before absence is returned. This
    /// historical read needs the current recovery seal, but no live item or old session
    /// authority: a successful arrival has already retired its input corpse.
    pub async fn reconcile_item_loop_move(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        command: CommandRef,
        request: LoopMoveRequest,
    ) -> Result<Option<Result<LoopMoveReceipt, LoopMoveRefusal>>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    let read: LoopResult<_> = async {
                        let intent = intent_bytes(character_id, &request)?;
                        lock_loop_command(&mut tx, command).await?;
                        committed_loop_move(&mut tx, command, character_id, &intent).await
                    }
                    .await;
                    match read {
                        Ok(replay) => {
                            super::db::commit_semantic_read(tx, deadline).await?;
                            Ok(replay)
                        }
                        Err(error) => loop_error(error).map(|refusal| Some(Err(refusal))),
                    }
                })
            })
            .await
    }

    /// ITEM-LOOP-1 replay first: the loop receipt of `command`, read by its CommandRef alone.
    pub async fn read_item_loop_move_receipt(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        command: CommandRef,
    ) -> std::result::Result<LoopMoveReplay, DurabilityError> {
        match self
            .read_item_loop_move_receipt_with_corpse(recovery, character_id, command)
            .await
            .checkout_outcome()
        {
            super::CheckoutOutcome::Acquired((replay, ..)) => Ok(replay),
            super::CheckoutOutcome::Busy(busy) => Err(DurabilityError::HolderBusy(busy)),
            super::CheckoutOutcome::Failed(error) => Err(error),
        }
    }

    /// A committed move can also identify the materialized corpse whose current
    /// custody its owner must publish before acknowledging a retry. A capture's
    /// MINT receipt also belongs to command 9; its exact source claim lets the
    /// map owner finish publishing an uncertain pickup.
    pub async fn read_item_loop_move_receipt_with_corpse(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        command: CommandRef,
    ) -> super::CheckoutResult<(LoopMoveReplay, Option<[u8; 16]>, Option<String>, bool)> {
        let Ok(record) = recovery.record_for(self) else {
            return super::CheckoutResult::from_outcome(super::CheckoutOutcome::Failed(
                DurabilityError::Unavailable,
            ));
        };
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            super::CheckoutOutcome::Acquired(pass) => pass,
            super::CheckoutOutcome::Busy(busy) => {
                return super::CheckoutResult::from_outcome(super::CheckoutOutcome::Busy(busy));
            }
            super::CheckoutOutcome::Failed(error) => {
                return super::CheckoutResult::from_outcome(super::CheckoutOutcome::Failed(error));
            }
        };
        super::CheckoutResult::classify(pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    // Both pickup and ordinary movement hold the command lock through COMMIT.
                    lock_loop_command(&mut tx, command).await?;
                    let row = sqlx::query(
                        "SELECT r.character_id::text,
                            (EXISTS(SELECT 1 FROM game_parchment_removals p
                                    WHERE p.move_transaction_id=r.transaction_id AND p.reset_at>statement_timestamp())
                            ) AS map_trigger,
                            CASE WHEN r.scope_kind=2
                                THEN convert_from(r.intent, 'UTF8')::jsonb ? 'house'
                                ELSE false
                            END AS named_house, (
                            SELECT l.item_instance_id::text
                              FROM game_item_loop_move_lines l
                              JOIN game_item_instances i USING(item_instance_id)
                              JOIN game_item_mint_receipts m ON m.item_instance_id=i.item_instance_id
                                AND m.transaction_id=i.minted_transaction_id
                             WHERE l.transaction_id=r.transaction_id AND l.created_xact_id=r.created_xact_id
                               AND (l.from_kind=3 OR l.to_kind=3)
                               AND l.quantity_before=1 AND l.quantity_after=1
                               AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
                               AND m.materialized_at IS NOT NULL
                             ORDER BY l.line_ordinal LIMIT 1
                        ) AS corpse_item_instance_id
                          FROM game_item_loop_move_receipts r
                         WHERE r.quick_loot_ordinal=0 AND r.game_session_id=encode($1,'hex')::uuid
                           AND r.command_id=$2::text::numeric(20,0)",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .fetch_optional(&mut *tx)
                    .await?;
                    // An exact mail withdrawal uses the existing custody batch receipt. Its
                    // version-zero discriminator separates it from Store item UUIDs even
                    // after the client loses the original Inbox handle during reconnect.
                    let row = match row {
                        Some(row) => Some(row),
                        None => sqlx::query(
                            "SELECT character_id::text, false AS named_house, false AS map_trigger, NULL::text AS corpse_item_instance_id
                               FROM game_depot_search_retrieve_receipts
                              WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                                AND found AND retrieved>0 AND CASE WHEN octet_length(request)=16
                                     THEN get_byte(request,6)<16 ELSE FALSE END",
                        )
                        .bind(command.game_session_id().as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .fetch_optional(&mut *tx)
                        .await?,
                    };
                    let captures: Vec<(sqlx::types::Uuid, String)> = sqlx::query_as(
                        "SELECT character_id, claim_production_key FROM game_reward_claim_mint_receipts
                          WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
                            AND claim_production_key LIKE 'oteryn:capture-pickup/%'",
                    )
                    .bind(command.game_session_id().as_bytes().as_slice())
                    .bind(command.command_id().get().to_string())
                    .fetch_all(&mut *tx)
                    .await?;
                    let replay = match (row, captures.as_slice()) {
                        (None, []) => (LoopMoveReplay::Absent, None, None, false),
                        (None, [(owner, claim)]) => {
                            if owner.as_bytes() == character_id.as_bytes() {
                                (LoopMoveReplay::Moved, None, Some(claim.clone()), false)
                            } else {
                                (LoopMoveReplay::Conflicting, None, None, false)
                            }
                        }
                        (Some(row), []) => {
                            if !row.try_get::<bool, _>("named_house")?
                                && uuid_text(row.try_get("character_id")?)? == *character_id.as_bytes()
                            {
                                let corpse = row.try_get::<Option<String>, _>("corpse_item_instance_id")?;
                                (LoopMoveReplay::Moved, corpse.as_deref().map(uuid_text).transpose()?, None, row.try_get("map_trigger")?)
                            } else {
                                (LoopMoveReplay::Conflicting, None, None, false)
                            }
                        }
                        _ => (LoopMoveReplay::Conflicting, None, None, false),
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(replay)
                })
            })
            .await)
    }

    /// `container` with its parent and its direct contents (newest first) when it is in
    /// `character_id`'s carried tree, the main backpack included; `None` otherwise.
    /// One snapshot holds the ownership and the entries together, so a transfer that commits
    /// meanwhile cannot mix the old owner with the new contents.
    pub async fn read_item_loop_container(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        container: [u8; 16],
    ) -> std::result::Result<Option<LoopContainer>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                let read: LoopResult<Option<LoopContainer>> = async {
                    let root = sqlx::query(
                        "SELECT character_id FROM game_character_roots \
                          WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1",
                    )
                    .bind(character_id.as_bytes().as_slice())
                    .fetch_optional(&mut **tx)
                    .await?;
                    if root.is_none() {
                        return Ok(None);
                    }
                    let slot = load_slot(tx, character_id).await?;
                    let main = slot.is_some_and(|slot| slot.item_instance_id == container);
                    if !main
                        && !matches!(loop_owner(tx, container).await?,
                        Some((owner, depth)) if owner == *character_id.as_bytes()
                            && (0..=ITEM_LOOP_DEPTH_MAX).contains(&depth))
                    {
                        return Ok(None);
                    }
                    let Some(row) = sqlx::query(
                        "SELECT i.definition_family, i.definition_production_key, \
                                i.definition_revision_ref, i.quantity, \
                                COALESCE(n.parent_item_instance_id, \
                                         e.parent_item_instance_id)::text AS parent \
                           FROM game_item_instances i \
                           LEFT JOIN game_item_nested_entries n \
                             ON n.item_instance_id = i.item_instance_id \
                           LEFT JOIN game_item_container_entries e \
                             ON e.item_instance_id = i.item_instance_id \
                          WHERE i.item_instance_id = encode($1,'hex')::uuid \
                            AND i.lifecycle = 1",
                    )
                    .bind(container.as_slice())
                    .fetch_optional(&mut **tx)
                    .await?
                    else {
                        return Ok(None);
                    };
                    let entries = if main {
                        load_entries(tx, container).await?
                    } else {
                        load_nested_entries(tx, container).await?
                    };
                    let fluids = super::item_transfer::load_fluids(tx, &entries).await?;
                    Ok(Some(LoopContainer {
                        container: InventoryItem {
                            item_instance_id: container,
                            definition: definition_of(&row)?,
                            quantity: stored_u32(row.try_get("quantity")?)?,
                        },
                        parent: if main {
                            None
                        } else {
                            optional_uuid(row.try_get("parent")?)?
                        },
                        entries,
                        fluids,
                        capacity_override: None,
                    }))
                }
                .await;
                match read {
                    Ok(read) => Ok(read),
                    Err(LoopError::Durability(error)) => Err(error),
                    Err(LoopError::Database(error)) => Err(error.into()),
                    Err(LoopError::Refused(_)) => Ok(None),
                }
            })
        })
        .await
    }

    /// Historical root hint for a bounded external container path. The view
    /// reader must prove this exact root and placement again.
    pub async fn read_item_loop_ground_container_root(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        container: [u8; 16],
    ) -> std::result::Result<Option<[u8; 16]>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let world = fence.runtime_scope.world_id();
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                Ok(ground_container_path(tx, world, container)
                    .await?
                    .and_then(|path| path.last().copied()))
            })
        })
        .await
    }

    /// Container below a proven Ground root at the exact owner-observed placement. This
    /// is view data only: the caller checks the current session and reach again after
    /// it, and a subsequent text write must reacquire every custody fence.
    /// Ancestry is bounded. One snapshot shows custody and contents together, so the
    /// look takes no lock and needs no write connection.
    /// Houses and corpse/reward roots remain unavailable.
    pub async fn read_item_loop_ground_container(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        container: [u8; 16],
        root: [u8; 16],
        ground: LoopGround,
    ) -> std::result::Result<Option<LoopContainer>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let world = fence.runtime_scope.world_id();
        let (scope_kind, channel, instance) = ground_scope_columns(fence.runtime_scope);
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                let Some(path) = ground_container_path(tx, world, container).await? else {
                    return Ok(None);
                };
                if path.last() != Some(&root) {
                    return Ok(None);
                }
                let row = sqlx::query(
                    "SELECT target.definition_family, target.definition_production_key, \
                            target.definition_revision_ref, target.quantity \
                       FROM game_item_instances i JOIN game_item_ground_locations g \
                         USING (item_instance_id, world_id) \
                       JOIN game_item_instances target ON target.item_instance_id=encode($9,'hex')::uuid \
                      WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 \
                        AND i.world_id=encode($2,'hex')::uuid AND g.scope_kind=$10 AND g.channel_id IS NOT DISTINCT FROM encode($3,'hex')::uuid AND g.instance_id IS NOT DISTINCT FROM encode($11,'hex')::uuid \
                        AND (g.runtime_scope_ownership_generation=$4::text::numeric(20,0) \
                             OR game_dragged_rat_ground_current(i.item_instance_id,g.world_id,g.channel_id,$4::text::numeric,g.stack_ordinal)) \
                        AND (g.spatial_position,g.map_revision,g.content_revision,g.native_room_placement_context) \
                            = ($5,$6,$7,$8) \
                        AND (game_item_loop_drop_ref(g.corpse_ref) \
                             OR game_monster_item_push_ground_current(i.item_instance_id) OR game_item_loop_map_mint_source(i.item_instance_id) OR game_item_action_ground_source(i.item_instance_id) OR game_item_map_harvest_source(i.item_instance_id) OR game_item_quest_floor_reward_source(i.item_instance_id))",
                )
                .bind(root.as_slice()).bind(world.as_bytes().as_slice())
                .bind(channel.map(|id| id.to_vec())).bind(fence.scope_ownership_generation.get().to_string())
                .bind(&ground.spatial_position).bind(&ground.map_revision)
                .bind(&ground.content_revision).bind(&ground.placement_context).bind(container.as_slice())
                .bind(scope_kind).bind(instance.map(|id| id.to_vec()))
                .fetch_optional(&mut **tx).await?;
                let read = match row {
                    None => None,
                    Some(row) => {
                        let entries = match load_nested_entries(tx, container).await {
                            Ok(entries) => entries,
                            Err(LoopError::Durability(error)) => return Err(error),
                            Err(LoopError::Database(error)) => return Err(error.into()),
                            Err(LoopError::Refused(_)) => return Err(DurabilityError::InvalidStoredState),
                        };
                        let fluids = super::item_transfer::load_fluids(tx, &entries).await?;
                        Some(LoopContainer {
                            container: InventoryItem {
                                item_instance_id: container,
                                definition: definition_of(&row).map_err(|_| DurabilityError::InvalidStoredState)?,
                                quantity: stored_u32(row.try_get("quantity")?).map_err(|_| DurabilityError::InvalidStoredState)?,
                            },
                            parent: path.get(1).copied(),
                            entries,
                            fluids,
                            capacity_override: None,
                        })
                    }
                };
                Ok(read)
            })
        }).await
    }

    /// Live loop drops and unchanged map-MINT Ground rows of the Channel, for the map
    /// overlay of the Channel.
    pub async fn read_item_loop_ground(
        &self,
        world: WorldId,
        channel: ChannelId,
    ) -> std::result::Result<Vec<LoopGroundItem>, DurabilityError> {
        self.read_item_loop_ground_for_scope(RuntimeScopeRefV1::channel(world, channel))
            .await
    }

    /// Complete Ground read of one exact runtime namespace.
    /// M49 also projects source-minted permanent Energy fields (Item2126);
    /// their native definition has no expiry or decay schedule. Private Instance
    /// rows cannot enter the origin Channel's overlay or pickup catalogue.
    pub async fn read_item_loop_ground_for_scope(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> std::result::Result<Vec<LoopGroundItem>, DurabilityError> {
        self.read_item_loop_ground_for_scope_inner(scope, GroundRows::Settled)
            .await
    }

    /// [`Self::read_item_loop_ground_for_scope`] for a picture: on a read connection. It takes
    /// no lock and decides no write.
    pub async fn observe_item_loop_ground_for_scope(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> std::result::Result<Vec<LoopGroundItem>, DurabilityError> {
        self.read_item_loop_ground_for_scope_inner(scope, GroundRows::Observed)
            .await
    }

    /// Every definition that lies on each cell of `scope`, whatever its source or lifecycle is:
    /// what a step onto the cell could meet. On a read connection; it decides no write.
    pub async fn observe_step_ground(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> std::result::Result<Vec<(Vec<u8>, TypedDefinitionRef)>, DurabilityError> {
        let world = scope.world_id();
        let (scope_kind, channel, instance) = ground_scope_columns(scope);
        self.run_read_in_turn(true, &mut (), move |holder, deadline, _| {
            Box::pin(async move {
                let mut tx = super::db::begin_observation_transaction(holder, deadline).await?;
                let bound = super::item_mint::PERMANENT_REMAINS_MAX
                    + ITEM_LOOP_CHANNEL_DROPS_MAX
                    + super::field_removal::CHANNEL_FIELDS_MAX
                    + super::item_mint::COMBAT01_CORPSES_PER_SCOPE_MAX
                    + super::item_mint::KOSHEI_REMAINS_HEADROOM;
                let rows = sqlx::query(
                    "SELECT DISTINCT g.spatial_position, i.definition_family, \
                            i.definition_production_key, i.definition_revision_ref \
                       FROM game_item_ground_locations g \
                       JOIN game_item_instances i USING (item_instance_id, world_id) \
                      WHERE g.world_id = encode($1,'hex')::uuid AND g.scope_kind = $4 \
                        AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid \
                        AND g.instance_id IS NOT DISTINCT FROM encode($5,'hex')::uuid \
                      LIMIT $3",
                )
                .bind(world.as_bytes().as_slice())
                .bind(channel.map(|id| id.to_vec()))
                .bind(bound + 1)
                .bind(scope_kind)
                .bind(instance.map(|id| id.to_vec()))
                .map(|row| -> Result<_, DurabilityError> {
                    Ok((
                        row.try_get("spatial_position")?,
                        TypedDefinitionRef {
                            family: row.try_get("definition_family")?,
                            production_key: row.try_get("definition_production_key")?,
                            revision_ref: row.try_get("definition_revision_ref")?,
                        },
                    ))
                })
                .fetch_all(&mut *tx)
                .await?;
                let items = rows.into_iter().collect::<Result<Vec<_>, _>>()?;
                if i64::try_from(items.len()).map_or(true, |count| count > bound) {
                    return Err(DurabilityError::InvalidStoredState);
                }
                super::db::commit_semantic_read(tx, deadline).await?;
                Ok(items)
            })
        })
        .await
    }

    /// Read receipt-backed custody after a sculpture transaction has resolved.
    pub async fn read_item_loop_ground_after_sculpture(
        &self,
        scope: RuntimeScopeRefV1,
    ) -> std::result::Result<Vec<LoopGroundItem>, DurabilityError> {
        self.read_item_loop_ground_for_scope_inner(scope, GroundRows::AfterSculpture)
            .await
    }

    async fn read_item_loop_ground_for_scope_inner(
        &self,
        scope: RuntimeScopeRefV1,
        read: GroundRows,
    ) -> std::result::Result<Vec<LoopGroundItem>, DurabilityError> {
        let world = scope.world_id();
        let (scope_kind, channel, instance) = ground_scope_columns(scope);
        self.run_read_in_turn(read == GroundRows::Observed, &mut (), move |holder, deadline, _| {
                Box::pin(async move {
                    let mut tx = if read == GroundRows::AfterSculpture {
                        let mut tx = super::db::begin_sculpture_observation(holder, deadline)
                            .await?;
                        #[cfg(test)]
                        if let Ok(barrier) = BEFORE_SCULPTURE_LOCK.try_with(std::sync::Arc::clone) {
                            barrier.0.notify_one();
                            barrier.1.notified().await;
                        }
                        super::spell_item_transaction::lock_ground_scope(&mut tx, scope).await?;
                        tx
                    } else {
                        super::db::begin_observation_transaction(holder, deadline).await?
                    };
                    // A committed corpse retains its MINT provenance when
                    // an exact subsequent drop supplies its Ground custody.
                    // The combined cap covers ordinary drops, fields, and all live corpses.
                    // Migration 3332 also reserves room for permanent butterfly remains.
                    let bound = super::item_mint::PERMANENT_REMAINS_MAX + ITEM_LOOP_CHANNEL_DROPS_MAX + super::field_removal::CHANNEL_FIELDS_MAX + super::item_mint::COMBAT01_CORPSES_PER_SCOPE_MAX + super::item_mint::KOSHEI_REMAINS_HEADROOM;
                    let rows = sqlx::query(
                            "SELECT i.item_instance_id::text, i.world_id::text, g.channel_id::text, g.scope_kind, g.instance_id::text, \
                                    i.definition_family, i.definition_production_key, \
                                    i.definition_revision_ref, i.quantity, \
                                    i.minted_transaction_id::text, \
                                    g.runtime_scope_ownership_generation::text, g.spatial_position, \
                                    g.corpse_ref, g.map_revision, g.content_revision, \
                                    g.native_room_placement_context, g.stack_ordinal, cr.item_instance_id IS NOT NULL AS native_corpse, COALESCE(cr.loot_table_family='PlayerDeath',false) AS player_corpse, (sa.transaction_id IS NOT NULL OR game_monster_item_push_ground_current(i.item_instance_id)) AS source_native_ground, game_item_plain_corpse_source(i.item_instance_id) AS source_plain_corpse, \
                                    CASE WHEN ef.transaction_id IS NOT NULL THEN false WHEN fl.expires_at_unix_ms IS NOT NULL OR fc.item_instance_id IS NOT NULL OR (fl.definition_production_key=$6 AND (fl.definition_family,fl.definition_production_key,fl.definition_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref)) THEN COALESCE(fc.blocks_movement,fl.blocks_movement) END AS field_blocks_movement, \
                                    CASE WHEN ef.transaction_id IS NOT NULL THEN false WHEN fl.expires_at_unix_ms IS NOT NULL OR fc.item_instance_id IS NOT NULL OR (fl.definition_production_key=$6 AND (fl.definition_family,fl.definition_production_key,fl.definition_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref)) THEN COALESCE(fc.blocks_projectile,fl.blocks_projectile) END AS field_blocks_projectile \
                               FROM game_item_ground_locations g \
                               JOIN game_item_instances i USING (item_instance_id, world_id) \
                               LEFT JOIN game_item_mint_receipts cr ON cr.item_instance_id=i.item_instance_id AND cr.transaction_id=i.minted_transaction_id \
                                 AND cr.loot_purpose_key='CORPSE_MATERIALIZATION' AND cr.draw_ordinal=0 AND cr.materialized_at IS NOT NULL \
                                 AND i.definition_family='Item' AND i.quantity=1 AND cr.death_world_id=g.world_id \
                                 AND (((cr.death_scope_kind,cr.death_channel_id,cr.death_instance_id) \
                                       IS NOT DISTINCT FROM (g.scope_kind,g.channel_id,g.instance_id) \
                                       AND cr.death_scope_ownership_generation<=g.runtime_scope_ownership_generation) \
                                      OR game_ordinary_corpse_drag_source(i.item_instance_id)) \
                                 AND EXISTS(SELECT 1 FROM game_item_mint_reservations cv \
                                     JOIN game_item_audit_outbox ca ON ca.event_id=cv.event_id AND ca.transaction_id=cv.transaction_id AND ca.item_instance_id=cv.item_instance_id AND ca.envelope=cv.envelope \
                                     WHERE cv.transaction_id=cr.transaction_id AND cv.item_instance_id=cr.item_instance_id AND cv.event_id=cr.event_id AND cv.intent_binding=cr.intent_binding \
                                       AND sha256(cv.envelope)=cr.envelope_sha256 AND ca.envelope_sha256=cr.envelope_sha256 AND ca.occurred_at=cr.occurred_at) \
                               LEFT JOIN game_elemental_energy_field_receipts ef ON ef.item_instance_id=i.item_instance_id AND game_elemental_energy_field_source(i.item_instance_id) \
                               LEFT JOIN game_spell_item_lines fl ON fl.item_instance_id=i.item_instance_id AND fl.transaction_id=i.minted_transaction_id AND fl.operation_kind=1 \
                               LEFT JOIN game_spell_item_receipts sr ON sr.transaction_id=fl.transaction_id AND sr.cause_kind IN(1,2,3,4) \
                                AND sr.world_id=g.world_id AND sr.runtime_scope_kind=g.scope_kind AND sr.ownership_generation=g.runtime_scope_ownership_generation \
                                AND sr.channel_id IS NOT DISTINCT FROM g.channel_id AND sr.instance_id IS NOT DISTINCT FROM g.instance_id \
                                AND fl.world_id=g.world_id AND fl.runtime_scope_kind=g.scope_kind \
                                AND fl.channel_id IS NOT DISTINCT FROM g.channel_id AND fl.instance_id IS NOT DISTINCT FROM g.instance_id \
                                AND fl.created_xact_id=sr.created_xact_id AND sr.binding=sha256(sr.intent) \
                               LEFT JOIN game_spell_item_audit_outbox sa ON sa.transaction_id=sr.transaction_id \
                                AND sa.event_id=sr.event_id AND sa.envelope=sr.intent AND sa.envelope_sha256=sr.binding AND sa.created_xact_id=sr.created_xact_id \
                               LEFT JOIN game_spell_field_temporal_schedules fc ON fc.item_instance_id=i.item_instance_id AND fc.source_transaction_id=fl.transaction_id AND fc.source_ordinal=fl.ordinal \
                                 AND cr.item_instance_id IS NULL AND fc.content_digest=fl.content_generation_digest AND (fc.definition_family,fc.definition_production_key,fc.definition_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref) \
                              WHERE g.world_id = encode($1,'hex')::uuid \
                                AND g.scope_kind=$4 AND g.channel_id IS NOT DISTINCT FROM encode($2,'hex')::uuid AND g.instance_id IS NOT DISTINCT FROM encode($5,'hex')::uuid AND i.lifecycle = 1 \
                                AND (ef.transaction_id IS NOT NULL OR cr.item_instance_id IS NOT NULL OR game_item_loop_drop_ref(g.corpse_ref) \
                                     OR game_monster_item_push_ground_current(i.item_instance_id) OR game_item_loop_map_mint_source(i.item_instance_id) OR game_item_action_ground_source(i.item_instance_id) OR game_item_map_harvest_source(i.item_instance_id) OR game_item_quest_floor_reward_source(i.item_instance_id) OR game_item_plain_corpse_source(i.item_instance_id) \
                                     OR sa.transaction_id IS NOT NULL \
                                     OR (fl.transaction_id IS NOT NULL AND (fl.expires_at_unix_ms IS NOT NULL OR fc.item_instance_id IS NOT NULL OR (fl.definition_production_key=$6 AND (fl.definition_family,fl.definition_production_key,fl.definition_revision)=(i.definition_family,i.definition_production_key,i.definition_revision_ref))))) \
                              ORDER BY g.stack_ordinal, i.item_instance_id \
                              LIMIT ($3 + (SELECT count(*) FROM game_item_ground_locations player
                                  JOIN game_item_mint_receipts receipt USING(item_instance_id)
                                  WHERE (player.world_id,player.scope_kind,player.channel_id,player.instance_id)
                                    IS NOT DISTINCT FROM (encode($1,'hex')::uuid,$4,encode($2,'hex')::uuid,encode($5,'hex')::uuid)
                                    AND receipt.loot_table_family='PlayerDeath' AND receipt.loot_purpose_key='CORPSE_MATERIALIZATION'))",
                        )
                        .bind(world.as_bytes().as_slice())
                        .bind(channel.map(|id| id.to_vec()))
                        .bind(bound + 1)
                        .bind(scope_kind).bind(instance.map(|id| id.to_vec()))
                        .bind(crate::durability::item_imbuement::CRAFT_ITEMS.soil)
                        // Decode before collecting: retaining every raw PgRow also retains its
                        // WP3 wire and column-offset reservations until the root budget is full.
                        .map(|row| -> Result<_, DurabilityError> {
                            let invalid = |_| DurabilityError::InvalidStoredState;
                            let stack_ordinal = row
                                .try_get::<Option<i64>, _>("stack_ordinal")?
                                .and_then(|ordinal| u64::try_from(ordinal).ok())
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            let item_instance_id = uuid_text(row.try_get("item_instance_id")?)?;
                            Ok(LoopGroundItem {
                                native_corpse: row.try_get("native_corpse")?,
                                player_corpse: row.try_get("player_corpse")?,
                                source_native_ground: row.try_get("source_native_ground")?,
                                source_plain_corpse: row.try_get("source_plain_corpse")?,
                                field_collision:row.try_get::<Option<bool>,_>("field_blocks_movement")?.zip(row.try_get("field_blocks_projectile")?),
                                stack_ordinal,
                                item: GroundItemInstance {
                                    item_instance_id,
                                    world_id: WorldId::decode(&uuid_text(row.try_get("world_id")?)?)
                                        .map_err(invalid)?,
                                    runtime_scope: decode_ground_scope(&row)?,
                                    definition: TypedDefinitionRef {
                                        family: row.try_get("definition_family")?,
                                        production_key: deployment::ground_key(row.try_get("definition_production_key")?),
                                        revision_ref: row.try_get("definition_revision_ref")?,
                                    },
                                    quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                                    runtime_scope_ownership_generation: row
                                        .try_get::<String, _>("runtime_scope_ownership_generation")?
                                        .parse()
                                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                                    ground: GroundPlacement {
                                        spatial_position: row.try_get("spatial_position")?,
                                        corpse_ref: row.try_get("corpse_ref")?,
                                        map_revision: row.try_get("map_revision")?,
                                        content_revision: row.try_get("content_revision")?,
                                        native_room_placement_context: row
                                            .try_get("native_room_placement_context")?,
                                    },
                                    minted_transaction_id: uuid_text(
                                        row.try_get("minted_transaction_id")?,
                                    )?,
                                },
                            })
                        })
                        .fetch_all(&mut *tx)
                        .await?;
                    let items = rows.into_iter().collect::<Result<Vec<_>, _>>()?;
                    // Player corpses are outside the Channel drop, field and corpse caps.
                    let capped = items.iter().filter(|item| !item.player_corpse).count();
                    if i64::try_from(capped).map_or(true, |count| count > bound) {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(items)
                })
            })
            .await
    }
}

#[cfg(test)]
mod split_capacity_tests {
    use super::super::item_transfer::ItemStackClass;
    use super::*;
    use crate::bestiary_postgres_harness as harness;

    struct Content;
    impl ItemWeightLookup for Content {
        fn generation_digest(&self) -> [u8; 32] {
            [1; 32]
        }
        fn weight_of(&self, _: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
            Ok(1)
        }
    }
    impl ItemLoopContent for Content {
        fn loop_content_digest(&self) -> [u8; 32] {
            [1; 32]
        }
        fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
            Some(ItemDefinitionFacts {
                definition: definition.clone(),
                weight: Some(1),
                stack: if definition.production_key == "fixture:split.coin" {
                    ItemStackClass::Stackable {
                        proven_maximum: Some(100),
                    }
                } else {
                    ItemStackClass::NonStackable
                },
                container_capacity: (definition.production_key == "fixture:split.bag")
                    .then_some(20),
                container_slot_equip_pattern: true,
            })
        }
    }

    #[test]
    fn external_split_planner_counts_one_incoming_leaf_at_tree_limit() -> harness::TestResult {
        let Some(admin) = harness::configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let run = || -> harness::TestResult {
                harness::runtime()?.block_on(async move {
                    let h = harness::Harness::create(admin, "external_split_capacity", true).await?;
                    let world = harness::id(harness::WORLD);
                    let character = CharacterId::from_bytes(harness::id(harness::CHARACTER)).map_err(harness::debug)?;
                    let mut fixture = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *fixture).await?;
                    // Historical inventory: one direct bag and a breadth-first tree with
                    // at most twenty children per bag and depth four, all live and weight one.
                    // The main backpack is excluded from the 500-descendant ceiling:
                    // 500 instances leave room for exactly one incoming leaf.
                    let ids: Vec<String> = sqlx::query_scalar("SELECT uuidv7()::text FROM generate_series(0,500)").fetch_all(&mut *fixture).await?;
                    for item in ids.iter().take(500) {
                        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES($1::uuid,encode($2,'hex')::uuid,'Item','fixture:split.bag','definition-r1',1,1,$1::uuid)")
                            .bind(item).bind(world.as_slice()).execute(&mut *fixture).await?;
                    }
                    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2::uuid,encode($3,'hex')::uuid,$2::uuid)")
                        .bind(character.as_bytes().as_slice()).bind(&ids[0]).bind(world.as_slice()).execute(&mut *fixture).await?;
                    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES($1::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::uuid,1,$1::uuid)")
                        .bind(&ids[1]).bind(world.as_slice()).bind(character.as_bytes().as_slice()).bind(&ids[0]).execute(&mut *fixture).await?;
                    for n in 2..500 {
                        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES($1::uuid,encode($2,'hex')::uuid,$3::uuid,$4,$1::uuid)")
                            .bind(&ids[n]).bind(world.as_slice()).bind(&ids[(n-2)/20+1]).bind(((n-2)%20+1) as i64).execute(&mut *fixture).await?;
                    }
                    fixture.commit().await?;
                    let definition = TypedDefinitionRef { family: "Item".into(), production_key: "fixture:split.coin".into(), revision_ref: "definition-r1".into() };
                    let facts = Content.loop_facts(&definition).ok_or("coin facts")?;
                    let mut tx = h.pool.begin().await?;
                    let result = plan_loop_destination(&mut tx, &Content, LoopPlan {
                        character, world, item: Some(harness::id(240)), definition: &definition, facts: &facts,
                        quantity: 100, count: 10, partial: true,
                        source: SourceKind::CustodyNested { parent: harness::id(241) },
                        height: 0, size: 1, destination: &LoopDestination::MainBackpack,
                    }, None, None).await.map_err(harness::debug)?;
                    assert_eq!(result.rest, 10);
                    let split = plan_loop_destination(&mut tx, &Content, LoopPlan {
                        character, world, item: Some(harness::id(240)), definition: &definition, facts: &facts,
                        quantity: 100, count: 1, partial: true,
                        source: SourceKind::Equipment,
                        height: 0, size: 1, destination: &LoopDestination::MainBackpack,
                    }, None, None).await.map_err(harness::debug)?;
                    assert_eq!(split.rest, 1);
                    tx.rollback().await?;
                    let mut fixture = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *fixture).await?;
                    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES($1::uuid,encode($2,'hex')::uuid,'Item','fixture:split.bag','definition-r1',1,1,$1::uuid)")
                        .bind(&ids[500]).bind(world.as_slice()).execute(&mut *fixture).await?;
                    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES($1::uuid,encode($2,'hex')::uuid,$3::uuid,19,$1::uuid)")
                        .bind(&ids[500]).bind(world.as_slice()).bind(&ids[25]).execute(&mut *fixture).await?;
                    fixture.commit().await?;
                    let mut tx = h.pool.begin().await?;
                    let result = plan_loop_destination(&mut tx, &Content, LoopPlan {
                        character, world, item: Some(harness::id(240)), definition: &definition, facts: &facts,
                        quantity: 100, count: 10, partial: true,
                        source: SourceKind::CustodyNested { parent: harness::id(241) },
                        height: 0, size: 1, destination: &LoopDestination::MainBackpack,
                    }, None, None).await;
                    assert!(matches!(result, Err(LoopError::Refused(LoopMoveRefusal::NoRoom))));
                    let split = plan_loop_destination(&mut tx, &Content, LoopPlan {
                        character, world, item: Some(harness::id(240)), definition: &definition, facts: &facts,
                        quantity: 100, count: 1, partial: true,
                        source: SourceKind::Equipment,
                        height: 0, size: 1, destination: &LoopDestination::MainBackpack,
                    }, None, None).await;
                    assert!(matches!(split, Err(LoopError::Refused(LoopMoveRefusal::NoRoom))));
                    tx.rollback().await?;
                    h.cleanup().await
                })
            };
            run().map_err(|error| error.to_string())
        })?.join().map_err(|_| "split capacity test thread panicked")?.map_err(Into::into)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::durability) struct CustodyItems {
    pub(in crate::durability) pouch: &'static str,
    pub(in crate::durability) exaltation_chest: &'static str,
    pub(in crate::durability) hireling_lamp: &'static str,
    pub(in crate::durability) coins: [&'static str; 3],
    pub(in crate::durability) drawers: [&'static str; 2],
    pub(in crate::durability) rat_stages: [&'static str; 3],
    pub(in crate::durability) converters: [&'static str; 2],
    pub(in crate::durability) flat_crates: [(&'static str, u32); 2],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(in crate::durability) static CUSTODY_ITEMS: std::sync::LazyLock<CustodyItems> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../../../content/items/custody.json"))
            .expect("invalid items/custody.json")
    });

#[test]
fn loads_custody_items() {
    assert!(
        CUSTODY_ITEMS
            .flat_crates
            .iter()
            .all(|&(_, capacity)| capacity > 0)
            && CUSTODY_ITEMS
                .coins
                .iter()
                .all(|key| key.starts_with("oteryn:item."))
    );
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::durability) struct Plants {
    pub(in crate::durability) pot: &'static str,
    pub(in crate::durability) preserve: &'static str,
    pub(in crate::durability) seed: &'static str,
    pub(in crate::durability) ice_seed: &'static str,
    pub(in crate::durability) decay_target: &'static str,
    pub(in crate::durability) ordinary: u16,
    pub(in crate::durability) ice: u16,
    pub(in crate::durability) pot_id: u32,
    pub(in crate::durability) grown: u32,
    pub(in crate::durability) ice_grown: u32,
    pub(in crate::durability) decay_ms: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(in crate::durability) static PLANTS: std::sync::LazyLock<Plants> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/planting-actions.json"
        ))
        .expect("invalid items/planting-actions.json")
    });

#[test]
fn loads_plants() {
    assert!(
        PLANTS.pot == format!("oteryn:item.tibia.i{}", PLANTS.pot_id)
            && PLANTS.decay_target == format!("oteryn:item.tibia.i{}", PLANTS.ice_grown)
            && PLANTS.decay_ms > 0
    );
}
