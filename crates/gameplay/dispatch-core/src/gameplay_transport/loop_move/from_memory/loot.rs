//! Core part of `gameplay_transport::loop_move::from_memory::loot`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::item_transfer::BackpackEntry;
use crate::durability::item_transfer::ItemTransferError;
use crate::durability::item_transfer::queued::CorpseCopy;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::channel_journal::Corpses;
use crate::gameplay_transport::item_use::from_memory::SAVED_BEFORE_COMMAND;

impl AdmissionOwners<'_, '_, '_> {
    /// Before the stored contents of `corpse` are shown: what memory knows of it, or `Stored` when
    /// all loot from it is saved.
    pub(in crate::gameplay_transport) async fn remembered_corpse(
        &self,
        corpse: [u8; 16],
    ) -> Remembered<Arc<CorpseCopy>> {
        let Some(journal) = self.states.journal.get() else {
            return Remembered::Stored;
        };
        if let Some(known) = journal.corpse(corpse) {
            return Remembered::Known(known);
        }
        let corpses = [corpse];
        if journal
            .loot_saved(
                Corpses::These(&corpses),
                Instant::now() + SAVED_BEFORE_COMMAND,
            )
            .await
        {
            Remembered::Stored
        } else {
            Remembered::Behind
        }
    }

    /// What `corpse` holds as every player sees it, unsaved loot included. As
    /// `read_corpse_contents`.
    pub async fn read_shown_corpse(
        &self,
        corpse: [u8; 16],
    ) -> Result<Option<Vec<BackpackEntry>>, ItemTransferError> {
        match self.remembered_corpse(corpse).await {
            Remembered::Known(known) => return Ok(Some(known.entries.clone())),
            Remembered::Stored => {}
            Remembered::Behind => {
                return Err(ItemTransferError::Unavailable(
                    crate::durability::DurabilityError::RootNotReady,
                ));
            }
        }
        // The copy stays, so the next view of this corpse asks the database nothing.
        if let Some(journal) = self.states.journal.get()
            && !self.is_player_corpse(&corpse)
        {
            let scope = self
                .root
                .without_holder_reservation(self.runtime.lock())
                .await
                .binding()
                .runtime_scope();
            if let Some((read, _)) = self.load_corpse(journal, scope, corpse).await? {
                let known = journal.corpse(corpse).unwrap_or(read);
                return Ok(Some(known.entries.clone()));
            }
        }
        let stored = self
            .root
            .read_corpse_contents(self.character, corpse)
            .await?;
        // Somebody may have looted from memory while the read ran.
        Ok(self
            .states
            .journal
            .get()
            .and_then(|journal| journal.corpse(corpse))
            .map_or(stored, |known| Some(known.entries.clone())))
    }

    /// Whether the last picture of the Ground shows a player's corpse. Those have no copy, so a
    /// read for one would only be a second read.
    fn is_player_corpse(&self, corpse: &[u8; 16]) -> bool {
        self.states.loop_ground.state.lock().is_ok_and(|state| {
            state
                .last
                .as_ref()
                .is_some_and(|ground| ground.player_corpses.contains(corpse))
        })
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The copy of the corpse that all players take from.
    pub async fn corpse_copy(
        &self,
        journal: &ChannelJournal,
        fence: CurrentCharacterItemFence,
        corpse: [u8; 16],
    ) -> Option<Arc<CorpseCopy>> {
        if let Some(known) = journal.corpse(corpse) {
            return Some(known);
        }
        let (copy, kept) = self
            .load_corpse(journal, fence.runtime_scope, corpse)
            .await
            .ok()??;
        kept.then_some(copy)
    }

    /// Read the copy of `corpse`, and whether it was kept. One that was not kept may be changing,
    /// so it is good for a view only. `None` when no read may begin or the corpse has no copy.
    async fn load_corpse(
        &self,
        journal: &ChannelJournal,
        scope: RuntimeScopeRefV1,
        corpse: [u8; 16],
    ) -> Result<Option<(Arc<CorpseCopy>, bool)>, ItemTransferError> {
        let Some(read) = journal.begin_corpse_read(corpse) else {
            return Ok(None);
        };
        let Some(stored) = self
            .root
            .read_corpse_copy(self.character, scope, corpse)
            .await?
        else {
            return Ok(None);
        };
        let copy = Arc::new(stored.copy);
        // The window began before the answer, so it ends here a little later than it does there.
        let free = Instant::now() + stored.exclusive;
        let kept = journal.keep_corpse(read, Arc::clone(&copy), free);
        Ok(Some((copy, kept)))
    }
}
