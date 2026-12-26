//! Quick Loot and Loot All that the player was answered from memory.
//!
//! [`plan_quick_loot`] takes everything that the settings ask for out of the Channel's copies of
//! the corpses, one item after the other, with the rules of the item loop. [`QueuedQuickLoot`]
//! later runs the statements of the ordinary command in one transaction. It opens only the
//! corpses that memory showed, and refuses when the result is not the one the player saw.
//!
//! The whole command is one entry of the list: all items are saved or none. Memory answers only
//! when every wanted item fits. What stays behind, and why, is told by the transaction.
use super::super::quick_loot::{
    LootRun, corpse_plan, insert_quick_loot_receipt, loot_corpses, read_quick_loot_receipt,
};
use super::*;
use crate::durability::character_quick_loot::{self as settings_owner, DurableQuickLootSettings};
use crate::durability::item_transfer::queued::CorpseCopy;
use oteryn_gameplay_items::quick_loot::{MAX_TRANSFERS_PER_COMMAND, Recipient};
use oteryn_protocol_oteryn::quick_loot::{
    self as wire, QuickLootAction, QuickLootItemResult, QuickLootResult,
};
use std::collections::BTreeSet;

/// The command as the player gave it.
#[derive(Debug, Clone)]
pub struct QuickLootAsk {
    pub command: CommandRef,
    /// The type and the original payload. Both bind the receipt.
    pub command_type: u32,
    pub payload: Vec<u8>,
    /// `Click` or `LootAll`.
    pub action: QuickLootAction,
    /// The corpse that the command names.
    pub selected: Option<[u8; 16]>,
    /// The Ground cell of the player.
    pub cell: [u8; 10],
    pub loop_map_revision: Option<String>,
    pub include_committed_corpse_count: bool,
}

/// What memory knows beside the carried items.
#[derive(Debug, Clone, Copy)]
pub struct QuickLootFacts<'a> {
    pub character: CharacterId,
    pub settings: &'a DurableQuickLootSettings,
    /// See `item_transfer::queued::carried_limit`.
    pub limit: u64,
    /// In the order of their ids, each with whether everybody may loot it.
    pub corpses: &'a [(Arc<CorpseCopy>, bool)],
}

#[derive(Debug)]
pub struct PlannedQuickLoot {
    /// The carried tree after the command.
    pub after: ItemUseInventory,
    /// The corpses after the command, in the order they were given.
    pub left: Vec<CorpseCopy>,
    /// The result as the client gets it.
    pub result: Vec<u8>,
    ask: QuickLootAsk,
    id: [u8; 16],
    touches: Vec<[u8; 16]>,
    /// The items that it takes and the stacks that it fills.
    changed: Vec<[u8; 16]>,
    /// What every changed stack holds afterwards, but for those that are gone.
    stacks: Vec<([u8; 16], u32)>,
}

/// Decide a Click or a Loot All. `None` leaves it to its transaction: a target by category, the
/// Gold Pouch, a corpse of which memory does not know enough, an item that does not fit, and a
/// command that takes nothing. The last one may still find a corpse that only the stored rows
/// have.
pub fn plan_quick_loot<C: ItemLoopContent>(
    carried: &ItemUseInventory,
    facts: QuickLootFacts<'_>,
    ask: QuickLootAsk,
    content: &C,
    ordinary: impl Fn(&TypedDefinitionRef) -> bool,
    ids: MoveIds,
) -> Option<PlannedQuickLoot> {
    let settings = facts.settings;
    let wanted = facts
        .corpses
        .iter()
        .map(|(corpse, _)| corpse.entries.len())
        .sum::<usize>();
    if !matches!(
        ask.action,
        QuickLootAction::Click | QuickLootAction::LootAll
    ) || !settings.category_targets.is_empty()
        || ask.payload.is_empty()
        || ask.payload.len() > wire::MAX_QUICK_LOOT_REQUEST_BYTES
        || wanted > MAX_TRANSFERS_PER_COMMAND
        || (ask.selected.is_some()
            && !matches!(facts.corpses, [(corpse, _)] if ask.selected == Some(corpse.corpse)))
    {
        return None;
    }
    let mut after = carried.clone();
    let mut result = QuickLootResult {
        items: Vec::with_capacity(wanted),
        committed_corpse_count: ask.include_committed_corpse_count.then_some(0),
    };
    let mut left = Vec::with_capacity(facts.corpses.len());
    let mut touches = Vec::new();
    let mut stacks = BTreeMap::new();
    let mut changed = BTreeSet::new();
    for (corpse, free) in facts.corpses {
        if !corpse.is_plain_for(facts.character, *free) {
            return None;
        }
        let entries: Vec<_> = corpse
            .entries
            .iter()
            .map(|entry| (entry.item.item_instance_id, entry.item.definition.clone()))
            .collect();
        let moves = corpse_plan(
            content,
            settings,
            (ask.action, false, ask.selected.is_some()),
            (corpse.corpse, true),
            &entries,
        )
        .accepted;
        for wanted in &moves {
            let source = &corpse
                .entries
                .iter()
                .find(|entry| entry.item.item_instance_id == wanted.item)?
                .item;
            let destination = match wanted.recipient {
                Recipient::MainContainer => LoopDestination::MainBackpack,
                Recipient::Container(id) if !is_carried_pouch(&after, id) => {
                    LoopDestination::Container(id)
                }
                Recipient::Container(_) | Recipient::GoldPouch(_) => return None,
            };
            if only_its_transaction_knows(&source.definition) {
                return None;
            }
            let request = LoopMoveRequest {
                item: wanted.item,
                count: None,
                // It comes from outside the tree, as an item from the Ground does.
                pickup_cell: Some(ask.cell.to_vec()),
                destination,
            };
            let planned = plan(
                &after,
                content,
                &ordinary,
                (&request, None),
                ids,
                Some(source),
            )
            .ok()??;
            changed.insert(wanted.item);
            for (item, _, quantity) in planned.prepared.lines {
                changed.insert(item);
                stacks.insert(item, quantity);
            }
            touches.extend(planned.touches);
            after = planned.after;
        }
        let taken: Vec<_> = moves.iter().map(|wanted| wanted.item).collect();
        if !taken.is_empty()
            && let Some(count) = &mut result.committed_corpse_count
        {
            *count = count.saturating_add(1);
        }
        result
            .items
            .extend(entries.iter().map(|(item, _)| QuickLootItemResult {
                item: *item,
                accepted: taken.contains(item),
            }));
        touches.push(corpse.corpse);
        left.push(corpse.without(&taken));
    }
    // Every item adds weight, so when the last one fits all did.
    let weight = crate::durability::item_transfer::queued::carried_weight(&after, content)?;
    if stacks.is_empty() || weight > facts.limit {
        return None;
    }
    touches.sort_unstable();
    touches.dedup();
    Some(PlannedQuickLoot {
        after,
        left,
        result: wire::encode_quick_loot_result(&result).ok()?,
        ask,
        id: ids.transaction,
        touches,
        changed: changed.into_iter().collect(),
        stacks: stacks
            .into_iter()
            .filter(|(_, quantity)| *quantity > 0)
            .collect(),
    })
}

impl PlannedQuickLoot {
    /// Every item, container and corpse that the command depends on or changes.
    #[must_use]
    pub fn touches(&self) -> &[[u8; 16]] {
        &self.touches
    }

    /// This command as an entry of the list, with the carried tree and the corpses after it. As
    /// every writer of a corpse it is saved under `lane`. The corpses and the containers on the
    /// way are read and not changed, so others may loot them in the same save.
    #[must_use]
    pub fn into_queued<C>(
        self,
        fence: &CurrentCharacterItemFence,
        content: Arc<C>,
        lane: SpellLane,
    ) -> (QueuedItem, ItemUseInventory, Vec<CorpseCopy>)
    where
        C: ItemLoopContent + Send + Sync + 'static,
    {
        let write = QueuedQuickLoot {
            ask: self.ask,
            asked: *fence,
            corpses: self.left.iter().map(|corpse| corpse.corpse).collect(),
            result: self.result,
            stacks: self.stacks,
            content,
        };
        let item = QueuedItem::new(self.id, fence, self.touches, Arc::new(write))
            .changing_only(self.changed)
            .under_lane(lane);
        (item, self.after, self.left)
    }
}

/// One planned Quick Loot of the list.
struct QueuedQuickLoot<C> {
    ask: QuickLootAsk,
    /// The session with the connection that asked. The receipt names it.
    asked: CurrentCharacterItemFence,
    corpses: Vec<[u8; 16]>,
    result: Vec<u8>,
    stacks: Vec<([u8; 16], u32)>,
    content: Arc<C>,
}

impl<C> std::fmt::Debug for QueuedQuickLoot<C> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedQuickLoot")
            .field("ask", &self.ask)
            .field("corpses", &self.corpses)
            .finish_non_exhaustive()
    }
}

impl<C: ItemLoopContent + Send + Sync + 'static> QueuedQuickLoot<C> {
    /// The statements of `commit_quick_loot` for the corpses that memory showed.
    async fn run(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        context: &QueuedWriteContext,
    ) -> LoopResult<()> {
        let (fence, command) = (&context.fence, self.ask.command);
        let content = self.content.as_ref();
        let lane = context
            .lane
            .as_deref()
            .ok_or(DurabilityError::InvalidStoredState)?;
        lane.check_scope(fence.runtime_scope)?;
        lock_loop_command(tx, command).await?;
        // A command has one receipt, bound to its session, Character, connection and payload.
        // With the result that the player saw it is this command, sent before.
        if let Some(earlier) = read_quick_loot_receipt(
            tx,
            command,
            self.asked,
            &self.ask.payload,
            self.ask.command_type,
        )
        .await?
        {
            return match earlier {
                Ok(result) if result == self.result => Ok(()),
                _ => refuse(LoopMoveRefusal::Rejected),
            };
        }
        assert_current_equipment_in_transaction(
            tx,
            &context.recovery,
            &context.node,
            fence,
            Some(command),
            content.loop_content_digest(),
        )
        .await?;
        // Nobody of this session changes them while an action of it is not saved.
        let settings = settings_owner::load(tx, fence.character_id.as_bytes()).await?;
        let run = LootRun {
            action: self.ask.action,
            cell: self.ask.cell,
            loop_map_revision: self.ask.loop_map_revision.as_deref(),
            premium: false,
            selected_corpse: self.ask.selected,
            item_click: false,
            include_committed_corpse_count: self.ask.include_committed_corpse_count,
            shown: Some(&self.corpses),
        };
        let result = {
            let mut owners = (
                &mut *tx,
                lane,
                &context.recovery,
                &context.node,
                fence,
                command,
                content,
            );
            loot_corpses(&mut owners, &run, &settings).await?
        };
        // The player saw this result already, and where every stack is.
        if !settings.category_targets.is_empty()
            || result != self.result
            || !self.stacks_are_as_shown(tx).await?
        {
            return refuse(LoopMoveRefusal::Stale);
        }
        insert_quick_loot_receipt(
            tx,
            command,
            self.asked,
            (self.ask.command_type, &self.ask.payload),
            &result,
        )
        .await?;
        Ok(())
    }

    async fn stacks_are_as_shown(&self, tx: &mut Transaction<'_, Postgres>) -> LoopResult<bool> {
        let (items, quantities): (Vec<_>, Vec<_>) = self
            .stacks
            .iter()
            .map(|(item, quantity)| (item.to_vec(), i64::from(*quantity)))
            .unzip();
        let same: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM unnest($1::bytea[], $2::bigint[]) AS shown(item, quantity) \
               JOIN game_item_instances i ON i.item_instance_id = encode(shown.item,'hex')::uuid \
              WHERE i.lifecycle = 1 AND i.quantity = shown.quantity",
        )
        .bind(items)
        .bind(quantities)
        .fetch_one(&mut **tx)
        .await?;
        Ok(usize::try_from(same).is_ok_and(|same| same == self.stacks.len()))
    }
}

impl<C: ItemLoopContent + Send + Sync + 'static> QueuedItemWrite for QueuedQuickLoot<C> {
    fn write<'t>(
        &'t self,
        tx: &'t mut Type2Transaction<'_>,
        context: &'t QueuedWriteContext,
    ) -> QueuedFuture<'t> {
        Box::pin(async move {
            self.run(tx, context)
                .await
                .map_err(|error| match loop_error(error) {
                    Ok(_) => QueuedItemError::Refused,
                    Err(error) => QueuedItemError::Unavailable(error),
                })
        })
    }
}

#[cfg(test)]
mod tests;
