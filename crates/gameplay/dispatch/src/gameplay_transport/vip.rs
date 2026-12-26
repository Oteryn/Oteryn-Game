//! Registers the VIP commands of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::CommandRef;

use oteryn_gameplay_dispatch_social::gameplay_transport::vip;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::vip::STALL_WRITE_COMMIT;

macro_rules! authority_methods {
    () => {
        fn vip_presence_refresh(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn vip_command(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { oteryn_protocol_oteryn::vip::encode_result(9, 0, 0, 0, "").ok() }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn vip_presence_refresh(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<Vec<u8>> {
            self.refresh_vip_presence(admitted).await
        }
        async fn vip_command(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            crate::gameplay_transport::vip::execute(self, admitted, command_id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command_id: u64,
    kind: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    authority
        .vip_command(admitted, command_id, kind, payload)
        .await
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> Option<Vec<u8>> {
    vip::execute(&owner.social(), admitted, command, kind, payload).await
}

pub(super) async fn recover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    reference: CommandRef,
    fence: CurrentCharacterItemFence,
    command_type: u32,
    payload: &[u8],
) -> Option<()> {
    vip::recover(&owner.social(), reference, fence, command_type, payload).await
}
