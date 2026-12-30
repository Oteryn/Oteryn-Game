//! Moves inside the carried tree that the player was answered from memory (channel memory save
//! design 8.3, step 2).
//!
//! [`plan_carried_move`] decides such a move from the session's copy of the tree with the rules
//! of `plan_loop_destination`, and fixes the ids and the resulting quantities. [`QueuedMove`]
//! later runs the ordinary transaction. It locks and plans again from the stored rows, as it
//! always did, and refuses when that plan is not the one the player saw.
//!
//! Only the backpack tree is planned here, a drop of a plain item from it, and the pickup of a
//! drop that is not saved yet ([`plan_dropped_pickup`]). The caller proves that the tile of a drop
//! is a plain one with room. [`quick_loot`] empties corpses with the same rules. Every other
//! pickup, a depot, an Inbox, a House and equipment have owners, limits or derived values that
//! only their transaction decides.
use super::*;
use crate::durability::item_loop_move::CUSTODY_ITEMS;
use crate::durability::item_mint_audit::{Type2Transaction, check_uuid_v7};
use crate::durability::item_queue::{
    QueuedFuture, QueuedItem, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use crate::durability::item_use::ItemUseInventory;
use crate::durability::spell_owner_commit::SpellLane;
use std::collections::BTreeMap;
use std::sync::Arc;

pub mod quick_loot;

/// The ids and results of a move as they were shown to the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreparedLoopMove {
    pub(super) transaction_id: [u8; 16],
    pub(super) event_id: [u8; 16],
    pub(super) fresh_id: Option<[u8; 16]>,
    /// Every changed item with its quantity before and after, in the order of the receipt.
    pub(super) lines: Vec<([u8; 16], u32, u32)>,
    /// The container that holds the placed item, when one was placed.
    pub(super) parent: Option<[u8; 16]>,
}

/// The ids a caller fixes before it queues a move. `fresh` becomes the split off stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveIds {
    pub transaction: [u8; 16],
    pub event: [u8; 16],
    pub fresh: [u8; 16],
}

#[derive(Debug)]
pub enum CarriedMove {
    Planned(Box<PlannedMove>),
    Refused(LoopMoveRefusal),
    /// The copy does not hold everything this move depends on. Its transaction decides.
    NotFromMemory,
}

#[derive(Debug)]
pub struct PlannedMove {
    /// The carried tree after the move.
    pub after: ItemUseInventory,
    request: LoopMoveRequest,
    slot: Option<u32>,
    prepared: PreparedLoopMove,
    touches: Vec<[u8; 16]>,
    /// What lies on the Ground afterwards, for a drop.
    dropped: Option<InventoryItem>,
    /// The unsaved drop that a pickup takes from the Ground.
    lifted: Option<Arc<LoopGroundItem>>,
}

impl PlannedMove {
    /// Every item and container that the move depends on or changes.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        self.touches.clone()
    }

    /// This move as an entry of the list, and the carried tree after it. A drop and a pickup are
    /// saved under `lane`, as every writer of the Ground is.
    #[must_use]
    pub fn into_queued<C>(
        self,
        fence: &CurrentCharacterItemFence,
        command: CommandRef,
        content: Arc<C>,
        lane: &SpellLane,
    ) -> (QueuedItem, ItemUseInventory)
    where
        C: ItemLoopContent + Send + Sync + 'static,
    {
        let id = self.prepared.transaction_id;
        // A placed entry is the first of its container already.
        let sorts = self.slot.is_some_and(|slot| slot > 0) && self.prepared.parent.is_some();
        let changed = self
            .prepared
            .lines
            .iter()
            .map(|(item, _, _)| *item)
            .collect();
        let shown = self
            .dropped
            .and_then(|item| shown_drop(item, &self.request.destination, fence, id));
        let write = QueuedMove {
            command,
            content,
            request: self.request,
            slot: self.slot,
            prepared: self.prepared,
        };
        let item = QueuedItem::new(id, fence, self.touches, Arc::new(write));
        // A permutation also changes the siblings of the placed entry, so there the whole path
        // stays apart from the other members of a group.
        let item = if sorts {
            item
        } else {
            item.changing_only(changed)
        };
        let item = match (shown, self.lifted) {
            (Some(shown), _) => item.dropping(shown).under_lane(lane.clone()),
            (None, Some(lifted)) => item.lifting(lifted).under_lane(lane.clone()),
            (None, None) => item,
        };
        (item, self.after)
    }
}

/// The item on the Ground as its stored row will be read. The ordinal is not known before the
/// save; whoever shows the item puts it above everything that is stored.
fn shown_drop(
    item: InventoryItem,
    destination: &LoopDestination,
    fence: &CurrentCharacterItemFence,
    transaction: [u8; 16],
) -> Option<LoopGroundItem> {
    let LoopDestination::Ground(ground) = destination else {
        return None;
    };
    Some(LoopGroundItem {
        native_corpse: false,
        player_corpse: false,
        source_native_ground: false,
        source_plain_corpse: false,
        field_collision: None,
        stack_ordinal: u64::MAX,
        item: GroundItemInstance {
            item_instance_id: item.item_instance_id,
            world_id: fence.runtime_scope.world_id(),
            runtime_scope: fence.runtime_scope,
            definition: item.definition,
            quantity: item.quantity,
            runtime_scope_ownership_generation: fence.scope_ownership_generation.get(),
            ground: GroundPlacement {
                spatial_position: ground.spatial_position.clone(),
                corpse_ref: [ITEM_LOOP_DROP_REF_PREFIX, transaction.as_slice()].concat(),
                map_revision: ground.map_revision.clone(),
                content_revision: ground.content_revision.clone(),
                native_room_placement_context: ground.placement_context.clone(),
            },
            // The copy of the carried items does not know where a whole stack came from.
            minted_transaction_id: transaction,
        },
    })
}

struct Tree<'a> {
    root: [u8; 16],
    items: BTreeMap<[u8; 16], ([u8; 16], &'a BackpackEntry)>,
}

impl<'a> Tree<'a> {
    fn of(inventory: &'a ItemUseInventory) -> Option<Self> {
        let backpack = inventory.backpack.as_ref()?;
        let root = backpack.backpack.item_instance_id;
        let items = backpack
            .entries
            .iter()
            .map(|entry| (root, entry))
            .chain(
                inventory
                    .nested
                    .iter()
                    .map(|(parent, entry)| (*parent, entry)),
            )
            .map(|(parent, entry)| (entry.item.item_instance_id, (parent, entry)))
            .collect();
        Some(Self { root, items })
    }

    /// The containers from `item` up to the backpack, nearest first; `None` outside the tree.
    fn ancestors(&self, item: [u8; 16]) -> Option<Vec<[u8; 16]>> {
        let mut path = Vec::new();
        let mut current = item;
        while current != self.root {
            let (parent, _) = self.items.get(&current)?;
            if path.len() > ITEM_LOOP_DEPTH_MAX as usize {
                return None;
            }
            path.push(*parent);
            current = *parent;
        }
        Some(path)
    }

    /// The direct entries of a container, newest first.
    fn entries(&self, parent: [u8; 16]) -> Vec<&'a BackpackEntry> {
        let mut entries: Vec<_> = self
            .items
            .values()
            .filter(|(holder, _)| *holder == parent)
            .map(|(_, entry)| *entry)
            .collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.placement_ordinal));
        entries
    }

    /// How many levels lie below `item`.
    fn height(&self, item: [u8; 16]) -> Option<usize> {
        let own = self.ancestors(item)?.len();
        let mut height = 0;
        for id in self.items.keys() {
            let path = self.ancestors(*id)?;
            if path.contains(&item) {
                height = height.max(path.len().checked_sub(own)?);
            }
        }
        Some(height)
    }
}

/// Decide a move whose source and destination are both in the backpack tree.
///
/// `ordinary` says whether a definition is a plain container. A corpse in a backpack retires at
/// a time that only the database knows, so a move into one is not planned.
pub fn plan_carried_move<C: ItemLoopContent>(
    inventory: &ItemUseInventory,
    content: &C,
    ordinary: impl Fn(&TypedDefinitionRef) -> bool,
    (request, slot): (&LoopMoveRequest, Option<u32>),
    ids: MoveIds,
) -> CarriedMove {
    if request.pickup_cell.is_some() {
        return CarriedMove::NotFromMemory;
    }
    match plan(inventory, content, ordinary, (request, slot), ids, None) {
        Ok(Some(planned)) => CarriedMove::Planned(Box::new(planned)),
        Ok(None) => CarriedMove::NotFromMemory,
        Err(refusal) => CarriedMove::Refused(refusal),
    }
}

/// Decide the pickup of `drop` into the main backpack or a carried container.
///
/// The caller read `drop` from the unsaved entries of the list. The stored rows do not have it
/// yet, so no writer beside the list can have taken it, and the pickup is saved behind the drop.
/// `limit` is the most that everything carried may weigh, see `item_transfer::queued::carried_limit`.
/// Whatever is not plainly fine is left to the transaction, which refuses in its own words.
pub fn plan_dropped_pickup<C: ItemLoopContent>(
    (inventory, limit): (&ItemUseInventory, u64),
    drop: &Arc<LoopGroundItem>,
    content: &C,
    ordinary: impl Fn(&TypedDefinitionRef) -> bool,
    (request, slot): (&LoopMoveRequest, Option<u32>),
    ids: MoveIds,
) -> CarriedMove {
    let lying = &drop.item;
    let source = InventoryItem {
        item_instance_id: lying.item_instance_id,
        definition: lying.definition.clone(),
        quantity: lying.quantity,
    };
    let into_the_pouch = match request.destination {
        LoopDestination::MainBackpack => false,
        LoopDestination::Container(parent) => is_carried_pouch(inventory, parent),
        LoopDestination::Ground(_) => true,
    };
    let weight = content.weight_of(&source.definition).ok().and_then(|unit| {
        crate::durability::item_transfer::queued::carried_weight(inventory, content)?
            .checked_add(u64::from(unit) * u64::from(source.quantity))
    });
    if only_its_transaction_knows(&source.definition)
        || into_the_pouch
        || request.item != source.item_instance_id
        || request.pickup_cell.as_ref() != Some(&lying.ground.spatial_position)
        || request.count.is_some_and(|count| count != source.quantity)
        || weight.is_none_or(|weight| weight > limit)
    {
        return CarriedMove::NotFromMemory;
    }
    let whole = LoopMoveRequest {
        count: None,
        ..request.clone()
    };
    match plan(
        inventory,
        content,
        ordinary,
        (&whole, slot),
        ids,
        Some(&source),
    ) {
        Ok(Some(mut planned)) => {
            planned.lifted = Some(Arc::clone(drop));
            CarriedMove::Planned(Box::new(planned))
        }
        Ok(None) | Err(_) => CarriedMove::NotFromMemory,
    }
}

/// The pickup of such an item starts a timer, or is undone by the server.
fn only_its_transaction_knows(definition: &TypedDefinitionRef) -> bool {
    [
        first_move_decay::MIMAR_CRYSTAL_KEY,
        crate::durability::world_event::bank_robbery::BAG,
    ]
    .contains(&definition.production_key.as_str())
}

fn is_carried_pouch(inventory: &ItemUseInventory, item: [u8; 16]) -> bool {
    inventory
        .nested
        .iter()
        .map(|(_, entry)| &entry.item)
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
        )
        .any(|carried| {
            carried.item_instance_id == item
                && carried.definition.production_key == CUSTODY_ITEMS.pouch
        })
}

/// `lifted` lies on the Ground or in a corpse: the source is not in the tree then.
fn plan<C: ItemLoopContent>(
    inventory: &ItemUseInventory,
    content: &C,
    ordinary: impl Fn(&TypedDefinitionRef) -> bool,
    (request, slot): (&LoopMoveRequest, Option<u32>),
    ids: MoveIds,
    lifted: Option<&InventoryItem>,
) -> Result<Option<PlannedMove>, LoopMoveRefusal> {
    use LoopMoveRefusal::{NoRoom, NotSupported, Rejected};
    if lifted.is_some() != request.pickup_cell.is_some()
        || [ids.transaction, ids.event, ids.fresh]
            .iter()
            .any(|id| check_uuid_v7(id).is_err())
    {
        return Ok(None);
    }
    let Some(tree) = Tree::of(inventory) else {
        return Ok(None);
    };
    let parent = match request.destination {
        LoopDestination::MainBackpack => tree.root,
        LoopDestination::Container(parent) => parent,
        LoopDestination::Ground(_) if slot.is_none() => {
            return plan_drop(inventory, content, &tree, request, ids);
        }
        LoopDestination::Ground(_) => return Ok(None),
    };
    let place = match lifted {
        Some(source) if !tree.items.contains_key(&request.item) => {
            Some((None, source, Vec::new(), Some(0)))
        }
        Some(_) => None,
        None => tree
            .items
            .get(&request.item)
            .zip(tree.ancestors(request.item))
            .map(|((from, source), path)| {
                (Some(*from), &source.item, path, tree.height(request.item))
            }),
    };
    let (Some((from, source, from_path, height)), Some(above)) = (place, tree.ancestors(parent))
    else {
        return Ok(None);
    };
    let holder = if parent == tree.root {
        inventory.backpack.as_ref().map(|bag| &bag.backpack)
    } else {
        tree.items.get(&parent).map(|(_, entry)| &entry.item)
    };
    let Some(holder) = holder.filter(|holder| ordinary(&holder.definition)) else {
        return Ok(None);
    };
    let definition = &source.definition;
    if deployment::fragile(&definition.production_key) {
        return Ok(None);
    }
    let quantity = source.quantity;
    let (Some(facts), Some(height)) = (content.loop_facts(definition), height) else {
        return Ok(None);
    };
    let count = request.count.unwrap_or(quantity);
    if facts.definition != *definition || count == 0 || count > quantity {
        return Err(Rejected);
    }
    let partial = count < quantity;
    if parent == request.item || above.contains(&request.item) {
        return Err(NotSupported);
    }
    let Some(capacity) = content
        .loop_facts(&holder.definition)
        .and_then(|facts| facts.container_capacity)
    else {
        return Err(NotSupported);
    };
    let pouch = holder.definition.production_key == CUSTODY_ITEMS.pouch;
    if (pouch && !is_loot_coin(definition))
        || (content.is_quiver(&holder.definition)
            && (!content.is_ammunition(definition) || height > 0))
        || above.len() + 1 + height > ITEM_LOOP_DEPTH_MAX as usize
    {
        return Err(NotSupported);
    }
    let Ok((maximum, stackable)) = stack_maximum(facts.stack) else {
        return Err(NotSupported);
    };
    if quantity > maximum {
        return Ok(None);
    }

    let entries = tree.entries(parent);
    let here = from == Some(parent);
    let bound = inventory.bound.contains(&request.item);
    let receiver = entries
        .iter()
        .find(|entry| {
            entry.item.item_instance_id != request.item
                && entry.item.definition == *definition
                && entry.item.quantity < maximum
                && inventory.bound.contains(&entry.item.item_instance_id) == bound
        })
        .filter(|_| stackable && !(partial && here));
    // Two bound stacks may be bound by different causes. Only the stored rows know them.
    if bound && receiver.is_some() {
        return Ok(None);
    }
    let topup = receiver.map_or(0, |entry| count.min(maximum - entry.item.quantity));
    let rest = count - topup;
    let occupied = entries.len() - usize::from(here && !partial);
    let limit = capacity.min(GAMEITEM01_CONTAINER_ENTRIES_MAX) as usize;
    if rest > 0 && !pouch && occupied + 1 > limit {
        return Err(NoRoom);
    }
    if rest > 0
        && (partial || lifted.is_some())
        && !pouch
        && i64::try_from(tree.items.len()).unwrap_or(i64::MAX) >= ITEM_LOOP_TREE_ITEMS_MAX
    {
        return Err(NoRoom);
    }

    let mut lines = Vec::with_capacity(3);
    if let Some(entry) = receiver {
        let before = entry.item.quantity;
        lines.push((entry.item.item_instance_id, before, before + topup));
    }
    let left = if partial { quantity - count } else { rest };
    lines.push((request.item, quantity, left));
    let fresh_id = partial.then_some(ids.fresh);
    if partial && rest > 0 {
        lines.push((ids.fresh, 0, rest));
    }
    if lines.iter().any(|(item, _, _)| inventory.clock_runs(item)) {
        return Ok(None);
    }
    let mut touches: Vec<_> = lines.iter().map(|(item, _, _)| *item).collect();
    touches.push(parent);
    touches.extend(above);
    touches.extend(from_path);
    touches.sort_unstable();
    touches.dedup();

    let after = apply(
        inventory,
        &lines,
        (rest > 0).then(|| Placed {
            parent,
            moved: request.item,
            entry: InventoryItem {
                item_instance_id: fresh_id.unwrap_or(request.item),
                definition: definition.clone(),
                quantity: rest,
            },
            slot,
        }),
    );
    let Some(after) = after else {
        return Ok(None);
    };
    Ok(Some(PlannedMove {
        after,
        request: request.clone(),
        slot,
        prepared: PreparedLoopMove {
            transaction_id: ids.transaction,
            event_id: ids.event,
            fresh_id,
            lines,
            parent: (rest > 0).then_some(parent),
        },
        touches,
        dropped: None,
        lifted: None,
    }))
}

/// Put a carried stack, or a part of it, on a tile. What the stored rows know better is left to
/// the transaction: a container and what lies in it, a fluid that spills, a key, a bound item,
/// one that breaks and one on which a clock runs.
fn plan_drop<C: ItemLoopContent>(
    inventory: &ItemUseInventory,
    content: &C,
    tree: &Tree<'_>,
    request: &LoopMoveRequest,
    ids: MoveIds,
) -> Result<Option<PlannedMove>, LoopMoveRefusal> {
    let (Some((_, source)), Some(path), Some(height)) = (
        tree.items.get(&request.item),
        tree.ancestors(request.item),
        tree.height(request.item),
    ) else {
        return Ok(None);
    };
    let definition = &source.item.definition;
    let quantity = source.item.quantity;
    let Some(facts) = content.loop_facts(definition) else {
        return Ok(None);
    };
    let count = request.count.unwrap_or(quantity);
    if facts.definition != *definition || count == 0 || count > quantity {
        return Err(LoopMoveRefusal::Rejected);
    }
    let Ok((maximum, _)) = stack_maximum(facts.stack) else {
        return Err(LoopMoveRefusal::NotSupported);
    };
    if quantity > maximum
        || height > 0
        || facts.container_capacity.is_some()
        || inventory.fluids.contains_key(&request.item)
        || inventory.bound.contains(&request.item)
        || inventory.clock_runs(&request.item)
        || inventory.key_action(request.item).is_some()
        || deployment::fragile(&definition.production_key)
        || oteryn_gameplay_quests::quest::reward_callbacks::breaks_on_drop(
            &definition.production_key,
            &definition.revision_ref,
        )
    {
        return Ok(None);
    }
    let fresh_id = (count < quantity).then_some(ids.fresh);
    // A whole stack keeps its id and its quantity, and only leaves the tree.
    let (lines, left) = match fresh_id {
        Some(fresh) => (
            vec![
                (request.item, quantity, quantity - count),
                (fresh, 0, count),
            ],
            quantity - count,
        ),
        None => (vec![(request.item, quantity, quantity)], 0),
    };
    let Some(after) = apply(inventory, &[(request.item, quantity, left)], None) else {
        return Ok(None);
    };
    let mut touches: Vec<_> = lines.iter().map(|(item, _, _)| *item).collect();
    touches.extend(path);
    touches.sort_unstable();
    touches.dedup();
    Ok(Some(PlannedMove {
        after,
        request: request.clone(),
        slot: None,
        prepared: PreparedLoopMove {
            transaction_id: ids.transaction,
            event_id: ids.event,
            fresh_id,
            lines,
            parent: None,
        },
        touches,
        dropped: Some(InventoryItem {
            item_instance_id: fresh_id.unwrap_or(request.item),
            definition: definition.clone(),
            quantity: count,
        }),
        lifted: None,
    }))
}

struct Placed {
    parent: [u8; 16],
    moved: [u8; 16],
    entry: InventoryItem,
    slot: Option<u32>,
}

/// The tree with the new quantities, and with the placed item in its container.
fn apply(
    inventory: &ItemUseInventory,
    lines: &[([u8; 16], u32, u32)],
    placed: Option<Placed>,
) -> Option<ItemUseInventory> {
    let mut after = inventory.clone();
    // Whether a binding follows a part of a stack is known to the stored rows only, so here it
    // follows every one.
    if lines.iter().any(|(item, _, _)| after.bound.contains(item)) {
        after.bound.extend(lines.iter().map(|(item, _, _)| *item));
    }
    let root = after.backpack.as_ref()?.backpack.item_instance_id;
    let mut flat: Vec<([u8; 16], BackpackEntry)> =
        std::mem::take(&mut after.backpack.as_mut()?.entries)
            .into_iter()
            .map(|entry| (root, entry))
            .chain(std::mem::take(&mut after.nested))
            .collect();
    for (item, _, quantity) in lines {
        for (_, entry) in &mut flat {
            if entry.item.item_instance_id == *item {
                entry.item.quantity = *quantity;
            }
        }
    }
    if let Some(placed) = placed {
        // The whole stack leaves its place first, and the ordinal is taken from what is left.
        if placed.entry.item_instance_id == placed.moved {
            flat.retain(|(_, entry)| entry.item.item_instance_id != placed.moved);
        }
        let mut siblings: Vec<_> = flat
            .iter()
            .enumerate()
            .filter(|(_, (parent, _))| *parent == placed.parent)
            .map(|(index, (_, entry))| (entry.placement_ordinal, index))
            .collect();
        siblings.sort_unstable_by_key(|(ordinal, _)| std::cmp::Reverse(*ordinal));
        let mut ordinal = siblings
            .first()
            .map_or(0, |(newest, _)| *newest)
            .checked_add(1)?;
        // As `container_sort::place_at_slot`: the entries before the slot move up one.
        let slot = placed.slot.map_or(0, |slot| slot as usize);
        for (own, index) in siblings.into_iter().take(slot) {
            flat.get_mut(index)?.1.placement_ordinal = ordinal;
            ordinal = own;
        }
        flat.push((
            placed.parent,
            BackpackEntry {
                item: placed.entry,
                placement_ordinal: ordinal,
            },
        ));
    }
    flat.retain(|(_, entry)| entry.item.quantity > 0);
    let live = |id: &[u8; 16]| {
        flat.iter()
            .any(|(_, entry)| entry.item.item_instance_id == *id)
    };
    let equipped: Vec<_> = after
        .equipment
        .iter()
        .map(|item| item.item_instance_id)
        .collect();
    after
        .keys
        .retain(|(item, _)| *item == root || equipped.contains(item) || live(item));
    after
        .fluids
        .retain(|item, _| *item == root || equipped.contains(item) || live(item));

    // The order of the stored read: by depth, then newest first.
    let parents: BTreeMap<_, _> = flat
        .iter()
        .map(|(parent, entry)| (entry.item.item_instance_id, *parent))
        .collect();
    let depth = |mut parent: [u8; 16]| {
        let mut depth = 1_usize;
        while parent != root && depth <= parents.len() {
            let Some(above) = parents.get(&parent) else {
                break;
            };
            parent = *above;
            depth += 1;
        }
        depth
    };
    flat.sort_by_key(|(parent, entry)| {
        (depth(*parent), std::cmp::Reverse(entry.placement_ordinal))
    });
    for (parent, entry) in flat {
        if parent == root {
            after.backpack.as_mut()?.entries.push(entry);
        } else {
            after.nested.push((parent, entry));
        }
    }
    Some(after)
}

/// One planned move of the list.
pub struct QueuedMove<C> {
    command: CommandRef,
    content: Arc<C>,
    request: LoopMoveRequest,
    slot: Option<u32>,
    prepared: PreparedLoopMove,
}

impl<C> std::fmt::Debug for QueuedMove<C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedMove")
            .field("command", &self.command)
            .field("request", &self.request)
            .field("prepared", &self.prepared)
            .finish_non_exhaustive()
    }
}

impl<C: ItemLoopContent + Send + Sync + 'static> QueuedMove<C> {
    async fn run(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        context: &QueuedWriteContext,
    ) -> LoopResult<()> {
        let fence = &context.fence;
        let intent = move_intent(fence.character_id, &self.request, self.slot, &[], None)?;
        lock_loop_command(tx, self.command).await?;
        if let Some(earlier) =
            committed_loop_move(tx, self.command, fence.character_id, &intent).await?
        {
            return match earlier {
                Ok(receipt) if receipt.transaction_id == self.prepared.transaction_id => Ok(()),
                _ => refuse(LoopMoveRefusal::Rejected),
            };
        }
        // Only the Ground needs the lane, and the saver holds it for a drop and a pickup.
        let permit = context.lane.as_deref().filter(|_| {
            self.request.pickup_cell.is_some()
                || matches!(self.request.destination, LoopDestination::Ground(_))
        });
        let receipt = apply_loop_move_with_source_policy(
            tx,
            permit,
            &context.recovery,
            &context.node,
            fence,
            self.command,
            self.content.as_ref(),
            &self.request,
            &intent,
            None,
            None,
            None,
            None,
            false,
            &[],
            None,
            None,
            Some(&self.prepared),
            None,
        )
        .await?;
        if let Some((slot, parent)) = self.slot.zip(self.prepared.parent) {
            container_sort::place_at_slot(
                tx,
                fence,
                self.command,
                self.content.loop_content_digest(),
                parent,
                receipt.transaction_id,
                slot,
            )
            .await?;
        }
        Ok(())
    }
}

impl<C: ItemLoopContent + Send + Sync + 'static> QueuedItemWrite for QueuedMove<C> {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            match self.run(tx, context).await {
                Ok(()) => Ok(()),
                Err(error) => {
                    let constraint = match &error {
                        LoopError::Database(sqlx::Error::Database(database)) => Some(format!(
                            "constraint:{}",
                            database.constraint().unwrap_or("none")
                        )),
                        _ => None,
                    };
                    Err(match loop_error(error) {
                        Ok(refusal) => QueuedItemError::because(
                            constraint.unwrap_or_else(|| super::refused_at(refusal)),
                        ),
                        Err(error) => QueuedItemError::Unavailable(error),
                    })
                }
            }
        })
    }
}

#[cfg(test)]
const GOLD_POUCH: &str = "oteryn:item.tibia.i23721";
#[cfg(test)]
mod tests;
