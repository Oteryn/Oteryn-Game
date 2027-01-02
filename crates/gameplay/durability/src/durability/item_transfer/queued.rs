//! Loot that the player was answered from memory (channel memory save design 8.3, step 5).
//!
//! [`plan_corpse_loot`] decides one entry of an open corpse into the main backpack from the
//! Channel's copy of the corpse and the session's copy of the carried tree, with the rules of
//! [`plan_transfer`]. [`QueuedLoot`] later runs the ordinary TRANSFER in one transaction: it
//! reserves the command, admits it again under all its locks (owner window, custody, capacity,
//! placement), and refuses when the result is not the one the player saw.
//!
//! Memory never says yes where the transaction could say no. What it cannot know for sure is
//! [`CorpseLoot::NotFromMemory`], and the transaction decides as it always did.
use super::*;
use crate::durability::item_mint_audit::{Type2Transaction, check_uuid_v7};
use crate::durability::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use crate::durability::item_use::ItemUseInventory;
use crate::durability::spell_owner_commit::SpellLane;
use std::sync::Arc;
use std::time::Duration;

/// What a corpse on the Ground holds. All players of the Channel take from one copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseCopy {
    pub corpse: [u8; 16],
    /// In loot order.
    pub entries: Vec<BackpackEntry>,
    /// The Character that did the most damage. It may loot at any time.
    owner: [u8; 16],
    /// Entries of which this copy does not know enough: a key, a filled fluid container, a
    /// container with something in it, an item that ends at a set time.
    special: Vec<[u8; 16]>,
}

/// A corpse as it was read, and how long the others still have to wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadCorpse {
    pub copy: CorpseCopy,
    /// From the answer of the read until everybody may loot (D133).
    pub exclusive: Duration,
}

/// The ids a caller fixes before it queues the loot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LootIds {
    pub transaction: [u8; 16],
    pub event: [u8; 16],
}

#[derive(Debug)]
pub enum CorpseLoot {
    Planned(Box<PlannedLoot>),
    /// The copies do not hold everything this loot depends on. Its transaction decides.
    NotFromMemory,
}

/// What memory knows beside the two copies.
#[derive(Debug, Clone, Copy)]
pub struct LootFacts {
    pub character: CharacterId,
    /// The time in which only the owner may loot is over.
    pub free: bool,
    /// See [`carried_limit`].
    pub limit: u64,
}

#[derive(Debug)]
pub struct PlannedLoot {
    /// The carried tree after the loot.
    pub after: ItemUseInventory,
    /// The corpse after the loot.
    pub corpse: CorpseCopy,
    request: ItemTransferRequest,
    ids: LootIds,
    binding: [u8; 33],
    effect: Effect,
}

/// The result of a TRANSFER, as the player saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Effect {
    corpse: [u8; 16],
    plan: TransferPlan,
    quantity: u32,
}

impl Effect {
    fn is_of(&self, admitted: &Admitted) -> bool {
        admitted.plan == self.plan
            && admitted.source.item.quantity == self.quantity
            && admitted
                .source
                .corpse
                .as_ref()
                .is_some_and(|corpse| corpse.corpse_item_instance_id == self.corpse)
    }

    /// Whether `committed` is the receipt of exactly this result.
    fn is_receipt(&self, committed: &CommittedItemTransfer) -> bool {
        let (after, receiver, destination) = match self.plan {
            TransferPlan::ContainerSlot => return false,
            TransferPlan::NewEntry { position } => (self.quantity, None, Some(position)),
            TransferPlan::FullMerge { receiver, .. } => (0, Some(receiver), None),
            TransferPlan::TopUp {
                receiver,
                position,
                source_after,
                ..
            } => (source_after, Some(receiver), Some(position)),
        };
        committed.shape == transfer_shape(&self.plan)
            && committed.source_quantity_before == self.quantity
            && committed.source_quantity_after == after
            && committed.receiver == receiver
            && committed.destination == destination
    }
}

/// The most that everything in `copy` may weigh, from the capacity and the carried weight in the
/// database when nothing of the Character was unsaved.
///
/// A copy does not hold what lies in a worn quiver or in the gold pouch, but it weighs too. While
/// the copy lives that weight only becomes less: whatever puts something there forgets the copy.
/// `capacity` must be without the bonuses that can end at any moment ([`LastingCapacity`]); a
/// level goes down only by a death, which forgets the copy as well. So what fits here fits when
/// the loot is saved. `None` when a weight is not known or the two reads do not match.
pub fn carried_limit(
    copy: &ItemUseInventory,
    (capacity, carried): (u64, u64),
    weights: &dyn ItemWeightLookup,
) -> Option<u64> {
    let hidden = carried.checked_sub(carried_weight(copy, weights)?)?;
    capacity.checked_sub(hidden)
}

pub(in crate::durability) fn carried_weight(
    copy: &ItemUseInventory,
    weights: &dyn ItemWeightLookup,
) -> Option<u64> {
    copy.equipment
        .iter()
        .chain(copy.backpack.iter().flat_map(|bag| {
            std::iter::once(&bag.backpack).chain(bag.entries.iter().map(|entry| &entry.item))
        }))
        .chain(copy.nested.iter().map(|(_, entry)| &entry.item))
        .try_fold(0_u64, |sum, item| {
            let unit = weights.weight_of(&item.definition).ok()?;
            sum.checked_add(u64::from(unit) * u64::from(item.quantity))
        })
}

/// Reads a capacity without the Wheel and without Featherweight. Both can end between the answer
/// to the player and the save.
pub struct LastingCapacity<'a>(pub &'a dyn ItemWeightLookup);

impl ItemWeightLookup for LastingCapacity<'_> {
    fn generation_digest(&self) -> [u8; 32] {
        self.0.generation_digest()
    }
    fn wheel_premium_current(&self, _: [u8; 16]) -> bool {
        false
    }
    fn imbuement_suspended(&self, _: &str) -> bool {
        true
    }
    fn weight_of(
        &self,
        definition: &TypedDefinitionRef,
    ) -> std::result::Result<u32, ItemWeightRefused> {
        self.0.weight_of(definition)
    }
}

/// Decide a TRANSFER of an entry of `corpse` into the main backpack of `carried`.
#[must_use]
pub fn plan_corpse_loot(
    (carried, corpse): (&ItemUseInventory, &CorpseCopy),
    request: ItemTransferRequest,
    facts: LootFacts,
    weights: &dyn ItemWeightLookup,
    ids: LootIds,
) -> CorpseLoot {
    plan((carried, corpse), request, facts, weights, ids)
        .map_or(CorpseLoot::NotFromMemory, |planned| {
            CorpseLoot::Planned(Box::new(planned))
        })
}

fn plan(
    (carried, corpse): (&ItemUseInventory, &CorpseCopy),
    request: ItemTransferRequest,
    facts: LootFacts,
    weights: &dyn ItemWeightLookup,
    ids: LootIds,
) -> Option<PlannedLoot> {
    let id = request.source_item_instance_id;
    if request.destination != ItemTransferDestination::MainBackpack
        || [ids.transaction, ids.event]
            .iter()
            .any(|id| check_uuid_v7(id).is_err())
        || !(facts.free || corpse.owner == *facts.character.as_bytes())
        || corpse.special.contains(&id)
        || weights.generation_digest() != request.weight_generation_digest
    {
        return None;
    }
    validate_request(&request).ok()?;
    let binding = intent_binding(&request, facts.character).ok()?;
    let source = &corpse
        .entries
        .iter()
        .find(|entry| entry.item.item_instance_id == id)?
        .item;
    // Its pickup starts a timer that only its transaction knows, and the server takes the bag of a
    // bank robbery back by itself.
    if [
        first_move_decay::MIMAR_CRYSTAL_KEY,
        crate::durability::world_event::bank_robbery::BAG,
    ]
    .contains(&source.definition.production_key.as_str())
    {
        return None;
    }
    let bag = carried.backpack.as_ref()?;
    // A refusal is told by the transaction as well. It costs one look and changes nothing.
    // Nobody is bound to loot, so a bound stack does not take it.
    let bound: Vec<_> = carried.bound.iter().copied().collect();
    let input = PlanInput {
        destination: request.destination,
        item: &request.item,
        backpack: request.backpack.as_ref(),
        source,
        source_has_entries: false,
        slot: Some(&bag.backpack),
        entries: &bag.entries,
    };
    let plan = plan_transfer_beside(&input, &bound).ok()?;
    if let TransferPlan::FullMerge { receiver, .. } | TransferPlan::TopUp { receiver, .. } = &plan
        && carried.clock_runs(&receiver.item_instance_id)
    {
        return None;
    }
    // A new carried item must leave the tree within what its reader accepts.
    if !matches!(plan, TransferPlan::FullMerge { .. })
        && bag.entries.len().checked_add(carried.nested.len())?
            >= usize::try_from(crate::durability::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX).ok()?
    {
        return None;
    }
    let unit = weights.weight_of(&source.definition).ok()?;
    let weight = carried_weight(carried, weights)?
        .checked_add(u64::from(unit) * u64::from(source.quantity))?;
    if request.item.weight != Some(unit) || weight > facts.limit {
        return None;
    }
    let mut left = corpse.clone();
    left.entries
        .retain(|entry| entry.item.item_instance_id != id);
    Some(PlannedLoot {
        after: taken(carried, source, &plan)?,
        corpse: left,
        effect: Effect {
            corpse: corpse.corpse,
            plan,
            quantity: source.quantity,
        },
        request,
        ids,
        binding,
    })
}

/// The carried tree after `plan`.
fn taken(
    carried: &ItemUseInventory,
    source: &InventoryItem,
    plan: &TransferPlan,
) -> Option<ItemUseInventory> {
    let (receiver, placed) = match *plan {
        TransferPlan::ContainerSlot => return None,
        TransferPlan::NewEntry { position } => (None, Some((position, source.quantity))),
        TransferPlan::FullMerge { receiver, .. } => (Some(receiver), None),
        TransferPlan::TopUp {
            receiver,
            position,
            source_after,
            ..
        } => (Some(receiver), Some((position, source_after))),
    };
    let mut after = carried.clone();
    let entries = &mut after.backpack.as_mut()?.entries;
    if let Some(receiver) = receiver {
        entries
            .iter_mut()
            .find(|entry| entry.item.item_instance_id == receiver.item_instance_id)?
            .item
            .quantity = receiver.quantity_after;
    }
    if let Some((position, quantity)) = placed {
        // Newest first, and the new ordinal is the highest.
        entries.insert(
            0,
            BackpackEntry {
                item: InventoryItem {
                    quantity,
                    ..source.clone()
                },
                placement_ordinal: position.placement_ordinal,
            },
        );
    }
    Some(after)
}

impl PlannedLoot {
    /// Every item and container that the loot depends on or changes.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        let mut touches = vec![self.request.source_item_instance_id, self.effect.corpse];
        match self.effect.plan {
            TransferPlan::ContainerSlot => {}
            TransferPlan::NewEntry { position } => touches.push(position.parent_item_instance_id),
            TransferPlan::FullMerge {
                receiver,
                receiver_position: position,
            }
            | TransferPlan::TopUp {
                receiver, position, ..
            } => touches.extend([receiver.item_instance_id, position.parent_item_instance_id]),
        }
        touches
    }

    /// The item that is taken, and the stack that takes it in. The corpse and the container are
    /// read under their locks and stay as they are.
    fn changes(&self) -> Vec<[u8; 16]> {
        let taken = self.request.source_item_instance_id;
        match self.effect.plan {
            TransferPlan::ContainerSlot | TransferPlan::NewEntry { .. } => vec![taken],
            TransferPlan::FullMerge { receiver, .. } | TransferPlan::TopUp { receiver, .. } => {
                vec![taken, receiver.item_instance_id]
            }
        }
    }

    /// This loot as an entry of the list, with the carried tree and the corpse after it. The
    /// entry of a corpse leaves under the lock of the Ground, so the saver takes `lane` for it.
    #[must_use]
    pub fn into_queued(
        self,
        fence: &CurrentCharacterItemFence,
        lane: SpellLane,
        weights: Arc<dyn ItemWeightLookup>,
    ) -> (QueuedItem, ItemUseInventory, CorpseCopy) {
        let (touches, changes) = (self.touches(), self.changes());
        let write = QueuedLoot {
            request: self.request,
            ids: self.ids,
            binding: self.binding,
            effect: self.effect,
            weights,
        };
        let item = QueuedItem::new(self.ids.transaction, fence, touches, Arc::new(write))
            .changing_only(changes)
            .under_lane(lane);
        (item, self.after, self.corpse)
    }
}

/// One planned loot of the list.
struct QueuedLoot {
    request: ItemTransferRequest,
    ids: LootIds,
    binding: [u8; 33],
    effect: Effect,
    weights: Arc<dyn ItemWeightLookup>,
}

impl std::fmt::Debug for QueuedLoot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedLoot")
            .field("request", &self.request)
            .field("ids", &self.ids)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

fn refused(error: ItemTransferError) -> QueuedItemError {
    match error {
        ItemTransferError::Unavailable(error) => QueuedItemError::Unavailable(error),
        other => QueuedItemError::because(format!("{other:?}")),
    }
}

impl QueuedLoot {
    /// The statements of `freeze_item_transfer` and `commit_item_transfer` in one transaction.
    /// Nobody can wait for the answer of the first one, so the reservation needs no COMMIT of its
    /// own and no work unit is charged.
    async fn run(
        &self,
        tx: &mut Type2Transaction<'_>,
        context: &QueuedWriteContext,
    ) -> std::result::Result<(), QueuedItemError> {
        let (fence, command) = (context.fence, self.request.command);
        let lane = context.lane.as_deref().ok_or(QueuedItemError::Refused)?;
        lane.check_scope(fence.runtime_scope)?;
        lock_cause(tx, command).await?;
        // The binding holds the command, its session and Character and the whole request, and a
        // command has one receipt. With the result that the player saw it is this loot.
        if let Some(row) = load_receipt(tx, command).await? {
            let stored: Vec<u8> = row.try_get("intent_binding")?;
            return if stored == self.binding && self.effect.is_receipt(&decode_receipt(&row)?) {
                Ok(())
            } else {
                Err(QueuedItemError::Refused)
            };
        }
        let reservation = match load_reservation(tx, command).await? {
            // The same command reached its transaction path before, reserved and wrote nothing
            // more. Its reservation has the ids then.
            Some(row) => {
                let stored: Vec<u8> = row.try_get("intent_binding")?;
                if stored != self.binding {
                    return Err(QueuedItemError::Refused);
                }
                decode_reservation(&row)?
            }
            None => {
                let occurred_at_unix_ms: i64 = sqlx::query_scalar(
                    "SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint",
                )
                .fetch_one(&mut ***tx)
                .await?;
                let reservation = Reservation {
                    character_id: fence.character_id,
                    scope: fence.runtime_scope,
                    transaction_id: self.ids.transaction,
                    event_id: self.ids.event,
                    occurred_at_unix_ms,
                    work_units_used: 0,
                };
                insert_reservation(tx, &self.request, &self.binding, &reservation).await?;
                reservation
            }
        };
        let frozen = FrozenTransfer {
            request: self.request.clone(),
            character_id: reservation.character_id,
            transaction_id: reservation.transaction_id,
            event_id: reservation.event_id,
            occurred_at_unix_ms: reservation.occurred_at_unix_ms,
            intent_binding: self.binding,
        };
        let expected = |admitted: &Admitted| self.effect.is_of(admitted);
        let writer = TransferWriter {
            permit: lane,
            node: &context.node,
            fence: &fence,
            weights: &*self.weights,
            expected: Some(&expected),
        };
        write_transfer(tx, &writer, &frozen, &reservation)
            .await?
            .map(drop)
            .map_err(refused)
    }
}

impl QueuedItemWrite for QueuedLoot {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(self.run(tx, context))
    }
}

impl DurabilityRoot {
    /// The copy of a monster's corpse on the Ground of the fenced scope. `None` when it is not
    /// there, or when only the transaction can decide who may take from it: a player's corpse,
    /// and one whose loot has its own owners.
    ///
    /// The caller brackets the read ([`CorpseCopy`] is shared), so no writer of the server and no
    /// unsaved loot is between the read and the copy.
    pub async fn read_corpse_copy(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
        corpse: [u8; 16],
    ) -> Result<Option<ReadCorpse>> {
        self.read_corpse_copies(authority, scope, vec![corpse])
            .await
            .map(|mut read| read.pop().flatten())
    }

    /// As [`Self::read_corpse_copy`] for several corpses in one pass, in the given order.
    pub async fn read_corpse_copies(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        scope: RuntimeScopeRefV1,
        corpses: Vec<[u8; 16]>,
    ) -> Result<Vec<Option<ReadCorpse>>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemTransferError::AuthorityRejected)?;
        self.run_look(recovery, move |tx| {
            Box::pin(async move {
                let mut read = Vec::with_capacity(corpses.len());
                for corpse in corpses {
                    read.push(corpse_copy(tx, scope, corpse).await?);
                }
                Ok(read)
            })
        })
        .await
        .map_err(ItemTransferError::from)
    }
}

async fn corpse_copy(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    scope: RuntimeScopeRefV1,
    corpse: [u8; 16],
) -> std::result::Result<Option<ReadCorpse>, DurabilityError> {
    let head = sqlx::query(
        "SELECT r.corpse_top_damage_character_id::text AS owner, r.materialized_at, \
                floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS db_now, \
                g.world_id::text, g.channel_id::text, g.scope_kind, g.instance_id::text \
           FROM game_item_mint_receipts r \
           JOIN game_item_ground_locations g ON g.item_instance_id = r.item_instance_id \
           JOIN game_item_instances i ON i.item_instance_id = r.item_instance_id \
          WHERE r.item_instance_id = encode($1,'hex')::uuid AND r.loot_purpose_key = $2 \
            AND r.draw_ordinal = 0 AND r.loot_table_family <> 'PlayerDeath' \
            AND i.lifecycle = 1",
    )
    .bind(corpse.as_slice())
    .bind(CORPSE_MATERIALIZATION_PURPOSE_KEY)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(head) = head else {
        return Ok(None);
    };
    let (Some(owner), Some(materialized_at)) = (
        head.try_get::<Option<String>, _>("owner")?,
        head.try_get::<Option<i64>, _>("materialized_at")?,
    ) else {
        return Ok(None);
    };
    if decode_ground_scope(&head)? != scope {
        return Ok(None);
    }
    let left = materialized_at
        .saturating_add(CORPSE_EXCLUSIVE_WINDOW_MS)
        .saturating_sub(head.try_get("db_now")?);
    let limit = super::super::item_mint::CORPSE_CONTAINER_ENTRIES_MAX as usize;
    let rows = sqlx::query(
        "SELECT e.item_instance_id::text, e.placement_ordinal::text, i.definition_family, \
                i.definition_production_key, i.definition_revision_ref, i.quantity, \
                EXISTS(SELECT 1 FROM game_item_keys k WHERE k.item_instance_id = i.item_instance_id) \
                OR EXISTS(SELECT 1 FROM game_item_fluid_states f WHERE f.item_instance_id = i.item_instance_id) \
                OR EXISTS(SELECT 1 FROM game_item_container_entries c WHERE c.parent_item_instance_id = i.item_instance_id) \
                OR EXISTS(SELECT 1 FROM game_item_nested_entries n WHERE n.parent_item_instance_id = i.item_instance_id) \
                OR EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules t WHERE t.item_instance_id = i.item_instance_id) \
                  AS special \
           FROM game_item_corpse_container_entries e \
           JOIN game_item_instances i USING (item_instance_id, world_id) \
          WHERE e.parent_item_instance_id = encode($1,'hex')::uuid AND i.lifecycle = 1 \
          ORDER BY e.placement_ordinal ASC LIMIT $2",
    )
    .bind(corpse.as_slice())
    .bind(i64::try_from(limit + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > limit {
        return Err(DurabilityError::InvalidStoredState);
    }
    let (mut entries, mut special) = (Vec::with_capacity(rows.len()), Vec::new());
    for row in &rows {
        let item_instance_id = uuid_text(row.try_get("item_instance_id")?)?;
        if row.try_get("special")? {
            special.push(item_instance_id);
        }
        entries.push(BackpackEntry {
            item: InventoryItem {
                item_instance_id,
                definition: decode_definition(row)?,
                quantity: decode_quantity(row)?,
            },
            placement_ordinal: row
                .try_get::<String, _>("placement_ordinal")?
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        });
    }
    Ok(Some(ReadCorpse {
        copy: CorpseCopy {
            corpse,
            entries,
            owner: uuid_text(&owner)?,
            special,
        },
        exclusive: Duration::from_millis(u64::try_from(left).unwrap_or(0)),
    }))
}

impl CorpseCopy {
    /// A corpse as its MINT makes it. `entries` are in loot order, and only the transaction takes
    /// one of `special`.
    pub(in crate::durability) const fn minted(
        corpse: [u8; 16],
        owner: [u8; 16],
        entries: Vec<BackpackEntry>,
        special: Vec<[u8; 16]>,
    ) -> Self {
        Self {
            corpse,
            entries,
            owner,
            special,
        }
    }

    /// Whether `character` may take from it, and this copy knows enough of every entry.
    pub(in crate::durability) fn is_plain_for(&self, character: CharacterId, free: bool) -> bool {
        (free || self.owner == *character.as_bytes()) && self.special.is_empty()
    }

    /// What is left when `taken` are gone.
    pub(in crate::durability) fn without(&self, taken: &[[u8; 16]]) -> Self {
        let mut left = self.clone();
        left.entries
            .retain(|entry| !taken.contains(&entry.item.item_instance_id));
        left
    }

    /// For the tests of the owners of a copy.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn for_test(corpse: [u8; 16], owner: [u8; 16], entries: Vec<BackpackEntry>) -> Self {
        Self {
            corpse,
            entries,
            owner,
            special: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
