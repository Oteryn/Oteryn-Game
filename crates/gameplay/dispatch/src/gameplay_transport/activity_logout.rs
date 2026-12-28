//! A real logout command first returns a real Instance participant through the
//! retained handoff owner, then uses the existing origin terminal release.
use super::{ComposedFreshAdmission, connection::AdmittedSession, logout::LogoutReply};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn logout_activity_command(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> LogoutReply {
        self.activities()
            .logout_activity_command(admitted, command_id)
            .await
    }

    pub(super) async fn logout_activity_idle(&self, admitted: AdmittedSession) -> LogoutReply {
        self.activities().logout_activity_idle(admitted).await
    }

    pub(super) async fn logout_activity_closure(&self, admitted: AdmittedSession) -> LogoutReply {
        self.activities().logout_activity_closure(admitted).await
    }
}
