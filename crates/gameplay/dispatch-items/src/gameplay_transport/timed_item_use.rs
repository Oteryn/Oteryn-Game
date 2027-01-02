//! The existing USE path consumes charges through the same durable command owner.
//! Outer None delegates an ordinary item; inner None preserves an unknown timed commit.

use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::facts;
use oteryn_protocol_oteryn::timed_item::{
    TimedAction, TimedDisposition, TimedItemIntent, decode_timed_item_result,
    encode_timed_item_intent,
};
use sha2::{Digest, Sha256};

/// The transaction under which a timed-item USE of `command` is stored.
pub fn standard_use_transaction(command: UseCommand) -> [u8; 16] {
    oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
        b"oteryn:timed-command:v1",
        command.game_session_id,
        command.command_id,
    )
}

/// An ordinary USE of `definition` spends a charge of its timed state.
pub fn timed_by_use(
    native: &crate::content::native_gameplay::NativeGameplayState,
    definition: &crate::durability::item_mint::TypedDefinitionRef,
) -> bool {
    let Some(tibia_id) = definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
    else {
        return false;
    };
    definition.production_key != crate::durability::item_craft::CRUSHER_KEY
        && !oteryn_gameplay_items::remaining_consumables::is_dispenser(tibia_id)
        && facts(native, definition).is_some_and(|(facts, _)| facts.full.charges().is_some())
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn use_timed_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome>>
    {
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let native = self.active_generation?.native_gameplay()?;
        let fence = command.item_fence?;
        let takes = |definition: &crate::durability::item_mint::TypedDefinitionRef| {
            timed_by_use(native, definition)
        };
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(item),
            takes,
        ) {
            return None;
        }
        let transaction = standard_use_transaction(command);
        let binding = Sha256::new()
            .chain_update(b"oteryn:timed-standard-use:v1")
            .chain_update(id)
            .finalize()
            .into();
        let replay = self
            .root
            .read_timed_command(
                self.character,
                command.game_session_id,
                transaction,
                binding,
            )
            .await;
        if matches!(
            replay,
            Err(crate::durability::item_timed_state::TimedWriteError::Unavailable(_))
        ) {
            return Some(Some(
                oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome::rejected(
                ),
            ));
        }
        if !matches!(replay, Ok(Some(_))) {
            let inventory = self.use_inventory(fence).await.ok()?;
            let definition = &inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
                .find(|entry| entry.item.item_instance_id == id)?
                .item
                .definition;
            if !timed_by_use(native, definition) {
                return None;
            }
        }
        let intent = TimedItemIntent {
            action: TimedAction::Use,
            target: oteryn_protocol_oteryn::item_view::ItemHandle::new(1)?,
            expected_revision: 0,
            npc: None,
        };
        let payload = encode_timed_item_intent(intent).ok()?;
        let Some(bytes) = self
            .host
            .timed_command(actor, command, &payload, Some(item), true)
            .await
        else {
            return Some(None);
        };
        let result = decode_timed_item_result(&bytes).ok();
        Some(Some(oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome {
            disposition: if result.is_some_and(|result| result.disposition == TimedDisposition::Ok)
            {
                oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            } else {
                oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
            },
            committed: None,
            earned: oteryn_gameplay_dispatch_core::gameplay_transport::connection::EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance: None,
            refusal_detail: None,
        }))
    }
}
