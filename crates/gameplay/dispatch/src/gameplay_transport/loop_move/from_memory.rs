//! Moves inside the carried tree answered from memory (channel memory save design 8.3, step 4).
//!
//! The move is planned from the copy of what the Character carries with the rules of the item
//! loop owner, checked against the live actor, and put into the list of the Channel as one
//! entry. Its ordinary transaction with all its guards is written behind the game.
//!
//! A move between the main backpack and carried containers is answered, and a drop of a plain
//! carried item on a plain tile. A drop is shown to everybody by [`loop_ground`] while it waits.
//! While it does, a player beside it may pick it up from memory too: the pickup is saved right
//! behind the drop. A pickup of a stored item is not answered: a monster, a raid, a sweep or
//! another player may take it between the answer and the save, so it commits by itself. Plain gear
//! goes on and off in [`equip`]. A depot, a House and an Inbox stay with their owners, and so does
//! every move of a Character whose items could complete a collect quest: the transaction decides that.
use super::super::channel_journal::ChannelJournal;
use super::super::item_use::from_memory::{PLANS, SAVED_WITHIN};
use super::*;
use crate::durability::item_use::ItemUseInventory;
use tokio::time::Instant;

mod equip;
mod loot;
mod quick_loot;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn repeats_move_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> bool {
        self.movement()
            .repeats_move_from_memory(actor, command)
            .await
    }

    pub(in crate::gameplay_transport) async fn move_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> Option<LoopMoveResult> {
        self.movement()
            .move_carried_from_memory(actor, command, request)
            .await
    }

    pub(in crate::gameplay_transport) async fn save_drops_near(
        &self,
        session: crate::foundation::GameSessionId,
    ) -> bool {
        self.movement().save_drops_near(session).await
    }
}
