//! Registers the NPC shop of `oteryn-gameplay-dispatch-npc`.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::npc_shop::NpcShopIntent;

pub(super) use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_shop::*;

macro_rules! authority_methods {
    () => {
        fn npc_shop_receipt(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply>> {
            async { None }
        }

        fn npc_sale_stock(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            window: &mut oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) -> impl std::future::Future<Output = ()> {
            let _ = (admitted, window);
            async {}
        }

        fn npc_quote_window(
            &self,
            session: crate::foundation::GameSessionId,
            window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
            let _ = session;
            Some(window.clone())
        }

        /// NPC-TRADE-SELLALL-1: one `NPC_SHOP` (command 97) of the admitted actor.
        fn npc_shop(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::npc_shop::NpcShopStep> {
            self.npc_shop_with_scope(actor, command, intent, false)
        }

        fn npc_shop_with_scope(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
            _include_equipped: bool,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::npc_shop::NpcShopStep> {
            async { $crate::gameplay_transport::npc_shop::NpcShopStep::rejected() }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn npc_shop_receipt(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
        ) -> Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply> {
            $crate::gameplay_transport::npc_shop::read_receipt(self, admitted, key).await
        }

        async fn npc_sale_stock(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            window: &mut oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) {
            let _ = oteryn_gameplay_dispatch_npc::gameplay_transport::npc_shop::add_sale_stock(
                &self.npc(),
                admitted,
                window,
            )
            .await;
        }

        fn npc_quote_window(
            &self,
            session: crate::foundation::GameSessionId,
            window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
            npc_shop::quote_window(self, session, window)
        }

        async fn npc_shop_with_scope(
            &self,
            actor: crate::foundation::ExactActorRef,
            command: connection::UseCommand,
            intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
            include_equipped: bool,
        ) -> npc_shop::NpcShopStep {
            npc_shop::npc_shop(self, actor, command, intent, include_equipped).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn npc_shop(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcShopIntent,
    include_equipped: bool,
) -> NpcShopStep {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_shop::npc_shop(
        &admission.npc(),
        actor,
        command,
        intent,
        include_equipped,
    )
    .await
}

pub(super) fn quote_window(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_shop::quote_window(
        &admission.npc(),
        session,
        window,
    )
}

pub(super) async fn read_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
) -> Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_shop::read_receipt(
        &owner.npc(),
        admitted,
        key,
    )
    .await
}
