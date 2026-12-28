//! ITEM-TIMED-1: real command, admitted content and server-owned duration cadence.
use super::item_ref_admission::pinned_index;
pub(super) use super::timed_item_content::facts;
use super::{ComposedFreshAdmission, connection::UseCommand, item_view::ItemKey};
#[cfg(test)]
use crate::content::native_gameplay::NativeGameplayState;
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
#[cfg(test)]
use crate::durability::item_timed_state::TimedDefinitionFacts;
use crate::durability::item_timed_state::TimedWriteError;
use crate::durability::item_transfer::{CharacterBackpack, ItemTransferError};
use crate::foundation::ExactActorRef;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::GameSessionId;
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::repeat_cancelled_read;
use oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout_ref;
use oteryn_protocol_oteryn::timed_item::*;
use sha2::{Digest, Sha256};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::ItemClock;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::MagicConverterClock;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::SessionClock;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::TimedRuntime;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::timed_item::TIMED_ITEM_LOST_ACK;
use oteryn_gameplay_dispatch_items::gameplay_transport::timed_item::{
    AdmittedTimedCommand, BOOT_REPAIR, TimedCommandStore, refusal,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn timed_item_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        self.items()
            .timed_item_command(actor, command, payload, target)
            .await
    }

    pub(super) async fn timed_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
        server_use: bool,
    ) -> Option<Vec<u8>> {
        let binding: [u8; 32] = if server_use {
            let Some(ItemKey::Instance(item)) = target else {
                return refusal(TimedDisposition::Rejected);
            };
            Sha256::new()
                .chain_update(b"oteryn:timed-standard-use:v1")
                .chain_update(item)
                .finalize()
                .into()
        } else {
            Sha256::digest(payload).into()
        };
        let id = |tag: &[u8]| {
            super::npc_trade_command::derived(tag, command.game_session_id, command.command_id)
        };
        let transaction_id = id(b"oteryn:timed-command:v1");
        let Ok(intent) = decode_timed_item_intent(payload) else {
            return refusal(TimedDisposition::Rejected);
        };
        if intent.action != TimedAction::Inspect {
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::TimedItem {
                    transaction: transaction_id,
                    binding,
                    reply: if server_use {
                        super::session_ingress::TimedReply::NativeUse
                    } else {
                        super::session_ingress::TimedReply::Standalone
                    },
                }),
            );
        }
        if intent.action != TimedAction::Inspect {
            let replay = match self
                .root
                .read_timed_command(
                    self.character,
                    command.game_session_id,
                    transaction_id,
                    binding,
                )
                .await
            {
                Ok(replay) => replay,
                Err(TimedWriteError::Unavailable(_)) => return None,
                Err(_) => return refusal(TimedDisposition::Rejected),
            };
            if let Some(result) = replay {
                let mut clocks = self.states.timed_items.sessions.lock().await;
                if let Some(clock) = clocks.get_mut(&command.game_session_id) {
                    clock.settle_pending_use(
                        transaction_id,
                        binding,
                        result.disposition == TimedDisposition::Ok,
                    );
                }
                return encode_timed_item_result_with_refusal_revision(result).ok();
            }
        }
        let Some(ItemKey::Instance(item)) = target else {
            return refusal(TimedDisposition::Stale);
        };
        let _lane = match self.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(permit) => permit,
            super::CheckoutOutcome::Busy(busy) => {
                super::park_command(busy);
                return None;
            }
            super::CheckoutOutcome::Failed(error) => {
                super::report_checkout_failure(&error);
                return refusal(TimedDisposition::Rejected);
            }
        };
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(item))
        {
            return refusal(TimedDisposition::Rejected);
        }
        let fence = match self.current_quest_fence(command.game_session_id).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return refusal(TimedDisposition::Rejected),
            Err(()) => return refusal(TimedDisposition::Rejected),
        };
        if command.item_fence != Some(fence.item_fence()) {
            return refusal(TimedDisposition::Rejected);
        }
        let native = {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err()
                || runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_err()
                || self.states.spell_states.lock().await.is_dead(actor)
                || pinned_index(&runtime, self.active_generation).is_none()
            {
                return refusal(TimedDisposition::Rejected);
            }
            if let Some(npc) = intent.npc {
                let visible = runtime.visible_players_and_npcs();
                let Some(speaker) = visible.players.iter().find(|p| p.actor == actor) else {
                    return refusal(TimedDisposition::Rejected);
                };
                let Some(placed) = visible.npcs.iter().find(|p| {
                    p.actor.placement_identity() == npc.identity && p.generation == npc.generation
                }) else {
                    return refusal(TimedDisposition::Stale);
                };
                if runtime.npc_key(placed.actor) != Some(BOOT_REPAIR.npc)
                    || speaker.position.floor != placed.position.floor
                    || speaker.position.x.abs_diff(placed.position.x) > 3
                    || speaker.position.y.abs_diff(placed.position.y) > 3
                {
                    return refusal(TimedDisposition::Rejected);
                }
            }
            self.active_generation?.native_gameplay()?
        };
        {
            let now = super::timed_item_clock::clock_ms(self);
            let mut clocks = self.states.timed_items.sessions.lock().await;
            let clock = clocks.entry(command.game_session_id).or_default();
            let Some(slot) = clock
                .recent
                .iter_mut()
                .find(|at| at.is_none_or(|at| now.saturating_sub(at) >= 1_000))
            else {
                return refusal(TimedDisposition::Rejected);
            };
            *slot = Some(now);
        }
        AdmittedTimedCommand {
            native,
            runtime: &self.states.timed_items,
            clock_origin: self.clock_origin,
            command,
            intent,
            item,
            binding,
            server_use,
            transaction_id,
        }
        .execute(&FencedTimedStore { owner: self, fence })
        .await
    }
}

struct FencedTimedStore<'a, 'b, 'f, 's> {
    owner: &'a ComposedFreshAdmission<'b, 'f, 's>,
    fence: CurrentCharacterGameplayFence,
}

impl TimedCommandStore for FencedTimedStore<'_, '_, '_, '_> {
    async fn backpack(&self) -> Result<Option<CharacterBackpack>, ItemTransferError> {
        self.owner
            .root
            .read_character_backpack(self.owner.character, self.fence.character_id)
            .await
            .map_err(|error| match error {
                // A busy holder is not an empty backpack: the command is repeated.
                ItemTransferError::Unavailable(error) => {
                    let error = repeat_cancelled_read(error);
                    flag_checkout_ref(&error);
                    ItemTransferError::Unavailable(error)
                }
                error => error,
            })
    }

    async fn nested_definition(&self, item: [u8; 16]) -> Option<TypedDefinitionRef> {
        let inventory = self
            .owner
            .root
            .read_item_use_inventory(
                self.owner.character,
                self.owner.holder,
                self.fence.item_fence(),
            )
            .await
            .ok()?;
        inventory
            .nested
            .into_iter()
            .map(|(_, entry)| entry.item)
            .find(|entry| entry.item_instance_id == item)
            .map(|entry| entry.definition)
    }

    async fn equipment(&self) -> Option<EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self.owner, self.fence.game_session_id).await
    }

    async fn revision(&self, item: [u8; 16]) -> Result<Option<u64>, TimedWriteError> {
        self.owner
            .root
            .read_timed_row(self.owner.character, self.owner.holder, self.fence, item)
            .await
            .map(|row| row.map(|row| row.revision))
    }

    async fn commit(&self, request: TimedRequest) -> Result<TimedItemResult, TimedWriteError> {
        let inspect = matches!(request.operation, TimedOperation::Inspect);
        let result = self
            .owner
            .root
            .commit_timed_action(self.owner.character, self.owner.holder, self.fence, request)
            .await;
        // An Inspect writes nothing, so one that met a busy holder is repeated.
        if inspect && let Err(TimedWriteError::Unavailable(error)) = &result {
            flag_checkout_ref(error);
        }
        result
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "timed_item_command_tests.rs"]
mod command_tests;

#[cfg(test)]
mod pending_use_settlement_tests {
    use super::*;
    use crate::domain::timed_item::TimedValues;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_timed_state::TimedDefinitionFacts;

    fn request(
        transaction_id: [u8; 16],
        binding: [u8; 32],
        item: [u8; 16],
    ) -> Result<TimedRequest, crate::domain::timed_item::TimedItemError> {
        Ok(TimedRequest {
            transaction_id,
            content_digest: [3; 32],
            event_id: [4; 16],
            binding,
            item,
            expected_revision: 0,
            definition: TimedDefinitionFacts {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: BOOT_REPAIR.repaired.into(),
                    revision_ref: "definition-r1".into(),
                },
                full: TimedValues::new(Some(1), Some(1))?,
                lit_continuous: false,
            },
            target: None,
            operation: TimedOperation::Use { elapsed_ms: 1 },
            occurred_at_unix_ms: 0,
        })
    }

    #[test]
    fn successful_timed_receipt_recovery_advances_the_clock_once()
    -> Result<(), crate::domain::timed_item::TimedItemError> {
        let transaction = [1; 16];
        let binding = [2; 32];
        let item = [5; 16];
        let mut clock = SessionClock::default();
        clock.items.insert(
            item,
            ItemClock {
                at_ms: 17,
                pending: Some((request(transaction, binding, item)?, 41)),
                ..Default::default()
            },
        );

        clock.settle_pending_use(transaction, binding, true);
        clock.settle_pending_use(transaction, binding, true);

        let lane = &clock.items[&item];
        assert_eq!(lane.at_ms, 41);
        assert!(lane.pending.is_none());
        Ok(())
    }
}
