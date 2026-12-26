//! Registers the house commands of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::{FreshAdmissionAuthority, UseCommand};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::house as wire;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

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
}

macro_rules! authority_methods {
    () => {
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
