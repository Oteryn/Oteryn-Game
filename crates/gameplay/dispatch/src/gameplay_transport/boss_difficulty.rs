//! W21 window actions under the admitted runtime and durable character/session owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession, guild_intent::GuildReply};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_difficulty_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        payload: &[u8],
    ) -> GuildReply {
        self.quests()
            .boss_difficulty_wire(admitted, command_id, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn boss_difficulty_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn boss_difficulty_command(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.boss_difficulty_wire(admitted, command_id, payload)
                .await
        }
    };
}
pub(super) use composed_methods;
