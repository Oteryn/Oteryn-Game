//! Exaltation Forge composition: authenticated command, retained receipt, then native mutation.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::item_view::SessionItemView;
#[cfg(test)]
use oteryn_protocol_oteryn::item_forge::CAPABILITY_ITEM_FORGE_V1;
use oteryn_protocol_oteryn::item_forge::Request;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_forge::offered;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_forge::{
    is_refused, refusal_detail, result_bytes,
};

macro_rules! authority_methods {
    () => {
        fn item_forge_available(&self) -> bool {
            false
        }
        fn item_forge_balance(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { Some(Vec::new()) }
        }
        fn item_forge(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
            _request: oteryn_protocol_oteryn::item_forge::Request,
            _item_view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { Some(Vec::new()) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn item_forge_available(&self) -> bool {
            self.active_generation
                .and_then(|generation| generation.native_gameplay())
                .is_some()
        }
        async fn item_forge_balance(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
        ) -> Option<Vec<u8>> {
            item_forge::balance(self, admitted, command_id).await
        }
        async fn item_forge(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
            request: oteryn_protocol_oteryn::item_forge::Request,
            item_view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> Option<Vec<u8>> {
            item_forge::execute(self, admitted, command_id, request, item_view).await
        }
    };
}
pub(super) use composed_methods;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_forge::is_command;

pub(super) async fn balance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
) -> Option<Vec<u8>> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_forge::balance(
        &owner.items(),
        admitted,
        command_id,
    )
    .await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: Request,
    item_view: Option<&SessionItemView>,
) -> Option<Vec<u8>> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_forge::execute(
        &owner.items(),
        admitted,
        command_id,
        request,
        item_view,
    )
    .await
}

pub(super) async fn recover_pending(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: &AdmittedSession,
) -> Option<()> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_forge::recover_pending(
        &owner.items(),
        lost,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_forge_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_forge_contract_tests.rs"]
mod contract_tests;
