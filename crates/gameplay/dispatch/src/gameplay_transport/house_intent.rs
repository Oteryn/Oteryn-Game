//! Registers the house commands of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::{FreshAdmissionAuthority, UseCommand};
use super::house_query::host::AdmittedSession;
use crate::durability::house_scope_handoff::HouseId;
use crate::durability::house_transfer::HouseResidentAccess;
use crate::foundation::ExactActorRef;
use oteryn_gameplay_dispatch_core::gameplay_transport::house_eviction::HouseEviction;
use oteryn_protocol_oteryn::activity_scope::{
    ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
};
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::house as wire;
use oteryn_protocol_oteryn::house_transfer::decode_house_transfer_ack;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

/// Shorter than a command window, so a busy database never uses up the command that waits.
const ACCESS_READ_WINDOW: std::time::Duration = std::time::Duration::from_millis(500);

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_intent::*;

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    body: &[u8],
    selected: &[u32],
) -> Option<Vec<u8>> {
    let Ok(intent) = wire::decode_house_intent_selected(
        body,
        selected.contains(&wire::CAPABILITY_HOUSE_GUILD_ACL_V1),
    ) else {
        return Some(rejected(selected, RefusalDetail::InvalidRequest));
    };
    authority
        .house_intent(actor, command, intent, selected)
        .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn manage_house(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: wire::HouseIntent,
        selected: &[u32],
    ) -> Option<Vec<u8>> {
        self.house()
            .manage_house(actor, command, intent, selected)
            .await
    }

    async fn resident_house(&self, admitted: AdmittedSession) -> Option<String> {
        let actor = admitted.runtime_actor?;
        let runtime = self.runtime.lock().await;
        let state = runtime.house_actor_state(actor, admitted.game_session_id);
        state.ok().map(|state| state.house)
    }

    /// One read of the committed lists for the resident of this connection.
    pub(super) async fn resident_house_access(
        &self,
        admitted: AdmittedSession,
    ) -> HouseResidentAccess {
        let Some(house) = self.resident_house(admitted).await else {
            return HouseResidentAccess::Unknown;
        };
        let (Some(house), Some(fence)) = (HouseId::new(self.world_id, &house), admitted.item_fence)
        else {
            return HouseResidentAccess::Unknown;
        };
        let read = self.root.house_resident_access(&house, fence.character_id);
        match tokio::time::timeout(ACCESS_READ_WINDOW, read).await {
            Ok(Ok(access)) => access,
            _ => HouseResidentAccess::Unknown,
        }
    }

    /// Takes a resident out through the ordinary House exit. The caller has read that the
    /// access is gone.
    pub(super) async fn evict_house_resident(&self, admitted: AdmittedSession) -> HouseEviction {
        let Some(house) = self.resident_house(admitted).await else {
            return HouseEviction::Stays;
        };
        // One length byte carries at most 127.
        let Some(length) = u8::try_from(house.len()).ok().filter(|n| *n < 128) else {
            return HouseEviction::Stays;
        };
        let Some(_permit) = self.enter_input(admitted.game_session_id).await else {
            return HouseEviction::Stays;
        };
        let mut exit = vec![8, 2, 18, length];
        exit.extend_from_slice(house.as_bytes());
        // No client command asked for this exit. A client counts up from 1 and never gets here.
        match self.transfer_house(admitted, u64::MAX, &exit).await {
            None => HouseEviction::Unknown,
            Some((None, _)) => HouseEviction::Stays,
            Some((Some(next), ack)) => {
                crate::gameplay_transport::operator_event("event=house_resident_evicted");
                HouseEviction::Left {
                    barrier: self.eviction_barrier(admitted, &next, &ack),
                    next: Box::new(next),
                }
            }
        }
    }

    /// The scope change that the client adopts without having sent a command. The Channel
    /// snapshot that follows must repeat it, so it is kept for that connection.
    fn eviction_barrier(
        &self,
        source: AdmittedSession,
        next: &AdmittedSession,
        ack: &[u8],
    ) -> Option<Vec<u8>> {
        if !next
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_BOSS_ENCOUNTER_V1)
        {
            return None;
        }
        let ack = decode_house_transfer_ack(ack).ok()?;
        let payload = encode_activity_scope(&ActivityScopeSnapshot {
            handoff: ack.transfer,
            source_session: *source.game_session_id.as_bytes(),
            session: ack.session,
            scope: ActivityScope::Channel {
                world: ack.world,
                channel: ack.channel,
            },
            scope_generation: ack.scope_generation,
            connection_generation: ack.connection_generation,
            lease_generation: ack.lease_generation,
            selection: ack.selection,
            requires_ack: false,
        })
        .ok()?;
        self.states.house_access.arrived(
            next.game_session_id,
            ack.connection_generation,
            payload.clone(),
        );
        Some(payload)
    }
}

macro_rules! authority_methods {
    () => {
        /// How often the lists that let players into this resident's House changed.
        fn house_access_changes(
            &self,
            _admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> u64 {
            0
        }
        fn house_access(
            &self,
            _admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<
            Output = crate::durability::house_transfer::HouseResidentAccess,
        > {
            async { crate::durability::house_transfer::HouseResidentAccess::Keeps }
        }
        fn evict_from_house(
            &self,
            _admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<
            Output = oteryn_gameplay_dispatch_core::gameplay_transport::house_eviction::HouseEviction,
        > {
            async {
                oteryn_gameplay_dispatch_core::gameplay_transport::house_eviction::HouseEviction::Stays
            }
        }
        fn house_guild_acl_available(&self) -> bool {
            false
        }
        fn house_intent(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: UseCommand,
            _intent: oteryn_protocol_oteryn::house::HouseIntent,
            _selected: &[u32],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async {
                Some(oteryn_protocol_oteryn::house::encode_house_result(
                    oteryn_protocol_oteryn::house::HouseDisposition::Rejected,
                    0,
                ))
            }
        }
        fn house_query(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: UseCommand,
            _query: oteryn_protocol_oteryn::house::HouseQuery,
            _include_kind: bool,
            _auction_order: bool,
            _include_guild_selectors: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async {
                Some(oteryn_protocol_oteryn::house::encode_house_result(
                    oteryn_protocol_oteryn::house::HouseDisposition::Rejected,
                    0,
                ))
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn house_access_changes(
            &self,
            admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> u64 {
            admitted.item_fence.map_or(0, |fence| {
                self.states.house_access.count(fence.runtime_scope)
            })
        }
        async fn house_access(
            &self,
            admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> crate::durability::house_transfer::HouseResidentAccess {
            self.resident_house_access(admitted).await
        }
        async fn evict_from_house(
            &self,
            admitted: crate::gameplay_transport::connection::AdmittedSession,
        ) -> oteryn_gameplay_dispatch_core::gameplay_transport::house_eviction::HouseEviction {
            self.evict_house_resident(admitted).await
        }
        fn house_guild_acl_available(&self) -> bool {
            self.bundle_map().is_some()
        }
        async fn house_intent(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            intent: oteryn_protocol_oteryn::house::HouseIntent,
            selected: &[u32],
        ) -> Option<Vec<u8>> {
            self.manage_house(actor, command, intent, selected).await
        }
        async fn house_query(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            query: oteryn_protocol_oteryn::house::HouseQuery,
            include_kind: bool,
            auction_order: bool,
            include_guild_selectors: bool,
        ) -> Option<Vec<u8>> {
            self.query_houses(
                actor,
                command,
                query,
                include_kind,
                auction_order,
                include_guild_selectors,
            )
            .await
        }
    };
}
pub(super) use composed_methods;
