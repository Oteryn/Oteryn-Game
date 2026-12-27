//! ITEM-TIMED-1: real command, admitted content and server-owned duration cadence.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::{
    TimedDefinitionFacts, TimedExpiryTarget, TimedWriteError,
};
use crate::durability::item_transfer::{CharacterBackpack, ItemTransferError};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::TimedRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_content::facts;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
#[cfg(any(test, feature = "test-support"))]
use oteryn_protocol_oteryn::timed_item::decode_timed_item_result_with_refusal_revision;
use oteryn_protocol_oteryn::timed_item::{
    TimedAction, TimedDisposition, TimedItemIntent, TimedItemResult, encode_timed_item_result,
    encode_timed_item_result_with_refusal_revision,
};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TIMED_ITEM_LOST_ACK: ();
}

pub fn refusal(disposition: TimedDisposition) -> Option<Vec<u8>> {
    encode_timed_item_result(TimedItemResult::refused(disposition)).ok()
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn timed_item_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        self.host
            .timed_command(actor, command, payload, target, false)
            .await
    }
}

pub trait TimedCommandStore {
    async fn backpack(&self) -> Result<Option<CharacterBackpack>, ItemTransferError>;
    async fn nested_definition(&self, _item: [u8; 16]) -> Option<TypedDefinitionRef> {
        None
    }

    async fn equipment(&self) -> Option<EquipmentSnapshot>;
    async fn revision(&self, item: [u8; 16]) -> Result<Option<u64>, TimedWriteError>;
    async fn commit(&self, request: TimedRequest) -> Result<TimedItemResult, TimedWriteError>;
}

pub struct AdmittedTimedCommand<'a> {
    pub native: &'a NativeGameplayState,
    pub runtime: &'a TimedRuntime,
    pub clock_origin: std::time::Instant,
    pub command: UseCommand,
    pub intent: TimedItemIntent,
    pub item: [u8; 16],
    pub binding: [u8; 32],
    pub server_use: bool,
    pub transaction_id: [u8; 16],
}

impl AdmittedTimedCommand<'_> {
    pub async fn execute(self, store: &impl TimedCommandStore) -> Option<Vec<u8>> {
        let Self {
            native,
            runtime,
            clock_origin,
            command,
            intent,
            item,
            binding,
            server_use,
            transaction_id,
        } = self;
        let id = |tag: &[u8]| {
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                tag,
                command.game_session_id,
                command.command_id,
            )
        };
        // Read only this Character's bounded carried tree. Item UUIDs and definitions never
        // come from the payload; the transaction revalidates ownership under its root lock.
        let Ok(inventory) = store.backpack().await else {
            return refusal(TimedDisposition::Rejected);
        };
        let equipment = store.equipment().await;
        let definition = inventory
            .as_ref()
            .and_then(|bag| {
                bag.entries
                    .iter()
                    .find(|entry| entry.item.item_instance_id == item)
                    .map(|entry| entry.item.definition.clone())
            })
            .or_else(|| {
                equipment.as_ref().and_then(|eq| {
                    eq.items
                        .iter()
                        .find(|entry| entry.item_instance_id == item)
                        .map(|entry| entry.definition.clone())
                })
            });
        let definition = match definition {
            None if intent.action == TimedAction::Use => store.nested_definition(item).await,
            _ => definition,
        };
        let Some(definition) = definition else {
            return refusal(TimedDisposition::Rejected);
        };
        if intent.action == TimedAction::Use
            && (definition.production_key == crate::durability::item_craft::CRUSHER_KEY
                || definition
                    .production_key
                    .strip_prefix("oteryn:item.tibia.i")
                    .and_then(|id| id.parse().ok())
                    .is_some_and(oteryn_gameplay_items::remaining_consumables::is_dispenser))
        {
            return refusal(TimedDisposition::Rejected);
        }
        let (definition, target, operation) = if intent.action == TimedAction::Repair {
            if definition.production_key != BOOT_REPAIR.worn {
                return refusal(TimedDisposition::Rejected);
            }
            let index = native.item_index()?;
            let def = |key: &str| {
                Some(TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: index.revision(key)?.into(),
                })
            };
            let repaired = def(BOOT_REPAIR.repaired)?;
            let (full, _) = facts(native, &repaired)?;
            let bag = inventory.as_ref()?;
            let coins = FeeChangeFacts {
                item_instance_ids: [id(b"oteryn:repair-change-0"), id(b"oteryn:repair-change-1")],
                gold: def(BOOT_REPAIR.gold)?,
                platinum: def(BOOT_REPAIR.platinum)?,
                crystal: def(BOOT_REPAIR.crystal)?,
                backpack: generation_item_facts(native, &bag.backpack.definition).ok()?,
            };
            (
                TimedDefinitionFacts {
                    definition,
                    ..full.clone()
                },
                Some(TimedExpiryTarget {
                    definition: repaired,
                    full: Some(full.full),
                    lit_continuous: false,
                }),
                TimedOperation::Repair(Box::new(coins)),
            )
        } else {
            let Some((full, target)) = facts(native, &definition) else {
                if intent.action == TimedAction::Inspect
                    && crate::gameplay_transport::timed_item_wire::refusal_revision_selected()
                    && runtime.can_have_timed_row(native, &definition)
                {
                    let revision = store.revision(item).await;
                    return inspect_refusal(revision);
                }
                return refusal(TimedDisposition::Rejected);
            };
            (
                full,
                target,
                if intent.action == TimedAction::Use {
                    TimedOperation::Use { elapsed_ms: 0 }
                } else {
                    TimedOperation::Inspect
                },
            )
        };
        // The same session clock lock serializes equipment stops, charge use and the owner tick.
        let mut clocks = runtime.sessions.lock().await;
        let now = u64::try_from(clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let operation = if matches!(operation, TimedOperation::Use { .. }) {
            let elapsed = match clocks
                .get(&command.game_session_id)
                .and_then(|clock| clock.items.get(&item))
            {
                Some(clock) if clock.pending.is_some() => return None,
                Some(clock) => now.saturating_sub(clock.at_ms),
                None => 0,
            };
            TimedOperation::Use {
                elapsed_ms: elapsed,
            }
        } else {
            operation
        };
        let request = TimedRequest {
            transaction_id,
            content_digest: native.source_digest(),
            event_id: id(b"oteryn:timed-event:v1"),
            binding,
            item,
            expected_revision: if server_use {
                let Ok(revision) = store.revision(item).await else {
                    return refusal(TimedDisposition::Rejected);
                };
                revision.unwrap_or_default()
            } else {
                intent.expected_revision
            },
            definition,
            target,
            operation,
            occurred_at_unix_ms:
                oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
        };
        let is_use = matches!(request.operation, TimedOperation::Use { .. });
        if is_use
            && let Some(lane) = clocks
                .get_mut(&command.game_session_id)
                .and_then(|clock| clock.items.get_mut(&item))
        {
            // Retain the elapsed debit before issuing: an ambiguous commit must replay
            // this exact request before any later owner tick can consume its interval.
            lane.begin_pending(request.clone(), now, now);
        }
        match store.commit(request).await {
            Ok(result) => {
                #[cfg(any(test, feature = "test-support"))]
                if intent.action != TimedAction::Inspect
                    && TIMED_ITEM_LOST_ACK.try_with(|()| ()).is_ok()
                {
                    return None;
                }
                if is_use
                    && let Some(clock) = clocks.get_mut(&command.game_session_id)
                    && let Some(lane) = clock.items.get_mut(&item)
                {
                    if result.disposition == TimedDisposition::Ok {
                        lane.at_ms = now;
                        lane.retired |= result.retired;
                        clock.refresh_equipment |= result.retired;
                    }
                    lane.clear_pending();
                }
                encode_timed_item_result_with_refusal_revision(result).ok()
            }
            // Inspect never mutates durable state, so an unavailable read cannot have
            // committed behind this owner's back. Return a sequenced refusal instead of
            // making the connection treat the command as an ambiguous lost write.
            Err(TimedWriteError::Unavailable(_)) if intent.action == TimedAction::Inspect => {
                refusal(TimedDisposition::Rejected)
            }
            Err(TimedWriteError::Unavailable(_)) => None,
            Err(error) => {
                if is_use
                    && let Some(clock) = clocks
                        .get_mut(&command.game_session_id)
                        .and_then(|clock| clock.items.get_mut(&item))
                {
                    clock.clear_pending();
                }
                refusal(
                    if matches!(error, TimedWriteError::RevisionMismatch { .. }) {
                        TimedDisposition::Stale
                    } else {
                        TimedDisposition::Rejected
                    },
                )
            }
        }
    }
}

pub fn inspect_refusal<E>(revision: Result<Option<u64>, E>) -> Option<Vec<u8>> {
    let revision = revision.ok().flatten().unwrap_or_default();
    encode_timed_item_result_with_refusal_revision(TimedItemResult {
        revision,
        ..TimedItemResult::refused(TimedDisposition::Rejected)
    })
    .ok()
}

#[cfg(test)]
#[test]
fn inspect_refusal_returns_stored_revision_and_rejects_read_errors() -> Result<(), String> {
    for (read, revision) in [(Ok(Some(23)), 23), (Ok(None), 0), (Err("read failed"), 0)] {
        let bytes = inspect_refusal(read).ok_or("missing refusal")?;
        let reply = decode_timed_item_result_with_refusal_revision(&bytes)
            .map_err(|err| format!("{err:?}"))?;
        assert_eq!(reply.disposition, TimedDisposition::Rejected);
        assert_eq!(reply.revision, revision);
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootRepair<'a> {
    pub npc: &'a str,
    pub worn: &'a str,
    pub repaired: &'a str,
    pub gold: &'a str,
    pub platinum: &'a str,
    pub crystal: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static BOOT_REPAIR: std::sync::LazyLock<BootRepair<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/npcs/aldo-repair.json"))
        .expect("invalid aldo-repair content")
});

#[test]
pub fn loads_boot_repair() {
    assert!(BOOT_REPAIR.worn != BOOT_REPAIR.repaired);
}
