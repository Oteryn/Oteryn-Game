//! An equip, an unequip or a swap that waits in the list of a Channel (channel memory save
//! design 8.3).
//!
//! [`plan_worn_move`] decides a move from what the Character carries and wears in memory. It asks
//! the rules of the writer below, which are functions of this file for both. Whatever is not
//! plainly allowed has no plan, and the ordinary transaction answers it in its own words.
//! [`QueuedWornMove`] runs that same transaction later, with the ids and places that memory
//! fixed, and refuses when the stored rows lead to another result.
use super::super::equipment_policy_abi::EquipmentBaseVocation;
use super::super::item_loop_move::ITEM_LOOP_TREE_ITEMS_MAX;
use super::super::item_mint_audit::Type2Transaction;
use super::super::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use super::super::item_timed_runtime::WornTime;
use super::super::item_transfer::{BackpackEntry, InventoryItem, ItemStackClass};
use super::super::item_use::ItemUseInventory;
use super::*;
use oteryn_gameplay_domain::domain::equipment_policy_abi::{
    EquipmentClaims, QualifiedEquipmentPolicy,
};
use std::sync::Arc;
use std::time::Instant;

/// When the player is answered.
pub(super) enum MoveTime<'a> {
    /// After this transaction. The store makes the ids, and what leaves the gear pays the last
    /// time of its imbuements.
    Now(Option<&'a EquipmentImbuementDebits<'a>>),
    /// Before it, at this moment. Nothing with an imbuement is moved. The last time of what
    /// leaves the gear is written already.
    Before {
        prepared: &'a PreparedWornMove,
        at: Instant,
    },
}

/// The moment of a move that was answered at `at`, for its receipt. The clock of the store and that
/// of this process may differ, so only the time since then is taken from here. The caller has
/// locked the root of the Character, and its last recorded moment never comes after this one.
pub(super) async fn stored_moment(
    tx: &mut Transaction<'_, Postgres>,
    character: [u8; 16],
    at: Instant,
) -> Result<i64> {
    let age = i64::try_from(at.elapsed().as_millis())
        .map_err(|_| rejected("equipment move of long ago"))?;
    Ok(sqlx::query_scalar(
        "SELECT GREATEST(floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint - $2, \
                (SELECT max(moved_at_unix_ms) FROM game_character_equipment_receipts \
                  WHERE character_id = encode($1,'hex')::uuid AND moved_at_unix_ms IS NOT NULL))",
    )
    .bind(character.as_slice())
    .bind(age)
    .fetch_one(&mut **tx)
    .await?)
}

/// The ids of a move, and the session that asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WornMoveIds {
    pub session: [u8; 16],
    pub transaction: [u8; 16],
    pub event: [u8; 16],
}

/// What memory fixed when it answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PreparedWornMove {
    transaction: [u8; 16],
    event: [u8; 16],
    /// The place in the main backpack that the item left, or that it has now.
    ordinal: u64,
    /// The item that left the slot, and its place in the main backpack now.
    replaced: Option<([u8; 16], u64)>,
}

impl PreparedWornMove {
    /// The ids of the transaction and its event, if the stored rows lead to the same places.
    pub(super) fn ids(
        &self,
        ordinal: Option<u64>,
        replaced: Option<([u8; 16], u64)>,
    ) -> Result<([u8; 16], [u8; 16])> {
        if ordinal != Some(self.ordinal) || replaced != self.replaced {
            return Err(rejected("equipment result differs from memory"));
        }
        Ok((self.transaction, self.event))
    }
}

/// Whether an item with these claims leaves no room for the other. The occupant of the target
/// slot is not asked: it leaves.
pub(super) fn overlap(one: &EquipmentClaims, other: &EquipmentClaims) -> bool {
    one.slots.iter().any(|slot| other.slots.contains(slot))
        || one.groups.iter().any(|group| other.groups.contains(group))
}

/// The place of what is put into the main backpack: behind its last entry, and behind the place
/// that the incoming item of a swap had.
pub(super) fn ordinal_after(last: u64, source: u64) -> Result<u64> {
    last.max(source)
        .checked_add(1)
        .ok_or(rejected("equipment backpack ordinal exhausted"))
}

/// Two items of one definition change places only when neither can be a stack.
pub(super) fn whole_swap(
    content: &impl EquipmentMoveContent,
    (key, revision, quantity): (&str, &str, u32),
    old: &EquippedItem,
) -> Result<()> {
    if old.definition.production_key == key
        && old.definition.revision_ref == revision
        && (content.equipment_stack_class(key, revision) != ItemStackClass::NonStackable
            || quantity != 1
            || old.quantity != 1)
    {
        return Err(rejected("equipment same-definition swap semantics unknown"));
    }
    Ok(())
}

/// Level and vocation. Crystal player.cpp:4810-4826 checks slot and capacity before these.
pub(super) fn meets(
    claims: &EquipmentClaims,
    level: u64,
    vocation: impl FnOnce() -> Result<EquipmentBaseVocation>,
) -> Result<()> {
    if level < u64::from(claims.level) {
        return Err(rejected("equipment minimum level"));
    }
    if !claims.vocations.is_empty() && !claims.vocations.contains(&vocation()?) {
        return Err(rejected("equipment vocation requirement"));
    }
    Ok(())
}

pub(super) fn base_vocation(stored: Option<&str>) -> Result<EquipmentBaseVocation> {
    use EquipmentBaseVocation as Base;
    Ok(match stored {
        Some("druid" | "elder_druid") => Base::Druid,
        Some("sorcerer" | "master_sorcerer") => Base::Sorcerer,
        Some("knight" | "elite_knight") => Base::Knight,
        Some("paladin" | "royal_paladin") => Base::Paladin,
        Some("monk" | "exalted_monk") => Base::Monk,
        None | Some("none") => Base::None,
        _ => return Err(rejected("equipment actual vocation")),
    })
}

/// What the copy of the carried items does not say about an item that is put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WearFacts {
    pub tier: u8,
    pub state_revision: u64,
    /// It has no imbuement and no time or charges of its own.
    pub bare: bool,
    /// The time that is left of an item that was worn before. It has no imbuement and no charges.
    pub time: Option<u64>,
}

/// A move of gear that memory may answer.
#[derive(Debug)]
pub struct PlannedWornMove {
    request: EquipmentMove,
    prepared: PreparedWornMove,
    backpack: [u8; 16],
    /// What the Character carries and wears after it.
    pub carried: ItemUseInventory,
    pub worn: EquipmentSnapshot,
}

impl PlannedWornMove {
    /// The id of the transaction that will write it.
    #[must_use]
    pub const fn transaction(&self) -> [u8; 16] {
        self.prepared.transaction
    }

    /// The item that the move puts on.
    #[must_use]
    pub fn put_on(&self) -> Option<[u8; 16]> {
        self.request.to_slot.map(|_| self.request.item)
    }

    /// The item that the move takes off.
    #[must_use]
    pub fn taken_off(&self) -> Option<[u8; 16]> {
        match self.request.from_slot {
            Some(_) => Some(self.request.item),
            None => self.prepared.replaced.map(|(item, _)| item),
        }
    }

    /// The items that the move puts on or takes off.
    #[must_use]
    pub fn moved(&self) -> Vec<[u8; 16]> {
        std::iter::once(self.request.item)
            .chain(self.prepared.replaced.map(|(item, _)| item))
            .collect()
    }

    /// The entry of the list, and what the Character carries after it. `press` is the hotkey that
    /// asked for the move. Its receipt keeps the words of the command. `last` is the time that
    /// [`Self::taken_off`] was worn and that no entry has yet, under the id of this move. It is
    /// written with the move.
    #[must_use]
    pub fn into_queued<C: EquipmentMoveContent + Send + Sync + 'static>(
        self,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        press: Option<&HotkeyPress>,
        last: Option<WornTime>,
        content: Arc<C>,
    ) -> (QueuedItem, ItemUseInventory) {
        let moved = self.moved();
        let resolved = EquipmentIntent::Move {
            item: self.request.item,
            from_slot: self.request.from_slot,
            to_slot: self.request.to_slot,
        };
        let asked = press.map_or_else(|| resolved.clone(), |press| press.intent(self.request));
        let touches = moved.iter().copied().chain([self.backpack]).collect();
        let write = QueuedWornMove {
            command,
            content,
            request: self.request,
            resolved,
            asked,
            prepared: self.prepared,
            at: Instant::now(),
            last,
        };
        let entry = QueuedItem::new(self.prepared.transaction, fence, touches, Arc::new(write))
            .changing_only(moved)
            .changing_equipment();
        (entry, self.carried)
    }
}

/// An item that is only itself: no container, no ammunition, and no charges. It may run out while
/// it is worn. An item that burns wherever it is stays with its owner.
fn plain(
    content: &impl EquipmentMoveContent,
    definition: &TypedDefinitionRef,
    policy: &QualifiedEquipmentPolicy,
) -> bool {
    let (key, revision) = (&*definition.production_key, &*definition.revision_ref);
    policy.container_capacity().is_none()
        && content.is_plain_item(key, revision)
        && !content.is_quiver_item(key, revision)
        && !content.is_ammunition_item(key, revision)
        && !content.is_timed_item(key, revision)
        && content
            .full_timed_values(definition)
            .is_none_or(|full| full.charges().is_none())
}

/// Whether both copies name the same gear.
fn same_gear(carried: &ItemUseInventory, worn: &EquipmentSnapshot) -> bool {
    carried.equipment.len() == worn.items.len()
        && worn.items.iter().all(|item| {
            carried.equipment.iter().any(|known| {
                known.item_instance_id == item.item_instance_id
                    && known.definition == item.definition
                    && known.quantity == item.quantity
            })
        })
}

/// Plan one move between a slot and the main backpack. `facts` are those of an item that is put
/// on. What runs out while it is worn starts with the move. `wearer` gives level and vocation key,
/// and is asked only when the item has such a rule.
/// `None`: its owner decides, and nothing has happened.
pub fn plan_worn_move(
    (carried, worn): (&ItemUseInventory, &EquipmentSnapshot),
    content: &impl EquipmentMoveContent,
    (request, facts): (EquipmentMove, Option<WearFacts>),
    wearer: impl FnOnce() -> Option<(u64, &'static str)>,
    ids: impl FnOnce() -> Option<WornMoveIds>,
) -> Option<PlannedWornMove> {
    let bag = carried.backpack.as_ref()?;
    if worn.content_digest != content.source_digest()
        || !same_gear(carried, worn)
        || carried.bound.contains(&request.item)
        || (request.from_slot.is_none() && carried.clock_runs(&request.item))
    {
        return None;
    }
    let last = bag
        .entries
        .iter()
        .map(|entry| entry.placement_ordinal)
        .max();
    let last = last.unwrap_or(0);
    let mut after = worn.clone();
    after.revision = worn.revision.checked_add(1)?;
    let mut entries = bag.entries.clone();
    let mut take_off = |after: &mut EquipmentSnapshot, old: &EquippedItem, ordinal| {
        let policy = content
            .worn_equipment_policy(&old.definition.production_key, &old.definition.revision_ref)?;
        if !plain(content, &old.definition, &policy)
            || carried.bound.contains(&old.item_instance_id)
        {
            return None;
        }
        after
            .items
            .retain(|item| item.item_instance_id != old.item_instance_id);
        // The newest entry stands first.
        entries.insert(
            0,
            BackpackEntry {
                item: InventoryItem {
                    item_instance_id: old.item_instance_id,
                    definition: old.definition.clone(),
                    quantity: old.quantity,
                },
                placement_ordinal: ordinal,
            },
        );
        Some(())
    };
    // The stored time of what is put on, if it runs out.
    let mut starts = None;
    let (ordinal, replaced) = match (request.from_slot, request.to_slot) {
        (Some(from), None) => {
            let old = worn
                .items
                .iter()
                .find(|item| item.item_instance_id == request.item && item.slot == from)?;
            let capacity = content
                .equipment_policy(
                    &bag.backpack.definition.production_key,
                    &bag.backpack.definition.revision_ref,
                )?
                .container_capacity()?;
            let tree = bag.entries.len().checked_add(carried.nested.len())?;
            // A hotkey counts the main backpack too. The one place that a drag still has is left
            // to its owner.
            let limit = usize::try_from(ITEM_LOOP_TREE_ITEMS_MAX - 1).ok()?;
            if !hotkey::room_for(bag.entries.len(), 0, 1, usize::from(capacity.min(20)))
                || !hotkey::room_for(tree, 0, 1, limit)
            {
                return None;
            }
            let ordinal = ordinal_after(last, 0).ok()?;
            take_off(&mut after, old, ordinal)?;
            (ordinal, None)
        }
        (None, Some(slot)) => {
            let source = bag
                .entries
                .iter()
                .find(|entry| entry.item.item_instance_id == request.item)?;
            let item = &source.item;
            let (key, revision) = (
                &*item.definition.production_key,
                &*item.definition.revision_ref,
            );
            let policy = content.equipment_policy(key, revision)?;
            if item.definition.family != "Item"
                || policy.source_digest() != worn.content_digest
                || !plain(content, &item.definition, &policy)
            {
                return None;
            }
            let runs_out = content.full_timed_values(&item.definition).is_some();
            let facts = facts.filter(|facts| {
                facts.bare || runs_out && facts.time.is_some_and(|left| left > 0)
            })?;
            starts = runs_out.then_some(facts.time);
            let proposed = claims(&policy, slot).ok()?;
            let mut replaced = None;
            for old in &worn.items {
                if old.slot == slot {
                    whole_swap(content, (key, revision, item.quantity), old).ok()?;
                    let ordinal = ordinal_after(last, source.placement_ordinal).ok()?;
                    take_off(&mut after, old, ordinal)?;
                    replaced = Some((old.item_instance_id, ordinal));
                    continue;
                }
                let policy = content.worn_equipment_policy(
                    &old.definition.production_key,
                    &old.definition.revision_ref,
                )?;
                // Another hand, or a group that allows one item: the owner says why not.
                if overlap(&proposed, &claims(&policy, old.slot).ok()?) {
                    return None;
                }
            }
            if proposed.level > 0 || !proposed.vocations.is_empty() {
                let (level, vocation) = wearer()?;
                meets(&proposed, level, || base_vocation(Some(vocation))).ok()?;
            }
            after.items.push(EquippedItem {
                tier: facts.tier,
                slot,
                item_instance_id: item.item_instance_id,
                definition: item.definition.clone(),
                quantity: item.quantity,
                state_revision: facts.state_revision.checked_add(1)?,
                wear: None,
            });
            after.items.sort_by_key(|item| item.slot);
            (source.placement_ordinal, replaced)
        }
        _ => return None,
    };
    if request.to_slot.is_some() {
        entries.retain(|entry| entry.item.item_instance_id != request.item);
    }
    let mut inventory = carried.clone();
    inventory.equipment = after
        .items
        .iter()
        .map(|item| InventoryItem {
            item_instance_id: item.item_instance_id,
            definition: item.definition.clone(),
            quantity: item.quantity,
        })
        .collect();
    inventory.backpack.as_mut()?.entries = entries;
    let WornMoveIds {
        session,
        transaction,
        event,
    } = ids()?;
    if let Some(time) = starts
        && let Some(item) = after
            .items
            .iter_mut()
            .find(|item| item.item_instance_id == request.item)
    {
        item.wear = Some(EquipmentWear {
            placement: transaction,
            placement_session: Some(session),
            placement_age_ms: None,
            checkpoint_age_ms: None,
            stored_remaining_ms: time.map(Some),
        });
    }
    Some(PlannedWornMove {
        request,
        prepared: PreparedWornMove {
            transaction,
            event,
            ordinal,
            replaced,
        },
        backpack: bag.backpack.item_instance_id,
        carried: inventory,
        worn: after,
    })
}

/// One planned move of gear in the list.
struct QueuedWornMove<C> {
    command: CommandRef,
    content: Arc<C>,
    request: EquipmentMove,
    /// `request` as the writer takes it.
    resolved: EquipmentIntent,
    /// What the player asked for. The receipt is bound to it.
    asked: EquipmentIntent,
    prepared: PreparedWornMove,
    /// When the player was answered.
    at: Instant,
    /// The last time that the item it takes off was worn.
    last: Option<WornTime>,
}

impl<C> std::fmt::Debug for QueuedWornMove<C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedWornMove")
            .field("command", &self.command)
            .field("asked", &self.asked)
            .field("request", &self.request)
            .field("prepared", &self.prepared)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

impl<C: EquipmentMoveContent + Send + Sync + 'static> QueuedWornMove<C> {
    async fn run(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        context: &QueuedWriteContext,
    ) -> Result<()> {
        let fence = &context.fence;
        lock_equipment_command(tx, self.command).await?;
        if let Some(earlier) = committed_move(
            tx,
            self.command,
            *fence.character_id.as_bytes(),
            &self.asked,
        )
        .await?
        {
            return match earlier {
                Ok(receipt) if receipt.transaction_id == self.prepared.transaction => Ok(()),
                _ => Err(rejected("equipment command has another receipt")),
            };
        }
        let content = self.content.as_ref();
        let authority = assert_equipment_fence_in_transaction(
            tx,
            &context.recovery,
            &context.node,
            fence,
            self.command,
            content.source_digest(),
        )
        .await?;
        let worn = read_equipment_in_transaction(tx, &authority).await?;
        if precheck_move(tx, &authority, &worn, content, self.request)
            .await?
            .is_some()
        {
            return Err(rejected("equipment changed since memory"));
        }
        if let Some(last) = &self.last {
            last.write(tx, fence.character_id)
                .await
                .map_err(|error| match error {
                    QueuedItemError::Unavailable(error) => EquipmentError::Durability(error),
                    QueuedItemError::Refused => rejected("equipment last worn time"),
                })?;
        }
        let time = MoveTime::Before {
            prepared: &self.prepared,
            at: self.at,
        };
        apply_resolved_equipment_in_transaction(
            tx,
            &authority,
            &worn,
            content,
            &self.resolved,
            &self.asked,
            time,
        )
        .await?;
        Ok(())
    }
}

impl<C: EquipmentMoveContent + Send + Sync + 'static> QueuedItemWrite for QueuedWornMove<C> {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            self.run(tx, context).await.map_err(|error| match error {
                EquipmentError::Rejected(reason) => QueuedItemError::because(reason),
                EquipmentError::Database(sqlx::Error::Database(database))
                    if database.code().is_some_and(|code| code.starts_with("23")) =>
                {
                    QueuedItemError::because(format!(
                        "constraint:{}",
                        database.constraint().unwrap_or("none")
                    ))
                }
                EquipmentError::Database(error) => error.into(),
                EquipmentError::Durability(error) => error.into(),
            })
        })
    }
}

impl DurabilityRoot {
    /// [`WearFacts`] of a stored item. Memory only shows them: the writer reads its own rows.
    /// `None` when the item is not stored yet.
    pub async fn observe_wear_facts(
        &self,
        world: [u8; 16],
        item: [u8; 16],
    ) -> std::result::Result<Option<WearFacts>, DurabilityError> {
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                let mut tx =
                    super::super::db::begin_observation_transaction(connection, deadline).await?;
                let row: Option<(i16, String, bool, Option<i64>)> = sqlx::query_as(
                    "SELECT COALESCE((SELECT t.tier FROM game_item_tiers t WHERE t.item_instance_id=i.item_instance_id),0)::smallint, \
                            i.state_revision::text, \
                            m.item_instance_id IS NULL AND s.charges IS NULL AND s.remaining_ms IS NULL AND s.deadline_at IS NULL, \
                            CASE WHEN m.item_instance_id IS NULL AND s.charges IS NULL AND s.deadline_at IS NULL \
                                 THEN s.remaining_ms END \
                       FROM game_item_instances i \
                       LEFT JOIN game_item_timed_states s ON s.item_instance_id=i.item_instance_id \
                       LEFT JOIN LATERAL (SELECT b.item_instance_id FROM game_item_imbuements b \
                                           WHERE b.item_instance_id=i.item_instance_id LIMIT 1) m ON true \
                      WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid AND i.lifecycle=1",
                )
                .bind(item.as_slice())
                .bind(world.as_slice())
                .fetch_optional(&mut *tx)
                .await?;
                super::super::db::commit_semantic_read(tx, deadline).await?;
                row.map(|(tier, revision, bare, time)| -> std::result::Result<_, DurabilityError> {
                    Ok(WearFacts {
                        tier: u8::try_from(tier).map_err(|_| DurabilityError::InvalidStoredState)?,
                        state_revision: revision
                            .parse()
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        bare,
                        time: time
                            .map(u64::try_from)
                            .transpose()
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                    })
                })
                .transpose()
            })
        })
        .await
    }
}

#[cfg(test)]
#[path = "queued_tests.rs"]
mod tests;
