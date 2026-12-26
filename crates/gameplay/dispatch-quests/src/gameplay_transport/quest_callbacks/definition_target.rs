//! Ground handles share the World callback's selected-tool transaction.

use crate::durability::quest_state::QuestCause;
use crate::foundation::{ChannelRuntimeV1, CommandRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::definition_target::GroundUseReceipt;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn reconcile_ground_use_receipt(&self, session: GameSessionId) -> bool {
        let pending = match self.states.quest_callbacks.ground_uses.lock() {
            Ok(uses) => uses.get(&session).map(|pending| {
                (
                    pending.character,
                    pending.request.clone(),
                    pending.receipt.clone(),
                    pending.retained,
                )
            }),
            Err(_) => return false,
        };
        let Some((character, request, receipt, retained)) = pending else {
            return true;
        };
        let QuestCause::Use(command) = request.cause else {
            return false;
        };
        let terminal = self.states.command_ingress.original_terminalized(command);
        if retained && !terminal && !self.states.command_ingress.pending_reconciliation(command) {
            return false;
        }
        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return false;
        };
        let _revision = self.revision_sequencer.acquire(character).await;
        let answer = match receipt {
            GroundUseReceipt::Tool(intent) => {
                self.root
                    .reconcile_quest_ground_use(self.character, character, request, intent)
                    .await
            }
            GroundUseReceipt::World(context) => {
                let Some(callback) = self
                    .host
                    .callback_content()
                    .iter()
                    .find(|callback| callback.key == request.transition_key)
                else {
                    return false;
                };
                self.root
                    .reconcile_world_callback_use(
                        self.character,
                        character,
                        command,
                        callback,
                        &context,
                    )
                    .await
                    .map(|receipt| receipt.map(|_| true))
            }
        };
        let disposition = match answer {
            Ok(Some(true)) => UseDisposition::Committed,
            Ok(None) => UseDisposition::Rejected,
            Ok(Some(false)) | Err(_) => return false,
        };
        let mut runtime = self.runtime.lock().await;
        if retained
            && !terminal
            && self
                .states
                .command_ingress
                .complete_quest_callback(command, disposition)
                .is_none()
        {
            return false;
        }
        self.finish_ground_use(command, &mut runtime)
    }

    pub fn finish_ground_use(&self, command: CommandRef, runtime: &mut ChannelRuntimeV1) -> bool {
        let Ok(mut uses) = self.states.quest_callbacks.ground_uses.lock() else {
            return false;
        };
        match uses.entry(command.game_session_id()) {
            std::collections::hash_map::Entry::Occupied(entry)
                if entry.get().request.cause == QuestCause::Use(command) =>
            {
                entry.remove().turn.release(runtime);
                true
            }
            std::collections::hash_map::Entry::Vacant(_) => true,
            _ => false,
        }
    }
}

pub fn bound_corpse(
    runtime: &ChannelRuntimeV1,
    key: oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey,
) -> Option<crate::foundation::VisibleRuntimeCorpse> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
    match key {
        ItemKey::Instance(item) => runtime.visible_corpse_item(item),
        ItemKey::Entity(identity) => runtime.bound_corpse(identity),
        _ => None,
    }
}
