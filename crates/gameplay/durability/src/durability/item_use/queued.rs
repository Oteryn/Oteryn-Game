//! Uses that the player was answered from memory (channel memory save design 8.3, step 2).
//!
//! They run the statements of `commit_item_use` and `commit_item_fluid` on the saver's
//! transaction. Every id, quantity and place was fixed when the player acted, and the writers
//! compare them with the locked rows as they always did.
use super::fluid::{ItemFluidRequest, write_fluid};
use super::*;
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::item_queue::{
    QueuedFuture, QueuedItemError, QueuedItemWrite, QueuedWriteContext,
};
use crate::durability::item_transfer::InventoryItem;

/// `ItemUseCause` 5265 `RuneCharge` (migration 5265). Only the list of the Channel writes it: a
/// cast by transaction pays its rune in the receipt of the cast.
pub const RUNE_CHARGE_CAUSE: u32 = 5265;

fn refused(error: ItemUseError) -> QueuedItemError {
    let reason = format!("{error:?}");
    match error {
        ItemUseError::Unavailable(error) => QueuedItemError::Unavailable(error),
        ItemUseError::InvalidInput
        | ItemUseError::AuthorityRejected
        | ItemUseError::StaleState
        | ItemUseError::ConflictingCommand
        | ItemUseError::Cooldown => QueuedItemError::because(reason),
    }
}

/// One plain food or potion, or one charge of a rune that a cast from memory used.
#[derive(Debug)]
pub struct QueuedUse {
    request: ItemUseRequest,
    equipped: bool,
}

impl QueuedUse {
    /// `None` when the result of this use is only known after its transaction, or when the
    /// request is malformed. Such a use is committed before the player is answered.
    ///
    /// `in_tibiadrome` says where the user stands. A potion there may be spared, which its
    /// transaction decides from the stored run of the arena. A rune there is never used up, and
    /// a worn one belongs to the transaction of its cast.
    #[must_use]
    pub fn new(request: ItemUseRequest, equipped: bool, in_tibiadrome: bool) -> Option<Self> {
        let known = (request.kind == ItemUseKind::Food
            || (request.kind == ItemUseKind::Potion && !in_tibiadrome)
            || (request.kind == ItemUseKind::RuneCharge && !in_tibiadrome && !equipped))
            && oteryn_gameplay_progression::condition_potions::ConditionPotion::from_key(
                &request.source_definition.production_key,
            )
            .is_none()
            && request.validate().is_ok();
        known.then_some(Self { request, equipped })
    }

    /// The id that its entry has in the list, too.
    #[must_use]
    pub const fn transaction_id(&self) -> [u8; 16] {
        self.request.transaction_id
    }

    /// The items that a later action may depend on.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        let flask = match &self.request.flask {
            ItemUseFlaskPlan::Stack {
                item_instance_id, ..
            }
            | ItemUseFlaskPlan::New {
                item_instance_id, ..
            } => Some(*item_instance_id),
            ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
        };
        std::iter::once(self.request.source_item_instance_id)
            .chain(flask)
            .collect()
    }

    /// What the Character carries after this use. `None` when `carried` is not what it was
    /// planned from.
    #[must_use]
    pub fn after(&self, carried: &ItemUseInventory) -> Option<ItemUseInventory> {
        let mut after = carried.clone();
        let source = self.request.source_item_instance_id;
        let item = item_mut(&mut after, source, self.equipped)?;
        if item.definition != self.request.source_definition
            || item.quantity != self.request.source_quantity_before
        {
            return None;
        }
        item.quantity = item.quantity.checked_sub(1)?;
        if item.quantity == 0 {
            after
                .equipment
                .retain(|item| item.item_instance_id != source);
            if let Some(backpack) = &mut after.backpack {
                backpack
                    .entries
                    .retain(|entry| entry.item.item_instance_id != source);
            }
            after
                .nested
                .retain(|(_, entry)| entry.item.item_instance_id != source);
            after.keys.retain(|(item, _)| *item != source);
            after.fluids.remove(&source);
        }
        match &self.request.flask {
            ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => {}
            ItemUseFlaskPlan::Stack {
                item_instance_id,
                definition,
                quantity_before,
            } => {
                let stack = item_mut(&mut after, *item_instance_id, false)?;
                if stack.definition != *definition || stack.quantity != *quantity_before {
                    return None;
                }
                stack.quantity = stack.quantity.checked_add(1)?;
            }
            // Its ordinal is above every other one, and the newest entry stands first.
            ItemUseFlaskPlan::New {
                item_instance_id,
                definition,
                placement_ordinal,
            } => after.backpack.as_mut()?.entries.insert(
                0,
                BackpackEntry {
                    item: InventoryItem {
                        item_instance_id: *item_instance_id,
                        definition: definition.clone(),
                        quantity: 1,
                    },
                    placement_ordinal: *placement_ordinal,
                },
            ),
        }
        Some(after)
    }
}

/// An item of the copy: worn, or anywhere in the backpack.
fn item_mut(
    carried: &mut ItemUseInventory,
    id: [u8; 16],
    equipped: bool,
) -> Option<&mut InventoryItem> {
    if equipped {
        return carried
            .equipment
            .iter_mut()
            .find(|item| item.item_instance_id == id);
    }
    carried
        .backpack
        .iter_mut()
        .flat_map(|backpack| &mut backpack.entries)
        .chain(carried.nested.iter_mut().map(|(_, entry)| entry))
        .map(|entry| &mut entry.item)
        .find(|item| item.item_instance_id == id)
}

impl QueuedItemWrite for QueuedUse {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            let sent = SentUse {
                recovery: &context.recovery,
                node: &context.node,
                fence: &context.fence,
                request: &self.request,
                wire: &[],
                equipped: self.equipped,
                source_target: None,
            };
            match write_use_in_transaction(tx, sent, None).await? {
                Ok(ItemUseOutcome::Written { .. } | ItemUseOutcome::AlreadyCommitted { .. }) => {}
                Err(DromeCubeError::ItemUse(error)) => return Err(refused(error)),
                Err(DromeCubeError::Capacity) => return Err(QueuedItemError::Refused),
            }
            // The Tibiadrome keeps the potion, but memory already shows it as used. No caller
            // may queue a potion there; one that does is refused and not half applied.
            if self.request.kind == ItemUseKind::Potion
                && tibiadrome::replay(tx, &context.fence, &self.request, self.equipped)
                    .await
                    .map_err(refused)?
                    .is_some()
            {
                return Err(QueuedItemError::Refused);
            }
            Ok(())
        })
    }
}

/// One drink from, or one pour between, carried vessels. A splash on the ground takes its times
/// from the database and is not queued.
#[derive(Debug)]
pub struct QueuedFluid {
    /// The fence of the action itself. The receipt stores it, so that a repeated command proves
    /// itself after a reconnect too.
    original: CurrentCharacterItemFence,
    request: ItemFluidRequest,
    wire: Vec<u8>,
}

impl QueuedFluid {
    #[must_use]
    pub fn new(
        original: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        wire: Vec<u8>,
    ) -> Option<Self> {
        request.validate().is_ok().then_some(Self {
            original,
            request,
            wire,
        })
    }

    /// The vessels that a later action may depend on.
    #[must_use]
    pub fn touches(&self) -> Vec<[u8; 16]> {
        self.request
            .changes()
            .map(|change| change.item_instance_id)
            .collect()
    }

    /// What the Character carries after this action. `None` when `carried` is not what it was
    /// planned from.
    #[must_use]
    pub fn after(&self, carried: &ItemUseInventory) -> Option<ItemUseInventory> {
        after_fluid(&self.request, carried)
    }
}

fn after_fluid(request: &ItemFluidRequest, carried: &ItemUseInventory) -> Option<ItemUseInventory> {
    let mut after = carried.clone();
    for change in request.changes() {
        let id = change.item_instance_id;
        let vessel = item_mut(&mut after, id, false)?;
        // The writer takes single vessels only.
        if vessel.definition != change.definition
            || vessel.quantity != 1
            || after.fluids.get(&id).copied().unwrap_or(0) != change.fluid_before
        {
            return None;
        }
        if change.fluid_after == 0 {
            after.fluids.remove(&id);
        } else {
            after.fluids.insert(id, change.fluid_after);
        }
    }
    Some(after)
}

impl QueuedItemWrite for QueuedFluid {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            match assert_item_only_fence(tx, &context.fence, &context.node).await? {
                Ok(_) => {}
                Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
                Err(_) => return Err(QueuedItemError::Refused),
            }
            write_fluid(tx, &self.original, &self.request, None, &self.wire)
                .await
                .map(|_| ())
                .map_err(refused)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(key: &str) -> TypedDefinitionRef {
        TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "r1".into(),
        }
    }

    fn id(last: u8) -> [u8; 16] {
        let mut id = [0; 16];
        id[0] = 1;
        id[6] = 0x70;
        id[8] = 0x80;
        id[15] = last;
        id
    }

    fn request(kind: ItemUseKind, flask: ItemUseFlaskPlan) -> ItemUseRequest {
        ItemUseRequest {
            kind,
            command_id: 1,
            content_revision: "c".into(),
            ruleset_revision: "r".into(),
            sim_revision: "s".into(),
            transaction_id: id(1),
            event_id: id(2),
            occurred_at_unix_ms: 1,
            server_build_id: "build".into(),
            source_item_instance_id: id(3),
            source_definition: definition("oteryn:item.potion"),
            source_quantity_before: 10,
            flask,
        }
    }

    #[test]
    fn a_potion_touches_its_stack_and_its_flask() {
        let flask = ItemUseFlaskPlan::New {
            item_instance_id: id(4),
            definition: definition("oteryn:item.flask"),
            placement_ordinal: 7,
        };
        let queued = QueuedUse::new(request(ItemUseKind::Potion, flask), false, false);
        assert_eq!(queued.map(|use_| use_.touches()), Some(vec![id(3), id(4)]));
    }

    #[test]
    fn a_use_decided_by_its_transaction_is_not_queued() {
        for kind in [
            ItemUseKind::Concoction,
            ItemUseKind::PromotionScroll,
            ItemUseKind::PremiumScroll,
            ItemUseKind::TempleScroll,
            ItemUseKind::MountTaming,
        ] {
            assert!(QueuedUse::new(request(kind, ItemUseFlaskPlan::None), false, false).is_none());
        }
        // A potion in the Tibiadrome may be spared.
        let potion = |arena| {
            let request = request(ItemUseKind::Potion, ItemUseFlaskPlan::None);
            QueuedUse::new(request, false, arena)
        };
        assert!(potion(false).is_some());
        assert!(potion(true).is_none());
        let mut malformed = request(ItemUseKind::Food, ItemUseFlaskPlan::None);
        malformed.source_quantity_before = 0;
        assert!(QueuedUse::new(malformed, false, false).is_none());
    }

    #[test]
    fn a_rune_charge_is_queued_from_a_bag_outside_the_arena_only() {
        assert_eq!(ItemUseKind::RuneCharge.code(), RUNE_CHARGE_CAUSE);
        let charge = |equipped, arena| {
            let request = request(ItemUseKind::RuneCharge, ItemUseFlaskPlan::None);
            QueuedUse::new(request, equipped, arena)
        };
        assert!(charge(true, false).is_none());
        assert!(charge(false, true).is_none());
        let queued = charge(false, false);
        assert_eq!(queued.as_ref().map(QueuedUse::touches), Some(vec![id(3)]));
        let after = queued.as_ref().and_then(|use_| use_.after(&carried(10)));
        assert_eq!(after.as_ref().and_then(|after| quantity(after, 3)), Some(9));
        // The same charge cannot be taken twice from what it was planned from.
        let again = after.and_then(|after| queued.and_then(|use_| use_.after(&after)));
        assert_eq!(again, None);
    }

    fn carried(quantity: u32) -> ItemUseInventory {
        let entry = |last, key, quantity, placement_ordinal| BackpackEntry {
            item: InventoryItem {
                item_instance_id: id(last),
                definition: definition(key),
                quantity,
            },
            placement_ordinal,
        };
        ItemUseInventory {
            content_revision: "c".into(),
            ruleset_revision: "r".into(),
            equipment: Vec::new(),
            backpack: Some(crate::durability::item_transfer::CharacterBackpack {
                backpack: InventoryItem {
                    item_instance_id: id(9),
                    definition: definition("oteryn:item.bag"),
                    quantity: 1,
                },
                entries: vec![
                    entry(5, "oteryn:item.flask", 7, 4),
                    entry(6, "oteryn:item.vial", 1, 3),
                    entry(7, "oteryn:item.vial", 1, 2),
                ],
                fluids: Default::default(),
            }),
            nested: vec![(id(8), entry(3, "oteryn:item.potion", quantity, 1))],
            keys: Vec::new(),
            fluids: [(id(6), 10)].into(),
            bound: Default::default(),
            timed: Default::default(),
            torches: Default::default(),
        }
    }

    fn quantity(carried: &ItemUseInventory, last: u8) -> Option<u32> {
        let mut copy = carried.clone();
        item_mut(&mut copy, id(last), false).map(|item| item.quantity)
    }

    #[test]
    fn a_potion_leaves_one_less_and_one_flask_more() {
        let flask = ItemUseFlaskPlan::Stack {
            item_instance_id: id(5),
            definition: definition("oteryn:item.flask"),
            quantity_before: 7,
        };
        let queued = QueuedUse::new(request(ItemUseKind::Potion, flask), false, false);
        let after = queued.as_ref().and_then(|use_| use_.after(&carried(10)));
        assert_eq!(after.as_ref().and_then(|after| quantity(after, 3)), Some(9));
        assert_eq!(after.as_ref().and_then(|after| quantity(after, 5)), Some(8));
        // Planned from ten, so it does not fit a copy that already shows nine.
        assert_eq!(queued.and_then(|use_| use_.after(&carried(9))), None);
    }

    #[test]
    fn the_last_potion_is_gone_and_its_new_flask_stands_first() {
        let flask = ItemUseFlaskPlan::New {
            item_instance_id: id(4),
            definition: definition("oteryn:item.other_flask"),
            placement_ordinal: 5,
        };
        let mut last = request(ItemUseKind::Potion, flask);
        last.source_quantity_before = 1;
        let after = QueuedUse::new(last, false, false).and_then(|use_| use_.after(&carried(1)));
        assert_eq!(after.as_ref().and_then(|after| quantity(after, 3)), None);
        let first = after
            .and_then(|after| after.backpack)
            .and_then(|backpack| backpack.entries.into_iter().next());
        assert_eq!(first.map(|entry| entry.item.item_instance_id), Some(id(4)));
    }

    #[test]
    fn a_pour_moves_the_fluid_once() {
        let change = |last, before, after| super::super::fluid::ItemFluidChange {
            item_instance_id: id(last),
            definition: definition("oteryn:item.vial"),
            fluid_before: before,
            fluid_after: after,
        };
        let pour = ItemFluidRequest {
            command_id: 1,
            transaction_id: id(1),
            change: change(6, 10, 0),
            other: Some(change(7, 0, 10)),
        };
        let after = after_fluid(&pour, &carried(1));
        assert_eq!(
            after.as_ref().map(|after| after.fluids.clone()),
            Some([(id(7), 10)].into())
        );
        assert_eq!(after.and_then(|after| after_fluid(&pour, &after)), None);
    }
}
