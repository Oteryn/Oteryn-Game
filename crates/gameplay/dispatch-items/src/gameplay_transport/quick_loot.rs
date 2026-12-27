//! QUICKLOOT-1: manual commands delegate to the existing durable item loop.

use super::host::{ItemsHost, ItemsOwner};
use crate::durability::item_loop_move::{QuickLootCommand, QuickLootInput};
use crate::foundation::{CommandId, CommandRef, CommandStatus};
use oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current;
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::stall_commit;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::routing::receipt::original_wire;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand};
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::StoredItems;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::handle_table::ItemHandleTable;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{ItemKey, SessionItemView};
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, checkout_outcome, operator_event, park_command,
};
use oteryn_protocol_oteryn::quick_loot as wire;

pub fn offer_filter_snapshot(
    base: &[OfferedCapability],
    available: bool,
) -> Vec<OfferedCapability> {
    let id = wire::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1;
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|offer| offer.id != id)
        .collect();
    if available
        && offers
            .iter()
            .any(|offer| offer.id == wire::CAPABILITY_QUICK_LOOT_V1)
    {
        let position = offers.partition_point(|offer| offer.id < id);
        offers.insert(
            position,
            OfferedCapability {
                id,
                requires: &[wire::CAPABILITY_QUICK_LOOT_V1],
            },
        );
    }
    offers
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static QUICK_LOOT_LOST_ACK: ();
}

/// The corpse that a Click is for, or an item in it. `None` for a command on all near bodies.
pub fn clicked_corpse(
    input: &QuickLootInput<'_>,
    command_type: u32,
    table: Option<&ItemHandleTable>,
    bound_corpse: impl FnOnce([u8; 16]) -> Option<[u8; 16]>,
) -> Option<[u8; 16]> {
    let request = match input {
        QuickLootInput::Legacy(request) | QuickLootInput::LegacyWire(request, _) => *request,
        QuickLootInput::Managed { request, .. } => (*request)?,
    };
    if request.action != wire::QuickLootAction::Click {
        return None;
    }
    if command_type == wire::COMMAND_TYPE_QUICK_LOOT_V2 {
        return resolve_targets(table, request, bound_corpse)?.corpse;
    }
    let identity = request.corpse?;
    Some(bound_corpse(identity).unwrap_or(identity))
}

pub fn resolve_targets(
    table: Option<&ItemHandleTable>,
    mut request: wire::QuickLootRequest,
    bound_corpse: impl FnOnce([u8; 16]) -> Option<[u8; 16]>,
) -> Option<wire::QuickLootRequest> {
    if let Some(target) = request.corpse {
        let handle = wire::decode_target_handle(target)?;
        // A click inside the open corpse names the item; the durable owner finds its corpse root.
        request.corpse = Some(match table?.resolve_quick_loot_target(handle)? {
            ItemKey::Entity(identity) => bound_corpse(identity)?,
            // Durable Ground custody, reach and loot rights survive projection eviction.
            ItemKey::Instance(instance) => instance,
            _ => return None,
        });
    }
    if let Some(target) = request.recipient_id {
        let handle = wire::decode_target_handle(target)?;
        request.recipient_id = Some(table?.resolve_inventory(handle)?);
    }
    Some(request)
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_QUICK_LOOT_COMMIT: std::cell::Cell<bool>;
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn execute_quick_loot_with_view(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: QuickLootInput<'_>,
        view: Option<&SessionItemView>,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        use wire::QuickLootRefusal as Refusal;
        let refused = |reason| {
            let server_sequence = admitted.continuity.server_sequence.saturating_add(1);
            let command_id = command.command_id;
            operator_event(&format!(
                "event=quick_loot_refused reason={reason:?} command_id={command_id} server_sequence={server_sequence}"
            ));
            Some((
                CommandStatus::Rejected,
                wire::encode_quick_loot_refusal(reason),
            ))
        };
        let unavailable = |error: &crate::durability::DurabilityError| {
            if let Some(busy) = checkout_outcome(error) {
                park_command(busy);
                refused(Refusal::Busy)
            } else {
                refused(Refusal::Unavailable)
            }
        };
        let Some(fence) = command.item_fence else {
            return refused(Refusal::Stale);
        };
        let Ok(command_id) = CommandId::new(command.command_id) else {
            return refused(Refusal::InvalidRequest);
        };
        let reference = CommandRef::new(command.game_session_id, command_id);
        let input = match input {
            QuickLootInput::Legacy(request) => {
                let payload = original_wire(reference, wire::COMMAND_TYPE_QUICK_LOOT);
                match payload {
                    Some(payload) => QuickLootInput::LegacyWire(request, payload.into()),
                    None => QuickLootInput::Legacy(request),
                }
            }
            other => other,
        };
        let canonical;
        let (command_type, payload) = match &input {
            QuickLootInput::Legacy(request) => {
                let Ok(encoded) = wire::encode_quick_loot_request(request) else {
                    return refused(Refusal::InvalidRequest);
                };
                canonical = encoded;
                (wire::COMMAND_TYPE_QUICK_LOOT, canonical.as_slice())
            }
            QuickLootInput::LegacyWire(_, payload) => {
                (wire::COMMAND_TYPE_QUICK_LOOT, payload.as_ref())
            }
            QuickLootInput::Managed {
                command_type,
                payload,
                ..
            } => (*command_type, *payload),
        };
        if let Some(result) = Box::pin(self.host.quick_loot_from_memory(
            admitted,
            command,
            &input,
            (command_type, payload),
            view,
        ))
        .await
        {
            return Some((CommandStatus::Accepted, result));
        }
        // The transaction reads and writes the stored items, so what the player was shown is saved
        // first. A Click and a Loot All leave the settings as they are.
        let settings = input
            .takes_loot()
            .then(|| {
                self.states
                    .owner_copies
                    .loot_settings(fence.game_session_id)
            })
            .flatten();
        let stored = self.host.save_before_stored_items(&fence).await;
        if let Some(settings) = settings {
            self.states
                .owner_copies
                .keep_loot_settings(fence.game_session_id, settings);
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        match budget
            .retry_durability("quick_loot_receipt", || async {
                if stored == StoredItems::NothingRemembered {
                    self.host
                        .probe_owner_receipt(reference, command_type, payload, fence)
                        .await
                } else {
                    // The look before the route is left out while a list is kept.
                    let key = crate::durability::command_replay::ReceiptKey {
                        command: reference,
                        command_type,
                        payload,
                    };
                    self.root.replay_or_fence(key, fence).await
                }
            })
            .await
        {
            Ok(Some(crate::durability::command_replay::CommandReceipt::Payload(result))) => {
                return Some((CommandStatus::Accepted, result));
            }
            Ok(None) => {}
            Ok(Some(_)) => return refused(Refusal::Rejected),
            Err(error) => return unavailable(&error),
        }
        // A command that is stored keeps its answer, however late the save is.
        if stored == StoredItems::Behind {
            return refused(Refusal::Busy);
        }
        let Some(actor) = admitted.runtime_actor else {
            return refused(Refusal::Stale);
        };
        if stored == StoredItems::Saved {
            self.quick_loot_is_stored(actor, command).await;
        }
        let mut body = None;
        if input.takes_loot() {
            let table = view.map(SessionItemView::table);
            let named = {
                let runtime = self.runtime.lock().await;
                clicked_corpse(&input, command_type, table, |identity| {
                    let corpse = runtime.bound_corpse(identity)?;
                    Some(corpse.item.item_instance_id)
                })
            };
            if !Box::pin(self.near_corpses_are_stored(actor, named)).await {
                return refused(Refusal::Busy);
            }
            body = self.named_body(actor, named).await;
        }
        // A click on one body reads and writes that one alone. Else the transaction finds the
        // corpses itself, so none may be looted from memory meanwhile.
        let written = match &body {
            Some(body) => {
                let these = std::slice::from_ref(body);
                self.states
                    .corpse_write_when_saved(Corpses::These(these))
                    .await
            }
            None => self.states.corpse_write_when_saved(Corpses::Any).await,
        };
        let Some(_corpse_write) = written else {
            return unavailable(&crate::durability::DurabilityError::RootNotReady);
        };
        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => return unavailable(&error),
        };
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let dead = states.is_dead(actor);
        let pending = states.has_pending_spell_commit(actor, command.game_session_id);
        drop(states);
        let Some(content) = native_for_move(&runtime, self.active_generation, dead, pending) else {
            return refused(Refusal::Stale);
        };
        let input = match input {
            QuickLootInput::Managed {
                command_type: wire::COMMAND_TYPE_QUICK_LOOT_V2,
                payload,
                request: Some(request),
            } => {
                let Some(request) =
                    resolve_targets(view.map(SessionItemView::table), request, |identity| {
                        runtime
                            .bound_corpse(identity)
                            .map(|corpse| corpse.item.item_instance_id)
                    })
                else {
                    return refused(Refusal::Stale);
                };
                QuickLootInput::Managed {
                    command_type,
                    payload,
                    request: Some(request),
                }
            }
            other => other,
        };
        // D85 corpse identity and the durable instance have different lifetimes.
        // Keep the incoming bytes for replay, and move only from the bound item.
        let corpse = match &input {
            QuickLootInput::Legacy(request) | QuickLootInput::LegacyWire(request, _) => {
                request.corpse
            }
            QuickLootInput::Managed { request, .. } => request
                .as_ref()
                .filter(|request| {
                    matches!(
                        request.action,
                        oteryn_protocol_oteryn::quick_loot::QuickLootAction::Click
                            | oteryn_protocol_oteryn::quick_loot::QuickLootAction::LootAll
                    )
                })
                .and_then(|request| request.corpse),
        }
        .map(|identity| {
            if command_type == wire::COMMAND_TYPE_QUICK_LOOT_V2 {
                identity
            } else {
                runtime
                    .bound_corpse(identity)
                    .map_or(identity, |corpse| corpse.item.item_instance_id)
            }
        });
        if body.is_some() && corpse != body {
            return refused(Refusal::Stale);
        }
        let Ok(position) = runtime.read_actor_position(actor) else {
            return refused(Refusal::Stale);
        };
        let position = position.position();
        let loop_map_revision = self
            .bundle_map()
            .map(|map| crate::map::overlay::map_revision(map.overlay.base()));
        let floor = position.floor;
        let cell = [
            position.x.to_be_bytes().as_slice(),
            position.y.to_be_bytes().as_slice(),
            floor.to_be_bytes().as_slice(),
        ]
        .concat()
        .try_into()
        .ok()?;
        if matches!(input, QuickLootInput::Managed { .. }) && !actor_is_current(&runtime, admitted)
        {
            return refused(Refusal::Stale);
        }
        drop(runtime);
        let premium = if input.needs_premium_decision()
            && let Some(coordinator) = self.premium_coordinator
            && let Some(account) = self.host.session_account(admitted.game_session_id)
        {
            match budget
                .retry_durability("quick_loot_premium", || {
                    coordinator.market_premium_gate(account)
                })
                .await
            {
                Ok(current) => current,
                Err(error) => return unavailable(&error),
            }
        } else {
            false
        };
        let weights = NativeItemWeights(content).for_pickup(&self.0, fence.game_session_id);
        if !self.bind_use_receipt_owner(command, Some(UseReceipt::QuickLoot { command_type })) {
            return refused(Refusal::Rejected);
        }
        let commit = self.root.commit_quick_loot(
            &permit,
            self.character,
            self.holder,
            fence,
            &weights,
            QuickLootCommand {
                command: reference,
                cell,
                loop_map_revision,
                premium,
                input,
                selected_corpse: corpse,
                include_committed_corpse_count: admitted.continuity.selected_capabilities.contains(
                    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1,
                ),
            },
        );
        #[cfg(any(test, feature = "test-support"))]
        let commit = stall_commit(&STALL_QUICK_LOOT_COMMIT, commit);
        match commit.await {
            Ok(Ok(result)) => {
                #[cfg(any(test, feature = "test-support"))]
                if QUICK_LOOT_LOST_ACK.try_with(|()| ()).is_ok() {
                    return None;
                }
                Some((CommandStatus::Accepted, result))
            }
            Ok(Err(reason)) => {
                self.mark_use_receipt(command, None);
                refused(reason)
            }
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(
                        error,
                        crate::durability::DurabilityError::Unavailable
                            | crate::durability::DurabilityError::RootPassDeadlineExceeded
                    ) =>
            {
                self.mark_use_receipt(command, None);
                unavailable(&error)
            }
            // The route probe handles read failures above. Preserve the writer's
            // no-result path after an opaque transactional failure.
            Err(_) => None,
        }
    }
}
