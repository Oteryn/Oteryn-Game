//! Candidate Character equipment owner on the actual durable ItemInstance custody graph.
//! Helpers participate in the compositor's SAME physical transaction; none commits independently.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
#[path = "character_equipment/activity_read.rs"]
mod activity_read;
#[path = "character_equipment/cast_read.rs"]
mod cast_read;
#[path = "character_equipment/caster_observation.rs"]
mod caster_observation;
#[path = "character_equipment/hotkey.rs"]
mod hotkey;
#[path = "character_equipment/house_read.rs"]
mod house_read;
#[path = "character_equipment/instance_read.rs"]
mod instance_read;
#[path = "character_equipment/swing_read.rs"]
mod swing_read;
pub use cast_read::{CastEquipmentReader, read_cast_equipment_in_transaction};
pub use caster_observation::CasterObservation;
pub use hotkey::HotkeyPress;
pub(crate) use house_read::{
    HouseEquipmentAccess, assert_house_equipment_content, read_house_equipment_in_transaction,
};
pub use swing_read::{SwingInputsRead, TalismanRead};

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::pass_locks::{PassKey, PassKeys};
use super::equipment_policy_abi::{EquipmentPolicyLookup, claims};
use super::item_mint::TypedDefinitionRef;
use super::item_transfer::{CurrentCharacterItemFence, character_item_fence_is_current, scope_of};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::CharacterId;
use crate::foundation::CommandRef;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};

#[derive(Debug)]
pub enum EquipmentError {
    Durability(DurabilityError),
    Database(sqlx::Error),
    Rejected(&'static str),
}
impl From<DurabilityError> for EquipmentError {
    fn from(e: DurabilityError) -> Self {
        Self::Durability(e)
    }
}
impl From<sqlx::Error> for EquipmentError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}
type Result<T> = std::result::Result<T, EquipmentError>;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CombatMode {
    Attack,
    Balanced,
    Defense,
}
impl CombatMode {
    pub fn attack_factor(self) -> f64 {
        match self {
            Self::Attack => 1.0,
            Self::Balanced => 0.75,
            Self::Defense => 0.5,
        }
    }
    fn code(self) -> i16 {
        match self {
            Self::Attack => 1,
            Self::Balanced => 2,
            Self::Defense => 3,
        }
    }
    fn from_code(code: i16) -> Result<Self> {
        match code {
            1 => Ok(Self::Attack),
            2 => Ok(Self::Balanced),
            3 => Ok(Self::Defense),
            _ => Err(EquipmentError::Rejected("stored combat mode")),
        }
    }
}
#[derive(Debug, Clone, Eq)]
pub struct EquippedItem {
    /// Stored forge tier, read under the same item/root locks as equipment custody.
    pub tier: u8,
    pub slot: u8,
    pub item_instance_id: [u8; 16],
    pub definition: super::item_mint::TypedDefinitionRef,
    pub quantity: u32,
    pub state_revision: u64,
    /// Timing bound to this exact committed slot, when read by the equipment owner.
    pub wear: Option<EquipmentWear>,
}

// A timing debit does not change the physical equipment proof used by combat
// and movement. Its independent timed-row revision is checked by the timer owner.
impl PartialEq for EquippedItem {
    fn eq(&self, other: &Self) -> bool {
        self.tier == other.tier
            && self.slot == other.slot
            && self.item_instance_id == other.item_instance_id
            && self.definition == other.definition
            && self.quantity == other.quantity
            && self.state_revision == other.state_revision
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentWear {
    pub placement: [u8; 16],
    pub placement_session: Option<[u8; 16]>,
    placement_age_ms: Option<u64>,
    checkpoint_age_ms: Option<u64>,
    /// No row means the definition's full budget. A row with no budget is spent.
    pub stored_remaining_ms: Option<Option<u64>>,
}

/// Only used to bridge an interrupted publication within the current process.
#[derive(Default)]
pub(super) struct EquipmentPlacementTimes(
    std::collections::VecDeque<([u8; 16], std::time::Instant)>,
);

impl DurabilityRoot {
    /// An exact committed placement from PostgreSQL, or the time of our COMMIT
    /// acknowledgement when PostgreSQL does not retain commit timestamps.
    pub fn equipment_placement_age_ms(&self, wear: EquipmentWear) -> Option<u64> {
        let placement = wear.placement_age_ms.or_else(|| {
            let observations = self.equipment_placements.lock().ok()?;
            let (_, committed) = observations
                .0
                .iter()
                .rev()
                .find(|(id, _)| *id == wear.placement)?;
            u64::try_from(committed.elapsed().as_millis()).ok()
        })?;
        Some(placement.min(wear.checkpoint_age_ms.unwrap_or(placement)))
    }

    /// `transaction` put an item on now.
    pub fn observe_equipment_placement(&self, transaction: [u8; 16]) {
        const RECENT_PLACEMENTS: usize = 1024;
        if let Ok(mut observations) = self.equipment_placements.lock() {
            if observations.0.len() == RECENT_PLACEMENTS {
                observations.0.pop_front();
            }
            observations
                .0
                .push_back((transaction, std::time::Instant::now()));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EquipmentSnapshot {
    pub character: [u8; 16],
    pub content_digest: [u8; 32],
    pub character_revision: u64,
    pub revision: u64,
    pub combat_mode: Option<CombatMode>,
    pub items: Vec<EquippedItem>,
}

/// The owner of a pass that locks only the rows of the Character of `fence`.
fn own_keys(fence: &CurrentCharacterItemFence) -> PassKeys {
    PassKeys::new([PassKey::Character(*fence.character_id.as_bytes())])
}

/// The equipment owner's established depth-first order, shared by ammunition hotkeys.
pub fn select_carried_hotkey_item(
    inventory: &super::item_use::ItemUseInventory,
    definition: &super::item_mint::TypedDefinitionRef,
) -> Option<[u8; 16]> {
    hotkey::first_carried_item(inventory, definition)
}

impl DurabilityRoot {
    /// Exact direct entries of equipped quivers, Extra before Shield, in display order.
    pub async fn read_quiver_ammunition<C: super::item_loop_move::ItemLoopContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        expected: EquipmentSnapshot,
        content: &C,
    ) -> Result<Vec<EquippedItem>> {
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("quiver recovery"))?;
        let node = node.clone();
        let fence = *fence;
        let mut context = content;
        self.issue_owned_pass_in_turn(own_keys(&fence))
            .await?
            .run_with_context(&mut context, move |holder, deadline, content| {
                Box::pin(async move {
                    let content = *content;
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let actual = read_current_equipment_snapshot_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        content.loop_content_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if actual != expected {
                        return Err(DurabilityError::Unavailable);
                    }
                    let world = *fence.runtime_scope.world_id().as_bytes();
                    let entries = read_quiver_entries(&mut tx, &world, &actual, content, true)
                        .await?
                        .entries;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(entries)
                })
            })
            .await
            .map_err(EquipmentError::from)
    }
}

/// What lies in the worn quivers.
#[derive(Debug, Clone, Default)]
pub struct QuiverEntries {
    /// As [`DurabilityRoot::read_quiver_ammunition`] orders them.
    pub entries: Vec<EquippedItem>,
    /// The quiver of each entry and its placement ordinal there.
    pub places: std::collections::BTreeMap<[u8; 16], ([u8; 16], u64)>,
}

async fn read_quiver_entries<C: super::item_loop_move::ItemLoopContent>(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
    equipment: &EquipmentSnapshot,
    content: &C,
    lock: bool,
) -> std::result::Result<QuiverEntries, DurabilityError> {
    let QuiverEntries {
        mut entries,
        mut places,
    } = QuiverEntries::default();
    for slot in [10, 6] {
        let Some(quiver) = equipment
            .items
            .iter()
            .find(|item| item.slot == slot && content.is_quiver(&item.definition))
        else {
            continue;
        };
        let entries_sql = "SELECT COALESCE((SELECT t.tier FROM game_item_tiers t WHERE t.item_instance_id=i.item_instance_id),0)::smallint AS tier,i.item_instance_id::text,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,i.state_revision::text,e.placement_ordinal::text AS place FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 ORDER BY e.placement_ordinal DESC LIMIT 21 FOR UPDATE OF i";
        let rows = sqlx::query(if lock {
            entries_sql
        } else {
            entries_sql.trim_end_matches(" FOR UPDATE OF i")
        })
        .bind(quiver.item_instance_id.as_slice())
        .bind(world.as_slice())
        .fetch_all(&mut **tx)
        .await?;
        if rows.len() > 20 {
            return Err(DurabilityError::InvalidStoredState);
        }
        for row in rows {
            let definition = super::item_mint::TypedDefinitionRef {
                family: row.try_get("definition_family")?,
                production_key: row.try_get("definition_production_key")?,
                revision_ref: row.try_get("definition_revision_ref")?,
            };
            if !content.is_ammunition(&definition) {
                return Err(DurabilityError::InvalidStoredState);
            }
            let item_instance_id = uuid(row.try_get("item_instance_id")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let place =
                number(row.try_get("place")?).map_err(|_| DurabilityError::InvalidStoredState)?;
            places.insert(item_instance_id, (quiver.item_instance_id, place));
            entries.push(EquippedItem {
                wear: None,
                slot,
                tier: u8::try_from(row.try_get::<i16, _>("tier")?)
                    .ok()
                    .filter(|tier| *tier <= crate::domain::forge::ItemTier::MAX)
                    .ok_or(DurabilityError::InvalidStoredState)?,
                item_instance_id,
                definition,
                quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                state_revision: number(row.try_get("state_revision")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
            });
        }
    }
    Ok(QuiverEntries { entries, places })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum EquipmentIntent {
    Move {
        item: [u8; 16],
        from_slot: Option<u8>,
        to_slot: Option<u8>,
    },
    /// Server-selected custody, resolved under the same fenced equipment transaction.
    Hotkey {
        #[serde(serialize_with = "serialize_equipment_definition")]
        definition: super::item_mint::TypedDefinitionRef,
        slot: u8,
        /// Capability 485: the exact stored classification tier. Absent keeps the
        /// original binding text, so pre-485 receipts replay unchanged.
        #[serde(skip_serializing_if = "Option::is_none")]
        upgrade_tier: Option<u8>,
    },
    HotkeyMove {
        item: [u8; 16],
        from_slot: Option<u8>,
        to_slot: Option<u8>,
    },
    SetCombatMode(CombatMode),
}
fn serialize_equipment_definition<S: serde::Serializer>(
    definition: &super::item_mint::TypedDefinitionRef,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    json!({"family":definition.family,"production_key":definition.production_key,"revision_ref":definition.revision_ref}).serialize(serializer)
}

#[derive(Debug)]
pub struct EquipmentReceipt {
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub revision_after: u64,
    pub replayed: bool,
    /// Destination slot and qualified definition, present only on a fresh equip.
    pub newly_equipped: Option<(u8, TypedDefinitionRef)>,
    /// Exact departures from worn custody in the fresh transaction.
    pub removed_from_equipment: Vec<[u8; 16]>,
}
/// Private current proof, issued only after recovery, node/session/lease/scope and independently
/// issued active Content have been checked against actual durable owners in this transaction.
#[derive(Debug)]
pub struct EquipmentAuthority {
    physical_transaction: String,
    fence: CurrentCharacterItemFence,
    command: Option<CommandRef>,
    world: [u8; 16],
    channel: [u8; 16],
    content_digest: [u8; 32],
    character_revision: u64,
    account: [u8; 16],
}
fn rejected(message: &'static str) -> EquipmentError {
    EquipmentError::Rejected(message)
}
fn admission_equipment_unavailable(
    _stage: &'static str,
    _error: EquipmentError,
) -> DurabilityError {
    DurabilityError::Unavailable
}
fn uuid(text: String) -> Result<[u8; 16]> {
    let compact: String = text.chars().filter(|c| *c != '-').collect();
    if compact.len() != 32 {
        return Err(rejected("stored equipment UUID"));
    }
    let mut output = [0; 16];
    for (index, slot) in output.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&compact[index * 2..index * 2 + 2], 16)
            .map_err(|_| rejected("stored equipment UUID"))?;
    }
    Ok(output)
}
fn number(text: String) -> Result<u64> {
    text.parse()
        .map_err(|_| rejected("stored equipment unsigned value"))
}
async fn same_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
) -> Result<()> {
    let current: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    if current != authority.physical_transaction {
        return Err(rejected("equipment authority transaction"));
    }
    Ok(())
}
#[allow(clippy::too_many_arguments)]
pub async fn assert_equipment_authority_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content_digest: [u8; 32],
) -> Result<EquipmentAuthority> {
    let recovery = recovery
        .record_for(root)
        .map_err(|_| rejected("equipment recovery"))?;
    assert_equipment_fence_in_transaction(tx, &recovery, node, fence, command, content_digest).await
}
#[allow(clippy::too_many_arguments)]
async fn assert_equipment_fence_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content_digest: [u8; 32],
) -> Result<EquipmentAuthority> {
    assert_current_equipment_in_transaction(
        tx,
        recovery,
        node,
        fence,
        Some(command),
        content_digest,
    )
    .await
}

/// Proves the caller's recovery, item fence and Content pin and keeps their locks.
/// The authority it returns is good for this transaction only.
pub(super) async fn assert_current_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: Option<CommandRef>,
    content_digest: [u8; 32],
) -> Result<EquipmentAuthority> {
    assert_current_equipment_with_revision(tx, recovery, node, fence, command, content_digest, None)
        .await
}

/// The proof itself. With `expected_revision` the caller already read the Character
/// revision, for example with the login facts or a lifecycle fence, and a root that has
/// moved since is refused. Without it the revision is read here and proven under the
/// same lock. A command proves its own fence and must not pass a revision.
/// Lock order: recovery, admission relations, Content activation, Character root.
async fn assert_current_equipment_with_revision(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: Option<CommandRef>,
    content_digest: [u8; 32],
    expected_revision: Option<crate::domain::CharacterRevision>,
) -> Result<EquipmentAuthority> {
    if content_digest == [0; 32] {
        return Err(rejected("equipment Content pin"));
    }
    assert_recovery_fence(tx, recovery).await?;
    super::db::lock_admission_relations(tx).await?;
    let (world, channel) = scope_of(fence).map_err(|_| rejected("equipment Channel scope"))?;
    lock_equipment_content(tx, world.as_bytes(), channel.as_bytes()).await?;
    // Existing fence takes the actual Character root lock, so all custody writers serialize.
    let locked_character =
        lock_equipment_character(tx, node, fence, command, expected_revision).await?;
    assert_equipment_content(tx, world.as_bytes(), channel.as_bytes(), content_digest).await?;
    let (character_revision, account) = if let Some(character) = locked_character {
        character
    } else {
        let character=sqlx::query("SELECT character_revision::text,account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
        (
            number(character.try_get("character_revision")?)?,
            uuid(character.try_get("account_id")?)?,
        )
    };
    let physical_transaction = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
        .fetch_one(&mut **tx)
        .await?;
    Ok(EquipmentAuthority {
        physical_transaction,
        fence: *fence,
        command,
        world: *world.as_bytes(),
        channel: *channel.as_bytes(),
        content_digest,
        character_revision,
        account,
    })
}

/// Check current Channel authority for an immutable result. The caller holds
/// the recovery fence. A fresh custody write needs the equipment writer fence.
pub(super) async fn observe_equipment_replay(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content_digest: [u8; 32],
) -> Result<()> {
    if content_digest == [0; 32] {
        return Err(rejected("equipment Content pin"));
    }
    super::db::lock_admission_relations(tx).await?;
    let (world, channel) = scope_of(fence).map_err(|_| rejected("equipment Channel scope"))?;
    lock_equipment_content(tx, world.as_bytes(), channel.as_bytes()).await?;
    if command.game_session_id() != fence.game_session_id
        || super::character_progression::observe_item_only_fence(tx, fence, node)
            .await?
            .is_err()
    {
        return Err(rejected("equipment current fence"));
    }
    assert_equipment_content(tx, world.as_bytes(), channel.as_bytes(), content_digest).await
}

pub(super) async fn lock_equipment_content(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
    channel: &[u8; 16],
) -> Result<()> {
    // Match game_content_record_activation's per-scope transaction lock. The
    // runtime can block the authorized append without Content write privileges.
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:content-activation:' || encode($1::bytea, 'hex')::uuid::text || ':' || encode($2::bytea, 'hex')::uuid::text, 0))")
        .bind(world.as_slice())
        .bind(channel.as_slice())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn assert_equipment_content(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
    channel: &[u8; 16],
    content_digest: [u8; 32],
) -> Result<()> {
    let digest: Option<Vec<u8>> = sqlx::query_scalar("SELECT server_artifact_digest FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1")
        .bind(world.as_slice()).bind(channel.as_slice()).fetch_optional(&mut **tx).await?;
    if digest.as_deref() != Some(content_digest.as_slice()) {
        return Err(rejected("equipment independent active Content"));
    }
    Ok(())
}
/// The worn items of a Channel session as of the snapshot of `tx`, for a picture. The caller has
/// proved `fence` and the Character `revision` in the same snapshot.
pub(super) async fn observe_channel_equipment(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
    revision: u64,
) -> Result<EquipmentSnapshot> {
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Err(rejected("equipment observation scope"));
    };
    assert_equipment_content(
        tx,
        world_id.as_bytes(),
        channel_id.as_bytes(),
        content_digest,
    )
    .await?;
    equipment_snapshot(tx, fence, content_digest, revision, false).await
}

/// Qualify a worn-item clock against the actual committed activity and return
/// its origin Channel for the existing timed-expiry audit envelope.
pub(super) async fn activity_clock_origin_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
) -> Result<[u8; 16]> {
    Ok(
        activity_read::assert_current_activity_equipment_in_transaction(
            tx,
            recovery,
            node,
            fence,
            content_digest,
        )
        .await?
        .channel,
    )
}

/// Read and lock the actual victim equipment before staging a charged swing.
pub async fn read_combat_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
) -> Result<(EquipmentAuthority, EquipmentSnapshot)> {
    let recovery = recovery
        .record_for(root)
        .map_err(|_| rejected("combat equipment recovery"))?;
    let authority =
        assert_current_equipment_in_transaction(tx, &recovery, node, fence, None, content_digest)
            .await?;
    let equipment = read_equipment_in_transaction(tx, &authority).await?;
    Ok((authority, equipment))
}

/// Rebind the victim's writer authority to the harm transaction without loading equipment.
pub async fn assert_combat_equipment_authority(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
) -> Result<EquipmentAuthority> {
    let recovery = recovery
        .record_for(root)
        .map_err(|_| rejected("combat equipment recovery"))?;
    assert_current_equipment_in_transaction(tx, &recovery, node, fence, None, content_digest).await
}

/// Tile admission also needs the item relation. Fail fast while the combat lane is held.
pub async fn lock_combat_equipment_tables(
    tx: &mut Transaction<'_, Postgres>,
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "LOCK TABLE game_character_equipment_state, game_item_instances IN ROW SHARE MODE NOWAIT",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Compare the staged equipment and item revisions, retaining their locks through the
/// caller's transaction. A concurrent owner is a retry and must never wait on a worn row
/// while the caller holds the Channel. Custody writers advance the equipment revision.
pub async fn check_combat_equipment_revisions(
    tx: &mut Transaction<'_, Postgres>,
    expected: &EquipmentSnapshot,
) -> std::result::Result<(), DurabilityError> {
    use super::SqlxFailureClass;
    let retry_contention = |error: sqlx::Error| match DurabilityError::from(error) {
        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
            DurabilityError::RootNotReady
        }
        other => other,
    };
    lock_combat_equipment_tables(tx).await?;
    let current: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM game_character_equipment_state
         WHERE character_id=encode($1,'hex')::uuid AND revision=$2::text::numeric FOR UPDATE NOWAIT",
    )
    .bind(expected.character.as_slice())
    .bind(expected.revision.to_string())
    .fetch_optional(&mut **tx)
    .await
    .map_err(retry_contention)?;
    if current != Some(true) {
        return Err(DurabilityError::RootNotReady);
    }
    for item in &expected.items {
        let current: Option<bool> = sqlx::query_scalar(
            "SELECT true FROM game_item_instances
             WHERE item_instance_id=encode($1,'hex')::uuid AND state_revision=$2::text::numeric
             FOR UPDATE NOWAIT",
        )
        .bind(item.item_instance_id.as_slice())
        .bind(item.state_revision.to_string())
        .fetch_optional(&mut **tx)
        .await
        .map_err(retry_contention)?;
        if current != Some(true) {
            return Err(DurabilityError::RootNotReady);
        }
    }
    Ok(())
}

pub(super) async fn combat_charge_fence(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    request: &super::item_timed_runtime::TimedRequest,
) -> std::result::Result<
    super::character_progression::CurrentCharacterGameplayFence,
    super::item_timed_state::TimedWriteError,
> {
    use super::item_timed_runtime::TimedOperation;
    use super::item_timed_state::TimedWriteError;
    same_transaction(tx, authority)
        .await
        .map_err(|_| TimedWriteError::AuthorityRejected)?;
    if request.content_digest != authority.content_digest
        || !matches!(request.operation, TimedOperation::Use { elapsed_ms: 0 })
        || request.definition.full.remaining_ms().is_some()
        || request.definition.full.charges().is_none()
        || request.target.is_some()
    {
        return Err(TimedWriteError::InvalidInput);
    }
    let fence = authority.fence;
    Ok(
        super::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: crate::domain::CharacterRevision::new(
                authority.character_revision,
            )
            .map_err(|_| TimedWriteError::InvalidInput)?,
        },
    )
}

/// Read paths may use a real activity Instance. The Channel-only writer
/// authority above remains unchanged and no Instance authority is returned.
/// Read portable equipment under the actual current tagged session in the
/// caller's physical transaction. This returns data, never writer authority.
pub async fn read_current_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
) -> Result<EquipmentSnapshot> {
    let recovery = recovery
        .record_for(root)
        .map_err(|_| rejected("equipment recovery"))?;
    read_current_equipment_snapshot_in_transaction(tx, &recovery, node, fence, content_digest).await
}

pub(super) async fn read_current_equipment_snapshot_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
) -> Result<EquipmentSnapshot> {
    if matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    ) {
        return instance_read::read_instance_equipment_in_transaction(
            tx,
            recovery,
            node,
            fence,
            content_digest,
        )
        .await;
    }
    let authority =
        assert_current_equipment_in_transaction(tx, recovery, node, fence, None, content_digest)
            .await?;
    read_equipment_in_transaction(tx, &authority).await
}
/// Creates only the equipment owner's declared empty seed under the actual current fence.
/// Its combat mode stays explicitly unknown until a real SetCombatMode command commits.
pub async fn initialize_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
) -> Result<()> {
    same_transaction(tx, authority).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING")
        .bind(authority.fence.character_id.as_bytes().as_slice()).execute(&mut **tx).await?;
    Ok(())
}
pub async fn read_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
) -> Result<EquipmentSnapshot> {
    same_transaction(tx, authority).await?;
    equipment_snapshot(
        tx,
        &authority.fence,
        authority.content_digest,
        authority.character_revision,
        true,
    )
    .await
}

async fn equipment_snapshot(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    content_digest: [u8; 32],
    character_revision: u64,
    lock: bool,
) -> Result<EquipmentSnapshot> {
    let world = *fence.runtime_scope.world_id().as_bytes();
    let state_sql = "SELECT revision::text,combat_mode FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE";
    let row = sqlx::query(if lock {
        state_sql
    } else {
        state_sql.trim_end_matches(" FOR UPDATE")
    })
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(rejected("equipment owner not initialized"))?;
    let slots_sql = "SELECT s.slot,COALESCE((SELECT t.tier FROM game_item_tiers t WHERE t.item_instance_id=i.item_instance_id),0)::smallint AS tier,i.item_instance_id::text,i.definition_family,i.definition_production_key,i.definition_revision_ref,i.quantity,i.state_revision::text,i.lifecycle,i.world_id::text AS item_world,s.world_id::text AS slot_world, \
        s.placed_transaction_id::text AS placement,r.game_session_id::text AS placement_session, \
        ts.state_revision IS NOT NULL AS has_timing,ts.remaining_ms, \
        CASE WHEN timing.placed_ms IS NOT NULL THEN GREATEST(0, sample.now_ms - timing.placed_ms) END AS placement_age_ms, \
        CASE WHEN tw.committed_at IS NOT NULL THEN GREATEST(0, sample.now_ms - tw.committed_at) END AS checkpoint_age_ms \
        FROM game_character_equipment_slots s JOIN game_item_instances i USING(item_instance_id) \
        LEFT JOIN game_character_equipment_receipts r ON r.transaction_id=s.placed_transaction_id \
        LEFT JOIN game_item_timed_states ts ON ts.item_instance_id=s.item_instance_id \
        LEFT JOIN game_item_timed_state_writes tw ON tw.item_instance_id=ts.item_instance_id AND tw.expected_revision=ts.state_revision-1 \
        CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint AS now_ms) sample \
        CROSS JOIN LATERAL (SELECT COALESCE(r.moved_at_unix_ms, CASE WHEN current_setting('track_commit_timestamp')='on' \
            THEN floor(extract(epoch FROM pg_xact_commit_timestamp(r.created_xact_id::xid)) * 1000)::bigint END) AS placed_ms) timing \
        WHERE s.character_id=encode($1,'hex')::uuid ORDER BY s.slot FOR UPDATE OF i";
    let rows = sqlx::query(if lock {
        slots_sql
    } else {
        slots_sql.trim_end_matches(" FOR UPDATE OF i")
    })
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > 9 {
        return Err(rejected("equipment slot bound"));
    }
    let mut items = Vec::new();
    for row in rows {
        if row.try_get::<i16, _>("lifecycle")? != 1
            || row.try_get::<String, _>("definition_family")? != "Item"
            || uuid(row.try_get("item_world")?)? != world
            || uuid(row.try_get("slot_world")?)? != world
        {
            return Err(rejected("equipment corrupt actual custody"));
        }
        items.push(EquippedItem {
            tier: u8::try_from(row.try_get::<i16, _>("tier")?)
                .ok()
                .filter(|tier| *tier <= crate::domain::forge::ItemTier::MAX)
                .ok_or(rejected("equipment tier"))?,
            slot: u8::try_from(row.try_get::<i16, _>("slot")?)
                .map_err(|_| rejected("equipment slot"))?,
            item_instance_id: uuid(row.try_get("item_instance_id")?)?,
            definition: super::item_mint::TypedDefinitionRef {
                family: row.try_get("definition_family")?,
                production_key: row.try_get("definition_production_key")?,
                revision_ref: row.try_get("definition_revision_ref")?,
            },
            quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                .map_err(|_| rejected("equipment quantity"))?,
            state_revision: number(row.try_get("state_revision")?)?,
            wear: Some(EquipmentWear {
                placement: uuid(row.try_get("placement")?)?,
                placement_session: row
                    .try_get::<Option<String>, _>("placement_session")?
                    .map(uuid)
                    .transpose()?,
                placement_age_ms: row
                    .try_get::<Option<i64>, _>("placement_age_ms")?
                    .map(u64::try_from)
                    .transpose()
                    .map_err(|_| rejected("equipment placement age"))?,
                checkpoint_age_ms: row
                    .try_get::<Option<i64>, _>("checkpoint_age_ms")?
                    .map(u64::try_from)
                    .transpose()
                    .map_err(|_| rejected("equipment checkpoint age"))?,
                stored_remaining_ms: if row.try_get("has_timing")? {
                    Some(
                        row.try_get::<Option<i64>, _>("remaining_ms")?
                            .map(u64::try_from)
                            .transpose()
                            .map_err(|_| rejected("equipment wear budget"))?,
                    )
                } else {
                    None
                },
            }),
        });
    }
    Ok(EquipmentSnapshot {
        character: *fence.character_id.as_bytes(),
        content_digest,
        character_revision,
        revision: number(row.try_get("revision")?)?,
        combat_mode: row
            .try_get::<Option<i16>, _>("combat_mode")?
            .map(CombatMode::from_code)
            .transpose()?,
        items,
    })
}
/// Current equipment of the field victim, under the field transaction's target fence.
pub async fn read_field_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    read: &super::spell_item_transaction::StandingTileRead,
    root: &DurabilityRoot,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
) -> Result<EquipmentSnapshot> {
    read.check_transaction(tx)
        .await
        .map_err(|_| rejected("field target transaction"))?;
    let record = recovery
        .record_for(root)
        .map_err(|_| rejected("field equipment recovery"))?;
    let authority = assert_current_equipment_in_transaction(
        tx,
        &record,
        node,
        read.fence(),
        None,
        read.content_digest(),
    )
    .await?;
    read_equipment_in_transaction(tx, &authority).await
}

/// Supplies last elapsed debits for the exact items leaving worn custody.
pub type EquipmentImbuementDebits<'a> =
    dyn Fn(&[[u8; 16]]) -> Vec<super::imbuement::ImbuementElapsed> + Sync + 'a;

/// Lock the equipment revision only when the selected item still occupies the exact slot.
pub(super) async fn lock_drag_source(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    item: [u8; 16],
    slot: u8,
) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT state.revision::text FROM game_character_equipment_state state
         JOIN game_character_equipment_slots slot USING(character_id)
         WHERE state.character_id=encode($1,'hex')::uuid AND slot.world_id=encode($2,'hex')::uuid
           AND slot.item_instance_id=encode($3,'hex')::uuid AND slot.slot=$4
         FOR UPDATE OF state",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(item.as_slice())
    .bind(i16::from(slot))
    .fetch_optional(&mut **tx)
    .await?)
}

pub(super) async fn detach_drag_source(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    item: [u8; 16],
    slot: u8,
    transaction: [u8; 16],
    revision: &str,
) -> Result<()> {
    let deleted = sqlx::query(
        "DELETE FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
         AND item_instance_id=encode($2,'hex')::uuid AND slot=$3",
    )
    .bind(character.as_bytes().as_slice())
    .bind(item.as_slice())
    .bind(i16::from(slot))
    .execute(&mut **tx)
    .await?;
    let advanced = sqlx::query(
        "UPDATE game_character_equipment_state SET revision=revision+1,
             last_transaction_id=encode($2,'hex')::uuid
         WHERE character_id=encode($1,'hex')::uuid AND revision=$3::text::numeric",
    )
    .bind(character.as_bytes().as_slice())
    .bind(transaction.as_slice())
    .bind(revision)
    .execute(&mut **tx)
    .await?;
    if deleted.rows_affected() != 1 || advanced.rows_affected() != 1 {
        return Err(rejected("equipment drag predecessor"));
    }
    Ok(())
}

/// Atomic custody move/explicit combat mode: compares the complete current owner snapshot before
/// allocating trusted IDs, changing any item or writing the receipt. Caller owns final SQL commit.
pub async fn apply_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    expected: &EquipmentSnapshot,
    content: &impl EquipmentMoveContent,
    intent: &EquipmentIntent,
) -> Result<EquipmentReceipt> {
    let time = MoveTime::Now(None);
    apply_resolved_equipment_in_transaction(tx, authority, expected, content, intent, intent, time)
        .await
}

async fn apply_resolved_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    expected: &EquipmentSnapshot,
    content: &impl EquipmentMoveContent,
    intent: &EquipmentIntent,
    binding_intent: &EquipmentIntent,
    time: MoveTime<'_>,
) -> Result<EquipmentReceipt> {
    same_transaction(tx, authority).await?;
    let command = authority
        .command
        .ok_or_else(|| rejected("equipment writer needs actual command"))?;
    if content.source_digest() != authority.content_digest {
        return Err(rejected("equipment active profile pin"));
    }
    // Preserve every historical one-item binding byte-for-byte. Only an occupied-slot
    // command binds the second item's independently checked expected owner observation.
    let displaced = match intent {
        EquipmentIntent::Move {
            to_slot: Some(slot),
            ..
        } => expected.items.iter().find(|old| old.slot == *slot),
        _ => None,
    };
    let mut envelope = if let Some(old) = displaced {
        json!({"schema":"OTERYN_EQUIPMENT_COMMAND/v2", "character":expected.character,
            "owner_revision":expected.revision,"content_digest":expected.content_digest,"intent":binding_intent,
            "swap":{"item":old.item_instance_id,"state_revision":old.state_revision,
                "from_slot":old.slot,"to":"MAIN_BACKPACK"}})
    } else {
        json!({"schema":"OTERYN_EQUIPMENT_COMMAND/v1","character":expected.character,"owner_revision":expected.revision,"content_digest":expected.content_digest,"intent":binding_intent})
    };
    let binding_bytes = serde_json::to_vec(&envelope).map_err(|_| rejected("equipment binding"))?;
    let binding: Vec<u8> = Sha256::digest(&binding_bytes).to_vec();
    let existing=sqlx::query("SELECT transaction_id::text,event_id::text,revision_after::text,binding,intent FROM game_character_equipment_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0)")
        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_optional(&mut **tx).await?;
    if let Some(row) = existing {
        let stored_bytes: Vec<u8> = row.try_get("intent")?;
        let stored_binding: Vec<u8> = row.try_get("binding")?;
        let matches = if displaced.is_some() {
            // Resolved old locations cannot be read again after a committed swap.
            // Compare the expected immutable request, and authenticate the entire
            // persisted event (including its resolved locations/item observations).
            let mut stored: serde_json::Value = serde_json::from_slice(&stored_bytes)
                .map_err(|_| rejected("stored equipment swap envelope"))?;
            let object = stored
                .as_object_mut()
                .ok_or(rejected("stored equipment swap envelope"))?;
            let complete = object.remove("locations").is_some() && object.remove("items").is_some();
            complete
                && stored == envelope
                && Sha256::digest(&stored_bytes).to_vec() == stored_binding
        } else {
            stored_binding == binding && stored_bytes == binding_bytes
        };
        if !matches {
            return Err(rejected("substituted equipment replay"));
        }
        return Ok(EquipmentReceipt {
            transaction_id: uuid(row.try_get("transaction_id")?)?,
            event_id: uuid(row.try_get("event_id")?)?,
            revision_after: number(row.try_get("revision_after")?)?,
            replayed: true,
            newly_equipped: None,
            removed_from_equipment: Vec::new(),
        });
    }
    let actual = read_equipment_in_transaction(tx, authority).await?;
    if &actual != expected {
        return Err(rejected("stale equipment snapshot"));
    }
    let next = actual
        .revision
        .checked_add(1)
        .ok_or(rejected("equipment revision exhausted"))?;
    let mut mode = actual.combat_mode;
    let mut item = None;
    let mut from = None;
    let mut to = None;
    let mut newly_equipped = None;
    let mut parent = None;
    let mut ordinal = None;
    let mut item_revision = None;
    let mut swap: Option<(EquippedItem, u64)> = None;
    let mut hand_displacement: Option<(EquippedItem, u64)> = None;
    let mut nested_source_parent = None;
    let mut managed_destination = None;
    let operation = match intent {
        EquipmentIntent::Hotkey { .. } | EquipmentIntent::HotkeyMove { .. } => {
            return Err(rejected("unresolved equipment hotkey"));
        }
        EquipmentIntent::SetCombatMode(value) => {
            mode = Some(*value);
            2_i16
        }
        EquipmentIntent::Move {
            item: identity,
            from_slot,
            to_slot,
        } => {
            if from_slot.is_some() == to_slot.is_some() {
                return Err(rejected("equipment exact source/destination"));
            }
            let row=sqlx::query("SELECT definition_family,definition_production_key,definition_revision_ref,state_revision::text,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND lifecycle=1 FOR UPDATE")
                .bind(identity.as_slice()).bind(authority.world.as_slice()).fetch_optional(&mut **tx).await?.ok_or(rejected("equipment actual live item"))?;
            let key: String = row.try_get("definition_production_key")?;
            let revision: String = row.try_get("definition_revision_ref")?;
            let family: String = row.try_get("definition_family")?;
            let policy = content
                .equipment_policy(&key, &revision)
                .ok_or(rejected("equipment active item definition"))?;
            if policy.source_digest() != authority.content_digest {
                return Err(rejected("equipment member profile pin"));
            }
            if family != "Item" {
                return Err(rejected("equipment item family"));
            }
            // The Character root and backpack item serialize this immutable slot.
            let backpack=sqlx::query("SELECT s.item_instance_id::text,i.definition_production_key,i.definition_revision_ref FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid FOR UPDATE OF i")
                .bind(authority.fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?.ok_or(rejected("equipment requires actual backpack"))?;
            let backpack_id = uuid(backpack.try_get("item_instance_id")?)?;
            if let Some(slot) = to_slot {
                let proposed = claims(&policy, *slot)?;
                for old in &actual.items {
                    let oldpolicy = content
                        .worn_equipment_policy(
                            &old.definition.production_key,
                            &old.definition.revision_ref,
                        )
                        .ok_or(rejected("equipment existing active policy"))?;
                    if oldpolicy.source_digest() != authority.content_digest {
                        return Err(rejected("equipment existing profile pin"));
                    }
                    let current = claims(&oldpolicy, old.slot)?;
                    // The target's occupant leaves in this same receipt. Every other
                    // occupied hand/group remains a genuine conflict.
                    if old.slot == *slot {
                        if !content.is_quiver_item(
                            &old.definition.production_key,
                            &old.definition.revision_ref,
                        ) && (oldpolicy.container_capacity().is_some()
                            || !content.is_plain_item(
                                &old.definition.production_key,
                                &old.definition.revision_ref,
                            ))
                        {
                            return Err(rejected("equipment swap container semantics"));
                        }
                        if unhosted_timed_item(
                            tx,
                            content,
                            old.item_instance_id,
                            &old.definition.production_key,
                            &old.definition.revision_ref,
                        )
                        .await?
                        {
                            return Err(rejected("equipment swap timed not hosted"));
                        }
                        continue;
                    }
                    if queued::overlap(&current, &proposed) {
                        if hotkey::displaces_other_hand(
                            matches!(
                                binding_intent,
                                EquipmentIntent::Hotkey { .. } | EquipmentIntent::HotkeyMove { .. }
                            ),
                            *slot,
                            old.slot,
                        ) && !content.is_quiver_item(
                            &old.definition.production_key,
                            &old.definition.revision_ref,
                        ) {
                            if oldpolicy.container_capacity().is_some()
                                || !content.is_plain_item(
                                    &old.definition.production_key,
                                    &old.definition.revision_ref,
                                )
                            {
                                return Err(rejected("equipment swap container semantics"));
                            }
                            if unhosted_timed_item(
                                tx,
                                content,
                                old.item_instance_id,
                                &old.definition.production_key,
                                &old.definition.revision_ref,
                            )
                            .await?
                            {
                                return Err(rejected("equipment swap timed not hosted"));
                            }
                            hand_displacement = Some((old.clone(), 0));
                        } else {
                            return Err(rejected("equipment occupancy conflict"));
                        }
                    }
                }
                // This transaction already holds the Character, source item and
                // backpack locks. Immutable placement rows need no UPDATE grant.
                let source=sqlx::query("SELECT placement_ordinal::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND parent_item_instance_id=encode($3,'hex')::uuid")
                    .bind(identity.as_slice()).bind(authority.fence.character_id.as_bytes().as_slice()).bind(backpack_id.as_slice()).fetch_optional(&mut **tx).await?;
                ordinal = Some(if let Some(source) = source {
                    number(source.try_get("placement_ordinal")?)?
                } else if matches!(binding_intent, EquipmentIntent::Hotkey { .. }) {
                    let (parent, source_ordinal) =
                        hotkey::lock_nested_source(tx, authority, *identity, backpack_id).await?;
                    nested_source_parent = Some(parent);
                    source_ordinal
                } else {
                    return Err(rejected("equipment source is not direct backpack entry"));
                });
                if hand_displacement.is_some() {
                    let added = 1 + usize::from(actual.items.iter().any(|old| old.slot == *slot));
                    hotkey::main_room(
                        tx,
                        authority,
                        content,
                        backpack_id,
                        Some(*identity),
                        added,
                        None,
                    )
                    .await?;
                    let maximum: String = sqlx::query_scalar("SELECT COALESCE(max(placement_ordinal),0)::text FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid")
                        .bind(backpack_id.as_slice()).fetch_one(&mut **tx).await?;
                    let replacement = number(maximum)?
                        .max(ordinal.ok_or(rejected("equipment ordinal"))?)
                        .checked_add(
                            u64::try_from(added)
                                .map_err(|_| rejected("equipment backpack ordinal exhausted"))?,
                        )
                        .ok_or(rejected("equipment backpack ordinal exhausted"))?;
                    if let Some((old, target)) = &mut hand_displacement {
                        *target = replacement;
                        envelope["hand_displacement"] = json!({"item":old.item_instance_id,"from_slot":old.slot,"state_revision":old.state_revision,"quantity":old.quantity,"parent":backpack_id,"ordinal":replacement});
                    }
                }
                if let Some(old) = actual.items.iter().find(|old| old.slot == *slot) {
                    if nested_source_parent.is_some() {
                        hotkey::main_vacancy(tx, authority, content, backpack_id, None).await?;
                    }
                    if !content.is_quiver_item(&key, &revision)
                        && (policy.container_capacity().is_some()
                            || !content.is_plain_item(&key, &revision))
                    {
                        return Err(rejected("equipment swap container semantics"));
                    }
                    if unhosted_timed_item(tx, content, *identity, &key, &revision).await? {
                        return Err(rejected("equipment swap timed not hosted"));
                    }
                    use super::item_transfer::ItemStackClass;
                    let incoming_class = content.equipment_stack_class(&key, &revision);
                    let displaced_class = content.equipment_stack_class(
                        &old.definition.production_key,
                        &old.definition.revision_ref,
                    );
                    let incoming_quantity = u32::try_from(row.try_get::<i64, _>("quantity")?)
                        .map_err(|_| rejected("equipment item quantity"))?;
                    queued::whole_swap(content, (&key, &revision, incoming_quantity), old)?;
                    let class_name = |class| match class {
                        ItemStackClass::NonStackable => "NON_STACKABLE",
                        ItemStackClass::Stackable { .. } => "STACKABLE",
                        ItemStackClass::Unknown => "UNKNOWN",
                    };
                    let maximum: String = sqlx::query_scalar("SELECT COALESCE(max(placement_ordinal),0)::text FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid")
                        .bind(backpack_id.as_slice()).fetch_one(&mut **tx).await?;
                    let replacement = queued::ordinal_after(
                        number(maximum)?,
                        ordinal.ok_or(rejected("equipment ordinal"))?,
                    )?;
                    let incoming_revision = number(row.try_get("state_revision")?)?;
                    let incoming_after = incoming_revision
                        .checked_add(1)
                        .ok_or(rejected("equipment item revision exhausted"))?;
                    let displaced_after = old
                        .state_revision
                        .checked_add(1)
                        .ok_or(rejected("equipment item revision exhausted"))?;
                    let quantity = u32::try_from(row.try_get::<i64, _>("quantity")?)
                        .map_err(|_| rejected("equipment item quantity"))?;
                    let source_ordinal = ordinal.ok_or(rejected("equipment ordinal"))?;
                    envelope["locations"] = json!([
                        {"item":identity,"operation":"REMOVE","kind":if nested_source_parent.is_some() { "NESTED_CONTAINER_ENTRY" } else { "MAIN_BACKPACK_ENTRY" },
                            "character":actual.character,"world":authority.world,"parent":nested_source_parent.unwrap_or(backpack_id),"ordinal":source_ordinal},
                        {"item":identity,"operation":"PLACE","kind":"CHARACTER_EQUIPMENT",
                            "character":actual.character,"world":authority.world,"slot":slot},
                        {"item":old.item_instance_id,"operation":"REMOVE","kind":"CHARACTER_EQUIPMENT",
                            "character":actual.character,"world":authority.world,"slot":slot},
                        {"item":old.item_instance_id,"operation":"PLACE","kind":"MAIN_BACKPACK_ENTRY",
                            "character":actual.character,"world":authority.world,"parent":backpack_id,"ordinal":replacement}
                    ]);
                    envelope["items"] = json!([
                        {"item":identity,"definition":{"family":"Item","production_key":key,"revision_ref":revision},
                            "stack_class":class_name(incoming_class),"quantity":quantity,"state_revision_before":incoming_revision,"state_revision_after":incoming_after},
                        {"item":old.item_instance_id,"definition":{"family":old.definition.family,"production_key":old.definition.production_key,"revision_ref":old.definition.revision_ref},
                            "stack_class":class_name(displaced_class),"quantity":old.quantity,"state_revision_before":old.state_revision,"state_revision_after":displaced_after}
                    ]);
                    swap = Some((old.clone(), replacement));
                }
                // Crystal player.cpp:4810-4826 checks slot and capacity before level/vocation.
                if proposed.level > 0 || !proposed.vocations.is_empty() {
                    let progression = sqlx::query("SELECT p.level,b.vocation FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id) WHERE p.character_id=encode($1,'hex')::uuid FOR SHARE OF p")
                        .bind(actual.character.as_slice()).fetch_optional(&mut **tx).await?.ok_or(rejected("equipment current progression"))?;
                    let level: u64 = u64::try_from(progression.try_get::<i64, _>("level")?)
                        .map_err(|_| rejected("equipment current level"))?;
                    queued::meets(&proposed, level, || {
                        let vocation: Option<String> = progression.try_get("vocation")?;
                        queued::base_vocation(vocation.as_deref())
                    })?;
                }
                newly_equipped = Some((
                    *slot,
                    TypedDefinitionRef {
                        family,
                        production_key: key,
                        revision_ref: revision,
                    },
                ));
            } else {
                if !actual
                    .items
                    .iter()
                    .any(|old| old.item_instance_id == *identity && Some(old.slot) == *from_slot)
                {
                    return Err(rejected("equipment source exact slot"));
                }
                if matches!(binding_intent, EquipmentIntent::Hotkey { .. }) {
                    managed_destination =
                        hotkey::managed_destination(tx, authority, content, backpack_id, *identity)
                            .await?;
                }
                if let Some((destination, next_ordinal)) = managed_destination {
                    parent = Some(destination);
                    ordinal = Some(next_ordinal);
                    envelope["managed_destination"] =
                        json!({"parent":destination,"ordinal":next_ordinal});
                } else {
                    let subtree = matches!(binding_intent, EquipmentIntent::Hotkey { .. })
                        .then_some(*identity);
                    hotkey::main_vacancy(tx, authority, content, backpack_id, subtree).await?;
                    let maximum: String = sqlx::query_scalar("SELECT COALESCE(max(placement_ordinal),0)::text FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid")
                        .bind(backpack_id.as_slice()).fetch_one(&mut **tx).await?;
                    ordinal = Some(queued::ordinal_after(number(maximum)?, 0)?);
                }
            }
            item = Some(*identity);
            from = *from_slot;
            to = *to_slot;
            parent = parent.or(Some(backpack_id));
            item_revision = Some(number(row.try_get("state_revision")?)?);
            1_i16
        }
    };
    let entering: Vec<[u8; 16]> = item
        .filter(|_| from.is_some() && managed_destination.is_none())
        .into_iter()
        .chain(swap.iter().map(|(old, _)| old.item_instance_id))
        .chain(
            hand_displacement
                .iter()
                .map(|(old, _)| old.item_instance_id),
        )
        .collect();
    hotkey::tree_room(tx, authority, &entering, item.filter(|_| to.is_some())).await?;
    if let Some(source_parent) = nested_source_parent {
        envelope["nested_source"] = json!({"parent":source_parent,"ordinal":ordinal});
    }
    if matches!(
        binding_intent,
        EquipmentIntent::Hotkey { .. } | EquipmentIntent::HotkeyMove { .. }
    ) {
        envelope["resolved"] = json!(intent);
    }
    // All four resolved location lines and both item successors are now immutable
    // observations under the held locks; bind the complete event before any write.
    let binding_bytes = serde_json::to_vec(&envelope).map_err(|_| rejected("equipment binding"))?;
    let binding: Vec<u8> = Sha256::digest(&binding_bytes).to_vec();
    let (transaction_id, event_id) = match time {
        MoveTime::Now(_) => {
            let ids=sqlx::query("SELECT game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id").fetch_one(&mut **tx).await?;
            (
                uuid(ids.try_get("transaction_id")?)?,
                uuid(ids.try_get("event_id")?)?,
            )
        }
        // The player was answered with these ids and places. They may not differ now.
        MoveTime::Before { prepared, .. } => {
            // Memory moves gear only between a slot and the main backpack.
            if nested_source_parent.is_some()
                || managed_destination.is_some()
                || hand_displacement.is_some()
            {
                return Err(rejected("equipment result differs from memory"));
            }
            let replaced = swap
                .as_ref()
                .map(|(old, target)| (old.item_instance_id, *target));
            prepared.ids(ordinal, replaced)?
        }
    };
    let removed_from_equipment = item
        .filter(|_| from.is_some())
        .into_iter()
        .chain(swap.iter().map(|(old, _)| old.item_instance_id))
        .chain(
            hand_displacement
                .iter()
                .map(|(old, _)| old.item_instance_id),
        )
        .collect::<Vec<_>>();
    if let MoveTime::Now(Some(debits)) = time
        && !removed_from_equipment.is_empty()
    {
        let changes = debits(&removed_from_equipment);
        if !changes.is_empty() {
            // The checkpoint trigger validates the exact still-worn occurrence.
            // The same commit moves custody and persists that final debit.
            super::imbuement::write_checkpoint_in_transaction(
                tx,
                &authority.fence,
                transaction_id,
                &changes,
            )
            .await?;
        }
    }
    let moved_at = match time {
        MoveTime::Now(_) => None,
        MoveTime::Before { at, .. } => Some(queued::stored_moment(tx, actual.character, at).await?),
    };
    // Legacy commands keep their original binding. The optional nested source
    // parent is NULL on those receipts; a swap also binds its second member.
    let statement = if swap.is_some() {
        "INSERT INTO game_character_equipment_receipts(transaction_id,event_id,character_id,game_session_id,command_id,connection_generation,lease_generation,world_id,channel_id,scope_generation,content_digest,revision_before,revision_after,mode_before,mode_after,operation,item_instance_id,state_revision_before,from_slot,to_slot,backpack_item_instance_id,backpack_ordinal,binding,intent,swap_item_instance_id,swap_state_revision_before,swap_backpack_ordinal,nested_source_parent_item_instance_id,moved_at_unix_ms) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,$6::text::numeric,$7::text::numeric,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10::text::numeric,$11,$12::text::numeric,$13::text::numeric,$14,$15,$16,CASE WHEN $17::bytea IS NULL THEN NULL ELSE encode($17,'hex')::uuid END,$18::text::numeric,$19,$20,CASE WHEN $21::bytea IS NULL THEN NULL ELSE encode($21,'hex')::uuid END,$22::text::numeric,$23,$24,CASE WHEN $25::bytea IS NULL THEN NULL ELSE encode($25,'hex')::uuid END,$26::text::numeric,$27::text::numeric,CASE WHEN $28::bytea IS NULL THEN NULL ELSE encode($28,'hex')::uuid END,$29)"
    } else {
        "INSERT INTO game_character_equipment_receipts(transaction_id,event_id,character_id,game_session_id,command_id,connection_generation,lease_generation,world_id,channel_id,scope_generation,content_digest,revision_before,revision_after,mode_before,mode_after,operation,item_instance_id,state_revision_before,from_slot,to_slot,backpack_item_instance_id,backpack_ordinal,binding,intent,nested_source_parent_item_instance_id,moved_at_unix_ms) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,$6::text::numeric,$7::text::numeric,encode($8,'hex')::uuid,encode($9,'hex')::uuid,$10::text::numeric,$11,$12::text::numeric,$13::text::numeric,$14,$15,$16,CASE WHEN $17::bytea IS NULL THEN NULL ELSE encode($17,'hex')::uuid END,$18::text::numeric,$19,$20,CASE WHEN $21::bytea IS NULL THEN NULL ELSE encode($21,'hex')::uuid END,$22::text::numeric,$23,$24,CASE WHEN $25::bytea IS NULL THEN NULL ELSE encode($25,'hex')::uuid END,$26)"
    };
    let query = sqlx::query(statement)
        .bind(transaction_id.as_slice())
        .bind(event_id.as_slice())
        .bind(actual.character.as_slice())
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .bind(authority.fence.connection_generation.get().to_string())
        .bind(authority.fence.character_lease_generation.to_string())
        .bind(authority.world.as_slice())
        .bind(authority.channel.as_slice())
        .bind(authority.fence.scope_ownership_generation.get().to_string())
        .bind(authority.content_digest.as_slice())
        .bind(actual.revision.to_string())
        .bind(next.to_string())
        .bind(actual.combat_mode.map(CombatMode::code))
        .bind(mode.map(CombatMode::code))
        .bind(operation)
        .bind(item.map(|v| v.to_vec()))
        .bind(item_revision.map(|v| v.to_string()))
        .bind(from.map(i16::from))
        .bind(to.map(i16::from))
        .bind(parent.map(|v| v.to_vec()))
        .bind(ordinal.map(|v| v.to_string()))
        .bind(&binding)
        .bind(&binding_bytes);
    let query = if let Some((old, replacement)) = &swap {
        query
            .bind(old.item_instance_id.as_slice())
            .bind(old.state_revision.to_string())
            .bind(replacement.to_string())
    } else {
        query
    };
    query
        .bind(nested_source_parent.map(|id| id.to_vec()))
        .bind(moved_at)
        .execute(&mut **tx)
        .await?;
    if let Some((old, replacement)) = &hand_displacement {
        // Capture the exact still-equipped predecessor before either hand is changed.
        sqlx::query("INSERT INTO game_equipment_hand_displacements(transaction_id,item_instance_id,from_slot,state_revision_before,backpack_ordinal,quantity_before) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4::text::numeric,$5::text::numeric,$6)")
            .bind(transaction_id.as_slice()).bind(old.item_instance_id.as_slice()).bind(i16::from(old.slot))
            .bind(old.state_revision.to_string()).bind(replacement.to_string()).bind(i64::from(old.quantity)).execute(&mut **tx).await?;
        sqlx::query("DELETE FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid")
            .bind(actual.character.as_slice()).bind(old.item_instance_id.as_slice()).execute(&mut **tx).await?;
        sqlx::query("UPDATE game_item_instances SET last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid")
            .bind(transaction_id.as_slice()).bind(old.item_instance_id.as_slice()).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,encode($6,'hex')::uuid)")
            .bind(actual.character.as_slice()).bind(parent.ok_or(rejected("equipment parent"))?.as_slice()).bind(old.item_instance_id.as_slice())
            .bind(authority.world.as_slice()).bind(replacement.to_string()).bind(transaction_id.as_slice()).execute(&mut **tx).await?;
    }
    if let Some(item) = item {
        if to.is_some() && nested_source_parent.is_some() {
            sqlx::query("DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(item.as_slice()).execute(&mut **tx).await?;
        } else if to.is_some() {
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).execute(&mut **tx).await?;
        } else {
            sqlx::query("DELETE FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid").bind(actual.character.as_slice()).bind(item.as_slice()).execute(&mut **tx).await?;
        }
        if let Some((old, replacement)) = &swap {
            sqlx::query("DELETE FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND slot=$2 AND item_instance_id=encode($3,'hex')::uuid")
                .bind(actual.character.as_slice()).bind(i16::from(old.slot)).bind(old.item_instance_id.as_slice()).execute(&mut **tx).await?;
            sqlx::query("UPDATE game_item_instances SET last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid")
                .bind(transaction_id.as_slice()).bind(old.item_instance_id.as_slice()).execute(&mut **tx).await?;
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,encode($6,'hex')::uuid)")
                .bind(actual.character.as_slice()).bind(parent.ok_or(rejected("equipment parent"))?.as_slice()).bind(old.item_instance_id.as_slice()).bind(authority.world.as_slice()).bind(replacement.to_string()).bind(transaction_id.as_slice()).execute(&mut **tx).await?;
        }
        sqlx::query("UPDATE game_item_instances SET last_transaction_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid").bind(transaction_id.as_slice()).bind(item.as_slice()).execute(&mut **tx).await?;
        if let Some(slot) = to {
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid)").bind(actual.character.as_slice()).bind(i16::from(slot)).bind(item.as_slice()).bind(authority.world.as_slice()).bind(transaction_id.as_slice()).execute(&mut **tx).await?;
        } else if let Some((destination, next_ordinal)) = managed_destination {
            sqlx::query("INSERT INTO game_item_nested_entries(parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,encode($5,'hex')::uuid)")
                .bind(destination.as_slice()).bind(item.as_slice()).bind(authority.world.as_slice())
                .bind(next_ordinal.to_string()).bind(transaction_id.as_slice()).execute(&mut **tx).await?;
        } else {
            sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,encode($6,'hex')::uuid)").bind(actual.character.as_slice()).bind(parent.ok_or(rejected("equipment parent"))?.as_slice()).bind(item.as_slice()).bind(authority.world.as_slice()).bind(ordinal.ok_or(rejected("equipment ordinal"))?.to_string()).bind(transaction_id.as_slice()).execute(&mut **tx).await?;
        }
    }
    sqlx::query("UPDATE game_character_equipment_state SET revision=$1::text::numeric,combat_mode=$2,last_transaction_id=encode($3,'hex')::uuid WHERE character_id=encode($4,'hex')::uuid").bind(next.to_string()).bind(mode.map(CombatMode::code)).bind(transaction_id.as_slice()).bind(actual.character.as_slice()).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_audit_outbox(event_id,transaction_id,envelope) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3)").bind(event_id.as_slice()).bind(transaction_id.as_slice()).bind(binding_bytes).execute(&mut **tx).await?;
    Ok(EquipmentReceipt {
        transaction_id,
        event_id,
        revision_after: next,
        replayed: false,
        newly_equipped,
        removed_from_equipment,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    #[test]
    fn source_combat_modes_require_explicit_supported_owner_code() {
        assert_eq!(
            CombatMode::from_code(1).expect("attack").attack_factor(),
            1.0
        );
        assert_eq!(
            CombatMode::from_code(2).expect("balanced").attack_factor(),
            0.75
        );
        assert_eq!(
            CombatMode::from_code(3).expect("defense").attack_factor(),
            0.5
        );
        for unknown in [0, 4, -1] {
            assert!(CombatMode::from_code(unknown).is_err());
        }
    }
    #[test]
    fn equipment_snapshot_equality_tracks_owner_item_and_content_revisions() {
        let original = EquipmentSnapshot {
            character: [1; 16],
            content_digest: [2; 32],
            character_revision: 4,
            revision: 7,
            combat_mode: None,
            items: vec![],
        };
        for changed_field in 0..4 {
            let mut changed = original.clone();
            match changed_field {
                0 => changed.character_revision += 1,
                1 => changed.revision += 1,
                2 => changed.content_digest = [3; 32],
                _ => changed.combat_mode = Some(CombatMode::Attack),
            }
            assert_ne!(original, changed);
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawCastDurableFacts {
    pub learned: std::collections::BTreeSet<String>,
    pub account: [u8; 16],
    pub loyalty_points: u32,
    pub equipment: EquipmentSnapshot,
    pub build: super::character_build::DurableBuildState,
    pub level: u32,
    pub command: CommandRef,
    pub fence: CurrentCharacterItemFence,
}

pub async fn read_raw_cast_facts_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
) -> Result<RawCastDurableFacts> {
    let command = authority
        .command
        .ok_or_else(|| rejected("cast read needs actual command"))?;
    let raw = read_lifecycle_facts_in_transaction(tx, authority).await?;
    let learned =
        super::character_known_spells::read_known_spells_in_transaction(tx, raw.fence.character_id)
            .await?;
    Ok(RawCastDurableFacts {
        learned,
        account: raw.account,
        loyalty_points: raw.loyalty_points,
        equipment: raw.equipment,
        build: raw.build,
        level: raw.level,
        fence: raw.fence,
        command,
    })
}
async fn read_lifecycle_facts_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
) -> Result<RawLifecycleDurableFacts> {
    let equipment = read_equipment_in_transaction(tx, authority).await?;
    lifecycle_facts_beside(tx, authority.account, authority.fence, equipment, true).await
}
/// The account, the build and the level beside `equipment`. `lock` keeps the build and the level
/// for the transaction; a read of one snapshot takes no lock.
async fn lifecycle_facts_beside(
    tx: &mut Transaction<'_, Postgres>,
    account: [u8; 16],
    fence: CurrentCharacterItemFence,
    equipment: EquipmentSnapshot,
    lock: bool,
) -> Result<RawLifecycleDurableFacts> {
    let loyalty: i64 = sqlx::query_scalar("SELECT COALESCE((SELECT loyalty_points FROM game_account_loyalty_projections WHERE account_id=encode($1,'hex')::uuid),0)")
        .bind(account.as_slice()).fetch_one(&mut **tx).await?;
    let loyalty_points = u32::try_from(loyalty).map_err(|_| rejected("corrupt account loyalty"))?;
    let build_sql = concat!(
        "SELECT b.*, ",
        durable_build_binding_column!(),
        " FROM game_character_build_state b WHERE b.character_id=encode($1,'hex')::uuid FOR SHARE OF b",
    );
    let row = sqlx::query(if lock {
        build_sql
    } else {
        build_sql.trim_end_matches(" FOR SHARE OF b")
    })
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(EquipmentError::Rejected("current classed Character build"))?;
    let build = super::character_build::DurableBuildState::stored_with_mana_policy(&row)
        .map_err(|_| EquipmentError::Rejected("invalid Character build"))?;
    let level_sql = "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid FOR SHARE";
    let level: Option<i64> = sqlx::query_scalar(if lock {
        level_sql
    } else {
        level_sql.trim_end_matches(" FOR SHARE")
    })
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    // D88 bootstrap-only state (Crystal 201189f8 schema.sql:76,80): familiar Login
    // runs before policy-bound progression initialization. Match the verified creation
    // seed only; a trained build without its progression remains an integrity refusal.
    let level = match level {
        Some(level) => level,
        None if super::character_build::DurableBuildState::new(
            build.vocation(),
            (0, 0),
            [(10, 0); 7],
        )
        .is_ok_and(|seed| seed == build) =>
        {
            i64::from(super::character_progression::INITIAL_CHARACTER_LEVEL)
        }
        None => return Err(EquipmentError::Rejected("current Character level")),
    };
    let level =
        u32::try_from(level).map_err(|_| EquipmentError::Rejected("Character level bound"))?;
    Ok(RawLifecycleDurableFacts {
        account,
        loyalty_points,
        equipment,
        build,
        level,
        fence,
    })
}
#[allow(clippy::too_many_arguments)]
pub async fn load_raw_cast_facts_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: CommandRef,
    content_digest: [u8; 32],
) -> Result<RawCastDurableFacts> {
    let authority =
        assert_equipment_fence_in_transaction(tx, recovery, node, fence, command, content_digest)
            .await?;
    read_raw_cast_facts_in_transaction(tx, &authority).await
}
impl DurabilityRoot {
    pub async fn read_cast_durable_facts(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content_digest: [u8; 32],
    ) -> Result<RawCastDurableFacts> {
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return activity_read::read_cast(self, recovery, node, fence, command, content_digest)
                .await;
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("equipment recovery root"))?;
        let node = node.clone();
        let fence = *fence;
        self.issue_owned_pass_in_turn(own_keys(&fence))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let facts = load_raw_cast_facts_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        command,
                        content_digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(facts)
                })
            })
            .await
            .map_err(EquipmentError::from)
    }
}

/// Immutable SQL observations; no command or authority is fabricated for STEP/login/ticks.
#[derive(Debug, Clone)]
pub struct RawLifecycleDurableFacts {
    pub account: [u8; 16],
    pub loyalty_points: u32,
    pub equipment: EquipmentSnapshot,
    pub build: super::character_build::DurableBuildState,
    pub level: u32,
    pub fence: CurrentCharacterItemFence,
}
#[derive(Debug, Clone)]
pub struct MovementEquipmentSnapshot {
    fence: CurrentCharacterItemFence,
    equipment: EquipmentSnapshot,
    imbuements: Vec<super::imbuement::EquippedImbuement>,
}
impl MovementEquipmentSnapshot {
    async fn read(
        tx: &mut Transaction<'_, Postgres>,
        fence: CurrentCharacterItemFence,
        equipment: EquipmentSnapshot,
    ) -> std::result::Result<Self, DurabilityError> {
        let imbuements = super::imbuement::read_worn_in_transaction(
            tx,
            fence.character_id,
            fence.runtime_scope.world_id(),
        )
        .await?;
        Ok(Self {
            fence,
            equipment,
            imbuements,
        })
    }

    pub fn imbuements(&self) -> &[super::imbuement::EquippedImbuement] {
        &self.imbuements
    }

    pub fn fence(&self) -> &CurrentCharacterItemFence {
        &self.fence
    }
    pub fn equipment(&self) -> &EquipmentSnapshot {
        &self.equipment
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        fence: CurrentCharacterItemFence,
        equipment: EquipmentSnapshot,
        imbuements: Vec<super::imbuement::EquippedImbuement>,
    ) -> Self {
        Self {
            fence,
            equipment,
            imbuements,
        }
    }

    /// The next value of this snapshot after one committed imbuement checkpoint.
    ///
    /// `None` unless every debit starts from the exact stored time of one row here and leaves
    /// that row alive: a missing row, another predecessor or an expiry needs a new read.
    #[must_use]
    pub fn with_imbuement_debits(
        &self,
        debits: &[super::imbuement::ImbuementElapsed],
    ) -> Option<Self> {
        let mut next = self.clone();
        for debit in debits {
            let row = next.imbuements.iter_mut().find(|row| {
                sqlx::types::Uuid::from_bytes(row.occurrence).to_string() == debit.occurrence
                    && sqlx::types::Uuid::from_bytes(row.item).to_string() == debit.item
            })?;
            if row.remaining_ms != debit.before_ms || debit.after_ms == 0 {
                return None;
            }
            row.remaining_ms = debit.after_ms;
        }
        Some(next)
    }
}
impl DurabilityRoot {
    /// Advisory equipment for a movement forecast. All proofs and item rows
    /// are read from one snapshot without queuing behind gameplay writers.
    pub async fn observe_movement_equipment(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        session: crate::foundation::GameSessionId,
        content_digest: [u8; 32],
    ) -> Result<MovementEquipmentSnapshot> {
        use super::character_progression::observe_fenced_root;
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("equipment recovery root"))?;
        let node = node.clone();
        let store = super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.run_pooled_read(&mut (), move |connection, deadline, ()| Box::pin(async move {
            let mut tx = super::db::begin_observation_transaction(connection, deadline).await?;
            super::character_authority::observe_recovery_fence(&mut tx, &record).await?;
            let current = store.current_session_in_transaction(&mut tx, session).await?;
            if current.session_state() != crate::foundation::GameSessionState::Active {
                return Ok(Err(rejected("equipment active session")));
            }
            let fence = CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                game_session_id: session,
                connection_generation: current.current_connection_generation(),
                character_lease_generation: current.current_character_lease().generation(),
                runtime_scope: current.current_runtime_scope(),
                scope_ownership_generation: current.current_scope_generation(),
            };
            let Ok(root) = observe_fenced_root(&mut tx, &fence, None, &node).await? else {
                return Ok(Err(rejected("equipment observation fence")));
            };
            let world = fence.runtime_scope.world_id();
            let digest: Option<Vec<u8>> = match fence.runtime_scope {
                crate::foundation::RuntimeScopeRefV1::Channel { channel_id, .. } => {
                    caster_observation::active_digest(&mut tx, world.as_bytes(), channel_id.as_bytes()).await?
                }
                crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. } => {
                    sqlx::query_scalar("SELECT e.destination_server_artifact_digest FROM game_activity_handoff_groups g JOIN game_activity_handoff_participants p USING(handoff_id,world_id) JOIN game_activity_runtime_entries e USING(handoff_id) WHERE g.world_id=encode($1,'hex')::uuid AND g.instance_id=encode($2,'hex')::uuid AND g.state=2 AND p.character_id=encode($3,'hex')::uuid AND p.destination_game_session_id=encode($4,'hex')::uuid")
                        .bind(world.as_bytes().as_slice()).bind(instance_id.as_slice())
                        .bind(fence.character_id.as_bytes().as_slice()).bind(session.as_bytes().as_slice())
                        .fetch_optional(&mut *tx).await?
                }
            };
            if digest.as_deref() != Some(content_digest.as_slice()) {
                return Ok(Err(rejected("equipment observation content")));
            }
            let result = async {
                let equipment = equipment_snapshot(&mut tx, &fence, content_digest, root.revision, false).await?;
                Ok(MovementEquipmentSnapshot::read(&mut tx, fence, equipment).await?)
            }.await;
            tx.rollback().await?;
            Ok(result)
        })).await?
    }

    pub async fn read_movement_equipment(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        content_digest: [u8; 32],
    ) -> Result<MovementEquipmentSnapshot> {
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return activity_read::read(self, recovery, node, fence, content_digest).await;
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("equipment recovery root"))?;
        let node = node.clone();
        let fence = *fence;
        self.issue_owned_pass_in_turn(own_keys(&fence))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let equipment = read_current_equipment_snapshot_in_transaction(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        content_digest,
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let movement =
                        MovementEquipmentSnapshot::read(&mut tx, fence, equipment).await?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(movement)
                })
            })
            .await
            .map_err(EquipmentError::from)
    }
    pub async fn read_lifecycle_durable_facts(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::character_progression::CurrentCharacterGameplayFence,
        content_digest: [u8; 32],
    ) -> Result<RawLifecycleDurableFacts> {
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return activity_read::read_lifecycle(self, recovery, node, fence, content_digest)
                .await;
        }
        if self.has_read_connections() {
            return self
                .observe_lifecycle_durable_facts(recovery, node, fence, content_digest)
                .await
                .map_err(EquipmentError::from);
        }
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("equipment recovery root"))?;
        let node = node.clone();
        let gameplay = *fence;
        let fence = CurrentCharacterItemFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
        };
        self.issue_owned_pass_in_turn(own_keys(&fence))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx =
                        super::db::begin_background_sensitive_transaction(holder, deadline).await?;
                    let authority = assert_current_equipment_with_revision(
                        &mut tx,
                        &record,
                        &node,
                        &fence,
                        None,
                        content_digest,
                        Some(gameplay.expected_character_revision),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if authority.character_revision != gameplay.expected_character_revision.get() {
                        return Err(DurabilityError::Unavailable);
                    }
                    let facts = read_lifecycle_facts_in_transaction(&mut tx, &authority)
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(facts)
                })
            })
            .await
            .map_err(EquipmentError::from)
    }
}

impl DurabilityRoot {
    /// Legitimate first-entry owner bootstrap: proves the actual committed FreshAdmission
    /// receipt and independently current recovery/session/root/scope/Content in the same TX.
    /// Pre-equipment storage has only inventory/ground/house custody; no hand slot is inferred.
    pub async fn initialize_admission_equipment(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        content_digest: [u8; 32],
        operation: &crate::foundation::fresh_admission_durability::FreshAdmissionOperationV1,
    ) -> Result<EquipmentSnapshot> {
        let record = recovery
            .record_for(self)
            .map_err(|_| rejected("equipment recovery root"))?;
        let node = node.clone();
        let fence = *fence;
        let replay_key = operation.authorization.facts.replay_key().to_bytes();
        if operation.authorization.candidate_session != fence.game_session_id {
            return Err(rejected("equipment admission session binding"));
        }
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline|Box::pin(async move {
            let mut tx=super::db::begin_semantic_transaction(holder,deadline).await?;
            let authority=assert_current_equipment_in_transaction(&mut tx,&record,&node,&fence,None,content_digest)
                .await.map_err(|error| admission_equipment_unavailable("assert_current", error))?;
            let committed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_durability_fresh_admission_receipts WHERE replay_key=$1 AND game_session_id=encode($2,'hex')::uuid AND character_id=encode($3,'hex')::uuid AND account_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid AND channel_id=encode($6,'hex')::uuid AND character_lease_generation=$7::text::numeric AND scope_ownership_generation=$8::text::numeric)")
                .bind(replay_key.as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(fence.character_id.as_bytes().as_slice()).bind(authority.account.as_slice())
                .bind(authority.world.as_slice()).bind(authority.channel.as_slice())
                .bind(fence.character_lease_generation.to_string()).bind(fence.scope_ownership_generation.get().to_string())
                .fetch_one(&mut *tx).await?;
            if !committed {return Err(admission_equipment_unavailable("admission_receipt", rejected("equipment committed admission receipt absent")));}
            initialize_equipment_in_transaction(&mut tx,&authority).await.map_err(|error| admission_equipment_unavailable("initialize", error))?;
            let equipment=read_equipment_in_transaction(&mut tx,&authority).await.map_err(|error| admission_equipment_unavailable("read", error))?;
            super::db::commit_semantic_transaction(tx,deadline).await?; Ok(equipment)
        })).await.map_err(EquipmentError::from)
    }
}

/// EQUIP-WIRE-1 (ITEM-MOVE-WIRE-1 §4): why one live equipment move did not commit. Nothing was
/// written: the transaction rolled back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentMoveRefusal {
    /// The item is no longer where the command saw it.
    Stale,
    NoBackpack,
    NoRoom,
    /// A wrong slot, a hands conflict, a container or unknown equipment semantics.
    SlotMismatch,
    /// The level or vocation of the item's pattern.
    RequirementNotMet,
    /// Legacy refusal retained for existing wire adapters. Whole different-definition items and
    /// known non-stackable same-definition items swap; unknown/stack merging stays closed.
    Occupied,
    /// The item is timed (duration or charges, or conflicting timed content). An equip makes a
    /// timed item live in its slot (ITEM-MOVE-WIRE-1 §4, TIMED-ITEM-0B §5.1), and the Game node
    /// hosts no timed lane yet, so it never enters a slot here.
    TimedNotHosted,
    Rejected,
}

/// The Content an equipment move reads besides the slot claims of [`EquipmentPolicyLookup`].
pub trait EquipmentMoveContent: EquipmentPolicyLookup + Sync {
    /// Qualified full budget for D2; absent for definitions without a hosted timed budget.
    fn full_timed_values(
        &self,
        _definition: &super::item_mint::TypedDefinitionRef,
    ) -> Option<crate::domain::timed_item::TimedValues> {
        None
    }
    /// True only when the definition is known to carry no `container` semantics.
    fn is_plain_item(&self, production_key: &str, revision_ref: &str) -> bool;
    fn is_quiver_item(&self, _production_key: &str, _revision_ref: &str) -> bool {
        false
    }
    fn is_ammunition_item(&self, _production_key: &str, _revision_ref: &str) -> bool {
        false
    }

    /// True unless the definition is known to have no timed field (`temporal` active-time
    /// budget or `charges`); unknown or conflicting timed content is timed.
    fn is_timed_item(&self, production_key: &str, revision_ref: &str) -> bool;
    /// The immutable definition has an absolute lifetime. The writer still
    /// requires this exact ItemInstance's original pending deadline proof.
    fn supports_absolute_deadline(&self, _production_key: &str, _revision_ref: &str) -> bool {
        false
    }

    /// The exact definition's inventory-admitted class in this same Content generation.
    /// Unknown never permits a same-definition exchange; stacks need the separate merge shape.
    fn equipment_stack_class(
        &self,
        production_key: &str,
        revision_ref: &str,
    ) -> super::item_transfer::ItemStackClass;
}

/// One equip (`to_slot`) or unequip (`from_slot`) of a whole item by durable slot code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentMove {
    pub item: [u8; 16],
    pub from_slot: Option<u8>,
    pub to_slot: Option<u8>,
}

/// What a committed receipt of one CommandRef says about the equipment owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentMoveReplay {
    /// No equipment receipt exists for the CommandRef.
    Absent,
    /// The CommandRef committed one item move of this Character.
    Moved,
    /// The CommandRef committed something else, or for another Character.
    Conflicting,
}

/// The event, destination slot and definition of a committed equip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedEquip {
    pub event_id: [u8; 16],
    pub slot: u8,
    pub definition: TypedDefinitionRef,
}

/// The §4 result of a rejection the owner raised inside the transaction.
fn move_refusal(reason: &'static str) -> EquipmentMoveRefusal {
    match reason {
        "stale equipment snapshot"
        | "equipment actual live item"
        | "equipment source is not direct backpack entry"
        | "equipment source exact slot" => EquipmentMoveRefusal::Stale,
        "equipment requires actual backpack" => EquipmentMoveRefusal::NoBackpack,
        "equipment backpack capacity" => EquipmentMoveRefusal::NoRoom,
        "equipment minimum level"
        | "equipment vocation requirement"
        | "equipment actual vocation" => EquipmentMoveRefusal::RequirementNotMet,
        "equipment occupancy conflict" | "equipment swap container semantics" => {
            EquipmentMoveRefusal::SlotMismatch
        }
        "equipment swap timed not hosted" => EquipmentMoveRefusal::TimedNotHosted,
        _ => EquipmentMoveRefusal::Rejected,
    }
}

/// An owner error inside the move transaction: a rejection or an integrity violation is a known
/// refusal (nothing committed); any other database error leaves the connection's outcome to the
/// replay, so it is unavailable.
fn move_error(error: EquipmentError) -> std::result::Result<EquipmentMoveRefusal, DurabilityError> {
    match error {
        EquipmentError::Rejected(reason) => Ok(move_refusal(reason)),
        EquipmentError::Database(sqlx::Error::Database(database))
            if database.code().is_some_and(|code| code.starts_with("23")) =>
        {
            Ok(EquipmentMoveRefusal::Rejected)
        }
        EquipmentError::Database(_) => Err(DurabilityError::Unavailable),
        EquipmentError::Durability(error) => Err(error),
    }
}

/// The checks of §4 that the owner's apply does not make, decided on the snapshot and the item
/// row of the same transaction before it: known plain, non-timed source and displaced items.
/// Slot claims, requirements and other hand/group conflicts are still checked by apply.
async fn precheck_move(
    tx: &mut Transaction<'_, Postgres>,
    authority: &EquipmentAuthority,
    snapshot: &EquipmentSnapshot,
    content: &impl EquipmentMoveContent,
    request: EquipmentMove,
) -> Result<Option<EquipmentMoveRefusal>> {
    match (request.from_slot, request.to_slot) {
        (Some(from), None) => Ok((!snapshot
            .items
            .iter()
            .any(|item| item.item_instance_id == request.item && item.slot == from))
        .then_some(EquipmentMoveRefusal::Stale)),
        (None, Some(to)) => {
            let Some(row) = sqlx::query("SELECT definition_production_key,definition_revision_ref FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND lifecycle=1")
                .bind(request.item.as_slice()).bind(authority.world.as_slice()).fetch_optional(&mut **tx).await?
            else {
                return Ok(Some(EquipmentMoveRefusal::Stale));
            };
            let key: String = row.try_get("definition_production_key")?;
            let revision: String = row.try_get("definition_revision_ref")?;
            let Some(policy) = content.equipment_policy(&key, &revision) else {
                return Ok(Some(EquipmentMoveRefusal::SlotMismatch));
            };
            let quiver = content.is_quiver_item(&key, &revision) && matches!(to, 6 | 10);
            if claims(&policy, to).is_err()
                || (!quiver
                    && (policy.container_capacity().is_some()
                        || !content.is_plain_item(&key, &revision)))
            {
                return Ok(Some(EquipmentMoveRefusal::SlotMismatch));
            }
            let contents: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)")
                .bind(request.item.as_slice()).fetch_one(&mut **tx).await?;
            if contents && !quiver {
                return Ok(Some(EquipmentMoveRefusal::SlotMismatch));
            }
            if quiver {
                let rows=sqlx::query("SELECT i.definition_production_key,i.definition_revision_ref FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY i.item_instance_id LIMIT 21 FOR UPDATE OF i")
                    .bind(request.item.as_slice()).fetch_all(&mut **tx).await?;
                if rows.len()>20 || rows.iter().any(|row| {
                    let key=row.try_get::<String,_>("definition_production_key");let revision=row.try_get::<String,_>("definition_revision_ref");
                    !matches!((key,revision),(Ok(key),Ok(revision)) if content.is_ammunition_item(&key,&revision))
                }) {return Ok(Some(EquipmentMoveRefusal::SlotMismatch));}
            }
            if unhosted_timed_item(tx, content, request.item, &key, &revision).await? {
                return Ok(Some(EquipmentMoveRefusal::TimedNotHosted));
            }
            if let Some(old) = snapshot.items.iter().find(|item| item.slot == to) {
                if !content
                    .is_quiver_item(&old.definition.production_key, &old.definition.revision_ref)
                    && !content
                        .is_plain_item(&old.definition.production_key, &old.definition.revision_ref)
                {
                    return Ok(Some(EquipmentMoveRefusal::SlotMismatch));
                }
                if unhosted_timed_item(
                    tx,
                    content,
                    old.item_instance_id,
                    &old.definition.production_key,
                    &old.definition.revision_ref,
                )
                .await?
                {
                    return Ok(Some(EquipmentMoveRefusal::TimedNotHosted));
                }
            }
            Ok(None)
        }
        _ => Ok(Some(EquipmentMoveRefusal::Rejected)),
    }
}

/// EQUIP-WIRE-1: the per-CommandRef serialization point of the live equipment move writer and
/// its replay read (the `lock_cause` pattern of `item_transfer.rs`), held to the end of the
/// transaction.
async fn lock_equipment_command(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
) -> std::result::Result<(), sqlx::Error> {
    let mut key = Vec::with_capacity(24);
    key.extend_from_slice(command.game_session_id().as_bytes());
    key.extend_from_slice(&command.command_id().get().to_be_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:equipment-move:' || encode($1, 'hex'), 0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The receipt of `command` read under its lock: `None` when absent, the replayed receipt when
/// it is this Character's same item move, and a refusal when it is anything else.
async fn committed_move(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    character: [u8; 16],
    intent: &EquipmentIntent,
) -> Result<Option<std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>>> {
    let Some(row) = sqlx::query("SELECT transaction_id::text,event_id::text,revision_after::text,character_id::text,operation,intent FROM game_character_equipment_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric(20,0)")
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .fetch_optional(&mut **tx)
        .await?
    else {
        return Ok(None);
    };
    let stored: serde_json::Value = serde_json::from_slice(&row.try_get::<Vec<u8>, _>("intent")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let same = uuid(row.try_get("character_id")?)? == character
        && row.try_get::<i16, _>("operation")? == 1
        && stored.get("character") == Some(&json!(character))
        && stored.get("intent") == Some(&json!(intent));
    if !same {
        return Ok(Some(Err(EquipmentMoveRefusal::Rejected)));
    }
    Ok(Some(Ok(EquipmentReceipt {
        transaction_id: uuid(row.try_get("transaction_id")?)?,
        event_id: uuid(row.try_get("event_id")?)?,
        revision_after: number(row.try_get("revision_after")?)?,
        replayed: true,
        newly_equipped: None,
        removed_from_equipment: Vec::new(),
    })))
}

#[cfg(feature = "test-support")]
tokio::task_local! {
    static LOSE_EQUIPMENT_MOVE_ACK: std::cell::Cell<bool>;
}

/// Lose the reply to one committed equipment write, after PostgreSQL commits it.
#[cfg(feature = "test-support")]
pub async fn with_lost_equipment_move_ack<F: std::future::Future>(
    operation: F,
) -> (F::Output, bool) {
    LOSE_EQUIPMENT_MOVE_ACK
        .scope(std::cell::Cell::new(false), async {
            let outcome = operation.await;
            (outcome, LOSE_EQUIPMENT_MOVE_ACK.with(std::cell::Cell::get))
        })
        .await
}

impl DurabilityRoot {
    /// EQUIP-WIRE-1: one equip or unequip of command type 9 in one semantic transaction under the
    /// current item fence of `command` and the active Content `content` pins: the owner's
    /// authority, its snapshot, the §4 prechecks and [`apply_equipment_in_transaction`], then the
    /// commit. `Ok(Err(_))` is a refusal that wrote nothing; `Err(_)` leaves the outcome to the
    /// replay ([`Self::read_equipment_move_receipt`]). `CharacterRevision` never advances.
    pub async fn commit_equipment_move<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: EquipmentMove,
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        self.commit_equipment_intent(
            recovery,
            node,
            fence,
            (command, None),
            content,
            (
                EquipmentIntent::Move {
                    item: request.item,
                    from_slot: request.from_slot,
                    to_slot: request.to_slot,
                },
                None,
            ),
        )
        .await
    }

    /// Command 9 under a named House fence. The origin only qualifies the
    /// equipment content pin and receipt's Channel field.
    #[allow(
        clippy::too_many_arguments,
        reason = "the fenced equipment inputs plus the House origin"
    )]
    pub async fn commit_house_equipment_move<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: EquipmentMove,
        origin_channel: [u8; 16],
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        self.commit_equipment_intent(
            recovery,
            node,
            fence,
            (command, Some(origin_channel)),
            content,
            (
                EquipmentIntent::Move {
                    item: request.item,
                    from_slot: request.from_slot,
                    to_slot: request.to_slot,
                },
                None,
            ),
        )
        .await
    }

    /// Capability 180: selection and custody commit share the equipment owner transaction.
    pub async fn commit_hotkey_equipment<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        selection: (super::item_mint::TypedDefinitionRef, u8),
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        self.commit_hotkey_equipment_tiered(
            recovery, node, fence, command, content, selection, None,
        )
        .await
    }

    /// Capability 485: the carried selection matches definition and exact upgrade tier.
    #[allow(
        clippy::too_many_arguments,
        reason = "the fenced equipment inputs plus the capability 485 tier"
    )]
    pub async fn commit_hotkey_equipment_tiered<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        selection: (super::item_mint::TypedDefinitionRef, u8),
        upgrade_tier: Option<u8>,
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        self.commit_equipment_intent(
            recovery,
            node,
            fence,
            (command, None),
            content,
            (
                EquipmentIntent::Hotkey {
                    definition: selection.0,
                    slot: selection.1,
                    upgrade_tier,
                },
                None,
            ),
        )
        .await
    }

    /// Legacy hotkey capability keeps exact direct-source selection and shares hand swapping.
    pub async fn commit_hotkey_equipment_move<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: &C,
        request: EquipmentMove,
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        self.commit_equipment_intent(
            recovery,
            node,
            fence,
            (command, None),
            content,
            (
                EquipmentIntent::HotkeyMove {
                    item: request.item,
                    from_slot: request.from_slot,
                    to_slot: request.to_slot,
                },
                None,
            ),
        )
        .await
    }

    /// The composed equipment owner supplies its clock after the writer has fenced custody.
    async fn commit_equipment_intent<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        (command, house_origin): (CommandRef, Option<[u8; 16]>),
        content: &C,
        (intent, imbuement_debits): (EquipmentIntent, Option<&EquipmentImbuementDebits<'_>>),
    ) -> std::result::Result<
        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
        DurabilityError,
    > {
        use super::CheckoutOutcome;
        match self
            .checkout_equipment_intent(
                recovery,
                node,
                fence,
                (command, house_origin),
                content,
                (intent, imbuement_debits),
            )
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(result) => Ok(result),
            CheckoutOutcome::Busy(busy) => Err(DurabilityError::HolderBusy(busy)),
            CheckoutOutcome::Failed(error) => Err(error),
        }
    }

    pub async fn checkout_equipment_intent<C: EquipmentMoveContent>(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &CurrentCharacterItemFence,
        (command, house_origin): (CommandRef, Option<[u8; 16]>),
        content: &C,
        (intent, imbuement_debits): (EquipmentIntent, Option<&EquipmentImbuementDebits<'_>>),
    ) -> super::CheckoutResult<std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>> {
        use super::{CheckoutOutcome, CheckoutResult};
        if matches!(&intent, EquipmentIntent::Hotkey { upgrade_tier: Some(tier), .. }
            if *tier > crate::domain::forge::ItemTier::MAX)
        {
            return CheckoutResult::from_outcome(CheckoutOutcome::Acquired(Err(
                EquipmentMoveRefusal::Rejected,
            )));
        }
        let Ok(record) = recovery.record_for(self) else {
            return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                DurabilityError::Unavailable,
            ));
        };
        let node = node.clone();
        let fence = *fence;
        let digest = content.source_digest();
        let root = self.clone();
        let mut context = (content, imbuement_debits);
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error));
            }
        };
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (content, imbuement_debits) = *context;
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    let mut placed = false;
                    let attempt: Result<
                        std::result::Result<EquipmentReceipt, EquipmentMoveRefusal>,
                    > = async {
                        // Replay first under the CommandRef's lock: an attempt of the same
                        // command that committed first answers with its own receipt.
                        lock_equipment_command(&mut tx, command).await?;
                        if let Some(replay) = committed_move(
                            &mut tx,
                            command,
                            *fence.character_id.as_bytes(),
                            &intent,
                        )
                        .await?
                        {
                            return Ok(replay);
                        }
                        let authority = if let Some(origin) = house_origin {
                            assert_recovery_fence(&mut tx, &record).await?;
                            super::db::lock_admission_relations(&mut tx).await?;
                            house_read::assert_house_equipment_authority(
                                &mut tx,
                                &node,
                                &fence,
                                origin,
                                digest,
                                Some(command),
                            )
                            .await?
                        } else {
                            assert_equipment_fence_in_transaction(
                                &mut tx, &record, &node, &fence, command, digest,
                            )
                            .await?
                        };
                        let snapshot = read_equipment_in_transaction(&mut tx, &authority).await?;
                        let resolved = match &intent {
                            EquipmentIntent::Hotkey {
                                definition,
                                slot,
                                upgrade_tier,
                            } => {
                                hotkey::resolve(
                                    &mut tx,
                                    &authority,
                                    &snapshot,
                                    content,
                                    definition,
                                    *slot,
                                    *upgrade_tier,
                                )
                                .await?
                            }
                            EquipmentIntent::HotkeyMove {
                                item,
                                from_slot,
                                to_slot,
                            } => EquipmentIntent::Move {
                                item: *item,
                                from_slot: *from_slot,
                                to_slot: *to_slot,
                            },
                            _ => intent.clone(),
                        };
                        let EquipmentIntent::Move {
                            item,
                            from_slot,
                            to_slot,
                        } = resolved
                        else {
                            return Err(rejected("equipment move intent"));
                        };
                        let request = EquipmentMove {
                            item,
                            from_slot,
                            to_slot,
                        };
                        if let Some(refusal) =
                            precheck_move(&mut tx, &authority, &snapshot, content, request).await?
                        {
                            return Ok(Err(refusal));
                        }
                        let receipt = apply_resolved_equipment_in_transaction(
                            &mut tx,
                            &authority,
                            &snapshot,
                            content,
                            &resolved,
                            &intent,
                            MoveTime::Now(imbuement_debits),
                        )
                        .await?;
                        placed = request.to_slot.is_some();
                        Ok(Ok(receipt))
                    }
                    .await;
                    match attempt {
                        Ok(Ok(receipt)) => {
                            super::db::commit_semantic_transaction(tx, deadline).await?;
                            if placed {
                                root.observe_equipment_placement(receipt.transaction_id);
                            }
                            #[cfg(feature = "test-support")]
                            if LOSE_EQUIPMENT_MOVE_ACK.try_with(|lost| !lost.replace(true))
                                == Ok(true)
                            {
                                return Err(DurabilityError::CommitOutcomeUnknown);
                            }

                            Ok(Ok(receipt))
                        }
                        // Dropping the transaction rolls it back: a refusal writes nothing.
                        Ok(Err(refusal)) => Ok(Err(refusal)),
                        Err(error) => move_error(error).map(Err),
                    }
                })
            })
            .await;
        CheckoutResult::classify(result)
    }

    /// EQUIP-WIRE-1 replay first: the equipment receipt of `command`, read by its CommandRef
    /// alone, so a move that committed before a reconnect answers `MOVED`. An equip also returns
    /// what its one-shot effect needs, if the answer of its COMMIT was lost.
    pub async fn checkout_equipment_move_receipt(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        character_id: crate::domain::CharacterId,
        command: CommandRef,
    ) -> super::CheckoutResult<(EquipmentMoveReplay, Option<CommittedEquip>)> {
        use super::{CheckoutOutcome, CheckoutResult};
        let Ok(record) = recovery.record_for(self) else {
            return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                DurabilityError::Unavailable,
            ));
        };
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error));
            }
        };
        let result = pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    // An attempt of the same CommandRef still in flight holds this lock until it
                    // commits or rolls back, so `Absent` proves no attempt is in flight.
                    lock_equipment_command(&mut tx, command).await?;
                    let row = sqlx::query("SELECT r.character_id::text,r.operation,r.event_id::text,r.to_slot,i.definition_family,i.definition_production_key,i.definition_revision_ref FROM game_character_equipment_receipts r LEFT JOIN game_item_instances i USING(item_instance_id) WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric(20,0)")
                        .bind(command.game_session_id().as_bytes().as_slice())
                        .bind(command.command_id().get().to_string())
                        .fetch_optional(&mut *tx)
                        .await?;
                    let replay = match row {
                        None => (EquipmentMoveReplay::Absent, None),
                        Some(row) => {
                            let owner = uuid(row.try_get("character_id")?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            let operation: i16 = row.try_get("operation")?;
                            if owner == *character_id.as_bytes() && operation == 1 {
                                let equipped = match row.try_get::<Option<i16>, _>("to_slot")? {
                                    Some(slot) => Some(CommittedEquip {
                                        event_id: uuid(row.try_get("event_id")?)
                                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                                        slot: u8::try_from(slot)
                                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                                        definition: TypedDefinitionRef {
                                            family: row.try_get("definition_family")?,
                                            production_key: row
                                                .try_get("definition_production_key")?,
                                            revision_ref: row.try_get("definition_revision_ref")?,
                                        },
                                    }),
                                    None => None,
                                };
                                (EquipmentMoveReplay::Moved, equipped)
                            } else {
                                (EquipmentMoveReplay::Conflicting, None)
                            }
                        }
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(replay)
                })
            })
            .await;
        CheckoutResult::from_outcome(match result {
            Ok(replay) => CheckoutOutcome::Acquired(replay),
            Err(error) => CheckoutOutcome::Failed(error),
        })
    }
}

async fn unhosted_timed_item<C: EquipmentMoveContent>(
    tx: &mut Transaction<'_, Postgres>,
    content: &C,
    item: [u8; 16],
    key: &str,
    revision: &str,
) -> Result<bool> {
    if !content.is_timed_item(key, revision) {
        return Ok(false);
    }
    if !content.supports_absolute_deadline(key, revision) {
        return Ok(true);
    }
    let recipes: Vec<&str> = oteryn_gameplay_items::floor_assembly::TRANSFORMS
        .iter()
        .filter(|recipe| recipe.output == key && revision == "definition-r1")
        .map(|recipe| recipe.key)
        .collect();
    let hosted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_floor_transform_deadlines d JOIN game_floor_transform_receipts r ON r.transaction_id=d.source_transaction_id WHERE d.item_instance_id=encode($1,'hex')::uuid AND r.recipe=ANY($4)) OR EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules p WHERE p.item_instance_id=encode($1,'hex')::uuid AND p.definition_production_key=$2 AND p.definition_revision=$3 AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts done WHERE done.item_instance_id=p.item_instance_id))")
        .bind(item.as_slice()).bind(key).bind(revision).bind(&recipes).fetch_one(&mut **tx).await?;
    Ok(!hosted)
}

impl EquipmentAuthority {
    pub(super) fn character_revision(&self) -> u64 {
        self.character_revision
    }
}

/// The proof of [`assert_current_equipment_in_transaction`] and of the gameplay fence in one.
pub(super) async fn assert_entry_equipment_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: &super::character_progression::CurrentCharacterGameplayFence,
    content_digest: [u8; 32],
) -> Result<()> {
    assert_current_equipment_with_revision(
        tx,
        recovery,
        node,
        &fence.item_fence(),
        None,
        content_digest,
        Some(fence.expected_character_revision),
    )
    .await
    .map(|_| ())
}

/// Locks the Character root under the caller's fence. `None` for a command, whose fence proof
/// does not return the row.
async fn lock_equipment_character(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    command: Option<CommandRef>,
    expected_revision: Option<crate::domain::CharacterRevision>,
) -> Result<Option<(u64, [u8; 16])>> {
    let (world, channel) = scope_of(fence).map_err(|_| rejected("equipment Channel scope"))?;
    Ok(if let Some(command) = command {
        if !character_item_fence_is_current(
            tx,
            node,
            fence,
            command,
            fence.character_id,
            *world.as_bytes(),
            *channel.as_bytes(),
        )
        .await?
        {
            return Err(rejected("equipment current fence"));
        }
        None
    } else if let Some(expected_character_revision) = expected_revision {
        // A lifecycle reader already carries the expected Character revision.
        // Consume the same locked row and account proof instead of rereading it.
        let gameplay = super::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision,
        };
        let (locked, account) =
            super::character_progression::assert_gameplay_fence_with_account(tx, &gameplay, node)
                .await?
                .map_err(|_| rejected("equipment current lifecycle fence"))?;
        Some((locked.revision, uuid(account)?))
    } else {
        let revision: String = sqlx::query_scalar("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?
            .ok_or_else(|| rejected("equipment Character root"))?;
        let gameplay = super::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: crate::domain::CharacterRevision::new(number(revision)?)
                .map_err(|_| rejected("equipment Character revision"))?,
        };
        // Reuse the revision and account proved by the same locked Character read.
        let (locked, account) =
            super::character_progression::assert_gameplay_fence_with_account(tx, &gameplay, node)
                .await?
                .map_err(|_| rejected("equipment current lifecycle fence"))?;
        Some((locked.revision, uuid(account)?))
    })
}
#[path = "character_equipment/worn_moves.rs"]
mod worn_moves;
pub use worn_moves::WornMoves;
#[path = "character_equipment/queued.rs"]
mod queued;
use queued::MoveTime;
pub use queued::{PlannedWornMove, WearFacts, WornMoveIds, plan_worn_move};
