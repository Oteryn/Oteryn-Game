//! Items made by a cast that the player has seen already (channel memory save design 8.3).
//!
//! [`CarriedGrant`] plans the cast from the copy of what the Character carries, by the rules that
//! the stored cast plans its rows with: the reagent from the newest stack, the made items into
//! the partly filled stacks of the main backpack, oldest first, and the rest into new entries
//! behind them. The entry holds that plan with the ids of the new items. Its writer reads the
//! same rows under their locks and refuses when they would give another plan, because memory
//! shows the first one. Only the revisions of the stacks are taken from the rows; the copy holds
//! none.
//!
//! Nothing here reaches the Ground: a cast whose items do not fit is left to its transaction, so
//! the entry needs neither the spell lane nor the owner lock.
use super::super::super::item_transfer::{BackpackEntry, InventoryItem};
use super::super::super::item_use::ItemUseInventory;
use super::*;

/// What a stack states as its revision until the writer has read its row.
const UNREAD_REVISION: u64 = 1;

/// The items that one cast takes and makes, and what is carried after each step.
#[derive(Debug)]
pub struct CarriedGrant {
    after: ItemUseInventory,
    backpack: QualifiedItemDefinition,
    /// Where the cast was made. Every line of the receipt names it.
    ground: GroundPlacement,
    parent: [u8; 16],
    /// What the cast makes, one row for each kind.
    grants: Vec<(QualifiedItemDefinition, u32)>,
    /// One item for each operation of the cast, in its order.
    changed: Vec<[u8; 16]>,
    /// The new items and their places in the main backpack.
    placed: Vec<([u8; 16], u64)>,
}

impl CarriedGrant {
    /// `None` without a main backpack of this definition.
    #[must_use]
    pub fn new(
        carried: &ItemUseInventory,
        backpack: &QualifiedItemDefinition,
        ground: &GroundPlacement,
    ) -> Option<Self> {
        let worn = &carried.backpack.as_ref()?.backpack;
        (worn.definition == backpack.definition && backpack.container_capacity.is_some()).then(
            || Self {
                after: carried.clone(),
                backpack: backpack.clone(),
                ground: ground.clone(),
                parent: worn.item_instance_id,
                grants: Vec::new(),
                changed: Vec::new(),
                placed: Vec::new(),
            },
        )
    }

    fn entries(&mut self) -> Option<&mut Vec<BackpackEntry>> {
        Some(&mut self.after.backpack.as_mut()?.entries)
    }

    /// One unit of `reagent` from the newest stack in the main backpack. `None` when there is
    /// none, when it is worn, or when an earlier use still holds that stack.
    pub fn consume(
        &mut self,
        reagent: &QualifiedItemDefinition,
        reserved: &[[u8; 16]],
    ) -> Option<DurableInventoryConsumption> {
        // The stored cast takes a worn one first, which moves the equipment as well.
        if self
            .after
            .equipment
            .iter()
            .any(|item| item.definition == reagent.definition)
        {
            return None;
        }
        let parent = self.parent;
        let entries = self.entries()?;
        let index = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.item.definition == reagent.definition)
            .max_by_key(|(_, entry)| entry.placement_ordinal)
            .map(|(index, _)| index)?;
        let entry = entries.get_mut(index)?;
        let item = entry.item.item_instance_id;
        let (before, ordinal) = (entry.item.quantity, entry.placement_ordinal);
        if before == 0 || before > reagent.stack_maximum || reserved.contains(&item) {
            return None;
        }
        entry.item.quantity = before - 1;
        if entry.item.quantity == 0 {
            entries.remove(index);
        }
        self.changed.push(item);
        Some(DurableInventoryConsumption {
            item_instance_id: item,
            definition: reagent.clone(),
            state_revision: UNREAD_REVISION,
            quantity_before: before,
            quantity_after: before - 1,
            custody: InventoryCustody::Container { parent, ordinal },
            caster_ground: self.ground.clone(),
        })
    }

    /// Fill the partly filled stacks of the main backpack, and say what is left to make. `None`
    /// when a stack was changed by this cast already, or when the item decays: its clock starts
    /// with the row.
    pub fn merge(
        &mut self,
        definition: &QualifiedItemDefinition,
        quantity: u32,
    ) -> Option<(Vec<DurableInventoryGrantReservation>, u32)> {
        if quantity == 0
            || !stays_as_it_is(definition)
            || self.grants.iter().any(|(made, _)| made == definition)
        {
            return None;
        }
        self.grants.push((definition.clone(), quantity));
        if definition.stack_maximum <= 1 {
            return Some((Vec::new(), quantity));
        }
        let parent = self.parent;
        let mut stacks: Vec<&mut BackpackEntry> = self
            .after
            .backpack
            .as_mut()?
            .entries
            .iter_mut()
            .filter(|entry| {
                entry.item.definition == definition.definition
                    && entry.item.quantity < definition.stack_maximum
            })
            .collect();
        stacks.sort_by_key(|entry| entry.placement_ordinal);
        let mut remaining = quantity;
        let mut merged = Vec::new();
        for stack in stacks {
            if remaining == 0 {
                break;
            }
            if self.changed.contains(&stack.item.item_instance_id) {
                return None;
            }
            let before = stack.item.quantity;
            let granted = remaining.min(definition.stack_maximum - before);
            stack.item.quantity = before + granted;
            remaining -= granted;
            merged.push(DurableInventoryGrantReservation {
                item_instance_id: stack.item.item_instance_id,
                definition: definition.clone(),
                state_revision: UNREAD_REVISION,
                quantity_before: before,
                quantity_after: before + granted,
                parent,
                placement_ordinal: stack.placement_ordinal,
                caster_ground: self.ground.clone(),
            });
        }
        self.changed
            .extend(merged.iter().map(|stack| stack.item_instance_id));
        Some((merged, remaining))
    }

    /// Put a new item in front of the main backpack. `None` when it is full.
    pub fn mint(
        &mut self,
        item_instance_id: [u8; 16],
        definition: &QualifiedItemDefinition,
        quantity: u32,
    ) -> Option<()> {
        let capacity = usize::from(self.backpack.container_capacity?);
        if quantity == 0
            || quantity > definition.stack_maximum
            || !stays_as_it_is(definition)
            || self.after.holds(item_instance_id)
        {
            return None;
        }
        let entries = self.entries()?;
        if entries.len() >= capacity {
            return None;
        }
        let placement_ordinal = entries
            .iter()
            .map(|entry| entry.placement_ordinal)
            .max()
            .unwrap_or(0)
            .checked_add(1)?;
        entries.insert(
            0,
            BackpackEntry {
                item: InventoryItem {
                    item_instance_id,
                    definition: definition.definition.clone(),
                    quantity,
                },
                placement_ordinal,
            },
        );
        self.changed.push(item_instance_id);
        self.placed.push((item_instance_id, placement_ordinal));
        Some(())
    }

    /// The items of the Character that the cast changes or makes.
    #[must_use]
    pub fn changed(&self) -> &[[u8; 16]] {
        &self.changed
    }

    /// The entry of the cast, and what is carried after it. `None` when `request` is not the cast
    /// that was planned here, or when its Character is not in a Channel.
    #[must_use]
    pub fn entry(
        self,
        root: &DurabilityRoot,
        fence: &CurrentCharacterItemFence,
        request: SpellItemTransactionRequest,
    ) -> Option<(QueuedItem, ItemUseInventory)> {
        let planned = request
            .operations
            .iter()
            .map(granted_item)
            .collect::<Option<Vec<_>>>()?;
        if planned != self.changed
            || planned.is_empty()
            || request.swing_ordinal.is_some()
            || request.command.game_session_id() != fence.game_session_id
            || request.companion.is_some()
            || request.direct_companion.is_some()
            || !matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            )
        {
            return None;
        }
        let id = request.transaction_id;
        let mut touches = self.changed.clone();
        touches.push(self.parent);
        let write = Arc::new(QueuedConjure {
            root: root.clone(),
            request,
            backpack: self.backpack,
            ground: self.ground,
            parent: self.parent,
            grants: self.grants,
            placed: self.placed,
        });
        Some((
            QueuedItem::new(id, fence, touches, write).changing_only(self.changed),
            self.after,
        ))
    }
}

/// Whether nothing happens to a new item of this definition by itself.
fn stays_as_it_is(definition: &QualifiedItemDefinition) -> bool {
    definition.decay.is_none()
        && definition.decay_chain.is_empty()
        && definition.field_class == SpellFieldClass::NotField
}

/// The item of an operation that a carried grant has. `None` for every other operation.
fn granted_item(operation: &SpellItemOperation) -> Option<[u8; 16]> {
    match operation {
        SpellItemOperation::ConsumeInventory(source)
            if matches!(source.custody, InventoryCustody::Container { .. }) =>
        {
            Some(source.item_instance_id)
        }
        SpellItemOperation::MergeInventory(stack) => Some(stack.item_instance_id),
        SpellItemOperation::MintInventory {
            item_instance_id,
            allow_ground_overflow: false,
            ..
        } => Some(*item_instance_id),
        _ => None,
    }
}

/// The write of one planned cast.
struct QueuedConjure {
    root: DurabilityRoot,
    request: SpellItemTransactionRequest,
    backpack: QualifiedItemDefinition,
    ground: GroundPlacement,
    parent: [u8; 16],
    grants: Vec<(QualifiedItemDefinition, u32)>,
    placed: Vec<([u8; 16], u64)>,
}

impl fmt::Debug for QueuedConjure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueuedConjure")
            .field("command", &self.request.command)
            .field("operations", &self.request.operations)
            .field("placed", &self.placed)
            .finish_non_exhaustive()
    }
}

/// The locked rows gave another plan than the one that the player has seen.
const fn another_plan() -> SpellItemError {
    SpellItemError::Rejected("carried items are not as planned")
}

impl QueuedConjure {
    /// Whether an earlier send of this cast did commit. Its binding held the revisions of its own
    /// rows, so the receipt is known by its ids: that of the event is the digest of the whole
    /// planned cast. The lock is the one that the writer of the receipt holds until its end.
    async fn is_written(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemAuthority,
    ) -> Result<bool> {
        let session = authority.command.game_session_id();
        let command = authority.command.command_id().get().to_string();
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || ':' || $2,44))",
        )
        .bind(session.as_bytes().as_slice())
        .bind(&command)
        .execute(&mut **tx)
        .await?;
        let row = sqlx::query(
            "SELECT transaction_id::text,event_id::text FROM game_spell_item_receipts \
             WHERE game_session_id=encode($1,'hex')::uuid \
             AND command_id=$2::text::numeric(20,0) AND swing_ordinal IS NULL",
        )
        .bind(session.as_bytes().as_slice())
        .bind(&command)
        .fetch_optional(&mut **tx)
        .await?;
        let Some(row) = row else { return Ok(false) };
        if uuid(&row.try_get::<String, _>("transaction_id")?)? != self.request.transaction_id
            || uuid(&row.try_get::<String, _>("event_id")?)? != self.request.event_id
        {
            return Err(SpellItemError::Rejected(
                "conflicting spell CommandRef replay",
            ));
        }
        Ok(true)
    }

    /// The planned stacks with the revisions of their rows, which stay locked.
    async fn with_revisions(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemAuthority,
    ) -> Result<SpellItemTransactionRequest> {
        // As the stored cast: every row is read before the first one changes.
        let mut stacks = Vec::new();
        for (definition, quantity) in &self.grants {
            let (stored, _) = prepare_inventory_merges_in_transaction(
                tx,
                authority,
                definition,
                *quantity,
                &self.backpack,
                &self.ground,
            )
            .await?;
            stacks.extend(stored);
        }
        let mut stacks = stacks.into_iter();
        let mut request = self.request.clone();
        for operation in &mut request.operations {
            let same = match operation {
                SpellItemOperation::ConsumeInventory(source) => {
                    let stored = prepare_inventory_consumption_in_transaction(
                        tx,
                        authority,
                        &source.definition,
                        source.quantity_before - source.quantity_after,
                        Some(source.item_instance_id),
                        &self.ground,
                    )
                    .await?;
                    source.state_revision = stored.state_revision;
                    *source == stored
                }
                SpellItemOperation::MergeInventory(stack) => stacks.next().is_some_and(|stored| {
                    stack.state_revision = stored.state_revision;
                    *stack == stored
                }),
                SpellItemOperation::MintInventory { .. } => true,
                _ => false,
            };
            if !same {
                return Err(another_plan());
            }
        }
        if stacks.next().is_some() {
            return Err(another_plan());
        }
        Ok(request)
    }

    /// The new items lie where the player sees them.
    async fn check_places(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        for (item, ordinal) in &self.placed {
            let there: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_item_container_entries \
                 WHERE item_instance_id=encode($1,'hex')::uuid \
                 AND parent_item_instance_id=encode($2,'hex')::uuid \
                 AND placement_ordinal=$3::text::numeric(20,0))",
            )
            .bind(item.as_slice())
            .bind(self.parent.as_slice())
            .bind(ordinal.to_string())
            .fetch_one(&mut **tx)
            .await?;
            if !there {
                return Err(another_plan());
            }
        }
        Ok(())
    }

    async fn save(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        fence: &CurrentCharacterItemFence,
    ) -> Result<()> {
        let authority = authority_of(tx, &self.root, fence, &self.request).await?;
        if self.is_written(tx, &authority).await? {
            return Ok(());
        }
        let request = self.with_revisions(tx, &authority).await?;
        apply_spell_items_in_transaction_guarded(
            tx,
            &authority,
            &request,
            Ok(()),
            &SpellFieldOrigin::System,
        )
        .await?;
        self.check_places(tx).await
    }
}

impl QueuedItemWrite for QueuedConjure {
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
            self.save(tx, &context.fence).await.map_err(refused)
        })
    }
}

#[cfg(test)]
#[path = "../tests/queued_conjure.rs"]
mod tests;
