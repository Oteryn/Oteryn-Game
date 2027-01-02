//! Registers the World presence of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::CharacterId;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn vip_presence_publish_target(
        &self,
        target: CharacterId,
        online_session: Option<GameSessionId>,
    ) {
        self.social()
            .vip_presence_publish_target(target, online_session)
            .await
    }

    pub(super) async fn refresh_vip_presence(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
        self.social().refresh_vip_presence(admitted).await
    }
}
