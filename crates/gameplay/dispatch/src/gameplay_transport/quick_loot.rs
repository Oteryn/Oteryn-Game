//! QUICKLOOT-1: manual commands delegate to the existing durable item loop.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
#[cfg(test)]
use super::item_view::{ItemHandleTable, ItemKey};
use super::item_view::{ItemViewSnapshotDomain, SessionItemView};
use crate::durability::item_loop_move::QuickLootInput;
use crate::foundation::CommandStatus;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::quick_loot::{
    QUICK_LOOT_LOST_ACK, STALL_QUICK_LOOT_COMMIT,
};
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::quick_loot::{
    offer_filter_snapshot, resolve_targets,
};
use oteryn_protocol_oteryn::quick_loot as wire;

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

macro_rules! authority_methods {
    () => {
        fn quick_loot_bag(
            &self,
            _admitted: AdmittedSession,
            _obtain: bool,
            _category: u8,
        ) -> impl std::future::Future<Output = Option<[u8; 16]>> {
            async { None }
        }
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
        async fn quick_loot_bag(
            &self,
            admitted: connection::AdmittedSession,
            obtain: bool,
            category: u8,
        ) -> Option<[u8; 16]> {
            self.root
                .read_quick_loot_bag(
                    self.character,
                    self.holder,
                    admitted.item_fence?,
                    admitted.channel_id,
                    obtain,
                    category,
                )
                .await
                .ok()
                .flatten()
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
                    oteryn_protocol_oteryn::quick_loot::QuickLootResult {
                        items: Vec::new(),
                        committed_corpse_count: None,
                    }
                } else {
                    oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result(&result).ok()?
                },
            ))
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn execute_quick_loot(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: QuickLootInput<'_>,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        self.execute_quick_loot_with_view(admitted, command, input, None)
            .await
    }

    pub(super) async fn execute_quick_loot_with_view(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        input: QuickLootInput<'_>,
        view: Option<&SessionItemView>,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        self.items()
            .execute_quick_loot_with_view(admitted, command, input, view)
            .await
    }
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
            .replace(
                View::Container,
                &[ItemKey::Instance(corpse), ItemKey::Instance(loot)],
            )
            .map_err(|error| format!("{error:?}"))?;
        let handle = table
            .handle(&ItemKey::Instance(loot))
            .ok_or("loot handle")?;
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
