//! Ordinary USE of a visible torch uses the same command and actor fences as other Item actions.
use super::ComposedFreshAdmission;
use super::channel_journal::NotRecorded;
use super::composed_admission::current_item_actor;
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_use::from_memory::{PLANS, SAVED_WITHIN};
use super::item_view::ItemKey;
use super::plain_object::answered;
use crate::durability::item_queue::QueuedItem;
use crate::durability::torch_lifecycle::plan_torch;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, encode_item_use_intent};
use std::sync::Arc;
use tokio::time::Instant;

impl ComposedFreshAdmission<'_, '_, '_> {
    fn torches_are_complete(&self) -> bool {
        self.items().torches_are_complete()
    }

    /// USE of a torch in the main backpack itself, answered from memory. `None`: nothing has
    /// happened, and [`Self::use_torch_intent`] decides. That is every torch on the Ground, worn or
    /// in a bag, and the last seconds of a stage.
    pub(super) async fn use_torch_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let (journal, saved) = self.journal_of(&fence)?;
        let Some(ItemKey::Instance(item)) = source else {
            return None;
        };
        // A use with an unknown COMMIT is settled by its own owner first.
        if !self.torches_are_complete() || self.item_use_pending(actor, session).await {
            return None;
        }
        let words = encode_item_use_intent(intent).ok()?;
        let reference = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let deadline = Instant::now() + SAVED_WITHIN;
        for _ in 0..PLANS {
            if let Some((disposition, _)) = self.repeated_use(actor, command).await {
                return Some(answered(disposition));
            }
            let carried = self.carried_copy(journal, saved, fence).await?;
            let recorded = {
                let (runtime, mut states) = self.runtime_with_spell_states().await;
                let states = &mut *states;
                let transaction = crate::operator_files::uuid_v7().ok()?;
                let (torch, after) = plan_torch(
                    &carried,
                    item,
                    (reference, words.clone()),
                    transaction,
                    std::time::Instant::now(),
                )?;
                if !current_item_actor(&runtime, states, actor, fence)
                    || states.is_dead(actor)
                    || !self.states.player_trades.physical(session, Some(item))
                    || !states.item_uses.admit_move(
                        &runtime,
                        (actor, session),
                        &[item],
                        self.owner_ms(),
                    )
                {
                    return None;
                }
                let entry = QueuedItem::new(transaction, &fence, vec![item], Arc::new(torch));
                let recorded = journal.record_item(entry, &carried, after);
                if recorded.is_ok() {
                    states
                        .item_uses
                        .used(&runtime, actor, session, command.command_id);
                }
                recorded
            };
            match recorded {
                Ok(()) => {
                    // Nothing stored was written, so what a step reads is still right.
                    self.states.owner_copies.keep_after_command(session);
                    self.complete_consumable(command, UseDisposition::Committed);
                    return Some(answered(UseDisposition::Committed));
                }
                Err(NotRecorded::Differs) => {}
                Err(NotRecorded::Frozen) => {
                    tokio::time::timeout_at(deadline, journal.thawed(&[saved]))
                        .await
                        .ok()?;
                }
                Err(_) => return None,
            }
        }
        None
    }
}
