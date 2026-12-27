//! QUICKLOOT-1: manual commands delegate to the existing durable item loop.
use super::channel_journal::Corpses;
use super::{
    ComposedFreshAdmission,
    capabilities::OfferedCapability,
    connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
    item_use::from_memory::StoredItems,
    item_view::{ItemHandleTable, ItemKey, ItemViewSnapshotDomain, SessionItemView},
};
use crate::durability::item_loop_move::QuickLootCommand;
use crate::durability::item_loop_move::QuickLootInput;
use crate::foundation::CommandStatus;
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::quick_loot as wire;

pub(super) fn offer_filter_snapshot(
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

pub(super) async fn append_filter_snapshot<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    domains: &mut Vec<ItemViewSnapshotDomain>,
) -> Result<(), ()> {
    if admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1)
    {
        let (revision, payload) = authority
            .quick_loot_filter_snapshot(admitted)
            .await
            .ok_or(())?;
        domains.push(ItemViewSnapshotDomain {
            domain_id: wire::STATE_DOMAIN_QUICK_LOOT,
            revision,
            snapshot_type: wire::SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1,
            payload,
        });
    }
    Ok(())
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static QUICK_LOOT_LOST_ACK: ();
}

macro_rules! authority_methods {
    () => {
        fn quick_loot_filter_snapshot_available(&self) -> bool {
            false
        }
        fn quick_loot_filter_snapshot(
            &self,
            _admitted: AdmittedSession,
        ) -> impl std::future::Future<Output = Option<(u64, Vec<u8>)>> {
            async { None }
        }
        fn quick_loot_targets(
            &self,
            _admitted: AdmittedSession,
            _command: UseCommand,
            _payload: &[u8],
            _request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
            _view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = Option<(crate::foundation::CommandStatus, Vec<u8>)>>
        {
            async {
                use oteryn_protocol_oteryn::quick_loot as wire;
                Some((
                    crate::foundation::CommandStatus::Rejected,
                    wire::encode_quick_loot_refusal(wire::QuickLootRefusal::NotSupported),
                ))
            }
        }
        fn quick_loot_destinations(
            &self,
            _admitted: AdmittedSession,
            _command: UseCommand,
            _wire: (u32, &[u8]),
            _request: Option<oteryn_protocol_oteryn::quick_loot::QuickLootRequest>,
        ) -> impl std::future::Future<Output = Option<(crate::foundation::CommandStatus, Vec<u8>)>>
        {
            async { None }
        }
        fn quick_loot_wire(
            &self,
            admitted: AdmittedSession,
            command: UseCommand,
            request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
        ) -> impl std::future::Future<Output = Option<(crate::foundation::CommandStatus, Vec<u8>)>>
        {
            async move {
                use oteryn_protocol_oteryn::quick_loot as wire;
                let (status, result) = self.quick_loot(admitted, command, request).await?;
                let payload = if status == crate::foundation::CommandStatus::Rejected
                    && result.items.is_empty()
                {
                    wire::encode_quick_loot_refusal(wire::QuickLootRefusal::Rejected)
                } else {
                    wire::encode_quick_loot_result(&result).ok()?
                };
                Some((status, payload))
            }
        }

        fn quick_loot(
            &self,
            _admitted: AdmittedSession,
            _command: UseCommand,
            _request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
        ) -> impl std::future::Future<
            Output = Option<(
                crate::foundation::CommandStatus,
                oteryn_protocol_oteryn::quick_loot::QuickLootResult,
            )>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn quick_loot_filter_snapshot_available(&self) -> bool {
            self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .and_then(|native| native.item_index())
                .is_some_and(|index| !index.is_empty())
        }
        async fn quick_loot_filter_snapshot(
            &self,
            admitted: connection::AdmittedSession,
        ) -> Option<(u64, Vec<u8>)> {
            self.read_quick_loot_filter_snapshot(admitted).await
        }
        async fn quick_loot_targets(
            &self,
            admitted: connection::AdmittedSession,
            command: connection::UseCommand,
            payload: &[u8],
            request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
            view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
            self.execute_quick_loot_with_view(
                admitted,
                command,
                crate::durability::item_loop_move::QuickLootInput::Managed {
                    command_type: oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2,
                    payload,
                    request: Some(request),
                },
                view,
            )
            .await
        }
        async fn quick_loot_destinations(
            &self,
            admitted: connection::AdmittedSession,
            command: connection::UseCommand,
            wire: (u32, &[u8]),
            request: Option<oteryn_protocol_oteryn::quick_loot::QuickLootRequest>,
        ) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
            self.execute_quick_loot(
                admitted,
                command,
                crate::durability::item_loop_move::QuickLootInput::Managed {
                    command_type: wire.0,
                    payload: wire.1,
                    request,
                },
            )
            .await
        }
        async fn quick_loot_wire(
            &self,
            admitted: connection::AdmittedSession,
            command: connection::UseCommand,
            request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
        ) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
            self.execute_quick_loot(
                admitted,
                command,
                crate::durability::item_loop_move::QuickLootInput::Legacy(request),
            )
            .await
        }

        async fn quick_loot(
            &self,
            admitted: connection::AdmittedSession,
            command: connection::UseCommand,
            request: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
        ) -> Option<(
            crate::foundation::CommandStatus,
            oteryn_protocol_oteryn::quick_loot::QuickLootResult,
        )> {
            let (status, result) = self.quick_loot_wire(admitted, command, request).await?;
            Some((
                status,
                if status == crate::foundation::CommandStatus::Rejected {
                    oteryn_protocol_oteryn::quick_loot::QuickLootResult { items: Vec::new(), committed_corpse_count: None }
                } else {
                    oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result(&result).ok()?
                },
            ))
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn read_quick_loot_filter_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, Vec<u8>)> {
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let index = {
            let runtime = self.runtime.lock().await;
            super::item_ref_admission::pinned_index(&runtime, self.active_generation)?
        };
        let (revision, settings) = super::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("quick_loot_filter_snapshot", || {
                self.root.read_quick_loot_settings(
                    self.character,
                    self.holder,
                    fence,
                    admitted.channel_id,
                )
            })
            .await
            .ok()?;
        let resolve = |keys: std::collections::BTreeSet<String>| {
            keys.iter()
                .filter_map(|key| {
                    let revision = index.revision(key)?;
                    index
                        .definition_ref(crate::content::item_ref::ITEM_FAMILY, key, revision)
                        .map(std::num::NonZeroU32::get)
                })
                .collect()
        };
        let snapshot = wire::QuickLootFilterSnapshot {
            active_mode: if settings.accept_only {
                wire::QuickLootFilterMode::Accept
            } else {
                wire::QuickLootFilterMode::Skip
            },
            skipped_definition_refs: resolve(settings.skipped_items),
            accepted_definition_refs: resolve(settings.accepted_items),
        };
        Some((
            revision,
            wire::encode_quick_loot_filter_snapshot(&snapshot).ok()?,
        ))
    }

    pub(in crate::gameplay_transport) async fn execute_quick_loot(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: QuickLootInput<'_>,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        self.execute_quick_loot_with_view(admitted, command, input, None).await
    }

    pub(super) async fn execute_quick_loot_with_view(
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
            super::operator_event(&format!(
                "event=quick_loot_refused reason={reason:?} command_id={command_id} server_sequence={server_sequence}"
            ));
            Some((
                CommandStatus::Rejected,
                wire::encode_quick_loot_refusal(reason),
            ))
        };
        let unavailable = |error: &crate::durability::DurabilityError| {
            if let Some(busy) = super::checkout_outcome(error) {
                super::park_command(busy);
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
                let payload =
                    super::connection::original_wire(reference, wire::COMMAND_TYPE_QUICK_LOOT);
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
        if let Some(result) = Box::pin(self.quick_loot_from_memory(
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
        let stored = self.save_before_stored_items(&fence).await;
        if let Some(settings) = settings {
            self.states
                .owner_copies
                .keep_loot_settings(fence.game_session_id, settings);
        }
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        match budget
            .retry_durability("quick_loot_receipt", || async {
                if stored == StoredItems::NothingRemembered {
                    self.probe_owner_receipt(reference, command_type, payload, fence)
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
        let permit = match self.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => return unavailable(&error),
        };
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let dead = states.is_dead(actor);
        let pending = states.has_pending_spell_commit(actor, command.game_session_id);
        drop(states);
        let Some(content) =
            super::equipment_move::native_for_move(&runtime, self.active_generation, dead, pending)
        else {
            return refused(Refusal::Stale);
        };
        let input = match input {
            QuickLootInput::Managed {
                command_type: wire::COMMAND_TYPE_QUICK_LOOT_V2,
                payload,
                request: Some(request),
            } => {
                let Some(request) = resolve_targets(view.map(SessionItemView::table), request, |identity| {
                    runtime.bound_corpse(identity).map(|corpse| corpse.item.item_instance_id)
                }) else {
                    return refused(Refusal::Stale);
                };
                QuickLootInput::Managed { command_type, payload, request: Some(request) }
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
        if matches!(input, QuickLootInput::Managed { .. })
            && !super::battle_instinct_status::actor_is_current(&runtime, admitted)
        {
            return refused(Refusal::Stale);
        }
        drop(runtime);
        let premium = if input.needs_premium_decision()
            && let Some(coordinator) = self.premium_coordinator
            && let Some(account) = self.session_account(admitted.game_session_id)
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
        let weights = super::item_ref_admission::NativeItemWeights(content)
            .for_pickup(self, fence.game_session_id);
        if !self.bind_use_receipt_owner(
            command,
            Some(super::session_ingress::UseReceipt::QuickLoot { command_type }),
        ) {
            return refused(Refusal::Rejected);
        }
        let commit = self
            .root
            .commit_quick_loot(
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
        #[cfg(test)]
        let commit = super::world_event::stall_commit(&STALL_QUICK_LOOT_COMMIT, commit);
        match commit.await {
            Ok(Ok(result)) => {
                #[cfg(test)]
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

/// The corpse that a Click is for, or an item in it. `None` for a command on all near bodies.
fn clicked_corpse(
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

pub(super) fn resolve_targets(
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

#[cfg(test)]
tokio::task_local! {
    pub(super) static STALL_QUICK_LOOT_COMMIT: std::cell::Cell<bool>;
}

#[cfg(test)]
mod target_tests {
    use super::*;
    use crate::gameplay_transport::item_view::View;

    #[test]
    fn quick_loot_v2_resolves_an_item_shown_in_the_open_corpse()
    -> Result<(), Box<dyn std::error::Error>> {
        let corpse = [7; 16];
        let loot = [8; 16];
        let mut table = ItemHandleTable::default();
        table
            .replace(View::Container, &[ItemKey::Instance(corpse), ItemKey::Instance(loot)])
            .map_err(|error| format!("{error:?}"))?;
        let handle = table.handle(&ItemKey::Instance(loot)).ok_or("loot handle")?;
        let request = wire::QuickLootRequest {
            action: wire::QuickLootAction::Click,
            corpse: Some(wire::encode_target_handle(handle)),
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: None,
            filter_definition_ref: None,
        };
        let resolved = resolve_targets(Some(&table), request, |_| None).ok_or("stale")?;
        assert_eq!(resolved.corpse, Some(loot));
        Ok(())
    }
}
