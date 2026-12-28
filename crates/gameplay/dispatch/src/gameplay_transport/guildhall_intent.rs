//! The guildhall leadership of `oteryn-gameplay-dispatch-house`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::guild_intent::GuildReply;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::guildhall_intent::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn guildhall_leadership_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Result<GuildReply, RefusalDetail> {
        self.house()
            .guildhall_leadership_wire(admitted, id, payload)
            .await
    }
}
