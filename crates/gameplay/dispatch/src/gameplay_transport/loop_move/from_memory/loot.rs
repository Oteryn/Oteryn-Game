//! An entry of an open corpse into the main backpack, answered from memory (channel memory save
//! design 8.3, step 5).
//!
//! All players of the Channel take from one copy of the corpse, so of two who want one item the
//! second finds it gone. The ordinary TRANSFER with all its guards is written behind the game: the
//! owner window, the custody and the capacity are decided again there.
//!
//! Left to its transaction: a corpse of a player, a full backpack or one that is too heavy, items
//! that could complete a collect quest, and everything while a writer of all corpses waits.
use super::*;
use crate::durability::item_transfer::queued::{LastingCapacity, carried_limit};
use crate::gameplay_transport::item_use::from_memory::StoredItems;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn take_corpse_entry_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Option<LoopMoveResult> {
        self.movement()
            .take_corpse_entry_from_memory(actor, command, corpse, entry)
            .await
    }

    /// What is carried and the most that it may weigh. The first loot reads both, and with
    /// nothing unsaved: what weighs but is not in the copy is known to the stored rows only.
    pub(in crate::gameplay_transport) async fn carried_up_to(
        &self,
        journal: &ChannelJournal,
        saved: crate::durability::channel_batch::SaveSession,
        fence: CurrentCharacterItemFence,
    ) -> Option<(Arc<ItemUseInventory>, u64)> {
        if let Some(known) = journal.carried_with_limit(saved) {
            return Some(known);
        }
        let native = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)?;
        if self.save_before_stored_items(&fence).await != StoredItems::Saved {
            return None;
        }
        let read = journal.begin_carried_read(saved)?;
        let stored = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .ok()?;
        let weights = NativeItemWeights(native);
        let capacity = self
            .root
            .read_inventory_capacity(
                self.character,
                self.holder,
                fence,
                None,
                &LastingCapacity(&weights),
            )
            .await
            .ok()??;
        // With an unknown weight nothing fits, so its transaction decides and this is not read
        // for every item again.
        let limit = carried_limit(&stored, capacity, &weights).unwrap_or(0);
        let stored = Arc::new(stored);
        journal
            .keep_carried_up_to(read, Arc::clone(&stored), Some(limit))
            .then_some((stored, limit))
    }
}
